//! People the shard plays (RFC-0026): townsfolk with a name, a title, clothes and a trade, who
//! stand around their post and cannot be harmed. A banker opens a player's bank box, a vendor
//! sells its wares and a healer brings ghosts back to life.
//!
//! An NPC is a creature that wanders like a calm one, spawned by [`GameCommand::SpawnNpc`]
//! with yellow notoriety. What it does for players (its [`NpcRole`]) is the shard's config, not
//! world state: the shard finds an NPC's rule by its key, facet and home tile (RFC-0053), the way
//! the creature spawner counts its creatures.

use uo_data::ClientData;
use uo_ecsr::{Creature, EcsrWorld, GameCommand, MobileSnapshot, RuleKey, WornLook};
use uo_types::{Facet, Layer, Notoriety, Point3D, Serial};

use crate::creatures::snapped;
use crate::vendors::{Purchase, Ware};

/// Writes [`NpcRole`] from one list, so that no role is missing from what reads them all.
macro_rules! npc_roles {
    ($($(#[$doc:meta])* $role:ident: $name:literal, $title:literal;)+) => {
        /// What an NPC does for the players who speak to it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum NpcRole {
            $($(#[$doc])* $role,)+
        }

        impl NpcRole {
            /// Every role, in the order a config error lists them.
            pub const ALL: &'static [Self] = &[$(Self::$role),+];

            /// The role's name in the config (`"banker"`).
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$role => $name,)+
                }
            }

            /// The title shown after an NPC's name when the config gives none (`"the banker"`).
            #[must_use]
            pub const fn title(self) -> &'static str {
                match self {
                    $(Self::$role => $title,)+
                }
            }
        }
    };
}

npc_roles! {
    /// Opens a player's bank box when it hears "bank", and tells the gold in it on "balance".
    Banker: "banker", "the banker";
    /// Sells its wares (RFC-0026 §4) when it hears "buy", and buys what it lists (§6) on
    /// "sell".
    Vendor: "vendor", "the vendor";
    /// Resurrects a ghost that walks within 4 tiles of it (RFC-0026 §5).
    Healer: "healer", "the healer";
    /// Lets an explorer who says "rest" and stays by it get a knockout charge back for free
    /// (RFC-0033 §6.2).
    Innkeeper: "innkeeper", "the innkeeper";
    /// Gives an explorer who says "recover" a knockout charge back for the temple's fee in
    /// magic stones (RFC-0033 §6.2), and takes an essence out of one who says "remove"
    /// (RFC-0043 §1).
    Priest: "priest", "the priest";
    /// Tells an explorer who says "tax" what it owes the Crown, and takes it in magic stones
    /// on "pay tax" (RFC-0033 §9).
    TaxCollector: "tax collector", "the Crown's collector";
    /// Converts `MagicStone` stacks into gold coins when it hears "exchange" (RFC-0033 §3.1,
    /// §7 front 6).
    ExchangeBroker: "exchange", "the exchange broker";
    /// Receives verified physical crime evidence in Rafdonia (RFC-0027, RFC-0033 Invariant 5).
    GuildOfficer: "guild_officer", "the guild officer";
    /// Mends worn metal gear for magic stones when it hears "repair" (RFC-0043 §4).
    Blacksmith: "blacksmith", "the blacksmith";
    /// Keeps a player's pets for magic stones when it hears "stable", and gives them back on
    /// "claim" (RFC-0032 §5).
    Stablemaster: "stablemaster", "the stablemaster";
}

impl NpcRole {
    /// The role named `name` in the config.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|role| role.as_str() == name)
    }
}

/// A person the shard keeps at its post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcSpawn {
    /// Name, title included (`"Ada the banker"`). Text only: no rule reads it.
    pub name: String,
    /// What the shard knows whoever keeps this post by (RFC-0053). Two posts may share one, unless
    /// they share their tile too.
    pub key: RuleKey,
    /// What it does for players; `None` for a townsperson who only stands around.
    pub role: Option<NpcRole>,
    /// Body graphic (`0x0190` a man, `0x0191` a woman).
    pub body: u16,
    /// Skin hue.
    pub hue: u16,
    /// Facet of its post.
    pub facet: Facet,
    /// Its post, the tile it wanders around. With terrain, Z is snapped to the tile.
    pub home: Point3D,
    /// How far from its post it wanders, in tiles.
    pub range: u8,
    /// What it wears, one item a layer.
    pub outfit: Vec<WornLook>,
    /// What it sells, for a vendor (at most [`MAX_WARES`](crate::vendors::MAX_WARES)).
    pub sells: Vec<Ware>,
    /// What it buys from players, for a vendor (at most [`MAX_WARES`](crate::vendors::MAX_WARES)).
    pub buys: Vec<Purchase>,
}

/// How far a player may be from a banker to be heard, and to keep the bank box open (ModernUO
/// `Banker.OnSpeech`, 12 tiles).
pub(crate) const BANKER_RANGE: u16 = 12;

/// How near a ghost walks to a healer to be resurrected (ModernUO `BaseHealer.OnMovement`, 4
/// tiles).
pub(crate) const HEALER_RANGE: u16 = 4;

/// What a healer says as it resurrects a ghost (ModernUO `BaseHealer`).
pub(crate) const HEALER_LINE: &str =
    "Thou art dead, but 'tis within my power to resurrect thee. Live!";

/// The graphic of a bank box (ModernUO `BankBox`, `0x09AB`): it opens the gump `0x4A`.
pub(crate) const BANK_BOX: u16 = 0x09AB;

/// The clothes a person wears when its config lists none: hair, a fancy shirt, long pants (a
/// skirt for a woman) and shoes, as ModernUO dresses a vendor.
#[must_use]
pub fn default_outfit(body: u16) -> Vec<WornLook> {
    let female = matches!(body, 0x0191 | 0x025E | 0x029B);
    let worn = |layer, graphic, hue| WornLook {
        layer,
        graphic,
        hue,
    };
    vec![
        worn(Layer::Hair, if female { 0x203C } else { 0x203B }, 0x044E),
        worn(Layer::Shirt, 0x1EFD, 0x0035),
        if female {
            worn(Layer::OuterLegs, 0x1516, 0x01BB)
        } else {
            worn(Layer::Pants, 0x1539, 0x01BB)
        },
        worn(Layer::Shoes, 0x170F, 0),
    ]
}

/// The [`GameCommand::SpawnNpc`]s that bring back every person missing from its post: one
/// whose key, facet and home tile no living NPC has. A post with no place to stand spawns
/// nobody.
pub(crate) fn spawn_commands(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    npcs: &[NpcSpawn],
) -> Vec<GameCommand> {
    npcs.iter()
        .filter(|npc| at_post(world, npc).is_none())
        .filter(|npc| {
            terrain.is_none_or(|data| {
                matches!(data.top_z(npc.facet, npc.home.x, npc.home.y), Ok(Some(_)))
            })
        })
        .map(|npc| {
            let home = snapped(terrain, npc.facet, npc.home);
            GameCommand::SpawnNpc {
                name: npc.name.clone(),
                key: Some(npc.key.clone()),
                body: npc.body,
                hue: npc.hue,
                facet: npc.facet,
                at: home,
                home,
                range: npc.range,
                outfit: npc.outfit.clone(),
            }
        })
        .collect()
}

impl NpcSpawn {
    /// Whether `mobile`, a `creature`, is a person of the shard with this post.
    pub(crate) fn is_the_post_of(&self, creature: &Creature, mobile: &MobileSnapshot) -> bool {
        mobile.notoriety == Notoriety::Invulnerable
            && (creature.home.x, creature.home.y) == (self.home.x, self.home.y)
            && mobile.facet == self.facet
    }

    /// Whether `mobile`, a `creature`, is the one who keeps this post, whatever it is called.
    fn is_kept_by(&self, creature: &Creature, mobile: &MobileSnapshot) -> bool {
        self.is_the_post_of(creature, mobile) && mobile.rule_key.as_ref() == Some(&self.key)
    }
}

/// The living NPC that keeps `npc`'s post, if any.
fn at_post(world: &EcsrWorld, npc: &NpcSpawn) -> Option<Serial> {
    let mut creatures = world.creatures().into_iter();
    let keeper = creatures.find(|(serial, creature)| {
        // Most creatures have their home elsewhere, and a look at each of them costs more.
        (creature.home.x, creature.home.y) == (npc.home.x, npc.home.y)
            && world
                .mobile_snapshot(*serial)
                .is_ok_and(|mobile| npc.is_kept_by(creature, &mobile))
    });
    keeper.map(|(serial, _)| serial)
}

/// The rule of `mobile` among `npcs`, when it is an NPC at one of their posts.
pub(crate) fn rule_of<'a>(
    world: &EcsrWorld,
    npcs: &'a [NpcSpawn],
    mobile: Serial,
) -> Option<&'a NpcSpawn> {
    index_of(world, npcs, mobile).map(|index| &npcs[index])
}

/// Everyone who keeps one of the posts of `npcs` and where its rule stands there, by serial.
pub(crate) fn at_their_posts(world: &EcsrWorld, npcs: &[NpcSpawn]) -> Vec<(Serial, usize)> {
    let mut kept = world.creatures();
    // Most creatures have their home elsewhere, and a look at each of them costs more.
    kept.retain(|(_, creature)| {
        let home = (creature.home.x, creature.home.y);
        npcs.iter().any(|npc| (npc.home.x, npc.home.y) == home)
    });
    kept.into_iter()
        .filter_map(|(serial, _)| Some((serial, index_of(world, npcs, serial)?)))
        .collect()
}

/// Where the rule of `mobile` stands in `npcs`, when it is an NPC at one of their posts.
pub(crate) fn index_of(world: &EcsrWorld, npcs: &[NpcSpawn], mobile: Serial) -> Option<usize> {
    let creature = world.creature(mobile)?;
    let snapshot = world.mobile_snapshot(mobile).ok()?;
    npcs.iter()
        .position(|npc| npc.is_kept_by(&creature, &snapshot))
}

/// The NPCs with `role` within `range` tiles of `pos`, nearest first.
pub(crate) fn near(
    world: &EcsrWorld,
    npcs: &[NpcSpawn],
    role: NpcRole,
    facet: Facet,
    pos: Point3D,
    range: u16,
) -> Vec<Serial> {
    let mut found: Vec<(u16, Serial)> = world
        .mobiles_in_range(facet, pos, range)
        .into_iter()
        .filter(|&mobile| rule_of(world, npcs, mobile).is_some_and(|npc| npc.role == Some(role)))
        .filter_map(|mobile| {
            let at = world.mobile_snapshot(mobile).ok()?.pos;
            Some((at.chebyshev_distance(pos), mobile))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, mobile)| mobile).collect()
}

/// Whether `text` says `word` as a word of its own, in any case ("Bank!" says "bank").
pub(crate) fn says(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|said| said.eq_ignore_ascii_case(word))
}

/// Whether `text` asks something, or says not to, instead of ordering it ("Do I have to pay the
/// tax", "exchange?", "Sir, how much to recover"):
/// who takes stones for a service tells its price then, and takes nothing.
pub(crate) fn asks(text: &str) -> bool {
    // "don" is what is left of "don't".
    const OPENINGS: [&str; 22] = [
        "am", "are", "can", "could", "did", "do", "does", "don", "have", "is", "may", "must",
        "shall", "should", "what", "when", "where", "which", "who", "why", "will", "would",
    ];
    let first = text
        .split(|c: char| !c.is_alphanumeric())
        .find(|w| !w.is_empty());
    text.contains('?')
        || says(text, "how")
        || first.is_some_and(|word| OPENINGS.iter().any(|o| word.eq_ignore_ascii_case(o)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_no_order() {
        for asked in [
            "Do I have to pay the tax",
            "exchange?",
            "  What do I offer",
            "Sir, how much to recover",
            "Don't I have to pay the tax",
            "Have I got to pay the tax",
        ] {
            assert!(asks(asked), "{asked}");
        }
        for said in [
            "pay tax",
            "I'll pay my tax",
            "exchange",
            "I do offer",
            "domino",
            "",
        ] {
            assert!(!asks(said), "{said}");
        }
    }

    #[test]
    fn a_role_is_read_back_from_its_name() {
        for &role in NpcRole::ALL {
            assert_eq!(NpcRole::parse(role.as_str()), Some(role));
        }
    }

    #[test]
    fn keywords_are_whole_words_in_any_case() {
        assert!(says("Bank!", "bank"));
        assert!(says("I want my BANK please", "bank"));
        assert!(!says("banker", "bank"));
        assert!(!says("", "bank"));
    }

    #[test]
    fn default_outfits_wear_one_item_a_layer() {
        for body in [0x0190, 0x0191] {
            let outfit = default_outfit(body);
            let mut layers: Vec<_> = outfit.iter().map(|w| w.layer.to_wire()).collect();
            layers.sort_unstable();
            layers.dedup();
            assert_eq!(layers.len(), outfit.len());
        }
    }
}
