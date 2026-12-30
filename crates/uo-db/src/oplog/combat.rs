//! Op-log JSON of the commands of fighting (RFC-0023, RFC-0029, RFC-0033 §6): war mode, blows,
//! poison, knockouts, executions and murders.

use super::*;
use uo_ecsr::CombatCmd;
use uo_types::Serial;

/// The stored code of each [`CombatCmd`] in `ops.kind`: on-disk format, never renumbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CombatKind {
    SetWarMode = 103,
    Attack = 113,
    Strike = 114,
    Resurrect = 115,
    CountMurder = 200,
    Poison = 270,
    PoisonDamage = 271,
    CurePoison = 272,
    Hurt = 273,
    KnockoutMobile = 300,
    ReviveDowned = 301,
    ExecuteDowned = 302,
    RecoverKnockoutCharge = 303,
}

impl CombatKind {
    pub(super) const fn of(command: &CombatCmd) -> Self {
        match command {
            CombatCmd::SetWarMode { .. } => Self::SetWarMode,
            CombatCmd::Attack { .. } => Self::Attack,
            CombatCmd::Strike { .. } => Self::Strike,
            CombatCmd::Resurrect { .. } => Self::Resurrect,
            CombatCmd::CountMurder { .. } => Self::CountMurder,
            CombatCmd::Poison { .. } => Self::Poison,
            CombatCmd::PoisonDamage { .. } => Self::PoisonDamage,
            CombatCmd::CurePoison { .. } => Self::CurePoison,
            CombatCmd::Hurt { .. } => Self::Hurt,
            CombatCmd::KnockoutMobile { .. } => Self::KnockoutMobile,
            CombatCmd::ReviveDowned { .. } => Self::ReviveDowned,
            CombatCmd::ExecuteDowned { .. } => Self::ExecuteDowned,
            CombatCmd::RecoverKnockoutCharge { .. } => Self::RecoverKnockoutCharge,
        }
    }

    pub(crate) const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            103 => Self::SetWarMode,
            113 => Self::Attack,
            114 => Self::Strike,
            115 => Self::Resurrect,
            200 => Self::CountMurder,
            270 => Self::Poison,
            271 => Self::PoisonDamage,
            272 => Self::CurePoison,
            273 => Self::Hurt,
            300 => Self::KnockoutMobile,
            301 => Self::ReviveDowned,
            302 => Self::ExecuteDowned,
            303 => Self::RecoverKnockoutCharge,
            _ => return None,
        })
    }
}

/// `{"mobile": "0x00000001", "war_mode": true, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetWarModeJson {
    mobile: String,
    war_mode: bool,
    result: String,
}

/// `{"mobile": "0x00000001", "target": "0x00000002", "result": "ok"}`; `target` is `null`
/// when the mobile stops fighting.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AttackJson {
    mobile: String,
    target: Option<String>,
    result: String,
}

/// `{"attacker": "0x00000001", "defender": "0x00000002", "damage": 5, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StrikeJson {
    attacker: String,
    defender: String,
    damage: u16,
    result: String,
}

/// `{"mobile": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResurrectJson {
    mobile: String,
    result: String,
}

/// `{"murderer": "0x00000001", "victim": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CountMurderJson {
    murderer: String,
    victim: String,
    result: String,
}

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

/// `{"actor": "0x00000001", "mobile": "0x00000002", "level": 1, "result": "ok"}`; `level`
/// is 0 (lesser) through 4 (lethal).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PoisonJson {
    actor: String,
    mobile: String,
    level: u8,
    result: String,
}

/// `{"mobile": "0x00000001", "damage": 4, "source": "0x00000024", "result": "ok"}`; no `source`
/// when nobody known poisoned it, and in every log from before RFC-0043.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PoisonDamageJson {
    mobile: String,
    damage: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    result: String,
}

/// `{"actor": "0x00000001", "mobile": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CurePoisonJson {
    actor: String,
    mobile: String,
    result: String,
}

/// `{"mobile": "0x00000001", "damage": 4, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HurtJson {
    mobile: String,
    damage: u16,
    result: String,
}

pub(super) fn encode(command: &CombatCmd, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        CombatCmd::SetWarMode { mobile, war_mode } => serde_json::to_vec(&SetWarModeJson {
            mobile: mobile.to_string(),
            war_mode: *war_mode,
            result,
        }),
        CombatCmd::Attack { mobile, target } => serde_json::to_vec(&AttackJson {
            mobile: mobile.to_string(),
            target: target.map(|target| target.to_string()),
            result,
        }),
        CombatCmd::Strike {
            attacker,
            defender,
            damage,
        } => serde_json::to_vec(&StrikeJson {
            attacker: attacker.to_string(),
            defender: defender.to_string(),
            damage: *damage,
            result,
        }),
        CombatCmd::Resurrect { mobile } => serde_json::to_vec(&ResurrectJson {
            mobile: mobile.to_string(),
            result,
        }),
        CombatCmd::CountMurder { murderer, victim } => serde_json::to_vec(&CountMurderJson {
            murderer: murderer.to_string(),
            victim: victim.to_string(),
            result,
        }),
        CombatCmd::KnockoutMobile {
            mobile,
            attacker,
            wake_tick,
        } => serde_json::to_vec(&KnockoutMobileJson {
            mobile: mobile.to_string(),
            attacker: attacker.map(|serial| serial.to_string()),
            wake_tick: *wake_tick,
            result,
        }),
        CombatCmd::ReviveDowned { mobile, rescuer } => serde_json::to_vec(&ReviveDownedJson {
            mobile: mobile.to_string(),
            rescuer: rescuer.to_string(),
            result,
        }),
        CombatCmd::ExecuteDowned { attacker, victim } => serde_json::to_vec(&ExecuteDownedJson {
            attacker: attacker.to_string(),
            victim: victim.to_string(),
            result,
        }),
        CombatCmd::RecoverKnockoutCharge {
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
        CombatCmd::Poison {
            actor,
            mobile,
            level,
        } => serde_json::to_vec(&PoisonJson {
            actor: actor.to_string(),
            mobile: mobile.to_string(),
            level: *level,
            result,
        }),
        CombatCmd::PoisonDamage {
            mobile,
            damage,
            source,
        } => serde_json::to_vec(&PoisonDamageJson {
            mobile: mobile.to_string(),
            damage: *damage,
            source: source.map(|source| source.to_string()),
            result,
        }),
        CombatCmd::Hurt { mobile, damage } => serde_json::to_vec(&HurtJson {
            mobile: mobile.to_string(),
            damage: *damage,
            result,
        }),
        CombatCmd::CurePoison { actor, mobile } => serde_json::to_vec(&CurePoisonJson {
            actor: actor.to_string(),
            mobile: mobile.to_string(),
            result,
        }),
    }
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: CombatKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let result = |code: &str| kind::parse_result(code, context);
    Ok(match kind {
        CombatKind::SetWarMode => {
            let json: SetWarModeJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::SetWarMode {
                    mobile: serial(&json.mobile)?,
                    war_mode: json.war_mode,
                }),
                result: result(&json.result)?,
            }
        }
        CombatKind::Attack => {
            let json: AttackJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::Attack {
                    mobile: serial(&json.mobile)?,
                    target: json.target.as_deref().map(serial).transpose()?,
                }),
                result: result(&json.result)?,
            }
        }
        CombatKind::Strike => {
            let json: StrikeJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::Strike {
                    attacker: serial(&json.attacker)?,
                    defender: serial(&json.defender)?,
                    damage: json.damage,
                }),
                result: result(&json.result)?,
            }
        }
        CombatKind::Resurrect => {
            let json: ResurrectJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::Resurrect {
                    mobile: serial(&json.mobile)?,
                }),
                result: result(&json.result)?,
            }
        }
        CombatKind::CountMurder => {
            let json: CountMurderJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::CountMurder {
                    murderer: serial(&json.murderer)?,
                    victim: serial(&json.victim)?,
                }),
                result: result(&json.result)?,
            }
        }
        CombatKind::KnockoutMobile => {
            let json: KnockoutMobileJson = parse_payload(payload, context)?;
            let attacker: Option<Serial> = json.attacker.as_deref().map(serial).transpose()?;
            let command = GameCommand::Combat(CombatCmd::KnockoutMobile {
                mobile: serial(&json.mobile)?,
                attacker,
                wake_tick: json.wake_tick,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        CombatKind::ReviveDowned => {
            let json: ReviveDownedJson = parse_payload(payload, context)?;
            let command = GameCommand::Combat(CombatCmd::ReviveDowned {
                mobile: serial(&json.mobile)?,
                rescuer: serial(&json.rescuer)?,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        CombatKind::ExecuteDowned => {
            let json: ExecuteDownedJson = parse_payload(payload, context)?;
            let command = GameCommand::Combat(CombatCmd::ExecuteDowned {
                attacker: serial(&json.attacker)?,
                victim: serial(&json.victim)?,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        CombatKind::RecoverKnockoutCharge => {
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
            let command = GameCommand::Combat(CombatCmd::RecoverKnockoutCharge {
                mobile: serial(&json.mobile)?,
                cost_stones: json.cost_stones,
                paid,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        CombatKind::Poison => {
            let json: PoisonJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::Poison {
                    actor: serial(&json.actor)?,
                    mobile: serial(&json.mobile)?,
                    level: json.level,
                }),
                result: result(&json.result)?,
            }
        }
        CombatKind::PoisonDamage => {
            let json: PoisonDamageJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::PoisonDamage {
                    mobile: serial(&json.mobile)?,
                    damage: json.damage,
                    source: json.source.as_deref().map(serial).transpose()?,
                }),
                result: result(&json.result)?,
            }
        }
        CombatKind::Hurt => {
            let json: HurtJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::Hurt {
                    mobile: serial(&json.mobile)?,
                    damage: json.damage,
                }),
                result: result(&json.result)?,
            }
        }
        CombatKind::CurePoison => {
            let json: CurePoisonJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Combat(CombatCmd::CurePoison {
                    actor: serial(&json.actor)?,
                    mobile: serial(&json.mobile)?,
                }),
                result: result(&json.result)?,
            }
        }
    })
}
