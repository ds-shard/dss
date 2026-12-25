//! Op-log JSON of essence, stone and tax commands (RFC-0033 §3, §9; essences and magic
//! stones `320..=329`, the fragment stone `330..=331`, the annual tax `332..=333`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{CommandRejection, GameCommand, UnitsTaken};
use uo_types::Facet;

use super::{CommandKind, CommandRecord, OpContext, RESULT_OK, UnitsTakenJson, parse_payload};
use crate::error::DbError;
use crate::mapping::{
    EssencePropsJson, PointJson, essence_color_from_name, essence_color_name, parse_serial,
};

/// `{"name": "Essence_Goblin_Green", "props": {..}, "graphic": 7961, "hue": 68, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DefineEssenceJson {
    name: String,
    props: EssencePropsJson,
    graphic: u16,
    hue: u16,
    result: String,
}

/// `{"prefab": "Essence_Goblin_Green", "facet": 1, "pos": {..}, "expires_tick": 5000,
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnEssenceDropJson {
    prefab: String,
    facet: u8,
    pos: PointJson,
    expires_tick: u64,
    result: String,
}

/// `{"essence": "0x40000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FadeEssenceJson {
    essence: String,
    result: String,
}

/// `{"explorer": "0x00000001", "essence": "0x40000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AbsorbEssenceJson {
    explorer: String,
    essence: String,
    result: String,
}

/// `{"explorer": "0x00000001", "essence": "0x40000002", "delta": 25, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdvanceEssenceTamingJson {
    explorer: String,
    essence: String,
    delta: u16,
    result: String,
}

/// `{"explorer": "0x00000001", "essence": "0x40000002", "temple_fee": 100, "paid": [{"pile":
/// "0x40000005", "amount": 100}], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveEssenceJson {
    explorer: String,
    essence: String,
    temple_fee: u32,
    paid: Vec<UnitsTakenJson>,
    result: String,
}

/// `{"explorer": "0x00000001", "essence": "0x40000002", "active_slot": 0, "target":
/// "0x00000003", "taming_delta": 50, "result": "ok"}`; `target` is omitted for self casts.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CastEssenceActiveJson {
    explorer: String,
    essence: String,
    active_slot: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    taming_delta: u16,
    result: String,
}

/// `{"creature": "0x00000001", "color": "Green", "grade": 9, "target": "0x00000003",
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CastInnateActiveJson {
    creature: String,
    color: String,
    grade: u8,
    target: String,
    result: String,
}

/// `{"mobile": "0x00000001", "stone": "0x40000002", "target_tick": 4000, "radius": 6,
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectFragmentStoneJson {
    mobile: String,
    stone: String,
    target_tick: u64,
    radius: u16,
    result: String,
}

/// `{"item_type": "MagicStone", "name": "magic stone", "graphic": 3856, "hue": 0, "weight": 0,
/// "grade": 9, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DefineMagicStoneJson {
    item_type: String,
    name: String,
    graphic: u16,
    hue: u16,
    weight: u16,
    grade: u8,
    result: String,
}

/// `{"item": "0x40000002", "charges": 3, "lookback_ticks": 6000, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChargeFragmentStoneJson {
    item: String,
    charges: u8,
    lookback_ticks: u64,
    result: String,
}

/// `{"polity": "0x80000001", "resident": "0x00000001", "amount": 250, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssessAnnualTaxJson {
    polity: String,
    resident: String,
    amount: u32,
    result: String,
}

/// `{"resident": "0x00000001", "polity": "0x80000001", "amount": 250, "paid": [{"pile":
/// "0x40000003", "amount": 250}], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PayTaxJson {
    resident: String,
    polity: String,
    amount: u32,
    paid: Vec<UnitsTakenJson>,
    result: String,
}

/// `{"mobile": "0x00000001", "item": "0x40000002", "cost_stones": 7, "paid": [{"pile":
/// "0x40000003", "amount": 7}], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepairGearJson {
    mobile: String,
    item: String,
    cost_stones: u32,
    paid: Vec<UnitsTakenJson>,
    result: String,
}

/// The payload of an essence command, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::DefineEssence {
            name,
            props,
            graphic,
            hue,
        } => serde_json::to_vec(&DefineEssenceJson {
            name: name.clone(),
            props: EssencePropsJson::of(props),
            graphic: *graphic,
            hue: *hue,
            result,
        }),
        GameCommand::SpawnEssenceDrop {
            prefab,
            facet,
            pos,
            expires_tick,
        } => serde_json::to_vec(&SpawnEssenceDropJson {
            prefab: prefab.clone(),
            facet: facet.id(),
            pos: (*pos).into(),
            expires_tick: *expires_tick,
            result,
        }),
        GameCommand::FadeEssence { essence } => serde_json::to_vec(&FadeEssenceJson {
            essence: essence.to_string(),
            result,
        }),
        GameCommand::AbsorbEssence { explorer, essence } => {
            serde_json::to_vec(&AbsorbEssenceJson {
                explorer: explorer.to_string(),
                essence: essence.to_string(),
                result,
            })
        }
        GameCommand::AdvanceEssenceTaming {
            explorer,
            essence,
            delta,
        } => serde_json::to_vec(&AdvanceEssenceTamingJson {
            explorer: explorer.to_string(),
            essence: essence.to_string(),
            delta: *delta,
            result,
        }),
        GameCommand::RemoveEssence {
            explorer,
            essence,
            temple_fee,
            paid,
        } => serde_json::to_vec(&RemoveEssenceJson {
            explorer: explorer.to_string(),
            essence: essence.to_string(),
            temple_fee: *temple_fee,
            paid: paid
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            result,
        }),
        GameCommand::AssessAnnualTax {
            polity,
            resident,
            amount,
        } => serde_json::to_vec(&AssessAnnualTaxJson {
            polity: polity.to_string(),
            resident: resident.to_string(),
            amount: *amount,
            result,
        }),
        GameCommand::RepairGear {
            mobile,
            item,
            cost_stones,
            paid,
        } => serde_json::to_vec(&RepairGearJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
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
        GameCommand::PayTax {
            resident,
            polity,
            amount,
            paid,
        } => serde_json::to_vec(&PayTaxJson {
            resident: resident.to_string(),
            polity: polity.to_string(),
            amount: *amount,
            paid: paid
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            result,
        }),
        GameCommand::DefineMagicStone {
            item_type,
            name,
            graphic,
            hue,
            weight,
            grade,
        } => serde_json::to_vec(&DefineMagicStoneJson {
            item_type: item_type.clone(),
            name: name.clone(),
            graphic: *graphic,
            hue: *hue,
            weight: *weight,
            grade: *grade,
            result,
        }),
        GameCommand::CastEssenceActive {
            explorer,
            essence,
            active_slot,
            target,
            taming_delta,
        } => serde_json::to_vec(&CastEssenceActiveJson {
            explorer: explorer.to_string(),
            essence: essence.to_string(),
            active_slot: *active_slot,
            target: target.map(|serial| serial.to_string()),
            taming_delta: *taming_delta,
            result,
        }),
        GameCommand::CastInnateActive {
            creature,
            color,
            grade,
            target,
        } => serde_json::to_vec(&CastInnateActiveJson {
            creature: creature.to_string(),
            color: essence_color_name(*color).to_string(),
            grade: *grade,
            target: target.to_string(),
            result,
        }),
        GameCommand::ChargeFragmentStone {
            item,
            charges,
            lookback_ticks,
        } => serde_json::to_vec(&ChargeFragmentStoneJson {
            item: item.to_string(),
            charges: *charges,
            lookback_ticks: *lookback_ticks,
            result,
        }),
        GameCommand::InspectFragmentStone {
            mobile,
            stone,
            target_tick,
            radius,
        } => serde_json::to_vec(&InspectFragmentStoneJson {
            mobile: mobile.to_string(),
            stone: stone.to_string(),
            target_tick: *target_tick,
            radius: *radius,
            result,
        }),
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} is not an essence command"
        ))),
    }
}

/// Rebuilds the essence command stored under `kind`.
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
        CommandKind::DefineEssence => {
            let json: DefineEssenceJson = parse_payload(payload, context)?;
            let props = json
                .props
                .props(&context.to_string())
                .map_err(|err| context.wrap(err))?;
            let command = GameCommand::DefineEssence {
                name: json.name,
                props,
                graphic: json.graphic,
                hue: json.hue,
            };
            (command, json.result)
        }
        CommandKind::SpawnEssenceDrop => {
            let json: SpawnEssenceDropJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let command = GameCommand::SpawnEssenceDrop {
                prefab: json.prefab,
                facet,
                pos: json.pos.into(),
                expires_tick: json.expires_tick,
            };
            (command, json.result)
        }
        CommandKind::FadeEssence => {
            let json: FadeEssenceJson = parse_payload(payload, context)?;
            let command = GameCommand::FadeEssence {
                essence: serial(&json.essence)?,
            };
            (command, json.result)
        }
        CommandKind::AbsorbEssence => {
            let json: AbsorbEssenceJson = parse_payload(payload, context)?;
            let command = GameCommand::AbsorbEssence {
                explorer: serial(&json.explorer)?,
                essence: serial(&json.essence)?,
            };
            (command, json.result)
        }
        CommandKind::AdvanceEssenceTaming => {
            let json: AdvanceEssenceTamingJson = parse_payload(payload, context)?;
            let command = GameCommand::AdvanceEssenceTaming {
                explorer: serial(&json.explorer)?,
                essence: serial(&json.essence)?,
                delta: json.delta,
            };
            (command, json.result)
        }
        CommandKind::RemoveEssence => {
            let json: RemoveEssenceJson = parse_payload(payload, context)?;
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
            let command = GameCommand::RemoveEssence {
                explorer: serial(&json.explorer)?,
                essence: serial(&json.essence)?,
                temple_fee: json.temple_fee,
                paid,
            };
            (command, json.result)
        }
        CommandKind::AssessAnnualTax => {
            let json: AssessAnnualTaxJson = parse_payload(payload, context)?;
            let command = GameCommand::AssessAnnualTax {
                polity: serial(&json.polity)?,
                resident: serial(&json.resident)?,
                amount: json.amount,
            };
            (command, json.result)
        }
        CommandKind::RepairGear => {
            let json: RepairGearJson = parse_payload(payload, context)?;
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
            let command = GameCommand::RepairGear {
                mobile: serial(&json.mobile)?,
                item: serial(&json.item)?,
                cost_stones: json.cost_stones,
                paid,
            };
            (command, json.result)
        }
        CommandKind::PayTax => {
            let json: PayTaxJson = parse_payload(payload, context)?;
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
            let command = GameCommand::PayTax {
                resident: serial(&json.resident)?,
                polity: serial(&json.polity)?,
                amount: json.amount,
                paid,
            };
            (command, json.result)
        }
        CommandKind::DefineMagicStone => {
            let json: DefineMagicStoneJson = parse_payload(payload, context)?;
            let command = GameCommand::DefineMagicStone {
                item_type: json.item_type,
                name: json.name,
                graphic: json.graphic,
                hue: json.hue,
                weight: json.weight,
                grade: json.grade,
            };
            (command, json.result)
        }
        CommandKind::CastEssenceActive => {
            let json: CastEssenceActiveJson = parse_payload(payload, context)?;
            let target = json.target.as_deref().map(serial).transpose()?;
            let command = GameCommand::CastEssenceActive {
                explorer: serial(&json.explorer)?,
                essence: serial(&json.essence)?,
                active_slot: json.active_slot,
                target,
                taming_delta: json.taming_delta,
            };
            (command, json.result)
        }
        CommandKind::CastInnateActive => {
            let json: CastInnateActiveJson = parse_payload(payload, context)?;
            let command = GameCommand::CastInnateActive {
                creature: serial(&json.creature)?,
                color: essence_color_from_name(&json.color, &context.to_string())
                    .map_err(|err| context.wrap(err))?,
                grade: json.grade,
                target: serial(&json.target)?,
            };
            (command, json.result)
        }
        CommandKind::ChargeFragmentStone => {
            let json: ChargeFragmentStoneJson = parse_payload(payload, context)?;
            let command = GameCommand::ChargeFragmentStone {
                item: serial(&json.item)?,
                charges: json.charges,
                lookback_ticks: json.lookback_ticks,
            };
            (command, json.result)
        }
        CommandKind::InspectFragmentStone => {
            let json: InspectFragmentStoneJson = parse_payload(payload, context)?;
            let command = GameCommand::InspectFragmentStone {
                mobile: serial(&json.mobile)?,
                stone: serial(&json.stone)?,
                target_tick: json.target_tick,
                radius: json.radius,
            };
            (command, json.result)
        }
        other => {
            return Err(context.error(format_args!("{other:?} is not an essence command")));
        }
    };
    Ok(CommandRecord {
        command,
        result: outcome(&result)?,
    })
}
