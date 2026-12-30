//! The contract of [`EconomyLedger`], kept by the world and by a stand-in; what the Crown's
//! collector decides, on the stand-in alone; and a guard that whoever charges a price asks the
//! port.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use uo_ecsr::EconomyCmd;

use super::portals::{plaza, run};
use super::*;
use crate::floor1::MAGIC_STONE;
use crate::ledger::{EconomyLedger, Payment, Pile, Purse};
use crate::npcs::BANK_BOX;
use crate::requests::Want;
use crate::taxes::Due;

/// What a ledger holds of `payer`.
struct Holdings {
    payer: Serial,
    creditor: Serial,
    stones: u32,
    in_pack: u32,
    in_bank: u32,
    debt: u32,
}

fn total(piles: &[Pile]) -> u32 {
    piles.iter().map(|pile| u32::from(pile.units)).sum()
}

/// `payment` is `amount` units of `piles`: none of them twice, never more than it has.
fn assert_paid_out_of(payment: &Payment, piles: &[Pile], amount: u32) {
    assert_eq!(payment.amount, amount);
    let taken = payment.paid.iter().map(|it| u32::from(it.amount));
    assert_eq!(taken.sum::<u32>(), amount);
    let from: BTreeSet<Serial> = payment.paid.iter().map(|it| it.pile).collect();
    assert_eq!(from.len(), payment.paid.len(), "a pile is taken from once");
    for it in &payment.paid {
        let pile = piles.iter().find(|pile| pile.serial == it.pile);
        assert!(it.amount > 0 && pile.is_some_and(|pile| it.amount <= pile.units));
    }
    let seen: Vec<Serial> = payment.piles.iter().map(|&(pile, _)| pile).collect();
    let paid: Vec<Serial> = payment.paid.iter().map(|it| it.pile).collect();
    assert_eq!(seen, paid, "whoever sees a pile sees it paid from");
}

/// What every [`EconomyLedger`] answers of `it`.
fn assert_ledger_contract<L: EconomyLedger>(ledger: &L, it: &Holdings) {
    let stones = ledger.stone_piles(it.payer);
    assert_eq!(total(&stones), it.stones);
    assert!(
        stones.is_sorted_by_key(|pile| pile.serial),
        "stones by serial"
    );
    for asked in [0, 1, it.stones, it.stones + 1, u32::MAX] {
        let payment = ledger.stones_for(it.payer, asked);
        assert_paid_out_of(&payment, &stones, asked.min(it.stones));
    }

    let in_pack = ledger.gold_piles(it.payer, Purse::Backpack);
    let in_bank = ledger.gold_piles(it.payer, Purse::Bank);
    assert_eq!((total(&in_pack), total(&in_bank)), (it.in_pack, it.in_bank));
    assert_eq!(ledger.balance(it.payer), it.in_bank);
    for pile in stones.iter().chain(&in_pack).chain(&in_bank) {
        assert!(pile.units > 0 && pile.container.is_some(), "{pile:?}");
    }
    for price in [0, 1, it.in_pack, it.in_pack + 1, it.in_bank, it.in_bank + 1] {
        // One purse pays it all, and the backpack goes first.
        match ledger.gold_for(it.payer, price) {
            Some((Purse::Backpack, payment)) => {
                assert!(price <= it.in_pack);
                assert_paid_out_of(&payment, &in_pack, price);
            }
            Some((Purse::Bank, payment)) => {
                assert!(price > it.in_pack && price <= it.in_bank);
                assert_paid_out_of(&payment, &in_bank, price);
            }
            None => assert!(price > it.in_pack && price > it.in_bank, "{price}"),
        }
    }

    assert_eq!(ledger.debt(it.payer, it.creditor), it.debt);
    assert_eq!(ledger.debt(it.creditor, it.payer), 0, "a debt has one side");
}

/// A ledger with one payer and one creditor, and no world.
#[derive(Default)]
struct StubLedger {
    payer: Serial,
    creditor: Serial,
    stones: Vec<Pile>,
    in_pack: Vec<Pile>,
    in_bank: Vec<Pile>,
    debt: u32,
}

impl StubLedger {
    fn of(&self, who: Serial, piles: &[Pile]) -> Vec<Pile> {
        if who == self.payer {
            piles.to_vec()
        } else {
            Vec::new()
        }
    }
}

impl EconomyLedger for StubLedger {
    fn stone_piles(&self, who: Serial) -> Vec<Pile> {
        self.of(who, &self.stones)
    }

    fn gold_piles(&self, who: Serial, purse: Purse) -> Vec<Pile> {
        let piles = match purse {
            Purse::Backpack => &self.in_pack,
            Purse::Bank => &self.in_bank,
        };
        self.of(who, piles)
    }

    fn debt(&self, debtor: Serial, creditor: Serial) -> u32 {
        if (debtor, creditor) == (self.payer, self.creditor) {
            self.debt
        } else {
            0
        }
    }

    fn balance(&self, who: Serial) -> u32 {
        total(&self.of(who, &self.in_bank))
    }
}

const PAYER: Serial = Serial::new(1);
const CROWN: Serial = Serial::new(2);

const fn pile(serial: u32, units: u16) -> Pile {
    Pile {
        serial: Serial::new(serial),
        units,
        container: Some(Serial::new(9)),
    }
}

#[test]
fn a_stand_in_keeps_the_ledger_contract() {
    let ledger = StubLedger {
        payer: PAYER,
        creditor: CROWN,
        stones: vec![pile(10, 3), pile(11, 60_000), pile(12, 60_000)],
        in_pack: vec![pile(21, 5), pile(20, 7)],
        in_bank: vec![pile(30, 100)],
        debt: 250,
    };
    let holdings = Holdings {
        payer: PAYER,
        creditor: CROWN,
        stones: 120_003,
        in_pack: 12,
        in_bank: 100,
        debt: 250,
    };
    assert_ledger_contract(&ledger, &holdings);
}

#[tokio::test]
async fn the_world_keeps_the_ledger_contract() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = plaza().await?;
    let crown = state.crown().ok_or("the Crown")?;
    let nothing = |payer| Holdings {
        payer,
        creditor: crown,
        stones: 0,
        in_pack: 0,
        in_bank: 0,
        debt: 0,
    };
    assert_ledger_contract(state.ledger(), &nothing(bob));
    assert_ledger_contract(state.ledger(), &nothing(Serial::new(0x3FFF_FFFF)));

    state.ensure_backpack(ann);
    let bank_box = GameCommand::GiveWornItem {
        mobile: ann,
        layer: Layer::Bank,
        graphic: BANK_BOX,
        hue: 0,
    };
    run(&mut state, bank_box)?;
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let bank = state.bank_box_of(ann).ok_or("a bank box")?;
    for item_type in [MAGIC_STONE, GOLD] {
        assert!(state.ensure_builtin_type(item_type), "{item_type}");
    }
    // Some of it in a bag inside.
    let bag = super::trade::put_in(&mut state, pack, "Bag", 0x0E76, 1)?;
    let mut put = |item_type: &str, container, amount| {
        let item = GameCommand::SpawnItemIn {
            item_type: item_type.to_string(),
            container,
            at: Point3D::new(60, 80, 0),
            amount,
            hue: None,
        };
        run(&mut state, item)?.ok_or_else(|| item_type.to_string())
    };
    for (item_type, container, amount) in [
        (MAGIC_STONE, pack, 40),
        (MAGIC_STONE, bag, 300),
        (GOLD, bag, 25),
        (GOLD, pack, 10),
        (GOLD, bank, 500),
        (MAGIC_STONE, bank, 7),
    ] {
        put(item_type, container, amount)?;
    }
    let tax = GameCommand::Economy(EconomyCmd::AssessAnnualTax {
        polity: crown,
        resident: ann,
        amount: 250,
    });
    run(&mut state, tax)?;
    let holdings = Holdings {
        payer: ann,
        creditor: crown,
        stones: 340,
        in_pack: 35,
        in_bank: 500,
        debt: 250,
    };
    assert_ledger_contract(state.ledger(), &holdings);
    Ok(())
}

#[test]
fn the_collector_goes_by_the_ledger_alone() {
    let due = |debt, stones: &[Pile], want| {
        let ledger = StubLedger {
            payer: PAYER,
            creditor: CROWN,
            stones: stones.to_vec(),
            debt,
            ..StubLedger::default()
        };
        Due::of(&ledger, PAYER, CROWN, want)
    };
    let carried = [pile(10, 100), pile(11, 200)];
    let paid = |asked| Payment::out_of(&carried, asked);
    assert_eq!(due(0, &carried, Want::Deal), Due::Nothing);
    assert_eq!(due(0, &carried, Want::Price), Due::Nothing);
    assert_eq!(due(250, &carried, Want::Price), Due::Told(250));
    assert_eq!(due(250, &[], Want::Deal), Due::Unpaid(250));
    assert_eq!(due(250, &carried, Want::Deal), Due::Paid(250, paid(250)));
    assert_eq!(
        due(500, &carried, Want::Deal),
        Due::Paid(500, paid(300)),
        "what it carries, short of the debt"
    );
}

#[test]
fn whoever_charges_a_price_asks_the_ledger() -> Result<(), String> {
    let forbidden = [
        "weight::stone_piles",
        "weight::gold_piles",
        "weight::gold_inside",
        ".owes(",
    ];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for entry in fs::read_dir(&src).map_err(|err| err.to_string())? {
        let path = entry.map_err(|err| err.to_string())?.path();
        let name = path.file_name().and_then(|it| it.to_str()).unwrap_or("");
        if !name.ends_with(".rs") || name == "ledger.rs" {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|err| err.to_string())?;
        for (nth, line) in text.lines().enumerate() {
            let calls = forbidden.iter().filter(|call| line.contains(**call));
            found.extend(calls.map(|call| format!("{name}:{}: {call}", nth + 1)));
        }
    }
    assert!(
        found.is_empty(),
        "ask EconomyLedger (ledger.rs) what somebody has and owes:\n{}",
        found.join("\n")
    );
    Ok(())
}
