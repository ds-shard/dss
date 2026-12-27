//! The numbers of how creatures fight (RFC-0051), all in this one file.
//!
//! **Every number here is provisional:** picked while building, and each is meant to be changed
//! after playing. The owner agreed to those of the casts (2026-12-24) and to none of the others
//! yet. They are shard rules: the planners turn them into logged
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

/// Ticks a creature winds up a cast, in plain sight, before it lands: 1.5 s, and 2.5 s for the
/// Deathfiend and the Castellan. Someone who sees it has that long to break it or to get away.
pub(crate) const WINDUP: u64 = 30;
pub(crate) const CHIEF_WINDUP: u64 = 50;
/// Ticks between two casts of the same creature: 12, 8, 10 and 8 s.
pub(crate) const GOBLIN_RECHARGE: u64 = 240;
pub(crate) const GNOME_RECHARGE: u64 = 160;
pub(crate) const GHOUL_RECHARGE: u64 = 200;
pub(crate) const CHIEF_RECHARGE: u64 = 160;
/// A ghoul drains whoever it fights once it has less than this share of its hits, in percent.
pub(crate) const GHOUL_DRAINS_BELOW: u32 = 60;
/// Most creatures that wind up a cast at the same foe at once.
pub(crate) const CASTERS_AT_ONCE: usize = 2;

/// Ticks between two steps of a creature after its foe: 200 ms a tile, a player's running pace.
pub(crate) const CHASE_PERIOD: u64 = 4;
/// Ticks a creature takes to act once it notices somebody: from the first to the second, each its
/// own, so that a pack does not move as one.
pub(crate) const REACTION: [u64; 2] = [4, 12];
/// Node budget of one search for a way around what stands between a creature and its foe (about
/// 1.5 ms), and the most searches in one tick for all of them.
pub(crate) const CHASE_PATH_NODES: usize = 512;
pub(crate) const CHASE_SEARCHES: usize = 2;
/// How long a creature waits before it searches again: 1 s.
pub(crate) const SEARCH_PERIOD: u64 = 20;
/// Searches that find no way before a creature gives its foe up as out of reach.
pub(crate) const SEARCHES: u8 = 2;
/// How far a foe moves from where a way leads before the way is searched again.
pub(crate) const STALE_WAY: u16 = 2;
/// How often a creature with no room beside its foe looks for some: half a second.
pub(crate) const WAIT_PERIOD: u64 = 10;
/// Most tiles it looks at to get round a crowd.
pub(crate) const CROWD_TILES: usize = 64;
/// Times a creature waits for others to make room before it squeezes past them.
pub(crate) const PATIENCE: u8 = 5;
/// How long a creature leaves alone someone it could not reach: 10 s.
pub(crate) const SHUN: u64 = 200;

/// A creature with less than this share of its hits left may lose its nerve, in percent.
pub(crate) const ROUT_PERCENT: u32 = 25;
/// How likely one that faces a greater threat than its own then runs, in percent.
pub(crate) const ROUT_ODDS: u64 = 60;
/// How long it runs before it turns to fight again: 2 s.
pub(crate) const ROUT_TICKS: u64 = 40;
/// How long it stays once it ran: 1 minute.
pub(crate) const NERVE: u64 = 1_200;

/// How far past its home range a creature fights, unless somebody hurts it there.
pub(crate) const FIGHT_LEASH: u16 = 24;
/// How long after its last wound a creature that far from home goes back: 5 s.
pub(crate) const LEASH_CALM: u64 = 100;

/// A wounded creature calls others of its kind this near, this many at most.
pub(crate) const CALL_RANGE: u16 = 6;
pub(crate) const CALL_MOST: usize = 3;
/// Points of grudge a call is worth to who answers it.
pub(crate) const CALL_GRUDGE: u32 = 10;
/// How long before the same creature calls again: 10 s.
pub(crate) const CALL_PERIOD: u64 = 200;
