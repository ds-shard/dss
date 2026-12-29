//! Op-log cases: Taming, pet orders and mounts.

use uo_ecsr::{CommandRejection, CreatureCmd, GameCommand, PetOrder, UnitsTaken};
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::Tame {
                    tamer: mobile,
                    creature: Serial::new(0x24),
                }),
                Ok(()),
            ),
            kind: 220,
            payload: r#"{"tamer":"0x00000001","creature":"0x00000024","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::OrderPet {
                    master: mobile,
                    pet: Serial::new(0x24),
                    order: PetOrder::Attack(Serial::new(0x25)),
                }),
                Ok(()),
            ),
            kind: 221,
            payload: concat!(
                r#"{"master":"0x00000001","pet":"0x00000024","order":"attack","#,
                r#""target":"0x00000025","result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::OrderPet {
                    master: mobile,
                    pet: Serial::new(0x24),
                    order: PetOrder::Stay,
                }),
                Ok(()),
            ),
            kind: 221,
            payload: r#"{"master":"0x00000001","pet":"0x00000024","order":"stay","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::ReleasePet {
                    master: mobile,
                    pet: Serial::new(0x24),
                }),
                Err(CommandRejection::Failed),
            ),
            kind: 222,
            payload: r#"{"master":"0x00000001","pet":"0x00000024","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::Mount {
                    rider: mobile,
                    mount: Serial::new(0x24),
                }),
                Ok(()),
            ),
            kind: 223,
            payload: r#"{"rider":"0x00000001","mount":"0x00000024","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::Dismount { rider: mobile }),
                Ok(()),
            ),
            kind: 224,
            payload: r#"{"rider":"0x00000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::StablePet {
                    master: mobile,
                    pet: Serial::new(0x24),
                    keeper: Serial::new(0x30),
                    cost_stones: 2,
                    paid: vec![UnitsTaken {
                        pile: Serial::new(0x4000_0003),
                        amount: 2,
                    }],
                }),
                Ok(()),
            ),
            kind: 225,
            payload: concat!(
                r#"{"master":"0x00000001","pet":"0x00000024","keeper":"0x00000030","#,
                r#""cost_stones":2,"paid":[{"pile":"0x40000003","amount":2}],"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::ClaimPet {
                    master: mobile,
                    pet: Serial::new(0x24),
                }),
                Ok(()),
            ),
            kind: 226,
            payload: r#"{"master":"0x00000001","pet":"0x00000024","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::RenamePet {
                    master: mobile,
                    pet: Serial::new(0x24),
                    name: "Biscuit".to_string(),
                }),
                Ok(()),
            ),
            kind: 227,
            payload: r#"{"master":"0x00000001","pet":"0x00000024","name":"Biscuit","result":"ok"}"#,
        },
    ]
}
