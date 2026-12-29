//! The commands on creatures and townspeople (RFC-0019, RFC-0026), and on pets, mounts and stables
//! (RFC-0032).

use super::*;

/// A creature or a person of the world comes or goes, or somebody has dealings with a pet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreatureCmd {
    /// The shard spawns a creature it plays by itself (RFC-0019). The spawn rule already chose
    /// the tile (Z included), so a replay puts it in the same place whatever terrain it has.
    SpawnCreature {
        /// Name shown when the creature is clicked.
        name: String,
        /// What the shard's rules know it by (`"goblin"`, RFC-0053). `None` for a town guard, and for creatures logged before.
        key: Option<RuleKey>,
        /// Body graphic.
        body: u16,
        /// Body hue.
        hue: u16,
        /// Facet it appears in.
        facet: Facet,
        /// Tile it appears on.
        at: Point3D,
        /// Tile it wanders around.
        home: Point3D,
        /// How far from `home` it wanders, in tiles.
        range: u8,
        /// How it reacts to a player coming near (RFC-0020).
        temper: Temper,
        /// Its hits, attributes, damage and skills from its rule (RFC-0023 §11); `None` keeps
        /// the defaults (100 hits, fists, no skills), as for creatures logged before.
        stats: Option<CreatureStats>,
    },
    /// The shard spawns a person it plays (RFC-0026): a creature that wanders around `home`
    /// like a calm one, wears `outfit`, and is invulnerable. The spawn rule already chose the
    /// tile.
    SpawnNpc {
        /// Name shown when the person is clicked, title included (`"Ada the banker"`).
        name: String,
        /// What the shard's rules know it by (`"banker"`, RFC-0053). `None` for people logged before.
        key: Option<RuleKey>,
        /// Body graphic (`0x0190` a man, `0x0191` a woman).
        body: u16,
        /// Skin hue.
        hue: u16,
        /// Facet it appears in.
        facet: Facet,
        /// Tile it appears on.
        at: Point3D,
        /// Tile it wanders around.
        home: Point3D,
        /// How far from `home` it wanders, in tiles.
        range: u8,
        /// What it wears, one item a layer.
        outfit: Vec<WornLook>,
    },
    /// A creature leaves the world for good, with everything it wears (RFC-0027): a guard
    /// dismissed after its work, so it leaves no corpse.
    DespawnCreature {
        /// The creature.
        mobile: Serial,
    },
    /// `tamer` becomes the master of `creature` (RFC-0032 §2): Animal Taming succeeded, so
    /// the creature drops its fight and follows its new master. The shard rolled the skill;
    /// the command carries the result.
    Tame {
        /// Who tamed it.
        tamer: Serial,
        /// The creature tamed.
        creature: Serial,
    },
    /// `master` gives its pet `pet` a standing order by speech (RFC-0032 §3). An `Attack`
    /// order also makes the target the pet's combatant, and `Stop` ends its fight. Refused
    /// when `pet` is not `master`'s.
    OrderPet {
        /// Who orders.
        master: Serial,
        /// The pet ordered.
        pet: Serial,
        /// The order.
        order: PetOrder,
    },
    /// `master` releases its pet `pet`, which turns wild (RFC-0032 §3). Refused when `pet` is
    /// not `master`'s.
    ReleasePet {
        /// Who releases it.
        master: Serial,
        /// The pet released.
        pet: Serial,
    },
    /// `rider` mounts its pet `mount` (RFC-0032 §4) and wears the mount item. Refused unless
    /// `mount` is a living, rideable pet of the living `rider` and neither already rides.
    Mount {
        /// Who mounts.
        rider: Serial,
        /// The pet ridden.
        mount: Serial,
    },
    /// `rider` gets off its mount, which stands on the rider's tile (RFC-0032 §4).
    Dismount {
        /// Who dismounts.
        rider: Serial,
    },
    /// `keeper`, a stablemaster, takes in the pet `pet` of `master` (RFC-0032 §5) for
    /// `cost_stones` magic stones, taken from the `paid` piles. Refused unless `pet` is a living
    /// pet of `master` that is out, unloaded and not fighting, and the piles add up to the price.
    StablePet {
        /// Whose pet it is, who pays.
        master: Serial,
        /// The pet taken in.
        pet: Serial,
        /// Who keeps it.
        keeper: Serial,
        /// Magic stones paid for it.
        cost_stones: u32,
        /// The magic stone piles it pays with and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
    /// `master` takes its pet `pet` out of the stable (RFC-0032 §5): it stands by its master and
    /// follows.
    ClaimPet {
        /// Whose pet it is.
        master: Serial,
        /// The pet taken out.
        pet: Serial,
    },
    /// `master` gives its pet `pet` a name (RFC-0032 §6). Refused unless `name` is
    /// [a pet's name](crate::is_pet_name).
    RenamePet {
        /// Whose pet it is.
        master: Serial,
        /// The pet named.
        pet: Serial,
        /// Its new name.
        name: String,
    },
}

impl CreatureCmd {
    /// The mobile that issued the command: see [`GameCommand::actor`].
    #[must_use]
    pub const fn actor(&self) -> Option<Serial> {
        match self {
            Self::SpawnCreature { .. } | Self::SpawnNpc { .. } | Self::DespawnCreature { .. } => {
                None
            }
            Self::Tame { tamer, .. } => Some(*tamer),
            Self::OrderPet { master, .. }
            | Self::ReleasePet { master, .. }
            | Self::StablePet { master, .. }
            | Self::ClaimPet { master, .. }
            | Self::RenamePet { master, .. } => Some(*master),
            Self::Mount { rider, .. } | Self::Dismount { rider } => Some(*rider),
        }
    }
}
