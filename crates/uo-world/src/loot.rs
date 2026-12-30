//! Loot (RFC-0023 §8): what a creature's corpse holds when it dies.
//!
//! A spawn rule lists its loot: item types, each with a chance and an amount range. When one of
//! its creatures dies, the shard rolls the list and fills the corpse through
//! [`GameCommand::SpawnItemIn`] commands, one per item that comes up. As with blows, the roll
//! happens only on the live shard: each command carries the amount and the spot it rolled, so
//! a replay puts the same items in the same places without rolling (RFC-0008 invariant 2).

use uo_ecsr::{CORPSE_GRAPHIC, Creature, EcsrWorld, GameCommand, MobileSnapshot};
use uo_types::Serial;

use crate::containers;
use crate::creatures::{CreatureSpawn, mix};
use crate::items::ItemType;

/// One line of a spawn rule's loot: `item_type` comes up with `chance` percent, in a stack of
/// `min` to `max` units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loot {
    /// Its type, an [`ItemType::item_type`] the shard defines.
    pub item_type: String,
    /// Chance it comes up, in percent (`1..=100`).
    pub chance: u8,
    /// Fewest units in the stack (at least 1).
    pub min: u16,
    /// Most units in the stack (at least `min`).
    pub max: u16,
}

/// The item type of gold coins, which the shard defines by itself when a rule loots it and
/// the configuration does not define it.
pub const GOLD: &str = "GoldCoin";

/// Salt that keeps loot rolls apart from the combat and wander rolls, which hash the same
/// serials and ticks.
const LOOT_SALT: u64 = 0x100F_0000_0000_0001;

/// The built-in gold coin type: graphic `0x0EED`, weightless (a coin weighs a fiftieth of a
/// stone, below what `Weight` counts).
#[must_use]
pub fn gold_coin() -> ItemType {
    ItemType {
        item_type: GOLD.to_string(),
        name: "gold coin".to_string(),
        graphic: 0x0EED,
        hue: 0,
        weight: 0,
    }
}

/// `types` with [`gold_coin`] added when some rule in `rules` loots [`GOLD`] and `types` does
/// not define it. A configured `GoldCoin` always wins.
#[must_use]
pub(crate) fn with_gold(mut types: Vec<ItemType>, rules: &[CreatureSpawn]) -> Vec<ItemType> {
    let looted = rules
        .iter()
        .flat_map(|rule| &rule.loot)
        .any(|loot| loot.item_type == GOLD);
    if looted && !types.iter().any(|t| t.item_type == GOLD) {
        types.push(gold_coin());
    }
    types
}

/// The rule `creature` belongs to, the way the spawner counts it ([`CreatureSpawn::owns`]).
/// `fallen` is the creature as it stood before it died. `None` when the rule was removed since the
/// creature spawned.
pub(crate) fn rule_of<'a>(
    rules: &'a [CreatureSpawn],
    creature: &Creature,
    fallen: &MobileSnapshot,
) -> Option<&'a CreatureSpawn> {
    rules.iter().find(|rule| rule.owns(creature, fallen))
}

/// The [`GameCommand::SpawnItemIn`]s that fill `corpse` with `rule`'s loot at `tick`, in the
/// rule's order. Each line rolls on a hash of the corpse, the tick and its place in the list;
/// a line whose type the world does not define as an item type or a material (an ore, say)
/// gives nothing.
pub(crate) fn loot_commands(
    world: &EcsrWorld,
    rule: &CreatureSpawn,
    corpse: Serial,
    tick: u64,
) -> Vec<GameCommand> {
    let Some(gump) = containers::gump_of(CORPSE_GRAPHIC) else {
        return Vec::new();
    };
    rule.loot
        .iter()
        .enumerate()
        .filter(|(_, loot)| world.is_spawnable_item(&loot.item_type))
        .filter_map(|(line, loot)| {
            let seed = mix(u64::from(corpse.raw()) ^ mix(tick ^ LOOT_SALT) ^ ((line as u64) << 40));
            if seed % 100 >= u64::from(loot.chance) {
                return None;
            }
            let (min, max) = (loot.min.max(1), loot.max.max(loot.min.max(1)));
            let span = u64::from(max - min) + 1;
            let amount = min + u16::try_from((seed >> 8) % span).unwrap_or(0);
            Some(GameCommand::SpawnItemIn {
                item_type: loot.item_type.clone(),
                container: corpse,
                at: gump.spot(seed >> 32),
                amount,
                hue: None,
            })
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_ecsr::{RuleKey, Temper};
    use uo_types::{Facet, Point3D};

    fn skeletons(loot: Vec<Loot>) -> CreatureSpawn {
        CreatureSpawn {
            name: "a skeleton".to_string(),
            key: RuleKey::of("skeleton"),
            body: 50,
            hue: 0,
            temper: Temper::Aggressive,
            facet: Facet::Felucca,
            home: Point3D::new(100, 100, 0),
            range: 3,
            count: 1,
            loot,
            stats: None,
            poison: None,
        }
    }

    fn gold(chance: u8, min: u16, max: u16) -> Loot {
        Loot {
            item_type: GOLD.to_string(),
            chance,
            min,
            max,
        }
    }

    fn apply(world: &mut EcsrWorld, commands: &[GameCommand]) -> Vec<Serial> {
        let rules = crate::command::CommandRules {
            terrain: None,
            spawn: (Facet::Felucca, Point3D::new(1, 1, 0)),
            tick: 0,
            content: crate::Content::test_embedded(),
        };
        commands
            .iter()
            .filter_map(|command| {
                crate::command::execute(world, rules, command)
                    .ok()
                    .flatten()
            })
            .collect()
    }

    /// A world with gold defined and one skeleton of `rule` killed: the skeleton as it stood,
    /// its creature component and its corpse.
    fn dead_skeleton(rule: &CreatureSpawn) -> (EcsrWorld, Creature, MobileSnapshot, Serial) {
        let mut world = EcsrWorld::new();
        let coin = gold_coin();
        apply(
            &mut world,
            &[GameCommand::DefineItemType {
                item_type: coin.item_type,
                name: coin.name,
                graphic: coin.graphic,
                hue: coin.hue,
                weight: coin.weight,
            }],
        );
        let (spawns, _) =
            crate::creatures::spawn_commands(&world, None, std::slice::from_ref(rule), 0);
        let skeleton = apply(&mut world, &spawns)[0];
        let creature = world.creature(skeleton).expect("creature");
        let fallen = world.mobile_snapshot(skeleton).expect("snapshot");
        let corpse = world.kill(skeleton).expect("corpse");
        (world, creature, fallen, corpse)
    }

    #[test]
    fn a_dead_creature_finds_its_rule_and_fills_its_corpse() {
        let rule = skeletons(vec![gold(100, 10, 25)]);
        let (mut world, creature, fallen, corpse) = dead_skeleton(&rule);
        let rules = [skeletons(Vec::new()), rule.clone()];
        let owner = rule_of(&rules[1..], &creature, &fallen).expect("its rule");
        assert_eq!(owner, &rule);
        let renamed = CreatureSpawn {
            name: "um esqueleto".to_string(),
            ..rule.clone()
        };
        let rules = [renamed];
        assert_eq!(rule_of(&rules, &creature, &fallen), Some(&rules[0]));
        let another = CreatureSpawn {
            key: RuleKey::of("bony_thing"),
            ..rule.clone()
        };
        assert!(rule_of(&[another], &creature, &fallen).is_none());

        let commands = loot_commands(&world, owner, corpse, 7);
        assert_eq!(
            commands,
            loot_commands(&world, owner, corpse, 7),
            "same roll"
        );
        let [GameCommand::SpawnItemIn { amount, at, .. }] = commands[..] else {
            panic!("one stack of gold: {commands:?}");
        };
        assert!((10..=25).contains(&amount), "{amount}");
        let gump = containers::gump_of(CORPSE_GRAPHIC).expect("corpse gump");
        assert_eq!(gump.clamp(at), at, "the spot is inside the gump");

        let before = world.items_in_container(corpse).expect("contents").len();
        let coins = apply(&mut world, &commands);
        assert_eq!(coins.len(), 1);
        let contents = world.items_in_container(corpse).expect("contents");
        assert_eq!(contents.len(), before + 1);
        assert!(contents.contains(&coins[0]));
    }

    #[test]
    fn chances_amounts_and_undefined_types_are_respected() {
        let rule = skeletons(vec![
            gold(0, 1, 1),
            Loot {
                item_type: "Unknown".to_string(),
                chance: 100,
                min: 1,
                max: 1,
            },
            gold(100, 5, 5),
        ]);
        let (world, _, _, corpse) = dead_skeleton(&rule);
        for tick in 0..50 {
            let commands = loot_commands(&world, &rule, corpse, tick);
            assert!(
                matches!(commands[..], [GameCommand::SpawnItemIn { amount: 5, .. }]),
                "never the 0 % line or the undefined type: {commands:?}"
            );
        }
        let half = skeletons(vec![gold(50, 1, 1)]);
        let hits = (0..1_000)
            .filter(|&tick| !loot_commands(&world, &half, corpse, tick).is_empty())
            .count();
        assert!((400..=600).contains(&hits), "about half: {hits}");
    }

    #[test]
    fn gold_is_defined_only_when_looted_and_not_configured() {
        assert!(with_gold(Vec::new(), &[skeletons(Vec::new())]).is_empty());
        assert_eq!(
            with_gold(Vec::new(), &[skeletons(vec![gold(100, 1, 2)])]),
            vec![gold_coin()]
        );
        let own = ItemType {
            hue: 0x0035,
            ..gold_coin()
        };
        assert_eq!(
            with_gold(vec![own.clone()], &[skeletons(vec![gold(100, 1, 2)])]),
            vec![own]
        );
    }
}
