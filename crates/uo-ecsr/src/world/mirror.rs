//! The Mirror World: spirits, entanglement and resonance.

use super::*;

impl EcsrWorld {
    /// Spawns a [`MirrorSpirit`] mobile at congruent coordinates `at` in `mirror_facet`.
    ///
    /// # Errors
    /// [`EcsrError::OutOfFacet`] if `at` is outside `mirror_facet`, or
    /// [`EcsrError::SerialSpaceExhausted`] if no mobile serial remains.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_mirror_spirit(
        &mut self,
        name: impl Into<String>,
        body: u16,
        material_facet: Facet,
        mirror_facet: Facet,
        at: Point3D,
        phase_hue: u16,
        anchor_strength: u16,
    ) -> Result<Serial, EcsrError> {
        let facet_id = self.facet_entity(mirror_facet, at)?;
        let serial = self.serials.alloc_mobile()?;
        let id = self.spawn_entity(serial, true, None);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        self.set_component(serial, id, SnapshotComponent::Position(Position(at)));
        self.set_component(serial, id, SnapshotComponent::Facing(Facing::default()));
        self.set_component(serial, id, SnapshotComponent::WarMode(WarMode::default()));
        self.set_component(serial, id, SnapshotComponent::Body(Body(body)));
        self.set_component(serial, id, SnapshotComponent::Hue(Hue(phase_hue)));
        self.set_component(
            serial,
            id,
            SnapshotComponent::MirrorSpirit(MirrorSpirit {
                resonance: 0,
                phase: MirrorPhase::Latent,
                material_facet,
                mirror_facet,
                phase_hue,
                anchor_strength: anchor_strength.min(MirrorSpirit::MAX_SCALE),
            }),
        );
        self.relate(serial, id, RelationKind::InFacet, facet_id);
        self.sync_grid(serial, id);
        Ok(serial)
    }

    /// Attaches or updates a [`MirrorSpirit`] component on any existing mobile or item entity.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `serial` is not in the world.
    pub fn set_mirror_spirit(
        &mut self,
        serial: Serial,
        spirit: MirrorSpirit,
    ) -> Result<(), EcsrError> {
        let id = self.lookup_id(serial)?;
        self.set_component(serial, id, SnapshotComponent::MirrorSpirit(spirit));
        Ok(())
    }

    /// Reads the [`MirrorSpirit`] component of `serial`, if any.
    #[must_use]
    pub fn mirror_spirit(&self, serial: Serial) -> Option<MirrorSpirit> {
        let id = self.by_serial.get(&serial).copied()?;
        self.world
            .entity_from_id(id)
            .try_get::<&MirrorSpirit>(|s| *s)
    }

    /// Every [`MirrorSpirit`] entity in the world, sorted by ascending [`Serial`].
    #[must_use]
    pub fn mirror_spirits(&self) -> Vec<(Serial, MirrorSpirit)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &MirrorSpirit)>()
            .build()
            .each(|(serial, spirit)| out.push((serial.0, *spirit)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Adds a symmetric `EntangledWith` relationship between `a` and `b`.
    ///
    /// # Errors
    /// [`EcsrError::SelfEntanglement`] when `a == b`, or [`EcsrError::UnknownSerial`] if either
    /// entity is missing.
    pub fn entangle_entities(&mut self, a: Serial, b: Serial) -> Result<(), EcsrError> {
        if a == b {
            return Err(EcsrError::SelfEntanglement(a));
        }
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        if !self
            .world
            .entity_from_id(a_id)
            .has((EntangledWith::id(), b_id))
        {
            self.relate(a, a_id, RelationKind::EntangledWith, b_id);
        }
        Ok(())
    }

    /// Removes the symmetric `EntangledWith` relationship between `a` and `b`, if present.
    ///
    /// # Errors
    /// [`EcsrError::SelfEntanglement`] when `a == b`, or [`EcsrError::UnknownSerial`] if either
    /// entity is missing.
    pub fn sever_entanglement(&mut self, a: Serial, b: Serial) -> Result<(), EcsrError> {
        if a == b {
            return Err(EcsrError::SelfEntanglement(a));
        }
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        self.unrelate_pair(a, a_id, RelationKind::EntangledWith, b_id);
        Ok(())
    }

    /// Returns `true` if `a` and `b` share a symmetric `EntangledWith` relationship.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if either entity is missing.
    pub fn are_entangled(&self, a: Serial, b: Serial) -> Result<bool, EcsrError> {
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        Ok(self
            .world
            .entity_from_id(a_id)
            .has((EntangledWith::id(), b_id)))
    }

    /// Returns all serials entangled with `serial`, sorted ascending.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `serial` is missing.
    pub fn entangled_entities(&self, serial: Serial) -> Result<Vec<Serial>, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);
        let mut out = Vec::new();
        let mut index = 0;
        while let Some(target) = view.target(EntangledWith::id(), index) {
            index += 1;
            if let Some(target_serial) = self.serial_of(target.id()) {
                out.push(target_serial);
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// Propagates a deterministic perturbation from `anchor` across `EntangledWith` pairs
    /// (weighted by each spirit's `anchor_strength`, attenuating by half per hop).
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `anchor` is missing.
    pub fn propagate_mirror_perturbation(
        &mut self,
        anchor: Serial,
        intensity: u16,
    ) -> Result<MirrorCascadeSummary, EcsrError> {
        let _ = self.lookup_id(anchor)?;
        let mut summary = MirrorCascadeSummary {
            anchor,
            intensity,
            ..MirrorCascadeSummary::default()
        };
        if intensity == 0 {
            return Ok(summary);
        }

        let mut visited = BTreeSet::new();
        visited.insert(anchor);
        let mut queue = VecDeque::new();
        queue.push_back((anchor, u32::from(intensity)));

        while let Some((curr, curr_impulse)) = queue.pop_front() {
            if curr_impulse == 0 {
                continue;
            }
            for neighbor in self.entangled_entities(curr)? {
                if !visited.insert(neighbor) {
                    continue;
                }
                let neighbor_id = self.lookup_id(neighbor)?;
                if let Some(mut spirit) = self.mirror_spirit(neighbor) {
                    let strength = u32::from(spirit.anchor_strength.min(MirrorSpirit::MAX_SCALE));
                    let delta_u32 = (curr_impulse * strength) / u32::from(MirrorSpirit::MAX_SCALE);
                    if delta_u32 == 0 {
                        continue;
                    }
                    summary.affected_spirits.push(neighbor);
                    summary.inverted_echo_intensity =
                        summary.inverted_echo_intensity.saturating_add(delta_u32);

                    let delta_u16 = u16::try_from(delta_u32).unwrap_or(MirrorSpirit::MAX_SCALE);
                    let old_res = spirit.resonance;
                    let old_phase = spirit.phase;
                    let old_hue = spirit.phase_hue;
                    let new_res = old_res
                        .saturating_add(delta_u16)
                        .min(MirrorSpirit::MAX_SCALE);
                    let new_phase = MirrorPhase::from_resonance(new_res);
                    let new_hue = if new_phase != old_phase {
                        new_phase.spectral_hue()
                    } else {
                        old_hue
                    };

                    if new_res != old_res || new_phase != old_phase || new_hue != old_hue {
                        spirit.resonance = new_res;
                        spirit.phase = new_phase;
                        spirit.phase_hue = new_hue;
                        self.set_component(
                            neighbor,
                            neighbor_id,
                            SnapshotComponent::MirrorSpirit(spirit),
                        );
                        let current_hue = self
                            .world
                            .entity_from_id(neighbor_id)
                            .try_get::<&Hue>(|h| h.0);
                        if current_hue != Some(new_hue) {
                            self.set_component(
                                neighbor,
                                neighbor_id,
                                SnapshotComponent::Hue(Hue(new_hue)),
                            );
                        }
                    }
                    if new_phase != old_phase {
                        summary.phase_transitions.push(MirrorPhaseTransition {
                            spirit: neighbor,
                            from: old_phase,
                            to: new_phase,
                            resonance: new_res,
                            phase_hue: new_hue,
                        });
                    }
                    if new_phase == MirrorPhase::Ruptured {
                        summary.ruptured_spirits.push(neighbor);
                    }

                    let next_impulse = delta_u32 / 2;
                    if next_impulse > 0 {
                        queue.push_back((neighbor, next_impulse));
                    }
                } else {
                    let next_impulse = curr_impulse / 2;
                    if next_impulse > 0 {
                        queue.push_back((neighbor, next_impulse));
                    }
                }
            }
        }
        Ok(summary)
    }

    /// Deterministically decays resonance toward `0` for non-ruptured [`MirrorSpirit`]s, while
    /// sustaining resonance on [`MirrorPhase::Ruptured`] spirits.
    pub fn step_mirror_resonance(&mut self, decay_per_step: u16) -> Vec<MirrorPhaseTransition> {
        let mut transitions = Vec::new();
        if decay_per_step == 0 {
            return transitions;
        }
        for (serial, mut spirit) in self.mirror_spirits() {
            if spirit.phase == MirrorPhase::Ruptured || spirit.resonance == 0 {
                continue;
            }
            let Ok(id) = self.lookup_id(serial) else {
                continue;
            };
            let old_phase = spirit.phase;
            let old_hue = spirit.phase_hue;
            let new_res = spirit.resonance.saturating_sub(decay_per_step);
            let new_phase = MirrorPhase::from_resonance(new_res);
            let new_hue = if new_phase != old_phase {
                new_phase.spectral_hue()
            } else {
                old_hue
            };
            spirit.resonance = new_res;
            spirit.phase = new_phase;
            spirit.phase_hue = new_hue;
            self.set_component(serial, id, SnapshotComponent::MirrorSpirit(spirit));
            let current_hue = self.world.entity_from_id(id).try_get::<&Hue>(|h| h.0);
            if current_hue != Some(new_hue) {
                self.set_component(serial, id, SnapshotComponent::Hue(Hue(new_hue)));
            }
            if new_phase != old_phase {
                transitions.push(MirrorPhaseTransition {
                    spirit: serial,
                    from: old_phase,
                    to: new_phase,
                    resonance: new_res,
                    phase_hue: new_hue,
                });
            }
        }
        transitions
    }

    /// Produces a diegetic UO RP description of the mirror echo around `entity_serial` (either
    /// a [`MirrorSpirit`] itself or a material entity entangled with one or more spirits).
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `entity_serial` is missing.
    pub fn inspect_mirror_echo(&self, entity_serial: Serial) -> Result<String, EcsrError> {
        let id = self.lookup_id(entity_serial)?;
        let name = self
            .world
            .entity_from_id(id)
            .try_get::<&Name>(|n| n.0.clone())
            .unwrap_or_else(|| format!("entity {entity_serial}"));

        if let Some(spirit) = self.mirror_spirit(entity_serial) {
            return Ok(format_spirit_echo(&name, spirit, true));
        }

        let mut entangled_spirits = Vec::new();
        for neighbor in self.entangled_entities(entity_serial)? {
            if let Some(spirit) = self.mirror_spirit(neighbor) {
                entangled_spirits.push((neighbor, spirit));
            }
        }
        let strongest = entangled_spirits
            .iter()
            .max_by_key(|(s, spirit)| (spirit.resonance, std::cmp::Reverse(*s)));
        match strongest {
            Some((_, spirit)) => Ok(format_spirit_echo(&name, *spirit, false)),
            None => Ok(format!(
                "The air around {name} is still — no mirror entanglement stirs across the veil."
            )),
        }
    }
}

pub(super) fn format_spirit_echo(name: &str, spirit: MirrorSpirit, is_spirit: bool) -> String {
    let res = spirit.resonance;
    let mirror = spirit.mirror_facet;
    let material = spirit.material_facet;
    let hue = spirit.phase_hue;
    match (spirit.phase, is_spirit) {
        (MirrorPhase::Latent, true) => format!(
            "A pale mist-blue stillness hovers over {name} — Latent across the {mirror:?}/{material:?} veil (resonance {res}/1000, hue 0x{hue:04X})"
        ),
        (MirrorPhase::Resonant, true) => format!(
            "A faint indigo shimmer trembles around {name} — Resonant across the {mirror:?} veil (resonance {res}/1000, hue 0x{hue:04X})"
        ),
        (MirrorPhase::Manifest, true) => format!(
            "Spectral violet arcs flare around {name} — Manifest across the {mirror:?} veil (resonance {res}/1000, hue 0x{hue:04X})"
        ),
        (MirrorPhase::Ruptured, true) => format!(
            "WARNING: The {mirror:?} veil is torn around {name} — Ruptured crimson bleed against {material:?} (resonance {res}/1000, hue 0x{hue:04X})"
        ),
        (MirrorPhase::Latent, false) => format!(
            "A faint cold draft clings to {name} — Latent across the {mirror:?} veil (resonance {res}/1000)"
        ),
        (MirrorPhase::Resonant, false) => format!(
            "A faint indigo shimmer trembles around {name} — Resonant across the {mirror:?} veil (resonance {res}/1000)"
        ),
        (MirrorPhase::Manifest, false) => format!(
            "A spectral violet aura pulses around {name} — Manifest across the {mirror:?} veil (resonance {res}/1000)"
        ),
        (MirrorPhase::Ruptured, false) => format!(
            "WARNING: A jagged crimson rift bleeds from {name} — Ruptured across the {mirror:?} veil (resonance {res}/1000)"
        ),
    }
}
