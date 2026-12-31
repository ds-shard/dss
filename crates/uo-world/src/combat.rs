//! Combat (RFC-0023): mobiles that swing at their combatant with what they wield, creatures
//! that fight back and chase.
//!
//! Like the wander planner, nothing here touches the world. The planner only *decides*: it
//! hands back [`Action`]s that the shard turns into `Attack`, `Strike` and `Move` commands and
//! applies through `ShardState::apply_command`, so every blow is in the op-log and the command
//! replay re-runs it (RFC-0008 invariant 2). A blow carries its rolled damage, so a replay
//! never rolls.
//!
//! The planner's own state (when each fighter swings next, when a chasing creature steps next)
//! is not world state: never saved or logged, and a restart starts every fighter ready. Each
//! tick it walks only the mobiles that have a combatant, so its cost follows the fighters, not
//! the mobiles in the world.

use std::collections::{BTreeMap, BTreeSet};

use uo_data::ClientData;
use uo_ecsr::{CombatCmd, EcsrWorld, GameCommand, MobileSnapshot, Temper};
use uo_types::{Direction, Facet, Point3D, Serial};

use crate::armor::WornArmor;
use crate::bodies::{self, BodyKind};
use crate::body_scale::melee_reach_of;
use crate::creatures::{AGGRO_RANGE, Step, direction_of, mix};
use crate::death::Cause;
use crate::fight_numbers::ROUT_PERCENT;
use crate::footwork::{Footwork, Ground};
use crate::gains::{ODDS, TACTICS};
use crate::physical_verbs::in_sight;
use crate::weapons::{self, Weapon};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::SKILL_CAP;

use crate::state::ShardState;
use crate::status::hidden_hits;
use crate::threat::fighter;
use crate::{creatures, gains, loot, poison};

/// How far a melee blow reaches, in tiles (Chebyshev).
pub(crate) const MELEE_REACH: u16 = 1;
/// A creature gives up on a combatant further than this, in tiles (Chebyshev).
pub(crate) const CHASE_RANGE: u16 = 12;
/// A ghost within this many tiles of an ankh comes back to life (RFC-0023 §6).
pub(crate) const ANKH_RANGE: u16 = 2;
/// The item type of an ankh.
pub(crate) const ANKH: &str = "ankh";
/// Ticks a corpse lies before it decays: 5 minutes at 20 ticks a second.
pub(crate) const CORPSE_DECAY: u64 = 6_000;
/// The least chance to hit, out of [`ODDS`] (2 %).
const MIN_HIT_CHANCE: u64 = 200;
/// Salt that keeps combat rolls apart from the wander planner's, which hash the same serial
/// and tick.
const COMBAT_SALT: u64 = 0xC0BA_7000_0000_0001;

/// What the planner wants done this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// `attacker` swings at `defender`: `Some(damage)` lands, `None` misses.
    Swing {
        /// Who swings.
        attacker: Serial,
        /// At whom.
        defender: Serial,
        /// The `0x6E` action that shows the swing.
        action: u16,
        /// The rolled damage of a hit, or `None` for a miss.
        damage: Option<u16>,
    },
    /// A creature steps towards its combatant.
    Chase(Step),
    /// A creature gives up on its combatant (gone, offline, elsewhere or too far).
    GiveUp(Serial),
    /// A creature finds no way to its combatant, and leaves it alone for a while.
    NoWay(Serial),
    /// A creature in reach turns to face its combatant before it swings: a [`Step`] whose
    /// direction differs from its facing only turns it.
    Face(Step),
}

/// The combat planner: when each fighter swings next, by serial, how each creature moves, when each corpse decays, and the aggressive creatures provoked since it
/// last ran.
#[derive(Debug, Default)]
pub(crate) struct Combat {
    next_swing: BTreeMap<Serial, u64>,
    /// Where each creature that fights puts its feet (RFC-0051 §5).
    footwork: Footwork,
    /// Aggressive creatures a player came near, each with the newest such player (RFC-0020
    /// §5): one entry per creature, so it never grows past the number of creatures.
    provoked: BTreeMap<Serial, Serial>,
    /// Corpses by the tick they decay at.
    decay: BTreeSet<(u64, Serial)>,
    /// Whether the corpses already in the world (from a save) have a decay tick.
    corpses_found: bool,
}

/// What the planner reads about one mobile.
struct Fighter {
    body: u16,
    facet: Facet,
    pos: Point3D,
    direction: uo_types::Direction,
    hits: u16,
    /// With hits left and not knocked out: it strikes and is struck (RFC-0033 §6.1).
    standing: bool,
    /// With so few hits left that a creature may lose its nerve.
    nearly_down: bool,
    stamina: u16,
    war_mode: bool,
    creature: bool,
    /// A guard (RFC-0027): its every swing kills.
    guard: bool,
    online: bool,
}

impl Fighter {
    fn read(world: &EcsrWorld, serial: Serial) -> Option<Self> {
        let snapshot = world.mobile_snapshot(serial).ok()?;
        let vitals = world.vitals_of(serial).ok()?;
        Some(Self {
            body: snapshot.body,
            facet: snapshot.facet,
            pos: snapshot.pos,
            direction: snapshot.direction,
            hits: vitals.hits,
            standing: vitals.hits > 0 && world.downed(serial).is_none(),
            nearly_down: u32::from(vitals.hits) * 100 < u32::from(vitals.hits_max) * ROUT_PERCENT,
            stamina: vitals.stam,
            war_mode: snapshot.war_mode,
            creature: world.creature(serial).is_some(),
            guard: world
                .creature(serial)
                .is_some_and(|creature| creature.temper == Temper::Guard),
            // An offline character keeps its place but leaves the spatial grid.
            online: world
                .player_character(serial)
                .is_none_or(|character| character.online),
        })
    }
}

/// How far, in tiles, `attacker` reaches toward `defender`, `distance` tiles off: as its size lets
/// it ([`melee_reach_of`]), but past the next tile a long arm does not go through a wall.
pub(crate) fn reach_toward(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    attacker: Serial,
    (defender, distance): (Serial, u16),
) -> u16 {
    let reach = melee_reach_of(world, attacker);
    let past_the_next = (MELEE_REACH + 1..=reach).contains(&distance);
    if past_the_next && in_sight(world, terrain, attacker, defender).is_err() {
        return MELEE_REACH;
    }
    reach
}

impl Combat {
    /// What every fighter does at `tick`, by ascending serial of the fighter.
    ///
    /// A fighter swings when it has hits left (a player also needs to be online and in war
    /// mode), its combatant is online on its facet with hits left, within the reach its size
    /// gives it ([`melee_reach_of`]) and, past the next tile, in sight, neither lies knocked out,
    /// and its swing is due. A swing due while the target is out of reach waits for it. A creature
    /// whose combatant is out of reach goes after it ([`Footwork::after`]), and gives up when its
    /// combatant is gone, offline, knocked out, elsewhere or past [`CHASE_RANGE`], or no way leads
    /// to it. One that loses its nerve runs ([`Footwork::runs`]), and one that shares its tile
    /// steps off it between swings. A creature that swings first turns to face its combatant when
    /// it does not. One that winds up a cast, as `casts` tells, stands and does nothing else.
    pub(crate) fn due(
        &mut self,
        content: &crate::Content,
        world: &EcsrWorld,
        terrain: Option<&ClientData>,
        tick: u64,
        casts: impl Fn(Serial) -> bool,
    ) -> Vec<Action> {
        let fighters = world.combatants();
        let fighting = |serial: &Serial| {
            fighters
                .binary_search_by_key(serial, |(fighter, _)| *fighter)
                .is_ok()
        };
        self.next_swing.retain(|serial, _| fighting(serial));
        self.footwork.retain(tick, fighting);
        let mut ground = Ground::new(world, terrain, tick);
        let mut actions = Vec::new();
        for (attacker, defender) in fighters {
            let Some(me) = Fighter::read(world, attacker) else {
                continue;
            };
            if !me.standing || !me.online || (!me.creature && !me.war_mode) {
                continue;
            }
            if me.creature && casts(attacker) {
                continue;
            }
            let target = Fighter::read(world, defender).filter(|target| {
                target.online
                    && target.standing
                    && target.facet == me.facet
                    && (!me.creature || world.hidden(defender).is_none())
            });
            let distance = target
                .as_ref()
                .map(|target| target.pos.chebyshev_distance(me.pos));
            let (Some(target), Some(distance)) = (target, distance) else {
                if me.creature {
                    actions.push(Action::GiveUp(attacker));
                }
                continue;
            };
            let reach = reach_toward(world, terrain, attacker, (defender, distance));
            if !me.creature && distance > reach {
                continue;
            }
            if me.creature && distance > CHASE_RANGE {
                actions.push(Action::GiveUp(attacker));
                continue;
            }
            if me.creature
                && self
                    .footwork
                    .runs(content, world, attacker, defender, me.nearly_down, tick)
            {
                let snapshot = self.stands(world, attacker, tick);
                let away = snapshot.and_then(|me| self.footwork.away(&mut ground, &me, target.pos));
                actions.extend(away.map(Action::Chase));
                // One with nowhere to run turns and fights.
                if self
                    .footwork
                    .runs(content, world, attacker, defender, me.nearly_down, tick)
                {
                    continue;
                }
            }
            if distance > reach {
                if self.footwork.is_hopeless(attacker) {
                    actions.push(Action::NoWay(attacker));
                    continue;
                }
                let snapshot = self.stands(world, attacker, tick);
                let after = snapshot
                    .and_then(|me| self.footwork.after(&mut ground, &me, target.pos, reach));
                actions.extend(after.map(Action::Chase));
                continue;
            }
            if me.creature {
                self.footwork.arrived(attacker);
            }
            let next = self.next_swing.entry(attacker).or_insert(tick);
            if tick < *next {
                if me.creature && !me.guard {
                    let snapshot = self.stands(world, attacker, tick);
                    let aside = snapshot
                        .and_then(|me| self.footwork.aside(&mut ground, &me, target.pos, reach));
                    actions.extend(aside.map(Action::Chase));
                }
                continue;
            }
            let weapon = weapons::wielded(world, attacker);
            *next = tick + swing_ticks(me.stamina, weapon.speed);
            if me.creature
                && let Some(direction) = toward(me.pos, target.pos)
                && direction != me.direction
            {
                actions.push(Action::Face(Step {
                    mobile: attacker,
                    direction,
                    running: false,
                }));
            }
            // A guard never misses, and its blow takes every hit left (RFC-0027).
            let damage = if me.guard {
                Some(target.hits)
            } else {
                roll(&content.skills, world, attacker, defender, &weapon, tick)
            };
            actions.push(Action::Swing {
                attacker,
                defender,
                action: swing_action(me.body, &weapon),
                damage,
            });
        }
        actions
    }

    /// An aggressive `creature` and a living player `target` came within
    /// [`AGGRO_RANGE`] of each other: queue the attack for the planner's next run. A newer
    /// player replaces one not served yet.
    pub(crate) fn provoke(&mut self, creature: Serial, target: Serial) {
        self.provoked.insert(creature, target);
    }

    /// Where `creature` stands, if it may step at `tick`.
    fn stands(&self, world: &EcsrWorld, creature: Serial, tick: u64) -> Option<MobileSnapshot> {
        let due = self.footwork.is_due(creature, tick);
        due.then(|| world.mobile_snapshot(creature).ok()).flatten()
    }

    /// Whether `creature` is running from its foe at `tick`.
    pub(crate) fn is_running(&self, creature: Serial, tick: u64) -> bool {
        self.footwork.is_running(creature, tick)
    }

    /// `creature`, that fought nobody, noticed somebody at `tick`: it needs a moment before it
    /// moves or strikes.
    pub(crate) fn notice(&mut self, creature: Serial, tick: u64) {
        let acts = self.footwork.notice(creature, tick);
        self.next_swing.insert(creature, acts);
    }

    /// The queued provocations still worth an attack, by ascending serial of the creature,
    /// emptying the queue. One is stale, and dropped, when the creature is gone, dead or
    /// already fighting, or the player is gone, offline, dead, knocked out, on another facet or
    /// past [`AGGRO_RANGE`] (RFC-0018 §5's re-check).
    pub(crate) fn provocations(&mut self, world: &EcsrWorld) -> Vec<(Serial, Serial)> {
        std::mem::take(&mut self.provoked)
            .into_iter()
            .filter(|&(creature, target)| {
                let aggressive = world
                    .creature(creature)
                    .is_some_and(|c| c.temper == Temper::Aggressive);
                let (Some(me), Some(prey)) =
                    (Fighter::read(world, creature), Fighter::read(world, target))
                else {
                    return false;
                };
                aggressive
                    && me.standing
                    && world.combatant(creature).is_none()
                    && prey.online
                    && prey.standing
                    && world.dead(target).is_none()
                    && world.hidden(target).is_none()
                    && prey.facet == me.facet
                    && prey.pos.chebyshev_distance(me.pos) <= AGGRO_RANGE
            })
            .collect()
    }

    /// Starts `corpse`'s decay clock at `tick`.
    pub(crate) fn corpse_fell(&mut self, corpse: Serial, tick: u64) {
        self.decay.insert((tick + CORPSE_DECAY, corpse));
    }

    /// Lets `corpse` decay at `tick`, at once: a guard's, so no one loots its plate
    /// (RFC-0027).
    pub(crate) fn decay_now(&mut self, corpse: Serial, tick: u64) {
        self.decay.retain(|&(_, queued)| queued != corpse);
        self.decay.insert((tick, corpse));
    }

    /// `corpses` are gone before their time: they do not decay.
    pub(crate) fn corpses_gone(&mut self, corpses: &BTreeSet<Serial>) {
        self.decay.retain(|(_, queued)| !corpses.contains(queued));
    }

    /// The corpses that decay at `tick`, by serial. The first call gives every corpse already in
    /// the world a full [`CORPSE_DECAY`] from `tick`, since the decay clock is never saved.
    pub(crate) fn decayed(&mut self, world: &EcsrWorld, tick: u64) -> Vec<Serial> {
        if !self.corpses_found {
            self.corpses_found = true;
            for corpse in world.corpses() {
                self.corpse_fell(corpse, tick);
            }
        }
        let mut due = Vec::new();
        while let Some(&(at, corpse)) = self.decay.first() {
            if at > tick {
                break;
            }
            self.decay.pop_first();
            due.push(corpse);
        }
        due.sort_unstable();
        due
    }

    /// When `mobile` swings next, if it is fighting.
    #[cfg(test)]
    pub(crate) fn next_swing(&self, mobile: Serial) -> Option<u64> {
        self.next_swing.get(&mobile).copied()
    }
}

/// The command that makes `defender` fight back after `attacker` landed a blow on it: only a
/// calm or aggressive creature with no combatant fights back; a timid one keeps running
/// (RFC-0020) and a player picks its own fights.
pub(crate) fn retaliation(
    world: &EcsrWorld,
    attacker: Serial,
    defender: Serial,
) -> Option<GameCommand> {
    let creature = world.creature(defender)?;
    (creature.temper != Temper::Timid && world.combatant(defender).is_none()).then_some(
        GameCommand::Combat(CombatCmd::Attack {
            mobile: defender,
            target: Some(attacker),
        }),
    )
}

/// Whether an ankh (a ground item of the item type [`ANKH`]) lies within [`ANKH_RANGE`] of
/// `mobile`.
pub(crate) fn near_ankh(world: &EcsrWorld, mobile: &MobileSnapshot) -> bool {
    world
        .items_in_range(mobile.facet, mobile.pos, ANKH_RANGE)
        .into_iter()
        .filter_map(|item| world.ground_item(item).ok())
        .any(|ground| ground.item_type.as_deref() == Some(ANKH))
}

/// How fast every mobile swings, in percent of ModernUO's pre-AOS pace: at 50 a swing takes
/// twice as long. A shard choice, not parity: fights last long enough to follow.
pub(crate) const SWING_PACE_PERCENT: u64 = 50;

/// Ticks between two swings at `stamina` with a weapon of `speed`: ModernUO's pre-AOS delay,
/// `15000 / ((stamina + 100) * speed)` seconds, slowed to [`SWING_PACE_PERCENT`], at 20 ticks
/// a second. Bare hands (speed 50) swing every 60 ticks (3 s) at 100 stamina and 120 ticks
/// (6 s) at none.
pub(crate) fn swing_ticks(stamina: u16, speed: u16) -> u64 {
    300_000 * 100 / ((u64::from(stamina) + 100) * u64::from(speed.max(1)) * SWING_PACE_PERCENT)
}

/// The `0x6E` action of a swing by `body` with `weapon` (ModernUO): the weapon's own swing for
/// a human body, and the body's own attack action ([`bodies::swing`]) for animals and monsters.
pub(crate) const fn swing_action(body: u16, weapon: &Weapon) -> u16 {
    match BodyKind::of(body) {
        BodyKind::Human => weapon.animation,
        BodyKind::Animal | BodyKind::Monster => bodies::swing(body).action,
    }
}

/// The damage range the status bar shows for `mobile`: its weapon's, scaled by Tactics and
/// Strength as a blow is (ModernUO `GetStatusDamage`).
pub(crate) fn status_damage(
    skills: &crate::skills_catalog::SkillCatalog,
    world: &EcsrWorld,
    mobile: Serial,
) -> (u16, u16) {
    let weapon = weapons::wielded(world, mobile);
    let tactics = skill_of(skills, world, mobile, TACTICS);
    let strength = strength_of(world, mobile);
    let bonus = world.essence_passive_bonus(mobile);
    let scale = |base: u16| clamp(scaled(u64::from(base), tactics, strength).max(1));
    (
        scale(weapon.min_damage).saturating_add(bonus.damage_min),
        scale(weapon.max_damage).saturating_add(bonus.damage_max),
    )
}

/// `attacker`'s chance to hit `defender`, out of [`ODDS`]: `(attack + 50) / (2 × (defend + 50))`
/// in skill points, where each side uses the skill of the weapon it wields (ModernUO's pre-AOS
/// formula), at least 2 %. It passes [`ODDS`] when the attacker far outclasses the defender: a
/// sure hit, which teaches nothing (RFC-0015 phase 2).
pub(crate) fn hit_chance(
    skills: &crate::skills_catalog::SkillCatalog,
    world: &EcsrWorld,
    attacker: Serial,
    defender: Serial,
) -> u64 {
    hit_chance_with(
        skills,
        world,
        attacker,
        defender,
        weapons::wielded(world, attacker).skill,
    )
}

fn hit_chance_with(
    skills: &crate::skills_catalog::SkillCatalog,
    world: &EcsrWorld,
    attacker: Serial,
    defender: Serial,
    attack_skill: u16,
) -> u64 {
    let attack = skill_of(skills, world, attacker, attack_skill);
    let defend = skill_of(
        skills,
        world,
        defender,
        weapons::wielded(world, defender).skill,
    );
    let bonus = world.essence_passive_bonus(attacker);
    // Skills are in tenths, so `+ 50` points is `+ 500` tenths.
    (ODDS * (attack + 500) / (2 * (defend + 500)))
        .saturating_add(bonus.hit_bonus)
        .max(MIN_HIT_CHANCE)
}

/// The seed of every roll of `attacker`'s swing at `tick`.
fn swing_seed(attacker: Serial, tick: u64) -> u64 {
    mix(u64::from(attacker.raw()) ^ mix(tick ^ COMBAT_SALT))
}

/// The damage of `attacker`'s swing with `weapon` at `defender` at `tick`, or `None` for a
/// miss.
///
/// To hit: [`hit_chance`] (using `weapon.skill`). Damage: the weapon's range, times
/// `(tactics + 50) / 100`, plus `strength / 25`; halved unless a person strikes a creature
/// (ModernUO's pre-AOS `ComputeDamage`); then the defender's armor where the blow lands takes
/// half to all of its rating ([`WornArmor::absorb`]), leaving at least 1.
fn roll(
    skills: &crate::skills_catalog::SkillCatalog,
    world: &EcsrWorld,
    attacker: Serial,
    defender: Serial,
    weapon: &Weapon,
    tick: u64,
) -> Option<u16> {
    let chance = hit_chance_with(skills, world, attacker, defender, weapon.skill);
    let seed = swing_seed(attacker, tick);
    if seed % ODDS >= chance {
        return None;
    }
    let spread = u64::from(weapon.max_damage.saturating_sub(weapon.min_damage)) + 1;
    let base = u64::from(weapon.min_damage) + (seed >> 32) % spread;
    let mut damage = scaled(
        base,
        skill_of(skills, world, attacker, TACTICS),
        strength_of(world, attacker),
    );
    let creature = |mobile| world.creature(mobile).is_some();
    if creature(attacker) || !creature(defender) {
        damage /= 2;
    }
    let attacker_bonus = world.essence_passive_bonus(attacker);
    let defender_bonus = world.essence_passive_bonus(defender);
    let damage = clamp(damage.max(1)).saturating_add(
        attacker_bonus
            .damage_min
            .saturating_add(attacker_bonus.damage_max)
            / 2,
    );
    let absorbed = WornArmor::of(world, defender).absorb(damage, mix(seed ^ 1), mix(seed ^ 2));
    Some(absorbed.saturating_sub(defender_bonus.armor).max(1))
}

/// `base` damage scaled by Tactics (`tactics` in tenths of a point) and Strength: times
/// `(tactics + 50) / 100`, plus `strength / 25`.
fn scaled(base: u64, tactics: u64, strength: u16) -> u64 {
    // Skills are in tenths, so `+ 50` points is `+ 500` tenths.
    base * (tactics + 500) / 1_000 + u64::from(strength) / 25
}

/// `mobile`'s effective value in skill `id`, in tenths of a point (RFC-0046).
fn skill_of(
    skills: &crate::skills_catalog::SkillCatalog,
    world: &EcsrWorld,
    mobile: Serial,
    id: u16,
) -> u64 {
    u64::from(gains::effective(skills, world, mobile, id))
}

/// `mobile`'s strength.
fn strength_of(world: &EcsrWorld, mobile: Serial) -> u16 {
    world
        .stats_of(mobile)
        .ok()
        .flatten()
        .unwrap_or_default()
        .str_val
}

fn clamp(damage: u64) -> u16 {
    u16::try_from(damage).unwrap_or(u16::MAX)
}

/// The one-tile step from `from` straight towards `to`, if they are on different tiles.
pub(crate) fn toward(from: Point3D, to: Point3D) -> Option<uo_types::Direction> {
    let dx = (i32::from(to.x) - i32::from(from.x)).signum();
    let dy = (i32::from(to.y) - i32::from(from.y)).signum();
    direction_of(dx, dy)
}

impl ShardState {
    /// `0x05`: the player picks `target` as its combatant (RFC-0023 §1). `0xAA` tells the
    /// client whom it fights now: the target, or no one when the world refused it.
    pub(crate) async fn handle_attack_request(&mut self, session: SessionId, target: Serial) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        self.reveal(mobile).await;
        let accepted = self
            .apply_command(GameCommand::Combat(CombatCmd::Attack {
                mobile,
                target: Some(target),
            }))
            .is_ok();
        let combatant = if accepted { target } else { Serial::ZERO };
        self.send_packet(session, ServerPacket::ChangeCombatant { combatant })
            .await;
        if accepted {
            self.harm(mobile, target).await;
        }
    }

    /// Plays the fights for one tick (RFC-0023): the attacks of aggressive creatures provoked
    /// since the last tick (RFC-0020 §5), the creatures that turn on another foe (RFC-0051),
    /// those that begin a cast, then the swings, chases and give-ups the combat planner has due. Blows, chase steps and changes of combatant go through
    /// [`Self::apply_command`], so they are logged and replayed; a miss changes nothing and is
    /// only shown.
    pub(crate) async fn run_combat(&mut self) {
        let tick = self.tick;
        for (mobile, _) in self.combat.provocations(&self.world) {
            // Whoever came near woke it; it goes for whom it wants most of those it sees.
            let wanted = self.with_threats(|threats, world, tick, senses| {
                threats.first_foe(world, mobile, tick, senses)
            });
            let attack = GameCommand::Combat(CombatCmd::Attack {
                mobile,
                target: wanted,
            });
            if let Some(foe) = wanted
                && self.apply_command(attack).is_ok()
            {
                self.combat.notice(mobile, tick);
                self.face(mobile, foe).await;
            }
        }
        self.run_threats().await;
        let terrain = self.config.terrain.clone();
        self.begin_creature_casts().await;
        let casts = |mobile| self.essence_casts.is_casting(mobile);
        let actions = self.combat.due(
            &self.config.content,
            &self.world,
            terrain.as_deref(),
            tick,
            casts,
        );
        for action in actions {
            match action {
                // An earlier blow of this tick ended the fight: one of the two fell. A swing
                // now would land on nobody, and the law would still weigh it.
                Action::Swing {
                    attacker, defender, ..
                } if self.world.combatant(attacker) != Some(defender) => {}
                Action::Swing {
                    attacker,
                    defender,
                    action,
                    damage,
                } => self.swing(attacker, defender, action, damage).await,
                Action::Chase(step) => {
                    let mobile = step.mobile;
                    let in_view_before = self
                        .world
                        .mobile_snapshot(mobile)
                        .map(|before| self.others_in_view(&before))
                        .unwrap_or_default();
                    self.open_the_way(mobile, step.direction).await;
                    for command in creatures::step_commands(&self.world, step) {
                        if self.apply_command(command).is_err() {
                            break;
                        }
                    }
                    self.announce_move(mobile, &in_view_before).await;
                }
                Action::Face(step) => self.turn(step.mobile, step.direction).await,
                Action::NoWay(mobile) => {
                    if let Some(foe) = self.world.combatant(mobile) {
                        self.threats.shun(mobile, foe, tick);
                    }
                    let _ = self.apply_command(GameCommand::Combat(CombatCmd::Attack {
                        mobile,
                        target: None,
                    }));
                }
                Action::GiveUp(mobile) => {
                    self.look_for_the_hidden(mobile);
                    let _ = self.apply_command(GameCommand::Combat(CombatCmd::Attack {
                        mobile,
                        target: None,
                    }));
                }
            }
        }
        self.run_decay().await;
    }

    /// Turns the creature `mobile` to `direction`, which it does not face (a `Move`).
    async fn turn(&mut self, mobile: Serial, direction: Direction) {
        let Ok(before) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let in_view_before = self.others_in_view(&before);
        let turn = GameCommand::Move {
            mobile,
            direction,
            running: false,
        };
        if self.apply_command(turn).is_ok() {
            self.announce_move(mobile, &in_view_before).await;
        }
    }

    /// `creature` turns to look at `foe`, if it looks elsewhere.
    pub(crate) async fn face(&mut self, creature: Serial, foe: Serial) {
        if let (Ok(me), Ok(them)) = (
            self.world.mobile_snapshot(creature),
            self.world.mobile_snapshot(foe),
        ) && let Some(direction) = toward(me.pos, them.pos)
            && direction != me.direction
        {
            self.turn(creature, direction).await;
        }
    }

    /// `creature`, that gives up on its foe, goes to see where it hid from it (RFC-0041 §2).
    fn look_for_the_hidden(&mut self, creature: Serial) {
        if let Some(foe) = self.world.combatant(creature)
            && self.world.hidden(foe).is_some()
            && fighter(&self.world, creature).is_some()
            && let (Ok(me), Ok(them)) = (
                self.world.mobile_snapshot(creature),
                self.world.mobile_snapshot(foe),
            )
            && me.facet == them.facet
            && me.pos.chebyshev_distance(them.pos) <= CHASE_RANGE
        {
            self.wander.hear(creature, them.pos);
        }
    }

    /// Shows `attacker`'s swing at `defender` and, for a hit, lands it (RFC-0023 §5): `0x2F`
    /// to the attacker, `0x6E` to everyone who sees it, then `0x0B` damage to both sides and
    /// `0xA1` hits to everyone who sees the defender, exact to the defender and out of 25 to
    /// the rest. A blow that lands plays the attacker's attack sound (its body's, or else its
    /// weapon's hit sound, a person's punch for bare hands), the defender's hurt sound (a
    /// person's grunt) and its flinch (`0x54`, `0x6E`); a killing blow plays its death sound
    /// instead. A miss by a body with no attack sound plays its weapon's miss sound (a person's
    /// fist cutting air). A creature struck down is removed from view (`0x1D`).
    pub(crate) async fn swing(
        &mut self,
        attacker: Serial,
        defender: Serial,
        action: u16,
        damage: Option<u16>,
    ) {
        let Ok(swinger) = self.world.mobile_snapshot(attacker) else {
            return;
        };
        self.harm(attacker, defender).await;
        if let Some(&session) = self.serial_to_session.get(&attacker) {
            self.send_packet(session, ServerPacket::Swing { attacker, defender })
                .await;
        }
        self.animate(
            &swinger,
            bodies::Animation {
                action,
                frames: bodies::swing(swinger.body).frames,
            },
        )
        .await;
        let chance = hit_chance(&self.config.content.skills, &self.world, attacker, defender);
        let difficulty = gains::Difficulty::Direct {
            chance,
            success: damage.is_some(),
        };
        let (weapon_item, weapon) = weapons::wielded_item(&self.world, attacker);
        self.use_skill(attacker, weapon.skill, difficulty).await;
        // A body with an attack sound of its own (a creature) makes it on a hit and nothing on
        // a miss; anyone else sounds the weapon (ModernUO `GetHitAttackSound`,
        // `GetMissAttackSound`), a person's bare hands their punches.
        let body_sound = bodies::sounds(swinger.body).attack;
        let weapon_sounds = weapon.sounds_for(swinger.body);
        let Some(damage) = damage else {
            if body_sound.is_none()
                && let Some(sounds) = weapon_sounds
            {
                self.play_sound(&swinger, sounds.miss).await;
            }
            return;
        };
        // A blow that lands checks Tactics, ModernUO's passive check. Anatomy's check is left
        // out: the catalog's stand-in for it is a physician's skill (RFC-0046).
        let difficulty = gains::Difficulty::Range {
            min: 0,
            max: SKILL_CAP,
        };
        self.use_skill(attacker, gains::TACTICS, difficulty).await;
        let Ok(struck) = self.world.mobile_snapshot(defender) else {
            return;
        };
        let creature = self.world.creature(defender);
        let ridden = self
            .mount_item_of(defender)
            .zip(self.world.mount_of(defender));
        let hit_armor = WornArmor::of(&self.world, defender)
            .item_at_place(mix(swing_seed(attacker, self.tick) ^ 1));
        let Ok(corpse) = self.apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker,
            defender,
            damage,
        })) else {
            return;
        };
        self.wounded(defender, attacker, damage);
        self.wear_gear(&swinger, &struck, weapon_item, hit_armor)
            .await;
        for side in [attacker, defender] {
            if let Some(&session) = self.serial_to_session.get(&side) {
                self.send_packet(
                    session,
                    ServerPacket::Damage {
                        serial: defender,
                        amount: damage,
                    },
                )
                .await;
            }
        }
        if let Some(sound) = body_sound.or(weapon_sounds.map(|sounds| sounds.hit)) {
            self.play_sound(&swinger, sound).await;
        }
        if let Some(corpse) = corpse {
            self.fall(&struck, creature, corpse, ridden, Cause::Blow(attacker))
                .await;
            self.tell_if_dead_for_good(defender).await;
            return;
        }
        if self.world.downed(defender).is_some() {
            self.knocked_out(&struck).await;
            return;
        }
        // The planner's roll, as for the death cry (`announce_death`), never replayed.
        let roll = creatures::mix(u64::from(defender.raw()) ^ self.tick);
        if let Some(sound) = bodies::hurt_sound(struck.body, roll) {
            self.play_sound(&struck, sound).await;
        }
        self.animate(&struck, bodies::hurt(struck.body)).await;
        self.announce_hits(&struck).await;
        if damage > 0 {
            self.slip_bandage(defender).await;
            self.flinch(defender).await;
        }
        if let Some(level) = self.venom_of(&swinger)
            && poison::venom_lands(attacker, self.tick)
        {
            self.poison_mobile(attacker, defender, level).await;
        }
        if let Some(command) = retaliation(&self.world, attacker, defender) {
            let _ = self.apply_command(command);
        }
    }

    /// Applies deterministic kinetic wear (`StimulusKind::Kinetic`) to a forged weapon and/or
    /// the hit armor piece when they carry [`uo_ecsr::MaterialProps`] (RFC-0006 Pillar B1).
    /// Plain gear without `MaterialProps` is untouched so existing fights log no extra commands.
    /// Gear worn to nothing is gone from the world: whoever sees its wearer loses it (`0x1D`),
    /// and its wearer is told and shown what that leaves it with (`0x11`).
    async fn wear_gear(
        &mut self,
        swinger: &MobileSnapshot,
        struck: &MobileSnapshot,
        weapon_item: Option<Serial>,
        hit_armor: Option<Serial>,
    ) {
        let tick = self.tick;
        for (item, wearer, intensity) in [
            (
                weapon_item,
                swinger,
                crate::metal_tiers::WEAPON_WEAR_INTENSITY,
            ),
            (hit_armor, struck, crate::metal_tiers::ARMOR_WEAR_INTENSITY),
        ] {
            if let Some(serial) = item
                && self.world.material_props(serial).ok().flatten().is_some()
            {
                let name = self
                    .world
                    .entity_name(serial)
                    .unwrap_or_else(|| "gear".to_string());
                let _ = self.apply_command(GameCommand::ApplyStimulus {
                    facet: wearer.facet,
                    at: wearer.pos,
                    radius: 0,
                    target: Some(serial),
                    kind: uo_ecsr::StimulusKind::Kinetic,
                    intensity,
                    tick,
                });
                if self.world.contains(serial) {
                    continue;
                }
                self.remove_from_viewers_of(wearer, serial).await;
                self.tell_mobile(wearer.serial, &format!("Your {name} breaks apart!"))
                    .await;
                if let Some(&session) = self.serial_to_session.get(&wearer.serial) {
                    self.send_status(session, wearer.serial, wearer.serial)
                        .await;
                }
            }
        }
    }

    /// `0xA1` hits of `mobile` to everyone who sees it: exact to its own player and its party,
    /// out of 25 to the rest (RFC-0016). Its party gets them wherever it is (RFC-0030 §3).
    pub(crate) async fn announce_hits(&self, mobile: &MobileSnapshot) {
        let vitals = self.world.vitals_of(mobile.serial).unwrap_or_default();
        let own = self.serial_to_session.get(&mobile.serial).copied();
        let (hidden, hidden_max) = hidden_hits(vitals.hits, vitals.hits_max);
        let mut sessions = self.sessions_seeing(mobile);
        for (&member, &session) in &self.serial_to_session {
            if self.parties.together(member, mobile.serial) && !sessions.contains(&session) {
                sessions.push(session);
            }
        }
        for session in sessions {
            let exact = Some(session) == own
                || self
                    .session_to_serial
                    .get(&session)
                    .is_some_and(|&viewer| self.parties.together(viewer, mobile.serial));
            let (hits_max, hits) = if exact {
                (vitals.hits_max, vitals.hits)
            } else {
                (hidden_max, hidden)
            };
            self.send_packet(
                session,
                ServerPacket::UpdateHits {
                    serial: mobile.serial,
                    hits_max,
                    hits,
                },
            )
            .await;
        }
    }

    /// The poison level the blows of `swinger` carry: its spawn rule's (RFC-0029 §6), when it
    /// is a creature whose rule names one.
    pub(crate) fn venom_of(&self, swinger: &MobileSnapshot) -> Option<u8> {
        let creature = self.world.creature(swinger.serial)?;
        loot::rule_of(&self.config.creatures, &creature, swinger)?.poison
    }

    /// `0x72`: enters or leaves war mode. Who keeps seeing the player gets its new stance
    /// (`0x77`); a ghost that enters war mode manifests to the living in view (`0x78`) and
    /// fades from them when it leaves it (`0x1D`), see [`Self::sees`].
    pub(crate) async fn handle_war_mode(&mut self, session: SessionId, war_mode: bool) {
        if war_mode && let Some(&serial) = self.session_to_serial.get(&session) {
            self.reveal(serial).await;
        }
        if let Some(&serial) = self.session_to_serial.get(&session)
            && let Ok(before) = self.world.mobile_snapshot(serial)
        {
            let saw: BTreeSet<SessionId> = self.sessions_seeing(&before).into_iter().collect();
            if self
                .apply_command(GameCommand::Combat(CombatCmd::SetWarMode {
                    mobile: serial,
                    war_mode,
                }))
                .is_ok()
                && let Ok(after) = self.world.mobile_snapshot(serial)
            {
                let could_see = self.sessions_that_could_see(&after);
                let sees: BTreeSet<SessionId> = could_see.into_iter().collect();
                for &other in sees.iter().filter(|&&other| other != session) {
                    if saw.contains(&other) {
                        let Some(&viewer) = self.session_to_serial.get(&other) else {
                            continue;
                        };
                        self.show_moving(other, viewer, &after).await;
                    } else {
                        self.send_mobile_incoming(other, serial).await;
                    }
                }
                for &other in saw.difference(&sees) {
                    self.send_packet(other, ServerPacket::RemoveEntity { serial })
                        .await;
                }
            }
        }
        self.send_packet(session, ServerPacket::WarModeAck { war_mode })
            .await;
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::fight_numbers::CHASE_PERIOD;
    use uo_ecsr::{Creature, Skills};
    use uo_types::Layer;

    fn world_with_two(gap: u16) -> (EcsrWorld, Serial, Serial) {
        let mut world = EcsrWorld::new();
        let a = world
            .spawn_mobile(
                "a".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("spawn a");
        let b = world
            .spawn_mobile(
                "b".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(100 + gap, 100, 0),
                None,
            )
            .expect("spawn b");
        (world, a, b)
    }

    fn rabbit(world: &mut EcsrWorld, at: Point3D, temper: Temper) -> Serial {
        let serial = world
            .spawn_mobile("a rabbit".to_string(), None, Facet::Felucca, at, None)
            .expect("spawn rabbit");
        world
            .set_creature(
                serial,
                Creature {
                    home: at,
                    range: 5,
                    temper,
                    damage: None,
                },
            )
            .expect("creature");
        serial
    }

    /// RFC-0023 §11: a creature hits for its own range, scaled like fists.
    #[test]
    fn a_creature_hits_for_its_own_damage() {
        let (mut world, a, b) = world_with_two(1);
        world
            .set_creature(
                a,
                Creature {
                    home: Point3D::new(100, 100, 0),
                    range: 5,
                    temper: Temper::Calm,
                    damage: Some(uo_ecsr::DamageRange { min: 20, max: 21 }),
                },
            )
            .expect("creature");
        let blows: Vec<u16> = (0..400)
            .filter_map(|tick| {
                roll(
                    &crate::Content::test_embedded().skills,
                    &world,
                    a,
                    b,
                    &weapons::wielded(&world, a),
                    tick,
                )
            })
            .collect();
        assert!(!blows.is_empty(), "some blows land");
        // No Tactics halves 20 or 21, Strength 50 adds 2, and a creature's blow is halved.
        assert!(blows.iter().all(|&damage| damage == 6), "{blows:?}");
    }

    #[test]
    fn swings_follow_stamina() {
        assert_eq!(
            swing_ticks(100, 50),
            60,
            "bare hands, at half ModernUO's pace"
        );
        assert_eq!(swing_ticks(0, 50), 120);
        assert_eq!(swing_ticks(u16::MAX, 50), 0);
        assert_eq!(swing_ticks(100, 58), 51, "a katana swings faster");
        assert_eq!(swing_ticks(100, 25), 120, "a halberd slower");
        assert_eq!(
            swing_ticks(100, 0),
            3_000,
            "a speed of 0 never divides by zero"
        );
    }

    #[test]
    fn a_player_swings_only_in_war_mode_and_within_reach() {
        let (mut world, a, b) = world_with_two(1);
        world.set_combatant(a, Some(b)).expect("attack");
        let mut combat = Combat::default();
        assert!(
            combat
                .due(crate::Content::test_embedded(), &world, None, 10, |_| false)
                .is_empty(),
            "peace mode never swings"
        );

        world.set_war_mode(a, true).expect("war");
        let actions = combat.due(crate::Content::test_embedded(), &world, None, 10, |_| false);
        assert!(matches!(
            actions.as_slice(),
            [Action::Swing { attacker, defender, .. }] if *attacker == a && *defender == b
        ));
        assert_eq!(combat.next_swing(a), Some(10 + swing_ticks(100, 50)));
        assert!(
            combat
                .due(crate::Content::test_embedded(), &world, None, 11, |_| false)
                .is_empty(),
            "the next swing waits"
        );

        let (mut world, a, b) = world_with_two(2);
        world.set_combatant(a, Some(b)).expect("attack");
        world.set_war_mode(a, true).expect("war");
        let mut combat = Combat::default();
        assert!(
            combat
                .due(crate::Content::test_embedded(), &world, None, 10, |_| false)
                .is_empty(),
            "a player never chases"
        );
    }

    /// #300: hits it regained before it wakes make no target of someone knocked out.
    #[test]
    fn nobody_fights_someone_knocked_out() {
        let (mut world, fallen, player) = world_with_two(1);
        let creature = rabbit(&mut world, Point3D::new(101, 101, 0), Temper::Aggressive);
        world.knock_out(fallen, None, 0, 900).expect("falls");
        world.set_hits(fallen, 5).expect("hits");
        let mut combat = Combat::default();
        combat.provoke(creature, fallen);
        assert!(combat.provocations(&world).is_empty(), "no prey");

        world.set_war_mode(player, true).expect("war");
        for fighter in [player, creature] {
            world.set_combatant(fighter, Some(fallen)).expect("aims");
        }
        assert_eq!(
            combat.due(crate::Content::test_embedded(), &world, None, 10, |_| false),
            vec![Action::GiveUp(creature)],
            "the player waits to execute"
        );
        world.revive_downed(fallen, player, 20).expect("up");
        assert!(
            combat
                .due(crate::Content::test_embedded(), &world, None, 20, |_| false)
                .iter()
                .any(|action| matches!(
                    action,
                    Action::Swing { attacker, .. } if *attacker == player
                ))
        );
    }

    #[test]
    fn rolls_are_the_same_for_the_same_world_and_tick() {
        let (mut world, a, b) = world_with_two(1);
        let mut first = Vec::new();
        let mut second = Vec::new();
        for tick in 0..200 {
            first.push(roll(
                &crate::Content::test_embedded().skills,
                &world,
                a,
                b,
                &weapons::FISTS,
                tick,
            ));
            second.push(roll(
                &crate::Content::test_embedded().skills,
                &world,
                a,
                b,
                &weapons::FISTS,
                tick,
            ));
        }
        assert_eq!(first, second);
        assert!(first.iter().any(Option::is_some), "some blows land");
        assert!(first.iter().any(Option::is_none), "some miss");
        assert!(
            first
                .iter()
                .flatten()
                .all(|damage| (1..=8).contains(damage)),
            "untrained fists hit for 1 to 8 (halved between people)"
        );

        // A grandmaster wrestler against a novice almost never misses.
        let mut skills = Skills::default();
        skills.set_base(weapons::skill::WRESTLING, 1_000);
        world.set_skills(a, skills).expect("skills");
        let hits = (0..1_000)
            .filter(|&tick| {
                roll(
                    &crate::Content::test_embedded().skills,
                    &world,
                    a,
                    b,
                    &weapons::FISTS,
                    tick,
                )
                .is_some()
            })
            .count();
        assert!(hits == 1_000, "chance is capped at a sure hit: {hits}");
    }

    #[test]
    fn a_creature_chases_then_gives_up_past_its_range() {
        let (mut world, player, _) = world_with_two(1);
        let creature = rabbit(&mut world, Point3D::new(103, 100, 0), Temper::Calm);
        world
            .set_combatant(creature, Some(player))
            .expect("fight back");
        let mut combat = Combat::default();
        let actions = combat.due(crate::Content::test_embedded(), &world, None, 0, |_| false);
        assert!(matches!(
            actions.as_slice(),
            [Action::Chase(Step { mobile, direction: uo_types::Direction::West, running: true })]
                if *mobile == creature
        ));
        assert!(
            combat
                .due(crate::Content::test_embedded(), &world, None, 1, |_| false)
                .is_empty(),
            "one step every CHASE_PERIOD"
        );
        assert_eq!(
            combat
                .due(
                    crate::Content::test_embedded(),
                    &world,
                    None,
                    CHASE_PERIOD,
                    |_| false
                )
                .len(),
            1
        );

        world
            .set_mobile_position(creature, Facet::Felucca, Point3D::new(120, 100, 0))
            .expect("far away");
        assert_eq!(
            combat.due(crate::Content::test_embedded(), &world, None, 100, |_| {
                false
            }),
            vec![Action::GiveUp(creature)],
            "past CHASE_RANGE"
        );
    }

    #[test]
    fn a_creature_in_reach_turns_to_face_its_combatant_before_it_swings() {
        let (mut world, player, _) = world_with_two(1);
        let creature = rabbit(&mut world, Point3D::new(101, 101, 0), Temper::Calm);
        world
            .set_combatant(creature, Some(player))
            .expect("fight back");
        let mut combat = Combat::default();
        let actions = combat.due(crate::Content::test_embedded(), &world, None, 0, |_| false);
        assert!(
            matches!(
                actions.as_slice(),
                [
                    Action::Face(Step { mobile, direction: uo_types::Direction::Up, running: false }),
                    Action::Swing { attacker, .. },
                ] if *mobile == creature && *attacker == creature
            ),
            "{actions:?}"
        );

        world
            .move_mobile(creature, uo_types::Direction::Up, false)
            .expect("turn in place");
        let next = combat.next_swing(creature).expect("fighting");
        let actions = combat.due(crate::Content::test_embedded(), &world, None, next, |_| {
            false
        });
        assert!(
            matches!(actions.as_slice(), [Action::Swing { .. }]),
            "already facing: {actions:?}"
        );
    }

    #[test]
    fn only_a_calm_or_aggressive_creature_without_a_combatant_fights_back() {
        let (mut world, player, other) = world_with_two(1);
        let calm = rabbit(&mut world, Point3D::new(101, 101, 0), Temper::Calm);
        let timid = rabbit(&mut world, Point3D::new(99, 99, 0), Temper::Timid);
        let fierce = rabbit(&mut world, Point3D::new(99, 101, 0), Temper::Aggressive);
        assert_eq!(
            retaliation(&world, player, calm),
            Some(GameCommand::Combat(CombatCmd::Attack {
                mobile: calm,
                target: Some(player)
            }))
        );
        assert_eq!(
            retaliation(&world, player, fierce),
            Some(GameCommand::Combat(CombatCmd::Attack {
                mobile: fierce,
                target: Some(player)
            }))
        );
        assert_eq!(retaliation(&world, player, timid), None);
        assert_eq!(
            retaliation(&world, calm, player),
            None,
            "players pick their fights"
        );
        world.set_combatant(calm, Some(other)).expect("busy");
        assert_eq!(retaliation(&world, player, calm), None);
    }

    fn wield(world: &mut EcsrWorld, mobile: Serial, layer: Layer, graphic: u16) {
        world
            .spawn_worn(mobile, "weapon", layer, graphic, 0)
            .expect("wield");
    }

    fn train(world: &mut EcsrWorld, mobile: Serial, id: u16, base: u16) {
        let mut skills = world.skills_of(mobile).expect("skills");
        skills.set_base(id, base);
        world.set_skills(mobile, skills).expect("set skills");
    }

    #[test]
    fn the_wielded_weapon_picks_the_skill_speed_damage_and_swing() {
        let (mut world, a, b) = world_with_two(1);
        assert_eq!(weapons::wielded(&world, a), weapons::FISTS);
        wield(&mut world, a, Layer::TwoHanded, 0x1B7A);
        assert_eq!(
            weapons::wielded(&world, a),
            weapons::FISTS,
            "a shield is no weapon"
        );
        wield(&mut world, a, Layer::OneHanded, 0x13FF);
        let katana = weapons::wielded(&world, a);
        assert_eq!(katana.skill, weapons::skill::ESPADAS_1M);

        world.set_combatant(a, Some(b)).expect("attack");
        world.set_war_mode(a, true).expect("war");
        let mut combat = Combat::default();
        let actions = combat.due(crate::Content::test_embedded(), &world, None, 10, |_| false);
        let [Action::Swing { action, .. }] = actions.as_slice() else {
            panic!("one swing: {actions:?}");
        };
        assert_eq!(
            *action,
            weapons::animation::SLASH_1H,
            "a person swings the katana"
        );
        assert_eq!(
            swing_action(0xC9, &katana),
            5,
            "an animal attacks as itself"
        );
        assert_eq!(swing_action(0x190, &katana), weapons::animation::SLASH_1H);
        assert_eq!(
            swing_action(0x190, &weapons::FISTS),
            weapons::animation::WRESTLE
        );
        assert_eq!(combat.next_swing(a), Some(10 + swing_ticks(100, 58)));

        // A grandmaster swordsman rolls the katana's 5 to 26, times 1.5 for grandmaster
        // Tactics, plus 2 for 50 strength, halved against a person: 4 to 20.
        train(&mut world, a, weapons::skill::ESPADAS_1M, 1_000);
        train(&mut world, a, TACTICS, 1_000);
        let damage: Vec<u16> = (0..500)
            .filter_map(|tick| {
                roll(
                    &crate::Content::test_embedded().skills,
                    &world,
                    a,
                    b,
                    &katana,
                    tick,
                )
            })
            .collect();
        assert_eq!(damage.len(), 500, "a sure hit against a novice");
        assert!(damage.iter().all(|&d| (4..=20).contains(&d)), "{damage:?}");
        assert!(
            damage.iter().any(|&d| d >= 18),
            "reaches the top of the range"
        );

        // Wrestling no longer counts for the attacker; Swords does.
        train(&mut world, a, weapons::skill::ESPADAS_1M, 0);
        train(&mut world, a, weapons::skill::WRESTLING, 1_000);
        let hits = (0..1_000)
            .filter(|&tick| {
                roll(
                    &crate::Content::test_embedded().skills,
                    &world,
                    a,
                    b,
                    &katana,
                    tick,
                )
                .is_some()
            })
            .count();
        assert!((400..600).contains(&hits), "untrained swordsman: {hits}");
    }

    #[test]
    fn the_defender_defends_with_its_own_weapon_skill() {
        let (mut world, a, b) = world_with_two(1);
        train(&mut world, b, weapons::skill::WRESTLING, 1_000);
        let against_wrestler = (0..1_000)
            .filter(|&tick| {
                roll(
                    &crate::Content::test_embedded().skills,
                    &world,
                    a,
                    b,
                    &weapons::FISTS,
                    tick,
                )
                .is_some()
            })
            .count();
        wield(&mut world, b, Layer::OneHanded, 0x1401);
        let against_fencer = (0..1_000)
            .filter(|&tick| {
                roll(
                    &crate::Content::test_embedded().skills,
                    &world,
                    a,
                    b,
                    &weapons::FISTS,
                    tick,
                )
                .is_some()
            })
            .count();
        assert!(
            against_fencer > against_wrestler * 3 / 2,
            "an untrained fencer defends worse than a wrestler: {against_fencer} vs \
             {against_wrestler}"
        );
    }

    #[test]
    fn damage_is_halved_unless_a_person_strikes_a_creature() {
        let (mut world, person, other) = world_with_two(1);
        let creature = rabbit(&mut world, Point3D::new(101, 101, 0), Temper::Calm);
        train(&mut world, person, weapons::skill::WRESTLING, 1_000);
        train(&mut world, creature, weapons::skill::WRESTLING, 1_000);
        // Average damage of a landed blow, in hundredths.
        let average = |world: &EcsrWorld, from: Serial, to: Serial| -> u64 {
            let hits: Vec<u64> = (0..2_000)
                .filter_map(|tick| {
                    roll(
                        &crate::Content::test_embedded().skills,
                        world,
                        from,
                        to,
                        &weapons::FISTS,
                        tick,
                    )
                })
                .map(u64::from)
                .collect();
            hits.iter().sum::<u64>() * 100 / hits.len() as u64
        };
        let on_creature = average(&world, person, creature);
        let on_person = average(&world, person, other);
        let creature_on_person = average(&world, creature, person);
        assert!(
            on_creature > on_person * 3 / 2,
            "{on_creature} vs {on_person}"
        );
        assert!(
            on_creature > creature_on_person * 3 / 2,
            "{on_creature} vs {creature_on_person}"
        );
    }

    #[test]
    fn the_status_bar_shows_the_wielded_weapon_s_range() {
        let (mut world, a, _) = world_with_two(1);
        // Times `(tactics + 50) / 100`, plus 2 for 50 strength.
        assert_eq!(
            status_damage(&crate::Content::test_embedded().skills, &world, a),
            (2, 6),
            "untrained fists"
        );
        wield(&mut world, a, Layer::TwoHanded, 0x143E);
        train(&mut world, a, TACTICS, 1_000);
        assert_eq!(
            status_damage(&crate::Content::test_embedded().skills, &world, a),
            (9, 75),
            "halberd at grandmaster Tactics"
        );
    }

    #[test]
    fn armor_takes_its_part_of_every_blow() {
        let (mut world, a, b) = world_with_two(1);
        train(&mut world, a, weapons::skill::WRESTLING, 1_000);
        wield(&mut world, a, Layer::TwoHanded, 0x143E);
        let halberd = weapons::wielded(&world, a);
        let total = |world: &EcsrWorld| -> u64 {
            (0..1_000)
                .filter_map(|tick| {
                    roll(
                        &crate::Content::test_embedded().skills,
                        world,
                        a,
                        b,
                        &halberd,
                        tick,
                    )
                })
                .map(u64::from)
                .sum()
        };
        let bare = total(&world);
        for (layer, graphic) in [
            (Layer::Neck, 0x1413),
            (Layer::Gloves, 0x1414),
            (Layer::Helm, 0x1412),
            (Layer::Arms, 0x1410),
            (Layer::Pants, 0x1411),
            (Layer::InnerTorso, 0x1415),
        ] {
            wield(&mut world, b, layer, graphic);
        }
        let plated = total(&world);
        assert!(plated < bare / 2, "full plate: {plated} vs {bare} bare");
        assert!(
            (0..1_000)
                .filter_map(|tick| roll(
                    &crate::Content::test_embedded().skills,
                    &world,
                    a,
                    b,
                    &halberd,
                    tick
                ))
                .all(|damage| damage >= 1),
            "a blow that lands always hurts"
        );
    }

    #[test]
    fn a_provocation_is_served_once_and_only_while_it_still_holds() {
        let (mut world, player, other) = world_with_two(3);
        let fierce = rabbit(&mut world, Point3D::new(100, 102, 0), Temper::Aggressive);
        let calm = rabbit(&mut world, Point3D::new(100, 98, 0), Temper::Calm);
        let mut combat = Combat::default();
        combat.provoke(fierce, other);
        combat.provoke(fierce, player);
        combat.provoke(calm, player);
        assert_eq!(
            combat.provocations(&world),
            vec![(fierce, player)],
            "the newest player wins; a calm creature is never provoked"
        );
        assert!(combat.provocations(&world).is_empty(), "served once");

        combat.provoke(fierce, player);
        world
            .set_mobile_position(player, Facet::Felucca, Point3D::new(100, 120, 0))
            .expect("walk away");
        assert!(
            combat.provocations(&world).is_empty(),
            "a player past AGGRO_RANGE is stale"
        );

        combat.provoke(fierce, other);
        world.set_combatant(fierce, Some(player)).expect("busy");
        assert!(
            combat.provocations(&world).is_empty(),
            "a creature already fighting keeps its fight"
        );
    }
}
