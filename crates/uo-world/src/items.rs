//! Items lying on the ground (RFC-0021): item types the shard defines from its configuration,
//! and placement rules that keep an item of a type on a tile.
//!
//! As for creatures (RFC-0019), nothing here touches the world directly. These functions only
//! *decide*: they hand back [`GameCommand`]s (`DefineItemType`, `SpawnItem`) that the shard
//! applies through `ShardState::apply_command`, so every type and every item is in the op-log
//! and the command replay re-runs it (RFC-0008 invariant 2).

use tracing::{info, warn};
use uo_data::ClientData;
use uo_ecsr::{Body, EcsrWorld, GameCommand, Hue, Name, SnapshotComponent, Weight};
use uo_types::{Facet, Point3D};

use crate::catalog::EssenceKind;
use crate::command::{self, CommandRules};
use crate::harvest::{builtin_command, builtin_matter};
use crate::metals::Metals;
use crate::recipes::Recipes;
use crate::state::ShardState;
use crate::{creatures, tick};

/// Whether the shard defines `item_type` itself, with what an [`ItemType`] cannot carry: the
/// grade of a magic stone, the grade and colour of an essence, the matter of a metal, of a fallen
/// rock or of a wall, or what a new world already has, like an oak chest. A shard that defined it
/// from a table first would drop stones that nobody takes, drop no essence, and make gear and
/// walls that never wear; one that already has it would refuse the table for ever. What a smith
/// forges of each metal is in `recipes`; `new_world` is one that nothing was added to.
pub(crate) fn is_shards_own_type(
    new_world: &EcsrWorld,
    recipes: &Recipes,
    metals: &Metals,
    item_type: &str,
) -> bool {
    item_type == crate::floor1::MAGIC_STONE
        || item_type.starts_with("Essence_")
        || builtin_matter(recipes, metals, item_type).is_some()
        || is_born_with_the_world(new_world, item_type)
}

/// Whether `new_world` already has the prefab `name`, and it is more than an item's look.
fn is_born_with_the_world(new_world: &EcsrWorld, name: &str) -> bool {
    new_world.prefab_definition(name).is_some() && !new_world.is_item_type(name)
}

/// An item type: what every item of the type shares until it sets its own (RFC-0021).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemType {
    /// Type name, the key placements use (`"GoldCoin"`): 1 to 64 ASCII letters, digits or
    /// underscores, starting with a letter.
    pub item_type: String,
    /// Name shown when an item of the type is clicked (`"gold coin"`).
    pub name: String,
    /// Item graphic (`0x0EED` is a pile of gold coins).
    pub graphic: u16,
    /// Hue its items have unless a placement gives them their own (`0` keeps the art's colours).
    pub hue: u16,
    /// Weight of one unit, in stones.
    pub weight: u16,
}

impl ItemType {
    /// The prefab components the world keeps for this type, sorted by type name, as
    /// [`EcsrWorld::prefab_definition`] reads them back.
    fn components(&self) -> Vec<SnapshotComponent> {
        vec![
            SnapshotComponent::Body(Body(self.graphic)),
            SnapshotComponent::Hue(Hue(self.hue)),
            SnapshotComponent::Name(Name(self.name.clone())),
            SnapshotComponent::Weight(Weight(self.weight)),
        ]
    }

    /// The command that defines this type.
    pub(crate) fn define(&self) -> GameCommand {
        GameCommand::DefineItemType {
            item_type: self.item_type.clone(),
            name: self.name.clone(),
            graphic: self.graphic,
            hue: self.hue,
            weight: self.weight,
        }
    }
}

/// A placement rule: keep one item of `item_type` lying on `at`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemPlacement {
    /// Its type, an [`ItemType::item_type`].
    pub item_type: String,
    /// Facet of the tile.
    pub facet: Facet,
    /// Tile it lies on. With terrain, Z is snapped to the highest standable surface of the
    /// tile.
    pub at: Point3D,
    /// Units in the stack (at least 1).
    pub amount: u16,
    /// Hue, when it differs from its type's.
    pub hue: Option<u16>,
}

/// Most items placed in one tick: a boot with many placements is spread over the next ticks
/// instead of holding up player commands.
pub(crate) const MAX_PLACEMENTS_PER_TICK: usize = 32;

/// The [`GameCommand::DefineItemType`]s that make the world's item types match `types`: one
/// for each type the world lacks or defines differently. Types the configuration no longer
/// lists are left as they are, since items may still be instances of them.
pub(crate) fn define_commands(world: &EcsrWorld, types: &[ItemType]) -> Vec<GameCommand> {
    types
        .iter()
        .filter(|t| world.prefab_definition(&t.item_type) != Some(t.components()))
        .map(ItemType::define)
        .collect()
}

/// The commands that make the types and the essences `world` already has match what the shard
/// defines now (RFC-0055, decision 5): one for each that differs, by name. A type `world` lacks is
/// defined when something first needs it, and one that the configuration lists is the
/// configuration's ([`define_commands`]).
fn redefine_commands(
    world: &EcsrWorld,
    rules: CommandRules<'_>,
    configured: &[ItemType],
) -> Vec<GameCommand> {
    let catalog = &rules.content.catalog;
    // What each command defines is read back from a world where nothing else happened, so what is
    // compared is always what the command would leave.
    let mut fresh = EcsrWorld::new();
    let saved = world.prefab_definitions().into_iter();
    let ours = saved.filter(|it| !configured.iter().any(|t| t.item_type == it.name));
    let differing = ours.filter_map(|it| {
        let essence = catalog.essence(&it.name).map(EssenceKind::define);
        let define = essence.or_else(|| {
            builtin_command(
                catalog,
                &rules.content.recipes,
                &rules.content.metals,
                &it.name,
            )
        })?;
        command::execute(&mut fresh, rules, &define).ok()?;
        let now = fresh.prefab_definition(&it.name)?;
        (now != it.components).then_some(define)
    });
    differing.collect()
}

/// The [`GameCommand::SpawnItem`]s for every placement whose tile has no item of its type
/// lying on it, at most [`MAX_PLACEMENTS_PER_TICK`]; the flag says whether more are due. A
/// placement whose type the world does not define as an item type, or whose tile has no
/// surface, places nothing.
pub(crate) fn place_commands(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    placements: &[ItemPlacement],
) -> (Vec<GameCommand>, bool) {
    let mut commands = Vec::new();
    for placement in placements {
        if !world.is_item_type(&placement.item_type) {
            continue;
        }
        let planned = commands.iter().any(|command| {
            matches!(command, GameCommand::SpawnItem { item_type, facet, at, .. }
                if *item_type == placement.item_type
                    && *facet == placement.facet
                    && (at.x, at.y) == (placement.at.x, placement.at.y))
        });
        let taken = planned
            || world
                .items_in_range(placement.facet, placement.at, 0)
                .into_iter()
                .filter_map(|serial| world.ground_item(serial).ok())
                .any(|item| item.item_type.as_deref() == Some(placement.item_type.as_str()));
        if taken {
            continue;
        }
        let at = match terrain {
            Some(data) => match data.rest_z(
                placement.facet,
                placement.at.x,
                placement.at.y,
                placement.at.z,
            ) {
                Ok(Some(z)) => Point3D::new(placement.at.x, placement.at.y, z),
                _ => {
                    tracing::warn!(
                        item_type = %placement.item_type,
                        facet = ?placement.facet,
                        x = placement.at.x,
                        y = placement.at.y,
                        "item tile has no surface; nothing placed"
                    );
                    continue;
                }
            },
            None => placement.at,
        };
        if commands.len() == MAX_PLACEMENTS_PER_TICK {
            return (commands, true);
        }
        commands.push(GameCommand::SpawnItem {
            item_type: placement.item_type.clone(),
            facet: placement.facet,
            at,
            amount: placement.amount,
            hue: placement.hue,
        });
    }
    (commands, false)
}

impl ShardState {
    /// As the shard boots, the types and essences of a saved world become what the shard defines
    /// now, by logged commands: whatever has a type shares the new numbers, and what is a piece's
    /// own, like the points of integrity it lost, stays. A world that already matches logs nothing.
    pub(crate) fn follow_the_content(&mut self) {
        let rules = tick::rules(&self.config, self.tick);
        let commands = redefine_commands(&self.world, rules, &self.config.item_types);
        let mut followed = 0;
        for command in commands {
            match self.apply_command(command.clone()) {
                Ok(_) => followed += 1,
                Err(rejection) => warn!(?command, ?rejection, "a saved type keeps its old numbers"),
            }
        }
        if followed > 0 {
            info!(followed, "types of the saved world follow the content");
        }
    }

    /// Defines the configured item types and fills the placements whose tile lacks their item
    /// (RFC-0021), on the creature spawner's cadence (a few placements per tick while many are
    /// due). Both go through [`Self::apply_command`], so they are logged and replayed, and
    /// players in view are shown each new item.
    pub(crate) async fn run_items(&mut self) {
        let tick = self.tick;
        if (self.config.item_types.is_empty() && self.config.items.is_empty())
            || tick < self.next_item_check
        {
            return;
        }
        for command in define_commands(&self.world, &self.config.item_types) {
            if let Err(rejection) = self.apply_command(command.clone()) {
                warn!(?command, ?rejection, "item type not defined");
            }
        }
        let terrain = self.config.terrain.clone();
        let (places, more) = place_commands(&self.world, terrain.as_deref(), &self.config.items);
        self.next_item_check = if more {
            tick + 1
        } else {
            tick + creatures::SPAWN_PERIOD
        };
        for command in places {
            match self.apply_command(command.clone()) {
                Ok(Some(item)) => self.announce_item(item).await,
                Ok(None) => {}
                Err(rejection) => warn!(?command, ?rejection, "item not placed"),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn gold() -> ItemType {
        ItemType {
            item_type: "GoldCoin".to_string(),
            name: "gold coin".to_string(),
            graphic: 0x0EED,
            hue: 0,
            weight: 0,
        }
    }

    fn pile(x: u16) -> ItemPlacement {
        ItemPlacement {
            item_type: "GoldCoin".to_string(),
            facet: Facet::Felucca,
            at: Point3D::new(x, 100, 0),
            amount: 50,
            hue: None,
        }
    }

    fn apply(world: &mut EcsrWorld, commands: &[GameCommand]) {
        let rules = crate::command::CommandRules {
            terrain: None,
            spawn: (Facet::Felucca, Point3D::new(1, 1, 0)),
            tick: 0,
            content: crate::Content::test_embedded(),
        };
        for command in commands {
            crate::command::execute(world, rules, command).expect("applied");
        }
    }

    #[test]
    fn types_are_defined_once_and_redefined_when_they_change() {
        let mut world = EcsrWorld::new();
        let defines = define_commands(&world, &[gold()]);
        assert_eq!(defines.len(), 1);
        apply(&mut world, &defines);
        assert!(define_commands(&world, &[gold()]).is_empty());

        let heavier = ItemType {
            weight: 1,
            ..gold()
        };
        assert_eq!(define_commands(&world, &[heavier]).len(), 1);
    }

    #[test]
    fn a_placement_is_kept_once_per_tile() {
        let mut world = EcsrWorld::new();
        let placements = [pile(100), pile(101), pile(100)];
        let (nothing, more) = place_commands(&world, None, &placements);
        assert!(nothing.is_empty() && !more, "the type is not defined yet");

        let defines = define_commands(&world, &[gold()]);
        apply(&mut world, &defines);
        let (first, more) = place_commands(&world, None, &placements);
        assert_eq!(first.len(), 2, "two placements on one tile place one item");
        assert!(!more);
        apply(&mut world, &first);
        let (again, _) = place_commands(&world, None, &placements);
        assert!(again.is_empty(), "each tile already has its gold");
        assert_eq!(
            world
                .items_in_range(Facet::Felucca, Point3D::new(100, 100, 0), 1)
                .len(),
            2
        );
    }

    #[test]
    fn a_large_boot_is_spread_over_ticks() {
        let mut world = EcsrWorld::new();
        let defines = define_commands(&world, &[gold()]);
        apply(&mut world, &defines);
        let placements: Vec<_> = (0..40).map(|i| pile(100 + 2 * i)).collect();
        let (first, more) = place_commands(&world, None, &placements);
        assert_eq!(first.len(), MAX_PLACEMENTS_PER_TICK);
        assert!(more);
        apply(&mut world, &first);
        let (rest, more) = place_commands(&world, None, &placements);
        assert_eq!(rest.len(), 40 - MAX_PLACEMENTS_PER_TICK);
        assert!(!more);
    }
}
