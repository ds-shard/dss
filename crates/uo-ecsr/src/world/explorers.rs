//! Explorers (RFC-0033 §3, §6): Dungeon-and-Stone progression, the three knockout charges,
//! `Downed`, `Permadead`, the execution cooldown, and first kills per species.
//!
//! Every change here is a world fact; the shard's rules (when a fall happens, how long a body
//! stays down, how much experience a kill is worth) arrive as arguments, so a replayed command
//! does the same thing.

use super::*;
use crate::command::UnitsTaken;
use crate::components::{
    Downed, ExecuteCooldown, ExplorerProgress, FirstKill, MagicStone, Permadead, SpeciesKills,
    temple_fee,
};

/// Why the world refuses a Dungeon-and-Stone change (RFC-0033).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DungeonRefusal {
    /// The mobile is knocked out, so it cannot act or fall again.
    #[error("{0} is down")]
    Downed(Serial),
    /// Only a knocked-out mobile is revived or executed.
    #[error("{0} is not down")]
    NotDowned(Serial),
    /// The mobile is dead for good.
    #[error("{0} is dead for good")]
    Permadead(Serial),
    /// The victim was executed too recently.
    #[error("{victim} cannot be executed before tick {until_tick}")]
    ExecuteCooldown {
        /// The downed victim.
        victim: Serial,
        /// First tick it can be executed again.
        until_tick: u64,
    },
    /// A mobile wakes by itself only from its wake tick on.
    #[error("{mobile} cannot wake before tick {wake_tick}")]
    TooSoonToWake {
        /// The downed mobile.
        mobile: Serial,
        /// Its wake tick.
        wake_tick: u64,
    },
    /// A fall cannot end before it starts.
    #[error("wake tick {wake_tick} is before tick {now}")]
    WakeInThePast {
        /// The asked wake tick.
        wake_tick: u64,
        /// The current tick.
        now: u64,
    },
    /// The temple asks another fee.
    #[error("{mobile} owes the temple {fee} magic stones, not {asked}")]
    TempleFee {
        /// The explorer.
        mobile: Serial,
        /// What the temple asks now.
        fee: u32,
        /// What was offered.
        asked: u32,
    },
    /// A blacksmith works metal alone (RFC-0043 §4).
    #[error("{0} is not metal")]
    NotMetal(Serial),
    /// The gear has lost nothing to mend.
    #[error("{0} is whole")]
    NotWorn(Serial),
    /// The blacksmith asks another price.
    #[error("mending {item} costs {fee} magic stones, not {asked}")]
    RepairFee {
        /// The gear.
        item: Serial,
        /// What mending it costs now.
        fee: u32,
        /// What was offered.
        asked: u32,
    },
    /// A pile paid is not magic stones.
    #[error("{0} is not a magic stone")]
    NotAStone(Serial),
    /// The stones paid do not add up to the fee.
    #[error("{paid} magic stones paid for a fee of {fee}")]
    StonesShort {
        /// Stones handed over.
        paid: u32,
        /// The fee.
        fee: u32,
    },
    /// The mobile is already an explorer.
    #[error("{0} is already an explorer")]
    AlreadyExplorer(Serial),
    /// The explorer is resting at an inn already.
    #[error("{0} is resting already")]
    AlreadyResting(Serial),
    /// The mobile is not resting at an inn.
    #[error("{0} is not resting")]
    NotResting(Serial),
    /// The mobile is not an explorer.
    #[error("{0} is not an explorer")]
    NotAnExplorer(Serial),
    /// The explorer already holds full soul power.
    #[error("{0} has full soul power")]
    SoulPowerFull(Serial),
    /// The explorer already holds every knockout charge it can.
    #[error("{0} has every knockout charge")]
    ChargesFull(Serial),
    /// The explorer's first kill of this species is already recorded.
    #[error("{explorer} already killed a {species}")]
    FirstKillRecorded {
        /// The explorer.
        explorer: Serial,
        /// The species prefab.
        species: String,
    },
    /// A Labyrinth cycle is running; the next waits for it to end.
    #[error("Labyrinth cycle {0} is still running")]
    CycleRunning(u64),
    /// A new cycle must come after every cycle before it.
    #[error("cycle {cycle_id} is not after the last cycle, {last}")]
    CycleNotNew {
        /// The asked cycle.
        cycle_id: u64,
        /// The last cycle so far.
        last: u64,
    },
    /// No Labyrinth cycle is running.
    #[error("no Labyrinth cycle is running")]
    NoCycle,
    /// Floor numbers count from 1, one facet each.
    #[error("the Labyrinth has no floor {0}")]
    NoSuchFloor(u8),
    /// The facet is not a Labyrinth floor.
    #[error("{0:?} is not a Labyrinth floor")]
    NotAFloor(Facet),
    /// A floor is expelled at its expulsion tick, not before.
    #[error("{facet:?} closes only at tick {expulsion_tick}")]
    TooSoonToExpel {
        /// The floor's facet.
        facet: Facet,
        /// Its expulsion tick.
        expulsion_tick: u64,
    },
    /// The entity is not a portal.
    #[error("{0} is not a portal")]
    NotAPortal(Serial),
    /// The portal lets nobody through now.
    #[error("portal {0} is closed")]
    PortalClosed(Serial),
    /// The portal is already open, or already closed.
    #[error("portal {portal} is already {}", if *open { "open" } else { "closed" })]
    PortalAlready {
        /// The portal.
        portal: Serial,
        /// The state asked.
        open: bool,
    },
    /// The explorer already came through a plaza portal this cycle.
    #[error("{mobile} already entered cycle {cycle_id}")]
    AlreadyEntered {
        /// The explorer.
        mobile: Serial,
        /// The running cycle.
        cycle_id: u64,
    },
    /// Only an explorer who entered the running cycle goes down or into a rift.
    #[error("{0} has not entered the running cycle")]
    NotInCycle(Serial),
    /// A lower floor still holds those an earlier cycle sent down: its ways down open only once
    /// it is expelled (RFC-0033 §2.2).
    #[error("{facet:?} is held until tick {expulsion_tick}")]
    FloorHeld {
        /// The lower floor's facet.
        facet: Facet,
        /// When its earlier cycle expels it.
        expulsion_tick: u64,
    },
    /// The prefab is not an essence kind.
    #[error("{0} is not an essence kind")]
    NotAnEssenceKind(String),
    /// Only an essence lying on the ground is absorbed.
    #[error("{0} is not an essence on the ground")]
    NotAnEssenceDrop(Serial),
    /// An essence fades at its fade tick, not before.
    #[error("essence {essence} fades only at tick {expires_tick}")]
    TooSoonToFade {
        /// The essence.
        essence: Serial,
        /// Its fade tick.
        expires_tick: u64,
    },
    /// The explorer holds as many essences as its level allows.
    #[error("{explorer} holds {places} essences already")]
    EssencePlacesFull {
        /// The explorer.
        explorer: Serial,
        /// Its essence places: its level.
        places: u8,
    },
    /// The explorer's soul power cannot pay for the essence.
    #[error("{explorer} needs {needed} soul power and has {left}")]
    SoulPowerShort {
        /// The explorer.
        explorer: Serial,
        /// The essence's soul cost.
        needed: u16,
        /// Its soul power left.
        left: u16,
    },
    /// The explorer does not hold that essence.
    #[error("{explorer} does not hold essence {essence}")]
    NotHeld {
        /// The explorer.
        explorer: Serial,
        /// The essence.
        essence: Serial,
    },
    /// Taming moves by a positive step and stops at its most.
    #[error("essence {essence} of {explorer} cannot be tamed further by that")]
    TamingStill {
        /// The explorer.
        explorer: Serial,
        /// The essence.
        essence: Serial,
    },
    /// A rift already stands open; the next waits for it to close.
    #[error("rift {0} is still open")]
    RiftOpen(Serial),
    /// The entity is not a rift.
    #[error("{0} is not a rift")]
    NotARift(Serial),
    /// The entity is not a polity's collective.
    #[error("{0} is not a polity")]
    NotAPolity(Serial),
    /// Only an explorer is assessed the annual tax, and never for nothing.
    #[error("{resident} cannot be assessed {amount}")]
    NotTaxed {
        /// Who was to be taxed.
        resident: Serial,
        /// The amount.
        amount: u32,
    },
    /// A payment must be more than nothing and no more than what is owed.
    #[error("{resident} owes {owed}, not {amount}")]
    TaxNotOwed {
        /// The payer.
        resident: Serial,
        /// What it owes.
        owed: u32,
        /// What it paid.
        amount: u32,
    },
    /// The essence active slot is out of range, empty, or locked for non-guardian essences.
    #[error("essence {essence} of {explorer} has no active in slot {slot}")]
    InvalidEssenceSlot {
        /// The explorer.
        explorer: Serial,
        /// The essence.
        essence: Serial,
        /// Requested active slot index.
        slot: u8,
    },
    /// An offensive essence active needs a mobile target.
    #[error("essence {essence} of {explorer} needs a target")]
    EssenceCastTargetRequired {
        /// The explorer.
        explorer: Serial,
        /// The essence.
        essence: Serial,
    },
    /// The target cannot be hit by an essence active (dead, permadead, with no hits left,
    /// or logged out).
    #[error("{target} cannot be targeted by {explorer}'s essence")]
    EssenceCastInvalidTarget {
        /// The explorer.
        explorer: Serial,
        /// The invalid target.
        target: Serial,
    },
    /// The item is not a fragment stone.
    #[error("{0} is not a fragment stone")]
    NotAFragmentStone(Serial),
    /// The fragment stone has no reading left.
    #[error("fragment stone {0} is spent")]
    StoneSpent(Serial),
    /// The reader does not carry the stone.
    #[error("{mobile} does not carry {item}")]
    NotCarried {
        /// The reader.
        mobile: Serial,
        /// The stone.
        item: Serial,
    },
    /// A reading starts after the stone's reach back and not after now.
    #[error("tick {target_tick} is outside ticks {earliest}..={now}")]
    BeyondLookback {
        /// The tick asked.
        target_tick: u64,
        /// The oldest tick the stone reaches.
        earliest: u64,
        /// The tick of the reading.
        now: u64,
    },
}

/// What a fall or an execution left a mobile as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnockoutOutcome {
    /// Down, with this many knockout charges left.
    Downed {
        /// Charges left after this one.
        charges_left: u8,
    },
    /// Dead for good.
    Permadead,
}

/// Gives the explorer relations their Flecs traits; `EcsrWorld::new` calls it once. Kill
/// records are dense (every explorer against every species), so they never fragment tables.
pub(super) fn register_components(world: &World) {
    world.component::<FirstKill>().add(flecs::DontFragment);
    world.component::<SpeciesKills>().add(flecs::DontFragment);
}

impl EcsrWorld {
    /// The explorer progression of `mobile`: its own, or [`ExplorerProgress::NEW`] when it has
    /// none yet.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn explorer_progress(&self, mobile: Serial) -> Result<ExplorerProgress, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let view = self.world.entity_from_id(id);
        if !view.owns(ExplorerProgress::id()) {
            return Ok(ExplorerProgress::NEW);
        }
        Ok(view
            .try_get::<&ExplorerProgress>(|p| *p)
            .unwrap_or(ExplorerProgress::NEW))
    }

    /// Whether `item` is a magic stone, its own or its type's.
    #[must_use]
    pub fn is_magic_stone(&self, item: Serial) -> bool {
        self.by_serial.get(&item).is_some_and(|&id| {
            self.world
                .entity_from_id(id)
                .try_get::<&MagicStone>(|_| ())
                .is_some()
        })
    }

    /// Whether `mobile` is an enlisted explorer: one a lethal blow knocks out instead of
    /// killing (RFC-0033 §6). `false` for anything that is not a mobile.
    #[must_use]
    pub fn is_explorer(&self, mobile: Serial) -> bool {
        self.require_mobile(mobile)
            .is_ok_and(|id| self.world.entity_from_id(id).owns(ExplorerProgress::id()))
    }

    /// Enlists `mobile` as an explorer with [`ExplorerProgress::NEW`] (RFC-0033 §6).
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile, is a ghost or dead for good, or already is an
    /// explorer.
    pub fn enlist_explorer(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        let id = self.require_standing(mobile)?;
        if self.is_explorer(mobile) {
            return Err(DungeonRefusal::AlreadyExplorer(mobile).into());
        }
        self.set_component(
            mobile,
            id,
            SnapshotComponent::ExplorerProgress(ExplorerProgress::NEW),
        );
        Ok(())
    }

    /// Since when `mobile` is knocked out and when it may wake, or `None` when it stands.
    #[must_use]
    pub fn downed(&self, mobile: Serial) -> Option<Downed> {
        let view = self.world.entity_from_id(self.require_mobile(mobile).ok()?);
        if !view.owns(Downed::id()) {
            return None;
        }
        view.try_get::<&Downed>(|d| *d)
    }

    /// When and by whom `mobile` died for good, or `None` while it lives.
    #[must_use]
    pub fn permadead(&self, mobile: Serial) -> Option<Permadead> {
        let view = self.world.entity_from_id(self.require_mobile(mobile).ok()?);
        if !view.owns(Permadead::id()) {
            return None;
        }
        view.try_get::<&Permadead>(|p| *p)
    }

    /// Until when `mobile` cannot be executed, if it ever was.
    #[must_use]
    pub fn execute_cooldown(&self, mobile: Serial) -> Option<ExecuteCooldown> {
        let view = self.world.entity_from_id(self.require_mobile(mobile).ok()?);
        if !view.owns(ExecuteCooldown::id()) {
            return None;
        }
        view.try_get::<&ExecuteCooldown>(|c| *c)
    }

    /// Every knocked-out mobile, by serial: what the wake planner starts from after a restart.
    #[must_use]
    pub fn downed_mobiles(&self) -> Vec<Serial> {
        let mut out = Vec::new();
        self.queries.downed.each(|(serial, _)| out.push(serial.0));
        out.sort_unstable();
        out
    }

    /// Whether `explorer` has killed one of `species` (a prefab name).
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile or no prefab is named `species`.
    pub fn has_first_kill(&self, explorer: Serial, species: &str) -> Result<bool, EcsrError> {
        let id = self.require_mobile(explorer)?;
        let species_id = self.require_species(species)?;
        Ok(self
            .world
            .entity_from_id(id)
            .has((FirstKill::id(), species_id)))
    }

    /// How many of `species` (a prefab name) `explorer` has killed.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile or no prefab is named `species`.
    pub fn species_kills(&self, explorer: Serial, species: &str) -> Result<u32, EcsrError> {
        let id = self.require_mobile(explorer)?;
        let species_id = self.require_species(species)?;
        Ok(self.species_kills_of(id, species_id))
    }

    /// The species `explorer` has killed at least once, by name: its bestiary.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile.
    pub fn first_kills(&self, explorer: Serial) -> Result<Vec<String>, EcsrError> {
        let id = self.require_mobile(explorer)?;
        Ok(self
            .species_targets(id, RelationKind::FirstKill)
            .into_iter()
            .map(|(name, _)| name)
            .collect())
    }

    /// How many of each species `explorer` has killed, by species name.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile.
    pub fn species_kill_counts(&self, explorer: Serial) -> Result<Vec<(String, u32)>, EcsrError> {
        let id = self.require_mobile(explorer)?;
        // Flecs reports a non-fragmenting pair that carries data through queries, not
        // `target()`: the same path `snapshot` takes.
        let mut counts = Vec::new();
        self.world
            .query::<()>()
            .with((SpeciesKills::id(), flecs::Wildcard::ID))
            .set_src(id)
            .build()
            .run(|mut it| {
                while it.next() {
                    let species_id = it.pair(0).second_id().id();
                    let count = it.field_at::<SpeciesKills>(0, 0usize).0;
                    if let Some(RelationTarget::Prefab(name)) = self.relation_target_of(species_id)
                    {
                        counts.push((name, count));
                    }
                }
            });
        counts.sort();
        Ok(counts)
    }

    /// Knocks `mobile` out at tick `now` (RFC-0033 §6.1): with a charge left it spends one and
    /// lies `Downed` until `wake_tick`, free of any poison (RFC-0043 §3); with none it dies for
    /// good, `cause` recorded as its killer.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile, is a ghost, is already down or dead for good, or
    /// `wake_tick` is before `now`.
    pub fn knock_out(
        &mut self,
        mobile: Serial,
        cause: Option<Serial>,
        now: u64,
        wake_tick: u64,
    ) -> Result<KnockoutOutcome, EcsrError> {
        let id = self.require_standing(mobile)?;
        if wake_tick < now {
            return Err(DungeonRefusal::WakeInThePast { wake_tick, now }.into());
        }
        let mut progress = self.explorer_progress(mobile)?;
        if progress.knockout_charges == 0 {
            self.die_for_good(mobile, id, now, cause)?;
            return Ok(KnockoutOutcome::Permadead);
        }
        progress.knockout_charges -= 1;
        progress.fell_in_cycle = progress.cycles_entered;
        self.set_component(mobile, id, SnapshotComponent::ExplorerProgress(progress));
        self.set_component(
            mobile,
            id,
            SnapshotComponent::Downed(Downed {
                since_tick: now,
                wake_tick,
            }),
        );
        self.cure(mobile)?;
        self.end_holds_of(mobile);
        // Whoever fought it lets go, and it lets go of its own fight (RFC-0033 §6.1).
        for (attacker, defender) in self.combatants() {
            if attacker == mobile || defender == mobile {
                self.set_combatant(attacker, None)?;
            }
        }
        Ok(KnockoutOutcome::Downed {
            charges_left: progress.knockout_charges,
        })
    }

    /// Gets a downed `mobile` back on its feet at tick `now`: `rescuer` revives it, or it wakes
    /// by itself (`rescuer` is `mobile`) from its wake tick on.
    ///
    /// # Errors
    /// An error if `mobile` is not down, wakes by itself too soon, or `rescuer` cannot act.
    pub fn revive_downed(
        &mut self,
        mobile: Serial,
        rescuer: Serial,
        now: u64,
    ) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let downed = self
            .downed(mobile)
            .ok_or(DungeonRefusal::NotDowned(mobile))?;
        if rescuer == mobile {
            if now < downed.wake_tick {
                return Err(DungeonRefusal::TooSoonToWake {
                    mobile,
                    wake_tick: downed.wake_tick,
                }
                .into());
            }
        } else {
            self.require_standing(rescuer)?;
        }
        self.remove_component(mobile, id, ComponentKind::Downed);
        if self.vitals_of(mobile)?.hits == 0 {
            self.set_hits(mobile, 1)?;
        }
        Ok(())
    }

    /// `attacker` executes the downed `victim` at tick `now` (RFC-0033 §6.1): it drains exactly
    /// one knockout charge and nobody may execute the victim again before `cooldown_until`; a
    /// victim with no charge left dies for good.
    ///
    /// # Errors
    /// An error if either is not a mobile, they are the same, `attacker` cannot act, `victim`
    /// is not down, or its cooldown has not run out.
    pub fn execute_downed(
        &mut self,
        attacker: Serial,
        victim: Serial,
        now: u64,
        cooldown_until: u64,
    ) -> Result<KnockoutOutcome, EcsrError> {
        let victim_id = self.require_mobile(victim)?;
        if attacker == victim {
            return Err(EcsrError::SelfTarget(attacker));
        }
        self.require_standing(attacker)?;
        if self.downed(victim).is_none() {
            return Err(DungeonRefusal::NotDowned(victim).into());
        }
        if let Some(cooldown) = self.execute_cooldown(victim)
            && cooldown.until_tick > now
        {
            return Err(DungeonRefusal::ExecuteCooldown {
                victim,
                until_tick: cooldown.until_tick,
            }
            .into());
        }
        let mut progress = self.explorer_progress(victim)?;
        if progress.knockout_charges == 0 {
            self.die_for_good(victim, victim_id, now, Some(attacker))?;
            return Ok(KnockoutOutcome::Permadead);
        }
        progress.knockout_charges -= 1;
        self.set_component(
            victim,
            victim_id,
            SnapshotComponent::ExplorerProgress(progress),
        );
        self.set_component(
            victim,
            victim_id,
            SnapshotComponent::ExecuteCooldown(ExecuteCooldown {
                until_tick: cooldown_until,
            }),
        );
        Ok(KnockoutOutcome::Downed {
            charges_left: progress.knockout_charges,
        })
    }

    /// Gives `mobile` back one knockout charge (RFC-0033 §6.2): an inn's rest when `fee` is
    /// `0` and `paid` is empty, or the temple's when `fee` is [`temple_fee`] of its earlier
    /// temple recoveries and `paid` names magic stone piles it carries that add up to it (the
    /// stones are taken). Returns the charges it now has.
    ///
    /// # Errors
    /// An error if `mobile` cannot act or already holds every charge, the fee is not the
    /// temple's, or the piles are not its magic stones adding up to the fee.
    pub fn recover_knockout_charge(
        &mut self,
        mobile: Serial,
        fee: u32,
        paid: &[UnitsTaken],
    ) -> Result<u8, EcsrError> {
        let id = self.require_standing(mobile)?;
        let mut progress = self.explorer_progress(mobile)?;
        if progress.knockout_charges >= progress.knockout_max {
            return Err(DungeonRefusal::ChargesFull(mobile).into());
        }
        if fee > 0 || !paid.is_empty() {
            self.pay_temple(mobile, progress.temple_recoveries, fee, paid)?;
            progress.temple_recoveries = progress.temple_recoveries.saturating_add(1);
        }
        progress.knockout_charges += 1;
        self.set_component(mobile, id, SnapshotComponent::ExplorerProgress(progress));
        Ok(progress.knockout_charges)
    }

    /// The temple takes `essence` out of `explorer` and destroys it (RFC-0043 §1): `fee` is
    /// [`temple_fee`] of the essences it took from this explorer before, and `paid` names magic
    /// stone piles it carries that add up to it (the stones are taken).
    ///
    /// # Errors
    /// An error if `explorer` cannot act or does not hold `essence`, the fee is not the
    /// temple's, or the piles are not its magic stones adding up to the fee.
    pub fn pay_to_remove_essence(
        &mut self,
        explorer: Serial,
        essence: Serial,
        fee: u32,
        paid: &[UnitsTaken],
    ) -> Result<(), EcsrError> {
        let id = self.require_standing(explorer)?;
        self.require_held(explorer, essence)?;
        let mut progress = self.explorer_progress(explorer)?;
        self.pay_temple(explorer, progress.essences_removed, fee, paid)?;
        progress.essences_removed = progress.essences_removed.saturating_add(1);
        self.set_component(explorer, id, SnapshotComponent::ExplorerProgress(progress));
        self.remove_essence(explorer, essence)
    }

    /// `mobile` pays the temple's `fee` for a service it had `earlier` times, with the magic
    /// stones `paid`. Nothing changes on a refusal.
    fn pay_temple(
        &mut self,
        mobile: Serial,
        earlier: u16,
        fee: u32,
        paid: &[UnitsTaken],
    ) -> Result<(), EcsrError> {
        let asked = temple_fee(earlier);
        if fee != asked {
            return Err(DungeonRefusal::TempleFee {
                mobile,
                fee: asked,
                asked: fee,
            }
            .into());
        }
        self.take_stones(mobile, fee, paid)
    }

    /// Records `explorer`'s first kill of `species` (a prefab name) and gives it `xp`. Returns
    /// its experience after.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile or is dead for good, no prefab is named
    /// `species`, or the first kill is already recorded.
    pub fn record_first_kill(
        &mut self,
        explorer: Serial,
        species: &str,
        xp: u32,
    ) -> Result<u32, EcsrError> {
        let id = self.require_earning(explorer)?;
        let species_id = self.require_species(species)?;
        if self
            .world
            .entity_from_id(id)
            .has((FirstKill::id(), species_id))
        {
            return Err(DungeonRefusal::FirstKillRecorded {
                explorer,
                species: species.to_string(),
            }
            .into());
        }
        self.relate(explorer, id, RelationKind::FirstKill, species_id);
        self.award_xp(explorer, xp)
    }

    /// Counts one more kill of `species` (a prefab name) by `explorer`. Returns the new count.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile or is dead for good, or no prefab is named
    /// `species`.
    pub fn count_species_kill(
        &mut self,
        explorer: Serial,
        species: &str,
    ) -> Result<u32, EcsrError> {
        let id = self.require_earning(explorer)?;
        let species_id = self.require_species(species)?;
        let count = self.species_kills_of(id, species_id).saturating_add(1);
        self.relate_with_data(
            explorer,
            id,
            RelationKind::SpeciesKills,
            species_id,
            Some(RelationData::SpeciesKills(count)),
        );
        Ok(count)
    }

    /// Adds `xp` to `explorer`'s experience (saturating), and with it the levels it is worth
    /// ([`xp_for_level`](crate::components::xp_for_level)). Returns its experience after; giving
    /// nothing changes nothing.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile or is dead for good.
    pub fn award_xp(&mut self, explorer: Serial, xp: u32) -> Result<u32, EcsrError> {
        let id = self.require_earning(explorer)?;
        let progress = self.explorer_progress(explorer)?;
        if xp == 0 {
            return Ok(progress.xp);
        }
        let progress = progress.earning(xp);
        self.set_component(explorer, id, SnapshotComponent::ExplorerProgress(progress));
        Ok(progress.xp)
    }

    /// Restores up to `amount` soul power to `explorer`, clamped to its `soul_power_max`
    /// (RFC-0033 §3.1, §7 front 15). Returns its soul power after.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile, cannot act (ghost, downed or dead for good),
    /// does not own [`ExplorerProgress`], or already holds full soul power.
    pub fn restore_soul_power(&mut self, explorer: Serial, amount: u16) -> Result<u16, EcsrError> {
        let id = self.require_standing(explorer)?;
        if !self.is_explorer(explorer) {
            return Err(DungeonRefusal::NotAnExplorer(explorer).into());
        }
        let mut progress = self.explorer_progress(explorer)?;
        if progress.soul_power >= progress.soul_power_max {
            return Err(DungeonRefusal::SoulPowerFull(explorer).into());
        }
        let next = progress
            .soul_power
            .saturating_add(amount)
            .min(progress.soul_power_max);
        if next != progress.soul_power {
            progress.soul_power = next;
            self.set_component(explorer, id, SnapshotComponent::ExplorerProgress(progress));
        }
        Ok(progress.soul_power)
    }

    /// What the explorer queries say about `serial`, for [`Self::query_view`].
    pub(super) fn explorer_view(&self, serial: Serial) -> String {
        format!(
            "explorer {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {}",
            self.explorer_progress(serial).ok(),
            self.downed(serial),
            self.permadead(serial),
            self.execute_cooldown(serial),
            self.inn_rest(serial),
            self.first_kills(serial).ok(),
            self.species_known_to(serial),
            self.species_kill_counts(serial).ok(),
            self.cycle_entry(serial),
            self.essence_view(serial),
        )
    }

    /// Turns `mobile` into a permanent death record: no longer down, never executable again. A
    /// character of an account leaves its epitaph.
    fn die_for_good(
        &mut self,
        mobile: Serial,
        id: Entity,
        now: u64,
        cause: Option<Serial>,
    ) -> Result<(), EcsrError> {
        self.write_epitaph(mobile, now, cause)?;
        self.end_holds_of(mobile);
        self.remove_component(mobile, id, ComponentKind::Downed);
        self.remove_component(mobile, id, ComponentKind::ExecuteCooldown);
        self.set_component(
            mobile,
            id,
            SnapshotComponent::Permadead(Permadead {
                died_tick: now,
                cause_serial: cause,
            }),
        );
        self.mourn(mobile);
        Ok(())
    }

    /// A mobile that can act: alive, not a ghost, not down, not dead for good.
    pub(super) fn require_standing(&self, mobile: Serial) -> Result<Entity, EcsrError> {
        let id = self.require_earning(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        if self.downed(mobile).is_some() {
            return Err(DungeonRefusal::Downed(mobile).into());
        }
        Ok(id)
    }

    /// A mobile that is not knocked out, alive or dead.
    pub(super) fn require_awake(&self, mobile: Serial) -> Result<Entity, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.downed(mobile).is_some() {
            return Err(DungeonRefusal::Downed(mobile).into());
        }
        Ok(id)
    }

    /// A mobile that can still earn: anything but dead for good.
    fn require_earning(&self, mobile: Serial) -> Result<Entity, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.permadead(mobile).is_some() {
            return Err(DungeonRefusal::Permadead(mobile).into());
        }
        Ok(id)
    }

    pub(super) fn require_species(&self, species: &str) -> Result<Entity, EcsrError> {
        self.prefabs
            .get(species)
            .copied()
            .ok_or_else(|| EcsrError::UnknownPrefab(species.to_string()))
    }

    fn species_kills_of(&self, id: Entity, species_id: Entity) -> u32 {
        self.read_pair_data::<SpeciesKills>(id, species_id)
            .map_or(0, |kills| kills.0)
    }

    /// The species prefabs `id` points at through `kind`, by name.
    pub(super) fn species_targets(&self, id: Entity, kind: RelationKind) -> Vec<(String, Entity)> {
        let view = self.world.entity_from_id(id);
        let mut out = Vec::new();
        let mut index = 0;
        while let Some(target) = relation_target(view, kind, index) {
            index += 1;
            if let Some(RelationTarget::Prefab(name)) = self.relation_target_of(target.id()) {
                out.push((name, target.id()));
            }
        }
        out.sort();
        out
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::{DOWNED_TICKS, EXECUTE_COOLDOWN_TICKS, KNOCKOUT_CHARGES_DEFAULT};

    fn world_with(names: &[&str]) -> (EcsrWorld, Vec<Serial>) {
        let mut world = EcsrWorld::new();
        world
            .define_prefab("Goblin", &[SnapshotComponent::Body(Body(0x0011))])
            .expect("species prefab");
        let mobiles = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let x = 1495 + u16::try_from(i).expect("few mobiles");
                world
                    .spawn_mobile(
                        *name,
                        Some("Human"),
                        Facet::Felucca,
                        Point3D::new(x, 1629, 10),
                        None,
                    )
                    .expect("spawn")
            })
            .collect();
        (world, mobiles)
    }

    fn refusal(err: EcsrError) -> DungeonRefusal {
        match err {
            EcsrError::Dungeon(refusal) => refusal,
            other => panic!("expected a dungeon refusal, got {other:?}"),
        }
    }

    #[test]
    fn soul_power_and_the_temple_fee_follow_the_level_and_the_recoveries() {
        assert_eq!(crate::components::soul_power_for_level(1), 15);
        assert_eq!(crate::components::soul_power_for_level(4), 30);
        assert_eq!(ExplorerProgress::NEW.soul_power, 15);
        assert_eq!(ExplorerProgress::NEW.soul_power_max, 15);
        assert_eq!(temple_fee(0), 100);
        assert_eq!(temple_fee(1), 200);
        assert_eq!(temple_fee(3), 800);
        assert_eq!(temple_fee(40), u32::MAX);
    }

    #[test]
    fn the_temple_takes_its_doubling_fee_in_magic_stones_and_the_inn_is_free() {
        let (mut world, m) = world_with(&["Ann"]);
        let ann = m[0];
        world
            .define_item_type(
                "MagicStone9",
                &[
                    SnapshotComponent::Body(Body(0x1F19)),
                    SnapshotComponent::MagicStone(MagicStone { grade: 9 }),
                ],
            )
            .expect("stone type");
        world
            .define_item_type("Pebble", &[SnapshotComponent::Body(Body(0x1F1A))])
            .expect("pebble type");
        let pack = world.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        world
            .equip_item(pack, ann, uo_types::Layer::Backpack)
            .expect("equip");
        let spot = Point3D::new(60, 80, 0);
        let stones = world
            .gather(ann, "MagicStone9", 300, pack, None, spot)
            .expect("stones");
        let pebbles = world
            .gather(ann, "Pebble", 100, pack, None, spot)
            .expect("pebbles");
        let paying = |pile: Serial, amount: u16| vec![UnitsTaken { pile, amount }];
        let fall = |world: &mut EcsrWorld, now: u64| {
            world.knock_out(ann, None, now, now).expect("falls");
            world.revive_downed(ann, ann, now).expect("wakes");
        };

        fall(&mut world, 0);
        assert_eq!(
            refusal(
                world
                    .recover_knockout_charge(ann, 100, &paying(pebbles, 100))
                    .expect_err("pebbles")
            ),
            DungeonRefusal::NotAStone(pebbles)
        );
        assert_eq!(
            refusal(
                world
                    .recover_knockout_charge(ann, 100, &paying(stones, 99))
                    .expect_err("short")
            ),
            DungeonRefusal::StonesShort { paid: 99, fee: 100 }
        );
        assert_eq!(
            world.recover_knockout_charge(ann, 100, &paying(stones, 100)),
            Ok(3)
        );
        assert_eq!(world.item_stack(stones).map(|s| s.amount), Ok(200));

        fall(&mut world, 10);
        assert_eq!(
            refusal(
                world
                    .recover_knockout_charge(ann, 100, &paying(stones, 100))
                    .expect_err("the fee doubled")
            ),
            DungeonRefusal::TempleFee {
                mobile: ann,
                fee: 200,
                asked: 100
            }
        );
        assert_eq!(
            world.recover_knockout_charge(ann, 200, &paying(stones, 200)),
            Ok(3)
        );
        assert!(!world.contains(stones), "the pile paid whole is gone");

        fall(&mut world, 20);
        assert_eq!(
            world.recover_knockout_charge(ann, 0, &[]),
            Ok(3),
            "an inn's rest"
        );
        assert_eq!(
            world.explorer_progress(ann).map(|p| p.temple_recoveries),
            Ok(2),
            "the inn does not raise the fee"
        );
    }

    #[test]
    fn an_enlisted_explorer_is_one_once() {
        let (mut world, m) = world_with(&["Ann"]);
        let ann = m[0];
        assert!(!world.is_explorer(ann), "a new mobile is no explorer yet");
        world.enlist_explorer(ann).expect("enlists");
        assert!(world.is_explorer(ann));
        assert_eq!(world.explorer_progress(ann), Ok(ExplorerProgress::NEW));
        assert_eq!(
            refusal(world.enlist_explorer(ann).expect_err("enlisted")),
            DungeonRefusal::AlreadyExplorer(ann)
        );
        assert!(!world.is_explorer(Serial::new(0x3FFF_0000)));
    }

    #[test]
    fn a_fall_ends_the_fights_and_the_downed_neither_moves_nor_fights() {
        let (mut world, m) = world_with(&["Ann", "Grub"]);
        let (ann, grub) = (m[0], m[1]);
        world.set_combatant(grub, Some(ann)).expect("grub fights");
        world.set_combatant(ann, Some(grub)).expect("ann fights");
        world.poison(ann, 2).expect("poisoned");
        world.set_hits(ann, 0).expect("no hits");
        world
            .knock_out(ann, Some(grub), 0, DOWNED_TICKS)
            .expect("falls");
        assert_eq!(world.combatants(), Vec::new(), "both let go");
        assert_eq!(world.poison_of(ann), None, "the poison ends there");
        world
            .set_combatant(grub, Some(ann))
            .expect("grub may aim at her to execute her");
        world.set_combatant(grub, None).expect("and let go");
        assert_eq!(
            refusal(world.set_combatant(ann, Some(grub)).expect_err("down")),
            DungeonRefusal::Downed(ann)
        );
        assert_eq!(
            refusal(
                world
                    .move_mobile(ann, uo_types::Direction::North, false)
                    .expect_err("down")
            ),
            DungeonRefusal::Downed(ann)
        );
        world
            .revive_downed(ann, grub, 10)
            .expect("grub gets her up");
        assert_eq!(world.vitals_of(ann).map(|v| v.hits), Ok(1), "up with a hit");
    }

    /// RFC-0043 §1. Whatever is refused leaves the stones and the essence, and the facts of what
    /// is done rebuild the same world.
    #[test]
    fn the_temple_takes_its_fee_and_an_essence_together_or_neither() {
        let (mut world, m) = world_with(&["Ann"]);
        let ann = m[0];
        for (kind, body) in [("MagicStone9", 0x1F19), ("Pebble", 0x1F1A)] {
            let mut parts = vec![SnapshotComponent::Body(Body(body))];
            if kind == "MagicStone9" {
                parts.push(SnapshotComponent::MagicStone(MagicStone { grade: 9 }));
            }
            world.define_item_type(kind, &parts).expect("type");
        }
        let props = crate::components::EssenceProps {
            grade: 9,
            color: crate::components::EssenceColor::Green,
            is_guardian: false,
            passive_id: 7,
            active_ids: [21, 0, 0, 0],
            soul_cost: 5,
        };
        world
            .define_essence("Essence_Green", props, 0x1F19, 0x0044)
            .expect("essence");
        let (facet, at) = (Facet::Felucca, Point3D::new(100, 100, 0));
        let essence = world
            .spawn_essence_drop("Essence_Green", facet, at, 5_000)
            .expect("drop");
        world.absorb_essence(ann, essence, 1).expect("absorb");
        let pack = world.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        world
            .equip_item(pack, ann, uo_types::Layer::Backpack)
            .expect("equip");
        let chest = world
            .spawn_item("Chest", None, Some(0x0E42))
            .expect("chest");
        world
            .place_item_on_ground(chest, facet, at)
            .expect("on the ground");
        let spot = Point3D::new(60, 80, 0);
        let stones = world
            .gather(ann, "MagicStone9", 100, pack, None, spot)
            .expect("stones");
        let pebbles = world
            .gather(ann, "Pebble", 100, pack, None, spot)
            .expect("pebbles");
        let far = world
            .spawn_item_in("MagicStone9", chest, spot, 100, None)
            .expect("stones elsewhere");

        world.set_fact_recording(true);
        let before = world.snapshot();
        let pay = |pile: Serial, amount: u16| vec![UnitsTaken { pile, amount }];
        for (fee, paid) in [
            (0, Vec::new()),
            (200, pay(stones, 100)),
            (100, pay(stones, 99)),
            (100, pay(pebbles, 100)),
            (100, pay(far, 100)),
        ] {
            world
                .pay_to_remove_essence(ann, essence, fee, &paid)
                .expect_err("refused");
        }
        world
            .pay_to_remove_essence(ann, pebbles, 100, &pay(stones, 100))
            .expect_err("no essence");
        assert_eq!(world.snapshot(), before);
        assert_eq!(world.drain_facts(), Vec::new());

        world
            .pay_to_remove_essence(ann, essence, 100, &pay(stones, 100))
            .expect("paid in full");
        assert!(!world.contains(stones) && !world.contains(essence));
        let progress = world.explorer_progress(ann).expect("progress");
        assert_eq!((progress.essences_removed, progress.soul_power), (1, 15));
        let mut replayed = EcsrWorld::from_snapshot(&before).expect("restore");
        for fact in world.drain_facts() {
            replayed.apply_fact(&fact).expect("fact");
        }
        assert_eq!(replayed.snapshot(), world.snapshot());
    }

    #[test]
    fn a_ghost_dead_for_good_never_rises() {
        let (mut world, m) = world_with(&["Ann"]);
        let ann = m[0];
        let mut progress = ExplorerProgress::NEW;
        progress.knockout_charges = 0;
        let id = world.lookup_id(ann).expect("ann");
        world.set_component(ann, id, SnapshotComponent::ExplorerProgress(progress));
        assert_eq!(
            world.knock_out(ann, None, 0, 0),
            Ok(KnockoutOutcome::Permadead)
        );
        world.kill(ann).expect("her corpse falls");
        assert_eq!(
            refusal(world.resurrect(ann, 10).expect_err("for good")),
            DungeonRefusal::Permadead(ann)
        );
    }

    #[test]
    fn three_falls_are_survived_and_the_fourth_is_permanent() {
        let (mut world, m) = world_with(&["Ann", "Grub"]);
        let (ann, grub) = (m[0], m[1]);
        assert_eq!(world.explorer_progress(ann), Ok(ExplorerProgress::NEW));
        for (fall, left) in [(0u64, 2u8), (1, 1), (2, 0)] {
            let now = fall * 10_000;
            assert_eq!(
                world.knock_out(ann, Some(grub), now, now + DOWNED_TICKS),
                Ok(KnockoutOutcome::Downed { charges_left: left })
            );
            assert_eq!(
                world.downed(ann),
                Some(Downed {
                    since_tick: now,
                    wake_tick: now + DOWNED_TICKS
                })
            );
            assert_eq!(world.downed_mobiles(), vec![ann]);
            assert_eq!(
                refusal(
                    world
                        .knock_out(ann, None, now, now)
                        .expect_err("down already")
                ),
                DungeonRefusal::Downed(ann)
            );
            world
                .revive_downed(ann, ann, now + DOWNED_TICKS)
                .expect("wakes at its wake tick");
        }
        assert_eq!(
            world.knock_out(ann, Some(grub), 50_000, 50_900),
            Ok(KnockoutOutcome::Permadead)
        );
        assert_eq!(
            world.permadead(ann),
            Some(Permadead {
                died_tick: 50_000,
                cause_serial: Some(grub)
            })
        );
        assert_eq!(world.downed(ann), None);
        assert_eq!(
            refusal(
                world
                    .knock_out(ann, None, 60_000, 60_000)
                    .expect_err("dead for good")
            ),
            DungeonRefusal::Permadead(ann)
        );
        assert_eq!(
            refusal(
                world
                    .recover_knockout_charge(ann, 0, &[])
                    .expect_err("dead for good")
            ),
            DungeonRefusal::Permadead(ann)
        );
    }

    #[test]
    fn nothing_comes_back_to_the_fallen_until_it_wakes() {
        let (mut world, mobiles) = world_with(&["Ann"]);
        let ann = mobiles[0];
        world.set_hits(ann, 0).expect("no hits");
        world
            .knock_out(ann, None, 100, 100 + DOWNED_TICKS)
            .expect("falls");
        let fallen = world.vitals_of(ann).expect("vitals");
        assert_eq!(
            refusal(world.regenerate(ann, 5, 5, 5).expect_err("down")),
            DungeonRefusal::Downed(ann)
        );
        assert_eq!(world.vitals_of(ann), Ok(fallen));
        world
            .revive_downed(ann, ann, 100 + DOWNED_TICKS)
            .expect("wakes");
        assert_eq!(world.regenerate(ann, 5, 0, 0).expect("awake").hits, 6);
    }

    #[test]
    fn waking_waits_for_the_wake_tick_and_a_rescuer_must_stand() {
        let (mut world, m) = world_with(&["Ann", "Bo"]);
        let (ann, bo) = (m[0], m[1]);
        assert_eq!(
            refusal(world.knock_out(ann, None, 100, 99).expect_err("past")),
            DungeonRefusal::WakeInThePast {
                wake_tick: 99,
                now: 100
            }
        );
        assert_eq!(
            refusal(world.revive_downed(ann, bo, 0).expect_err("standing")),
            DungeonRefusal::NotDowned(ann)
        );
        world.knock_out(ann, None, 100, 1_000).expect("falls");
        world.knock_out(bo, None, 100, 1_000).expect("falls");
        assert_eq!(
            refusal(world.revive_downed(ann, ann, 999).expect_err("too soon")),
            DungeonRefusal::TooSoonToWake {
                mobile: ann,
                wake_tick: 1_000
            }
        );
        assert_eq!(
            refusal(world.revive_downed(ann, bo, 500).expect_err("rescuer down")),
            DungeonRefusal::Downed(bo)
        );
        world.revive_downed(bo, bo, 1_000).expect("bo wakes");
        world.revive_downed(ann, bo, 1_000).expect("bo revives ann");
        assert!(world.downed_mobiles().is_empty());
    }

    #[test]
    fn an_execution_drains_one_charge_and_the_cooldown_guards_the_body() {
        let (mut world, m) = world_with(&["Ann", "Rook", "Vex"]);
        let (ann, rook, vex) = (m[0], m[1], m[2]);
        world
            .knock_out(ann, Some(rook), 0, DOWNED_TICKS)
            .expect("falls");
        let until = 10 + EXECUTE_COOLDOWN_TICKS;
        assert_eq!(
            world.execute_downed(rook, ann, 10, until),
            Ok(KnockoutOutcome::Downed { charges_left: 1 })
        );
        assert_eq!(
            world.execute_cooldown(ann),
            Some(ExecuteCooldown { until_tick: until })
        );
        assert_eq!(
            refusal(
                world
                    .execute_downed(vex, ann, 20, 20 + EXECUTE_COOLDOWN_TICKS)
                    .expect_err("cooldown")
            ),
            DungeonRefusal::ExecuteCooldown {
                victim: ann,
                until_tick: until
            },
            "no attacker can drain a second charge while the cooldown runs"
        );
        assert_eq!(
            world.explorer_progress(ann).map(|p| p.knockout_charges),
            Ok(1)
        );
        assert_eq!(
            world.execute_downed(ann, ann, 20, 30),
            Err(EcsrError::SelfTarget(ann))
        );
        assert_eq!(
            refusal(
                world
                    .execute_downed(rook, vex, 20, 30)
                    .expect_err("standing victim")
            ),
            DungeonRefusal::NotDowned(vex)
        );
        assert_eq!(
            world.execute_downed(vex, ann, until, until + EXECUTE_COOLDOWN_TICKS),
            Ok(KnockoutOutcome::Downed { charges_left: 0 })
        );
        let later = until + EXECUTE_COOLDOWN_TICKS;
        assert_eq!(
            world.execute_downed(rook, ann, later, later + 1),
            Ok(KnockoutOutcome::Permadead),
            "a victim with no charge left dies for good"
        );
        assert_eq!(
            world.permadead(ann).map(|p| p.cause_serial),
            Some(Some(rook))
        );
        assert_eq!(world.execute_cooldown(ann), None);
    }

    #[test]
    fn a_charge_comes_back_up_to_the_most_it_can_hold() {
        let (mut world, m) = world_with(&["Ann"]);
        let ann = m[0];
        assert_eq!(
            refusal(
                world
                    .recover_knockout_charge(ann, 0, &[])
                    .expect_err("full")
            ),
            DungeonRefusal::ChargesFull(ann)
        );
        world.knock_out(ann, None, 0, 10).expect("falls");
        assert_eq!(
            refusal(
                world
                    .recover_knockout_charge(ann, 0, &[])
                    .expect_err("down")
            ),
            DungeonRefusal::Downed(ann)
        );
        world.revive_downed(ann, ann, 10).expect("wakes");
        assert_eq!(
            world.recover_knockout_charge(ann, 0, &[]),
            Ok(KNOCKOUT_CHARGES_DEFAULT)
        );
    }

    #[test]
    fn a_first_kill_is_recorded_once_and_kills_are_counted() {
        let (mut world, m) = world_with(&["Ann"]);
        let ann = m[0];
        assert_eq!(world.has_first_kill(ann, "Goblin"), Ok(false));
        assert_eq!(world.record_first_kill(ann, "Goblin", 50), Ok(50));
        assert_eq!(world.has_first_kill(ann, "Goblin"), Ok(true));
        assert_eq!(
            refusal(
                world
                    .record_first_kill(ann, "Goblin", 50)
                    .expect_err("once")
            ),
            DungeonRefusal::FirstKillRecorded {
                explorer: ann,
                species: "Goblin".to_string()
            }
        );
        assert_eq!(
            world.record_first_kill(ann, "Wyrm", 50),
            Err(EcsrError::UnknownPrefab("Wyrm".to_string()))
        );
        assert_eq!(world.count_species_kill(ann, "Goblin"), Ok(1));
        assert_eq!(world.count_species_kill(ann, "Goblin"), Ok(2));
        assert_eq!(world.species_kills(ann, "Goblin"), Ok(2));
        assert_eq!(world.species_kills(ann, "Human"), Ok(0));
        assert_eq!(world.award_xp(ann, 25), Ok(75));
        assert_eq!(world.first_kills(ann), Ok(vec!["Goblin".to_string()]));
        assert_eq!(
            world.species_kill_counts(ann),
            Ok(vec![("Goblin".to_string(), 2)])
        );
        world
            .define_prefab("Wolf", &[SnapshotComponent::Body(Body(0x00E1))])
            .expect("species prefab");
        assert_eq!(world.count_species_kill(ann, "Wolf"), Ok(1));
        assert_eq!(world.record_first_kill(ann, "Wolf", 0), Ok(75));
        assert_eq!(
            world.species_kill_counts(ann),
            Ok(vec![("Goblin".to_string(), 2), ("Wolf".to_string(), 1)])
        );
        assert_eq!(
            world.first_kills(ann),
            Ok(vec!["Goblin".to_string(), "Wolf".to_string()])
        );
    }

    #[test]
    fn explorer_state_survives_a_snapshot_and_a_fact_replay() {
        let (mut world, m) = world_with(&["Ann", "Grub"]);
        let (ann, grub) = (m[0], m[1]);
        let before = world.snapshot();
        world.set_fact_recording(true);
        world
            .record_first_kill(ann, "Goblin", 40)
            .expect("first kill");
        world.count_species_kill(ann, "Goblin").expect("count");
        world.count_species_kill(ann, "Goblin").expect("count");
        world.knock_out(ann, Some(grub), 5, 905).expect("falls");
        world
            .execute_downed(grub, ann, 6, 6 + EXECUTE_COOLDOWN_TICKS)
            .expect("executes");
        for _ in 0..2 {
            world.knock_out(grub, None, 7, 907).expect("falls");
            world.revive_downed(grub, grub, 907).expect("wakes");
        }
        world.knock_out(grub, None, 8, 908).expect("falls");
        world.knock_out(ann, None, 9, 909).expect_err("still down");
        let facts = world.drain_facts();

        let snapshot = world.snapshot();
        assert!(
            snapshot
                .relations
                .iter()
                .any(|r| r.kind == RelationKind::SpeciesKills
                    && r.target == RelationTarget::Prefab("Goblin".to_string())
                    && r.data == Some(RelationData::SpeciesKills(2)))
        );
        let restored = EcsrWorld::from_snapshot(&snapshot).expect("restores");
        assert_eq!(restored.snapshot(), snapshot);
        assert_eq!(restored.query_view(), world.query_view());

        let mut replayed = EcsrWorld::from_snapshot(&before).expect("restores");
        for fact in &facts {
            replayed.apply_fact(fact).expect("applies");
        }
        assert_eq!(replayed.snapshot(), snapshot);
        assert_eq!(replayed.query_view(), world.query_view());
    }

    #[test]
    fn kill_records_do_not_fragment_tables() {
        let (mut world, m) = world_with(&["Ann", "Bo"]);
        for i in 0..20 {
            let name = format!("Species{i}");
            world
                .define_prefab(&name, &[SnapshotComponent::Body(Body(0x0011))])
                .expect("species prefab");
        }
        world
            .record_first_kill(m[0], "Species0", 1)
            .expect("first kill");
        world.count_species_kill(m[0], "Species0").expect("count");
        let tables = world.census().tables;
        for i in 1..20 {
            let name = format!("Species{i}");
            for &explorer in &m {
                world
                    .record_first_kill(explorer, &name, 1)
                    .expect("first kill");
                world.count_species_kill(explorer, &name).expect("count");
            }
        }
        assert_eq!(world.census().tables, tables);
    }

    #[test]
    fn restore_soul_power_clamps_and_refuses_invalid_states() {
        let (mut world, m) = world_with(&["Ann", "Bo", "Cy", "Di"]);
        let (ann, bo, cy, di) = (m[0], m[1], m[2], m[3]);

        // Missing or non-mobile serial is refused.
        let missing = Serial::new(0x0009_9999);
        assert!(world.restore_soul_power(missing, 5).is_err());

        // Without ExplorerProgress, refused with NotAnExplorer.
        assert_eq!(
            refusal(world.restore_soul_power(ann, 5).expect_err("not enlisted")),
            DungeonRefusal::NotAnExplorer(ann)
        );

        // Full soul power is refused with SoulPowerFull.
        world.enlist_explorer(ann).expect("enlist ann");
        assert_eq!(
            refusal(
                world
                    .restore_soul_power(ann, 5)
                    .expect_err("full soul power")
            ),
            DungeonRefusal::SoulPowerFull(ann)
        );

        // Spend soul power by absorbing an essence, then restore partially and clamped to max.
        world
            .define_essence(
                "Essence_Soul_Test",
                crate::components::EssenceProps {
                    grade: 9,
                    color: crate::components::EssenceColor::Blue,
                    is_guardian: false,
                    passive_id: 0,
                    active_ids: [0; 4],
                    soul_cost: 12,
                },
                0x1F1C,
                0,
            )
            .expect("define essence");
        let drop = world
            .spawn_essence_drop(
                "Essence_Soul_Test",
                Facet::Felucca,
                Point3D::new(1495, 1629, 10),
                1_000,
            )
            .expect("spawn essence drop");
        assert_eq!(world.absorb_essence(ann, drop, 10), Ok(3));
        assert_eq!(world.restore_soul_power(ann, 0), Ok(3));
        assert_eq!(world.restore_soul_power(ann, 5), Ok(8));
        assert_eq!(world.restore_soul_power(ann, 10), Ok(15));
        assert_eq!(
            refusal(world.restore_soul_power(ann, 1).expect_err("full again")),
            DungeonRefusal::SoulPowerFull(ann)
        );

        // Ghost (Dead) is refused.
        world.enlist_explorer(bo).expect("enlist bo");
        world.kill(bo).expect("kill bo");
        assert!(matches!(
            world.restore_soul_power(bo, 5),
            Err(EcsrError::Dead(s)) if s == bo
        ));

        // Downed is refused.
        world.enlist_explorer(cy).expect("enlist cy");
        world.knock_out(cy, None, 10, 100).expect("knock out cy");
        assert_eq!(
            refusal(world.restore_soul_power(cy, 5).expect_err("downed cy")),
            DungeonRefusal::Downed(cy)
        );

        // Permadead is refused.
        world.enlist_explorer(di).expect("enlist di");
        for i in 0..KNOCKOUT_CHARGES_DEFAULT {
            let now = u64::from(i) * 10;
            world.knock_out(di, None, now, now).expect("fall");
            world.revive_downed(di, di, now).expect("wake");
        }
        assert_eq!(
            world.knock_out(di, None, 99, 99).expect("permadead"),
            KnockoutOutcome::Permadead
        );
        assert_eq!(
            refusal(world.restore_soul_power(di, 5).expect_err("permadead di")),
            DungeonRefusal::Permadead(di)
        );
    }
}
