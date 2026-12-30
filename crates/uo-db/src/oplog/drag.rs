//! Op-log JSON of the commands of dragging and wearing things (codes `390..=399`).

use super::*;
use uo_ecsr::DragCmd;

/// The stored code of each [`DragCmd`] in `ops.kind`: on-disk format, never renumbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragKind {
    SwapWorn = 390,
}

impl DragKind {
    pub(super) const fn of(command: &DragCmd) -> Self {
        match command {
            DragCmd::SwapWorn { .. } => Self::SwapWorn,
        }
    }

    pub(crate) const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            390 => Self::SwapWorn,
            _ => return None,
        })
    }
}

/// `{"mobile": "0x00000001", "item": "0x40000001", "layer": 2, "off": ["0x40000002"], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SwapWornJson {
    mobile: String,
    item: String,
    layer: u8,
    off: Vec<String>,
    result: String,
}

pub(super) fn encode(command: &DragCmd, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        DragCmd::SwapWorn {
            mobile,
            item,
            layer,
            off,
        } => serde_json::to_vec(&SwapWornJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            layer: layer.to_wire(),
            off: off.iter().map(ToString::to_string).collect(),
            result,
        }),
    }
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: DragKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    Ok(match kind {
        DragKind::SwapWorn => {
            let json: SwapWornJson = parse_payload(payload, context)?;
            let layer = Layer::from_wire(json.layer)
                .ok_or_else(|| context.error(format_args!("unknown layer {}", json.layer)))?;
            let off = json.off.iter().map(|old| serial(old));
            CommandRecord {
                command: GameCommand::Drag(DragCmd::SwapWorn {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    layer,
                    off: off.collect::<Result<_, _>>()?,
                }),
                result: kind::parse_result(&json.result, context)?,
            }
        }
    })
}
