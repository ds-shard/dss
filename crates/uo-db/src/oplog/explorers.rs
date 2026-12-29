//! Op-log JSON of explorer commands (RFC-0033 §3.2, §6; codes `300..=309`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{CommandRejection, GameCommand};

use super::{CommandKind, CommandRecord, OpContext, RESULT_OK, parse_payload};
use crate::error::DbError;
use crate::mapping::parse_serial;

/// `{"explorer": "0x00000001", "species_prefab": "Goblin", "xp_awarded": 50, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordFirstKillJson {
    explorer: String,
    species_prefab: String,
    xp_awarded: u32,
    result: String,
}

/// `{"explorer": "0x00000001", "species_prefab": "Goblin", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CountSpeciesKillJson {
    explorer: String,
    species_prefab: String,
    result: String,
}

/// `{"explorer": "0x00000001", "achievement_id": 3, "xp_awarded": 100, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AwardAchievementJson {
    explorer: String,
    achievement_id: u16,
    xp_awarded: u32,
    result: String,
}

/// `{"mobile": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnlistExplorerJson {
    mobile: String,
    result: String,
}

/// `{"explorer": "0x00000001", "amount": 10, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreSoulPowerJson {
    explorer: String,
    amount: u16,
    result: String,
}

/// `{"explorer": "0x00000001", "resting": true, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetRestingJson {
    explorer: String,
    resting: bool,
    result: String,
}

/// The payload of an explorer command, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::EnlistExplorer { mobile } => serde_json::to_vec(&EnlistExplorerJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::RestoreSoulPower { explorer, amount } => {
            serde_json::to_vec(&RestoreSoulPowerJson {
                explorer: explorer.to_string(),
                amount: *amount,
                result,
            })
        }
        GameCommand::SetResting { explorer, resting } => serde_json::to_vec(&SetRestingJson {
            explorer: explorer.to_string(),
            resting: *resting,
            result,
        }),
        GameCommand::RecordFirstKill {
            explorer,
            species_prefab,
            xp_awarded,
        } => serde_json::to_vec(&RecordFirstKillJson {
            explorer: explorer.to_string(),
            species_prefab: species_prefab.clone(),
            xp_awarded: *xp_awarded,
            result,
        }),
        GameCommand::CountSpeciesKill {
            explorer,
            species_prefab,
        } => serde_json::to_vec(&CountSpeciesKillJson {
            explorer: explorer.to_string(),
            species_prefab: species_prefab.clone(),
            result,
        }),
        GameCommand::AwardAchievement {
            explorer,
            achievement_id,
            xp_awarded,
        } => serde_json::to_vec(&AwardAchievementJson {
            explorer: explorer.to_string(),
            achievement_id: *achievement_id,
            xp_awarded: *xp_awarded,
            result,
        }),
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} is not an explorer command"
        ))),
    }
}

/// Rebuilds the explorer command stored under `kind`.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let outcome = |code: &str| -> Result<Result<(), CommandRejection>, DbError> {
        if code == RESULT_OK {
            return Ok(Ok(()));
        }
        CommandRejection::parse(code)
            .map(Err)
            .ok_or_else(|| context.error(format_args!("unknown command result {code:?}")))
    };
    let (command, result) = match kind {
        CommandKind::RecordFirstKill => {
            let json: RecordFirstKillJson = parse_payload(payload, context)?;
            let command = GameCommand::RecordFirstKill {
                explorer: serial(&json.explorer)?,
                species_prefab: json.species_prefab,
                xp_awarded: json.xp_awarded,
            };
            (command, json.result)
        }
        CommandKind::CountSpeciesKill => {
            let json: CountSpeciesKillJson = parse_payload(payload, context)?;
            let command = GameCommand::CountSpeciesKill {
                explorer: serial(&json.explorer)?,
                species_prefab: json.species_prefab,
            };
            (command, json.result)
        }
        CommandKind::EnlistExplorer => {
            let json: EnlistExplorerJson = parse_payload(payload, context)?;
            let command = GameCommand::EnlistExplorer {
                mobile: serial(&json.mobile)?,
            };
            (command, json.result)
        }
        CommandKind::RestoreSoulPower => {
            let json: RestoreSoulPowerJson = parse_payload(payload, context)?;
            let command = GameCommand::RestoreSoulPower {
                explorer: serial(&json.explorer)?,
                amount: json.amount,
            };
            (command, json.result)
        }
        CommandKind::SetResting => {
            let json: SetRestingJson = parse_payload(payload, context)?;
            let command = GameCommand::SetResting {
                explorer: serial(&json.explorer)?,
                resting: json.resting,
            };
            (command, json.result)
        }
        CommandKind::AwardAchievement => {
            let json: AwardAchievementJson = parse_payload(payload, context)?;
            let command = GameCommand::AwardAchievement {
                explorer: serial(&json.explorer)?,
                achievement_id: json.achievement_id,
                xp_awarded: json.xp_awarded,
            };
            (command, json.result)
        }
        other => {
            return Err(context.error(format_args!("{other:?} is not an explorer command")));
        }
    };
    Ok(CommandRecord {
        command,
        result: outcome(&result)?,
    })
}
