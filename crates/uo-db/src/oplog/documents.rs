//! Op-log JSON of the document commands (RFC-0006 B2; codes `133..=138`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{DocumentPlacement, GameCommand};
use uo_types::{Facet, Layer};

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::{PointJson, parse_serial};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum DocumentPlacementJson {
    Ground { facet: u8, pos: PointJson },
    Container { container: String },
    Equipped { mobile: String, layer: u8 },
}

impl DocumentPlacementJson {
    fn from_domain(placement: DocumentPlacement) -> Self {
        match placement {
            DocumentPlacement::Ground { facet, pos } => Self::Ground {
                facet: facet.id(),
                pos: pos.into(),
            },
            DocumentPlacement::Container { container } => Self::Container {
                container: container.to_string(),
            },
            DocumentPlacement::Equipped { mobile, layer } => Self::Equipped {
                mobile: mobile.to_string(),
                layer: layer.to_wire(),
            },
        }
    }

    fn into_domain(self, context: OpContext) -> Result<DocumentPlacement, DbError> {
        let serial =
            |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
        match self {
            Self::Ground { facet, pos } => Ok(DocumentPlacement::Ground {
                facet: Facet::from_id(facet)
                    .ok_or_else(|| context.error(format_args!("unknown facet {facet}")))?,
                pos: pos.into(),
            }),
            Self::Container { container } => Ok(DocumentPlacement::Container {
                container: serial(&container)?,
            }),
            Self::Equipped { mobile, layer } => Ok(DocumentPlacement::Equipped {
                mobile: serial(&mobile)?,
                layer: Layer::from_wire(layer)
                    .ok_or_else(|| context.error(format_args!("unknown layer {layer}")))?,
            }),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueDocumentJson {
    issuer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefab: Option<String>,
    name: String,
    subject: String,
    beneficiary: String,
    obligation_amount: u32,
    claim_label: String,
    placement: DocumentPlacementJson,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ForgeDocumentJson {
    forger: String,
    purported_issuer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefab: Option<String>,
    name: String,
    subject: String,
    beneficiary: String,
    obligation_amount: u32,
    claim_label: String,
    forged_quality: u16,
    placement: DocumentPlacementJson,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DocumentActorJson {
    actor: String,
    document: String,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyClaimJson {
    verifier: String,
    document: String,
    scrutiny_skill: u16,
    result: String,
}

/// The payload of a document command, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::IssueDocument {
            issuer,
            prefab,
            name,
            subject,
            beneficiary,
            obligation_amount,
            claim_label,
            placement,
        } => serde_json::to_vec(&IssueDocumentJson {
            issuer: issuer.to_string(),
            prefab: prefab.clone(),
            name: name.clone(),
            subject: subject.to_string(),
            beneficiary: beneficiary.to_string(),
            obligation_amount: *obligation_amount,
            claim_label: claim_label.clone(),
            placement: DocumentPlacementJson::from_domain(*placement),
            result,
        }),
        GameCommand::SealDocument { issuer, document } => serde_json::to_vec(&DocumentActorJson {
            actor: issuer.to_string(),
            document: document.to_string(),
            result,
        }),
        GameCommand::ForgeDocument {
            forger,
            purported_issuer,
            prefab,
            name,
            subject,
            beneficiary,
            obligation_amount,
            claim_label,
            forged_quality,
            placement,
        } => serde_json::to_vec(&ForgeDocumentJson {
            forger: forger.to_string(),
            purported_issuer: purported_issuer.to_string(),
            prefab: prefab.clone(),
            name: name.clone(),
            subject: subject.to_string(),
            beneficiary: beneficiary.to_string(),
            obligation_amount: *obligation_amount,
            claim_label: claim_label.clone(),
            forged_quality: *forged_quality,
            placement: DocumentPlacementJson::from_domain(*placement),
            result,
        }),
        GameCommand::BreakSeal { actor, document }
        | GameCommand::DestroyDocument { actor, document } => {
            serde_json::to_vec(&DocumentActorJson {
                actor: actor.to_string(),
                document: document.to_string(),
                result,
            })
        }
        GameCommand::VerifyClaim {
            verifier,
            document,
            scrutiny_skill,
        } => serde_json::to_vec(&VerifyClaimJson {
            verifier: verifier.to_string(),
            document: document.to_string(),
            scrutiny_skill: *scrutiny_skill,
            result,
        }),
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} is not a document command"
        ))),
    }
}

/// Rebuilds the document command `kind` from its payload.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let result = |code: &str| parse_result(code, context);
    Ok(match kind {
        CommandKind::IssueDocument => {
            let json: IssueDocumentJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::IssueDocument {
                    issuer: serial(&json.issuer)?,
                    prefab: json.prefab,
                    name: json.name,
                    subject: serial(&json.subject)?,
                    beneficiary: serial(&json.beneficiary)?,
                    obligation_amount: json.obligation_amount,
                    claim_label: json.claim_label,
                    placement: json.placement.into_domain(context)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SealDocument | CommandKind::BreakSeal | CommandKind::DestroyDocument => {
            let json: DocumentActorJson = parse_payload(payload, context)?;
            let actor = serial(&json.actor)?;
            let document = serial(&json.document)?;
            CommandRecord {
                command: match kind {
                    CommandKind::SealDocument => GameCommand::SealDocument {
                        issuer: actor,
                        document,
                    },
                    CommandKind::BreakSeal => GameCommand::BreakSeal { actor, document },
                    _ => GameCommand::DestroyDocument { actor, document },
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::ForgeDocument => {
            let json: ForgeDocumentJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::ForgeDocument {
                    forger: serial(&json.forger)?,
                    purported_issuer: serial(&json.purported_issuer)?,
                    prefab: json.prefab,
                    name: json.name,
                    subject: serial(&json.subject)?,
                    beneficiary: serial(&json.beneficiary)?,
                    obligation_amount: json.obligation_amount,
                    claim_label: json.claim_label,
                    forged_quality: json.forged_quality,
                    placement: json.placement.into_domain(context)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::VerifyClaim => {
            let json: VerifyClaimJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::VerifyClaim {
                    verifier: serial(&json.verifier)?,
                    document: serial(&json.document)?,
                    scrutiny_skill: json.scrutiny_skill,
                },
                result: result(&json.result)?,
            }
        }
        other => {
            return Err(context.error(format_args!("{other:?} is not a document command")));
        }
    })
}
