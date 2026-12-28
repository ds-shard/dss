//! Rebuilds a command record from its op-log row (RFC-0008 phase 3): one arm per command,
//! the counterpart of `encode.rs`.

use super::*;

/// Rebuilds the command record stored with `kind` and `payload`.
pub(super) fn decode_command(
    kind: i64,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let kind = CommandKind::from_code(kind)
        .ok_or_else(|| context.error(format_args!("unknown op kind {kind}")))?;
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let result = |code: &str| kind::parse_result(code, context);
    Ok(match kind {
        CommandKind::EnterWorld => {
            let json: EnterWorldJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::EnterWorld { name: json.name },
                result: result(&json.result)?,
            }
        }
        CommandKind::LeaveWorld => {
            let json: LeaveWorldJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::LeaveWorld {
                    mobile: serial(&json.mobile)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Move => {
            let json: MoveJson = parse_payload(payload, context)?;
            if json.direction > Direction::FACING_MASK {
                return Err(context.error(format_args!("unknown direction {}", json.direction)));
            }
            CommandRecord {
                command: GameCommand::Move {
                    mobile: serial(&json.mobile)?,
                    direction: Direction::from_wire(json.direction).0,
                    running: json.running,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetWarMode => {
            let json: SetWarModeJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::SetWarMode {
                    mobile: serial(&json.mobile)?,
                    war_mode: json.war_mode,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Attack => {
            let json: AttackJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Attack {
                    mobile: serial(&json.mobile)?,
                    target: json.target.as_deref().map(serial).transpose()?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Strike => {
            let json: StrikeJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Strike {
                    attacker: serial(&json.attacker)?,
                    defender: serial(&json.defender)?,
                    damage: json.damage,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Resurrect => {
            let json: ResurrectJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Resurrect {
                    mobile: serial(&json.mobile)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Teleport => {
            let json: TeleportJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            CommandRecord {
                command: GameCommand::Teleport {
                    mobile: serial(&json.mobile)?,
                    facet,
                    to: json.to.into(),
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnItemIn => {
            let json: SpawnItemInJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::SpawnItemIn {
                    item_type: json.item_type,
                    container: serial(&json.container)?,
                    at: json.at.into(),
                    amount: json.amount,
                    hue: json.hue,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::CountMurder => {
            let json: CountMurderJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::CountMurder {
                    murderer: serial(&json.murderer)?,
                    victim: serial(&json.victim)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DespawnCreature => {
            let json: DespawnCreatureJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::DespawnCreature {
                    mobile: serial(&json.mobile)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Tame => {
            let json: TameJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Tame {
                    tamer: serial(&json.tamer)?,
                    creature: serial(&json.creature)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::OrderPet => {
            let json: OrderPetJson = parse_payload(payload, context)?;
            let target = json.target.as_deref().map(serial).transpose()?;
            let order = PetOrder::from_parts(&json.order, target).ok_or_else(|| {
                context.error(format_args!(
                    "pet order {:?} with target {target:?}",
                    json.order
                ))
            })?;
            CommandRecord {
                command: GameCommand::OrderPet {
                    master: serial(&json.master)?,
                    pet: serial(&json.pet)?,
                    order,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::ReleasePet => {
            let json: ReleasePetJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::ReleasePet {
                    master: serial(&json.master)?,
                    pet: serial(&json.pet)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Mount => {
            let json: MountJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Mount {
                    rider: serial(&json.rider)?,
                    mount: serial(&json.mount)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Dismount => {
            let json: DismountJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Dismount {
                    rider: serial(&json.rider)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DecayCorpse => {
            let json: DecayCorpseJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::DecayCorpse {
                    item: serial(&json.item)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Regenerate => {
            let json: RegenerateJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Regenerate {
                    mobile: serial(&json.mobile)?,
                    hits: json.hits,
                    stam: json.stam,
                    mana: json.mana,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Buy => {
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
                command: GameCommand::Buy {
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
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Gather => {
            let json: GatherJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Gather {
                    mobile: serial(&json.mobile)?,
                    item_type: json.item_type,
                    amount: json.amount,
                    into: serial(&json.into)?,
                    joins: json.joins.as_deref().map(serial).transpose()?,
                    at: json.at.into(),
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Sell => {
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
                command: GameCommand::Sell {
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
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Trade => {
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
                command: GameCommand::Trade {
                    first: side(&json.first)?,
                    second: side(&json.second)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Craft => {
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
                command: GameCommand::Craft {
                    mobile: serial(&json.mobile)?,
                    used,
                    made,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Tire => {
            let json: TireJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Tire {
                    mobile: serial(&json.mobile)?,
                    stam: json.stam,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::CreateCharacter => {
            let json: CreateCharacterJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::CreateCharacter {
                    account: json.account,
                    slot: json.slot,
                    name: json.name,
                    look: json
                        .look
                        .map(CharacterLookJson::into_look)
                        .transpose()
                        .map_err(|err| context.error(err))?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetSkillLock => {
            let json: SetSkillLockJson = parse_payload(payload, context)?;
            let lock = SkillLock::from_wire(json.lock)
                .ok_or_else(|| context.error(format_args!("unknown skill lock {}", json.lock)))?;
            CommandRecord {
                command: GameCommand::SetSkillLock {
                    mobile: serial(&json.mobile)?,
                    skill: skill_from_keys(json.id, json.skill)
                        .map_err(|err| context.error(err))?,
                    lock,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnCreature => {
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
                command: GameCommand::SpawnCreature {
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
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnNpc => {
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
                command: GameCommand::SpawnNpc {
                    name: json.name,
                    key: rule_keys::optional(json.key.as_deref(), context)?,
                    body: json.body,
                    hue: json.hue,
                    facet,
                    at: json.at.into(),
                    home: json.home.into(),
                    range: json.range,
                    outfit,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DefineItemType => {
            let json: DefineItemTypeJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::DefineItemType {
                    item_type: json.item_type,
                    name: json.name,
                    graphic: json.graphic,
                    hue: json.hue,
                    weight: json.weight,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnItem => {
            let json: SpawnItemJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            CommandRecord {
                command: GameCommand::SpawnItem {
                    item_type: json.item_type,
                    facet,
                    at: json.at.into(),
                    amount: json.amount,
                    hue: json.hue,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::GiveWornItem => {
            let json: GiveWornItemJson = parse_payload(payload, context)?;
            let layer = Layer::from_wire(json.layer)
                .ok_or_else(|| context.error(format_args!("unknown layer {}", json.layer)))?;
            CommandRecord {
                command: GameCommand::GiveWornItem {
                    mobile: serial(&json.mobile)?,
                    layer,
                    graphic: json.graphic,
                    hue: json.hue,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::LogIn
        | CommandKind::LogOut
        | CommandKind::DeleteCharacter
        | CommandKind::ReturnHeldItem => {
            let json: LeaveWorldJson = parse_payload(payload, context)?;
            let mobile = serial(&json.mobile)?;
            CommandRecord {
                command: match kind {
                    CommandKind::LogIn => GameCommand::LogIn { mobile },
                    CommandKind::LogOut => GameCommand::LogOut { mobile },
                    CommandKind::ReturnHeldItem => GameCommand::ReturnHeldItem { mobile },
                    _ => GameCommand::DeleteCharacter { mobile },
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::GainSkill => {
            let json: GainSkillJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::GainSkill {
                    mobile: serial(&json.mobile)?,
                    skill: skill_from_keys(json.id, json.skill)
                        .map_err(|err| context.error(err))?,
                    amount: json.amount,
                    lower: json.lower,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DecaySkill => {
            let json: DecaySkillJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::DecaySkill {
                    mobile: serial(&json.mobile)?,
                    skill: skill_from_keys(json.id, json.skill)
                        .map_err(|err| context.error(err))?,
                    amount: json.amount,
                    floor: json.floor,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetStatLock => {
            let json: SetStatLockJson = parse_payload(payload, context)?;
            let stat = Stat::from_wire(json.stat)
                .ok_or_else(|| context.error(format_args!("unknown stat {}", json.stat)))?;
            let lock = SkillLock::from_wire(json.lock)
                .ok_or_else(|| context.error(format_args!("unknown stat lock {}", json.lock)))?;
            CommandRecord {
                command: GameCommand::SetStatLock {
                    mobile: serial(&json.mobile)?,
                    stat,
                    lock,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::GainStat => {
            let json: GainStatJson = parse_payload(payload, context)?;
            let stat = Stat::from_wire(json.stat)
                .ok_or_else(|| context.error(format_args!("unknown stat {}", json.stat)))?;
            CommandRecord {
                command: GameCommand::GainStat {
                    mobile: serial(&json.mobile)?,
                    stat,
                    atrophy: json.atrophy,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Restore => {
            let json: RestoreJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Restore {
                    actor: serial(&json.actor)?,
                    patient: serial(&json.patient)?,
                    hits: json.hits,
                    stam: json.stam,
                    mana: json.mana,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::GrowHungry | CommandKind::Reveal => {
            let json: GrowHungryJson = parse_payload(payload, context)?;
            let mobile = serial(&json.mobile)?;
            CommandRecord {
                command: if kind == CommandKind::Reveal {
                    GameCommand::Reveal { mobile }
                } else {
                    GameCommand::GrowHungry { mobile }
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Hide => {
            let json: HideJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Hide {
                    mobile: serial(&json.mobile)?,
                    stealth_steps: json.stealth_steps,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::ApplyStimulus => {
            let json: ApplyStimulusJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let kind = StimulusKind::parse(&json.kind)
                .ok_or_else(|| context.error(format_args!("unknown stimulus {:?}", json.kind)))?;
            let target = json.target.as_deref().map(serial).transpose()?;
            CommandRecord {
                command: GameCommand::ApplyStimulus {
                    facet,
                    at: json.at.into(),
                    radius: json.radius,
                    target,
                    kind,
                    intensity: json.intensity,
                    tick: json.tick,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::StepChemistryTick => {
            let json: StepChemistryTickJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::StepChemistryTick { tick: json.tick },
                result: result(&json.result)?,
            }
        }
        CommandKind::PlaceTerrainMark => {
            let json: PlaceTerrainMarkJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let mark_kind = mark_kind_from_name(&json.mark_kind).ok_or_else(|| {
                context.error(format_args!("unknown mark kind {:?}", json.mark_kind))
            })?;
            if json.intensity > MATERIAL_SCALE_MAX {
                return Err(context.error(format_args!(
                    "mark intensity {} exceeds {MATERIAL_SCALE_MAX}",
                    json.intensity
                )));
            }
            CommandRecord {
                command: GameCommand::PlaceTerrainMark {
                    facet,
                    at: json.at.into(),
                    mark_kind,
                    intensity: json.intensity,
                    created_tick: json.created_tick,
                    decay_ticks: json.decay_ticks,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DefineMaterialPrefab => {
            let json: DefineMaterialPrefabJson = parse_payload(payload, context)?;
            let props = json
                .props
                .into_props(&context.to_string())
                .map_err(|err| context.wrap(err))?;
            CommandRecord {
                command: GameCommand::DefineMaterialPrefab {
                    name: json.name,
                    display_name: json.display_name,
                    graphic: json.graphic,
                    hue: json.hue,
                    weight: json.weight,
                    props,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnCollective => {
            let json: SpawnCollectiveJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::SpawnCollective {
                    name: json.name,
                    kind: json.kind,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::LiftItem => {
            let json: LiftItemJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::LiftItem {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    amount: json.amount,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnCrisis => {
            let json: SpawnCrisisJson = parse_payload(payload, context)?;
            let facet = json
                .facet
                .map(|id| {
                    Facet::from_id(id)
                        .ok_or_else(|| context.error(format_args!("unknown facet {id}")))
                })
                .transpose()?;
            let stage = crisis_stage_from_storage(&json.stage).ok_or_else(|| {
                context.error(format_args!("unknown crisis stage {:?}", json.stage))
            })?;
            CommandRecord {
                command: GameCommand::SpawnCrisis {
                    name: json.name,
                    facet,
                    center: json.center.into(),
                    radius: json.radius,
                    intensity: json.intensity,
                    stage,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetSocialRelation => {
            let json: SetSocialRelationJson = parse_payload(payload, context)?;
            let subject = serial(&json.subject)?;
            let target = serial(&json.target)?;
            let relation = match json.relation.as_str() {
                "Knows" if json.score.is_none() && json.amount.is_none() && json.role.is_none() => {
                    SocialRelation::Knows
                }
                "Opinion" if json.amount.is_none() && json.role.is_none() => {
                    let score = json
                        .score
                        .ok_or_else(|| context.error("Opinion command missing score"))?;
                    SocialRelation::Opinion(score)
                }
                "Owes" if json.score.is_none() && json.role.is_none() => {
                    let amount = json
                        .amount
                        .ok_or_else(|| context.error("Owes command missing amount"))?;
                    SocialRelation::Owes(amount)
                }
                "KnownMurders" if json.score.is_none() && json.role.is_none() => {
                    let count = json
                        .amount
                        .and_then(|amount| u16::try_from(amount).ok())
                        .ok_or_else(|| {
                            context.error("KnownMurders command without a count that fits")
                        })?;
                    SocialRelation::KnownMurders(count)
                }
                "TradesWith"
                    if json.score.is_none() && json.amount.is_none() && json.role.is_none() =>
                {
                    SocialRelation::TradesWith
                }
                "CollectiveMember" if json.score.is_none() && json.amount.is_none() => {
                    let role_name = json
                        .role
                        .as_deref()
                        .ok_or_else(|| context.error("CollectiveMember command missing role"))?;
                    let role = collective_role_from_storage(role_name).ok_or_else(|| {
                        context.error(format_args!("unknown collective role {role_name:?}"))
                    })?;
                    SocialRelation::CollectiveMember(role)
                }
                "HostileTo"
                    if json.score.is_none() && json.amount.is_none() && json.role.is_none() =>
                {
                    SocialRelation::HostileTo
                }
                "AlliedWith"
                    if json.score.is_none() && json.amount.is_none() && json.role.is_none() =>
                {
                    SocialRelation::AlliedWith
                }
                _ => {
                    return Err(context.error(format_args!(
                        "invalid social relation {:?} with mismatched payload",
                        json.relation
                    )));
                }
            };
            CommandRecord {
                command: GameCommand::SetSocialRelation {
                    subject,
                    target,
                    relation,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DropItem => {
            let json: DropItemJson = parse_payload(payload, context)?;
            let target = match json.target {
                DropTargetJson::Ground { facet, pos } => DropTarget::Ground {
                    facet: Facet::from_id(facet)
                        .ok_or_else(|| context.error(format_args!("unknown facet {facet}")))?,
                    pos: pos.into(),
                },
                DropTargetJson::Container { container, pos } => DropTarget::Container {
                    container: serial(&container)?,
                    pos: pos.map(Into::into),
                },
                DropTargetJson::Stack { stack } => DropTarget::Stack {
                    stack: serial(&stack)?,
                },
            };
            CommandRecord {
                command: GameCommand::DropItem {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    target,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::RemoveSocialRelation => {
            let json: RemoveSocialRelationJson = parse_payload(payload, context)?;
            let rel_kind = RelationKind::parse(&json.relation).ok_or_else(|| {
                context.error(format_args!("unknown relation kind {:?}", json.relation))
            })?;
            CommandRecord {
                command: GameCommand::RemoveSocialRelation {
                    subject: serial(&json.subject)?,
                    target: serial(&json.target)?,
                    kind: rel_kind,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::EquipItem => {
            let json: EquipItemJson = parse_payload(payload, context)?;
            let layer = Layer::from_wire(json.layer)
                .ok_or_else(|| context.error(format_args!("unknown layer {}", json.layer)))?;
            CommandRecord {
                command: GameCommand::EquipItem {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    wearer: serial(&json.wearer)?,
                    layer,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetCrisisStage => {
            let json: SetCrisisStageJson = parse_payload(payload, context)?;
            let stage = crisis_stage_from_storage(&json.stage).ok_or_else(|| {
                context.error(format_args!("unknown crisis stage {:?}", json.stage))
            })?;
            CommandRecord {
                command: GameCommand::SetCrisisStage {
                    crisis: serial(&json.crisis)?,
                    stage,
                    intensity: json.intensity,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::RecomputeCollectiveAggregates => {
            let json: RecomputeCollectiveAggregatesJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::RecomputeCollectiveAggregates {
                    collective: serial(&json.collective)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::AssignMind => {
            let json: AssignMindJson = parse_payload(payload, context)?;
            let tier = mind_tier_from_storage(&json.tier)
                .ok_or_else(|| context.error(format_args!("unknown mind tier {:?}", json.tier)))?;
            CommandRecord {
                command: GameCommand::AssignMind {
                    mobile: serial(&json.mobile)?,
                    tier,
                    budget: json.budget,
                    plan_due_tick: json.plan_due_tick,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetMindTier => {
            let json: SetMindTierJson = parse_payload(payload, context)?;
            let new_tier = mind_tier_from_storage(&json.new_tier).ok_or_else(|| {
                context.error(format_args!("unknown mind tier {:?}", json.new_tier))
            })?;
            CommandRecord {
                command: GameCommand::SetMindTier {
                    mobile: serial(&json.mobile)?,
                    new_tier,
                    reason: json.reason,
                    diegetic_signifier: json.diegetic_signifier,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::MindAct => {
            let json: MindActJson = parse_payload(payload, context)?;
            let action = match json.action {
                MindActionJson::AdjustOpinion { target, delta } => MindAction::AdjustOpinion {
                    target: serial(&target)?,
                    delta,
                },
                MindActionJson::SetTrade { target } => MindAction::SetTrade {
                    target: serial(&target)?,
                },
                MindActionJson::AdvanceCrisis { crisis, stage } => {
                    let stage = crisis_stage_from_storage(&stage).ok_or_else(|| {
                        context.error(format_args!("unknown crisis stage {stage:?}"))
                    })?;
                    MindAction::AdvanceCrisis {
                        crisis: serial(&crisis)?,
                        stage,
                    }
                }
                MindActionJson::Proclaim { text } => MindAction::Proclaim { text },
                MindActionJson::AdjustRenown { target, delta } => MindAction::AdjustRenown {
                    target: serial(&target)?,
                    delta,
                },
                MindActionJson::StepToward { direction, running } => {
                    if direction > Direction::FACING_MASK {
                        return Err(context.error(format_args!("unknown direction {direction}")));
                    }
                    MindAction::StepToward {
                        direction: Direction::from_wire(direction).0,
                        running,
                    }
                }
                MindActionJson::Address { to, line } => MindAction::Address {
                    to: serial(&to)?,
                    line,
                },
            };
            let cause = CausalRecord {
                provider: json.cause.provider,
                release: json.cause.release,
                question: json.cause.question,
                digest_hash: json.cause.digest_hash,
                distribution: json
                    .cause
                    .distribution
                    .into_iter()
                    .map(|d| (d.label, d.bps))
                    .collect(),
                summary: json.cause.summary,
                diegetic_signifier: json.cause.diegetic_signifier,
            };
            CommandRecord {
                command: GameCommand::MindAct {
                    mobile: serial(&json.mobile)?,
                    based_on_tick: json.based_on_tick,
                    action,
                    cause,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::RecordChronicle => {
            let json: RecordChronicleJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            CommandRecord {
                command: GameCommand::RecordChronicle {
                    chronicler: serial(&json.chronicler)?,
                    facet,
                    at: json.at.into(),
                    title: json.title,
                    body: json.body,
                    source_op_id: json.source_op_id,
                },
                result: result(&json.result)?,
            }
        }
        kind @ (CommandKind::IssueDocument
        | CommandKind::SealDocument
        | CommandKind::BreakSeal
        | CommandKind::DestroyDocument
        | CommandKind::ForgeDocument
        | CommandKind::VerifyClaim) => documents::decode(kind, payload, context)?,
        kind @ (CommandKind::ConsumeItem | CommandKind::Eat | CommandKind::DrinkMiasmaAntidote) => {
            consumption::decode(kind, payload, context)?
        }
        kind @ (CommandKind::Poison | CommandKind::PoisonDamage | CommandKind::CurePoison) => {
            poison::decode(kind, payload, context)?
        }
        kind @ (CommandKind::StablePet | CommandKind::ClaimPet | CommandKind::RenamePet) => {
            stables::decode(kind, payload, context)?
        }
        kind @ (CommandKind::KnockoutMobile
        | CommandKind::ReviveDowned
        | CommandKind::ExecuteDowned
        | CommandKind::RecoverKnockoutCharge
        | CommandKind::RecordFirstKill
        | CommandKind::CountSpeciesKill
        | CommandKind::AwardAchievement
        | CommandKind::EnlistExplorer
        | CommandKind::RestoreSoulPower
        | CommandKind::SetResting) => explorers::decode(kind, payload, context)?,
        kind @ (CommandKind::StartLabyrinthCycle
        | CommandKind::SetPortalState
        | CommandKind::EnterPortal
        | CommandKind::ExpelFloor
        | CommandKind::OpenRift
        | CommandKind::CloseRift
        | CommandKind::OpenRiftExit
        | CommandKind::StandDescent
        | CommandKind::StandAscent
        | CommandKind::ClearFloor) => labyrinth::decode(kind, payload, context)?,
        kind @ (CommandKind::DefineEssence
        | CommandKind::DefineMagicStone
        | CommandKind::SpawnEssenceDrop
        | CommandKind::FadeEssence
        | CommandKind::AbsorbEssence
        | CommandKind::AdvanceEssenceTaming
        | CommandKind::RemoveEssence
        | CommandKind::CastEssenceActive
        | CommandKind::CastInnateActive
        | CommandKind::ChargeFragmentStone
        | CommandKind::InspectFragmentStone
        | CommandKind::AssessAnnualTax
        | CommandKind::PayTax
        | CommandKind::RepairGear) => essences::decode(kind, payload, context)?,
        kind @ (CommandKind::SpawnMirrorSpirit
        | CommandKind::EntangleEntities
        | CommandKind::SeverEntanglement
        | CommandKind::PerturbMirror
        | CommandKind::StepMirrorPhase) => mirror::decode(kind, payload, context)?,
        CommandKind::SetBodyScale
        | CommandKind::SetNarrowPassages
        | CommandKind::RaiseBarrier
        | CommandKind::HangDoors
        | CommandKind::SetDoor
        | CommandKind::ClearAway
        | CommandKind::SetFloorPlan => body_scale::decode(kind, payload, context)?,
        CommandKind::SetRuleKey => rule_keys::decode(kind, payload, context)?,
        CommandKind::RaiseStructure
        | CommandKind::SetWallPortal
        | CommandKind::StrikeWall
        | CommandKind::SettleAir
        | CommandKind::RepairWall
        | CommandKind::DemolishStructure
        | CommandKind::InjectCellAtmosphere
        | CommandKind::StepStructureAtmosphere
        | CommandKind::ApplyAtmosphereHazard => structures::decode(kind, payload, context)?,
        CommandKind::Tell => tales::decode(kind, payload, context)?,
        CommandKind::PerformAction => physical_verbs::decode(payload, context)?,
    })
}
