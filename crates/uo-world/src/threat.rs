//! Threat (RFC-0051): the stat every mobile has, player and enemy alike, and whom a creature
//! fights because of it.
//!
//! **The stat** ([`threat_of`]) says how dangerous someone is by what it is and wears: what its
//! blows and its essences take, how many hits it has and how well it is armored. It is read from
//! the world each time and never stored, so it cannot disagree with what it comes from.
//!
//! **Whom a creature goes for** weighs that stat with what happened in the fight ([`Foe::points`]):
//! the grudge it holds against whoever hurt it, taunted it or healed its foe, whether it saw them
//! cast, how far they are, how close to falling, and how many others are on them already.
//! Intelligence decides how much a creature makes of casters and of the wounded, so a ghoul goes
//! for whoever hurts it and a captain for whoever mends or casts.
//!
//! Grudges and reckoned threats are planner state, like the swing timers of `combat.rs`: never
//! saved, logged or replayed. What the shard does with them is an `Attack` command.
//!
//! Its cost follows the creatures that fight: each looks for a better foe once every
//! [`THINK_PERIOD`] ticks, not all on the same one, and a threat is reckoned at most once every
//! [`THREAT_FRESH`].

use std::collections::{BTreeMap, BTreeSet};

use uo_ecsr::{CombatCmd, Creature, EcsrWorld, GameCommand, Temper, essence_strike_damage};
use uo_types::{Notoriety, Serial};

use crate::armor::WornArmor;
use crate::combat::{CHASE_RANGE, status_damage, swing_ticks};
use crate::creature_casts::innate;
use crate::creatures::AGGRO_RANGE;
use crate::fight_numbers::*;
use crate::physical_verbs::in_sight;
use crate::state::ShardState;
use crate::weapons;

/// Grudges are kept in hundredths of a point, so that light blows count too.
const GRUDGE_UNIT: u32 = 100;

/// How dangerous `mobile` is: `1` for a rabbit, about 15 for someone new with bare hands, past a
/// hundred for a master at arms. The sum of
///
/// - the damage of its blows over [`THREAT_WINDOW`], by its weapon, skill, Tactics and Strength
///   (a creature's blows land for half, RFC-0023 §3);
/// - the damage of [`THREAT_CASTS`] casts of its best essence, while its soul power pays for one,
///   or of a creature's own power over [`THREAT_WINDOW`];
/// - its max hits and its armor.
pub(crate) fn threat_of(content: &crate::Content, world: &EcsrWorld, mobile: Serial) -> u16 {
    let Ok(vitals) = world.vitals_of(mobile) else {
        return 0;
    };
    let weapon = weapons::wielded(world, mobile);
    let (least, most) = status_damage(&content.skills, world, mobile);
    let mut blow = u64::from(least) + u64::from(most);
    if world.creature(mobile).is_some() {
        blow /= 2;
    }
    let skill = world
        .skills_of(mobile)
        .ok()
        .map_or(0, |skills| u64::from(skills.get(weapon.skill).base));
    // `blow` is twice the average; a skill of 0 lands half of its blows, one of 50 all of them.
    let blows = blow * THREAT_WINDOW * (skill + 500)
        / (2 * 1_000 * swing_ticks(vitals.stam_max, weapon.speed).max(1));
    let magic = match innate(&content.catalog, world, mobile) {
        Some(power) => power.damage_over(THREAT_WINDOW),
        None => strike_of(world, mobile) * THREAT_CASTS,
    };
    let body = u64::from(vitals.hits_max) / THREAT_HITS
        + u64::from(WornArmor::of(world, mobile).total()) / THREAT_ARMOR;
    u16::try_from(blows + magic + body)
        .unwrap_or(u16::MAX)
        .max(1)
}

/// What the best strike `mobile` can cast now takes: `0` for whoever holds no such essence or has
/// no soul power left for it.
fn strike_of(world: &EcsrWorld, mobile: Serial) -> u64 {
    if !world.is_explorer(mobile) {
        return 0;
    }
    let soul = world
        .explorer_progress(mobile)
        .map_or(0, |progress| progress.soul_power);
    let held = world.held_essences(mobile).unwrap_or_default();
    held.into_iter()
        .filter_map(|(essence, _)| world.essence_props(essence))
        .filter(|&props| uo_ecsr::essence_cast_soul_cost(props) <= soul)
        .flat_map(|props| {
            (0_u8..4)
                .filter(move |&slot| props.active_ids[usize::from(slot)] != 0)
                .map(move |slot| u64::from(essence_strike_damage(props, slot)))
        })
        .max()
        .unwrap_or(0)
}

/// What a creature holds against someone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Grudge {
    /// In hundredths of a point, as it was at `at`.
    amount: u32,
    at: u64,
}

impl Grudge {
    /// What is left of it at `tick`, in hundredths of a point.
    fn left(self, tick: u64) -> u32 {
        let age = tick.saturating_sub(self.at).min(GRUDGE_FADE);
        let left = u64::from(self.amount) * (GRUDGE_FADE - age) / GRUDGE_FADE;
        u32::try_from(left).unwrap_or(u32::MAX)
    }
}

/// What a creature weighs of someone it may fight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Foe {
    threat: u16,
    /// In points.
    grudge: u32,
    distance: u16,
    /// Whether it was seen casting lately.
    caster: bool,
    /// Whether it is nearly down.
    wounded: bool,
    /// Other creatures that fight it.
    crowd: u16,
}

impl Foe {
    /// How much a creature of `cunning` percent wants to fight it.
    fn points(self, cunning: u16) -> i64 {
        let shrewd = |points: i64| points * i64::from(cunning) / 100;
        let mut points = i64::from(self.threat) + i64::from(self.grudge);
        if self.caster {
            points += shrewd(CASTER_POINTS);
        }
        if self.wounded {
            points += shrewd(WOUNDED_POINTS);
        }
        points
            - i64::from(self.distance) * TILE_POINTS
            - i64::from(self.crowd.saturating_sub(CROWD)) * CROWD_POINTS
    }
}

/// How a creature tells whom it may fight.
pub(crate) struct Senses<'a> {
    /// Whether someone is a player in the game.
    pub is_player: &'a dyn Fn(Serial) -> bool,
    /// Whether nothing stands between two mobiles.
    pub sees: &'a dyn Fn(Serial, Serial) -> bool,
    /// Validated world content (RFC-0055 step 1a).
    pub content: &'a crate::Content,
}

/// What the creatures make of whoever they fight. Never saved.
#[derive(Debug, Default)]
pub(crate) struct Threats {
    /// Each threat reckoned, and the tick it is good until.
    reckoned: BTreeMap<Serial, (u16, u64)>,
    /// By creature, then by whom it is held against.
    grudges: BTreeMap<Serial, BTreeMap<Serial, Grudge>>,
    /// The tick each caster last cast.
    casts: BTreeMap<Serial, u64>,
    /// The tick until which a creature stays on its foe.
    held: BTreeMap<Serial, u64>,
    /// The tick each creature was last hurt.
    hurt_at: BTreeMap<Serial, u64>,
    /// By creature and foe, until when it leaves alone one it found no way to.
    shunned: BTreeMap<(Serial, Serial), u64>,
    /// Until when each creature that called for help does not call again.
    called: BTreeMap<Serial, u64>,
    /// Who hurt each creature since it was last whole, for its kill to count for them
    /// ([`ShardState::learners`]).
    blows: BTreeMap<Serial, BTreeSet<Serial>>,
    /// Whoever fought somebody on the last tick.
    fighting: BTreeSet<Serial>,
}

/// The creature `mobile` is, if it picks its own fights: a wild one that is neither timid nor a
/// guard, who goes for whom it was called on.
pub(crate) fn fighter(world: &EcsrWorld, mobile: Serial) -> Option<Creature> {
    let creature = world.creature(mobile)?;
    let own_will = !matches!(creature.temper, Temper::Timid | Temper::Guard)
        && world.controlled_by(mobile).is_none();
    own_will.then_some(creature)
}

/// How much `creature` makes of what a clever foe would, in percent, by its Intelligence.
fn cunning(world: &EcsrWorld, creature: Serial) -> u16 {
    let stats = world.stats_of(creature).ok().flatten().unwrap_or_default();
    let [least, most] = CUNNING;
    stats
        .int_val
        .saturating_mul(CUNNING_PER_INT)
        .clamp(least, most)
}

/// Whether a creature can fight `mobile`: on its feet, seen, and not one nobody can harm.
fn is_prey(world: &EcsrWorld, mobile: Serial) -> bool {
    world.dead(mobile).is_none()
        && world.downed(mobile).is_none()
        && world.hidden(mobile).is_none()
        && !world.put_away(mobile)
        && world.vitals_of(mobile).is_ok_and(|vitals| vitals.hits > 0)
}

impl Threats {
    /// [`threat_of`] `mobile`, reckoned again once every [`THREAT_FRESH`] ticks.
    pub(crate) fn stat(
        &mut self,
        content: &crate::Content,
        world: &EcsrWorld,
        mobile: Serial,
        tick: u64,
    ) -> u16 {
        match self.reckoned.get(&mobile) {
            Some(&(threat, until)) if tick < until => threat,
            _ => {
                let threat = threat_of(content, world, mobile);
                self.reckoned.insert(mobile, (threat, tick + THREAT_FRESH));
                threat
            }
        }
    }

    /// `creature` holds `points` hundredths more against `foe` from `tick` on.
    fn resent(&mut self, creature: Serial, foe: Serial, points: u32, tick: u64) {
        let against = self.grudges.entry(creature).or_default();
        let left = against.get(&foe).map_or(0, |grudge| grudge.left(tick));
        against.insert(
            foe,
            Grudge {
                amount: left.saturating_add(points),
                at: tick,
            },
        );
    }

    /// `by` took `damage` hits from `struck`, which holds it against it if it is a creature that
    /// picks its fights: the larger a share of its hits, the more.
    pub(crate) fn hurt(
        &mut self,
        world: &EcsrWorld,
        struck: Serial,
        by: Serial,
        damage: u16,
        tick: u64,
    ) {
        if damage > 0 && struck != by && world.creature(struck).is_some() {
            self.blows.entry(struck).or_default().insert(by);
        }
        if struck != by && fighter(world, struck).is_some() {
            self.resent(struck, by, share(world, struck, damage), tick);
            self.hurt_at.insert(struck, tick);
        }
    }

    /// Who hurt `creature` since it was last whole. It is forgotten: the creature is dead.
    pub(crate) fn blows_on(&mut self, creature: Serial) -> BTreeSet<Serial> {
        self.blows.remove(&creature).unwrap_or_default()
    }

    /// `creature` found no way to `foe`: it leaves it alone for [`SHUN`] ticks.
    pub(crate) fn shun(&mut self, creature: Serial, foe: Serial, tick: u64) {
        self.shunned.insert((creature, foe), tick + SHUN);
    }

    /// Whom `creature`, that `foe` just hurt, calls to its side: others of its name within
    /// [`CALL_RANGE`] that fight nobody and are aggressive, the nearest first. Each takes the
    /// foe for its own if it sees it (the next [`Self::turns`]); the others are returned, to come
    /// and see. A creature calls once every [`CALL_PERIOD`].
    pub(crate) fn call(
        &mut self,
        world: &EcsrWorld,
        creature: Serial,
        foe: Serial,
        tick: u64,
        senses: &Senses<'_>,
    ) -> Vec<Serial> {
        if self
            .called
            .get(&creature)
            .is_some_and(|&until| tick < until)
            || fighter(world, creature).is_none_or(|c| c.temper != Temper::Aggressive)
        {
            return Vec::new();
        }
        self.called.insert(creature, tick + CALL_PERIOD);
        let Ok(me) = world.mobile_snapshot(creature) else {
            return Vec::new();
        };
        // One no rule spawned has no kind.
        if me.rule_key.is_none() {
            return Vec::new();
        }
        let mut kin: Vec<(u16, Serial)> = world
            .mobiles_in_range(me.facet, me.pos, CALL_RANGE)
            .into_iter()
            .filter(|&other| {
                other != creature
                    && other != foe
                    && fighter(world, other).is_some_and(|c| c.temper == Temper::Aggressive)
                    && world.combatant(other).is_none()
            })
            .filter_map(|other| {
                let them = world.mobile_snapshot(other).ok()?;
                (them.rule_key == me.rule_key).then(|| (them.pos.chebyshev_distance(me.pos), other))
            })
            .collect();
        kin.sort_unstable();
        kin.truncate(CALL_MOST);
        let mut blind = Vec::new();
        for (_, other) in kin {
            self.resent(other, foe, CALL_GRUDGE * GRUDGE_UNIT, tick);
            self.fighting.insert(other);
            if !(senses.sees)(other, foe) {
                blind.push(other);
            }
        }
        blind
    }

    /// Whether `creature` went further from home than it fights, and nobody hurts it there.
    fn is_astray(&self, world: &EcsrWorld, creature: Serial, tick: u64) -> bool {
        let (Some(wild), Ok(me)) = (fighter(world, creature), world.mobile_snapshot(creature))
        else {
            return false;
        };
        let hurt = self.hurt_at.get(&creature);
        me.pos.chebyshev_distance(wild.home) > u16::from(wild.range) + FIGHT_LEASH
            && hurt.is_none_or(|&at| tick >= at + LEASH_CALM)
    }

    /// `healer` gave `patient` back `hits`: every creature that fights the patient holds it
    /// against the healer, though less than a blow.
    pub(crate) fn healed(
        &mut self,
        world: &EcsrWorld,
        healer: Serial,
        patient: Serial,
        hits: u16,
        tick: u64,
    ) {
        for (creature, foe) in world.combatants() {
            if foe == patient && creature != healer && fighter(world, creature).is_some() {
                let points = share(world, creature, hits).saturating_mul(HEALER_PERCENT) / 100;
                self.resent(creature, healer, points, tick);
            }
        }
    }

    /// `caster` cast for everyone to see.
    pub(crate) fn cast(&mut self, caster: Serial, tick: u64) {
        self.casts.insert(caster, tick);
    }

    /// `by` took hold of `creature`.
    pub(crate) fn grappled(&mut self, creature: Serial, by: Serial, tick: u64) {
        self.resent(creature, by, GRAPPLE_GRUDGE * GRUDGE_UNIT, tick);
    }

    /// `by` taunted `creature`, which stays on it for [`TAUNT_HOLD`] whatever others do.
    pub(crate) fn taunted(&mut self, creature: Serial, by: Serial, tick: u64) {
        self.resent(creature, by, TAUNT_GRUDGE * GRUDGE_UNIT, tick);
        self.held.insert(creature, tick + TAUNT_HOLD);
    }

    /// What `creature` holds against `foe` at `tick`, in points.
    pub(crate) fn grudge(&self, creature: Serial, foe: Serial, tick: u64) -> u32 {
        let held = self.grudges.get(&creature).and_then(|all| all.get(&foe));
        held.map_or(0, |grudge| grudge.left(tick)) / GRUDGE_UNIT
    }

    /// The creatures that turn on someone else at `tick`, each with its new foe, by ascending
    /// serial: one whose foe is gone, fell or got away takes the next at once, and one still
    /// fighting looks for a better foe once every [`THINK_PERIOD`] ticks, unless it just turned
    /// or was taunted. One too far from home gets `None`: it lets go and heads back.
    pub(crate) fn turns(
        &mut self,
        world: &EcsrWorld,
        tick: u64,
        senses: &Senses<'_>,
    ) -> Vec<(Serial, Option<Serial>)> {
        let fights = world.combatants();
        let mut crowds: BTreeMap<Serial, u16> = BTreeMap::new();
        for &(_, foe) in &fights {
            *crowds.entry(foe).or_default() += 1;
        }
        // Who among them picks its own fights is asked only of those that would turn.
        let now: BTreeSet<Serial> = fights.iter().map(|&(mobile, _)| mobile).collect();
        let thinks = |mobile: Serial| (u64::from(mobile.raw()) + tick).is_multiple_of(THINK_PERIOD);
        let mut turns = Vec::new();
        for lost in std::mem::take(&mut self.fighting) {
            if !now.contains(&lost)
                && let Some(foe) = self.pick(world, lost, None, &crowds, tick, senses)
            {
                turns.push((lost, Some(foe)));
            }
        }
        for (creature, foe) in fights {
            if !thinks(creature) || fighter(world, creature).is_none() {
                continue;
            }
            if self.is_astray(world, creature, tick) {
                self.grudges.remove(&creature);
                turns.push((creature, None));
                continue;
            }
            let held = self.held.get(&creature).is_some_and(|&until| tick < until);
            if !held
                && let Some(better) = self.pick(world, creature, Some(foe), &crowds, tick, senses)
                && better != foe
            {
                self.held.insert(creature, tick + TURN_HOLD);
                turns.push((creature, Some(better)));
            }
        }
        self.fighting = now;
        for (creature, foe) in &turns {
            if foe.is_none() {
                self.fighting.remove(creature);
            }
        }
        self.forget(world, tick);
        turns.sort_unstable();
        turns
    }

    /// Whom `creature`, that fights nobody, goes for at `tick`.
    pub(crate) fn first_foe(
        &mut self,
        world: &EcsrWorld,
        creature: Serial,
        tick: u64,
        senses: &Senses<'_>,
    ) -> Option<Serial> {
        self.pick(world, creature, None, &BTreeMap::new(), tick, senses)
    }

    /// The foe `creature` wants most at `tick`: of those it holds a grudge against within
    /// [`CHASE_RANGE`] and, when it is aggressive, the players within [`AGGRO_RANGE`]. It goes for
    /// nobody it does not see. Fighting `current`, it keeps it unless another is worth
    /// [`TURN_POINTS`] more.
    fn pick(
        &mut self,
        world: &EcsrWorld,
        creature: Serial,
        current: Option<Serial>,
        crowds: &BTreeMap<Serial, u16>,
        tick: u64,
        senses: &Senses<'_>,
    ) -> Option<Serial> {
        let temper = fighter(world, creature)?.temper;
        let me = world.mobile_snapshot(creature).ok()?;
        if world
            .vitals_of(creature)
            .is_ok_and(|vitals| vitals.hits == 0)
        {
            return None;
        }
        if current.is_none() && self.is_astray(world, creature, tick) {
            return None;
        }
        let cunning = cunning(world, creature);
        let mut wanted: Vec<(i64, Serial)> = Vec::new();
        for other in world.mobiles_in_range(me.facet, me.pos, CHASE_RANGE) {
            let grudge = self.grudge(creature, other, tick);
            let player = temper == Temper::Aggressive && (senses.is_player)(other);
            let shunned = self.shunned.get(&(creature, other));
            if other == creature
                || shunned.is_some_and(|&until| tick < until)
                || (current != Some(other) && grudge == 0 && !player)
                || !is_prey(world, other)
            {
                continue;
            }
            let Ok(them) = world.mobile_snapshot(other) else {
                continue;
            };
            let distance = them.pos.chebyshev_distance(me.pos);
            if them.notoriety == Notoriety::Invulnerable
                || (current != Some(other) && grudge == 0 && distance > AGGRO_RANGE)
            {
                continue;
            }
            let wounded = world.vitals_of(other).is_ok_and(|vitals| {
                u32::from(vitals.hits) * 100 < u32::from(vitals.hits_max) * WOUNDED_PERCENT
            });
            let others = crowds.get(&other).copied().unwrap_or(0);
            let foe = Foe {
                threat: self.stat(senses.content, world, other, tick),
                grudge,
                distance,
                caster: self
                    .casts
                    .get(&other)
                    .is_some_and(|&at| tick < at + CASTER_MEMORY),
                wounded,
                crowd: others.saturating_sub(u16::from(current == Some(other))),
            };
            let stays = if current == Some(other) {
                TURN_POINTS
            } else {
                0
            };
            wanted.push((foe.points(cunning) + stays, other));
        }
        // The most wanted first, the lowest serial on a tie. Sight is asked last, as it costs
        // the most: often only of the first.
        wanted.sort_unstable_by_key(|&(points, other)| (std::cmp::Reverse(points), other));
        wanted
            .into_iter()
            .map(|(_, other)| other)
            .find(|&other| current == Some(other) || (senses.sees)(creature, other))
    }

    /// Drops what no longer matters: who hurt a creature as soon as it is whole, the rest once
    /// every [`GRUDGE_FADE`] ticks.
    fn forget(&mut self, world: &EcsrWorld, tick: u64) {
        self.blows.retain(|&creature, _| {
            let vitals = world.vitals_of(creature);
            vitals.is_ok_and(|vitals| vitals.hits < vitals.hits_max)
        });
        if !tick.is_multiple_of(GRUDGE_FADE) {
            return;
        }
        self.reckoned.retain(|_, &mut (_, until)| tick < until);
        self.casts.retain(|_, &mut at| tick < at + CASTER_MEMORY);
        self.held.retain(|_, &mut until| tick < until);
        self.hurt_at.retain(|_, &mut at| tick < at + LEASH_CALM);
        self.shunned.retain(|_, &mut until| tick < until);
        self.called.retain(|_, &mut until| tick < until);
        self.grudges.retain(|&creature, against| {
            against.retain(|&foe, grudge| grudge.left(tick) > 0 && world.contains(foe));
            !against.is_empty() && world.contains(creature)
        });
    }
}

/// The grudge `hits` are worth to `creature`, in hundredths of a point, by the share of its own.
fn share(world: &EcsrWorld, creature: Serial, hits: u16) -> u32 {
    let most = world.vitals_of(creature).map_or(1, |v| v.hits_max.max(1));
    u32::from(hits) * 100 * GRUDGE_PER_PERCENT * GRUDGE_UNIT / u32::from(most)
}

impl ShardState {
    /// `by` took `damage` hits from `struck`: a creature holds it against it and calls its kin,
    /// and those that do not see who did it come and see (RFC-0051 §5).
    pub(crate) fn wounded(&mut self, struck: Serial, by: Serial, damage: u16) {
        self.threats
            .hurt(&self.world, struck, by, damage, self.tick);
        if damage == 0 || !self.world.contains(struck) {
            return;
        }
        let blind = self.with_threats(|threats, world, tick, senses| {
            threats.call(world, struck, by, tick, senses)
        });
        if let Ok(caller) = self.world.mobile_snapshot(struck) {
            for creature in blind {
                self.wander.hear(creature, caller.pos);
            }
        }
    }

    /// The creatures that turn on another foe at the running tick do (`Attack`).
    pub(crate) async fn run_threats(&mut self) {
        let turns =
            self.with_threats(|threats, world, tick, senses| threats.turns(world, tick, senses));
        for (mobile, target) in turns {
            let idle = self.world.combatant(mobile).is_none();
            let attack = GameCommand::Combat(CombatCmd::Attack { mobile, target });
            if self.apply_command(attack).is_err() {
                continue;
            }
            if let Some(foe) = target {
                // Its new foe may fall before the next tick, and it must know that it lost one.
                self.threats.fighting.insert(mobile);
                if idle {
                    self.combat.notice(mobile, self.tick);
                }
                self.face(mobile, foe).await;
            }
        }
    }

    /// Runs `ask` over the creatures' threats with what they sense.
    pub(crate) fn with_threats<T>(
        &mut self,
        ask: impl FnOnce(&mut Threats, &EcsrWorld, u64, &Senses<'_>) -> T,
    ) -> T {
        let Self {
            threats,
            world,
            serial_to_session,
            config,
            tick,
            ..
        } = self;
        let (world, terrain) = (&*world, config.terrain.as_deref());
        let senses = Senses {
            is_player: &|serial| serial_to_session.contains_key(&serial),
            sees: &|a, b| in_sight(world, terrain, a, b).is_ok(),
            content: &config.content,
        };
        ask(threats, world, *tick, &senses)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::command::{CommandRules, execute};
    use uo_ecsr::CreatureCmd;
    use uo_ecsr::{CreatureStats, DamageRange, Stats};
    use uo_types::{Facet, Layer, Point3D};

    fn person(world: &mut EcsrWorld, name: &str, x: u16) -> Serial {
        let at = Point3D::new(x, 100, 0);
        world
            .spawn_mobile(name, Some("Human"), Facet::Felucca, at, None)
            .expect("a person")
    }

    fn beast(world: &mut EcsrWorld, x: u16, temper: Temper, int_val: u16) -> Serial {
        let at = Point3D::new(x, 101, 0);
        let rules = CommandRules {
            terrain: None,
            spawn: (Facet::Felucca, at),
            tick: 0,
            content: crate::Content::test_embedded(),
        };
        let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a beast".to_string(),
            key: Some(uo_ecsr::RuleKey::of("beast")),
            body: 0x11,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 5,
            temper,
            stats: Some(CreatureStats {
                hits: 100,
                stats: Stats {
                    int_val,
                    ..Stats::default()
                },
                damage: DamageRange { min: 3, max: 7 },
                skills: Vec::new(),
            }),
        });
        execute(world, rules, &spawn)
            .expect("spawns")
            .expect("a beast")
    }

    fn turns(
        threats: &mut Threats,
        world: &EcsrWorld,
        people: &[Serial],
    ) -> Vec<(Serial, Option<Serial>)> {
        // Long enough for everyone to think once.
        let senses = Senses {
            is_player: &|serial| people.contains(&serial),
            sees: &|_, _| true,
            content: crate::Content::test_embedded(),
        };
        (1_000..1_000 + THINK_PERIOD)
            .flat_map(|tick| threats.turns(world, tick, &senses))
            .collect()
    }

    #[test]
    fn who_hurt_a_creature_is_known_until_it_is_whole_again() {
        let mut world = EcsrWorld::new();
        let (ann, bob) = (
            person(&mut world, "Ann", 100),
            person(&mut world, "Bob", 101),
        );
        // A timid one holds no grudge, and its kill counts all the same.
        let hare = beast(&mut world, 102, Temper::Timid, 10);
        let mut threats = Threats::default();
        threats.hurt(&world, hare, ann, 0, 0);
        assert_eq!(threats.blows_on(hare), BTreeSet::new(), "a miss");
        threats.hurt(&world, bob, ann, 5, 0);
        assert_eq!(threats.blows_on(bob), BTreeSet::new(), "a person");

        world.set_hits(hare, 90).expect("a wound");
        threats.hurt(&world, hare, ann, 10, 0);
        threats.hurt(&world, hare, bob, 5, 0);
        threats.forget(&world, 1);
        assert_eq!(threats.blows_on(hare), BTreeSet::from([ann, bob]));
        assert_eq!(threats.blows_on(hare), BTreeSet::new(), "forgotten");

        threats.hurt(&world, hare, ann, 10, 0);
        world.set_hits(hare, 100).expect("whole again");
        threats.forget(&world, 2);
        assert_eq!(threats.blows_on(hare), BTreeSet::new());
    }

    #[test]
    fn a_weapon_and_plate_make_someone_more_of_a_threat() {
        let mut world = EcsrWorld::new();
        let ann = person(&mut world, "Ann", 100);
        let bare = threat_of(crate::Content::test_embedded(), &world, ann);
        assert!((10..=25).contains(&bare), "someone new: {bare}");
        let wear = |world: &mut EcsrWorld, layer, graphic| {
            world
                .spawn_worn(ann, "gear", layer, graphic, 0)
                .expect("worn");
        };
        wear(&mut world, Layer::InnerTorso, 0x1415);
        let plated = threat_of(crate::Content::test_embedded(), &world, ann);
        wear(&mut world, Layer::TwoHanded, 0x143E);
        let armed = threat_of(crate::Content::test_embedded(), &world, ann);
        assert!(bare < plated && plated < armed, "{bare} {plated} {armed}");
        let beast = beast(&mut world, 101, Temper::Aggressive, 15);
        assert!(
            threat_of(crate::Content::test_embedded(), &world, beast) > 0,
            "an enemy has one too"
        );
    }

    #[test]
    fn a_grudge_grows_with_the_wound_and_fades() {
        let mut world = EcsrWorld::new();
        let (ann, bob) = (
            person(&mut world, "Ann", 100),
            person(&mut world, "Bob", 102),
        );
        let wolf = beast(&mut world, 101, Temper::Aggressive, 20);
        let mut threats = Threats::default();
        threats.hurt(&world, wolf, ann, 10, 0);
        assert_eq!(threats.grudge(wolf, ann, 0), 10 * GRUDGE_PER_PERCENT);
        threats.hurt(&world, wolf, ann, 10, 0);
        assert_eq!(threats.grudge(wolf, ann, 0), 20 * GRUDGE_PER_PERCENT);
        assert_eq!(
            threats.grudge(wolf, ann, GRUDGE_FADE / 2),
            10 * GRUDGE_PER_PERCENT
        );
        assert_eq!(threats.grudge(wolf, ann, GRUDGE_FADE), 0);

        // Bob mends Ann, whom the wolf fights: it resents him, less than her for the same hits.
        world.set_combatant(wolf, Some(ann)).expect("fights");
        threats.healed(&world, bob, ann, 10, 0);
        assert_eq!(
            threats.grudge(wolf, bob, 0),
            10 * GRUDGE_PER_PERCENT * HEALER_PERCENT / 100
        );
    }

    #[test]
    fn a_creature_turns_on_whoever_is_worth_it_and_not_for_a_trifle() {
        let mut world = EcsrWorld::new();
        let (ann, bob) = (
            person(&mut world, "Ann", 100),
            person(&mut world, "Bob", 102),
        );
        let wolf = beast(&mut world, 101, Temper::Aggressive, 20);
        world.set_combatant(wolf, Some(ann)).expect("fights");
        let people = [ann, bob];
        let mut threats = Threats::default();
        assert!(
            turns(&mut threats, &world, &people).is_empty(),
            "Bob is worth no more than Ann"
        );
        threats.hurt(&world, wolf, bob, 5, 1_000);
        assert!(turns(&mut threats, &world, &people).is_empty(), "a scratch");
        threats.hurt(&world, wolf, bob, 30, 1_000);
        assert_eq!(
            turns(&mut threats, &world, &people),
            vec![(wolf, Some(bob))]
        );

        // Taunted by Ann, it stays on her.
        let mut threats = Threats::default();
        threats.hurt(&world, wolf, bob, 60, 1_000);
        threats.taunted(wolf, ann, 1_000);
        assert!(turns(&mut threats, &world, &people).is_empty());
    }

    #[test]
    fn only_a_cunning_creature_goes_for_the_caster() {
        let mut world = EcsrWorld::new();
        let (ann, bob) = (
            person(&mut world, "Ann", 100),
            person(&mut world, "Bob", 102),
        );
        let ghoul = beast(&mut world, 101, Temper::Aggressive, 10);
        let captain = beast(&mut world, 101, Temper::Aggressive, 90);
        for creature in [ghoul, captain] {
            world.set_combatant(creature, Some(ann)).expect("fights");
        }
        let mut threats = Threats::default();
        threats.cast(bob, 1_000);
        assert_eq!(
            turns(&mut threats, &world, &[ann, bob]),
            vec![(captain, Some(bob))]
        );
    }

    #[test]
    fn a_pack_spreads_over_its_foes() {
        let mut world = EcsrWorld::new();
        let (ann, bob) = (
            person(&mut world, "Ann", 100),
            person(&mut world, "Bob", 102),
        );
        let pack: Vec<Serial> = (0..7)
            .map(|_| beast(&mut world, 101, Temper::Aggressive, 20))
            .collect();
        for &wolf in &pack {
            world.set_combatant(wolf, Some(ann)).expect("fights");
        }
        let mut threats = Threats::default();
        for round in 0..20 {
            let senses = Senses {
                is_player: &|serial| [ann, bob].contains(&serial),
                sees: &|_, _| true,
                content: crate::Content::test_embedded(),
            };
            for tick in 0..THINK_PERIOD {
                for (wolf, foe) in threats.turns(&world, round * 100 + tick, &senses) {
                    world.set_combatant(wolf, foe).expect("turns");
                }
            }
        }
        let on_bob = pack
            .iter()
            .filter(|&&wolf| world.combatant(wolf) == Some(bob))
            .count();
        assert!((2..=5).contains(&on_bob), "{on_bob} of 7 on Bob");
    }

    #[test]
    fn a_creature_that_loses_its_foe_takes_the_next_one_it_sees() {
        let mut world = EcsrWorld::new();
        let (ann, bob) = (
            person(&mut world, "Ann", 100),
            person(&mut world, "Bob", 104),
        );
        let wolf = beast(&mut world, 101, Temper::Aggressive, 20);
        let deer = beast(&mut world, 101, Temper::Calm, 20);
        for creature in [wolf, deer] {
            world.set_combatant(creature, Some(ann)).expect("fights");
        }
        let mut threats = Threats::default();
        assert!(turns(&mut threats, &world, &[ann, bob]).is_empty());
        world.kill(ann).expect("Ann falls");
        let everyone = Senses {
            is_player: &|serial| serial == bob,
            sees: &|_, _| true,
            content: crate::Content::test_embedded(),
        };
        assert_eq!(
            threats.turns(&world, 1_010, &everyone),
            vec![(wolf, Some(bob))],
            "a calm one has nothing against Bob"
        );
        let senses = Senses {
            is_player: &|serial| serial == bob,
            sees: &|_, _| false,
            content: crate::Content::test_embedded(),
        };
        assert_eq!(threats.first_foe(&world, wolf, 1_000, &senses), None);
    }
}
