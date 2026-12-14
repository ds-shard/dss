//! Commands: the world-changing intents the shard loop applies at tick boundaries (RFC-0008).
//!
//! A [`GameCommand`] is what a player (or, later, the system) asked the world to do. The shard
//! loop (`uo-world`) turns client packets into commands, applies them in arrival order and logs
//! each one with its outcome, so the op-log can answer why a [`Fact`](crate::Fact) happened.
//! Facts are the source of truth for state; commands are the source of truth for causality.
//!
//! Commands address mobiles by [`Serial`] and never carry a Flecs `Entity` id or a network
//! session. Connection plumbing (ping, seed, auth relay) is not a command.

use uo_types::{Direction, Facet, Layer, Point3D, Serial, SkillLock};

use crate::components::{Stats, Temper};

/// Where a held item is dropped by [`GameCommand::DropItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// On the ground at `pos` in `facet`.
    Ground {
        /// Facet of the tile.
        facet: Facet,
        /// Ground coordinates.
        pos: Point3D,
    },
    /// Inside `container`.
    Container {
        /// Target container serial.
        container: Serial,
    },
}

/// Where a newly created physical claim document is placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentPlacement {
    /// On the ground at `pos` in `facet`.
    Ground {
        /// Facet of the tile.
        facet: Facet,
        /// Ground coordinates.
        pos: Point3D,
    },
    /// Inside `container` (for example, a strongbox, desk, or backpack).
    Container {
        /// Target container serial.
        container: Serial,
    },
    /// Equipped by `mobile` on `layer`.
    Equipped {
        /// Wearing mobile serial.
        mobile: Serial,
        /// Equipment layer.
        layer: Layer,
    },
}

/// What a new character looks like, as the shard settled it from the creation screen. Logged
/// with its command, so a replay builds the same character whatever the shard's rules are by
/// then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterLook {
    /// Body graphic (sex and race).
    pub body: u16,
    /// Skin hue.
    pub hue: u16,
    /// Strength, dexterity and intelligence.
    pub stats: Stats,
    /// Items the character starts wearing (hair, beard, clothes).
    pub worn: Vec<WornLook>,
    /// Starting skills as `(zero-based skill id, base in tenths)`; every other skill starts at
    /// `0.0` (RFC-0015).
    pub skills: Vec<(u8, u16)>,
}

/// One item a new character starts wearing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WornLook {
    /// Where it is worn.
    pub layer: Layer,
    /// Item graphic.
    pub graphic: u16,
    /// Item hue.
    pub hue: u16,
}

/// A world-changing intent, applied at a tick boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameCommand {
    /// A character enters the world as a new player mobile at the shard's spawn point.
    EnterWorld {
        /// Character name shown to other players.
        name: String,
    },
    /// A player mobile leaves the world and is despawned.
    LeaveWorld {
        /// The mobile that leaves.
        mobile: Serial,
    },
    /// A mobile turns to `direction`, or steps that way if it already faces it.
    Move {
        /// The mobile that moves.
        mobile: Serial,
        /// Requested facing or step direction.
        direction: Direction,
        /// Whether the client asked to run.
        running: bool,
    },
    /// An account creates a player character, offline at the shard's spawn point.
    CreateCharacter {
        /// The account that owns it.
        account: u64,
        /// Character slot on that account.
        slot: u8,
        /// Character name shown to other players.
        name: String,
        /// How it looks; `None` keeps the `"Human"` prefab's defaults and wears nothing.
        look: Option<CharacterLook>,
    },
    /// An account deletes one of its characters, offline, with everything it wears.
    DeleteCharacter {
        /// The character.
        mobile: Serial,
    },
    /// A player character comes into the world, where it was when it logged out.
    LogIn {
        /// The character.
        mobile: Serial,
    },
    /// A player character leaves the world and stays saved, offline, where it stood.
    LogOut {
        /// The character.
        mobile: Serial,
    },
    /// A mobile sets which way one of its skills may move (RFC-0015).
    SetSkillLock {
        /// The mobile.
        mobile: Serial,
        /// Zero-based skill id.
        skill: u8,
        /// The new lock.
        lock: SkillLock,
    },
    /// The shard spawns a creature it plays by itself (RFC-0019). The spawn rule already chose
    /// the tile (Z included), so a replay puts it in the same place whatever terrain it has.
    SpawnCreature {
        /// Name shown when the creature is clicked.
        name: String,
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
    },
    /// The shard defines an item type, or redefines it, from its configuration (RFC-0021).
    /// Every item of the type shares its name, graphic, hue and weight.
    DefineItemType {
        /// Type name, the prefab's name (letters, digits and underscores).
        item_type: String,
        /// Name shown when an item of the type is clicked.
        name: String,
        /// Item graphic.
        graphic: u16,
        /// Hue its items have unless they set their own.
        hue: u16,
        /// Weight of one unit, in stones.
        weight: u16,
    },
    /// The shard places an item of a defined type on the ground (RFC-0021). The placement rule
    /// already chose the tile (Z included), so a replay puts it in the same place.
    SpawnItem {
        /// Its type.
        item_type: String,
        /// Facet it lies in.
        facet: Facet,
        /// Tile it lies on.
        at: Point3D,
        /// Units in the stack (at least 1).
        amount: u16,
        /// Hue, when it differs from its type's.
        hue: Option<u16>,
    },
    /// A mobile enters or leaves war mode.
    SetWarMode {
        /// The mobile whose war mode changes.
        mobile: Serial,
        /// The requested war mode.
        war_mode: bool,
    },
    /// A mobile lifts an item onto its cursor (`0x07`).
    LiftItem {
        /// Mobile doing the lift.
        mobile: Serial,
        /// Item being lifted.
        item: Serial,
    },
    /// A mobile drops its currently held item on the ground or into a container (`0x08`).
    DropItem {
        /// Mobile doing the drop.
        mobile: Serial,
        /// Item currently held on cursor.
        item: Serial,
        /// Destination ground tile or container.
        target: DropTarget,
    },
    /// A mobile equips an item onto `wearer` at `layer`.
    EquipItem {
        /// Mobile performing the action.
        mobile: Serial,
        /// Item to equip.
        item: Serial,
        /// Mobile wearing the item.
        wearer: Serial,
        /// Target equipment layer.
        layer: Layer,
    },
    /// An authority issues a physical written claim document, unsealed until [`Self::SealDocument`].
    IssueDocument {
        /// Authority entity issuing the document.
        issuer: Serial,
        /// Optional item-type prefab (e.g. `"deed"`, `"contract"`, `"charter"`).
        prefab: Option<String>,
        /// Display name of the document item.
        name: String,
        /// Entity bearing the obligation, property title, or office.
        subject: Serial,
        /// Entity receiving the benefit of the claim.
        beneficiary: Serial,
        /// Face value of the claim (0 for non-monetary titles/writs).
        obligation_amount: u32,
        /// Human-readable claim label.
        claim_label: String,
        /// Physical placement of the newly issued document.
        placement: DocumentPlacement,
    },
    /// An authority strikes an authentic [`AuthoritySeal`](crate::AuthoritySeal) onto a document.
    SealDocument {
        /// Authority entity striking the seal.
        issuer: Serial,
        /// Document item receiving the seal.
        document: Serial,
    },
    /// A forger fabricates a counterfeit physical claim document with a forged seal.
    ForgeDocument {
        /// Entity forging the document.
        forger: Serial,
        /// Authority entity the counterfeit seal purports to come from.
        purported_issuer: Serial,
        /// Optional item-type prefab (e.g. `"deed"`, `"contract"`, `"charter"`).
        prefab: Option<String>,
        /// Display name of the forged document item.
        name: String,
        /// Entity bearing the purported obligation or title.
        subject: Serial,
        /// Entity receiving the purported benefit.
        beneficiary: Serial,
        /// Purported face value.
        obligation_amount: u32,
        /// Human-readable claim label.
        claim_label: String,
        /// Counterfeit craftsmanship quality (`0..=1000`).
        forged_quality: u16,
        /// Physical placement of the forged document.
        placement: DocumentPlacement,
    },
    /// An actor breaks the wax/authority seal on a physical document.
    BreakSeal {
        /// Entity breaking the seal.
        actor: Serial,
        /// Document whose seal is broken.
        document: Serial,
    },
    /// An actor destroys a physical document item, despawning it and severing `BackedBy` links.
    DestroyDocument {
        /// Entity destroying the document.
        actor: Serial,
        /// Document item to destroy.
        document: Serial,
    },
    /// A verifier audits a physical document against `scrutiny_skill` (causal op-log record).
    VerifyClaim {
        /// Verifying entity (e.g. bailiff).
        verifier: Serial,
        /// Document item being inspected.
        document: Serial,
        /// Inspector's scrutiny skill (`0..=1000`).
        scrutiny_skill: u16,
    },
}

impl GameCommand {
    /// The mobile that issued the command, or `None` when it has none yet
    /// ([`GameCommand::EnterWorld`], [`GameCommand::CreateCharacter`] and
    /// [`GameCommand::SpawnCreature`] create their mobile; the shard defines and places items
    /// by itself).
    #[must_use]
    pub const fn actor(&self) -> Option<Serial> {
        match self {
            Self::EnterWorld { .. }
            | Self::CreateCharacter { .. }
            | Self::SpawnCreature { .. }
            | Self::DefineItemType { .. }
            | Self::SpawnItem { .. } => None,
            Self::LeaveWorld { mobile }
            | Self::DeleteCharacter { mobile }
            | Self::LogIn { mobile }
            | Self::LogOut { mobile }
            | Self::Move { mobile, .. }
            | Self::SetSkillLock { mobile, .. }
            | Self::SetWarMode { mobile, .. }
            | Self::LiftItem { mobile, .. }
            | Self::DropItem { mobile, .. }
            | Self::EquipItem { mobile, .. } => Some(*mobile),
            Self::IssueDocument { issuer, .. } | Self::SealDocument { issuer, .. } => Some(*issuer),
            Self::ForgeDocument { forger, .. } => Some(*forger),
            Self::BreakSeal { actor, .. } | Self::DestroyDocument { actor, .. } => Some(*actor),
            Self::VerifyClaim { verifier, .. } => Some(*verifier),
        }
    }
}

/// Why the world refused a [`GameCommand`]. A refused command changes nothing, but is still
/// logged: a rejection is causality too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CommandRejection {
    /// Terrain blocks the step.
    Blocked,
    /// The world rejected the change (for example, the mobile is not in the world).
    Failed,
}

impl CommandRejection {
    /// Every rejection, in declaration order.
    pub const ALL: [Self; 2] = [Self::Blocked, Self::Failed];

    /// Stable storage code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::Failed => "failed",
        }
    }

    /// Parses a code written by [`CommandRejection::as_str`].
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actor_is_the_mobile_that_acts() {
        let mobile = Serial::new(7);
        assert_eq!(
            GameCommand::EnterWorld {
                name: "Ann".to_string()
            }
            .actor(),
            None
        );
        assert_eq!(
            GameCommand::SpawnCreature {
                name: "a rabbit".to_string(),
                body: 0x00CD,
                hue: 0,
                facet: Facet::Felucca,
                at: Point3D::new(1, 2, 0),
                home: Point3D::new(1, 2, 0),
                range: 4,
                temper: Temper::Timid,
            }
            .actor(),
            None
        );
        assert_eq!(GameCommand::LeaveWorld { mobile }.actor(), Some(mobile));
        assert_eq!(
            GameCommand::DeleteCharacter { mobile }.actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::Move {
                mobile,
                direction: Direction::East,
                running: true
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::SetWarMode {
                mobile,
                war_mode: true
            }
            .actor(),
            Some(mobile)
        );
    }

    #[test]
    fn rejection_codes_round_trip() {
        for rejection in CommandRejection::ALL {
            assert_eq!(CommandRejection::parse(rejection.as_str()), Some(rejection));
        }
        assert_eq!(CommandRejection::parse("ok"), None);
    }
}
