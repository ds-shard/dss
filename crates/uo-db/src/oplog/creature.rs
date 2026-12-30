//! Op-log JSON of the commands on creatures and townspeople (RFC-0019, RFC-0026) and on pets,
//! mounts and stables (RFC-0032).

use super::*;
use uo_ecsr::CreatureCmd;

/// The stored code of each [`CreatureCmd`] in `ops.kind`: on-disk format, never renumbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreatureKind {
    SpawnCreature = 109,
    SpawnNpc = 190,
    DespawnCreature = 201,
    Tame = 220,
    OrderPet = 221,
    ReleasePet = 222,
    Mount = 223,
    Dismount = 224,
    StablePet = 225,
    ClaimPet = 226,
    RenamePet = 227,
}

impl CreatureKind {
    pub(super) const fn of(command: &CreatureCmd) -> Self {
        match command {
            CreatureCmd::DespawnCreature { .. } => Self::DespawnCreature,
            CreatureCmd::Tame { .. } => Self::Tame,
            CreatureCmd::OrderPet { .. } => Self::OrderPet,
            CreatureCmd::ReleasePet { .. } => Self::ReleasePet,
            CreatureCmd::Mount { .. } => Self::Mount,
            CreatureCmd::Dismount { .. } => Self::Dismount,
            CreatureCmd::StablePet { .. } => Self::StablePet,
            CreatureCmd::ClaimPet { .. } => Self::ClaimPet,
            CreatureCmd::RenamePet { .. } => Self::RenamePet,
            CreatureCmd::SpawnCreature { .. } => Self::SpawnCreature,
            CreatureCmd::SpawnNpc { .. } => Self::SpawnNpc,
        }
    }

    pub(crate) const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            109 => Self::SpawnCreature,
            190 => Self::SpawnNpc,
            201 => Self::DespawnCreature,
            220 => Self::Tame,
            221 => Self::OrderPet,
            222 => Self::ReleasePet,
            223 => Self::Mount,
            224 => Self::Dismount,
            225 => Self::StablePet,
            226 => Self::ClaimPet,
            227 => Self::RenamePet,
            _ => return None,
        })
    }
}

/// `{"name": "a rabbit", "body": 205, "hue": 0, "facet": 0, "at": {...}, "home": {...},
/// "range": 8, "temper": "timid", "result": "ok"}`; `facet` is the map id, and `temper` is
/// left out for a calm creature (rows from before RFC-0020 read as calm).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnCreatureJson {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    body: u16,
    hue: u16,
    facet: u8,
    at: PointJson,
    home: PointJson,
    range: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    temper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stats: Option<CreatureStatsJson>,
    result: String,
}

/// `{"name": "Ada the banker", "body": 401, "hue": 33770, "facet": 0, "at": {...}, "home":
/// {...}, "range": 2, "outfit": [{"layer": 22, "graphic": 7939, "hue": 0}], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnNpcJson {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    body: u16,
    hue: u16,
    facet: u8,
    at: PointJson,
    home: PointJson,
    range: u8,
    outfit: Vec<WornLookJson>,
    result: String,
}

/// `{"mobile": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DespawnCreatureJson {
    mobile: String,
    result: String,
}

/// `{"tamer": "0x00000001", "creature": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TameJson {
    tamer: String,
    creature: String,
    result: String,
}

/// `{"master": "0x00000001", "pet": "0x00000002", "order": "attack", "target": "0x00000003",
/// "result": "ok"}`; `target` is left out for the orders that take none.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderPetJson {
    master: String,
    pet: String,
    order: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    result: String,
}

/// `{"master": "0x00000001", "pet": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReleasePetJson {
    master: String,
    pet: String,
    result: String,
}

/// `{"rider": "0x00000001", "mount": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MountJson {
    rider: String,
    mount: String,
    result: String,
}

/// `{"rider": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DismountJson {
    rider: String,
    result: String,
}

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

pub(super) fn encode(command: &CreatureCmd, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        CreatureCmd::DespawnCreature { mobile } => serde_json::to_vec(&DespawnCreatureJson {
            mobile: mobile.to_string(),
            result,
        }),
        CreatureCmd::Tame { tamer, creature } => serde_json::to_vec(&TameJson {
            tamer: tamer.to_string(),
            creature: creature.to_string(),
            result,
        }),
        CreatureCmd::OrderPet { master, pet, order } => serde_json::to_vec(&OrderPetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            order: order.as_str().to_string(),
            target: order.target().map(|target| target.to_string()),
            result,
        }),
        CreatureCmd::ReleasePet { master, pet } => serde_json::to_vec(&ReleasePetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            result,
        }),
        CreatureCmd::Mount { rider, mount } => serde_json::to_vec(&MountJson {
            rider: rider.to_string(),
            mount: mount.to_string(),
            result,
        }),
        CreatureCmd::Dismount { rider } => serde_json::to_vec(&DismountJson {
            rider: rider.to_string(),
            result,
        }),
        CreatureCmd::SpawnCreature {
            name,
            key,
            body,
            hue,
            facet,
            at,
            home,
            range,
            temper,
            stats,
        } => serde_json::to_vec(&SpawnCreatureJson {
            name: name.clone(),
            key: key.as_ref().map(ToString::to_string),
            body: *body,
            hue: *hue,
            facet: facet.id(),
            at: (*at).into(),
            home: (*home).into(),
            range: *range,
            temper: temper_json(*temper),
            stats: stats.as_ref().map(CreatureStatsJson::from),
            result,
        }),
        CreatureCmd::SpawnNpc {
            name,
            key,
            body,
            hue,
            facet,
            at,
            home,
            range,
            outfit,
        } => serde_json::to_vec(&SpawnNpcJson {
            name: name.clone(),
            key: key.as_ref().map(ToString::to_string),
            body: *body,
            hue: *hue,
            facet: facet.id(),
            at: (*at).into(),
            home: (*home).into(),
            range: *range,
            outfit: outfit
                .iter()
                .map(|worn| WornLookJson {
                    layer: worn.layer.to_wire(),
                    graphic: worn.graphic,
                    hue: worn.hue,
                })
                .collect(),
            result,
        }),
        CreatureCmd::StablePet {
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
        CreatureCmd::ClaimPet { master, pet } => serde_json::to_vec(&ClaimPetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            result,
        }),
        CreatureCmd::RenamePet { master, pet, name } => serde_json::to_vec(&RenamePetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            name: name.clone(),
            result,
        }),
    }
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: CreatureKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let result = |code: &str| kind::parse_result(code, context);
    Ok(match kind {
        CreatureKind::DespawnCreature => {
            let json: DespawnCreatureJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Creature(CreatureCmd::DespawnCreature {
                    mobile: serial(&json.mobile)?,
                }),
                result: result(&json.result)?,
            }
        }
        CreatureKind::Tame => {
            let json: TameJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Creature(CreatureCmd::Tame {
                    tamer: serial(&json.tamer)?,
                    creature: serial(&json.creature)?,
                }),
                result: result(&json.result)?,
            }
        }
        CreatureKind::OrderPet => {
            let json: OrderPetJson = parse_payload(payload, context)?;
            let target = json.target.as_deref().map(serial).transpose()?;
            let order = PetOrder::from_parts(&json.order, target).ok_or_else(|| {
                context.error(format_args!(
                    "pet order {:?} with target {target:?}",
                    json.order
                ))
            })?;
            CommandRecord {
                command: GameCommand::Creature(CreatureCmd::OrderPet {
                    master: serial(&json.master)?,
                    pet: serial(&json.pet)?,
                    order,
                }),
                result: result(&json.result)?,
            }
        }
        CreatureKind::ReleasePet => {
            let json: ReleasePetJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Creature(CreatureCmd::ReleasePet {
                    master: serial(&json.master)?,
                    pet: serial(&json.pet)?,
                }),
                result: result(&json.result)?,
            }
        }
        CreatureKind::Mount => {
            let json: MountJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Creature(CreatureCmd::Mount {
                    rider: serial(&json.rider)?,
                    mount: serial(&json.mount)?,
                }),
                result: result(&json.result)?,
            }
        }
        CreatureKind::Dismount => {
            let json: DismountJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Creature(CreatureCmd::Dismount {
                    rider: serial(&json.rider)?,
                }),
                result: result(&json.result)?,
            }
        }
        CreatureKind::SpawnCreature => {
            let json: SpawnCreatureJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let temper = temper_from_json(json.temper.as_deref(), "temper")
                .map_err(|err| context.wrap(err))?;
            let stats = json
                .stats
                .map(CreatureStatsJson::into_stats)
                .transpose()
                .map_err(|err| context.error(err))?;
            CommandRecord {
                command: GameCommand::Creature(CreatureCmd::SpawnCreature {
                    name: json.name,
                    key: rule_keys::optional(json.key.as_deref(), context)?,
                    body: json.body,
                    hue: json.hue,
                    facet,
                    at: json.at.into(),
                    home: json.home.into(),
                    range: json.range,
                    temper,
                    stats,
                }),
                result: result(&json.result)?,
            }
        }
        CreatureKind::SpawnNpc => {
            let json: SpawnNpcJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let outfit = json
                .outfit
                .into_iter()
                .map(|worn| {
                    Layer::from_wire(worn.layer)
                        .map(|layer| WornLook {
                            layer,
                            graphic: worn.graphic,
                            hue: worn.hue,
                        })
                        .ok_or_else(|| context.error(format_args!("unknown layer {}", worn.layer)))
                })
                .collect::<Result<_, _>>()?;
            CommandRecord {
                command: GameCommand::Creature(CreatureCmd::SpawnNpc {
                    name: json.name,
                    key: rule_keys::optional(json.key.as_deref(), context)?,
                    body: json.body,
                    hue: json.hue,
                    facet,
                    at: json.at.into(),
                    home: json.home.into(),
                    range: json.range,
                    outfit,
                }),
                result: result(&json.result)?,
            }
        }
        CreatureKind::StablePet => {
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
            let command = GameCommand::Creature(CreatureCmd::StablePet {
                master: serial(&json.master)?,
                pet: serial(&json.pet)?,
                keeper: serial(&json.keeper)?,
                cost_stones: json.cost_stones,
                paid,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        CreatureKind::ClaimPet => {
            let json: ClaimPetJson = parse_payload(payload, context)?;
            let command = GameCommand::Creature(CreatureCmd::ClaimPet {
                master: serial(&json.master)?,
                pet: serial(&json.pet)?,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        CreatureKind::RenamePet => {
            let json: RenamePetJson = parse_payload(payload, context)?;
            let command = GameCommand::Creature(CreatureCmd::RenamePet {
                master: serial(&json.master)?,
                pet: serial(&json.pet)?,
                name: json.name,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
    })
}
