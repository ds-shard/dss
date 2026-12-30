//! Op-log JSON of the commands on what players leave on the ground (codes `400..=409`,
//! RFC-0021 §6).

use super::*;
use uo_ecsr::LitterCmd;

/// The stored code of each [`LitterCmd`] in `ops.kind`: on-disk format, never renumbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LitterKind {
    Leave = 400,
    Decay = 401,
}

impl LitterKind {
    pub(super) const fn of(command: &LitterCmd) -> Self {
        match command {
            LitterCmd::Leave { .. } => Self::Leave,
            LitterCmd::Decay { .. } => Self::Decay,
        }
    }

    pub(crate) const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            400 => Self::Leave,
            401 => Self::Decay,
            _ => return None,
        })
    }
}

/// `{"item": "0x40000001", "until_tick": 72000, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LeaveJson {
    item: String,
    until_tick: u64,
    result: String,
}

/// `{"item": "0x40000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecayJson {
    item: String,
    result: String,
}

pub(super) fn encode(command: &LitterCmd, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        LitterCmd::Leave { item, until_tick } => serde_json::to_vec(&LeaveJson {
            item: item.to_string(),
            until_tick: *until_tick,
            result,
        }),
        LitterCmd::Decay { item } => serde_json::to_vec(&DecayJson {
            item: item.to_string(),
            result,
        }),
    }
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: LitterKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let (command, result) = match kind {
        LitterKind::Leave => {
            let json: LeaveJson = parse_payload(payload, context)?;
            let command = LitterCmd::Leave {
                item: serial(&json.item)?,
                until_tick: json.until_tick,
            };
            (command, json.result)
        }
        LitterKind::Decay => {
            let json: DecayJson = parse_payload(payload, context)?;
            let command = LitterCmd::Decay {
                item: serial(&json.item)?,
            };
            (command, json.result)
        }
    };
    Ok(CommandRecord {
        command: GameCommand::Litter(command),
        result: kind::parse_result(&result, context)?,
    })
}
