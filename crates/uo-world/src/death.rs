//! Death (RFC-0023 §6): falling, corpses and what they hold, announcing deaths, and
//! ghosts brought back to life.

use tracing::warn;
use uo_ecsr::{CombatCmd, Creature, GameCommand, MobileSnapshot, Temper};
use uo_protocol::ServerPacket;
use uo_types::{Layer, Notoriety, Serial};

use crate::npcs::NpcRole;
use crate::state::ShardState;
use crate::{bodies, combat, creatures, loot, npcs};

/// What struck someone down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The last blow, or essence, of a mobile, that whoever is there sees it strike.
    Blow(Serial),
    /// A bite of poison, and who gave it, if known. Nobody sees in a bite who that was.
    Poison(Option<Serial>),
    /// Smoke, heat or a fall: nobody's doing.
    Surroundings,
}

impl Cause {
    /// Who the death is owed to.
    pub(crate) const fn killer(self) -> Option<Serial> {
        match self {
            Self::Blow(killer) => Some(killer),
            Self::Poison(giver) => giver,
            Self::Surroundings => None,
        }
    }
}

/// Someone about to lose hits, as it was before that: once it is dead the world has forgotten.
pub(crate) struct Victim {
    pub(crate) before: MobileSnapshot,
    creature: Option<Creature>,
    /// The mount item it wore and the mount it rode.
    ridden: Option<(Serial, Serial)>,
}

impl ShardState {
    /// `mobile` as a [`Victim`].
    pub(crate) fn victim(&self, mobile: Serial) -> Option<Victim> {
        Some(Victim {
            before: self.world.mobile_snapshot(mobile).ok()?,
            creature: self.world.creature(mobile),
            ridden: self.mount_item_of(mobile).zip(self.world.mount_of(mobile)),
        })
    }

    /// What is around `mobile` takes `damage` hits from it (RFC-0067 §7), shown as any other
    /// loss. Nothing more happens to whoever has none left or cannot be hurt.
    pub(crate) async fn hurt(&mut self, mobile: Serial, damage: u16) {
        let Some(victim) = self.victim(mobile) else {
            return;
        };
        if victim.before.notoriety == Notoriety::Invulnerable
            || self.world.vitals_of(mobile).is_ok_and(|it| it.hits == 0)
        {
            return;
        }
        let hurt = GameCommand::Combat(CombatCmd::Hurt { mobile, damage });
        if let Ok(corpse) = self.apply_command(hurt) {
            self.show_lost_hits(victim, corpse, damage, Cause::Surroundings)
                .await;
        }
    }

    /// What everyone sees when a command took `damage` hits from `victim` with no blow: `0x0B` to
    /// it and to whoever is behind `cause`, `0xA1` around, and the bandage on it slipping. It is
    /// told of its death if it left a `corpse`, or of its fall if it lies knocked out. Returns
    /// whether it is still on its feet.
    pub(crate) async fn show_lost_hits(
        &mut self,
        victim: Victim,
        corpse: Option<Serial>,
        damage: u16,
        cause: Cause,
    ) -> bool {
        let Victim {
            before,
            creature,
            ridden,
        } = victim;
        let mobile = before.serial;
        for side in std::iter::once(mobile).chain(cause.killer()) {
            if let Some(&session) = self.serial_to_session.get(&side) {
                let packet = ServerPacket::Damage {
                    serial: mobile,
                    amount: damage,
                };
                self.send_packet(session, packet).await;
            }
        }
        if let Some(corpse) = corpse {
            self.fall(&before, creature, corpse, ridden, cause).await;
            self.tell_if_dead_for_good(mobile).await;
            return false;
        }
        if self.world.downed(mobile).is_some() {
            self.knocked_out(&before).await;
            return false;
        }
        self.announce_hits(&before).await;
        self.slip_bandage(mobile).await;
        if damage > 0 {
            self.flinch(mobile).await;
        }
        true
    }

    /// `fallen` died and left `corpse` (RFC-0023 §6): a creature's corpse gets its loot (a
    /// guard's decays at once, RFC-0027), the law weighs the death, everyone around sees it,
    /// and a poison bar it carried is cleared. `fallen` is the mobile as it stood before the
    /// blow; `creature` is what it was, if a creature; `ridden` is the mount item it wore and
    /// the mount it rode, if it rode one: the rider fell off before it died (RFC-0032 §4);
    /// `cause` says who struck, cast or poisoned, if known (a poison's giver is forgotten at a
    /// restart), and the kill counts for it and those of its party who hurt the creature
    /// ([`Self::learners`]).
    pub(crate) async fn fall(
        &mut self,
        fallen: &MobileSnapshot,
        creature: Option<Creature>,
        corpse: Serial,
        ridden: Option<(Serial, Serial)>,
        cause: Cause,
    ) {
        let killer = cause.killer();
        let mobile = fallen.serial;
        if let Some((item, mount)) = ridden {
            let viewers = self.sessions_near(fallen);
            self.show_dismounted(&viewers, item, Some(mount)).await;
        }
        if let Some(creature) = creature {
            self.fill_corpse(&creature, fallen, corpse);
        }
        if creature.is_some_and(|creature| creature.temper == Temper::Guard) {
            // A fallen guard leaves nothing to loot (RFC-0027).
            self.combat.decay_now(corpse, self.tick);
        }
        self.law.corpse_fell(&self.world, mobile, corpse, self.tick);
        let murderers = self.law.murderers_of(&self.world, mobile, self.tick);
        self.announce_death(fallen, corpse).await;
        self.judge_death(fallen, &murderers, cause).await;
        if fallen.poisoned {
            self.show_poison(mobile).await;
        }
        if let Some(creature) = creature {
            let learners = self.learners(mobile, killer);
            self.guardian_fell(&creature, fallen, &learners).await;
            self.floor_kill(&learners, fallen, corpse).await;
        }
    }

    /// Fills the corpse of the creature `fallen` with its rule's loot (RFC-0023 §8), before
    /// anyone is shown the corpse, so its contents go out with it. The citadel's creatures,
    /// raised by their rift and not by the configuration, loot by the rift's rules, and those of
    /// an echo by its own (`floor1::echo`).
    pub(crate) fn fill_corpse(
        &mut self,
        creature: &Creature,
        fallen: &MobileSnapshot,
        corpse: Serial,
    ) {
        let catalog = &self.config.content.catalog;
        let citadel = crate::rift::citadel_rules(catalog, fallen.facet);
        let echo = &self.floor_content.echo_rules;
        let Some(rule) = loot::rule_of(&self.config.creatures, creature, fallen)
            .or_else(|| loot::rule_of(&citadel, creature, fallen))
            .or_else(|| loot::rule_of(echo, creature, fallen))
        else {
            return;
        };
        let rule = rule.clone();
        for line in &rule.loot {
            self.ensure_builtin_type(&line.item_type);
        }
        let rule = &rule;
        for command in loot::loot_commands(&self.world, rule, corpse, self.tick) {
            if let Err(rejection) = self.apply_command(command.clone()) {
                warn!(?command, ?rejection, "loot not put in the corpse");
            }
        }
    }

    /// Shows a death (RFC-0023 §6). `fallen` is the mobile as it stood before the blow. Who
    /// sees it gets `0xAF`, then the corpse with what it wears (`0x89`, `0x3C`), or a bare black
    /// one when it did not make out who fell (`senses.rs`). A creature is
    /// gone (`0x1D`). A ghost's own player first loses sight of what went into the corpse
    /// (`0x1D`), then gets the corpse, `0x2C`, and is redrawn (`0x20`,
    /// the robe with `0x2E`, `0xA1`) and now sees the ghosts around it; the living who saw it
    /// die lose sight of the ghost (`0x1D`) and other ghosts see it (`0x78`), see
    /// [`Self::sees`]. Everyone who saw it die hears its death cry (`0x54`).
    pub(crate) async fn announce_death(&mut self, fallen: &MobileSnapshot, corpse: Serial) {
        let mobile = fallen.serial;
        let own = self.serial_to_session.get(&mobile).copied();
        let viewers = self.sessions_near(fallen);
        let roll = creatures::mix(u64::from(mobile.raw()) ^ self.tick);
        if let Some(sound) = bodies::death_sound(fallen.body, roll) {
            let cry = ServerPacket::PlaySound {
                sound,
                pos: fallen.pos,
            };
            for &session in &viewers {
                self.send_packet(session, cry.clone()).await;
            }
        }
        for &session in &viewers {
            if Some(session) == own {
                // Its client still holds what it wore and carried: gone before the corpse comes,
                // which brings back what the corpse wears (`0x89`).
                for item in self.world.items_in_container(corpse).unwrap_or_default() {
                    self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                        .await;
                }
            } else if self
                .session_to_serial
                .get(&session)
                .is_some_and(|&viewer| self.is_shown(viewer, mobile))
            {
                self.send_packet(
                    session,
                    ServerPacket::DeathAnimation {
                        killed: mobile,
                        corpse,
                    },
                )
                .await;
            }
            self.note_whose_body(session, mobile, corpse);
            self.send_world_item(session, corpse).await;
        }
        self.combat.corpse_fell(corpse, self.tick);
        let Ok(ghost) = self.world.mobile_snapshot(mobile) else {
            for session in viewers {
                self.take_out_of_view(session, mobile).await;
            }
            return;
        };
        if let Some(session) = own {
            self.send_packet(session, ServerPacket::DeathStatus { action: 2 })
                .await;
            self.send_draw_game_player(session, &ghost).await;
        }
        for &session in &viewers {
            if Some(session) == own {
                continue;
            }
            let sees_ghost = self
                .session_to_serial
                .get(&session)
                .is_some_and(|&viewer| self.could_see(viewer, &ghost));
            if sees_ghost {
                self.send_mobile_incoming(session, mobile).await;
            } else {
                self.take_out_of_view(session, mobile).await;
            }
        }
        self.reshow_ghosts_to(&ghost).await;
        let robe = self
            .world
            .worn_items(mobile)
            .unwrap_or_default()
            .into_iter()
            .find(|worn| worn.layer == Layer::OuterTorso);
        if let Some(robe) = robe {
            self.show_worn_item(mobile, robe.serial).await;
        }
        self.announce_hits(&ghost).await;
    }

    /// Resurrects `mobile` when it is a ghost within [`combat::ANKH_RANGE`] of an ankh or
    /// [`npcs::HEALER_RANGE`] of a healer (RFC-0026 §5), and shows it: the healer's line, then
    /// `0x2C` and `0x20` to its own player, `0x78` to everyone else, then `0xA1`. Its player
    /// no longer sees the ghosts around it that do not manifest (`0x1D`).
    pub(crate) async fn resurrect_near_ankh(&mut self, mobile: Serial) {
        if self.world.dead(mobile).is_none() {
            return;
        }
        let Ok(ghost) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let healer = npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Healer,
            ghost.facet,
            ghost.pos,
            npcs::HEALER_RANGE,
        )
        .first()
        .copied();
        if healer.is_none() && !combat::near_ankh(&self.world, &ghost) {
            return;
        }
        if let Some(healer) = healer {
            self.npc_say(healer, npcs::HEALER_LINE).await;
        }
        if self
            .apply_command(GameCommand::Combat(CombatCmd::Resurrect { mobile }))
            .is_err()
        {
            return;
        }
        let Ok(alive) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let own = self.serial_to_session.get(&mobile).copied();
        if let Some(session) = own {
            self.send_packet(session, ServerPacket::DeathStatus { action: 1 })
                .await;
            self.send_draw_game_player(session, &alive).await;
        }
        for session in self.sessions_that_could_see(&alive) {
            if Some(session) != own {
                self.send_mobile_incoming(session, mobile).await;
            }
        }
        self.reshow_ghosts_to(&alive).await;
        self.announce_hits(&alive).await;
    }

    /// Lets the corpses whose time is up decay (RFC-0023 §6) through `DecayCorpse` commands,
    /// and removes them from view (`0x1D`).
    pub(crate) async fn run_decay(&mut self) {
        let due = self.combat.decayed(&self.world, self.tick);
        for corpse in due {
            let lay = self.world.ground_item(corpse);
            self.law.corpse_gone(corpse);
            if self
                .apply_command(GameCommand::DecayCorpse { item: corpse })
                .is_ok()
                && let Ok(lay) = lay
            {
                self.remove_ground_item_from_view(lay.facet, lay.pos, corpse)
                    .await;
            }
        }
    }
}
