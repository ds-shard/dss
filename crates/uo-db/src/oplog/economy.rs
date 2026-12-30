//! Op-log JSON of the commands of the economy: vendors (RFC-0026), gathering and crafts
//! (RFC-0028), trade between players (RFC-0030), taxes and repairs (RFC-0033).

use super::*;
use uo_ecsr::EconomyCmd;

/// The stored code of each [`EconomyCmd`] in `ops.kind`: on-disk format, never renumbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EconomyKind {
    Buy = 191,
    Sell = 192,
    Gather = 240,
    Craft = 241,
    Trade = 250,
    AssessAnnualTax = 332,
    PayTax = 333,
    RepairGear = 334,
}

impl EconomyKind {
    pub(super) const fn of(command: &EconomyCmd) -> Self {
        match command {
            EconomyCmd::AssessAnnualTax { .. } => Self::AssessAnnualTax,
            EconomyCmd::PayTax { .. } => Self::PayTax,
            EconomyCmd::RepairGear { .. } => Self::RepairGear,
            EconomyCmd::Buy { .. } => Self::Buy,
            EconomyCmd::Gather { .. } => Self::Gather,
            EconomyCmd::Sell { .. } => Self::Sell,
            EconomyCmd::Craft { .. } => Self::Craft,
            EconomyCmd::Trade { .. } => Self::Trade,
        }
    }

    pub(crate) const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            191 => Self::Buy,
            192 => Self::Sell,
            240 => Self::Gather,
            241 => Self::Craft,
            250 => Self::Trade,
            332 => Self::AssessAnnualTax,
            333 => Self::PayTax,
            334 => Self::RepairGear,
            _ => return None,
        })
    }
}

/// `{"buyer": "0x00000001", "vendor": "0x00000002", "paid": [{"pile": "0x40000003", "amount":
/// 16}], "into": "0x40000001", "wares": [{"item_type": "Torch", "amount": 2, "at": {...}}],
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BuyJson {
    buyer: String,
    vendor: String,
    paid: Vec<UnitsTakenJson>,
    into: String,
    wares: Vec<NewStackJson>,
    result: String,
}

/// `{"seller": "0x00000001", "vendor": "0x00000002", "sold": [{"pile": "0x40000004", "amount":
/// 3}], "into": "0x40000001", "paid": [{"item_type": "GoldCoin", "amount": 12, "at": {...}}],
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SellJson {
    seller: String,
    vendor: String,
    sold: Vec<UnitsTakenJson>,
    into: String,
    paid: Vec<NewStackJson>,
    result: String,
}

/// `{"first": {"mobile": "0x00000001", "pack": "0x40000001", "gives": ["0x40000005"]},
/// "second": {...}, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TradeJson {
    first: TradeSideJson,
    second: TradeSideJson,
    result: String,
}

/// `{"item_type": "Torch", "amount": 2, "at": {"x": 60, "y": 80, "z": 0}}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NewStackJson {
    item_type: String,
    amount: u16,
    at: PointJson,
}

/// `{"mobile": "0x00000001", "item_type": "IronOre", "amount": 1, "into": "0x40000001",
/// "joins": "0x40000005", "at": {"x": 60, "y": 80, "z": 0}, "result": "ok"}` (`joins` is
/// omitted for a new stack)
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GatherJson {
    mobile: String,
    item_type: String,
    amount: u16,
    into: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    joins: Option<String>,
    at: PointJson,
    result: String,
}

/// `{"mobile": "0x00000001", "used": [{"pile": "0x40000003", "amount": 9}], "made":
/// {"item_type": "Stool", "into": "0x40000001", "at": {"x": 60, "y": 80, "z": 0}},
/// "result": "ok"}` (`made` is omitted for a failure)
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CraftJson {
    mobile: String,
    used: Vec<UnitsTakenJson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made: Option<ItemMadeJson>,
    result: String,
}

/// `{"item_type": "IronIngot", "amount": 4, "into": "0x40000001", "joins": "0x40000005",
/// "at": {"x": 60, "y": 80, "z": 0}}` (`amount` is omitted when it is one, `joins` when the
/// units make a new stack)
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemMadeJson {
    item_type: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    amount: u16,
    into: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    joins: Option<String>,
    at: PointJson,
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

pub(super) fn encode(command: &EconomyCmd, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        EconomyCmd::Buy {
            buyer,
            vendor,
            paid,
            into,
            wares,
        } => serde_json::to_vec(&BuyJson {
            buyer: buyer.to_string(),
            vendor: vendor.to_string(),
            paid: paid
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            into: into.to_string(),
            wares: wares
                .iter()
                .map(|ware| NewStackJson {
                    item_type: ware.item_type.clone(),
                    amount: ware.amount,
                    at: ware.at.into(),
                })
                .collect(),
            result,
        }),
        EconomyCmd::Gather {
            mobile,
            item_type,
            amount,
            into,
            joins,
            at,
        } => serde_json::to_vec(&GatherJson {
            mobile: mobile.to_string(),
            item_type: item_type.clone(),
            amount: *amount,
            into: into.to_string(),
            joins: joins.map(|stack| stack.to_string()),
            at: (*at).into(),
            result,
        }),
        EconomyCmd::Sell {
            seller,
            vendor,
            sold,
            into,
            paid,
        } => serde_json::to_vec(&SellJson {
            seller: seller.to_string(),
            vendor: vendor.to_string(),
            sold: sold
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            into: into.to_string(),
            paid: paid
                .iter()
                .map(|stack| NewStackJson {
                    item_type: stack.item_type.clone(),
                    amount: stack.amount,
                    at: stack.at.into(),
                })
                .collect(),
            result,
        }),
        EconomyCmd::Trade { first, second } => serde_json::to_vec(&TradeJson {
            first: first.into(),
            second: second.into(),
            result,
        }),
        EconomyCmd::Craft { mobile, used, made } => serde_json::to_vec(&CraftJson {
            mobile: mobile.to_string(),
            used: used
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            made: made.as_ref().map(|made| ItemMadeJson {
                item_type: made.item_type.clone(),
                amount: made.amount,
                into: made.into.to_string(),
                joins: made.joins.map(|stack| stack.to_string()),
                at: made.at.into(),
            }),
            result,
        }),
        EconomyCmd::AssessAnnualTax {
            polity,
            resident,
            amount,
        } => serde_json::to_vec(&AssessAnnualTaxJson {
            polity: polity.to_string(),
            resident: resident.to_string(),
            amount: *amount,
            result,
        }),
        EconomyCmd::RepairGear {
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
        EconomyCmd::PayTax {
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
    }
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: EconomyKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let result = |code: &str| kind::parse_result(code, context);
    Ok(match kind {
        EconomyKind::Buy => {
            let json: BuyJson = parse_payload(payload, context)?;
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
            CommandRecord {
                command: GameCommand::Economy(EconomyCmd::Buy {
                    buyer: serial(&json.buyer)?,
                    vendor: serial(&json.vendor)?,
                    paid,
                    into: serial(&json.into)?,
                    wares: json
                        .wares
                        .into_iter()
                        .map(|ware| NewStack {
                            item_type: ware.item_type,
                            amount: ware.amount,
                            at: ware.at.into(),
                        })
                        .collect(),
                }),
                result: result(&json.result)?,
            }
        }
        EconomyKind::Gather => {
            let json: GatherJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Economy(EconomyCmd::Gather {
                    mobile: serial(&json.mobile)?,
                    item_type: json.item_type,
                    amount: json.amount,
                    into: serial(&json.into)?,
                    joins: json.joins.as_deref().map(serial).transpose()?,
                    at: json.at.into(),
                }),
                result: result(&json.result)?,
            }
        }
        EconomyKind::Sell => {
            let json: SellJson = parse_payload(payload, context)?;
            let sold = json
                .sold
                .iter()
                .map(|taken| {
                    Ok(UnitsTaken {
                        pile: serial(&taken.pile)?,
                        amount: taken.amount,
                    })
                })
                .collect::<Result<_, DbError>>()?;
            CommandRecord {
                command: GameCommand::Economy(EconomyCmd::Sell {
                    seller: serial(&json.seller)?,
                    vendor: serial(&json.vendor)?,
                    sold,
                    into: serial(&json.into)?,
                    paid: json
                        .paid
                        .into_iter()
                        .map(|stack| NewStack {
                            item_type: stack.item_type,
                            amount: stack.amount,
                            at: stack.at.into(),
                        })
                        .collect(),
                }),
                result: result(&json.result)?,
            }
        }
        EconomyKind::Trade => {
            let json: TradeJson = parse_payload(payload, context)?;
            let side = |side: &TradeSideJson| -> Result<TradeSide, DbError> {
                Ok(TradeSide {
                    mobile: serial(&side.mobile)?,
                    pack: serial(&side.pack)?,
                    gives: side
                        .gives
                        .iter()
                        .map(|item| serial(item))
                        .collect::<Result<_, _>>()?,
                })
            };
            CommandRecord {
                command: GameCommand::Economy(EconomyCmd::Trade {
                    first: side(&json.first)?,
                    second: side(&json.second)?,
                }),
                result: result(&json.result)?,
            }
        }
        EconomyKind::Craft => {
            let json: CraftJson = parse_payload(payload, context)?;
            let used = json
                .used
                .iter()
                .map(|taken| {
                    Ok(UnitsTaken {
                        pile: serial(&taken.pile)?,
                        amount: taken.amount,
                    })
                })
                .collect::<Result<_, DbError>>()?;
            let made = json
                .made
                .map(|made| {
                    Ok::<_, DbError>(ItemMade {
                        item_type: made.item_type,
                        amount: made.amount,
                        into: serial(&made.into)?,
                        joins: made.joins.as_deref().map(serial).transpose()?,
                        at: made.at.into(),
                    })
                })
                .transpose()?;
            CommandRecord {
                command: GameCommand::Economy(EconomyCmd::Craft {
                    mobile: serial(&json.mobile)?,
                    used,
                    made,
                }),
                result: result(&json.result)?,
            }
        }
        EconomyKind::AssessAnnualTax => {
            let json: AssessAnnualTaxJson = parse_payload(payload, context)?;
            let command = GameCommand::Economy(EconomyCmd::AssessAnnualTax {
                polity: serial(&json.polity)?,
                resident: serial(&json.resident)?,
                amount: json.amount,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        EconomyKind::RepairGear => {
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
            let command = GameCommand::Economy(EconomyCmd::RepairGear {
                mobile: serial(&json.mobile)?,
                item: serial(&json.item)?,
                cost_stones: json.cost_stones,
                paid,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        EconomyKind::PayTax => {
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
            let command = GameCommand::Economy(EconomyCmd::PayTax {
                resident: serial(&json.resident)?,
                polity: serial(&json.polity)?,
                amount: json.amount,
                paid,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
    })
}
