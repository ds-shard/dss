//! The tester's box, a test aid rather than UO parity: a wooden box by the birth tile with a
//! bag for each thing to try and a pile of gold, and an anvil and a forge beside it. A fresh
//! character can try crafting, gathering, smelting, healing, potions, food, weapons, armor,
//! vendors and the bank without harvesting, buying or looting first.
//!
//! [`BAGS`] says what each bag holds. A bag taken out of the box comes back full, and so does
//! the gold; a box taken away comes back with everything in it, as do the anvil and the forge.
//! The shard looks every `creatures::SPAWN_PERIOD` ticks, as for ground items (RFC-0021).
//!
//! Like the ground items' planner, [`missing`] only decides: the shard defines the item types
//! it needs and puts back what is missing through logged `DefineItemType`, `SpawnItem` and
//! `SpawnItemIn` commands, so a replay re-runs them without looking (RFC-0008 invariant 2).
//! Each item type is the one its system already defines (the craft recipes, the gathering
//! resources, bandages, gold); [`builtin_type`] adds the box's own types, potions and food.
//! Items that do not stack in the client's tile data go in one by one, as a vendor sells them.

use tracing::warn;
use uo_ecsr::{EcsrWorld, GameCommand, SnapshotComponent};
use uo_types::{Facet, Point3D, Serial};

use crate::items::ItemType;
use crate::{alchemy, blacksmithy, containers, creatures, loot, smelting, state::ShardState, uses};

/// Where the box lies unless the shard says otherwise: two tiles east of the birth tile
/// ([`crate::DEFAULT_SPAWN_POS`]), on flat ground.
pub const TESTER_BOX_POS: Point3D = Point3D::new(1497, 1629, 10);

/// The box's item type.
const BOX: &str = "TesterBox";
/// A wooden box, which opens the small chest gump.
const BOX_GRAPHIC: u16 = 0x0E7D;
/// A bag.
const BAG_GRAPHIC: u16 = 0x0E76;
/// Gold in the box, for vendors, the bank and trades.
const GOLD_AMOUNT: u16 = 1_000;

/// The anvil and the forge beside the box, by item type and offset from the box: a player by
/// the box reaches both (`blacksmithy::ANVIL_REACH`, `smelting::FORGE_REACH`).
const BESIDE: [(&str, u16, i8); 2] = [("Anvil", 2, -1), ("Forge", 2, 1)];

/// One bag of the box.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Bag {
    /// Its item type, which tells it apart from the other bags in the box.
    pub(crate) item_type: &'static str,
    /// Its name.
    name: &'static str,
    /// Its hue.
    hue: u16,
    /// What goes in it: item types and units.
    pub(crate) contents: &'static [(&'static str, u16)],
}

/// The bags of the box. The amounts keep each bag light enough to carry (ore weighs 12
/// stones, a log 2).
pub(crate) const BAGS: [Bag; 4] = [
    Bag {
        item_type: "TesterToolBag",
        name: "tool bag",
        hue: 0x0058,
        contents: &[
            ("Saw", 1),
            (blacksmithy::HAMMER, 1),
            ("Pickaxe", 1),
            ("Hatchet", 1),
            (alchemy::MORTAR, 1),
        ],
    },
    Bag {
        item_type: "TesterResourceBag",
        name: "resource bag",
        hue: 0x0030,
        contents: &[("Log", 20), (smelting::INGOT, 50), ("IronOre", 3)],
    },
    Bag {
        item_type: "TesterCombatBag",
        name: "combat bag",
        hue: 0x0021,
        contents: &[
            ("Katana", 1),
            ("Kryss", 1),
            ("Mace", 1),
            ("QuarterStaff", 1),
            ("Bardiche", 1),
            ("PlateHelm", 1),
            ("PlateGorget", 1),
            ("PlateChest", 1),
            ("PlateArms", 1),
            ("PlateGloves", 1),
            ("PlateLegs", 1),
            ("HeaterShield", 1),
        ],
    },
    Bag {
        item_type: "TesterHealingBag",
        name: "healing bag",
        hue: 0x0044,
        contents: &[
            (uses::BANDAGE_TYPE, 50),
            ("HealPotion", 3),
            ("RefreshPotion", 3),
            ("CurePotion", 3),
            ("GreaterCurePotion", 2),
            ("PoisonPotion", 3),
            ("Apple", 10),
            ("BreadLoaf", 5),
            ("CookedBird", 5),
        ],
    },
];

/// The item types of the box that no other system defines: the box, its bags, the anvil and
/// the forge, potions and food (graphics as `food::potion_of` and `food::food_fill` read them;
/// a potion's strength is what its type starts with), and the bandage and gold types, which
/// their systems define only when they first need them.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    if item_type == uses::BANDAGE_TYPE {
        return Some(uses::bandage_type());
    }
    if item_type == loot::GOLD {
        return Some(loot::gold_coin());
    }
    let (name, graphic, hue, weight) = match item_type {
        BOX => ("tester's box", BOX_GRAPHIC, 0, 4),
        "Anvil" => ("anvil", 0x0FAF, 0, 50),
        "Forge" => ("forge", 0x0FB1, 0, 50),
        "HealPotion" => ("heal potion", 0x0F0C, 0, 1),
        "RefreshPotion" => ("refresh potion", 0x0F0B, 0, 1),
        "CurePotion" => ("cure potion", 0x0F07, 0, 1),
        "GreaterCurePotion" => ("greater cure potion", 0x0F07, 0, 1),
        "PoisonPotion" => ("poison potion", 0x0F0A, 0, 1),
        "Apple" => ("apple", 0x09D0, 0, 1),
        "BreadLoaf" => ("bread loaf", 0x103B, 0, 1),
        "CookedBird" => ("cooked bird", 0x09B7, 0, 1),
        _ => {
            let bag = BAGS.iter().find(|bag| bag.item_type == item_type)?;
            (bag.name, BAG_GRAPHIC, bag.hue, 2)
        }
    };
    Some(ItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue,
        weight,
    })
}

/// What the box's corner at `(facet, at)` lacks.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Missing {
    /// The box lying at `at`, or `None` when there is none.
    pub(crate) chest: Option<Serial>,
    /// The bags the box lacks: all of them when there is no box.
    pub(crate) bags: Vec<&'static Bag>,
    /// Whether the box lacks its gold.
    pub(crate) gold: bool,
    /// What is gone from beside the box, by item type and tile.
    pub(crate) beside: Vec<(&'static str, Point3D)>,
}

impl Missing {
    /// Whether nothing is missing.
    pub(crate) fn is_empty(&self) -> bool {
        self.chest.is_some() && self.bags.is_empty() && !self.gold && self.beside.is_empty()
    }
}

/// The item of `item_type` lying on the tile of `pos`, if any.
fn lying(world: &EcsrWorld, facet: Facet, pos: Point3D, item_type: &str) -> Option<Serial> {
    world
        .items_in_range(facet, pos, 0)
        .into_iter()
        .find(|&serial| {
            world
                .ground_item(serial)
                .is_ok_and(|item| item.item_type.as_deref() == Some(item_type))
        })
}

/// What the box's corner at `(facet, at)` lacks: the box, the bags and the gold in it, and the
/// anvil and the forge beside it.
pub(crate) fn missing(world: &EcsrWorld, facet: Facet, at: Point3D) -> Missing {
    let chest = lying(world, facet, at, BOX);
    let held: Vec<String> = chest
        .and_then(|chest| world.items_in_container(chest).ok())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| world.item_stack(item).ok()?.item_type)
        .collect();
    let holds = |item_type: &str| held.iter().any(|held| held == item_type);
    let beside = BESIDE
        .iter()
        .map(|&(item_type, dx, dy)| {
            let pos = Point3D::new(
                at.x.saturating_add(dx),
                at.y.saturating_add_signed(i16::from(dy)),
                at.z,
            );
            (item_type, pos)
        })
        .filter(|&(item_type, pos)| lying(world, facet, pos, item_type).is_none())
        .collect();
    Missing {
        chest,
        bags: BAGS.iter().filter(|bag| !holds(bag.item_type)).collect(),
        gold: !holds(loot::GOLD),
        beside,
    }
}

/// The graphic the world's item type `item_type` gives its items.
fn graphic_of(world: &EcsrWorld, item_type: &str) -> Option<u16> {
    world
        .prefab_definition(item_type)?
        .into_iter()
        .find_map(|component| match component {
            SnapshotComponent::Body(body) => Some(body.0),
            _ => None,
        })
}

impl ShardState {
    /// Puts back what the tester's box at [`crate::config::ShardConfig::tester_box`] lacks (see the
    /// module docs), every `creatures::SPAWN_PERIOD` ticks; nothing when it is `None`.
    pub(crate) async fn run_tester_box(&mut self) {
        let Some((facet, at)) = self.config.tester_box else {
            return;
        };
        if self.tick < self.next_tester_box_check {
            return;
        }
        self.next_tester_box_check = self.tick + creatures::SPAWN_PERIOD;
        let missing = missing(&self.world, facet, at);
        if missing.is_empty() {
            return;
        }
        for (item_type, pos) in missing.beside {
            self.lay(item_type, facet, pos).await;
        }
        let Some(chest) = (match missing.chest {
            Some(chest) => Some(chest),
            None => self.lay(BOX, facet, at).await,
        }) else {
            return;
        };
        if missing.gold {
            self.put_in(chest, loot::GOLD, GOLD_AMOUNT, 0).await;
        }
        // Each bag its own spot in the box, by its place in `BAGS`; the gold has spot 0.
        for (index, bag) in (1_u64..).zip(&BAGS) {
            if !missing.bags.contains(&bag) {
                continue;
            }
            let Some(serial) = self.put_in(chest, bag.item_type, 1, index).await else {
                continue;
            };
            for (index, &(item_type, amount)) in (2_u64..).zip(bag.contents) {
                self.put_in(serial, item_type, amount, index).await;
            }
        }
    }

    /// Lays a new item of `item_type` on the tile of `pos`, its Z snapped to the terrain, and
    /// shows it. `None` when the type or the tile is wanting.
    async fn lay(&mut self, item_type: &str, facet: Facet, pos: Point3D) -> Option<Serial> {
        if !self.ensure_builtin_type(item_type) {
            warn!(item_type, "tester's box: no such item type");
            return None;
        }
        let at = match self.config.terrain.as_deref() {
            Some(data) => match data.rest_z(facet, pos.x, pos.y, pos.z) {
                Ok(Some(z)) => Point3D::new(pos.x, pos.y, z),
                _ => {
                    warn!(
                        item_type,
                        x = pos.x,
                        y = pos.y,
                        "tester's box: the tile has no surface"
                    );
                    return None;
                }
            },
            None => pos,
        };
        let command = GameCommand::SpawnItem {
            item_type: item_type.to_string(),
            facet,
            at,
            amount: 1,
            hue: None,
        };
        match self.apply_command(command.clone()) {
            Ok(Some(item)) => {
                self.announce_item(item).await;
                Some(item)
            }
            Ok(None) => None,
            Err(rejection) => {
                warn!(?command, ?rejection, "tester's box: item not laid");
                None
            }
        }
    }

    /// Puts `amount` new units of `item_type` in `container` and shows them to whoever has it
    /// open: one pile when the item stacks, one item a unit when it does not. The spots in the
    /// gump hash the container and `index`. Returns the first item made.
    async fn put_in(
        &mut self,
        container: Serial,
        item_type: &str,
        amount: u16,
        index: u64,
    ) -> Option<Serial> {
        if !self.ensure_builtin_type(item_type) {
            warn!(item_type, "tester's box: no such item type");
            return None;
        }
        let graphic = graphic_of(&self.world, item_type)?;
        let gump = self
            .world
            .item_stack(container)
            .ok()
            .and_then(|stack| containers::gump_of(stack.graphic))?;
        let piles = if self.stackable(graphic) {
            vec![amount]
        } else {
            vec![1; usize::from(amount)]
        };
        let mut first = None;
        for (unit, pile) in (0_u64..).zip(piles) {
            let seed = creatures::mix(u64::from(container.raw()) ^ (index << 16) ^ unit);
            let command = GameCommand::SpawnItemIn {
                item_type: item_type.to_string(),
                container,
                at: gump.spot(seed),
                amount: pile,
                hue: None,
            };
            match self.apply_command(command.clone()) {
                Ok(Some(item)) => {
                    self.show_in_container(container, item).await;
                    first = first.or(Some(item));
                }
                Ok(None) => {}
                Err(rejection) => warn!(?command, ?rejection, "tester's box: item not put in"),
            }
        }
        first
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};

    use tokio::sync::mpsc;

    use super::*;
    use crate::{boot::build_world, config::ShardConfig, state::Persistence};

    /// The units of each item type inside `container`.
    fn units(world: &EcsrWorld, container: Serial) -> Vec<(String, u32)> {
        let mut units: Vec<(String, u32)> = Vec::new();
        for item in world.items_in_container(container).unwrap_or_default() {
            let Ok(stack) = world.item_stack(item) else {
                continue;
            };
            let item_type = stack.item_type.unwrap_or_default();
            match units.iter_mut().find(|(t, _)| *t == item_type) {
                Some((_, n)) => *n += u32::from(stack.amount),
                None => units.push((item_type, u32::from(stack.amount))),
            }
        }
        units.sort();
        units
    }

    #[test]
    fn every_type_the_box_holds_is_defined_somewhere() {
        for bag in &BAGS {
            assert!(builtin_type(bag.item_type).is_some(), "{}", bag.item_type);
            for &(item_type, amount) in bag.contents {
                assert!(amount > 0, "{item_type}");
                let defined = builtin_type(item_type)
                    .or_else(|| crate::harvest::builtin_type(item_type))
                    .or_else(|| crate::crafting::builtin_type(item_type))
                    .or_else(|| {
                        let recipes = &crate::Content::test_embedded().recipes;
                        recipes.builtin_type(item_type)
                    })
                    .or_else(|| smelting::builtin_type(item_type));
                assert!(defined.is_some(), "{item_type} in the {}", bag.name);
            }
        }
        let potion = |t: &str| builtin_type(t).expect("a potion");
        let greater = potion("GreaterCurePotion");
        assert_eq!(
            crate::food::potion_of(greater.graphic, &greater.item_type),
            Some(crate::food::Potion::Cure(2))
        );
        let heal = potion("HealPotion");
        assert_eq!(
            crate::food::potion_of(heal.graphic, &heal.item_type),
            Some(crate::food::Potion::Heal)
        );
        assert!(builtin_type("Anvil").is_some_and(|t| blacksmithy::is_anvil(t.graphic)));
        assert!(builtin_type("Forge").is_some_and(|t| smelting::is_forge(t.graphic)));
        assert!(
            containers::gump_of(BOX_GRAPHIC).is_some()
                && containers::gump_of(BAG_GRAPHIC).is_some()
        );
    }

    #[tokio::test]
    async fn the_box_comes_full_and_what_is_taken_comes_back() -> Result<(), String> {
        let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
        let (tx, _rx) = mpsc::channel(4_096);
        let config = ShardConfig {
            tester_box: Some((Facet::Felucca, TESTER_BOX_POS)),
            ..ShardConfig::default()
        };
        let mut state = ShardState::new(
            config,
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick,
            },
        );
        let corner = |state: &ShardState| missing(&state.world, Facet::Felucca, TESTER_BOX_POS);

        state.run_tester_box().await;
        let laid = corner(&state);
        assert!(laid.is_empty(), "{laid:?}");
        let chest = laid.chest.ok_or("the box lies by the birth tile")?;
        let held = units(&state.world, chest);
        assert!(held.contains(&(loot::GOLD.to_string(), u32::from(GOLD_AMOUNT))));
        for bag in &BAGS {
            let serial = state
                .world
                .items_in_container(chest)
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|&item| {
                    state
                        .world
                        .item_stack(item)
                        .is_ok_and(|s| s.item_type.as_deref() == Some(bag.item_type))
                })
                .ok_or(bag.name)?;
            let mut want: Vec<(String, u32)> = bag
                .contents
                .iter()
                .map(|&(t, n)| (t.to_string(), u32::from(n)))
                .collect();
            want.sort();
            assert_eq!(units(&state.world, serial), want, "the {}", bag.name);
        }

        let mut spots: Vec<(u16, u16)> = state
            .world
            .items_in_container(chest)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter_map(|item| state.world.contained_item(item).ok()?.pos)
            .map(|pos| (pos.x, pos.y))
            .collect();
        spots.sort_unstable();
        spots.dedup();
        assert_eq!(spots.len(), BAGS.len() + 1, "each bag and the gold apart");

        // A bag taken out comes back at the next look, not before.
        let bags_in = |state: &ShardState| {
            state
                .world
                .items_in_container(chest)
                .unwrap_or_default()
                .len()
        };
        let before = bags_in(&state);
        let tools = state
            .world
            .items_in_container(chest)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|&item| {
                state
                    .world
                    .item_stack(item)
                    .is_ok_and(|s| s.item_type.as_deref() == Some(BAGS[0].item_type))
            })
            .ok_or("the tool bag")?;
        state.world.despawn(tools).map_err(|e| e.to_string())?;
        state.run_tester_box().await;
        assert_eq!(
            corner(&state).bags,
            [&BAGS[0]],
            "not back before the next look"
        );
        state.tick += creatures::SPAWN_PERIOD;
        state.run_tester_box().await;
        assert!(corner(&state).is_empty());
        assert_eq!(bags_in(&state), before, "only the missing bag came back");

        // A box taken away comes back with everything; the forge too.
        state.world.despawn(chest).map_err(|e| e.to_string())?;
        let forge = lying(
            &state.world,
            Facet::Felucca,
            Point3D::new(TESTER_BOX_POS.x + 2, TESTER_BOX_POS.y + 1, TESTER_BOX_POS.z),
            "Forge",
        )
        .ok_or("the forge")?;
        state.world.despawn(forge).map_err(|e| e.to_string())?;
        state.tick += creatures::SPAWN_PERIOD;
        state.run_tester_box().await;
        let back = corner(&state);
        assert!(back.is_empty(), "{back:?}");
        assert_ne!(back.chest, Some(chest), "a new box");
        Ok(())
    }

    #[tokio::test]
    async fn a_shard_without_the_box_lays_nothing() -> Result<(), String> {
        let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
        let (tx, _rx) = mpsc::channel(16);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick,
            },
        );
        state.run_tester_box().await;
        assert!(
            state
                .world
                .items_in_range(Facet::Felucca, TESTER_BOX_POS, 4)
                .is_empty()
        );
        Ok(())
    }
}
