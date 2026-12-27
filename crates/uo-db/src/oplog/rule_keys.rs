//! Op-log JSON of what the shard's rules know an entity by (RFC-0053; codes `370..=379`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{GameCommand, RuleKey};

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::{parse_rule_key, parse_serial};

/// `{"entity": "0x00000001", "key": "goblin", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetRuleKeyJson {
    entity: String,
    key: String,
    result: String,
}

/// The payload of a [`GameCommand::SetRuleKey`], `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    let GameCommand::SetRuleKey { entity, key } = command else {
        return Err(serde::ser::Error::custom(format_args!(
            "{command:?} gives no rule key"
        )));
    };
    serde_json::to_vec(&SetRuleKeyJson {
        entity: entity.to_string(),
        key: key.to_string(),
        result,
    })
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    if kind != CommandKind::SetRuleKey {
        return Err(context.error(format_args!("{kind:?} gives no rule key")));
    }
    let json: SetRuleKeyJson = parse_payload(payload, context)?;
    let command = GameCommand::SetRuleKey {
        entity: parse_serial(&json.entity, &context.to_string()).map_err(|e| context.wrap(e))?,
        key: parse_rule_key(&json.key).map_err(|why| context.error(why))?,
    };
    Ok(CommandRecord {
        command,
        result: parse_result(&json.result, context)?,
    })
}

/// The `key` of a command that spawns something, `None` in rows from before the keys.
pub(super) fn optional(key: Option<&str>, context: OpContext) -> Result<Option<RuleKey>, DbError> {
    key.map(parse_rule_key)
        .transpose()
        .map_err(|why| context.error(why))
}
