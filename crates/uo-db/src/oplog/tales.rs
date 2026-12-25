//! Op-log JSON of what people say (RFC-0038 §7; codes `360..=369`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{GameCommand, Said, Stance, TaleKind};

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::parse_serial;

/// `{"teller": "0x00000001", "hearers": ["0x00000002"], "kind": "murder", "about": "0x00000003",
/// "against": "0x00000004", "stance": "vouches", "tick": 100, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TellJson {
    teller: String,
    hearers: Vec<String>,
    kind: String,
    about: String,
    against: String,
    stance: String,
    tick: u64,
    result: String,
}

/// The payload of a [`GameCommand::Tell`], `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    let GameCommand::Tell {
        teller,
        hearers,
        said,
        stance,
        tick,
    } = command
    else {
        return Err(serde::ser::Error::custom(format_args!(
            "{command:?} tells nothing"
        )));
    };
    serde_json::to_vec(&TellJson {
        teller: teller.to_string(),
        hearers: hearers.iter().map(ToString::to_string).collect(),
        kind: said.kind.as_str().to_string(),
        about: said.about.to_string(),
        against: said.against.to_string(),
        stance: stance.as_str().to_string(),
        tick: *tick,
        result,
    })
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    if kind != CommandKind::Tell {
        return Err(context.error(format_args!("{kind:?} tells nothing")));
    }
    let json: TellJson = parse_payload(payload, context)?;
    let serial = |raw: &str| parse_serial(raw, &context.to_string()).map_err(|e| context.wrap(e));
    let hearers = json.hearers.iter().map(|raw| serial(raw));
    let command = GameCommand::Tell {
        teller: serial(&json.teller)?,
        hearers: hearers.collect::<Result<_, _>>()?,
        said: Said {
            kind: TaleKind::parse(&json.kind)
                .ok_or_else(|| context.error(format_args!("unknown tale {:?}", json.kind)))?,
            about: serial(&json.about)?,
            against: serial(&json.against)?,
        },
        stance: Stance::parse(&json.stance)
            .ok_or_else(|| context.error(format_args!("unknown stance {:?}", json.stance)))?,
        tick: json.tick,
    };
    Ok(CommandRecord {
        command,
        result: parse_result(&json.result, context)?,
    })
}
