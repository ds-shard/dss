//! The op-log JSON of every command record (RFC-0008 phase 3): one arm per command.

use super::*;

/// One `ops` row ready to insert.
pub(super) struct Row {
    pub(super) kind: i64,
    pub(super) payload: Vec<u8>,
    /// Whether the row is a fact caused by the command written just before it.
    pub(super) caused: bool,
}

impl Row {
    pub(super) fn fact(fact: &Fact, caused: bool) -> Result<Self, DbError> {
        Ok(Self {
            kind: OpKind::of(fact).code(),
            payload: encode_fact(fact)?,
            caused,
        })
    }

    pub(super) fn command(record: &CommandRecord) -> Result<Self, DbError> {
        Ok(Self {
            kind: CommandKind::of(&record.command).code(),
            payload: encode_command(record)?,
            caused: false,
        })
    }
}

/// The JSON payload of a command record, as stored in `ops.payload`.
pub(super) fn encode_command(record: &CommandRecord) -> Result<Vec<u8>, DbError> {
    let result = match record.result {
        Ok(()) => RESULT_OK.to_string(),
        Err(rejection) => rejection.as_str().to_string(),
    };
    let json = match &record.command {
        GameCommand::EnterWorld { name } => serde_json::to_vec(&EnterWorldJson {
            name: name.clone(),
            result,
        }),
        GameCommand::LeaveWorld { mobile } => serde_json::to_vec(&LeaveWorldJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::Move {
            mobile,
            direction,
            running,
        } => serde_json::to_vec(&MoveJson {
            mobile: mobile.to_string(),
            direction: *direction as u8,
            running: *running,
            result,
        }),
        GameCommand::SetWarMode { mobile, war_mode } => serde_json::to_vec(&SetWarModeJson {
            mobile: mobile.to_string(),
            war_mode: *war_mode,
            result,
        }),
        GameCommand::Attack { mobile, target } => serde_json::to_vec(&AttackJson {
            mobile: mobile.to_string(),
            target: target.map(|target| target.to_string()),
            result,
        }),
        GameCommand::Strike {
            attacker,
            defender,
            damage,
        } => serde_json::to_vec(&StrikeJson {
            attacker: attacker.to_string(),
            defender: defender.to_string(),
            damage: *damage,
            result,
        }),
        GameCommand::Resurrect { mobile } => serde_json::to_vec(&ResurrectJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::Teleport { mobile, facet, to } => serde_json::to_vec(&TeleportJson {
            mobile: mobile.to_string(),
            facet: facet.id(),
            to: (*to).into(),
            result,
        }),
        GameCommand::SpawnItemIn {
            item_type,
            container,
            at,
            amount,
            hue,
        } => serde_json::to_vec(&SpawnItemInJson {
            item_type: item_type.clone(),
            container: container.to_string(),
            at: (*at).into(),
            amount: *amount,
            hue: *hue,
            result,
        }),
        GameCommand::DecayCorpse { item } => serde_json::to_vec(&DecayCorpseJson {
            item: item.to_string(),
            result,
        }),
        GameCommand::CountMurder { murderer, victim } => serde_json::to_vec(&CountMurderJson {
            murderer: murderer.to_string(),
            victim: victim.to_string(),
            result,
        }),
        GameCommand::DespawnCreature { mobile } => serde_json::to_vec(&DespawnCreatureJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::Tame { tamer, creature } => serde_json::to_vec(&TameJson {
            tamer: tamer.to_string(),
            creature: creature.to_string(),
            result,
        }),
        GameCommand::OrderPet { master, pet, order } => serde_json::to_vec(&OrderPetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            order: order.as_str().to_string(),
            target: order.target().map(|target| target.to_string()),
            result,
        }),
        GameCommand::ReleasePet { master, pet } => serde_json::to_vec(&ReleasePetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            result,
        }),
        GameCommand::Mount { rider, mount } => serde_json::to_vec(&MountJson {
            rider: rider.to_string(),
            mount: mount.to_string(),
            result,
        }),
        GameCommand::Dismount { rider } => serde_json::to_vec(&DismountJson {
            rider: rider.to_string(),
            result,
        }),
        GameCommand::Poison {
            actor,
            mobile,
            level,
        } => serde_json::to_vec(&PoisonJson {
            actor: actor.to_string(),
            mobile: mobile.to_string(),
            level: *level,
            result,
        }),
        GameCommand::PoisonDamage { mobile, damage } => serde_json::to_vec(&PoisonDamageJson {
            mobile: mobile.to_string(),
            damage: *damage,
            result,
        }),
        GameCommand::CurePoison { actor, mobile } => serde_json::to_vec(&CurePoisonJson {
            actor: actor.to_string(),
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::Regenerate {
            mobile,
            hits,
            stam,
            mana,
        } => serde_json::to_vec(&RegenerateJson {
            mobile: mobile.to_string(),
            hits: *hits,
            stam: *stam,
            mana: *mana,
            result,
        }),
        GameCommand::Buy {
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
        GameCommand::Gather {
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
        GameCommand::Sell {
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
        GameCommand::Trade { first, second } => serde_json::to_vec(&TradeJson {
            first: first.into(),
            second: second.into(),
            result,
        }),
        GameCommand::Craft { mobile, used, made } => serde_json::to_vec(&CraftJson {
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
        GameCommand::Tire { mobile, stam } => serde_json::to_vec(&TireJson {
            mobile: mobile.to_string(),
            stam: *stam,
            result,
        }),
        GameCommand::CreateCharacter {
            account,
            slot,
            name,
            look,
        } => serde_json::to_vec(&CreateCharacterJson {
            account: *account,
            slot: *slot,
            name: name.clone(),
            look: look.as_ref().map(CharacterLookJson::from),
            result,
        }),
        GameCommand::SetSkillLock {
            mobile,
            skill,
            lock,
        } => serde_json::to_vec(&SetSkillLockJson {
            mobile: mobile.to_string(),
            skill: *skill,
            lock: lock.to_wire(),
            result,
        }),
        GameCommand::SpawnCreature {
            name,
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
        GameCommand::SpawnNpc {
            name,
            body,
            hue,
            facet,
            at,
            home,
            range,
            outfit,
        } => serde_json::to_vec(&SpawnNpcJson {
            name: name.clone(),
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
        GameCommand::DefineItemType {
            item_type,
            name,
            graphic,
            hue,
            weight,
        } => serde_json::to_vec(&DefineItemTypeJson {
            item_type: item_type.clone(),
            name: name.clone(),
            graphic: *graphic,
            hue: *hue,
            weight: *weight,
            result,
        }),
        GameCommand::SpawnItem {
            item_type,
            facet,
            at,
            amount,
            hue,
        } => serde_json::to_vec(&SpawnItemJson {
            item_type: item_type.clone(),
            facet: facet.id(),
            at: (*at).into(),
            amount: *amount,
            hue: *hue,
            result,
        }),
        GameCommand::GiveWornItem {
            mobile,
            layer,
            graphic,
            hue,
        } => serde_json::to_vec(&GiveWornItemJson {
            mobile: mobile.to_string(),
            layer: layer.to_wire(),
            graphic: *graphic,
            hue: *hue,
            result,
        }),
        // Same payload shape as `LeaveWorld`: a mobile and a result.
        GameCommand::LogIn { mobile }
        | GameCommand::LogOut { mobile }
        | GameCommand::DeleteCharacter { mobile }
        | GameCommand::ReturnHeldItem { mobile } => serde_json::to_vec(&LeaveWorldJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::SpawnMirrorSpirit {
            name,
            body,
            material_facet,
            mirror_facet,
            at,
            phase_hue,
            anchor_strength,
        } => serde_json::to_vec(&SpawnMirrorSpiritJson {
            name: name.clone(),
            body: *body,
            material_facet: material_facet.id(),
            mirror_facet: mirror_facet.id(),
            at: (*at).into(),
            phase_hue: *phase_hue,
            anchor_strength: *anchor_strength,
            result,
        }),
        GameCommand::EntangleEntities { a, b } | GameCommand::SeverEntanglement { a, b } => {
            serde_json::to_vec(&EntanglePairJson {
                a: a.to_string(),
                b: b.to_string(),
                result,
            })
        }
        GameCommand::PerturbMirror {
            anchor,
            intensity,
            reason,
        } => serde_json::to_vec(&PerturbMirrorJson {
            anchor: anchor.to_string(),
            intensity: *intensity,
            reason: reason.clone(),
            result,
        }),
        GameCommand::GainSkill {
            mobile,
            skill,
            amount,
            lower,
        } => serde_json::to_vec(&GainSkillJson {
            mobile: mobile.to_string(),
            skill: *skill,
            amount: *amount,
            lower: *lower,
            result,
        }),
        GameCommand::SetStatLock { mobile, stat, lock } => serde_json::to_vec(&SetStatLockJson {
            mobile: mobile.to_string(),
            stat: stat.to_wire(),
            lock: lock.to_wire(),
            result,
        }),
        GameCommand::GainStat {
            mobile,
            stat,
            atrophy,
        } => serde_json::to_vec(&GainStatJson {
            mobile: mobile.to_string(),
            stat: stat.to_wire(),
            atrophy: *atrophy,
            result,
        }),
        GameCommand::ConsumeItem { mobile, item } => serde_json::to_vec(&ConsumeItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            result,
        }),
        GameCommand::Restore {
            actor,
            patient,
            hits,
            stam,
            mana,
        } => serde_json::to_vec(&RestoreJson {
            actor: actor.to_string(),
            patient: patient.to_string(),
            hits: *hits,
            stam: *stam,
            mana: *mana,
            result,
        }),
        GameCommand::Eat {
            mobile,
            item,
            fill,
            stam,
        } => serde_json::to_vec(&EatJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            fill: *fill,
            stam: *stam,
            result,
        }),
        GameCommand::GrowHungry { mobile } | GameCommand::Reveal { mobile } => {
            serde_json::to_vec(&GrowHungryJson {
                mobile: mobile.to_string(),
                result,
            })
        }
        GameCommand::Hide {
            mobile,
            stealth_steps,
        } => serde_json::to_vec(&HideJson {
            mobile: mobile.to_string(),
            stealth_steps: *stealth_steps,
            result,
        }),
        GameCommand::StepMirrorPhase { decay } => serde_json::to_vec(&StepMirrorPhaseJson {
            decay: *decay,
            result,
        }),
        GameCommand::ApplyStimulus {
            facet,
            at,
            radius,
            target,
            kind,
            intensity,
            tick,
        } => serde_json::to_vec(&ApplyStimulusJson {
            facet: facet.id(),
            at: (*at).into(),
            radius: *radius,
            target: target.map(|s| s.to_string()),
            kind: kind.as_str().to_string(),
            intensity: *intensity,
            tick: *tick,
            result,
        }),
        GameCommand::StepChemistryTick { tick } => serde_json::to_vec(&StepChemistryTickJson {
            tick: *tick,
            result,
        }),
        GameCommand::PlaceTerrainMark {
            facet,
            at,
            mark_kind,
            intensity,
            created_tick,
            decay_ticks,
        } => serde_json::to_vec(&PlaceTerrainMarkJson {
            facet: facet.id(),
            at: (*at).into(),
            mark_kind: mark_kind_name(*mark_kind).to_string(),
            intensity: *intensity,
            created_tick: *created_tick,
            decay_ticks: *decay_ticks,
            result,
        }),
        GameCommand::DefineMaterialPrefab {
            name,
            display_name,
            graphic,
            hue,
            weight,
            props,
        } => serde_json::to_vec(&DefineMaterialPrefabJson {
            name: name.clone(),
            display_name: display_name.clone(),
            graphic: *graphic,
            hue: *hue,
            weight: *weight,
            props: MaterialPropsJson::from(props),
            result,
        }),
        GameCommand::SpawnCollective { name, kind } => serde_json::to_vec(&SpawnCollectiveJson {
            name: name.clone(),
            kind: kind.clone(),
            result,
        }),
        GameCommand::SpawnCrisis {
            name,
            facet,
            center,
            radius,
            intensity,
            stage,
        } => serde_json::to_vec(&SpawnCrisisJson {
            name: name.clone(),
            facet: facet.map(Facet::id),
            center: (*center).into(),
            radius: *radius,
            intensity: *intensity,
            stage: crisis_stage_storage_name(*stage).to_string(),
            result,
        }),
        GameCommand::SetSocialRelation {
            subject,
            target,
            relation,
        } => {
            let (rel_name, score, amount, role) = match relation {
                SocialRelation::Knows => ("Knows", None, None, None),
                SocialRelation::Opinion(s) => ("Opinion", Some(*s), None, None),
                SocialRelation::Owes(a) => ("Owes", None, Some(*a), None),
                SocialRelation::TradesWith => ("TradesWith", None, None, None),
                SocialRelation::CollectiveMember(r) => (
                    "CollectiveMember",
                    None,
                    None,
                    Some(collective_role_storage_name(*r).to_string()),
                ),
                SocialRelation::HostileTo => ("HostileTo", None, None, None),
                SocialRelation::AlliedWith => ("AlliedWith", None, None, None),
            };
            serde_json::to_vec(&SetSocialRelationJson {
                subject: subject.to_string(),
                target: target.to_string(),
                relation: rel_name.to_string(),
                score,
                amount,
                role,
                result,
            })
        }
        GameCommand::RemoveSocialRelation {
            subject,
            target,
            kind,
        } => serde_json::to_vec(&RemoveSocialRelationJson {
            subject: subject.to_string(),
            target: target.to_string(),
            relation: kind.as_str().to_string(),
            result,
        }),
        GameCommand::SetCrisisStage {
            crisis,
            stage,
            intensity,
        } => serde_json::to_vec(&SetCrisisStageJson {
            crisis: crisis.to_string(),
            stage: crisis_stage_storage_name(*stage).to_string(),
            intensity: *intensity,
            result,
        }),
        GameCommand::RecomputeCollectiveAggregates { collective } => {
            serde_json::to_vec(&RecomputeCollectiveAggregatesJson {
                collective: collective.to_string(),
                result,
            })
        }
        GameCommand::AssignMind {
            mobile,
            tier,
            budget,
            plan_due_tick,
        } => serde_json::to_vec(&AssignMindJson {
            mobile: mobile.to_string(),
            tier: mind_tier_storage_name(*tier).to_string(),
            budget: *budget,
            plan_due_tick: *plan_due_tick,
            result,
        }),
        GameCommand::SetMindTier {
            mobile,
            new_tier,
            reason,
            diegetic_signifier,
        } => serde_json::to_vec(&SetMindTierJson {
            mobile: mobile.to_string(),
            new_tier: mind_tier_storage_name(*new_tier).to_string(),
            reason: reason.clone(),
            diegetic_signifier: diegetic_signifier.clone(),
            result,
        }),
        GameCommand::MindAct {
            mobile,
            based_on_tick,
            action,
            cause,
        } => {
            let action = match action {
                MindAction::AdjustOpinion { target, delta } => MindActionJson::AdjustOpinion {
                    target: target.to_string(),
                    delta: *delta,
                },
                MindAction::SetTrade { target } => MindActionJson::SetTrade {
                    target: target.to_string(),
                },
                MindAction::AdvanceCrisis { crisis, stage } => MindActionJson::AdvanceCrisis {
                    crisis: crisis.to_string(),
                    stage: crisis_stage_storage_name(*stage).to_string(),
                },
                MindAction::Proclaim { text } => MindActionJson::Proclaim { text: text.clone() },
                MindAction::AdjustRenown { target, delta } => MindActionJson::AdjustRenown {
                    target: target.to_string(),
                    delta: *delta,
                },
                MindAction::StepToward { direction, running } => MindActionJson::StepToward {
                    direction: *direction as u8,
                    running: *running,
                },
            };
            let cause = CausalRecordJson {
                provider: cause.provider.clone(),
                release: cause.release.clone(),
                question: cause.question.clone(),
                digest_hash: cause.digest_hash,
                distribution: cause
                    .distribution
                    .iter()
                    .map(|(label, bps)| DistributionEntryJson {
                        label: label.clone(),
                        bps: *bps,
                    })
                    .collect(),
                summary: cause.summary.clone(),
                diegetic_signifier: cause.diegetic_signifier.clone(),
            };
            serde_json::to_vec(&MindActJson {
                mobile: mobile.to_string(),
                based_on_tick: *based_on_tick,
                action,
                cause,
                result,
            })
        }
        GameCommand::RecordChronicle {
            chronicler,
            facet,
            at,
            title,
            body,
            source_op_id,
        } => serde_json::to_vec(&RecordChronicleJson {
            chronicler: chronicler.to_string(),
            facet: facet.id(),
            at: (*at).into(),
            title: title.clone(),
            body: body.clone(),
            source_op_id: *source_op_id,
            result,
        }),
        GameCommand::LiftItem {
            mobile,
            item,
            amount,
        } => serde_json::to_vec(&LiftItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            amount: *amount,
            result,
        }),
        GameCommand::DropItem {
            mobile,
            item,
            target,
        } => serde_json::to_vec(&DropItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            target: match *target {
                DropTarget::Ground { facet, pos } => DropTargetJson::Ground {
                    facet: facet.id(),
                    pos: pos.into(),
                },
                DropTarget::Container { container, pos } => DropTargetJson::Container {
                    container: container.to_string(),
                    pos: pos.map(Into::into),
                },
                DropTarget::Stack { stack } => DropTargetJson::Stack {
                    stack: stack.to_string(),
                },
            },
            result,
        }),
        GameCommand::EquipItem {
            mobile,
            item,
            wearer,
            layer,
        } => serde_json::to_vec(&EquipItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            wearer: wearer.to_string(),
            layer: layer.to_wire(),
            result,
        }),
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
        command @ (GameCommand::KnockoutMobile { .. }
        | GameCommand::ReviveDowned { .. }
        | GameCommand::ExecuteDowned { .. }
        | GameCommand::RecoverKnockoutCharge { .. }
        | GameCommand::RecordFirstKill { .. }
        | GameCommand::CountSpeciesKill { .. }
        | GameCommand::AwardAchievement { .. }
        | GameCommand::EnlistExplorer { .. }
        | GameCommand::RestoreSoulPower { .. }) => explorers::encode(command, result),
        command @ (GameCommand::StartLabyrinthCycle { .. }
        | GameCommand::SetPortalState { .. }
        | GameCommand::EnterPortal { .. }
        | GameCommand::ExpelFloor { .. }
        | GameCommand::OpenRift { .. }
        | GameCommand::CloseRift { .. }) => labyrinth::encode(command, result),
        command @ (GameCommand::DefineEssence { .. }
        | GameCommand::DefineMagicStone { .. }
        | GameCommand::SpawnEssenceDrop { .. }
        | GameCommand::AbsorbEssence { .. }
        | GameCommand::AdvanceEssenceTaming { .. }
        | GameCommand::RemoveEssence { .. }
        | GameCommand::CastEssenceActive { .. }
        | GameCommand::ChargeFragmentStone { .. }
        | GameCommand::InspectFragmentStone { .. }
        | GameCommand::AssessAnnualTax { .. }
        | GameCommand::PayTax { .. }) => essences::encode(command, result),
        command @ GameCommand::SetBodyScale { .. } => super::body_scale::encode(command, result),
        command @ GameCommand::PerformAction { .. } => {
            super::physical_verbs::encode(command, result)
        }
    };
    json.map_err(DbError::from)
}
