//! Op-log cases: Taming, pet orders and mounts.

use uo_ecsr::{CommandRejection, GameCommand, PetOrder};
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::Tame {
                    tamer: mobile,
                    creature: Serial::new(0x24),
                },
                Ok(()),
            ),
            kind: 220,
            payload: r#"{"tamer":"0x00000001","creature":"0x00000024","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::OrderPet {
                    master: mobile,
                    pet: Serial::new(0x24),
                    order: PetOrder::Attack(Serial::new(0x25)),
                },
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
                GameCommand::OrderPet {
                    master: mobile,
                    pet: Serial::new(0x24),
                    order: PetOrder::Stay,
                },
                Ok(()),
            ),
            kind: 221,
            payload: r#"{"master":"0x00000001","pet":"0x00000024","order":"stay","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::ReleasePet {
                    master: mobile,
                    pet: Serial::new(0x24),
                },
                Err(CommandRejection::Failed),
            ),
            kind: 222,
            payload: r#"{"master":"0x00000001","pet":"0x00000024","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Mount {
                    rider: mobile,
                    mount: Serial::new(0x24),
                },
                Ok(()),
            ),
            kind: 223,
            payload: r#"{"rider":"0x00000001","mount":"0x00000024","result":"ok"}"#,
        },
        Case {
            record: record(GameCommand::Dismount { rider: mobile }, Ok(())),
            kind: 224,
            payload: r#"{"rider":"0x00000001","result":"ok"}"#,
        },
    ]
}
