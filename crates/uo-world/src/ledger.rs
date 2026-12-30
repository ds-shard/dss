//! Domain port for what somebody has to pay with and what it owes: the gold and the magic stones
//! it carries or banked, and its debts.
//!
//! Whoever charges a price (`vendors`, `taxes`, `repairs`, `stables`, `inn_temple`, `rift`,
//! `exchange`) asks [`EconomyLedger`] which units to take, instead of looking through backpacks
//! and bank boxes. It only reads: what is paid leaves the world by the command that charges it,
//! which names the units ([`Payment::paid`]) and so replays the same.

use uo_ecsr::{EcsrWorld, UnitsTaken};
use uo_types::{Layer, Serial};

use crate::state::ShardState;
use crate::weight;

/// A pile of coins or magic stones that may be paid with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pile {
    pub(crate) serial: Serial,
    /// How many there are: one at least.
    pub(crate) units: u16,
    /// What it lies in.
    pub(crate) container: Option<Serial>,
}

/// Where somebody keeps gold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purse {
    Backpack,
    Bank,
}

/// Units picked to pay with, from as many piles as it takes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Payment {
    /// The units taken from each pile, for the command that pays.
    pub(crate) paid: Vec<UnitsTaken>,
    /// How many units that is.
    pub(crate) amount: u32,
    /// Each pile taken from and the container it lies in, for those who see it.
    pub(crate) piles: Vec<(Serial, Serial)>,
}

impl Payment {
    /// `asked` units out of `piles`, first come first taken, or all of them when there are fewer.
    pub(crate) fn out_of(piles: &[Pile], asked: u32) -> Self {
        let mut payment = Self::default();
        for pile in piles {
            let left = asked - payment.amount;
            if left == 0 {
                break;
            }
            let amount = u16::try_from(left).map_or(pile.units, |left| left.min(pile.units));
            payment.paid.push(UnitsTaken {
                pile: pile.serial,
                amount,
            });
            payment.amount += u32::from(amount);
            payment
                .piles
                .extend(pile.container.map(|container| (pile.serial, container)));
        }
        payment
    }
}

/// Narrow read-only contract of what people have and owe, shared by whoever charges them.
pub(crate) trait EconomyLedger {
    /// The piles of magic stones in `who`'s backpack, however deep, by serial (RFC-0033 §3.1).
    fn stone_piles(&self, who: Serial) -> Vec<Pile>;

    /// The piles of gold in the `purse` of `who`, however deep, in the order they are paid from.
    fn gold_piles(&self, who: Serial, purse: Purse) -> Vec<Pile>;

    /// What `debtor` owes `creditor`; 0 when it owes nothing or one of them is nobody.
    fn debt(&self, debtor: Serial, creditor: Serial) -> u32;

    /// The gold in the bank box of `who`, all told.
    fn balance(&self, who: Serial) -> u32;

    /// `asked` of the magic stones `payer` carries, or all of them when it carries fewer.
    fn stones_for(&self, payer: Serial, asked: u32) -> Payment {
        Payment::out_of(&self.stone_piles(payer), asked)
    }

    /// `price` in gold out of one purse of `payer`: its backpack, or its bank box when it carries
    /// too little. `None` when neither holds it all.
    fn gold_for(&self, payer: Serial, price: u32) -> Option<(Purse, Payment)> {
        [Purse::Backpack, Purse::Bank]
            .into_iter()
            .find_map(|purse| {
                let payment = Payment::out_of(&self.gold_piles(payer, purse), price);
                (payment.amount == price).then_some((purse, payment))
            })
    }
}

/// What `who` wears on `layer`.
fn worn_on(world: &EcsrWorld, who: Serial, layer: Layer) -> Option<Serial> {
    let worn = world.equipped_items(who).ok()?;
    worn.into_iter()
        .find_map(|(item, on)| (on == layer).then_some(item))
}

/// `piles` as `world` holds them.
fn lying(world: &EcsrWorld, piles: Vec<(Serial, u16)>) -> Vec<Pile> {
    let lying = piles.into_iter().map(|(serial, units)| Pile {
        serial,
        units,
        container: world.contained_item(serial).ok().map(|it| it.container),
    });
    lying.collect()
}

impl EconomyLedger for EcsrWorld {
    fn stone_piles(&self, who: Serial) -> Vec<Pile> {
        worn_on(self, who, Layer::Backpack)
            .map(|pack| lying(self, weight::stone_piles(self, pack)))
            .unwrap_or_default()
    }

    fn gold_piles(&self, who: Serial, purse: Purse) -> Vec<Pile> {
        let layer = match purse {
            Purse::Backpack => Layer::Backpack,
            Purse::Bank => Layer::Bank,
        };
        worn_on(self, who, layer)
            .map(|container| lying(self, weight::gold_piles(self, container)))
            .unwrap_or_default()
    }

    fn debt(&self, debtor: Serial, creditor: Serial) -> u32 {
        self.owes(debtor, creditor).ok().flatten().unwrap_or(0)
    }

    fn balance(&self, who: Serial) -> u32 {
        worn_on(self, who, Layer::Bank).map_or(0, |bank| weight::gold_inside(self, bank))
    }
}

impl ShardState {
    /// Returns the shard's read-only port to what people have and owe.
    pub(crate) fn ledger(&self) -> &impl EconomyLedger {
        &self.world
    }
}
