//! Combat and death (RFC-0023): hostility, combatants, hits and vitals, death, corpses,
//! murders and poison.

use super::*;
use crate::components::FIXED_WEIGHT;

impl EcsrWorld {
    /// Adds a **symmetric** `(HostileTo, b)` combat edge between `a` and `b`.
    pub fn set_hostile(&mut self, a: Serial, b: Serial) -> Result<(), EcsrError> {
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        self.relate(a, a_id, RelationKind::HostileTo, b_id);
        Ok(())
    }

    /// Returns `true` if `a` and `b` share a symmetric `HostileTo` relationship.
    pub fn are_hostile(&self, a: Serial, b: Serial) -> Result<bool, EcsrError> {
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        Ok(self.world.entity_from_id(a_id).has((HostileTo::id(), b_id)))
    }

    /// Sets `mobile`'s combatant, the exclusive `(Targeting, target)` pair, or clears it with
    /// `None` (RFC-0023). Setting the combatant it already has records nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` or `target` is not a mobile in this world, if `target` is
    /// `mobile` itself, if `target` has no hits left and is not downed (an execution aims at
    /// a downed explorer), or if `target` is ridden or in a stable.
    pub fn set_combatant(
        &mut self,
        mobile: Serial,
        target: Option<Serial>,
    ) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        if target.is_some() && self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        if target.is_some() && self.downed(mobile).is_some() {
            return Err(DungeonRefusal::Downed(mobile).into());
        }
        let target_id = match target {
            Some(target) if target == mobile => return Err(EcsrError::SelfTarget(mobile)),
            Some(target) => {
                let target_id = self.require_mobile(target)?;
                self.require_out(target)?;
                // A downed explorer has no hits but can still be aimed at, to be executed
                // (RFC-0033 §6.1).
                if self.vitals_of(target)?.hits == 0 && self.downed(target).is_none() {
                    return Err(EcsrError::NoHitsLeft(target));
                }
                if self.mobile_snapshot(target)?.notoriety == Notoriety::Invulnerable {
                    return Err(EcsrError::Invulnerable(target));
                }
                Some(target_id)
            }
            None => None,
        };
        if self.combatant(mobile) == target {
            return Ok(());
        }
        self.unrelate_all(mobile, id, RelationKind::Targeting);
        if let Some(target_id) = target_id {
            self.relate(mobile, id, RelationKind::Targeting, target_id);
        }
        Ok(())
    }

    /// The mobile `mobile` is fighting, if any (RFC-0023).
    #[must_use]
    pub fn combatant(&self, mobile: Serial) -> Option<Serial> {
        let id = self.by_serial.get(&mobile).copied()?;
        let target = self.world.entity_from_id(id).target(Targeting::id(), 0)?;
        self.serial_of(target.id())
    }

    /// Every mobile that has a combatant, with it, sorted by the fighter's serial. Its cost
    /// follows the number of fighters, not the number of mobiles.
    #[must_use]
    pub fn combatants(&self) -> Vec<(Serial, Serial)> {
        let mut fighters = Vec::new();
        self.queries
            .fighters
            .each_entity(|entity, serial| fighters.push((serial.0, entity.id())));
        let mut out: Vec<_> = fighters
            .into_iter()
            .filter_map(|(serial, id)| {
                let target = self.world.entity_from_id(id).target(Targeting::id(), 0)?;
                Some((serial, self.serial_of(target.id())?))
            })
            .collect();
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Sets `mobile`'s current hits, capped at its max, as its own [`Vitals`] (RFC-0023).
    /// Returns the vitals it now has.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_hits(&mut self, mobile: Serial, hits: u16) -> Result<Vitals, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let mut vitals = self.vitals_of(mobile)?;
        vitals.hits = hits.min(vitals.hits_max);
        self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        Ok(vitals)
    }

    /// Sets all of `mobile`'s pools as its own [`Vitals`], each current value capped at its
    /// max. Returns the vitals it now has.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_vitals(&mut self, mobile: Serial, vitals: Vitals) -> Result<Vitals, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let vitals = Vitals {
            hits: vitals.hits.min(vitals.hits_max),
            stam: vitals.stam.min(vitals.stam_max),
            mana: vitals.mana.min(vitals.mana_max),
            ..vitals
        };
        self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        Ok(vitals)
    }

    /// Gives `mobile` back `hits`, `stam` and `mana`, each capped at its max, as its own
    /// [`Vitals`] (regeneration, RFC-0023 §7). Returns the vitals it now has; a gain that
    /// changes nothing records nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world, is a ghost, or lies knocked
    /// out: nothing comes back to it until it wakes (RFC-0043 §3).
    pub fn regenerate(
        &mut self,
        mobile: Serial,
        hits: u16,
        stam: u16,
        mana: u16,
    ) -> Result<Vitals, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        if self.downed(mobile).is_some() {
            return Err(DungeonRefusal::Downed(mobile).into());
        }
        let before = self.vitals_of(mobile)?;
        let mut vitals = before;
        vitals.hits = before.hits.saturating_add(hits).min(before.hits_max);
        vitals.stam = before.stam.saturating_add(stam).min(before.stam_max);
        vitals.mana = before.mana.saturating_add(mana).min(before.mana_max);
        if vitals != before {
            self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        }
        Ok(vitals)
    }

    /// Takes `stam` from `mobile`'s stamina, floored at 0 (walking overloaded, RFC-0025 §2).
    /// Returns the vitals it now has; a loss that changes nothing records nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world, or is a ghost.
    pub fn tire(&mut self, mobile: Serial, stam: u16) -> Result<Vitals, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let before = self.vitals_of(mobile)?;
        let vitals = Vitals {
            stam: before.stam.saturating_sub(stam),
            ..before
        };
        if vitals != before {
            self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        }
        Ok(vitals)
    }

    /// Kills `mobile` where it stands (RFC-0023 §6) and returns its corpse: a [`CORPSE_GRAPHIC`]
    /// item on the ground, named after it, whose amount is its body and whose hue is its skin.
    /// What it holds goes back first; its combatant and every combatant aimed at it are
    /// cleared.
    ///
    /// A creature goes into the corpse whole: what it wears moves in and the creature is
    /// despawned. Any other mobile becomes a ghost: what it wears but hair and backpack moves
    /// into the corpse, the backpack is emptied into it, [`Dead`] keeps the living body and hue,
    /// the body turns to a ghost's (`0x192` male, `0x193` female), hits drop to 0, war mode
    /// ends and a death robe is put on.
    ///
    /// # Errors
    /// [`EcsrError::Dead`] for a ghost, or an error if `mobile` is not a mobile on a facet.
    pub fn kill(&mut self, mobile: Serial) -> Result<Serial, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        if self.mount_of(mobile).is_some() {
            self.dismount(mobile)?;
        }
        self.end_holds_of(mobile);
        let fallen = self.mobile_snapshot(mobile)?;
        if self.held_item(mobile).is_some() {
            self.rollback_held_item(mobile)?;
        }
        for (attacker, defender) in self.combatants() {
            if attacker == mobile || defender == mobile {
                self.set_combatant(attacker, None)?;
            }
        }
        let corpse = self.spawn_item(
            format!("{CORPSE_NAME_PREFIX}{}", fallen.name),
            None,
            Some(CORPSE_GRAPHIC),
        )?;
        let corpse_id = self.lookup_id(corpse)?;
        self.set_component(
            corpse,
            corpse_id,
            SnapshotComponent::Amount(Amount(fallen.body)),
        );
        self.set_component(corpse, corpse_id, SnapshotComponent::Hue(Hue(fallen.hue)));
        self.place_item_on_ground(corpse, fallen.facet, fallen.pos)?;
        let creature = self.creature(mobile).is_some();
        // Serial order (`equipped_items`), so a replayed death moves items in the same order.
        for (item, layer) in self.equipped_items(mobile)? {
            match layer {
                Layer::Hair | Layer::FacialHair | Layer::Bank if !creature => {}
                Layer::Backpack if !creature => {
                    for carried in self.items_in_container(item)? {
                        self.put_in_container(carried, corpse)?;
                    }
                }
                Layer::Backpack => self.put_in_container(item, corpse)?,
                _ => {
                    self.put_in_container(item, corpse)?;
                    // The corpse still wears it, so clients draw it on the body (`0x89`).
                    let item_id = self.lookup_id(item)?;
                    self.set_component(
                        item,
                        item_id,
                        SnapshotComponent::EquipSlot(EquipSlot(layer)),
                    );
                }
            }
        }
        if creature {
            self.despawn(mobile)?;
            return Ok(corpse);
        }
        self.set_component(
            mobile,
            id,
            SnapshotComponent::Dead(Dead {
                body: fallen.body,
                hue: fallen.hue,
            }),
        );
        self.set_body(mobile, ghost_body(fallen.body), fallen.hue)?;
        self.set_hits(mobile, 0)?;
        self.cure(mobile)?;
        if fallen.war_mode {
            self.set_war_mode(mobile, false)?;
        }
        self.reveal(mobile)?;
        self.spawn_worn(
            mobile,
            "a death robe",
            Layer::OuterTorso,
            DEATH_ROBE_GRAPHIC,
            0,
        )?;
        Ok(corpse)
    }

    /// How strong the poison in `mobile` is, `0` (Lesser) to [`POISON_LEVEL_MAX`] (Lethal), or
    /// `None` when it is not poisoned or not a mobile.
    #[must_use]
    pub fn poison_of(&self, mobile: Serial) -> Option<u8> {
        let id = self.require_mobile(mobile).ok()?;
        let view = self.world.entity_from_id(id);
        if !view.owns(Poisoned::id()) {
            return None;
        }
        view.try_get::<&Poisoned>(|p| p.level)
    }

    /// Poisons `mobile` at `level`, capped at [`POISON_LEVEL_MAX`], in place of any poison it
    /// had. Returns whether anything changed. Which poison may replace which is the shard's
    /// rule (basic parity front 12).
    ///
    /// # Errors
    /// [`EcsrError::Dead`] for a ghost, or an error if `mobile` is not a mobile.
    pub fn poison(&mut self, mobile: Serial, level: u8) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let level = level.min(POISON_LEVEL_MAX);
        if self.poison_of(mobile) == Some(level) {
            return Ok(false);
        }
        self.set_component(mobile, id, SnapshotComponent::Poisoned(Poisoned { level }));
        Ok(true)
    }

    /// Takes the poison out of `mobile`. Returns whether it was poisoned.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn cure(&mut self, mobile: Serial) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.poison_of(mobile).is_none() {
            return Ok(false);
        }
        self.remove_component(mobile, id, ComponentKind::Poisoned);
        Ok(true)
    }

    /// Every poisoned mobile, by serial: what the poison planner starts from after a restart.
    #[must_use]
    pub fn poisoned(&self) -> Vec<Serial> {
        let mut out = Vec::new();
        self.queries.poisoned.each(|(serial, _)| out.push(serial.0));
        out.sort_unstable();
        out
    }

    /// The living body and hue a ghost keeps, or `None` for the living.
    #[must_use]
    pub fn dead(&self, mobile: Serial) -> Option<Dead> {
        let id = self.by_serial.get(&mobile).copied()?;
        let view = self.world.entity_from_id(id);
        // Asked of everyone in view of every step, and nearly nobody is.
        if !view.owns(Dead::id()) {
            return None;
        }
        view.try_get::<&Dead>(|d| *d)
    }

    /// Brings a ghost back to life (RFC-0023 §6): its living body and hue come back from
    /// [`Dead`] and its hits are set to `hits`, capped at its maximum and at least 1. The death
    /// robe stays on.
    ///
    /// # Errors
    /// [`EcsrError::NotDead`] for a living mobile, a refusal for one dead for good (RFC-0033
    /// §6.3), or an error if `mobile` is not a mobile.
    pub fn resurrect(&mut self, mobile: Serial, hits: u16) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let dead = self.dead(mobile).ok_or(EcsrError::NotDead(mobile))?;
        if self.permadead(mobile).is_some() {
            return Err(DungeonRefusal::Permadead(mobile).into());
        }
        self.set_body(mobile, dead.body, dead.hue)?;
        self.remove_component(mobile, id, ComponentKind::Dead);
        self.set_hits(mobile, hits.max(1))?;
        Ok(())
    }

    /// Despawns a corpse (RFC-0023 §6), or a fixture the shard laid, a thing of
    /// [`FIXED_WEIGHT`] (an ore vein, RFC-0044), and everything in it, in serial order.
    ///
    /// # Errors
    /// [`EcsrError::NotACorpse`] for any other item, or an error if `item` is not an item.
    pub fn decay_corpse(&mut self, item: Serial) -> Result<(), EcsrError> {
        let stack = self.item_stack(item)?;
        if stack.graphic != CORPSE_GRAPHIC && stack.weight != FIXED_WEIGHT {
            return Err(EcsrError::NotACorpse(item));
        }
        self.despawn_with_contents(item)
    }

    /// Every corpse in the world, by serial.
    #[must_use]
    pub fn corpses(&self) -> Vec<Serial> {
        let mut corpses = Vec::new();
        self.queries.item_bodies.each(|(serial, body)| {
            if body.0 == CORPSE_GRAPHIC {
                corpses.push(serial.0);
            }
        });
        corpses.sort_unstable();
        corpses
    }

    /// Every mobile with a pool (hits, stamina or mana) below its max, sorted by serial: what
    /// regeneration starts from after a restart (RFC-0023 §7).
    #[must_use]
    pub fn wearied(&self) -> Vec<Serial> {
        let mut out = Vec::new();
        self.queries.mobile_vitals.each(|(serial, vitals)| {
            if vitals.hits < vitals.hits_max
                || vitals.stam < vitals.stam_max
                || vitals.mana < vitals.mana_max
            {
                out.push(serial.0);
            }
        });
        out.sort_unstable();
        out
    }

    /// How many murders `mobile` was reported for (RFC-0027 §4): `0` for a mobile with none or
    /// for an unknown serial.
    #[must_use]
    pub fn murders(&self, mobile: Serial) -> u16 {
        self.by_serial.get(&mobile).copied().map_or(0, |id| {
            self.world
                .entity_from_id(id)
                .try_get::<&Murders>(|m| m.count)
                .unwrap_or(0)
        })
    }

    /// Counts one more murder against `mobile` (RFC-0027 §4) and returns its new count, which
    /// stops at `u16::MAX`.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn count_murder(&mut self, mobile: Serial) -> Result<u16, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let count = self.murders(mobile).saturating_add(1);
        self.set_component(mobile, id, SnapshotComponent::Murders(Murders { count }));
        Ok(count)
    }
}
