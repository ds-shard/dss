//! Op-log cases: what people say (RFC-0038 §7, code 360).

use uo_ecsr::{CommandRejection, GameCommand, Said, Stance, TaleKind};
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let said = Said {
        kind: TaleKind::Murder,
        about: Serial::new(3),
        against: Serial::new(4),
    };
    vec![
        Case {
            record: record(
                GameCommand::Tell {
                    teller: Serial::new(1),
                    hearers: vec![Serial::new(2), Serial::new(5)],
                    said,
                    stance: Stance::Vouches,
                    tick: 100,
                },
                Ok(()),
            ),
            kind: 360,
            payload: r#"{"teller":"0x00000001","hearers":["0x00000002","0x00000005"],"kind":"murder","about":"0x00000003","against":"0x00000004","stance":"vouches","tick":100,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Tell {
                    teller: Serial::new(1),
                    hearers: Vec::new(),
                    said: Said {
                        kind: TaleKind::Assault,
                        ..said
                    },
                    stance: Stance::Repeats,
                    tick: 7,
                },
                Err(CommandRejection::Failed),
            ),
            kind: 360,
            payload: r#"{"teller":"0x00000001","hearers":[],"kind":"assault","about":"0x00000003","against":"0x00000004","stance":"repeats","tick":7,"result":"failed"}"#,
        },
    ]
}
