//! Documents and claims: issuing, sealing, forging and inspecting physical proofs.

use super::*;

impl EcsrWorld {
    /// Issues an authentic (initially unsealed) physical claim document in the world.
    ///
    /// Links `(document, IssuedBy, issuer)` and `(claim.subject, BackedBy, document)` and
    /// places the document at `placement`. Validates everything before mutating.
    pub fn issue_document(
        &mut self,
        issuer: Serial,
        prefab: Option<&str>,
        name: impl Into<String>,
        mut claim: ClaimRecord,
        placement: DocumentPlacement,
    ) -> Result<Serial, EcsrError> {
        let issuer_id = self.lookup_id(issuer)?;
        let subject_id = self.lookup_id(claim.subject)?;
        self.lookup_id(claim.beneficiary)?;
        self.validate_document_args(prefab, placement)?;

        claim.revoked = false;
        let doc = self.serials.alloc_item()?;
        let doc_id = self.spawn_entity(doc, false, prefab);
        self.set_component(doc, doc_id, SnapshotComponent::Name(Name(name.into())));
        self.init_material_state_if_applicable(doc, doc_id);
        self.set_component(doc, doc_id, SnapshotComponent::ClaimRecord(claim.clone()));
        self.relate(doc, doc_id, RelationKind::IssuedBy, issuer_id);
        self.relate(claim.subject, subject_id, RelationKind::BackedBy, doc_id);
        self.apply_document_placement(doc, doc_id, placement)?;
        Ok(doc)
    }

    /// Strikes an authentic intact [`AuthoritySeal`] from `issuer` onto `document` and updates
    /// `(document, IssuedBy, issuer)`. A document takes one seal: breaking it is how the law
    /// marks a claim as used, and a new one would let it be used again.
    ///
    /// # Errors
    /// [`EcsrError::AlreadySealed`] for a document with a seal, whole, broken or forged, or an
    /// error if `issuer` or `document` is unknown.
    pub fn seal_document(&mut self, issuer: Serial, document: Serial) -> Result<(), EcsrError> {
        let issuer_id = self.lookup_id(issuer)?;
        let doc_id = self.require_item(document)?;
        if self.authority_seal(document)?.is_some() {
            return Err(EcsrError::AlreadySealed(document));
        }
        self.set_component(
            document,
            doc_id,
            SnapshotComponent::AuthoritySeal(AuthoritySeal {
                issuer,
                intact: true,
                forged_quality: None,
            }),
        );
        self.relate(document, doc_id, RelationKind::IssuedBy, issuer_id);
        Ok(())
    }

    /// Fabricates a counterfeit physical claim document with a forged [`AuthoritySeal`]
    /// purporting to come from `purported_issuer` with craftsmanship `forged_quality` (`0..=1000`).
    ///
    /// Links `(document, IssuedBy, forger)` and `(claim.subject, BackedBy, document)` and places
    /// the document at `placement`. Validates everything before mutating.
    #[allow(clippy::too_many_arguments)]
    pub fn forge_document(
        &mut self,
        forger: Serial,
        purported_issuer: Serial,
        prefab: Option<&str>,
        name: impl Into<String>,
        mut claim: ClaimRecord,
        forged_quality: u16,
        placement: DocumentPlacement,
    ) -> Result<Serial, EcsrError> {
        if forged_quality > MAX_SEAL_QUALITY {
            return Err(EcsrError::InvalidForgedQuality(forged_quality));
        }
        let forger_id = self.lookup_id(forger)?;
        self.lookup_id(purported_issuer)?;
        let subject_id = self.lookup_id(claim.subject)?;
        self.lookup_id(claim.beneficiary)?;
        self.validate_document_args(prefab, placement)?;

        claim.revoked = false;
        let doc = self.serials.alloc_item()?;
        let doc_id = self.spawn_entity(doc, false, prefab);
        self.set_component(doc, doc_id, SnapshotComponent::Name(Name(name.into())));
        self.init_material_state_if_applicable(doc, doc_id);
        self.set_component(doc, doc_id, SnapshotComponent::ClaimRecord(claim.clone()));
        self.set_component(
            doc,
            doc_id,
            SnapshotComponent::AuthoritySeal(AuthoritySeal {
                issuer: purported_issuer,
                intact: true,
                forged_quality: Some(forged_quality),
            }),
        );
        self.relate(doc, doc_id, RelationKind::IssuedBy, forger_id);
        self.relate(claim.subject, subject_id, RelationKind::BackedBy, doc_id);
        self.apply_document_placement(doc, doc_id, placement)?;
        Ok(doc)
    }

    /// Breaks the [`AuthoritySeal`] on `document`, rendering the seal no longer intact.
    pub fn break_seal(&mut self, actor: Serial, document: Serial) -> Result<(), EcsrError> {
        self.lookup_id(actor)?;
        let doc_id = self.require_item(document)?;
        let seal = self
            .world
            .entity_from_id(doc_id)
            .try_get::<&AuthoritySeal>(|s| *s)
            .ok_or(EcsrError::MissingSeal(document))?;
        if !seal.intact {
            return Err(EcsrError::SealAlreadyBroken(document));
        }
        self.set_component(
            document,
            doc_id,
            SnapshotComponent::AuthoritySeal(AuthoritySeal {
                intact: false,
                ..seal
            }),
        );
        Ok(())
    }

    /// Revokes the [`ClaimRecord`] on `document`.
    pub fn revoke_claim(&mut self, actor: Serial, document: Serial) -> Result<(), EcsrError> {
        self.lookup_id(actor)?;
        let doc_id = self.require_item(document)?;
        let mut claim = self
            .world
            .entity_from_id(doc_id)
            .try_get::<&ClaimRecord>(|c| c.clone())
            .ok_or(EcsrError::MissingClaim(document))?;
        if claim.revoked {
            return Err(EcsrError::ClaimAlreadyRevoked(document));
        }
        claim.revoked = true;
        self.set_component(document, doc_id, SnapshotComponent::ClaimRecord(claim));
        Ok(())
    }

    /// Destroys a physical document item on behalf of `actor`, despawning it and severing
    /// `BackedBy` links automatically.
    pub fn destroy_document(&mut self, actor: Serial, document: Serial) -> Result<(), EcsrError> {
        self.lookup_id(actor)?;
        self.destroy_item(document)
    }

    /// Resolves who physically controls `doc_serial` through `HeldBy`, `EquippedBy`,
    /// `ContainedIn` chains, or `Position`/`InFacet`.
    pub fn effective_claim_holder(&self, doc_serial: Serial) -> Result<ClaimControl, EcsrError> {
        let mut current_id = self.require_item(doc_serial)?;
        let mut via_container = None;
        for _ in 0..128 {
            let view = self.world.entity_from_id(current_id);
            if let Some(holder) = view.target(HeldBy::id(), 0) {
                return Ok(ClaimControl::HeldOnCursor {
                    mobile: self
                        .serial_of(holder.id())
                        .ok_or(EcsrError::UnknownSerial(doc_serial))?,
                    via_container,
                });
            }
            if let Some(wearer) = view.target(EquippedBy::id(), 0) {
                return Ok(ClaimControl::PossessedBy {
                    mobile: self
                        .serial_of(wearer.id())
                        .ok_or(EcsrError::UnknownSerial(doc_serial))?,
                    via_container,
                });
            }
            if let Some(container) = view.target(ContainedIn::id(), 0) {
                if via_container.is_none() {
                    via_container = self.serial_of(container.id());
                }
                current_id = container.id();
                continue;
            }
            if let (Some(facet), Some(pos)) = (
                self.facet_of_entity(current_id),
                view.try_get::<&Position>(|p| p.0),
            ) {
                return Ok(ClaimControl::OnGround {
                    facet,
                    pos,
                    via_container,
                });
            }
            return Ok(ClaimControl::Unplaced);
        }
        Ok(ClaimControl::Unplaced)
    }

    /// Returns all physical document serials currently backing `entity` via `(entity, BackedBy, doc)`,
    /// sorted by serial.
    pub fn claims_backing(&self, entity: Serial) -> Result<Vec<Serial>, EcsrError> {
        let id = self.lookup_id(entity)?;
        let view = self.world.entity_from_id(id);
        let mut out = Vec::new();
        let mut index = 0;
        while let Some(target) = view.target(BackedBy::id(), index) {
            index += 1;
            if let Some(doc_serial) = self.serial_of(target.id()) {
                out.push(doc_serial);
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    /// Reads the [`ClaimRecord`] on `doc_serial`, if it owns one.
    pub fn claim_record(&self, doc_serial: Serial) -> Result<Option<ClaimRecord>, EcsrError> {
        let id = self.require_item(doc_serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&ClaimRecord>(|c| c.clone()))
    }

    /// Every entity carrying a [`ClaimRecord`], sorted by serial.
    #[must_use]
    pub fn claim_records(&self) -> Vec<(Serial, ClaimRecord)> {
        let mut out = Vec::new();
        self.queries
            .claim_records
            .each(|(serial, claim)| out.push((serial.0, claim.clone())));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Reads the [`AuthoritySeal`] on `doc_serial`, if it owns one.
    pub fn authority_seal(&self, doc_serial: Serial) -> Result<Option<AuthoritySeal>, EcsrError> {
        let id = self.require_item(doc_serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&AuthoritySeal>(|s| *s))
    }

    /// Reads the entity recorded by `(doc_serial, IssuedBy, entity)`, if any.
    pub fn issued_by(&self, doc_serial: Serial) -> Result<Option<Serial>, EcsrError> {
        let id = self.require_item(doc_serial)?;
        let target = self.world.entity_from_id(id).target(IssuedBy::id(), 0);
        Ok(target.and_then(|t| self.serial_of(t.id())))
    }

    /// Pure deterministic inspection of a physical claim document against `scrutiny_skill`.
    ///
    /// Evaluates seal authenticity (`None` vs `Some(quality)` vs `scrutiny_skill`), seal
    /// intactness, revocation status, custody/control chain, `(entity, BackedBy, doc)` links,
    /// and builds a diegetic UO RP description string.
    pub fn inspect_claim(
        &self,
        doc_serial: Serial,
        scrutiny_skill: u16,
    ) -> Result<ClaimInspection, EcsrError> {
        let doc_id = self.require_item(doc_serial)?;
        let view = self.world.entity_from_id(doc_id);
        let doc_name = view
            .try_get::<&Name>(|n| n.0.clone())
            .unwrap_or_else(|| "document".to_string());
        let claim = view.try_get::<&ClaimRecord>(|c| c.clone());
        let seal = view.try_get::<&AuthoritySeal>(|s| *s);
        let issued_by = view
            .target(IssuedBy::id(), 0)
            .and_then(|t| self.serial_of(t.id()));
        let mut backed_entities = Vec::new();
        self.world
            .query::<&SerialComponent>()
            .with((BackedBy::id(), doc_id))
            .build()
            .each(|s| backed_entities.push(s.0));
        backed_entities.sort_unstable();
        let holder = self.effective_claim_holder(doc_serial)?;

        let seal_intact = seal.is_some_and(|s| s.intact);
        let verdict = match seal {
            None => SealVerdict::Unsealed,
            Some(AuthoritySeal {
                forged_quality: None,
                intact: true,
                ..
            }) => SealVerdict::AuthenticIntact,
            Some(AuthoritySeal {
                forged_quality: None,
                intact: false,
                ..
            }) => SealVerdict::AuthenticBroken,
            Some(AuthoritySeal {
                forged_quality: Some(quality),
                ..
            }) => {
                if scrutiny_skill >= quality {
                    SealVerdict::DetectedForgery { quality }
                } else {
                    SealVerdict::ConvincingForgery { quality }
                }
            }
        };

        let active_claim = claim.as_ref().is_some_and(|c| !c.revoked);
        let appears_enforceable = active_claim
            && seal_intact
            && matches!(
                verdict,
                SealVerdict::AuthenticIntact | SealVerdict::ConvincingForgery { .. }
            );
        let objectively_authentic = active_claim && verdict == SealVerdict::AuthenticIntact;

        let description = self.format_claim_description(
            doc_serial,
            &doc_name,
            claim.as_ref(),
            seal.as_ref(),
            verdict,
            holder,
            scrutiny_skill,
        );

        Ok(ClaimInspection {
            document: doc_serial,
            claim,
            seal,
            issued_by,
            backed_entities,
            holder,
            seal_intact,
            verdict,
            appears_enforceable,
            objectively_authentic,
            description,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn format_claim_description(
        &self,
        doc_serial: Serial,
        doc_name: &str,
        claim: Option<&ClaimRecord>,
        seal: Option<&AuthoritySeal>,
        verdict: SealVerdict,
        holder: ClaimControl,
        scrutiny_skill: u16,
    ) -> String {
        let label_of = |serial: Serial| -> String {
            self.by_serial
                .get(&serial)
                .and_then(|&id| {
                    self.world
                        .entity_from_id(id)
                        .try_get::<&Name>(|n| n.0.clone())
                })
                .map_or_else(|| serial.to_string(), |name| format!("{name} ({serial})"))
        };
        let claim_part = match claim {
            Some(c) => format!(
                "'{}' [{} -> {}, {}gp{}]",
                c.claim_label,
                label_of(c.subject),
                label_of(c.beneficiary),
                c.obligation_amount,
                if c.revoked { ", REVOKED" } else { "" }
            ),
            None => "no written claim".to_string(),
        };
        let seal_part = match (seal, verdict) {
            (None, _) => "unsealed parchment".to_string(),
            (Some(s), SealVerdict::AuthenticIntact) => {
                format!("intact wax seal of {}", label_of(s.issuer))
            }
            (Some(s), SealVerdict::AuthenticBroken) => {
                format!("BROKEN wax seal of {}", label_of(s.issuer))
            }
            (Some(s), SealVerdict::DetectedForgery { quality }) => format!(
                "COUNTERFEIT seal purporting to be {} DETECTED (quality {quality} vs scrutiny {scrutiny_skill}{})",
                label_of(s.issuer),
                if s.intact { "" } else { ", seal broken" }
            ),
            (Some(s), SealVerdict::ConvincingForgery { quality }) => format!(
                "{} wax seal purporting to be {} (passes scrutiny {scrutiny_skill}, forged quality {quality})",
                if s.intact { "intact" } else { "BROKEN" },
                label_of(s.issuer),
            ),
            (Some(s), SealVerdict::Unsealed) => format!("unsealed ({})", label_of(s.issuer)),
        };
        let custody_part = match holder {
            ClaimControl::HeldOnCursor {
                mobile,
                via_container: Some(c),
            } => format!("held on cursor by {} via container {c}", label_of(mobile)),
            ClaimControl::HeldOnCursor {
                mobile,
                via_container: None,
            } => format!("held on cursor by {}", label_of(mobile)),
            ClaimControl::PossessedBy {
                mobile,
                via_container: Some(c),
            } => format!("carried by {} inside {}", label_of(mobile), label_of(c)),
            ClaimControl::PossessedBy {
                mobile,
                via_container: None,
            } => format!("equipped by {}", label_of(mobile)),
            ClaimControl::OnGround {
                facet,
                pos,
                via_container: Some(c),
            } => format!(
                "resting in {} at {facet:?} ({}, {}, {})",
                label_of(c),
                pos.x,
                pos.y,
                pos.z
            ),
            ClaimControl::OnGround {
                facet,
                pos,
                via_container: None,
            } => format!(
                "lying on ground at {facet:?} ({}, {}, {})",
                pos.x, pos.y, pos.z
            ),
            ClaimControl::Unplaced => "unplaced".to_string(),
        };
        format!("{doc_name} ({doc_serial}): {claim_part}; {seal_part}; {custody_part}.")
    }

    pub(super) fn validate_document_args(
        &self,
        prefab: Option<&str>,
        placement: DocumentPlacement,
    ) -> Result<(), EcsrError> {
        if let Some(name) = prefab {
            if !self.prefabs.contains_key(name) {
                return Err(EcsrError::UnknownPrefab(name.to_string()));
            }
            if !self.is_spawnable_item(name) {
                return Err(EcsrError::NotAnItemType(name.to_string()));
            }
        }
        match placement {
            DocumentPlacement::Ground { facet, pos } => {
                self.facet_entity(facet, pos)?;
            }
            DocumentPlacement::Container { container } => {
                self.lookup_id(container)?;
            }
            DocumentPlacement::Equipped { mobile, layer } => {
                self.require_mobile(mobile)?;
                if self
                    .equipped_items(mobile)?
                    .iter()
                    .any(|&(_, taken)| taken == layer)
                {
                    return Err(EcsrError::LayerOccupied { mobile, layer });
                }
            }
        }
        Ok(())
    }

    pub(super) fn apply_document_placement(
        &mut self,
        doc: Serial,
        doc_id: Entity,
        placement: DocumentPlacement,
    ) -> Result<(), EcsrError> {
        match placement {
            DocumentPlacement::Ground { facet, pos } => {
                let facet_id = self.facet_entity(facet, pos)?;
                self.set_component(doc, doc_id, SnapshotComponent::Position(Position(pos)));
                self.relate(doc, doc_id, RelationKind::InFacet, facet_id);
            }
            DocumentPlacement::Container { container } => {
                let container_id = self.lookup_id(container)?;
                self.relate(doc, doc_id, RelationKind::ContainedIn, container_id);
            }
            DocumentPlacement::Equipped { mobile, layer } => {
                let mobile_id = self.require_mobile(mobile)?;
                self.relate(doc, doc_id, RelationKind::EquippedBy, mobile_id);
                self.set_component(doc, doc_id, SnapshotComponent::EquipSlot(EquipSlot(layer)));
            }
        }
        Ok(())
    }
}
