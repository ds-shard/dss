//! Social relations (RFC-0006): factions, collectives, crises, knowledge, opinions,
//! debts and renown.

use super::*;

impl EcsrWorld {
    /// Ensures a named Faction/Guild entity exists and returns its Flecs entity ID.
    pub fn ensure_faction(&mut self, name: &str) -> Entity {
        if let Some(&id) = self.factions.get(name) {
            return id;
        }
        let id = self.world.entity_named(&format!("Faction::{name}")).id();
        self.factions.insert(name.to_string(), id);
        self.record(Fact::DefineFaction {
            name: name.to_string(),
        });
        id
    }

    /// Adds a non-exclusive `(MemberOf, faction)` relationship to `entity`.
    pub fn join_faction(&mut self, entity: Serial, faction_name: &str) -> Result<(), EcsrError> {
        let entity_id = self.lookup_id(entity)?;
        let faction_id = self.ensure_faction(faction_name);
        self.relate(entity, entity_id, RelationKind::MemberOf, faction_id);
        Ok(())
    }

    /// Returns `true` if `entity` is a `MemberOf` the named faction.
    pub fn is_member_of(&self, entity: Serial, faction_name: &str) -> Result<bool, EcsrError> {
        let entity_id = self.lookup_id(entity)?;
        let Some(&faction_id) = self.factions.get(faction_name) else {
            return Ok(false);
        };
        Ok(self
            .world
            .entity_from_id(entity_id)
            .has((MemberOf::id(), faction_id)))
    }

    /// Spawns a first-class flat-ontology collective entity (guild, village, cult, market, polity)
    /// in the social serial range (`0x8000_0000..=0xFFFF_FFFE`).
    pub fn spawn_collective(
        &mut self,
        name: impl Into<String>,
        kind: impl Into<String>,
    ) -> Result<Serial, EcsrError> {
        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        self.set_component(
            serial,
            id,
            SnapshotComponent::Collective(Collective::new(kind)),
        );
        Ok(serial)
    }

    /// Spawns a first-class crisis entity (invasion, miasma, plague, succession war) in the
    /// social serial range (`0x8000_0000..=0xFFFF_FFFE`).
    pub fn spawn_crisis(
        &mut self,
        name: impl Into<String>,
        facet: Option<Facet>,
        center: Point3D,
        radius: u16,
        intensity: u16,
        stage: CrisisStage,
    ) -> Result<Serial, EcsrError> {
        let facet_entity = match facet {
            Some(f) => Some(self.facet_entity(f, center)?),
            None => None,
        };
        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        self.set_component(
            serial,
            id,
            SnapshotComponent::Crisis(Crisis {
                stage,
                intensity,
                center,
                radius,
            }),
        );
        if let Some(facet_id) = facet_entity {
            self.relate(serial, id, RelationKind::InFacet, facet_id);
        }
        Ok(serial)
    }

    /// Updates a [`Crisis`] entity's stage and optional intensity.
    pub fn set_crisis_stage(
        &mut self,
        crisis: Serial,
        stage: CrisisStage,
        intensity: Option<u16>,
    ) -> Result<(), EcsrError> {
        let id = self.lookup_id(crisis)?;
        let current = self
            .world
            .entity_from_id(id)
            .try_get::<&Crisis>(|c| *c)
            .ok_or(EcsrError::NotACrisis(crisis))?;
        let next = Crisis {
            stage,
            intensity: intensity.unwrap_or(current.intensity),
            ..current
        };
        self.set_component(crisis, id, SnapshotComponent::Crisis(next));
        Ok(())
    }

    /// Reads the [`Crisis`] component of `serial`, if it has one.
    pub fn crisis(&self, serial: Serial) -> Result<Option<Crisis>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self.world.entity_from_id(id).try_get::<&Crisis>(|c| *c))
    }

    /// Reads the [`Collective`] component of `serial`, if it has one.
    pub fn collective(&self, serial: Serial) -> Result<Option<Collective>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&Collective>(|c| c.clone()))
    }

    /// Every collective entity and its cached aggregates, sorted by serial.
    #[must_use]
    pub fn collectives(&self) -> Vec<(Serial, Collective)> {
        let mut out = Vec::new();
        self.queries
            .collectives
            .each(|(serial, collective)| out.push((serial.0, collective.clone())));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Every crisis entity, sorted by serial.
    #[must_use]
    pub fn crises(&self) -> Vec<(Serial, Crisis)> {
        let mut out = Vec::new();
        self.queries
            .crises
            .each(|(serial, crisis)| out.push((serial.0, *crisis)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Adds a non-fragmenting `(Knows, target)` acquaintance edge.
    pub fn set_knows(&mut self, subject: Serial, target: Serial) -> Result<(), EcsrError> {
        self.set_social_relation(subject, target, SocialRelation::Knows)
    }

    /// Returns `true` if `subject` has `(Knows, target)`.
    pub fn knows(&self, subject: Serial, target: Serial) -> Result<bool, EcsrError> {
        let s_id = self.lookup_id(subject)?;
        let t_id = self.lookup_id(target)?;
        Ok(self.world.entity_from_id(s_id).has((Knows::id(), t_id)))
    }

    /// Queries all entities `E` with `(Knows, target)` ("who knows X?"), sorted by serial.
    pub fn who_knows(&self, target: Serial) -> Result<Vec<Serial>, EcsrError> {
        let target_id = self.lookup_id(target)?;
        let mut results = Vec::new();
        self.world
            .query::<&SerialComponent>()
            .with((Knows::id(), target_id))
            .build()
            .each(|s| results.push(s.0));
        results.sort_unstable();
        Ok(results)
    }

    /// Queries all targets `T` where `subject` has `(Knows, T)` ("whom does X know?"), sorted
    /// by serial.
    pub fn known_by(&self, subject: Serial) -> Result<Vec<Serial>, EcsrError> {
        let subject_id = self.lookup_id(subject)?;
        let view = self.world.entity_from_id(subject_id);
        let mut results = Vec::new();
        let mut index = 0;
        while let Some(target) = view.target(Knows::id(), index) {
            index += 1;
            if let Some(serial) = self.serial_of(target.id()) {
                results.push(serial);
            }
        }
        results.sort_unstable();
        Ok(results)
    }

    /// Sets a non-fragmenting `(Opinion, target)` edge clamped to `-1000..=1000`.
    pub fn set_opinion(
        &mut self,
        subject: Serial,
        target: Serial,
        score: i16,
    ) -> Result<(), EcsrError> {
        self.set_social_relation(subject, target, SocialRelation::Opinion(score))
    }

    /// Reads the signed opinion score `subject` holds of `target`, if any.
    pub fn opinion_of(&self, subject: Serial, target: Serial) -> Result<Option<i16>, EcsrError> {
        let s_id = self.lookup_id(subject)?;
        let t_id = self.lookup_id(target)?;
        if !self.world.entity_from_id(s_id).has((Opinion::id(), t_id)) {
            return Ok(None);
        }
        Ok(self
            .read_pair_data::<Opinion>(s_id, t_id)
            .map(Opinion::score))
    }

    /// Sets a non-fragmenting `(Owes, creditor)` debt amount.
    pub fn set_owes(
        &mut self,
        debtor: Serial,
        creditor: Serial,
        amount: u32,
    ) -> Result<(), EcsrError> {
        self.set_social_relation(debtor, creditor, SocialRelation::Owes(amount))
    }

    /// Reads how much `debtor` owes `creditor`, if any `(Owes, creditor)` pair exists.
    pub fn owes(&self, debtor: Serial, creditor: Serial) -> Result<Option<u32>, EcsrError> {
        let d_id = self.lookup_id(debtor)?;
        let c_id = self.lookup_id(creditor)?;
        if !self.world.entity_from_id(d_id).has((Owes::id(), c_id)) {
            return Ok(None);
        }
        Ok(self.read_pair_data::<Owes>(d_id, c_id).map(Owes::amount))
    }

    /// How many of `murderer`'s murders `knower` saw (`(KnownMurders, murderer)`,
    /// RFC-0038 §8); 0 for a serial of no one.
    #[must_use]
    pub fn known_murders(&self, knower: Serial, murderer: Serial) -> u16 {
        let (Ok(k_id), Ok(m_id)) = (self.lookup_id(knower), self.lookup_id(murderer)) else {
            return 0;
        };
        if !self
            .world
            .entity_from_id(k_id)
            .has((KnownMurders::id(), m_id))
        {
            return 0;
        }
        self.read_pair_data::<KnownMurders>(k_id, m_id)
            .map_or(0, |known| known.0)
    }

    /// Adds a non-fragmenting `(TradesWith, partner)` commercial tie.
    pub fn set_trades_with(&mut self, subject: Serial, partner: Serial) -> Result<(), EcsrError> {
        self.set_social_relation(subject, partner, SocialRelation::TradesWith)
    }

    /// Returns `true` if `subject` has `(TradesWith, partner)`.
    pub fn trades_with(&self, subject: Serial, partner: Serial) -> Result<bool, EcsrError> {
        let s_id = self.lookup_id(subject)?;
        let p_id = self.lookup_id(partner)?;
        Ok(self
            .world
            .entity_from_id(s_id)
            .has((TradesWith::id(), p_id)))
    }

    /// Links `member` (mobile, item, or nested collective) to `collective` with `role` via
    /// non-fragmenting `(CollectiveMember, collective)`.
    pub fn join_collective(
        &mut self,
        member: Serial,
        collective: Serial,
        role: CollectiveRole,
    ) -> Result<(), EcsrError> {
        self.set_social_relation(member, collective, SocialRelation::CollectiveMember(role))
    }

    /// Reads `member`'s [`CollectiveRole`] in `collective`, if any.
    pub fn collective_role(
        &self,
        member: Serial,
        collective: Serial,
    ) -> Result<Option<CollectiveRole>, EcsrError> {
        let m_id = self.lookup_id(member)?;
        let c_id = self.lookup_id(collective)?;
        if !self
            .world
            .entity_from_id(m_id)
            .has((CollectiveMember::id(), c_id))
        {
            return Ok(None);
        }
        Ok(self
            .read_pair_data::<CollectiveMember>(m_id, c_id)
            .map(|cm| cm.0))
    }

    /// Queries all direct `(member_serial, role)` pairs linked to `collective` via
    /// `CollectiveMember`, sorted by serial.
    pub fn collective_members(
        &self,
        collective: Serial,
    ) -> Result<Vec<(Serial, CollectiveRole)>, EcsrError> {
        let c_id = self.lookup_id(collective)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<&SerialComponent>()
            .with((CollectiveMember::id(), c_id))
            .build();
        q.run(|mut it| {
            while it.next() {
                let serials = it.field::<SerialComponent>(0);
                for row in it.iter() {
                    let role = it.field_at::<CollectiveMember>(1, row);
                    results.push((serials[row].0, role.0));
                }
            }
        });
        results.sort_by_key(|(s, _)| *s);
        Ok(results)
    }

    /// Sets or updates any social/economic relationship between `subject` and `target`.
    pub fn set_social_relation(
        &mut self,
        subject: Serial,
        target: Serial,
        relation: SocialRelation,
    ) -> Result<(), EcsrError> {
        if subject == target {
            return Err(EcsrError::InvalidRelation(format!(
                "{subject} cannot hold {:?} with itself",
                relation.kind()
            )));
        }
        let s_id = self.lookup_id(subject)?;
        let t_id = self.lookup_id(target)?;
        let (kind, data) = match relation {
            SocialRelation::Knows => (RelationKind::Knows, None),
            SocialRelation::Opinion(score) => (
                RelationKind::Opinion,
                Some(RelationData::Opinion(Opinion::new(score).score())),
            ),
            SocialRelation::Owes(amount) => (RelationKind::Owes, Some(RelationData::Owes(amount))),
            SocialRelation::TradesWith => (RelationKind::TradesWith, None),
            SocialRelation::CollectiveMember(role) => (
                RelationKind::CollectiveMember,
                Some(RelationData::CollectiveMember(role)),
            ),
            SocialRelation::HostileTo => (RelationKind::HostileTo, None),
            SocialRelation::AlliedWith => (RelationKind::AlliedWith, None),
            SocialRelation::KnownMurders(count) => (
                RelationKind::KnownMurders,
                Some(RelationData::KnownMurders(count)),
            ),
        };
        self.relate_with_data(subject, s_id, kind, t_id, data);
        Ok(())
    }

    /// Removes a social/economic relationship edge between `subject` and `target`.
    ///
    /// Returns `Ok(true)` if an edge existed and was removed, `Ok(false)` if none existed.
    pub fn remove_social_relation(
        &mut self,
        subject: Serial,
        target: Serial,
        kind: RelationKind,
    ) -> Result<bool, EcsrError> {
        if !matches!(
            kind,
            RelationKind::Knows
                | RelationKind::Opinion
                | RelationKind::Owes
                | RelationKind::TradesWith
                | RelationKind::CollectiveMember
                | RelationKind::HostileTo
                | RelationKind::AlliedWith
                | RelationKind::KnownMurders
        ) {
            return Err(EcsrError::InvalidRelation(format!(
                "{} is not a social relation",
                kind.as_str()
            )));
        }
        let s_id = self.lookup_id(subject)?;
        let t_id = self.lookup_id(target)?;
        let view = self.world.entity_from_id(s_id);
        if !has_relation(view, kind, t_id) {
            return Ok(false);
        }
        remove_relation(view, kind, t_id);
        if self.facts.is_some()
            && let Some(target_rel) = self.relation_target_of(t_id)
        {
            self.record(Fact::RemoveRelation(SnapshotRelation {
                subject,
                kind,
                target: target_rel,
                data: None,
            }));
        }
        Ok(true)
    }

    /// Deterministically recomputes and caches aggregates (`cohesion`, `wealth`, `reputation`,
    /// `threat`, `morale`, `member_count`) on `collective` from the live `CollectiveMember`,
    /// `Opinion`, `Owes`, and `HostileTo` graph, emitting `Fact::SetComponent`.
    pub fn recompute_collective_aggregates(
        &mut self,
        collective: Serial,
    ) -> Result<Collective, EcsrError> {
        let c_id = self.lookup_id(collective)?;
        let existing = self
            .world
            .entity_from_id(c_id)
            .try_get::<&Collective>(|c| c.clone())
            .ok_or(EcsrError::NotACollective(collective))?;

        let mut member_ids: Vec<Entity> = Vec::new();
        let q_members = self
            .world
            .query::<&SerialComponent>()
            .with((CollectiveMember::id(), c_id))
            .build();
        q_members.run(|mut it| {
            while it.next() {
                for row in it.iter() {
                    member_ids.push(it.entity(row).id());
                }
            }
        });
        member_ids.sort_unstable();
        member_ids.dedup();
        let member_count = u32::try_from(member_ids.len()).unwrap_or(u32::MAX);

        // 1. Cohesion, wealth, reputation, and threat from Opinion, Owes, HostileTo, and AlliedWith.
        let mut cohesion_sum: i64 = 0;
        let mut cohesion_count: i64 = 0;
        let mut incoming_wealth: u64 = 0;
        let mut outgoing_wealth: u64 = 0;
        let mut rep_sum: i64 = 0;
        let mut rep_count: i64 = 0;
        let mut hostile_pressure: u32 = 0;

        let mut target_ids = Vec::with_capacity(member_ids.len() + 1);
        target_ids.extend_from_slice(&member_ids);
        target_ids.push(c_id);
        target_ids.sort_unstable();
        target_ids.dedup();

        // For normal/medium collectives, query indexed incoming/outgoing edges per member/collective
        // instead of scanning every DontFragment pair in the entire world.
        if target_ids.len() <= 256 {
            for &target_id in &target_ids {
                let tgt_is_collective = target_id == c_id;

                let q_op = self
                    .world
                    .query::<()>()
                    .with((Opinion::id(), target_id))
                    .build();
                q_op.run(|mut it| {
                    while it.next() {
                        for row in it.iter() {
                            let subj_id = it.entity(row).id();
                            let subj_in = member_ids.binary_search(&subj_id).is_ok();
                            if subj_in && (tgt_is_collective || subj_id != target_id) {
                                let score = i64::from(it.field_at::<Opinion>(0, row).score());
                                cohesion_sum += score;
                                cohesion_count += 1;
                            } else if !subj_in && subj_id != c_id {
                                let score = i64::from(it.field_at::<Opinion>(0, row).score());
                                rep_sum += score;
                                rep_count += 1;
                            }
                        }
                    }
                });

                let q_owes_in = self
                    .world
                    .query::<()>()
                    .with((Owes::id(), target_id))
                    .build();
                q_owes_in.run(|mut it| {
                    while it.next() {
                        for row in it.iter() {
                            let subj_id = it.entity(row).id();
                            if subj_id != c_id
                                && (tgt_is_collective
                                    || member_ids.binary_search(&subj_id).is_err())
                            {
                                let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                                incoming_wealth = incoming_wealth.saturating_add(amount);
                            }
                        }
                    }
                });

                let q_owes_out = self
                    .world
                    .query::<()>()
                    .with((Owes::id(), flecs::Wildcard::ID))
                    .set_src(target_id)
                    .build();
                q_owes_out.run(|mut it| {
                    while it.next() {
                        let out_target_id = it.pair(0).second_id().id();
                        let out_is_member = member_ids.binary_search(&out_target_id).is_ok();
                        let relevant = if tgt_is_collective {
                            out_target_id != c_id
                        } else {
                            out_target_id != c_id && !out_is_member
                        };
                        if !relevant {
                            continue;
                        }
                        let amount = u64::from(it.field_at::<Owes>(0, 0usize).amount());
                        outgoing_wealth = outgoing_wealth.saturating_add(amount);
                    }
                });
            }
        } else {
            let q_opinions = self
                .world
                .query::<()>()
                .with((Opinion::id(), flecs::Wildcard::ID))
                .build();
            q_opinions.run(|mut it| {
                while it.next() {
                    let target_id = it.pair(0).second_id().id();
                    let tgt_is_collective = target_id == c_id;
                    let tgt_in = member_ids.binary_search(&target_id).is_ok();
                    if !tgt_is_collective && !tgt_in {
                        continue;
                    }
                    for row in it.iter() {
                        let subj_id = it.entity(row).id();
                        let subj_in = member_ids.binary_search(&subj_id).is_ok();
                        if subj_in && (tgt_is_collective || (tgt_in && subj_id != target_id)) {
                            let score = i64::from(it.field_at::<Opinion>(0, row).score());
                            cohesion_sum += score;
                            cohesion_count += 1;
                        } else if !subj_in && subj_id != c_id {
                            let score = i64::from(it.field_at::<Opinion>(0, row).score());
                            rep_sum += score;
                            rep_count += 1;
                        }
                    }
                }
            });

            let q_owes = self
                .world
                .query::<()>()
                .with((Owes::id(), flecs::Wildcard::ID))
                .build();
            q_owes.run(|mut it| {
                while it.next() {
                    let target_id = it.pair(0).second_id().id();
                    let tgt_is_collective = target_id == c_id;
                    let tgt_in = member_ids.binary_search(&target_id).is_ok();
                    for row in it.iter() {
                        let subj_id = it.entity(row).id();
                        let subj_in = member_ids.binary_search(&subj_id).is_ok();
                        if tgt_is_collective && subj_id != c_id {
                            let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                            incoming_wealth = incoming_wealth.saturating_add(amount);
                        } else if subj_id == c_id && !tgt_is_collective {
                            let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                            outgoing_wealth = outgoing_wealth.saturating_add(amount);
                        } else if !subj_in && subj_id != c_id && tgt_in {
                            let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                            incoming_wealth = incoming_wealth.saturating_add(amount);
                        } else if subj_in && !tgt_in && !tgt_is_collective {
                            let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                            outgoing_wealth = outgoing_wealth.saturating_add(amount);
                        }
                    }
                }
            });
        }

        // HostileTo and AlliedWith are sparse/fragmenting, so one wildcard query covers all
        // matching tables cleanly without building per-member queries.
        let q_hostile = self
            .world
            .query::<()>()
            .with((HostileTo::id(), flecs::Wildcard::ID))
            .build();
        q_hostile.run(|mut it| {
            while it.next() {
                let target_id = it.pair(0).second_id().id();
                let tgt_is_collective = target_id == c_id;
                let tgt_in = member_ids.binary_search(&target_id).is_ok();
                if !tgt_is_collective && !tgt_in {
                    continue;
                }
                for row in it.iter() {
                    let subj_id = it.entity(row).id();
                    let subj_in = member_ids.binary_search(&subj_id).is_ok();
                    if subj_in && tgt_in && subj_id != target_id {
                        cohesion_sum -= 500;
                        cohesion_count += 1;
                    } else if !subj_in && subj_id != c_id {
                        hostile_pressure = hostile_pressure.saturating_add(100);
                    }
                }
            }
        });

        let q_allied = self
            .world
            .query::<()>()
            .with((AlliedWith::id(), flecs::Wildcard::ID))
            .build();
        q_allied.run(|mut it| {
            while it.next() {
                let target_id = it.pair(0).second_id().id();
                if member_ids.binary_search(&target_id).is_err() {
                    continue;
                }
                for row in it.iter() {
                    let subj_id = it.entity(row).id();
                    if subj_id != target_id && member_ids.binary_search(&subj_id).is_ok() {
                        cohesion_sum += 250;
                        cohesion_count += 1;
                    }
                }
            }
        });

        // Factor in nearby/linked active crises on threat without repeated serial lookups.
        let c_view = self.world.entity_from_id(c_id);
        let q_crises = self.world.query::<&Crisis>().build();
        q_crises.run(|mut it| {
            while it.next() {
                let crises = it.field::<Crisis>(0);
                for row in it.iter() {
                    let crisis_id = it.entity(row).id();
                    if crisis_id == c_id
                        || c_view.has((HostileTo::id(), crisis_id))
                        || c_view.has((CollectiveMember::id(), crisis_id))
                    {
                        let crisis = crises[row];
                        let contrib = if crisis_id == c_id {
                            u32::from(crisis.intensity)
                        } else {
                            u32::from(crisis.intensity / 2)
                        };
                        hostile_pressure = hostile_pressure.saturating_add(contrib);
                    }
                }
            }
        });

        let cohesion = if cohesion_count > 0 {
            (cohesion_sum / cohesion_count).clamp(i64::from(OPINION_MIN), i64::from(OPINION_MAX))
                as i16
        } else {
            0
        };
        let reputation = if rep_count > 0 {
            (rep_sum / rep_count).clamp(i64::from(OPINION_MIN), i64::from(OPINION_MAX)) as i16
        } else {
            0
        };
        let wealth = incoming_wealth.saturating_sub(outgoing_wealth);
        let threat = u16::try_from(hostile_pressure).unwrap_or(u16::MAX);
        let morale = (i32::from(cohesion) + i32::from(reputation) / 2
            - i32::from(threat.min(1000)) / 2)
            .clamp(i32::from(OPINION_MIN), i32::from(OPINION_MAX)) as i16;

        let updated = Collective {
            kind: existing.kind,
            cohesion,
            wealth,
            reputation,
            threat,
            morale,
            member_count,
        };
        self.set_component(
            collective,
            c_id,
            SnapshotComponent::Collective(updated.clone()),
        );
        Ok(updated)
    }

    /// Adjusts `serial`'s [`Mind::renown`] by signed `delta`, saturating at `0..=u32::MAX`.
    pub fn adjust_renown(&mut self, serial: Serial, delta: i32) -> Result<u32, EcsrError> {
        let id = self.lookup_id(serial)?;
        let current = self
            .world
            .entity_from_id(id)
            .try_get::<&Mind>(|m| *m)
            .ok_or(EcsrError::NotAMind(serial))?;
        let renown = if delta >= 0 {
            current.renown.saturating_add(delta.unsigned_abs())
        } else {
            current.renown.saturating_sub(delta.unsigned_abs())
        };
        let next = Mind { renown, ..current };
        self.set_component(serial, id, SnapshotComponent::Mind(next));
        Ok(renown)
    }

    /// Adjusts `subject`'s signed [`Opinion`] of `target` by `delta`, clamped to
    /// `OPINION_MIN..=OPINION_MAX`.
    pub fn adjust_opinion(
        &mut self,
        subject: Serial,
        target: Serial,
        delta: i16,
    ) -> Result<i16, EcsrError> {
        let current = self.opinion_of(subject, target)?.unwrap_or(0);
        let next = current
            .saturating_add(delta)
            .clamp(OPINION_MIN, OPINION_MAX);
        self.set_opinion(subject, target, next)?;
        Ok(next)
    }

    /// Display name of any entity, if set or inherited.
    #[must_use]
    pub fn entity_name(&self, serial: Serial) -> Option<String> {
        let id = self.by_serial.get(&serial).copied()?;
        self.world
            .entity_from_id(id)
            .try_get::<&Name>(|n| n.0.clone())
    }

    /// What the shard's rules know `serial` by, if by anything (RFC-0053).
    #[must_use]
    pub fn rule_key(&self, serial: Serial) -> Option<RuleKey> {
        let id = self.by_serial.get(&serial).copied()?;
        self.world
            .entity_from_id(id)
            .try_get::<&RuleKey>(Clone::clone)
    }

    /// The shard's rules know `serial` by `key` from now on (RFC-0053).
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`], or [`EcsrError::HasRuleKey`] when they know it by another.
    pub fn set_rule_key(&mut self, serial: Serial, key: RuleKey) -> Result<(), EcsrError> {
        let id = self.lookup_id(serial)?;
        match self.rule_key(serial) {
            Some(known) if known == key => return Ok(()),
            Some(_) => return Err(EcsrError::HasRuleKey(serial)),
            None => {}
        }
        self.set_component(serial, id, SnapshotComponent::RuleKey(key));
        Ok(())
    }

    /// `(facet, pos)` of any positioned entity (mobile, item, or crisis).
    #[must_use]
    pub fn entity_placement(&self, serial: Serial) -> Option<(Facet, Point3D)> {
        let id = self.by_serial.get(&serial).copied()?;
        let view = self.world.entity_from_id(id);
        let facet = self.facet_of_entity(id)?;
        let pos = view.try_get::<&Position>(|p| p.0)?;
        Some((facet, pos))
    }

    /// Direct social/economic relations held by `subject`, sorted deterministically by
    /// [`SnapshotRelation::sort_key`]. Runs in `O(degree(subject))` without scanning the world.
    pub fn social_relations_of(&self, subject: Serial) -> Result<Vec<SnapshotRelation>, EcsrError> {
        let s_id = self.lookup_id(subject)?;
        let view = self.world.entity_from_id(s_id);
        let mut out = Vec::new();
        for kind in [
            RelationKind::Knows,
            RelationKind::TradesWith,
            RelationKind::HostileTo,
            RelationKind::AlliedWith,
        ] {
            let mut index = 0;
            while let Some(target) = relation_target(view, kind, index) {
                index += 1;
                if let Some(target_rel) = self.relation_target_of(target.id()) {
                    out.push(SnapshotRelation {
                        subject,
                        kind,
                        target: target_rel,
                        data: None,
                    });
                }
            }
        }
        self.collect_subject_pair_relations::<Opinion, _>(
            s_id,
            subject,
            RelationKind::Opinion,
            &mut out,
            |op| RelationData::Opinion(op.score()),
        );
        self.collect_subject_pair_relations::<Owes, _>(
            s_id,
            subject,
            RelationKind::Owes,
            &mut out,
            |ow| RelationData::Owes(ow.amount()),
        );
        self.collect_subject_pair_relations::<CollectiveMember, _>(
            s_id,
            subject,
            RelationKind::CollectiveMember,
            &mut out,
            |cm| RelationData::CollectiveMember(cm.0),
        );
        out.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
        out.dedup();
        Ok(out)
    }

    pub(super) fn collect_subject_pair_relations<T, F>(
        &self,
        subject_id: Entity,
        subject: Serial,
        kind: RelationKind,
        out: &mut Vec<SnapshotRelation>,
        extract: F,
    ) where
        T: ComponentId + ComponentType<Struct> + DataComponent,
        F: Fn(&T::UnderlyingType) -> RelationData,
    {
        let q = self
            .world
            .query::<()>()
            .with((T::entity_id(&self.world), flecs::Wildcard::ID))
            .set_src(subject_id)
            .build();
        q.run(|mut it| {
            while it.next() {
                let target_id = it.pair(0).second_id().id();
                let Some(target_rel) = self.relation_target_of(target_id) else {
                    continue;
                };
                let val = it.field_at::<T>(0, 0usize);
                out.push(SnapshotRelation {
                    subject,
                    kind,
                    target: target_rel,
                    data: Some(extract(&*val)),
                });
            }
        });
    }
}
