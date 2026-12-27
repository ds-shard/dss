//! Op-log JSON of explorer commands (RFC-0033 §3.2, §6; codes `300..=309`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{CommandRejection, GameCommand, UnitsTaken};
use uo_types::Serial;

use super::{CommandKind, CommandRecord, OpContext, RESULT_OK, UnitsTakenJson, parse_payload};
use crate::error::DbError;
use crate::mapping::parse_serial;

/// `{"mobile": "0x00000001", "attacker": "0x00000002", "wake_tick": 900, "result": "ok"}`;
/// `attacker` is left out when nobody felled it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KnockoutMobileJson {
    mobile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attacker: Option<String>,
    wake_tick: u64,
    result: String,
}

/// `{"mobile": "0x00000001", "rescuer": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviveDownedJson {
    mobile: String,
    rescuer: String,
    result: String,
}

/// `{"attacker": "0x00000002", "victim": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExecuteDownedJson {
    attacker: String,
    victim: String,
    result: String,
}

/// `{"mobile": "0x00000001", "cost_stones": 100, "paid": [{"pile": "0x40000003", "amount":
/// 100}], "result": "ok"}`; `paid` is left out for an inn's rest.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoverKnockoutChargeJson {
    mobile: String,
    cost_stones: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paid: Vec<UnitsTakenJson>,
    result: String,
}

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
        GameCommand::KnockoutMobile {
            mobile,
            attacker,
            wake_tick,
        } => serde_json::to_vec(&KnockoutMobileJson {
            mobile: mobile.to_string(),
            attacker: attacker.map(|serial| serial.to_string()),
            wake_tick: *wake_tick,
            result,
        }),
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
        GameCommand::ReviveDowned { mobile, rescuer } => serde_json::to_vec(&ReviveDownedJson {
            mobile: mobile.to_string(),
            rescuer: rescuer.to_string(),
            result,
        }),
        GameCommand::ExecuteDowned { attacker, victim } => serde_json::to_vec(&ExecuteDownedJson {
            attacker: attacker.to_string(),
            victim: victim.to_string(),
            result,
        }),
        GameCommand::RecoverKnockoutCharge {
            mobile,
            cost_stones,
            paid,
        } => serde_json::to_vec(&RecoverKnockoutChargeJson {
            mobile: mobile.to_string(),
            cost_stones: *cost_stones,
            paid: paid
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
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
        CommandKind::KnockoutMobile => {
            let json: KnockoutMobileJson = parse_payload(payload, context)?;
            let attacker: Option<Serial> = json.attacker.as_deref().map(serial).transpose()?;
            let command = GameCommand::KnockoutMobile {
                mobile: serial(&json.mobile)?,
                attacker,
                wake_tick: json.wake_tick,
            };
            (command, json.result)
        }
        CommandKind::ReviveDowned => {
            let json: ReviveDownedJson = parse_payload(payload, context)?;
            let command = GameCommand::ReviveDowned {
                mobile: serial(&json.mobile)?,
                rescuer: serial(&json.rescuer)?,
            };
            (command, json.result)
        }
        CommandKind::ExecuteDowned => {
            let json: ExecuteDownedJson = parse_payload(payload, context)?;
            let command = GameCommand::ExecuteDowned {
                attacker: serial(&json.attacker)?,
                victim: serial(&json.victim)?,
            };
            (command, json.result)
        }
        CommandKind::RecoverKnockoutCharge => {
            let json: RecoverKnockoutChargeJson = parse_payload(payload, context)?;
            let paid = json
                .paid
                .iter()
                .map(|taken| {
                    Ok(UnitsTaken {
                        pile: serial(&taken.pile)?,
                        amount: taken.amount,
                    })
                })
                .collect::<Result<_, DbError>>()?;
            let command = GameCommand::RecoverKnockoutCharge {
                mobile: serial(&json.mobile)?,
                cost_stones: json.cost_stones,
                paid,
            };
            (command, json.result)
        }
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
