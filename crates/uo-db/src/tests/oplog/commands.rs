//! Op-log command cases, one file per domain. A case is a command record, the op code it is
//! logged under and the JSON its payload must keep, so a log written today still reads back after
//! any change. A new command adds its cases to its domain's file; a new domain adds one `mod`
//! line and one `cases()` call here.

mod body;
mod body_scale;
mod chemistry;
mod core;
mod crafting;
mod essences;
mod explorers;
mod labyrinth;
mod litter;
mod minds;
mod mirror;
mod pets;
mod physical_verbs;
mod poison;
mod rule_keys;
mod skills;
mod social;
mod structures;
mod tales;
mod trade;
mod travel;
mod vendors;

use std::collections::BTreeSet;

use uo_ecsr::{CommandRejection, GameCommand};

use crate::CommandRecord;
use crate::oplog::{
    CombatKind, CommandKind, CreatureKind, EconomyKind, LabyrinthKind, LitterKind, StructureKind,
};

/// A command record, its op code and its pinned payload.
pub(super) struct Case {
    pub(super) record: CommandRecord,
    pub(super) kind: i64,
    pub(super) payload: &'static str,
}

pub(super) fn record(command: GameCommand, result: Result<(), CommandRejection>) -> CommandRecord {
    CommandRecord { command, result }
}

/// Every case, domain by domain. The first ones (core) are the ones other tests pick by index.
pub(super) fn every_case() -> Vec<Case> {
    [
        core::cases(),
        mirror::cases(),
        chemistry::cases(),
        social::cases(),
        minds::cases(),
        skills::cases(),
        body::cases(),
        pets::cases(),
        vendors::cases(),
        travel::cases(),
        crafting::cases(),
        trade::cases(),
        poison::cases(),
        explorers::cases(),
        labyrinth::cases(),
        litter::cases(),
        essences::cases(),
        body_scale::cases(),
        physical_verbs::cases(),
        rule_keys::cases(),
        tales::cases(),
        structures::cases(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// One record of every [`GameCommand`] variant, covering both outcomes and every rejection.
pub(super) fn every_kind_of_command() -> Vec<CommandRecord> {
    every_case().into_iter().map(|case| case.record).collect()
}

#[test]
fn every_command_code_has_a_case() {
    let covered: BTreeSet<i64> = every_case()
        .iter()
        .map(|case| case.kind)
        .chain(super::claim_and_drag_kinds())
        .collect();
    // Each domain keeps its own codes: no two may read the same one.
    let readers = |code| {
        usize::from(CommandKind::from_code(code).is_some())
            + usize::from(StructureKind::from_code(code).is_some())
            + usize::from(CreatureKind::from_code(code).is_some())
            + usize::from(LabyrinthKind::from_code(code).is_some())
            + usize::from(LitterKind::from_code(code).is_some())
            + usize::from(EconomyKind::from_code(code).is_some())
            + usize::from(CombatKind::from_code(code).is_some())
    };
    let shared: Vec<i64> = (0..1_000).filter(|&code| readers(code) > 1).collect();
    assert!(
        shared.is_empty(),
        "op-log command codes of two domains: {shared:?}"
    );
    let missing: Vec<i64> = (0..1_000)
        .filter(|&code| readers(code) > 0 && !covered.contains(&code))
        .collect();
    assert!(
        missing.is_empty(),
        "op-log command codes without a case in tests/oplog/commands/: {missing:?}"
    );
}
