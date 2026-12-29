//! The contract of the lists of [`crate::interactions`]: asked in order, up to the first handler
//! whose act it is; the order the shard's own lists have; and a guard that `uses.rs` and
//! `doors.rs` reach the rooms' walls and stairs through them only.

use std::any::type_name;
use std::cell::RefCell;
use std::fs;
use std::path::Path;

use super::portals::{ANN, plaza};
use super::*;
use crate::interactions::{
    AheadAction, AheadActionHandler, AheadActionHandlers, UseTarget, UseTargetHandler,
    UseTargetHandlers, in_order,
};

thread_local! {
    /// Which stand-ins were asked, in order.
    static ASKED: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// A subsystem no other module knows of: notes that it was asked, and says the act is its own
/// when `OWN`.
struct StandIn<const ID: u8, const OWN: bool>;

impl<const ID: u8, const OWN: bool> UseTargetHandler for StandIn<ID, OWN> {
    async fn use_target(_: &mut ShardState, _: UseTarget) -> bool {
        ASKED.with_borrow_mut(|asked| asked.push(ID));
        OWN
    }
}

impl<const ID: u8, const OWN: bool> AheadActionHandler for StandIn<ID, OWN> {
    async fn act_ahead(_: &mut ShardState, _: AheadAction) -> bool {
        ASKED.with_borrow_mut(|asked| asked.push(ID));
        OWN
    }
}

/// Every list asks the handlers in `asked`, in that order and nobody after, and says whether the
/// act was `own` to one of them.
async fn assert_order_contract<H: UseTargetHandler + AheadActionHandler>(
    state: &mut ShardState,
    own: Serial,
    asked: &[u8],
    is_own: bool,
) {
    let click = UseTarget {
        session: ANN,
        own,
        target: own,
    };
    assert_eq!(H::use_target(state, click).await, is_own);
    assert_eq!(ASKED.take(), asked, "asked about a double click");
    let ahead = AheadAction {
        session: Some(ANN),
        actor: own,
        way: Direction::East,
    };
    assert_eq!(H::act_ahead(state, ahead).await, is_own);
    assert_eq!(ASKED.take(), asked, "asked about what lies ahead");
}

#[tokio::test]
async fn handlers_are_asked_in_order_up_to_the_first_whose_act_it_is() -> Result<(), String> {
    let (mut state, _rx, ann, _bob) = plaza().await?;
    let state = &mut state;
    type Nobody = in_order![];
    type NoneOfThem = in_order![StandIn<1, false>, StandIn<2, false>, StandIn<3, false>];
    type TheSecond = in_order![StandIn<1, false>, StandIn<2, true>, StandIn<3, true>];
    type TheOther = in_order![StandIn<3, true>, StandIn<2, true>, StandIn<1, false>];
    assert_order_contract::<Nobody>(state, ann, &[], false).await;
    assert_order_contract::<NoneOfThem>(state, ann, &[1, 2, 3], false).await;
    assert_order_contract::<TheSecond>(state, ann, &[1, 2], true).await;
    assert_order_contract::<TheOther>(state, ann, &[3], true).await;
    Ok(())
}

/// The names of the handlers in the list `H`, first to last.
pub(super) fn names<H>() -> Vec<&'static str> {
    type_name::<H>()
        .split(['(', ')', ',', ' '])
        .filter(|part| !part.is_empty())
        .map(|path| path.rsplit("::").next().unwrap_or(path))
        .collect()
}

/// A change of who goes first is a change of what a click does: it is made here too.
#[test]
fn the_shards_own_lists_keep_their_order() {
    assert_eq!(
        names::<UseTargetHandlers>(),
        [
            "RefuseFallenRider",
            "LookIntoOffer",
            "ReadFragmentStone",
            "AbsorbEssence",
            "UseCityDoor",
            "UseItem",
            "OpenContainer",
            "GetOff",
            "GetOn",
            "OpenAnimalPack",
            "UseWallPortal",
        ]
    );
    assert_eq!(
        names::<AheadActionHandlers>(),
        [
            "OpenCityDoorAhead",
            "SwingWallPortalAhead",
            "TakeStairAhead"
        ]
    );
}

/// The name of the function `line` declares, if it does.
fn declared(line: &str) -> Option<&str> {
    let (before, after) = line.split_once("fn ")?;
    let modifiers = before.split_whitespace();
    let is_head = |word: &str| word.starts_with("pub") || matches!(word, "async" | "const");
    let mut modifiers = modifiers.peekable();
    if !modifiers.all(is_head) {
        return None;
    }
    after.split(['(', '<']).next()
}

#[test]
fn uses_and_doors_name_nothing_of_structures() -> Result<(), String> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let read = |name: &str| fs::read_to_string(src.join(name)).map_err(|err| err.to_string());
    let structures = read("structures.rs")?;
    let calls: Vec<String> = structures
        .lines()
        .filter_map(declared)
        .filter(|name| !matches!(*name, "use_target" | "act_ahead"))
        .map(|name| format!(".{name}("))
        .collect();
    assert!(
        calls.iter().any(|call| call == ".toggle_wall_portal("),
        "the guard no longer reads structures.rs: {calls:?}"
    );
    let mut found = Vec::new();
    for name in ["uses.rs", "doors.rs"] {
        for (nth, line) in read(name)?.lines().enumerate() {
            let calls = calls.iter().map(String::as_str);
            for symbol in calls.chain(["structures::"]) {
                if line.contains(symbol) {
                    found.push(format!("{name}:{}: {symbol}", nth + 1));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "register a handler in interactions.rs instead of calling structures.rs:\n{}",
        found.join("\n")
    );
    Ok(())
}
