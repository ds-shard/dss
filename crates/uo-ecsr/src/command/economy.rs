//! The commands of the economy: vendors (RFC-0026), gathering and crafts (RFC-0028), trade between
//! players (RFC-0030), taxes and repairs (RFC-0033).

use super::*;

/// Goods, work and money changing hands: every one of them all or nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EconomyCmd {
    /// A player buys from a vendor (RFC-0026 §4): the units in `paid` leave its gold piles and
    /// the stacks in `wares` go into `into`, its backpack, all or nothing. The shard already
    /// priced the order, chose the piles and the spots, so a replay neither prices nor looks.
    Buy {
        /// The player.
        buyer: Serial,
        /// The vendor it buys from.
        vendor: Serial,
        /// Gold it pays, pile by pile.
        paid: Vec<UnitsTaken>,
        /// The container the wares go into.
        into: Serial,
        /// What it gets.
        wares: Vec<NewStack>,
    },
    /// A player sells to a vendor (RFC-0026 §6): the units in `sold` leave its stacks and the
    /// gold in `paid` goes into `into`, its backpack, all or nothing. The shard already chose
    /// what the vendor takes, priced it and picked the spots.
    Sell {
        /// The player.
        seller: Serial,
        /// The vendor it sells to.
        vendor: Serial,
        /// What it sells, stack by stack.
        sold: Vec<UnitsTaken>,
        /// The container the gold goes into.
        into: Serial,
        /// The gold it gets.
        paid: Vec<NewStack>,
    },
    /// Two players complete a secure trade (RFC-0030 §1): each side's items go into the other
    /// side's backpack, all or nothing. The offers lived in the shard's sessions; only the
    /// exchange both accepted is a world change.
    Trade {
        /// The player who opened the trade.
        first: TradeSide,
        /// Its partner.
        second: TradeSide,
    },
    /// A player crafts (RFC-0028 §3): `used` units leave its piles, and on a success `made`
    /// is a new item in a container it carries. On a failure `made` is `None` and `used` is
    /// what it lost. The shard rolled the craft and picked the piles and the spot.
    Craft {
        /// The crafter.
        mobile: Serial,
        /// Resources it uses up, pile by pile.
        used: Vec<UnitsTaken>,
        /// What it makes, if the craft succeeded.
        made: Option<ItemMade>,
    },
    /// A player gathers a resource into its backpack (RFC-0028 §2): ore it mined or logs it
    /// chopped. The shard already checked the tile, the bank and the skill, and picked the
    /// stack the units join (or the spot of a new one), so a replay neither looks nor rolls.
    Gather {
        /// The player.
        mobile: Serial,
        /// The resource's item type.
        item_type: String,
        /// Units gathered (at least 1).
        amount: u16,
        /// The container they go into, its backpack.
        into: Serial,
        /// The stack they join, if any.
        joins: Option<Serial>,
        /// Where a new stack lies in the container's gump, in gump pixels.
        at: Point3D,
    },
    /// The polity `polity` assesses the explorer `resident` its annual tax of `amount` magic
    /// stones, added to what it owes (RFC-0033 §9). The shard counts the residence years.
    /// Refused when `polity` is no polity, `resident` no explorer, or `amount` is 0.
    AssessAnnualTax {
        /// The collective that taxes.
        polity: Serial,
        /// The explorer taxed.
        resident: Serial,
        /// Magic stones added to the debt.
        amount: u32,
    },
    /// `resident` pays `amount` of its tax to `polity` with the magic stone units `paid`
    /// (RFC-0033 §9). Refused when it owes less, or `paid` is not exactly `amount` stones it
    /// carries.
    PayTax {
        /// The payer.
        resident: Serial,
        /// The collective paid.
        polity: Serial,
        /// Magic stones paid.
        amount: u32,
        /// The magic stone piles it pays with and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
    /// A blacksmith mends the metal `item` that `mobile` wears or carries (RFC-0043 §4): all its
    /// integrity comes back for `cost_stones` magic stones, taken from the `paid` piles. Refused
    /// when `mobile` cannot act or does not carry it, it is not metal or has lost nothing, or
    /// the price is not [`repair_fee`] of what it lost or the piles do not add up to it.
    ///
    /// [`repair_fee`]: crate::components::repair_fee
    RepairGear {
        /// Whose gear it is, who pays.
        mobile: Serial,
        /// The gear.
        item: Serial,
        /// Magic stones paid for it.
        cost_stones: u32,
        /// The magic stone piles it pays with and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
}

impl EconomyCmd {
    /// The mobile that issued the command: see [`GameCommand::actor`].
    #[must_use]
    pub const fn actor(&self) -> Option<Serial> {
        match self {
            Self::AssessAnnualTax { .. } => None,
            Self::PayTax { resident, .. } => Some(*resident),
            Self::RepairGear { mobile, .. }
            | Self::Buy { buyer: mobile, .. }
            | Self::Gather { mobile, .. }
            | Self::Craft { mobile, .. }
            | Self::Sell { seller: mobile, .. }
            | Self::Trade {
                first: TradeSide { mobile, .. },
                ..
            } => Some(*mobile),
        }
    }
}
