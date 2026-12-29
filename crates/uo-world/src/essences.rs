//! Essence combat loop (RFC-0033 §3, §7 front 9): a drop fading on the ground or absorbed with
//! a double click, speech/macro activation, brief wind-up interruptible by `Shove`/damage,
//! cooldowns, wire visual effects (`0x70`/`0xC0`), and `0x11` status sync after `SoulPower`
//! expenditure.
//!
//! Cooldowns and in-flight cast wind-ups are ephemeral planner state (never saved or logged);
//! the cast itself always runs through `apply_command(GameCommand::CastEssenceActive { .. })`,
//! so replay reproduces every fact deterministically.

use std::collections::BTreeMap;

use uo_ecsr::{
    ClaimControl, DungeonRefusal, ESSENCE_CAST_COOLDOWN_TICKS, ESSENCE_CAST_TAMING_GAIN, EcsrError,
    EcsrWorld, EssenceColor, GameCommand, MobileSnapshot, essence_active_is_utility,
    essence_cast_soul_cost,
};
use uo_net::SessionId;
use uo_protocol::{EffectKind, LiftRejectReason, ServerPacket, VisualEffect};
use uo_types::{Point3D, Serial};

use crate::combat::retaliation;
use crate::death::Cause;
use crate::interactions::{UseTarget, UseTargetHandler};
use crate::physical_verbs::in_sight;
use crate::state::ShardState;
use crate::words;

/// Brief wind-up ticks before an essence active lands: 0.2 s at 20 Hz, interruptible by
/// `Shove`, `Throw`, or damage (poison's too) via [`ShardState::interrupt_execution`].
pub(crate) const ESSENCE_CAST_WINDUP_TICKS: u64 = 4;

/// What a caster reads when something stands between it and its target.
const NO_SIGHT: &str = "You cannot see your target.";

/// The speed sent with an effect that stays in place. The client reads none for it: each frame
/// shows for 50 ms, times the interval `animdata.mul` gives its graphic.
const FIXED_EFFECT_SPEED: u8 = 5;
/// The glow around a caster, and how long its animation is in the client's 50 ms: 16 frames.
const GLOW: (u16, u8) = (0x373A, 16);
/// The smoke of a creature's cast that comes to nothing, and its sound (ModernUO `DoFizzle`).
const FIZZLE: (u16, u8) = (0x3735, 30);
const FIZZLE_SOUND: u16 = 0x005C;
/// The recoil of an untamed essence: 15 frames.
const RECOIL: (u16, u8) = (0x374A, 15);
/// How long a mending essence's graphic (`0x376A`) plays: 16 frames of twice the time.
const MENDING_DURATION: u8 = 32;

/// Where the power of a cast comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Power {
    /// An active of an essence the caster absorbed.
    Held {
        /// The essence.
        essence: Serial,
        /// Which of its actives.
        active_slot: u8,
    },
    /// What a creature's own kind is made of (`creature_casts.rs`).
    Innate {
        /// The color of the essence its kind leaves.
        color: EssenceColor,
        /// The grade of that essence.
        grade: u8,
        /// Whether wounds do not break it.
        steady: bool,
    },
}

/// A cast on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingCast {
    pub power: Power,
    pub target: Option<Serial>,
    pub due_tick: u64,
}

/// Ephemeral essence cast cooldowns and in-flight wind-ups (never saved or logged).
#[derive(Debug, Default)]
pub(crate) struct EssenceCasts {
    ready_at: BTreeMap<Serial, u64>,
    pending: BTreeMap<Serial, PendingCast>,
}

impl EssenceCasts {
    /// `caster` winds up `cast`.
    pub(crate) fn begin(&mut self, caster: Serial, cast: PendingCast) {
        self.pending.insert(caster, cast);
    }

    /// `caster` casts nothing more before the tick `until`.
    pub(crate) fn recharge(&mut self, caster: Serial, until: u64) {
        self.ready_at.insert(caster, until);
    }

    /// Whether `caster` may begin a cast at `tick`.
    pub(crate) fn is_ready(&self, caster: Serial, tick: u64) -> bool {
        !self.is_casting(caster) && self.ready_at.get(&caster).is_none_or(|&at| tick >= at)
    }

    /// Whether `caster` winds up a cast.
    pub(crate) fn is_casting(&self, caster: Serial) -> bool {
        self.pending.contains_key(&caster)
    }

    /// Whether `caster` winds up a cast that wounds do not break.
    pub(crate) fn is_steady(&self, caster: Serial) -> bool {
        let steady = |cast: &PendingCast| matches!(cast.power, Power::Innate { steady: true, .. });
        self.pending.get(&caster).is_some_and(steady)
    }

    /// How many living creatures wind up a cast at `foe`.
    pub(crate) fn creatures_at(&self, world: &EcsrWorld, foe: Serial) -> usize {
        let at_foe = self.pending.iter().filter(|(caster, cast)| {
            matches!(cast.power, Power::Innate { .. })
                && cast.target == Some(foe)
                && world.contains(**caster)
        });
        at_foe.count()
    }
}

/// Parses `essence <idx> [active_slot]` or `[essence <idx> [active_slot]` (case-insensitive).
/// Returns `(held_index, active_slot)` where both are 0-based.
pub(crate) fn parse_essence_speech(text: &str) -> Option<(usize, u8)> {
    let trimmed = text.trim();
    let stripped = trimmed.strip_prefix('[').unwrap_or(trimmed);
    let mut parts = stripped.split_whitespace();
    let keyword = parts.next()?;
    if !["essencia", "essence"].contains(&words::plain(keyword).as_str()) {
        return None;
    }
    let idx: usize = parts.next()?.parse().ok()?;
    let active_slot: u8 = match parts.next() {
        Some(raw) => raw.parse().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((idx, active_slot))
}

/// `(hue, item_id)` for each essence color's `0xC0` visual effect.
const fn effect_look(color: EssenceColor, active_slot: u8) -> (u32, u16) {
    match (color, active_slot) {
        (EssenceColor::Green, _) | (EssenceColor::Rainbow, 1) => (0x0044, 0x36E4),
        (EssenceColor::Black, _) | (EssenceColor::Rainbow, 2) => (0x0455, 0x36D4),
        (EssenceColor::White, _) => (0x0481, 0x36E4),
        (EssenceColor::Red, _) | (EssenceColor::Rainbow, 0) => (0x0026, 0x36D4),
        (EssenceColor::Blue, _) | (EssenceColor::Rainbow, 3) => (0x0058, 0x376A),
        (EssenceColor::Yellow, _) => (0x0035, 0x0000),
        (EssenceColor::Rainbow, _) => (0x0489, 0x36D4),
    }
}

/// What a player is told of an essence's colour.
pub(crate) const fn color_name(color: EssenceColor) -> &'static str {
    match color {
        EssenceColor::White => "white",
        EssenceColor::Yellow => "yellow",
        EssenceColor::Red => "red",
        EssenceColor::Green => "green",
        EssenceColor::Black => "black",
        EssenceColor::Blue => "blue",
        EssenceColor::Rainbow => "rainbow",
    }
}

/// Why an essence is not absorbed, as its player is told.
fn absorb_refusal(refusal: &EcsrError) -> String {
    match refusal {
        EcsrError::Dead(_) | EcsrError::Dungeon(DungeonRefusal::Permadead(_)) => {
            "You cannot do that while you are dead.".to_string()
        }
        EcsrError::Dungeon(DungeonRefusal::Downed(_)) => {
            "You cannot do that while you are knocked out.".to_string()
        }
        EcsrError::Dungeon(DungeonRefusal::EssencePlacesFull { places, .. }) => {
            format!("You have no room for another essence: your level holds {places}.")
        }
        EcsrError::Dungeon(DungeonRefusal::SoulPowerShort { needed, left, .. }) => {
            format!("That essence needs {needed} soul power, and you have {left}.")
        }
        _ => "You cannot absorb that.".to_string(),
    }
}

/// An essence still to be absorbed, by what it is.
pub(crate) struct AbsorbEssence;

impl UseTargetHandler for AbsorbEssence {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        if shard.world.essence_drop(it.target).is_none() {
            return false;
        }
        shard.absorb(it.session, it.own, it.target).await;
        true
    }
}

impl ShardState {
    /// Fades the essences lying on the ground whose time is up (RFC-0033 §3.3) through
    /// `FadeEssence`, and removes them from view (`0x1D`). It keeps no clock of its own: each
    /// tick reads the world, so an overdue essence goes on the first tick after a boot, or
    /// after it is put back on the ground.
    pub(crate) async fn run_fading_essences(&mut self) {
        // Due by the tick the commands are applied at (`CommandRules::tick`).
        for essence in self.world.fading_essences(self.tick.saturating_add(1)) {
            let ground = self.world.ground_item(essence).ok();
            if self
                .apply_command(GameCommand::FadeEssence { essence })
                .is_ok()
            {
                self.show_gone(essence, None, ground).await;
            }
        }
    }

    /// Double click on an essence still to be absorbed (RFC-0033 §3.1): `own` absorbs it from
    /// wherever it could lift it, or hears why not. Out of a corpse, that is looting as a lift
    /// is.
    pub(crate) async fn absorb(&mut self, session: SessionId, own: Serial, essence: Serial) {
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let from = match self.reach(&me, essence) {
            Ok(from) => from,
            Err(LiftRejectReason::NotYours) => {
                self.tell(session, "That is not yours to absorb.").await;
                return;
            }
            Err(_) => {
                self.tell(session, "You are too far away to do that.").await;
                return;
            }
        };
        if let Err(refusal) = self.world.progress_after_absorbing(own, essence) {
            self.tell(session, absorb_refusal(&refusal)).await;
            return;
        }
        if !self.world.is_explorer(own) {
            self.tell(session, "Only an explorer can absorb an essence.")
                .await;
            return;
        }
        self.reveal(own).await;
        let container = self.world.contained_item(essence).ok().map(|c| c.container);
        let ground = self.world.ground_item(essence).ok();
        let absorb = GameCommand::AbsorbEssence {
            explorer: own,
            essence,
        };
        if self.apply_command(absorb).is_err() {
            self.tell(session, "You cannot absorb that.").await;
            return;
        }
        self.show_gone(essence, container, ground).await;
        if let ClaimControl::OnGround {
            via_container: Some(container),
            ..
        } = from
        {
            self.took_from(own, container).await;
        }
        self.show_essence_glow(&me).await;
        // What the essence gives changes the damage and armor on the status bar.
        self.send_status(session, own, own).await;
        let absorbed = self.absorbed_message(own, essence);
        self.tell(session, absorbed).await;
        self.change_size(own).await;
    }

    /// What `own` hears of the `essence` it absorbed: its colour and how to call on it.
    fn absorbed_message(&self, own: Serial, essence: Serial) -> String {
        let props = self.world.essence_props(essence);
        let color = props.map_or("strange", |props| color_name(props.color));
        let held = self.world.held_essences(own).unwrap_or_default();
        let slot = held.iter().position(|&(held, _)| held == essence);
        match slot.filter(|_| props.is_some_and(|props| props.active_ids[0] != 0)) {
            Some(slot) => format!(
                "You absorb the {color} essence. Fight a foe and say \"essence {slot}\" to use its power."
            ),
            None => format!("You absorb the {color} essence."),
        }
    }

    /// The glow around someone who draws on an essence, to whoever sees it.
    async fn show_essence_glow(&self, around: &MobileSnapshot) {
        self.show_effect_on(around, GLOW).await;
    }

    /// An effect that plays once, whole, on `around`, to whoever sees it.
    async fn show_effect_on(&self, around: &MobileSnapshot, (item_id, duration): (u16, u8)) {
        let packet = ServerPacket::GraphicalEffect(VisualEffect {
            kind: EffectKind::FixedTarget,
            source: around.serial,
            target: around.serial,
            item_id,
            from: around.pos,
            to: around.pos,
            speed: FIXED_EFFECT_SPEED,
            duration,
            fixed_direction: true,
            explode: false,
        });
        for session in self.sessions_seeing(around) {
            self.send_packet(session, packet.clone()).await;
        }
    }

    /// `explorer` begins to cast the essence it holds in `idx` by its power `active_slot`.
    pub(crate) async fn cast_held(&mut self, explorer: Serial, idx: usize, active_slot: u8) {
        // Said again, it neither starts the wind-up over nor aims it at somebody else.
        if self.essence_casts.pending.contains_key(&explorer) {
            self.tell_mobile(explorer, "You are already invoking an essence.")
                .await;
            return;
        }
        if let Some(&ready) = self.essence_casts.ready_at.get(&explorer)
            && self.tick < ready
        {
            self.tell_mobile(explorer, "Your essence power is still recharging.")
                .await;
            return;
        }
        let Ok(held) = self.world.held_essences(explorer) else {
            return;
        };
        let Some(&(essence, _)) = held.get(idx) else {
            self.tell_mobile(explorer, "You hold no essence in that slot.")
                .await;
            return;
        };
        let Some(props) = self.world.essence_props(essence) else {
            return;
        };
        let slot_ok = active_slot < 4
            && (active_slot == 0 || props.is_guardian || props.color == EssenceColor::Rainbow)
            && props.active_ids[usize::from(active_slot)] != 0;
        if !slot_ok {
            self.tell_mobile(explorer, "That essence has no active power in that slot.")
                .await;
            return;
        }
        let soul_cost = essence_cast_soul_cost(props);
        let soul_left = self
            .world
            .explorer_progress(explorer)
            .map(|p| p.soul_power)
            .unwrap_or(0);
        if soul_left < soul_cost {
            self.tell_mobile(
                explorer,
                &format!("You need {soul_cost} soul power ({soul_left} left)."),
            )
            .await;
            return;
        }
        let target = if essence_active_is_utility(props.color, active_slot) {
            None
        } else {
            match self.world.combatant(explorer) {
                Some(combatant) => Some(combatant),
                None => {
                    self.tell_mobile(
                        explorer,
                        "You need a target in combat to invoke that essence.",
                    )
                    .await;
                    return;
                }
            }
        };
        if let Some(target) = target
            && let Some(refusal) = self.no_strike(explorer, target)
        {
            self.tell_mobile(explorer, refusal).await;
            return;
        }
        self.reveal(explorer).await;
        if let Ok(caster) = self.world.mobile_snapshot(explorer) {
            self.show_essence_glow(&caster).await;
        }
        self.essence_casts.pending.insert(
            explorer,
            PendingCast {
                power: Power::Held {
                    essence,
                    active_slot,
                },
                target,
                due_tick: self.tick.saturating_add(ESSENCE_CAST_WINDUP_TICKS),
            },
        );
    }

    /// Why no essence of `caster` strikes `target` now, asked as the cast begins and as it
    /// lands: it is out of war mode, where an old combatant stays but no blade strikes it
    /// either, or something stands between the two.
    fn no_strike(&self, caster: Serial, target: Serial) -> Option<&'static str> {
        let me = self.world.mobile_snapshot(caster);
        if !me.is_ok_and(|me| me.war_mode) {
            return Some("You must be in war mode to invoke that essence.");
        }
        let terrain = self.config.terrain.as_deref();
        let blocked = in_sight(&self.world, terrain, caster, target).is_err();
        blocked.then_some(NO_SIGHT)
    }

    /// Cancels an in-flight essence cast wind-up on `caster` (called from `interrupt_execution`
    /// on `Shove`, `Throw`, or damage).
    pub(crate) async fn interrupt_essence_cast(&mut self, caster: Serial) -> bool {
        let Some(cast) = self.essence_casts.pending.remove(&caster) else {
            return false;
        };
        match cast.power {
            Power::Held { .. } => {
                self.tell_mobile(caster, "Your essence cast is interrupted.")
                    .await;
            }
            Power::Innate { .. } => self.show_fizzle(caster).await,
        }
        true
    }

    /// The cast of the creature `caster` comes to nothing, for whoever watches it.
    async fn show_fizzle(&self, caster: Serial) {
        if let Ok(caster) = self.world.mobile_snapshot(caster) {
            self.show_effect_on(&caster, FIZZLE).await;
            self.play_sound(&caster, FIZZLE_SOUND).await;
        }
    }

    /// The glow of the creature `caster` in the hue of the `color` it winds up for `ticks`.
    pub(crate) async fn show_windup(
        &self,
        caster: &MobileSnapshot,
        color: EssenceColor,
        ticks: u64,
    ) {
        let (hue, _) = effect_look(color, 0);
        let packet = ServerPacket::HuedEffect {
            effect: VisualEffect {
                kind: EffectKind::FixedTarget,
                source: caster.serial,
                target: caster.serial,
                item_id: GLOW.0,
                from: caster.pos,
                to: caster.pos,
                speed: FIXED_EFFECT_SPEED,
                // The client counts it in 50 ms, which is a tick.
                duration: u8::try_from(ticks).unwrap_or(u8::MAX),
                fixed_direction: true,
                explode: false,
            },
            hue,
            render_mode: 0,
        };
        for session in self.sessions_seeing(caster) {
            self.send_packet(session, packet.clone()).await;
        }
    }

    /// Whether `caster` currently has an essence cast wind-up in flight.
    #[cfg(test)]
    pub(crate) fn has_pending_essence_cast(&self, caster: Serial) -> bool {
        self.essence_casts.pending.contains_key(&caster)
    }

    /// Finishes essence cast wind-ups due at `self.tick`.
    pub(crate) async fn run_essence_casts(&mut self) {
        let tick = self.tick;
        self.essence_casts.ready_at.retain(|_, &mut at| tick < at);
        let due: Vec<(Serial, PendingCast)> = self
            .essence_casts
            .pending
            .iter()
            .filter(|(_, cast)| cast.due_tick <= self.tick)
            .map(|(&explorer, &cast)| (explorer, cast))
            .collect();
        for (explorer, cast) in due {
            self.essence_casts.pending.remove(&explorer);
            self.finish_essence_cast(explorer, cast).await;
        }
    }

    /// Lands `cast`, or drops it when its caster fell or its player is gone. A strike does to its target
    /// all that a blow does besides its damage (`Self::swing`): the law weighs it, it slips
    /// bandages, breaks casts, provokes a creature and starts the clocks of what it left
    /// (regeneration, poison).
    async fn finish_essence_cast(&mut self, explorer: Serial, cast: PendingCast) {
        let held = matches!(cast.power, Power::Held { .. });
        if (held && !self.serial_to_session.contains_key(&explorer))
            || self.world.dead(explorer).is_some()
            || self.world.downed(explorer).is_some()
        {
            return;
        }
        let Ok(caster_before) = self.world.mobile_snapshot(explorer) else {
            return;
        };
        // It got behind something during the wind-up, or the caster made peace: nothing leaves
        // the caster, and there was no attack.
        if let Some(target) = cast.target {
            match cast.power {
                Power::Held { .. } => {
                    if self.world.contains(target)
                        && let Some(refusal) = self.no_strike(explorer, target)
                    {
                        self.tell_mobile(explorer, refusal).await;
                        return;
                    }
                }
                Power::Innate { color, grade, .. } => {
                    if !self.creature_strikes(explorer, color, grade, target) {
                        self.show_fizzle(explorer).await;
                        return;
                    }
                }
            }
        }
        let caster_hits_before = self.world.vitals_of(explorer).map(|v| v.hits).unwrap_or(0);
        let caster_stam_before = self.world.vitals_of(explorer).map(|v| v.stam).unwrap_or(0);
        let target_before = cast.target.and_then(|t| self.world.mobile_snapshot(t).ok());
        let target_hits_before = cast
            .target
            .and_then(|t| self.world.vitals_of(t).ok().map(|v| v.hits))
            .unwrap_or(0);
        let target_poison_before = cast.target.and_then(|t| self.world.poison_of(t));
        let target_creature = cast.target.and_then(|t| self.world.creature(t));
        let target_ridden = cast
            .target
            .and_then(|t| self.mount_item_of(t).zip(self.world.mount_of(t)));
        let (color, active_slot) = match cast.power {
            Power::Held {
                essence,
                active_slot,
            } => {
                let props = self.world.essence_props(essence);
                (props.map_or(EssenceColor::Red, |p| p.color), active_slot)
            }
            Power::Innate { color, .. } => (color, 0),
        };
        // A bolt falls on the one struck, any other effect leaves the caster. Who sees it is
        // taken before it lands: the living do not see the ghost it may leave.
        let origin = match (color, target_before.as_ref()) {
            (EssenceColor::Yellow, Some(struck)) => struck,
            _ => &caster_before,
        };
        let watching = self.sessions_seeing(origin);

        // Weighed before it lands, as a swing is: a creature struck dead is gone, and its
        // master's loss with it. A cast about to be refused (its essence taken out during the
        // wind-up, its target out of range) is no attack.
        let (lands, command) = match (cast.power, cast.target) {
            (Power::Innate { color, grade, .. }, Some(target)) => (
                true,
                GameCommand::CastInnateActive {
                    creature: explorer,
                    color,
                    grade,
                    target,
                },
            ),
            (Power::Innate { .. }, None) => return,
            (
                Power::Held {
                    essence,
                    active_slot,
                },
                target,
            ) => (
                self.world
                    .check_essence_cast(explorer, essence, active_slot, target)
                    .is_ok(),
                GameCommand::CastEssenceActive {
                    explorer,
                    essence,
                    active_slot,
                    target,
                    taming_delta: ESSENCE_CAST_TAMING_GAIN,
                },
            ),
        };
        if let Some(target) = cast.target
            && lands
        {
            self.harm(explorer, target).await;
        }
        let result = self.apply_command(command);
        let Ok(corpse) = result else {
            self.tell_mobile(explorer, "Your essence power fails to take hold.")
                .await;
            return;
        };
        // A creature's was spent as it began.
        if held {
            let ready = self.tick.saturating_add(ESSENCE_CAST_COOLDOWN_TICKS);
            self.essence_casts.recharge(explorer, ready);
        }
        for side in cast.target.into_iter().chain([explorer]) {
            self.regen.watch(side);
        }
        self.threats.cast(explorer, self.tick);

        let (hue, item_id) = effect_look(color, active_slot);
        let dest_serial = cast.target.unwrap_or(explorer);
        let dest_pos: Point3D = target_before
            .as_ref()
            .map_or(caster_before.pos, |snap| snap.pos);

        // A bolt has no path: the client drops it on its source.
        let effect = if color == EssenceColor::Yellow {
            VisualEffect {
                kind: EffectKind::Lightning,
                source: dest_serial,
                target: Serial::ZERO,
                item_id: 0,
                from: dest_pos,
                to: dest_pos,
                speed: 0,
                duration: 0,
                fixed_direction: false,
                explode: false,
            }
        } else {
            let (kind, speed, duration) = if essence_active_is_utility(color, active_slot) {
                let kind = EffectKind::FixedTarget;
                (kind, FIXED_EFFECT_SPEED, MENDING_DURATION)
            } else {
                (EffectKind::Moving, 7, 10)
            };
            VisualEffect {
                kind,
                source: explorer,
                target: dest_serial,
                item_id,
                from: caster_before.pos,
                to: dest_pos,
                speed,
                duration,
                fixed_direction: true,
                explode: kind == EffectKind::Moving,
            }
        };
        let packet = ServerPacket::HuedEffect {
            effect,
            hue,
            render_mode: 0,
        };
        for session in watching {
            self.send_packet(session, packet.clone()).await;
        }

        // `0x11`: the hits and stamina a heal or a recoil changed.
        if let Some(&session) = self.serial_to_session.get(&explorer) {
            self.send_status(session, explorer, explorer).await;
        }
        // `0xA3`: its party, which that `0x11` does not reach.
        let caster_stam_after = self.world.vitals_of(explorer).map(|v| v.stam).unwrap_or(0);
        if caster_stam_after != caster_stam_before {
            self.announce_stamina(explorer).await;
        }

        if let (Some(target), Some(struck)) = (cast.target, target_before.as_ref()) {
            let target_hits_after = self.world.vitals_of(target).map(|v| v.hits).unwrap_or(0);
            let damage = target_hits_before.saturating_sub(target_hits_after);
            self.wounded(target, explorer, damage);
            if damage > 0 {
                for side in [explorer, target] {
                    if let Some(&session) = self.serial_to_session.get(&side) {
                        self.send_packet(
                            session,
                            ServerPacket::Damage {
                                serial: target,
                                amount: damage,
                            },
                        )
                        .await;
                    }
                }
            }
            if let Some(corpse_serial) = corpse {
                self.fall(
                    struck,
                    target_creature,
                    corpse_serial,
                    target_ridden,
                    Cause::Blow(explorer),
                )
                .await;
                self.tell_if_dead_for_good(target).await;
            } else if self.world.downed(target).is_some() {
                self.knocked_out(struck).await;
            } else {
                if damage > 0 {
                    self.announce_hits(struck).await;
                    self.slip_bandage(target).await;
                    self.flinch(target).await;
                }
                if target_poison_before.is_none()
                    && let Some(level) = self.world.poison_of(target)
                {
                    self.poisons
                        .begin(&self.world, target, level, self.tick, Some(explorer));
                    self.announce_poison(struck, level).await;
                    self.show_poison(target).await;
                }
                if let Some(command) = retaliation(&self.world, explorer, target) {
                    let _ = self.apply_command(command);
                }
            }
        }

        if caster_before.poisoned && self.world.poison_of(explorer).is_none() {
            self.show_poison(explorer).await;
        }
        let caster_hits_after = self.world.vitals_of(explorer).map(|v| v.hits).unwrap_or(0);
        if caster_hits_after != caster_hits_before
            && let Ok(caster_after) = self.world.mobile_snapshot(explorer)
        {
            self.announce_hits(&caster_after).await;
        }
        if caster_hits_after < caster_hits_before {
            self.show_effect_on(&caster_before, RECOIL).await;
            self.tell_mobile(explorer, "Your untamed essence drifts against your will!")
                .await;
        }

        let Power::Held { essence, .. } = cast.power else {
            return;
        };
        let progress = self.world.explorer_progress(explorer).ok();
        let taming = self
            .world
            .held_essences(explorer)
            .ok()
            .and_then(|held| {
                held.into_iter()
                    .find(|(s, _)| *s == essence)
                    .map(|(_, a)| a.taming_progress)
            })
            .unwrap_or(0);
        if let Some(p) = progress {
            self.tell_mobile(
                explorer,
                &format!(
                    "Essence surges! ({}/{} soul, taming {}/{})",
                    p.soul_power,
                    p.soul_power_max,
                    taming,
                    uo_ecsr::ESSENCE_TAMING_MAX,
                ),
            )
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_essence_speech;

    #[test]
    fn parses_essence_speech_commands() {
        assert_eq!(parse_essence_speech("essence 0"), Some((0, 0)));
        assert_eq!(parse_essence_speech("[essence 1"), Some((1, 0)));
        assert_eq!(parse_essence_speech("Essência 1 2"), Some((1, 2)));
        assert_eq!(parse_essence_speech("[essencia 0"), Some((0, 0)));
        assert_eq!(parse_essence_speech("[ESSENCE 0 2"), Some((0, 2)));
        assert_eq!(parse_essence_speech("  essence  3  1  "), Some((3, 1)));
        assert_eq!(parse_essence_speech("essence"), None);
        assert_eq!(parse_essence_speech("essence nope"), None);
        assert_eq!(parse_essence_speech("essence 0 1 2"), None);
        assert_eq!(parse_essence_speech("hello world"), None);
    }
}
