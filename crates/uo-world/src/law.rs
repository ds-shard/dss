//! Notoriety, crimes, murders and guards (RFC-0027).
//!
//! Who is a criminal, who attacked whom and who may loot a corpse are planner state, like the
//! combat planner's swing clocks: never saved or logged, and a restart forgives every crime.
//! The one lasting mark is a murder count, the `Murders` component, which only the logged
//! `CountMurder` command raises, so a replay rebuilds it. The planner only decides: it hands
//! back serials and the shard applies the commands and sends the packets.
//!
//! What a mobile looks like to a viewer ([`Law::notoriety`]) depends on the pair: someone who
//! attacked you shows gray to you alone. So every packet that carries a notoriety byte is
//! built per viewer.

use std::collections::{BTreeMap, BTreeSet};

use uo_ecsr::{
    EcsrWorld, GameCommand, MAX_SEAL_QUALITY, MURDERER_COUNT, MobileSnapshot, SealVerdict, Temper,
};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::{Facet, Notoriety, Point3D, Serial};

use crate::bodies::BodyKind;
use crate::guards;
use crate::npcs::{self, NpcRole};
use crate::party::Parties;
use crate::targeting::{Picked, Purpose};
use tracing::warn;

use crate::DEFAULT_AOI_RANGE;
use crate::state::ShardState;

/// Ticks a criminal act keeps its doer a criminal: 2 minutes at 20 ticks a second, renewed by
/// each new act (ModernUO `Mobile.ExpireCriminalDelay`).
pub(crate) const CRIMINAL_TICKS: u64 = 2_400;
/// Ticks an attack lets the two sides fight without crime: 2 minutes, renewed by each blow
/// (ModernUO `Mobile.ExpireAggressorsDelay`).
pub(crate) const AGGRESSION_TICKS: u64 = 2_400;
/// Ticks after a blow between two people in which neither can flee through a moongate: 30
/// seconds (ModernUO `SpellHelper.CombatHeatDelay`).
pub(crate) const COMBAT_HEAT_TICKS: u64 = 600;
/// Ticks guards can be called on someone after a crime in a guarded area: 15 seconds
/// (ModernUO `GuardedRegion.GuardTimer`).
pub(crate) const GUARD_CALL_TICKS: u64 = 300;
/// How far from the caller "guards" reaches, in tiles (ModernUO `CallGuards`).
pub(crate) const GUARD_CALL_RANGE: u16 = 14;
/// How far a witness must stand from a Guild Officer or Guard to present evidence, in tiles.
pub(crate) const EVIDENCE_RANGE: u16 = 4;
/// The speech keyword the client sends for "guards" (ModernUO `0x0007`).
pub(crate) const GUARDS_KEYWORD: u16 = 0x0007;

/// What kind of offense a verified physical [`uo_ecsr::ClaimRecord`] reports to Rafdonia's law.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CrimeClaimKind {
    /// Murder indictment: counts a murder via `CountMurder` and flags criminal/guard window.
    Murder,
    /// Criminal, assault, looting, or bounty offense: flags criminal and opens guard window.
    Criminal,
}

/// Classifies a `ClaimRecord`'s `claim_label` as a crime claim by its whole words, or `None` for
/// unrelated documents: debts (a "writ of execution" is one), land titles, a "warranty", trade
/// charters.
pub(crate) fn classify_crime_label(label: &str) -> Option<CrimeClaimKind> {
    const MURDER: &[&str] = &[
        "murder",
        "murders",
        "murdered",
        "murdering",
        "murderer",
        "murderers",
        "homicide",
        "homicides",
    ];
    const CRIME: &[&str] = &[
        "crime",
        "crimes",
        "criminal",
        "criminals",
        "assault",
        "assaults",
        "assaulted",
        "assaulting",
        "loot",
        "looted",
        "looting",
        "looter",
        "looters",
        "bounty",
        "bounties",
        "indictment",
        "indictments",
        "warrant",
        "warrants",
    ];
    let has = |words: &[&str]| words.iter().any(|word| npcs::says(label, word));
    if has(MURDER) {
        Some(CrimeClaimKind::Murder)
    } else if has(CRIME) {
        Some(CrimeClaimKind::Criminal)
    } else {
        None
    }
}

/// Whether `facet` lies inside the Labyrinth (RFC-0033 §1, Invariant 5): facets `1..=10`, or
/// any facet registered with a [`uo_ecsr::FloorRule`].
pub(crate) fn is_labyrinth_facet(world: &EcsrWorld, facet: Facet) -> bool {
    (1..=10).contains(&facet.id()) || world.floor_rule(facet).is_some()
}

/// Whether `mobile` currently stands on a Labyrinth facet.
pub(crate) fn in_labyrinth(world: &EcsrWorld, mobile: Serial) -> bool {
    world
        .mobile_snapshot(mobile)
        .is_ok_and(|snapshot| is_labyrinth_facet(world, snapshot.facet))
}

/// Whether `corpse` currently lies on a Labyrinth facet.
fn corpse_in_labyrinth(world: &EcsrWorld, corpse: Serial) -> bool {
    world
        .ground_item(corpse)
        .is_ok_and(|ground| is_labyrinth_facet(world, ground.facet))
}

/// A rectangle of a facet where guards answer a call (a town, RFC-0027). `x2` and `y2` are
/// exclusive, as ModernUO's region rectangles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardedArea {
    /// The town or place, for logs.
    pub name: String,
    /// The facet it lies in.
    pub facet: Facet,
    /// West edge, included.
    pub x1: u16,
    /// North edge, included.
    pub y1: u16,
    /// East edge, excluded.
    pub x2: u16,
    /// South edge, excluded.
    pub y2: u16,
}

impl GuardedArea {
    /// Whether `pos` on `facet` lies inside.
    #[must_use]
    pub fn contains(&self, facet: Facet, pos: Point3D) -> bool {
        facet == self.facet
            && pos.x >= self.x1
            && pos.x < self.x2
            && pos.y >= self.y1
            && pos.y < self.y2
    }

    /// Britain on Felucca, as ModernUO's `regions.json` draws it: the city, its farms and the
    /// road east, without the graveyard. The shard's guarded areas when its configuration
    /// names none.
    #[must_use]
    pub fn britain() -> Vec<Self> {
        [
            (1416, 1498, 1740, 1777),
            (1500, 1408, 1546, 1498),
            (1385, 1538, 1416, 1777),
            (1416, 1777, 1740, 1837),
            (1385, 1777, 1416, 1907),
            (1093, 1538, 1385, 1907),
        ]
        .into_iter()
        .map(|(x1, y1, x2, y2)| Self {
            name: "Britain".to_string(),
            facet: Facet::Felucca,
            x1,
            y1,
            x2,
            y2,
        })
        .collect()
    }
}

/// Whether `pos` on `facet` lies in any of `areas`.
pub(crate) fn guarded(areas: &[GuardedArea], facet: Facet, pos: Point3D) -> bool {
    areas.iter().any(|area| area.contains(facet, pos))
}

/// One mobile's attack on another, alive until `expires`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Aggression {
    expires: u64,
    /// Whether the attack was a crime: the victim was innocent to the attacker.
    criminal: bool,
}

/// Who may loot a person's corpse without crime.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CorpseRights {
    owner: Serial,
    /// Whether the owner died innocent (neither criminal nor murderer).
    innocent: bool,
    /// Who was fighting the owner when it died.
    aggressors: BTreeSet<Serial>,
}

/// What an attack did to the law.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Act {
    /// The act was a crime.
    pub criminal: bool,
    /// Its doer was not a criminal before.
    pub became_criminal: bool,
    /// The two sides were not already at war: how they look to each other may change.
    pub new_aggression: bool,
}

/// What ran out at a tick.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Expired {
    /// Mobiles that stopped being criminals.
    pub criminals: Vec<Serial>,
    /// Pairs (attacker, defender) whose attack ran out.
    pub aggressions: Vec<(Serial, Serial)>,
    /// Mobiles guards can no longer be called on.
    pub calls: Vec<Serial>,
}

/// The law planner (RFC-0027): crimes, attacks, corpses and guard calls, by serial.
#[derive(Debug, Default)]
pub(crate) struct Law {
    criminal_until: BTreeMap<Serial, u64>,
    aggressions: BTreeMap<(Serial, Serial), Aggression>,
    corpses: BTreeMap<Serial, CorpseRights>,
    callable_until: BTreeMap<Serial, u64>,
}

/// Whether `mobile` is a person: a player's character, not a creature. Only people commit
/// crimes, are counted murders, and count them.
pub(crate) fn is_person(world: &EcsrWorld, mobile: Serial) -> bool {
    world.contains(mobile) && mobile.is_mobile() && world.creature(mobile).is_none()
}

/// Whether `mobile` is a murderer: [`MURDERER_COUNT`] murders or more.
pub(crate) fn is_murderer(world: &EcsrWorld, mobile: Serial) -> bool {
    world.murders(mobile) >= MURDERER_COUNT
}

impl Law {
    /// Whether `mobile` is a criminal at `tick`.
    pub(crate) fn is_criminal(&self, mobile: Serial, tick: u64) -> bool {
        self.criminal_until
            .get(&mobile)
            .is_some_and(|&until| until > tick)
    }

    /// Whether `mobile` struck a person, or was struck by one, less than [`COMBAT_HEAT_TICKS`]
    /// before `tick` (ModernUO `SpellHelper.CheckCombat`). Each blow renews an aggression, so
    /// the last one fell [`AGGRESSION_TICKS`] before it expires.
    pub(crate) fn in_combat_heat(&self, world: &EcsrWorld, mobile: Serial, tick: u64) -> bool {
        self.aggressions
            .iter()
            .any(|(&(attacker, defender), aggression)| {
                let other = if attacker == mobile {
                    defender
                } else if defender == mobile {
                    attacker
                } else {
                    return false;
                };
                let last_blow = aggression.expires.saturating_sub(AGGRESSION_TICKS);
                last_blow + COMBAT_HEAT_TICKS > tick && is_person(world, other)
            })
    }

    /// How `target` looks to `viewer` at `tick` (ModernUO `MobileNotoriety`, without guilds
    /// or factions): red for a murderer or an aggressive creature, gray for a criminal, for a
    /// creature that is not human, and for whoever is at war with the viewer, and blue for
    /// anyone else, guards included. A tamed creature looks like its master (RFC-0032 §1),
    /// unless it is at war with the viewer itself. With no viewer (`None`), how it looks to a
    /// bystander.
    pub(crate) fn notoriety(
        &self,
        world: &EcsrWorld,
        viewer: Option<Serial>,
        target: Serial,
        tick: u64,
    ) -> Notoriety {
        if let Some(master) = world.controlled_by(target)
            && master != target
            && world.controlled_by(master).is_none()
        {
            if self.at_war(viewer, target, tick) {
                return Notoriety::CanBeAttacked;
            }
            return self.notoriety(world, viewer, master, tick);
        }
        let creature = world.creature(target);
        if is_murderer(world, target)
            || creature.is_some_and(|creature| creature.temper == Temper::Aggressive)
        {
            return Notoriety::Murderer;
        }
        if self.is_criminal(target, tick) {
            return Notoriety::Criminal;
        }
        if creature.is_some()
            && world
                .mobile_snapshot(target)
                .is_ok_and(|snapshot| BodyKind::of(snapshot.body) != BodyKind::Human)
        {
            return Notoriety::CanBeAttacked;
        }
        if self.at_war(viewer, target, tick) {
            return Notoriety::CanBeAttacked;
        }
        Notoriety::Innocent
    }

    /// Whether `target` attacked `viewer`, or `viewer` fights `target` without a crime, and
    /// the aggression is still fresh at `tick`.
    fn at_war(&self, viewer: Option<Serial>, target: Serial, tick: u64) -> bool {
        let Some(viewer) = viewer.filter(|&viewer| viewer != target) else {
            return false;
        };
        let attacked_me = self
            .aggressions
            .get(&(target, viewer))
            .is_some_and(|a| a.expires > tick);
        let i_fight_it = self
            .aggressions
            .get(&(viewer, target))
            .is_some_and(|a| a.expires > tick && !a.criminal);
        attacked_me || i_fight_it
    }

    /// `attacker` picks a fight with, or swings at, `defender` at `tick` (ModernUO
    /// `DoHarmful`). Attacking someone innocent to you is a crime, unless it is your own pet,
    /// and a creature commits none. The attack is remembered for [`AGGRESSION_TICKS`], renewed by each blow.
    pub(crate) fn attack(
        &mut self,
        world: &EcsrWorld,
        attacker: Serial,
        defender: Serial,
        tick: u64,
    ) -> Act {
        if attacker == defender
            || !is_person(world, attacker)
            || !world.contains(defender)
            || in_labyrinth(world, attacker)
            || in_labyrinth(world, defender)
        {
            return Act::default();
        }
        let criminal = self.notoriety(world, Some(attacker), defender, tick) == Notoriety::Innocent
            && world.controlled_by(defender) != Some(attacker);
        let key = (attacker, defender);
        let before = self.aggressions.get(&key).filter(|a| a.expires > tick);
        let new_aggression = before.is_none();
        let aggression = Aggression {
            expires: tick + AGGRESSION_TICKS,
            criminal: criminal || before.is_some_and(|a| a.criminal),
        };
        self.aggressions.insert(key, aggression);
        let became_criminal = criminal && self.commit_crime(attacker, tick);
        Act {
            criminal,
            became_criminal,
            new_aggression,
        }
    }

    /// Makes `mobile` a criminal for [`CRIMINAL_TICKS`] from `tick`, and says whether it was
    /// not one before.
    fn commit_crime(&mut self, mobile: Serial, tick: u64) -> bool {
        let was = self.is_criminal(mobile, tick);
        self.criminal_until.insert(mobile, tick + CRIMINAL_TICKS);
        !was
    }

    /// The people whose crime against `victim` was still fresh when it died at `tick`: each
    /// gets a murder count (ModernUO's report-murder gump, reported for the victim). Only a
    /// person's death counts. By ascending serial.
    pub(crate) fn murderers_of(&self, world: &EcsrWorld, victim: Serial, tick: u64) -> Vec<Serial> {
        if !is_person(world, victim) || in_labyrinth(world, victim) {
            return Vec::new();
        }
        self.aggressions
            .iter()
            .filter(|&(&(attacker, defender), a)| {
                defender == victim
                    && attacker != victim
                    && a.criminal
                    && a.expires > tick
                    && is_person(world, attacker)
            })
            .map(|(&(attacker, _), _)| attacker)
            .collect()
    }

    /// `owner` died at `tick` and left `corpse`: remembers who may loot it without crime.
    /// Call it before the murders are counted, so a fresh murderer still counts as innocent's
    /// killer, not as a murderer's.
    pub(crate) fn corpse_fell(
        &mut self,
        world: &EcsrWorld,
        owner: Serial,
        corpse: Serial,
        tick: u64,
    ) {
        if !is_person(world, owner)
            || in_labyrinth(world, owner)
            || corpse_in_labyrinth(world, corpse)
        {
            return;
        }
        let innocent = !self.is_criminal(owner, tick) && !is_murderer(world, owner);
        let aggressors = self
            .aggressions
            .iter()
            .filter(|&(&(_, defender), a)| defender == owner && a.expires > tick)
            .map(|(&(attacker, _), _)| attacker)
            .collect();
        self.corpses.insert(
            corpse,
            CorpseRights {
                owner,
                innocent,
                aggressors,
            },
        );
    }

    /// `victim` died: every fight it was in is over. Returns the mobiles on the other side
    /// of those fights, and the victim, whose looks to each other may change.
    pub(crate) fn end_fights(&mut self, victim: Serial) -> BTreeSet<Serial> {
        let mut changed = BTreeSet::new();
        self.aggressions.retain(|&(attacker, defender), _| {
            let ends = attacker == victim || defender == victim;
            if ends {
                changed.insert(attacker);
                changed.insert(defender);
            }
            !ends
        });
        changed
    }

    /// `corpse` decayed or is gone.
    pub(crate) fn corpse_gone(&mut self, corpse: Serial) {
        self.corpses.remove(&corpse);
    }

    /// `looter` lifted something out of `corpse` at `tick`. Looting the corpse of someone who
    /// died innocent is a crime, unless it is your own, you were fighting them, or you are in
    /// the party they let loot it (ModernUO `CorpseNotoriety`, `Corpse.IsCriminalAction`).
    /// Returns the act, or `None` when it was no crime.
    pub(crate) fn loot(
        &mut self,
        world: &EcsrWorld,
        parties: &Parties,
        looter: Serial,
        corpse: Serial,
        tick: u64,
    ) -> Option<Act> {
        let rights = self.corpses.get(&corpse)?;
        if in_labyrinth(world, looter) || corpse_in_labyrinth(world, corpse) {
            return None;
        }
        let crime = rights.innocent
            && rights.owner != looter
            && !rights.aggressors.contains(&looter)
            && !parties.may_loot(rights.owner, looter)
            && is_person(world, looter);
        if !crime {
            return None;
        }
        let became_criminal = self.commit_crime(looter, tick);
        Some(Act {
            criminal: true,
            became_criminal,
            new_aggression: false,
        })
    }

    /// Lets guards be called on `mobile` for [`GUARD_CALL_TICKS`] from `tick`, and says
    /// whether they could not be before (ModernUO `CheckGuardCandidate`).
    pub(crate) fn make_callable(&mut self, mobile: Serial, tick: u64) -> bool {
        let was = self.is_callable(mobile, tick);
        self.callable_until.insert(mobile, tick + GUARD_CALL_TICKS);
        !was
    }

    /// Whether guards can be called on `mobile` at `tick` for a crime in a guarded area.
    pub(crate) fn is_callable(&self, mobile: Serial, tick: u64) -> bool {
        self.callable_until
            .get(&mobile)
            .is_some_and(|&until| until > tick)
    }

    /// Guards were called on `mobile`: its window closes.
    pub(crate) fn called(&mut self, mobile: Serial) {
        self.callable_until.remove(&mobile);
    }

    /// Drops what ran out at `tick`, and says what it was, each list by ascending serial.
    pub(crate) fn expire(&mut self, tick: u64) -> Expired {
        let mut expired = Expired::default();
        self.criminal_until.retain(|&mobile, &mut until| {
            let keep = until > tick;
            if !keep {
                expired.criminals.push(mobile);
            }
            keep
        });
        self.aggressions.retain(|&pair, a| {
            let keep = a.expires > tick;
            if !keep {
                expired.aggressions.push(pair);
            }
            keep
        });
        self.callable_until.retain(|&mobile, &mut until| {
            let keep = until > tick;
            if !keep {
                expired.calls.push(mobile);
            }
            keep
        });
        expired
    }
}

impl ShardState {
    /// How `target` looks to `viewer`, or to a bystander with `None` (RFC-0027).
    pub(crate) fn notoriety_for(&self, viewer: Option<Serial>, target: Serial) -> Notoriety {
        self.law.notoriety(&self.world, viewer, target, self.tick)
    }

    /// Redraws each of `mobiles` (`0x77`) for everyone who sees it, its own player included,
    /// after its notoriety may have changed (RFC-0027).
    pub(crate) async fn refresh_notoriety(&self, mobiles: &BTreeSet<Serial>) {
        // A pet looks like its master (RFC-0032 §1), so it is redrawn with it.
        let mobiles: BTreeSet<Serial> = mobiles
            .iter()
            .flat_map(|&mobile| std::iter::once(mobile).chain(self.world.pets_of(mobile)))
            .collect();
        for &mobile in &mobiles {
            let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
                continue;
            };
            for seer in self
                .world
                .mobiles_in_range(snapshot.facet, snapshot.pos, DEFAULT_AOI_RANGE)
            {
                if let Some(&session) = self.serial_to_session.get(&seer)
                    && self.sees(seer, &snapshot)
                {
                    let moving = self.moving_packet(&snapshot, seer);
                    self.send_packet(session, moving).await;
                }
            }
        }
    }

    /// `attacker` attacks or swings at `defender` (RFC-0027): the law weighs it.
    pub(crate) async fn harm(&mut self, attacker: Serial, defender: Serial) {
        let act = self.law.attack(&self.world, attacker, defender, self.tick);
        self.after_act(attacker, act, Some(defender)).await;
    }

    /// Tells `doer` and those around what its act changed (RFC-0027): a new criminal hears so
    /// and turns gray, a crime in a guarded area lets guards be called on it for 15 seconds,
    /// and a new fight redraws both sides.
    pub(crate) async fn after_act(&mut self, doer: Serial, act: Act, other: Option<Serial>) {
        if act.became_criminal {
            self.tell_mobile(doer, "You've committed a criminal act!!")
                .await;
        }
        if act.criminal {
            let in_town = |serial: Serial| {
                self.world.mobile_snapshot(serial).is_ok_and(|snapshot| {
                    !is_labyrinth_facet(&self.world, snapshot.facet)
                        && guarded(&self.config.guarded, snapshot.facet, snapshot.pos)
                })
            };
            if (in_town(doer) || other.is_some_and(in_town))
                && self.law.make_callable(doer, self.tick)
            {
                self.tell_mobile(doer, "Guards can now be called on you!")
                    .await;
            }
        }
        if act.became_criminal || act.new_aggression {
            let mut changed = BTreeSet::from([doer]);
            changed.extend(other);
            self.refresh_notoriety(&changed).await;
        }
    }

    /// `victim` died (RFC-0027): each person whose crime against it was fresh is counted a
    /// murder (`CountMurder`), as if the victim reported it, and the fight is over for everyone
    /// in it.
    pub(crate) async fn judge_death(&mut self, victim: Serial, murderers: &[Serial]) {
        if !in_labyrinth(&self.world, victim) {
            for &murderer in murderers {
                if self
                    .apply_command(GameCommand::CountMurder { murderer, victim })
                    .is_err()
                {
                    continue;
                }
                self.tell_mobile(murderer, "You have been reported for murder!")
                    .await;
                if self.world.murders(murderer) == uo_ecsr::MURDERER_COUNT {
                    self.tell_mobile(murderer, "You are now known as a murderer!")
                        .await;
                }
            }
        }
        let fighters = self.law.end_fights(victim);
        self.refresh_notoriety(&fighters).await;
    }

    /// Plays the law for one tick (RFC-0027): redraws whoever stopped being a criminal or
    /// stopped fighting someone, tells whoever guards can no longer be called on, and sends
    /// away the guards whose work is done (`DespawnCreature`).
    pub(crate) async fn run_law(&mut self) {
        let expired = self.law.expire(self.tick);
        let mut changed: BTreeSet<Serial> = expired.criminals.into_iter().collect();
        for (attacker, defender) in expired.aggressions {
            changed.insert(attacker);
            changed.insert(defender);
        }
        self.refresh_notoriety(&changed).await;
        for mobile in expired.calls {
            self.tell_mobile(mobile, "Guards can no longer be called on you.")
                .await;
        }
        for guard in self.guards.dismissed(&self.world, self.tick) {
            self.remove_from_others_view(guard).await;
            if let Err(rejection) =
                self.apply_command(GameCommand::DespawnCreature { mobile: guard })
            {
                warn!(%guard, ?rejection, "guard not dismissed");
            }
        }
    }

    /// Tells a murderer who just walked into a guarded area that guards can be called on it.
    pub(crate) async fn warn_murderer_entering(
        &self,
        mobile: Serial,
        (facet, pos): (Facet, Point3D),
        now: &MobileSnapshot,
    ) {
        if is_murderer(&self.world, mobile)
            && !is_labyrinth_facet(&self.world, now.facet)
            && !guarded(&self.config.guarded, facet, pos)
            && guarded(&self.config.guarded, now.facet, now.pos)
        {
            self.tell_mobile(mobile, "Guards can now be called on you!")
                .await;
        }
    }

    /// Whether `issuer` is recognized by Rafdonia's law as authorized to seal a crime claim:
    /// a town guard, a [`NpcRole::GuildOfficer`] NPC, or the collective of a guild or of a polity
    /// such as the Crown. No other collective, and no crisis, is one.
    pub(crate) fn is_recognized_authority(&self, issuer: Serial) -> bool {
        let collective = self.world.collective(issuer).ok().flatten();
        collective.is_some_and(|c| c.kind == "guild" || c.kind == "polity")
            || guards::is_guard(&self.world, issuer)
            || npcs::rule_of(&self.world, &self.config.npcs, issuer)
                .is_some_and(|npc| npc.role == Some(NpcRole::GuildOfficer))
    }

    /// Nearest living Guild Officer NPC or town guard within [`EVIDENCE_RANGE`] on `facet`.
    pub(crate) fn nearest_evidence_authority(&self, facet: Facet, pos: Point3D) -> Option<Serial> {
        if is_labyrinth_facet(&self.world, facet) {
            return None;
        }
        let mut found: Vec<(u16, Serial)> = self
            .world
            .mobiles_in_range(facet, pos, EVIDENCE_RANGE)
            .into_iter()
            .filter(|&mobile| {
                self.world.dead(mobile).is_none()
                    && (guards::is_guard(&self.world, mobile)
                        || npcs::rule_of(&self.world, &self.config.npcs, mobile)
                            .is_some_and(|npc| npc.role == Some(NpcRole::GuildOfficer)))
            })
            .filter_map(|mobile| {
                let at = self.world.mobile_snapshot(mobile).ok()?.pos;
                Some((at.chebyshev_distance(pos), mobile))
            })
            .collect();
        found.sort_unstable();
        found.first().map(|&(_, serial)| serial)
    }

    /// Speech entry point for presenting physical crime evidence in Rafdonia: when a living,
    /// standing player says `"evidence"` or `"report"` within [`EVIDENCE_RANGE`] of a Guild
    /// Officer or Guard, opens a `0x6C` target cursor for selecting the sealed document.
    pub(crate) async fn hear_evidence(
        &mut self,
        session: SessionId,
        presenter: Serial,
        text: &str,
    ) {
        if !npcs::says(text, "evidence") && !npcs::says(text, "report") {
            return;
        }
        if self.world.dead(presenter).is_some() || self.world.downed(presenter).is_some() {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(presenter) else {
            return;
        };
        if self.nearest_evidence_authority(me.facet, me.pos).is_none() {
            return;
        }
        self.ask_target(
            session,
            Purpose::PresentEvidence,
            TargetFlags::Neutral,
            false,
        )
        .await;
        self.system_message(
            session,
            "Select the sealed document you wish to present as evidence.",
        )
        .await;
    }

    /// Handles the `0x6C` pick for [`Purpose::PresentEvidence`].
    pub(crate) async fn present_evidence_target(&mut self, session: SessionId, picked: Picked) {
        let Some(&presenter) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(document) = picked else {
            self.system_message(session, "You must present a physical document.")
                .await;
            return;
        };
        // ModernUO `Target.Invoke` refuses any target in a trade. Here only this one has to:
        // it breaks a seal, which neither trade window shows.
        if !self.usable_outside_trade(session, document).await {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(presenter) else {
            return;
        };
        let Some(authority) = self.nearest_evidence_authority(me.facet, me.pos) else {
            self.system_message(
                session,
                "There is no guard or guild officer here to hear you.",
            )
            .await;
            return;
        };
        let _ = self.present_evidence(presenter, authority, document).await;
    }

    /// Verifies a physical crime-evidence `document` presented by `presenter` to `authority`
    /// in Rafdonia (RFC-0027, RFC-0033 Invariant 5).
    ///
    /// Only an intact, authentic, non-revoked [`uo_ecsr::ClaimRecord`] sealed by a recognized
    /// authority, physically carried by `presenter`, alleging a criminal or murder offense
    /// against a living person backed by the document is enforced. Every invalid, forged,
    /// revoked, unsealed, broken, self-sealed, or unrelated document is rejected truthfully
    /// without flagging anyone.
    pub(crate) async fn present_evidence(
        &mut self,
        presenter: Serial,
        authority: Serial,
        document: Serial,
    ) -> Result<CrimeClaimKind, &'static str> {
        if self.world.dead(presenter).is_some() || self.world.downed(presenter).is_some() {
            return Err("You cannot present evidence right now.");
        }
        let Ok(me) = self.world.mobile_snapshot(presenter) else {
            return Err("Unknown presenter.");
        };
        if is_labyrinth_facet(&self.world, me.facet) {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "There is no law to answer for such claims inside the Labyrinth.",
                )
                .await;
        }
        let Ok(officer) = self.world.mobile_snapshot(authority) else {
            return Err("Unknown authority.");
        };
        let valid_authority = self.world.dead(authority).is_none()
            && officer.facet == me.facet
            && officer.pos.chebyshev_distance(me.pos) <= EVIDENCE_RANGE
            && (guards::is_guard(&self.world, authority)
                || npcs::rule_of(&self.world, &self.config.npcs, authority)
                    .is_some_and(|npc| npc.role == Some(NpcRole::GuildOfficer)));
        if !valid_authority {
            return Err("You must stand beside a guard or guild officer in Rafdonia.");
        }

        let Ok(inspection) = self.world.inspect_claim(document, MAX_SEAL_QUALITY) else {
            return self
                .reject_evidence(authority, presenter, "That is not a valid legal document.")
                .await;
        };
        if inspection.holder.controller() != Some(presenter) {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "You must carry the document yourself to present it as evidence.",
                )
                .await;
        }
        let Some(claim) = inspection.claim.as_ref() else {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "That document bears no written claim.",
                )
                .await;
        };
        if claim.revoked {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "That claim has been revoked and cannot be enforced.",
                )
                .await;
        }
        let Some(seal) = inspection.seal else {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "That document bears no authority seal.",
                )
                .await;
        };
        match inspection.verdict {
            SealVerdict::AuthenticIntact => {}
            SealVerdict::Unsealed => {
                return self
                    .reject_evidence(
                        authority,
                        presenter,
                        "That document bears no authority seal.",
                    )
                    .await;
            }
            SealVerdict::AuthenticBroken => {
                return self
                    .reject_evidence(
                        authority,
                        presenter,
                        "That document's seal is broken and cannot be verified.",
                    )
                    .await;
            }
            SealVerdict::DetectedForgery { .. } | SealVerdict::ConvincingForgery { .. } => {
                return self
                    .reject_evidence(
                        authority,
                        presenter,
                        "That seal is counterfeit! This claim is rejected.",
                    )
                    .await;
            }
        }
        if !inspection.objectively_authentic || inspection.issued_by != Some(seal.issuer) {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "That document's seal cannot be verified.",
                )
                .await;
        }
        if !self.is_recognized_authority(seal.issuer) {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "That seal does not bear a recognized authority of Rafdonia.",
                )
                .await;
        }
        let Some(kind) = classify_crime_label(&claim.claim_label) else {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "That document does not allege a criminal offense.",
                )
                .await;
        };
        let accused = claim.subject;
        if !is_person(&self.world, accused)
            || !inspection.backed_entities.contains(&accused)
            || accused == authority
            || guards::is_guard(&self.world, accused)
            || npcs::rule_of(&self.world, &self.config.npcs, accused).is_some()
        {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "That claim does not name a lawful subject.",
                )
                .await;
        }

        // Down in the Labyrinth, or logged out, the accused is out of the law's reach, and a
        // flag would fade before they are back: the document stays whole for later. One answer
        // for both, so it does not tell where they are.
        let away = self
            .world
            .player_character(accused)
            .is_some_and(|character| !character.online);
        if away || in_labyrinth(&self.world, accused) {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "The accused cannot be brought before the law now. Keep that document.",
                )
                .await;
        }

        // Consume the seal through the op-log so the same document cannot be enforced twice.
        if self
            .apply_command(GameCommand::BreakSeal {
                actor: authority,
                document,
            })
            .is_err()
        {
            return self
                .reject_evidence(
                    authority,
                    presenter,
                    "That document's seal could not be processed.",
                )
                .await;
        }

        if kind == CrimeClaimKind::Murder {
            if self
                .apply_command(GameCommand::CountMurder {
                    murderer: accused,
                    victim: claim.beneficiary,
                })
                .is_err()
            {
                return self
                    .reject_evidence(
                        authority,
                        presenter,
                        "The accusation could not be recorded.",
                    )
                    .await;
            }
            self.tell_mobile(accused, "You have been reported for murder!")
                .await;
            if self.world.murders(accused) == uo_ecsr::MURDERER_COUNT {
                self.tell_mobile(accused, "You are now known as a murderer!")
                    .await;
            }
        }
        let became_criminal = self.law.commit_crime(accused, self.tick);
        let act = Act {
            criminal: true,
            became_criminal,
            new_aggression: false,
        };
        self.after_act(accused, act, Some(authority)).await;

        let accused_name = self.name_of(accused);
        let reply = match kind {
            CrimeClaimKind::Murder => format!(
                "The seal holds true. {accused_name} is charged with murder and marked by Rafdonia's law."
            ),
            CrimeClaimKind::Criminal => format!(
                "The seal holds true. {accused_name} is declared a criminal under Rafdonia's law."
            ),
        };
        self.say_to_or_as(authority, presenter, &reply).await;
        Ok(kind)
    }

    async fn reject_evidence(
        &self,
        authority: Serial,
        presenter: Serial,
        text: &'static str,
    ) -> Result<CrimeClaimKind, &'static str> {
        self.say_to_or_as(authority, presenter, text).await;
        Err(text)
    }

    async fn say_to_or_as(&self, authority: Serial, presenter: Serial, text: &str) {
        if self.world.contains(authority) {
            self.npc_say(authority, text).await;
        } else {
            self.tell_mobile(presenter, text).await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_ecsr::Creature;

    fn person(world: &mut EcsrWorld, name: &str, x: u16) -> Serial {
        world
            .spawn_mobile(
                name,
                None,
                Facet::Felucca,
                Point3D::new(x, 1600, 0),
                Some(0x190),
            )
            .expect("spawn")
    }

    fn creature(world: &mut EcsrWorld, body: u16, temper: Temper) -> Serial {
        let mobile = world
            .spawn_mobile(
                "a thing",
                None,
                Facet::Felucca,
                Point3D::new(1500, 1600, 0),
                Some(body),
            )
            .expect("spawn");
        world
            .set_creature(
                mobile,
                Creature {
                    home: Point3D::new(1500, 1600, 0),
                    range: 0,
                    temper,
                    damage: None,
                },
            )
            .expect("creature");
        mobile
    }

    #[test]
    fn people_are_blue_monsters_red_animals_gray_and_guards_blue() {
        let mut world = EcsrWorld::new();
        let ann = person(&mut world, "Ann", 1495);
        let bob = person(&mut world, "Bob", 1496);
        let orc = creature(&mut world, 0x11, Temper::Aggressive);
        let rabbit = creature(&mut world, 0xCD, Temper::Timid);
        let guard = creature(&mut world, 0x190, Temper::Guard);
        let law = Law::default();
        let of = |target| law.notoriety(&world, Some(ann), target, 0);
        assert_eq!(of(bob), Notoriety::Innocent);
        assert_eq!(of(orc), Notoriety::Murderer);
        assert_eq!(of(rabbit), Notoriety::CanBeAttacked);
        assert_eq!(of(guard), Notoriety::Innocent);
    }

    #[test]
    fn a_pet_looks_like_its_master_and_harming_it_is_like_harming_its_master() {
        let mut world = EcsrWorld::new();
        let ann = person(&mut world, "Ann", 1495);
        let bob = person(&mut world, "Bob", 1496);
        let horse = creature(&mut world, 0xC8, Temper::Calm);
        let wolf = creature(&mut world, 0x19, Temper::Aggressive);
        world.tame(horse, ann).expect("Ann tames the horse");
        world.tame(wolf, ann).expect("Ann tames the wolf");
        let mut law = Law::default();
        assert_eq!(
            law.notoriety(&world, Some(bob), horse, 0),
            Notoriety::Innocent
        );
        assert_eq!(
            law.notoriety(&world, Some(bob), wolf, 0),
            Notoriety::Innocent,
            "a tamed monster is no longer red"
        );
        assert!(!law.attack(&world, ann, horse, 1).criminal, "it is hers");
        assert!(law.attack(&world, bob, horse, 1).criminal);
        assert_eq!(
            law.notoriety(&world, Some(ann), wolf, 2),
            Notoriety::Innocent
        );
        assert_eq!(
            law.notoriety(&world, Some(ann), bob, 2),
            Notoriety::Criminal,
            "Bob is a criminal now"
        );
    }

    #[test]
    fn attacking_an_innocent_is_a_crime_and_fighting_back_is_not() {
        let mut world = EcsrWorld::new();
        let ann = person(&mut world, "Ann", 1495);
        let bob = person(&mut world, "Bob", 1496);
        let carl = person(&mut world, "Carl", 1497);
        let mut law = Law::default();

        let act = law.attack(&world, ann, bob, 10);
        assert_eq!(
            act,
            Act {
                criminal: true,
                became_criminal: true,
                new_aggression: true,
            }
        );
        assert_eq!(
            law.notoriety(&world, Some(bob), ann, 10),
            Notoriety::Criminal
        );
        assert_eq!(
            law.notoriety(&world, Some(carl), ann, 10),
            Notoriety::Criminal
        );
        // Bob fights back: Ann is a criminal, so it is no crime.
        let back = law.attack(&world, bob, ann, 11);
        assert!(!back.criminal);
        assert!(!law.is_criminal(bob, 11));
        // Bob fought back, so Ann's next blow is no new crime, but the fight stays one: it
        // still counts as a murder if Bob dies.
        let again = law.attack(&world, ann, bob, 12);
        assert_eq!(again, Act::default());
        assert_eq!(law.murderers_of(&world, bob, 12), vec![ann]);

        // The crime runs out first, then each side's attack, two minutes after its last blow.
        let expired = law.expire(10 + CRIMINAL_TICKS);
        assert_eq!(expired.criminals, vec![ann]);
        assert!(expired.aggressions.is_empty());
        assert_eq!(
            law.expire(11 + AGGRESSION_TICKS).aggressions,
            vec![(bob, ann)]
        );
        assert_eq!(
            law.expire(12 + AGGRESSION_TICKS).aggressions,
            vec![(ann, bob)]
        );

        // Once the crime ran out, Ann stays gray to Bob alone while her attack lasts.
        let mut law2 = Law::default();
        law2.attack(&world, ann, bob, 0);
        law2.criminal_until.clear();
        assert_eq!(
            law2.notoriety(&world, Some(bob), ann, 1),
            Notoriety::CanBeAttacked
        );
        assert_eq!(
            law2.notoriety(&world, Some(carl), ann, 1),
            Notoriety::Innocent
        );
        // Ann's crime does not make Bob attackable to Ann.
        assert_eq!(
            law2.notoriety(&world, Some(ann), bob, 1),
            Notoriety::Innocent
        );
    }

    #[test]
    fn creatures_commit_no_crimes_and_attacking_one_is_none() {
        let mut world = EcsrWorld::new();
        let ann = person(&mut world, "Ann", 1495);
        let orc = creature(&mut world, 0x11, Temper::Aggressive);
        let guard = creature(&mut world, 0x190, Temper::Guard);
        let mut law = Law::default();
        assert_eq!(law.attack(&world, orc, ann, 0), Act::default());
        assert!(!law.attack(&world, ann, orc, 0).criminal);
        assert!(
            law.attack(&world, ann, guard, 0).criminal,
            "a guard is innocent"
        );
    }

    #[test]
    fn a_fresh_crime_against_a_dead_person_is_a_murder() {
        let mut world = EcsrWorld::new();
        let ann = person(&mut world, "Ann", 1495);
        let bob = person(&mut world, "Bob", 1496);
        let carl = person(&mut world, "Carl", 1497);
        let orc = creature(&mut world, 0x11, Temper::Aggressive);
        let mut law = Law::default();
        law.attack(&world, ann, bob, 0);
        law.attack(&world, carl, ann, 1); // no crime: Ann is a criminal
        law.attack(&world, orc, bob, 1);
        assert_eq!(law.murderers_of(&world, bob, 5), vec![ann]);
        assert!(law.murderers_of(&world, ann, 5).is_empty());
        assert!(
            law.murderers_of(&world, bob, AGGRESSION_TICKS).is_empty(),
            "a stale crime counts no murder"
        );
        assert!(law.murderers_of(&world, orc, 5).is_empty());
    }

    #[test]
    fn looting_an_innocent_corpse_is_a_crime_except_for_its_killers() {
        let mut world = EcsrWorld::new();
        let ann = person(&mut world, "Ann", 1495);
        let bob = person(&mut world, "Bob", 1496);
        let carl = person(&mut world, "Carl", 1497);
        let corpse = Serial::new(0x4000_0100);
        let other = Serial::new(0x4000_0101);
        let mut law = Law::default();
        law.attack(&world, ann, bob, 0);
        law.corpse_fell(&world, bob, corpse, 5);
        let alone = Parties::default();
        assert_eq!(
            law.loot(&world, &alone, ann, corpse, 6),
            None,
            "its killer loots freely"
        );
        assert_eq!(
            law.loot(&world, &alone, bob, corpse, 6),
            None,
            "its owner too"
        );
        let act = law.loot(&world, &alone, carl, corpse, 6).expect("a crime");
        assert!(act.became_criminal);
        assert_eq!(
            law.loot(&world, &alone, carl, other, 6),
            None,
            "a corpse it never saw"
        );

        // A criminal's corpse is free to loot.
        law.corpse_fell(&world, ann, other, 7);
        let dave = person(&mut world, "Dave", 1498);
        assert_eq!(law.loot(&world, &alone, dave, other, 8), None);
        law.corpse_gone(corpse);
        assert_eq!(law.loot(&world, &alone, dave, corpse, 9), None);
    }

    /// A corpse whose owner died in Rafdonia, carried down to the Labyrinth, is free to loot
    /// there, and so is one left above to whoever is below.
    #[test]
    fn looting_in_the_labyrinth_is_no_crime() {
        let mut world = EcsrWorld::new();
        let floor = uo_ecsr::floor_facet(1).expect("floor 1");
        let above = Point3D::new(1496, 1600, 0);
        let bob = person(&mut world, "Bob", 1496);
        let carl = person(&mut world, "Carl", 1497);
        let corpse = world
            .spawn_item("corpse of Bob", None, Some(uo_ecsr::CORPSE_GRAPHIC))
            .expect("a corpse");
        let mut law = Law::default();
        let alone = Parties::default();
        for (corpse_at, carl_at, crime) in [
            (floor, Facet::Felucca, false),
            (Facet::Felucca, floor, false),
            (floor, floor, false),
            (Facet::Felucca, Facet::Felucca, true),
        ] {
            world
                .place_item_on_ground(corpse, Facet::Felucca, above)
                .expect("lay");
            law.corpse_fell(&world, bob, corpse, 5);
            world
                .place_item_on_ground(corpse, corpse_at, above)
                .expect("lay");
            world
                .set_mobile_position(carl, carl_at, above)
                .expect("stand");
            let act = law.loot(&world, &alone, carl, corpse, 6);
            assert_eq!(act.is_some(), crime, "{corpse_at:?}, {carl_at:?}");
        }
    }

    #[test]
    fn a_label_alleges_a_crime_by_its_whole_words() {
        for (label, kind) in [
            (
                "Murder in the Labyrinth: Floor 1",
                Some(CrimeClaimKind::Murder),
            ),
            ("Report of a HOMICIDE", Some(CrimeClaimKind::Murder)),
            ("Bounty Warrant", Some(CrimeClaimKind::Criminal)),
            ("looting, floor 2", Some(CrimeClaimKind::Criminal)),
            ("Writ of Execution: 500gp", None),
            ("Warranty of a cart", None),
            ("Deed of Lootfield Farm", None),
            ("Debt IOU: 500gp", None),
        ] {
            assert_eq!(classify_crime_label(label), kind, "{label}");
        }
    }

    #[test]
    fn a_guard_window_opens_once_and_closes() {
        let mut law = Law::default();
        let ann = Serial::new(1);
        assert!(law.make_callable(ann, 0));
        assert!(!law.make_callable(ann, 10), "a second crime only renews it");
        assert!(law.is_callable(ann, 10 + GUARD_CALL_TICKS - 1));
        assert_eq!(law.expire(10 + GUARD_CALL_TICKS).calls, vec![ann]);
        assert!(law.make_callable(ann, 400));
        law.called(ann);
        assert!(!law.is_callable(ann, 401));
    }

    #[test]
    fn britain_holds_the_birth_tile_and_not_the_graveyard() {
        let areas = GuardedArea::britain();
        assert!(guarded(
            &areas,
            Facet::Felucca,
            Point3D::new(1495, 1629, 10)
        ));
        assert!(!guarded(
            &areas,
            Facet::Felucca,
            Point3D::new(1367, 1474, 0)
        ));
        assert!(!guarded(
            &areas,
            Facet::Trammel,
            Point3D::new(1495, 1629, 10)
        ));
    }

    #[test]
    fn a_blow_between_people_keeps_both_in_the_heat_of_battle_for_thirty_seconds() {
        let mut world = EcsrWorld::new();
        let ann = person(&mut world, "Ann", 1495);
        let bob = person(&mut world, "Bob", 1496);
        let carl = person(&mut world, "Carl", 1497);
        let orc = creature(&mut world, 0x11, Temper::Aggressive);
        let mut law = Law::default();

        law.attack(&world, ann, bob, 100);
        law.attack(&world, ann, orc, 100);
        assert!(law.in_combat_heat(&world, ann, 100));
        assert!(law.in_combat_heat(&world, bob, 100 + COMBAT_HEAT_TICKS - 1));
        assert!(!law.in_combat_heat(&world, bob, 100 + COMBAT_HEAT_TICKS));
        assert!(!law.in_combat_heat(&world, carl, 100));
        // A fight with a creature is not one a gate refuses.
        let mut law = Law::default();
        law.attack(&world, ann, orc, 100);
        assert!(!law.in_combat_heat(&world, ann, 100));
    }
}
