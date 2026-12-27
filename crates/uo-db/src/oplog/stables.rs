//! Op-log JSON of stables and pets' names (RFC-0032 §5 and §6; codes `225..=227`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{GameCommand, UnitsTaken};

use super::{
    CommandKind, CommandRecord, OpContext, UnitsTakenJson, kind::parse_result, parse_payload,
};
use crate::error::DbError;
use crate::mapping::parse_serial;

/// `{"master": "0x00000001", "pet": "0x00000024", "keeper": "0x00000030", "cost_stones": 2,
/// "paid": [{"pile": "0x40000003", "amount": 2}], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StablePetJson {
    master: String,
    pet: String,
    keeper: String,
    cost_stones: u32,
    paid: Vec<UnitsTakenJson>,
    result: String,
}

/// `{"master": "0x00000001", "pet": "0x00000024", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimPetJson {
    master: String,
    pet: String,
    result: String,
}

/// `{"master": "0x00000001", "pet": "0x00000024", "name": "Biscuit", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RenamePetJson {
    master: String,
    pet: String,
    name: String,
    result: String,
}

/// The payload of a stable command, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::StablePet {
            master,
            pet,
            keeper,
            cost_stones,
            paid,
        } => serde_json::to_vec(&StablePetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            keeper: keeper.to_string(),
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
        GameCommand::ClaimPet { master, pet } => serde_json::to_vec(&ClaimPetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            result,
        }),
        GameCommand::RenamePet { master, pet, name } => serde_json::to_vec(&RenamePetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            name: name.clone(),
            result,
        }),
        other => Err(serde::ser::Error::custom(format!(
            "{other:?} is not a stable command"
        ))),
    }
}

/// Reads a payload written by [`encode`].
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let (command, result) = match kind {
        CommandKind::StablePet => {
            let json: StablePetJson = parse_payload(payload, context)?;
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
            let command = GameCommand::StablePet {
                master: serial(&json.master)?,
                pet: serial(&json.pet)?,
                keeper: serial(&json.keeper)?,
                cost_stones: json.cost_stones,
                paid,
            };
            (command, json.result)
        }
        CommandKind::ClaimPet => {
            let json: ClaimPetJson = parse_payload(payload, context)?;
            let command = GameCommand::ClaimPet {
                master: serial(&json.master)?,
                pet: serial(&json.pet)?,
            };
            (command, json.result)
        }
        CommandKind::RenamePet => {
            let json: RenamePetJson = parse_payload(payload, context)?;
            let command = GameCommand::RenamePet {
                master: serial(&json.master)?,
                pet: serial(&json.pet)?,
                name: json.name,
            };
            (command, json.result)
        }
        other => {
            return Err(context.error(format_args!("{other:?} is not a stable command")));
        }
    };
    Ok(CommandRecord {
        command,
        result: parse_result(&result, context)?,
    })
}
