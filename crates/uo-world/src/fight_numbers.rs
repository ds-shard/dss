//! The numbers of how creatures fight (RFC-0051), all in this one file.
//!
//! **Every number here is provisional:** picked while building, none is the owner's yet, and each
//! is meant to be changed after playing. They are shard rules: the planners turn them into logged
//! commands, so a replay never reads them and a change here breaks no old log. Times are in ticks
//! (20 a second) and distances in tiles (Chebyshev).

/// Swings are weighed over this long: 10 s.
pub(crate) const THREAT_WINDOW: u64 = 200;
/// Casts of its best strike a caster's threat counts, as long as its soul power pays for one.
pub(crate) const THREAT_CASTS: u64 = 2;
/// Max hits that weigh one point of threat.
pub(crate) const THREAT_HITS: u64 = 10;
/// Armor rating that weighs one point of threat.
pub(crate) const THREAT_ARMOR: u64 = 4;
/// How long a reckoned threat is good for: 1 s.
pub(crate) const THREAT_FRESH: u64 = 20;

/// Points of grudge a creature holds for each percent of its max hits someone took.
pub(crate) const GRUDGE_PER_PERCENT: u32 = 2;
/// How long a grudge nobody feeds takes to fade away: 20 s.
pub(crate) const GRUDGE_FADE: u64 = 400;
/// What healing its foe is worth to a creature, in percent of what the same hits taken from it are.
pub(crate) const HEALER_PERCENT: u32 = 50;
/// Points of grudge for a taunt.
pub(crate) const TAUNT_GRUDGE: u32 = 60;
/// Points of grudge for being taken hold of.
pub(crate) const GRAPPLE_GRUDGE: u32 = 15;

/// Points a caster is worth more to the most cunning creature.
pub(crate) const CASTER_POINTS: i64 = 40;
/// How long after a cast its caster is known for one: 10 s.
pub(crate) const CASTER_MEMORY: u64 = 200;
/// Points someone nearly down is worth more to the most cunning creature.
pub(crate) const WOUNDED_POINTS: i64 = 20;
/// Nearly down: less than this share of its hits left, in percent.
pub(crate) const WOUNDED_PERCENT: u32 = 30;
/// Cunning, in percent, for each point of Intelligence, and its bounds.
pub(crate) const CUNNING_PER_INT: u16 = 2;
pub(crate) const CUNNING: [u16; 2] = [20, 100];
/// Points each tile of distance takes off.
pub(crate) const TILE_POINTS: i64 = 8;
/// Creatures that fight one foe before the next one looks for another.
pub(crate) const CROWD: u16 = 3;
/// Points each creature past [`CROWD`] takes off.
pub(crate) const CROWD_POINTS: i64 = 12;

/// How often a fighting creature looks for a better foe: twice a second.
pub(crate) const THINK_PERIOD: u64 = 10;
/// How many points better another foe must be for a creature to turn on it.
pub(crate) const TURN_POINTS: i64 = 15;
/// How long a creature that turned stays on its new foe: 2 s.
pub(crate) const TURN_HOLD: u64 = 40;
/// How long a taunted creature stays on its taunter: 6 s.
pub(crate) const TAUNT_HOLD: u64 = 120;
