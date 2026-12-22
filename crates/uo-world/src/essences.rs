//! Essence combat loop (RFC-0033 §3, §7 front 9): speech/macro activation, brief wind-up
//! interruptible by `Shove`/damage, cooldowns, wire visual effects (`0x70`/`0xC0`), and `0x11`
//! status sync after `SoulPower` expenditure.
//!
//! Cooldowns and in-flight cast wind-ups are ephemeral planner state (never saved or logged);
//! the cast itself always runs through `apply_command(GameCommand::CastEssenceActive { .. })`,
//! so replay reproduces every fact deterministically.

use std::collections::BTreeMap;

use uo_ecsr::{
    ESSENCE_CAST_COOLDOWN_TICKS, ESSENCE_CAST_TAMING_GAIN, EssenceColor, GameCommand,
    MobileSnapshot, essence_active_is_utility, essence_cast_soul_cost,
};
use uo_net::SessionId;
use uo_protocol::{EffectKind, ServerPacket, VisualEffect};
use uo_types::{Point3D, Serial};

use crate::combat::retaliation;
use crate::state::ShardState;

/// Brief wind-up ticks before an essence active lands: 0.2 s at 20 Hz, interruptible by
/// `Shove`, `Throw`, or damage via [`ShardState::interrupt_execution`].
pub(crate) const ESSENCE_CAST_WINDUP_TICKS: u64 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingCast {
    essence: Serial,
    active_slot: u8,
    target: Option<Serial>,
    due_tick: u64,
}

/// Ephemeral essence cast cooldowns and in-flight wind-ups (never saved or logged).
#[derive(Debug, Default)]
pub(crate) struct EssenceCasts {
    ready_at: BTreeMap<Serial, u64>,
    pending: BTreeMap<Serial, PendingCast>,
}

/// Parses `essence <idx> [active_slot]` or `[essence <idx> [active_slot]` (case-insensitive).
/// Returns `(held_index, active_slot)` where both are 0-based.
pub(crate) fn parse_essence_speech(text: &str) -> Option<(usize, u8)> {
    let trimmed = text.trim();
    let stripped = trimmed.strip_prefix('[').unwrap_or(trimmed);
    let mut parts = stripped.split_whitespace();
    let keyword = parts.next()?;
    if !keyword.eq_ignore_ascii_case("essence") {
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

impl ShardState {
    /// Speech entry point for essence active casting (`[essence <idx> [slot]` or
    /// `essence <idx> [slot]`).
    pub(crate) async fn hear_essence(&mut self, session: SessionId, explorer: Serial, text: &str) {
        let Some((idx, active_slot)) = parse_essence_speech(text) else {
            return;
        };
        if self.world.dead(explorer).is_some()
            || self.world.downed(explorer).is_some()
            || self.world.permadead(explorer).is_some()
        {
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
        self.reveal(explorer).await;
        if let Ok(caster_snap) = self.world.mobile_snapshot(explorer) {
            self.emit_graphical_effect(
                &caster_snap,
                VisualEffect {
                    kind: EffectKind::FixedTarget,
                    source: explorer,
                    target: explorer,
                    item_id: 0x373A,
                    from: caster_snap.pos,
                    to: caster_snap.pos,
                    speed: 5,
                    duration: 10,
                    fixed_direction: true,
                    explode: false,
                },
            )
            .await;
        }
        self.essence_casts.pending.insert(
            explorer,
            PendingCast {
                essence,
                active_slot,
                target,
                due_tick: self.tick.saturating_add(ESSENCE_CAST_WINDUP_TICKS),
            },
        );
        let _ = session;
    }

    /// Cancels an in-flight essence cast wind-up on `caster` (called from `interrupt_execution`
    /// on `Shove`, `Throw`, or damage).
    pub(crate) async fn interrupt_essence_cast(&mut self, caster: Serial) -> bool {
        if self.essence_casts.pending.remove(&caster).is_some() {
            self.tell_mobile(caster, "Your essence cast is interrupted.")
                .await;
            true
        } else {
            false
        }
    }

    /// Whether `caster` currently has an essence cast wind-up in flight.
    #[cfg(test)]
    pub(crate) fn has_pending_essence_cast(&self, caster: Serial) -> bool {
        self.essence_casts.pending.contains_key(&caster)
    }

    /// Finishes essence cast wind-ups due at `self.tick`.
    pub(crate) async fn run_essence_casts(&mut self) {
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
        if !self.serial_to_session.contains_key(&explorer)
            || self.world.dead(explorer).is_some()
            || self.world.downed(explorer).is_some()
        {
            return;
        }
        let Ok(caster_before) = self.world.mobile_snapshot(explorer) else {
            return;
        };
        let props = self.world.essence_props(cast.essence);
        let caster_hits_before = self.world.vitals_of(explorer).map(|v| v.hits).unwrap_or(0);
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

        // Weighed before it lands, as a swing is: a creature struck dead is gone, and its
        // master's loss with it.
        if let Some(target) = cast.target
            && self.world.essence_can_reach(target)
        {
            self.harm(explorer, target).await;
        }
        let result = self.apply_command(GameCommand::CastEssenceActive {
            explorer,
            essence: cast.essence,
            active_slot: cast.active_slot,
            target: cast.target,
            taming_delta: ESSENCE_CAST_TAMING_GAIN,
        });
        let Ok(corpse) = result else {
            self.tell_mobile(explorer, "Your essence power fails to take hold.")
                .await;
            return;
        };
        self.essence_casts.ready_at.insert(
            explorer,
            self.tick.saturating_add(ESSENCE_CAST_COOLDOWN_TICKS),
        );
        for side in cast.target.into_iter().chain([explorer]) {
            self.regen.watch(side);
        }

        let color = props.map_or(EssenceColor::Red, |p| p.color);
        let (hue, item_id) = effect_look(color, cast.active_slot);
        let dest_serial = cast.target.unwrap_or(explorer);
        let dest_pos: Point3D = target_before
            .as_ref()
            .map_or(caster_before.pos, |snap| snap.pos);

        // A bolt has no path: it falls on its source, the one struck, for those who see it.
        let (origin, effect) = if color == EssenceColor::Yellow {
            let struck = target_before.as_ref().unwrap_or(&caster_before);
            (
                struck,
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
                },
            )
        } else {
            let kind = if essence_active_is_utility(color, cast.active_slot) {
                EffectKind::FixedTarget
            } else {
                EffectKind::Moving
            };
            (
                &caster_before,
                VisualEffect {
                    kind,
                    source: explorer,
                    target: dest_serial,
                    item_id,
                    from: caster_before.pos,
                    to: dest_pos,
                    speed: 7,
                    duration: 10,
                    fixed_direction: true,
                    explode: kind == EffectKind::Moving,
                },
            )
        };
        self.emit_hued_effect(origin, effect, hue, 0).await;

        // `0x11`: the hits and stamina a heal or a recoil changed.
        if let Some(&session) = self.serial_to_session.get(&explorer) {
            self.send_status(session, explorer, explorer).await;
        }

        if let (Some(target), Some(struck)) = (cast.target, target_before.as_ref()) {
            let target_hits_after = self.world.vitals_of(target).map(|v| v.hits).unwrap_or(0);
            let damage = target_hits_before.saturating_sub(target_hits_after);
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
                self.fall(struck, target_creature, corpse_serial, target_ridden)
                    .await;
                self.tell_if_dead_for_good(target).await;
                if target_creature.is_some() {
                    self.floor1_kill(explorer, struck, corpse_serial);
                }
            } else if self.world.downed(target).is_some() {
                self.knocked_out(struck).await;
            } else {
                if damage > 0 {
                    self.announce_hits(struck).await;
                    self.slip_bandage(target).await;
                    let _ = self.interrupt_execution(target).await;
                }
                if target_poison_before.is_none()
                    && let Some(level) = self.world.poison_of(target)
                {
                    self.poisons.begin(target, level, self.tick, explorer);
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
            self.emit_graphical_effect(
                &caster_before,
                VisualEffect {
                    kind: EffectKind::FixedTarget,
                    source: explorer,
                    target: explorer,
                    item_id: 0x374A,
                    from: caster_before.pos,
                    to: caster_before.pos,
                    speed: 5,
                    duration: 10,
                    fixed_direction: true,
                    explode: false,
                },
            )
            .await;
            self.tell_mobile(explorer, "Your untamed essence drifts against your will!")
                .await;
        }

        let progress = self.world.explorer_progress(explorer).ok();
        let taming = self
            .world
            .held_essences(explorer)
            .ok()
            .and_then(|held| {
                held.into_iter()
                    .find(|(s, _)| *s == cast.essence)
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

    async fn emit_graphical_effect(&self, origin: &MobileSnapshot, effect: VisualEffect) {
        let packet = ServerPacket::GraphicalEffect(effect);
        for session in self.sessions_seeing(origin) {
            self.send_packet(session, packet.clone()).await;
        }
    }

    async fn emit_hued_effect(
        &self,
        origin: &MobileSnapshot,
        effect: VisualEffect,
        hue: u32,
        render_mode: u32,
    ) {
        let packet = ServerPacket::HuedEffect {
            effect,
            hue,
            render_mode,
        };
        for session in self.sessions_seeing(origin) {
            self.send_packet(session, packet.clone()).await;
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
        assert_eq!(parse_essence_speech("[ESSENCE 0 2"), Some((0, 2)));
        assert_eq!(parse_essence_speech("  essence  3  1  "), Some((3, 1)));
        assert_eq!(parse_essence_speech("essence"), None);
        assert_eq!(parse_essence_speech("essence nope"), None);
        assert_eq!(parse_essence_speech("essence 0 1 2"), None);
        assert_eq!(parse_essence_speech("hello world"), None);
    }
}
