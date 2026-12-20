//! Component JSON of a Mirror World spirit (RFC-0006 B4).

use serde::{Deserialize, Serialize};
use uo_ecsr::{MirrorPhase, MirrorSpirit};

use super::{
    ComponentJson, facet_from_name, facet_name, mirror_phase_from_name, mirror_phase_name,
};
use crate::error::DbError;

/// `{"resonance": 420, "phase": "Resonant", "material_facet": "Felucca",
/// "mirror_facet": "Malas", "phase_hue": 1170, "anchor_strength": 800}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MirrorSpiritJson {
    resonance: u16,
    phase: String,
    material_facet: String,
    mirror_facet: String,
    phase_hue: u16,
    anchor_strength: u16,
}

impl ComponentJson for MirrorSpiritJson {
    type Domain = MirrorSpirit;

    fn from_domain(value: &MirrorSpirit) -> Self {
        Self {
            resonance: value.resonance,
            phase: mirror_phase_name(value.phase).to_string(),
            material_facet: facet_name(value.material_facet).to_string(),
            mirror_facet: facet_name(value.mirror_facet).to_string(),
            phase_hue: value.phase_hue,
            anchor_strength: value.anchor_strength,
        }
    }

    fn into_domain(self, context: &str) -> Result<MirrorSpirit, DbError> {
        if self.resonance > MirrorSpirit::MAX_SCALE {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "mirror resonance {} exceeds {}",
                    self.resonance,
                    MirrorSpirit::MAX_SCALE
                ),
            ));
        }
        if self.anchor_strength > MirrorSpirit::MAX_SCALE {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "mirror anchor_strength {} exceeds {}",
                    self.anchor_strength,
                    MirrorSpirit::MAX_SCALE
                ),
            ));
        }
        let phase = mirror_phase_from_name(&self.phase).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown mirror phase {:?}", self.phase),
            )
        })?;
        if phase != MirrorPhase::from_resonance(self.resonance) {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "mirror phase {:?} does not match resonance {}",
                    self.phase, self.resonance
                ),
            ));
        }
        let material_facet = facet_from_name(&self.material_facet).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown material_facet {:?}", self.material_facet),
            )
        })?;
        let mirror_facet = facet_from_name(&self.mirror_facet).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown mirror_facet {:?}", self.mirror_facet),
            )
        })?;
        Ok(MirrorSpirit {
            resonance: self.resonance,
            phase,
            material_facet,
            mirror_facet,
            phase_hue: self.phase_hue,
            anchor_strength: self.anchor_strength,
        })
    }
}
