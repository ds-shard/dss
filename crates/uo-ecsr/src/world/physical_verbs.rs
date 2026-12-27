//! Universal physical verbs: `Throw`, `Shove`, `Scrutinize`, `Leap` and `Taunt` (RFC-0041 §3).
//!
//! All calculations are strictly integer-only, zero-I/O, and deterministic so op-log replay
//! (`--replay-from 0`) reproduces identical state mutations and `chemistry.rs` stimuli.

use flecs_ecs::prelude::*;
use uo_types::{Direction, Facet, Notoriety, Point3D, Serial};

use crate::chemistry::StimulusReport;
use crate::components::{
    Amount, EquipSlot, ItemTag, MATERIAL_SCALE_MAX, MaterialProps, MaterialState, MobileTag, Name,
    StimulusKind, Temper, Weight,
};
use crate::world::drag::is_fixed;
use crate::world::{EcsrError, EcsrWorld, ItemRoot};

/// Default mobile weight (in stones) at `BodyScale = 100%`.
/// Scales quadratically with `BodyScale`: a `70%` goblin weighs `68`, a `100%` human `140`,
/// and a `180%` giant `453`.
pub const BASE_MOBILE_WEIGHT: u32 = 140;

/// Base throw distance in Chebyshev tiles for a `100%` actor with `0.0` Throwing skill.
pub const THROW_BASE_RANGE: u16 = 4;

/// Hard upper bound on throw distance in Chebyshev tiles.
pub const THROW_MAX_RANGE: u16 = 10;

/// Maximum Chebyshev range for `Scrutinize` (within `uo_data::MAX_LOS_RANGE`).
pub const SCRUTINIZE_MAX_RANGE: u16 = 12;

/// Fewest and most Chebyshev tiles a leap covers; one is a step.
pub const LEAP_RANGE: [u16; 2] = [2, 3];

/// Stamina a leap costs for each tile of it.
pub const LEAP_STAMINA: u16 = 5;

/// Maximum Chebyshev range of a `Taunt`.
pub const TAUNT_RANGE: u16 = 8;

/// Stamina a `Taunt` costs.
pub const TAUNT_STAMINA: u16 = 10;

/// Default strength assumed when a mobile has no `Stats` component.
pub(super) const DEFAULT_STRENGTH: u16 = 50;

/// Outcome of a successful [`EcsrWorld::throw_target`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThrowOutcome {
    /// Serial of the thrown item or mobile.
    pub target: Serial,
    /// Facet where the throw landed.
    pub facet: Facet,
    /// Starting tile of the target (or actor if held/carried).
    pub from: Point3D,
    /// Final landing tile after clamping.
    pub to: Point3D,
    /// Whether `target` is a mobile (as opposed to an item).
    pub is_mobile: bool,
    /// Weight used for capacity and impact calculations (in stones).
    pub target_weight: u32,
    /// Kinetic stimulus intensity emitted at landing (`50..=1000`).
    pub impact_intensity: u16,
    /// Summary of the `StimulusKind::Kinetic` impact applied to the landing tile.
    pub stimulus: StimulusReport,
}

/// Outcome of a successful [`EcsrWorld::shove_target`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShoveOutcome {
    /// Serial of the shoved mobile.
    pub target: Serial,
    /// Facet of the shove.
    pub facet: Facet,
    /// Tile before the shove.
    pub from: Point3D,
    /// Tile after the shove.
    pub to: Point3D,
    /// Direction of the push.
    pub direction: Direction,
}

/// Deterministic perceptual summary returned by [`EcsrWorld::scrutinize_target`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrutinyReport {
    /// Target entity serial.
    pub target: Serial,
    /// Display name.
    pub name: String,
    /// Whether `target` is a mobile.
    pub is_mobile: bool,
    /// Chebyshev distance from actor to target.
    pub distance: u16,
    /// Mobile body scale percentage, when `is_mobile` is true.
    pub body_scale: Option<u16>,
    /// Condition/state label (`"active"`, `"downed"`, `"dead"`, `"permadead"`, `"hidden"`, `"intact"`, `"ignited"`).
    pub status: String,
    /// Coarse health band for mobiles (`"healthy"`, `"injured"`, `"wounded"`, `"critical"`).
    pub hp_band: Option<&'static str>,
    /// Material condition summary for entities with `MaterialProps`/`MaterialState`.
    pub material_summary: Option<String>,
}

impl ScrutinyReport {
    /// Formats a concise single-line summary suitable for a UO `0xAE` system message.
    #[must_use]
    pub fn format_message(&self) -> String {
        let mut parts = vec![format!("{} ({}t)", self.name, self.distance)];
        if let Some(scale) = self.body_scale {
            parts.push(format!("scale {scale}%"));
        }
        parts.push(format!("state: {}", self.status));
        if let Some(hp) = self.hp_band {
            parts.push(format!("condition: {hp}"));
        }
        if let Some(mat) = &self.material_summary {
            parts.push(mat.clone());
        }
        parts.join(", ")
    }
}

/// Deterministic kinetic stimulus intensity for a thrown weight and distance (`50..=1000`).
#[must_use]
pub fn throw_impact_intensity(weight: u32, distance: u16) -> u16 {
    let raw = weight
        .clamp(1, 200)
        .saturating_mul(4)
        .saturating_add(u32::from(distance).saturating_mul(35));
    u16::try_from(raw.clamp(50, u32::from(MATERIAL_SCALE_MAX))).unwrap_or(MATERIAL_SCALE_MAX)
}

/// Maps current/max hits into a coarse diegetic health band.
#[must_use]
pub const fn hp_band(hits: u16, hits_max: u16) -> &'static str {
    if hits_max == 0 || hits == 0 {
        return "critical";
    }
    let pct = (hits as u32 * 100) / hits_max as u32;
    if pct > 75 {
        "healthy"
    } else if pct >= 40 {
        "injured"
    } else if pct >= 15 {
        "wounded"
    } else {
        "critical"
    }
}

impl EcsrWorld {
    /// Reads `actor`'s Arremesso Tátil skill base (RFC-0046; was `Throwing`) in tenths (`0..=1000`), or `0` when absent.
    #[must_use]
    pub fn throwing_skill_tenths(&self, actor: Serial) -> u16 {
        self.skills_of(actor).map_or(0, |skills| {
            skills.base(uo_types::skill_ids::ARREMESSO_TATIL)
        })
    }

    /// Computes how many stones `actor` can throw from `Stats.str_val`, `BodyScale`, and
    /// `Throwing` skill.
    #[must_use]
    pub fn throw_capacity(&self, actor: Serial) -> u32 {
        let str_val = self
            .stats_of(actor)
            .ok()
            .flatten()
            .map_or(DEFAULT_STRENGTH, |s| s.str_val);
        let scale = u32::from(self.body_scale(actor).pct());
        let skill_bonus = u32::from(self.throwing_skill_tenths(actor)) / 25;
        (u32::from(str_val) * scale) / 100 + skill_bonus
    }

    /// Maximum throw distance (in Chebyshev tiles) for `actor`.
    #[must_use]
    pub fn max_throw_range(&self, actor: Serial) -> u16 {
        let scale = self.body_scale(actor).pct();
        let scale_bonus = scale.saturating_sub(100) / 40;
        let skill_bonus = self.throwing_skill_tenths(actor) / 250;
        THROW_BASE_RANGE
            .saturating_add(scale_bonus.min(3))
            .saturating_add(skill_bonus)
            .min(THROW_MAX_RANGE)
    }

    /// Effective physical mass (in stones) of an item stack or mobile.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `target` is not in this world.
    pub fn physical_weight(&self, target: Serial) -> Result<u32, EcsrError> {
        let id = self.lookup_id(target)?;
        let view = self.world.entity_from_id(id);
        if view.has(MobileTag::id()) {
            let scale = u32::from(self.body_scale(target).pct());
            Ok((BASE_MOBILE_WEIGHT * scale * scale) / 10_000)
        } else {
            let unit_weight = u32::from(view.try_get::<&Weight>(|w| w.0).unwrap_or(1));
            let amount = u32::from(view.try_get::<&Amount>(|a| a.0).unwrap_or(1).max(1));
            Ok(unit_weight.saturating_mul(amount))
        }
    }

    /// Returns `(facet, pos)` of a mobile or item (resolving container/equipment/cursor root).
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `target` is missing, or [`EcsrError::NotOnGround`] if an
    /// item has no resolved world location.
    pub fn entity_tile(&self, target: Serial) -> Result<(Facet, Point3D), EcsrError> {
        let id = self.lookup_id(target)?;
        if self.world.entity_from_id(id).has(MobileTag::id()) {
            let snap = self.mobile_snapshot(target)?;
            return Ok((snap.facet, snap.pos));
        }
        match self.item_root(target)? {
            ItemRoot::Ground { facet, pos, .. } => Ok((facet, pos)),
            ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile } => {
                let snap = self.mobile_snapshot(mobile)?;
                Ok((snap.facet, snap.pos))
            }
            ItemRoot::Nowhere => Err(EcsrError::NotOnGround(target)),
        }
    }

    /// Validates `actor` is a living, conscious, non-permadead mobile.
    pub(crate) fn require_acting_mobile(&self, actor: Serial) -> Result<Entity, EcsrError> {
        let id = self.require_mobile(actor)?;
        if self.dead(actor).is_some() {
            return Err(EcsrError::Dead(actor));
        }
        if self.downed(actor).is_some() {
            return Err(EcsrError::InvalidFact(format!("{actor} is downed")));
        }
        if self.permadead(actor).is_some() {
            return Err(EcsrError::InvalidFact(format!("{actor} is permadead")));
        }
        Ok(id)
    }

    /// Throws `target` (an item or light mobile) to `dest` on `actor`'s facet and emits a
    /// `StimulusKind::Kinetic` impact at the landing tile via [`Self::apply_stimulus`].
    ///
    /// Callers with terrain data (`uo-world`) should clamp `dest` against walls/LOS before
    /// invoking this method.
    ///
    /// # Errors
    /// Rejects if `actor` cannot act, `target == actor`, facets differ, `target` is out of grab
    /// reach, `target` exceeds `throw_capacity`, `dest` exceeds `max_throw_range` or facet bounds,
    /// a giant mobile would land inside a [`crate::NarrowPassage`], or any on a barrier. An item
    /// thrown at a barrier lands on it.
    pub fn throw_target(
        &mut self,
        actor: Serial,
        target: Serial,
        dest: Point3D,
        tick: u64,
    ) -> Result<ThrowOutcome, EcsrError> {
        self.require_acting_mobile(actor)?;
        if actor == target {
            return Err(EcsrError::SelfTarget(actor));
        }
        let actor_snap = self.mobile_snapshot(actor)?;
        let target_id = self.lookup_id(target)?;
        let view = self.world.entity_from_id(target_id);
        let is_mobile = view.has(MobileTag::id());
        let is_item = view.has(ItemTag::id());
        if !is_mobile && !is_item {
            return Err(EcsrError::NotAnItem(target));
        }

        if is_mobile {
            if self.dead(target).is_some() {
                return Err(EcsrError::Dead(target));
            }
            if self.permadead(target).is_some() {
                return Err(EcsrError::InvalidFact(format!("{target} is permadead")));
            }
            self.require_out(target)?;
        } else {
            if is_fixed(view) {
                return Err(EcsrError::NotLiftable(target));
            }
            // Reject items held/worn by another mobile or inside another mobile's containers,
            // and never detach `Layer::Mount` without dismounting.
            match self.item_root(target)? {
                ItemRoot::Held { mobile } if mobile != actor => {
                    return Err(EcsrError::ItemAlreadyHeld(target));
                }
                ItemRoot::Worn {
                    item: outermost,
                    mobile,
                } => {
                    if mobile != actor {
                        return Err(EcsrError::NotCarried {
                            mobile: actor,
                            item: target,
                        });
                    }
                    let target_is_mount =
                        view.try_get::<&EquipSlot>(|s| s.0) == Some(uo_types::Layer::Mount);
                    let outer_is_mount = self.lookup_id(outermost).is_ok_and(|oid| {
                        self.world
                            .entity_from_id(oid)
                            .try_get::<&EquipSlot>(|s| s.0)
                            == Some(uo_types::Layer::Mount)
                    });
                    if target_is_mount || outer_is_mount {
                        return Err(EcsrError::NotLiftable(target));
                    }
                }
                ItemRoot::Nowhere => return Err(EcsrError::NotOnGround(target)),
                ItemRoot::Ground { .. } | ItemRoot::Held { .. } => {}
            }
        }

        let (target_facet, from) = self.entity_tile(target)?;
        if target_facet != actor_snap.facet {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }

        let grab_reach = self.body_scale(actor).melee_reach();
        let carried_by_actor = is_item
            && matches!(
                self.item_root(target)?,
                ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile } if mobile == actor
            );
        if !carried_by_actor && actor_snap.pos.chebyshev_distance(from) > grab_reach {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }

        let target_weight = self.physical_weight(target)?;
        let capacity = self.throw_capacity(actor);
        if target_weight > capacity {
            return Err(EcsrError::InvalidFact(format!(
                "{actor} cannot throw {target} (weight {target_weight} > capacity {capacity})"
            )));
        }

        let distance = actor_snap.pos.chebyshev_distance(dest);
        let max_range = self.max_throw_range(actor);
        if distance > max_range {
            return Err(EcsrError::InvalidFact(format!(
                "throw distance {distance} exceeds max range {max_range}"
            )));
        }
        self.facet_entity(actor_snap.facet, dest)?;

        if is_mobile
            && self.body_scale(target).is_giant()
            && self.is_narrow_passage(actor_snap.facet, dest)
        {
            return Err(EcsrError::NarrowPassageBlocked(target));
        }
        if is_mobile && self.barrier_at(actor_snap.facet, dest).is_some() {
            return Err(EcsrError::Barred(target));
        }

        if is_mobile {
            self.set_mobile_position(target, actor_snap.facet, dest)?;
        } else {
            self.place_item_on_ground(target, actor_snap.facet, dest)?;
        }

        let impact_intensity = throw_impact_intensity(target_weight, distance);
        let stimulus = self.apply_stimulus(
            actor_snap.facet,
            dest,
            0,
            None,
            StimulusKind::Kinetic,
            impact_intensity,
            tick,
        )?;

        Ok(ThrowOutcome {
            target,
            facet: actor_snap.facet,
            from,
            to: dest,
            is_mobile,
            target_weight,
            impact_intensity,
            stimulus,
        })
    }

    /// Validates that `actor` may shove `target` one tile in `direction`, returning
    /// `(facet, from, default_dest)` without mutating the world.
    ///
    /// # Errors
    /// Rejects if `actor` cannot act, `target` is not a different living unmounted mobile on the
    /// same facet, out of melee reach, too heavy/scaled to shove, at the facet edge, or blocked
    /// by a [`crate::NarrowPassage`] or a barrier.
    pub fn validate_shove(
        &self,
        actor: Serial,
        target: Serial,
        direction: Direction,
    ) -> Result<(Facet, Point3D, Point3D), EcsrError> {
        self.require_acting_mobile(actor)?;
        if actor == target {
            return Err(EcsrError::SelfTarget(actor));
        }
        self.require_mobile(target)?;
        if self.dead(target).is_some() {
            return Err(EcsrError::Dead(target));
        }
        if self.permadead(target).is_some() {
            return Err(EcsrError::InvalidFact(format!("{target} is permadead")));
        }
        self.require_out(target)?;

        let actor_snap = self.mobile_snapshot(actor)?;
        let target_snap = self.mobile_snapshot(target)?;
        if actor_snap.facet != target_snap.facet {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }
        let reach = self.body_scale(actor).melee_reach();
        if actor_snap.pos.chebyshev_distance(target_snap.pos) > reach {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }

        let actor_power = self.bodily_power(actor)?;
        let target_resist = self.bodily_power(target)?;
        if actor_power.saturating_mul(2) < target_resist {
            return Err(EcsrError::InvalidFact(format!(
                "{actor} lacks power ({actor_power}) to shove {target} ({target_resist})"
            )));
        }

        let (width, height) = target_snap.facet.dimensions();
        let dest = target_snap.pos.stepped(direction, width, height);
        if dest == target_snap.pos {
            return Err(EcsrError::OutOfFacet {
                facet: target_snap.facet,
                x: dest.x,
                y: dest.y,
            });
        }
        if self.body_scale(target).is_giant() && self.is_narrow_passage(target_snap.facet, dest) {
            return Err(EcsrError::NarrowPassageBlocked(target));
        }
        if self.barrier_at(target_snap.facet, dest).is_some() {
            return Err(EcsrError::Barred(target));
        }

        Ok((target_snap.facet, target_snap.pos, dest))
    }

    /// Shoves `target` one tile in `direction`, using `resolved_dest` when the caller resolved
    /// terrain Z in advance so only a single `Position` fact is emitted.
    ///
    /// # Errors
    /// Same validation errors as [`Self::validate_shove`].
    pub fn shove_target_to(
        &mut self,
        actor: Serial,
        target: Serial,
        direction: Direction,
        resolved_dest: Option<Point3D>,
    ) -> Result<ShoveOutcome, EcsrError> {
        let (facet, from, default_dest) = self.validate_shove(actor, target, direction)?;
        let dest = resolved_dest.unwrap_or(default_dest);
        self.set_mobile_position(target, facet, dest)?;
        Ok(ShoveOutcome {
            target,
            facet,
            from,
            to: dest,
            direction,
        })
    }

    /// Shoves `target` one tile in `direction` when within reach, eligible by `BodyScale` and
    /// strength, and the destination tile is valid and open.
    ///
    /// # Errors
    /// Rejects if `actor` cannot act, `target` is not a different living unmounted mobile on the
    /// same facet, out of melee reach, too heavy/scaled to shove, at the facet edge, or blocked
    /// by a [`crate::NarrowPassage`] or a barrier.
    pub fn shove_target(
        &mut self,
        actor: Serial,
        target: Serial,
        direction: Direction,
    ) -> Result<ShoveOutcome, EcsrError> {
        self.shove_target_to(actor, target, direction, None)
    }

    /// Inspects `target` within [`SCRUTINIZE_MAX_RANGE`] and returns a deterministic
    /// [`ScrutinyReport`]. Callers with terrain data should also verify LOS before reporting.
    ///
    /// # Errors
    /// Rejects if `actor` cannot act, `target` is unknown, on a different facet, or beyond
    /// [`SCRUTINIZE_MAX_RANGE`].
    pub fn scrutinize_target(
        &self,
        actor: Serial,
        target: Serial,
    ) -> Result<ScrutinyReport, EcsrError> {
        self.require_acting_mobile(actor)?;
        let actor_snap = self.mobile_snapshot(actor)?;
        let (target_facet, target_pos) = self.entity_tile(target)?;
        if target_facet != actor_snap.facet {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }
        let distance = actor_snap.pos.chebyshev_distance(target_pos);
        if distance > SCRUTINIZE_MAX_RANGE {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }

        let id = self.lookup_id(target)?;
        let view = self.world.entity_from_id(id);
        let is_mobile = view.has(MobileTag::id());
        // RFC-0041 invariant 1: never leak traits of hidden targets (or items worn/held by them)
        // to other actors.
        let hidden_from_actor = if is_mobile {
            target != actor && self.hidden(target).is_some()
        } else {
            match self.item_root(target)? {
                ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile } => {
                    mobile != actor && self.hidden(mobile).is_some()
                }
                ItemRoot::Ground { .. } | ItemRoot::Nowhere => false,
            }
        };
        if hidden_from_actor {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }
        let name = view
            .try_get::<&Name>(|n| n.0.clone())
            .unwrap_or_else(|| "unknown".to_string());

        let (body_scale, status, hp_band_val) = if is_mobile {
            let scale = self.body_scale(target).pct();
            let status = if self.permadead(target).is_some() {
                "permadead"
            } else if self.dead(target).is_some() {
                "dead"
            } else if self.downed(target).is_some() {
                "downed"
            } else if self.hidden(target).is_some() {
                "hidden"
            } else {
                "active"
            };
            let vitals = self.vitals_of(target)?;
            (
                Some(scale),
                status.to_string(),
                Some(hp_band(vitals.hits, vitals.hits_max)),
            )
        } else {
            let state = view.try_get::<&MaterialState>(|s| *s);
            let status = match state {
                Some(s) if s.ignited => "ignited",
                Some(s) if s.wetness >= 400 => "soaked",
                _ => "intact",
            };
            (None, status.to_string(), None)
        };

        let material_summary = match (
            view.try_get::<&MaterialProps>(|p| *p),
            view.try_get::<&MaterialState>(|s| *s),
        ) {
            (Some(props), Some(state)) => {
                let mut flags = Vec::new();
                if state.ignited {
                    flags.push("burning");
                }
                if state.wetness >= 200 {
                    flags.push("wet");
                }
                if state.contamination >= 200 {
                    flags.push("contaminated");
                }
                if flags.is_empty() {
                    Some(format!(
                        "integrity {}/{}",
                        state.integrity, props.max_integrity
                    ))
                } else {
                    Some(format!(
                        "integrity {}/{} ({})",
                        state.integrity,
                        props.max_integrity,
                        flags.join("/")
                    ))
                }
            }
            _ => None,
        };

        Ok(ScrutinyReport {
            target,
            name,
            is_mobile,
            distance,
            body_scale,
            status,
            hp_band: hp_band_val,
            material_summary,
        })
    }

    /// Whether `actor` may leap to the tile of `dest`: the facet and the stamina it costs. The
    /// caller with terrain data then resolves what lies on the way and the Z it lands on.
    ///
    /// # Errors
    /// Rejects if `actor` cannot act, rides, is held, lacks the stamina, or if `dest` is outside
    /// [`LEAP_RANGE`] or the facet, if a giant would pass a [`crate::NarrowPassage`], or if
    /// anybody would pass a barrier.
    pub fn validate_leap(&self, actor: Serial, dest: Point3D) -> Result<(Facet, u16), EcsrError> {
        self.require_acting_mobile(actor)?;
        if let Some(mount) = self.mount_of(actor) {
            return Err(EcsrError::AlreadyMounted(mount));
        }
        if self.grappled_by(actor).is_some() {
            return Err(EcsrError::Grappled(actor));
        }
        let me = self.mobile_snapshot(actor)?;
        let distance = me.pos.chebyshev_distance(dest);
        let [least, most] = LEAP_RANGE;
        if !(least..=most).contains(&distance) {
            return Err(EcsrError::InvalidFact(format!(
                "leap of {distance} tiles is not {least} to {most}"
            )));
        }
        let cost = distance * LEAP_STAMINA;
        self.require_stamina(actor, cost)?;
        self.facet_entity(me.facet, dest)?;
        let narrow =
            |&(x, y): &(u16, u16)| self.is_narrow_passage(me.facet, Point3D::new(x, y, dest.z));
        if self.body_scale(actor).is_giant() && me.pos.way_to(dest).iter().any(narrow) {
            return Err(EcsrError::NarrowPassageBlocked(actor));
        }
        let barred = |&(x, y): &(u16, u16)| {
            let over = Point3D::new(x, y, dest.z);
            self.barrier_at(me.facet, over).is_some()
        };
        if me.pos.way_to(dest).iter().any(barred) {
            return Err(EcsrError::Barred(actor));
        }
        Ok((me.facet, cost))
    }

    /// `actor` leaps to `landing`, which terrain already resolved, and tires.
    ///
    /// # Errors
    /// Same validation errors as [`Self::validate_leap`].
    pub fn leap(&mut self, actor: Serial, landing: Point3D) -> Result<(), EcsrError> {
        let (facet, cost) = self.validate_leap(actor, landing)?;
        self.set_mobile_position(actor, facet, landing)?;
        self.tire(actor, cost)?;
        Ok(())
    }

    /// The creature `target` takes `actor` for its combatant, whomever it was fighting, and
    /// `actor` tires. Callers with terrain data should also verify LOS first.
    ///
    /// # Errors
    /// Rejects if `actor` cannot act or lacks the stamina, or if `target` is not a wild creature
    /// that would fight within [`TAUNT_RANGE`]: a person, a townsperson nobody can harm, a guard,
    /// a timid creature, somebody's pet, or one that is on `actor` already.
    pub fn taunt(&mut self, actor: Serial, target: Serial) -> Result<(), EcsrError> {
        self.require_acting_mobile(actor)?;
        let refuse = |why: &str| Err(EcsrError::InvalidFact(format!("{target} {why}")));
        let Some(creature) = self.creature(target) else {
            return refuse("is no creature to taunt");
        };
        if matches!(creature.temper, Temper::Timid | Temper::Guard) {
            return refuse("heeds no taunt");
        }
        let (me, foe) = (self.mobile_snapshot(actor)?, self.mobile_snapshot(target)?);
        if foe.notoriety == Notoriety::Invulnerable {
            return Err(EcsrError::Invulnerable(target));
        }
        if self.pets().iter().any(|&(pet, _)| pet == target) {
            return refuse("heeds its master");
        }
        if me.facet != foe.facet || me.pos.chebyshev_distance(foe.pos) > TAUNT_RANGE {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }
        if self.combatant(target) == Some(actor) {
            return refuse("is on its taunter already");
        }
        self.require_stamina(actor, TAUNT_STAMINA)?;
        self.set_combatant(target, Some(actor))?;
        self.tire(actor, TAUNT_STAMINA)?;
        Ok(())
    }

    /// Refuses an effort that costs `mobile` more stamina than it has.
    pub(super) fn require_stamina(&self, mobile: Serial, cost: u16) -> Result<(), EcsrError> {
        let stam = self.vitals_of(mobile)?.stam;
        if stam < cost {
            return Err(EcsrError::InvalidFact(format!(
                "{mobile} has {stam} stamina of the {cost} it takes"
            )));
        }
        Ok(())
    }

    /// Ensures `body_scale` helper matches compile-time contract (helper for tests).
    #[cfg(test)]
    pub(crate) fn set_actor_strength(&mut self, mobile: Serial, str_val: u16) {
        let mut stats = self.stats_of(mobile).ok().flatten().unwrap_or_default();
        stats.str_val = str_val;
        let _ = self.set_stats(mobile, stats);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::NarrowPassage;

    #[test]
    fn throw_capacity_and_mobile_weight_scale_with_body_scale() {
        let mut world = EcsrWorld::new();
        let origin = Point3D::new(100, 100, 0);
        let giant = world
            .spawn_mobile("Giant", Some("Human"), Facet::Felucca, origin, None)
            .expect("giant");
        let human = world
            .spawn_mobile("Human", Some("Human"), Facet::Felucca, origin, None)
            .expect("human");
        let goblin = world
            .spawn_mobile("Goblin", Some("Human"), Facet::Felucca, origin, None)
            .expect("goblin");
        world.set_body_scale(giant, 180).expect("set giant");
        world.set_body_scale(goblin, 70).expect("set goblin");

        let goblin_w = world.physical_weight(goblin).expect("goblin w");
        let human_w = world.physical_weight(human).expect("human w");
        assert_eq!(goblin_w, 68);
        assert_eq!(human_w, 140);
        assert!(world.throw_capacity(giant) >= goblin_w);
        assert!(world.throw_capacity(human) < goblin_w);
        assert!(world.throw_capacity(giant) < human_w);
    }

    #[test]
    fn throw_item_moves_and_applies_kinetic_stimulus() {
        let mut world = EcsrWorld::new();
        world.set_fact_recording(true);
        let origin = Point3D::new(100, 100, 0);
        let dest = Point3D::new(103, 100, 0);
        let actor = world
            .spawn_mobile("Thrower", Some("Human"), Facet::Felucca, origin, None)
            .expect("actor");
        let flask = world
            .spawn_ground_item("oil_flask", Facet::Felucca, origin, 1, None)
            .expect("flask");
        let _ = world.drain_facts();

        let outcome = world.throw_target(actor, flask, dest, 10).expect("throw");
        assert_eq!(outcome.to, dest);
        assert!(!outcome.is_mobile);
        assert!(outcome.impact_intensity >= 50);
        assert!(outcome.stimulus.entities_affected >= 1);
        assert!(!world.drain_facts().is_empty());
    }

    #[test]
    fn shove_respects_narrow_passage_and_strength() {
        let mut world = EcsrWorld::new();
        let actor = world
            .spawn_mobile(
                "Bulky",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("actor");
        let target = world
            .spawn_mobile(
                "GiantTarget",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(101, 100, 0),
                None,
            )
            .expect("target");
        world.set_body_scale(actor, 180).expect("actor giant");
        world.set_body_scale(target, 160).expect("target giant");
        world
            .mark_narrow_passage(Facet::Felucca, NarrowPassage::tile(102, 100))
            .expect("passage");

        assert!(matches!(
            world.shove_target(actor, target, Direction::East),
            Err(EcsrError::NarrowPassageBlocked(s)) if s == target
        ));

        let weak = world
            .spawn_mobile(
                "Weak",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(100, 101, 0),
                None,
            )
            .expect("weak");
        world.set_actor_strength(weak, 20);
        world.set_body_scale(weak, 70).expect("tiny");
        assert!(world.shove_target(weak, target, Direction::South).is_err());

        let outcome = world
            .shove_target(actor, target, Direction::South)
            .expect("shove south");
        assert_eq!(outcome.to, Point3D::new(101, 101, 0));
    }

    #[test]
    fn scrutinize_reports_traits_and_respects_range() {
        let mut world = EcsrWorld::new();
        let actor = world
            .spawn_mobile(
                "Scout",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("actor");
        let target = world
            .spawn_mobile(
                "Og",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(105, 100, 0),
                None,
            )
            .expect("target");
        world.set_body_scale(target, 175).expect("scale");

        let report = world.scrutinize_target(actor, target).expect("scrutinize");
        assert_eq!(report.distance, 5);
        assert_eq!(report.body_scale, Some(175));
        assert_eq!(report.status, "active");
        assert!(report.format_message().contains("scale 175%"));

        let far = world
            .spawn_mobile(
                "Far",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(120, 100, 0),
                None,
            )
            .expect("far");
        assert!(matches!(
            world.scrutinize_target(actor, far),
            Err(EcsrError::OutOfReach { .. })
        ));
    }

    #[test]
    fn throw_rejects_corpse_terrain_mark_other_gear_and_mount() {
        let mut world = EcsrWorld::new();
        let origin = Point3D::new(100, 100, 0);
        let dest = Point3D::new(102, 100, 0);
        let actor = world
            .spawn_mobile("Actor", Some("Human"), Facet::Felucca, origin, None)
            .expect("actor");
        let other = world
            .spawn_mobile("Other", Some("Human"), Facet::Felucca, origin, None)
            .expect("other");
        let victim = world
            .spawn_mobile("Victim", Some("Human"), Facet::Felucca, origin, None)
            .expect("victim");

        // TerrainMark cannot be thrown.
        let mark = world
            .place_terrain_mark(
                Facet::Felucca,
                origin,
                crate::components::MarkKind::Scorch,
                500,
                1,
                0,
            )
            .expect("mark");
        assert!(matches!(
            world.throw_target(actor, mark, dest, 2),
            Err(EcsrError::NotLiftable(s)) if s == mark
        ));

        // Corpse cannot be thrown.
        let corpse = world.kill(victim).expect("kill creates corpse");
        assert!(matches!(
            world.throw_target(actor, corpse, dest, 2),
            Err(EcsrError::NotLiftable(s)) if s == corpse
        ));

        // Another mobile's worn item and backpack contents cannot be thrown.
        let other_pack = world
            .spawn_worn(other, "Backpack", uo_types::Layer::Backpack, 0x0E75, 0)
            .expect("pack");
        let other_loot = world
            .spawn_item("Gold", None, Some(0x0EED))
            .expect("other loot");
        world
            .put_in_container(other_loot, other_pack)
            .expect("put in pack");
        assert!(matches!(
            world.throw_target(actor, other_pack, dest, 2),
            Err(EcsrError::NotCarried { .. })
        ));
        assert!(matches!(
            world.throw_target(actor, other_loot, dest, 2),
            Err(EcsrError::NotCarried { .. })
        ));

        // Item held on another mobile's cursor cannot be thrown.
        let ground_item = world
            .spawn_ground_item("oil_flask", Facet::Felucca, origin, 1, None)
            .expect("flask");
        world.lift_item(other, ground_item).expect("lift");
        assert!(matches!(
            world.throw_target(actor, ground_item, dest, 2),
            Err(EcsrError::ItemAlreadyHeld(s)) if s == ground_item
        ));
        world.rollback_held_item(other).expect("drop");

        // Actor's own Layer::Mount item cannot be thrown without dismounting.
        let horse = world
            .spawn_mobile("Horse", Some("Human"), Facet::Felucca, origin, Some(0x00C8))
            .expect("horse");
        world
            .set_creature(
                horse,
                crate::components::Creature {
                    home: origin,
                    range: 0,
                    temper: crate::components::Temper::Calm,
                    damage: None,
                },
            )
            .expect("creature");
        world.tame(horse, actor).expect("tame");
        let mount_item = world.mount(actor, horse).expect("mount");
        assert!(matches!(
            world.throw_target(actor, mount_item, dest, 2),
            Err(EcsrError::NotLiftable(s)) if s == mount_item
        ));
    }

    #[test]
    fn throw_and_shove_reject_dead_permadead_and_ridden_mobiles() {
        let mut world = EcsrWorld::new();
        let origin = Point3D::new(100, 100, 0);
        let dest = Point3D::new(102, 100, 0);
        let giant = world
            .spawn_mobile("Giant", Some("Human"), Facet::Felucca, origin, None)
            .expect("giant");
        world.set_body_scale(giant, 180).expect("giant scale");

        // Dead mobile.
        let dead = world
            .spawn_mobile("Ghost", Some("Human"), Facet::Felucca, origin, None)
            .expect("ghost");
        world.set_body_scale(dead, 70).expect("small");
        let _ = world.kill(dead).expect("kill");
        assert!(matches!(
            world.throw_target(giant, dead, dest, 2),
            Err(EcsrError::Dead(s)) if s == dead
        ));
        assert!(matches!(
            world.shove_target(giant, dead, Direction::East),
            Err(EcsrError::Dead(s)) if s == dead
        ));

        // Permadead mobile.
        let permadead = world
            .spawn_mobile("Fallen", Some("Human"), Facet::Felucca, origin, None)
            .expect("fallen");
        world.set_body_scale(permadead, 70).expect("small");
        world.enlist_explorer(permadead).expect("enlist");
        for i in 0..=crate::components::KNOCKOUT_CHARGES_DEFAULT {
            let outcome = world
                .knock_out(permadead, Some(giant), i as u64, (i as u64) + 10)
                .expect("ko");
            if matches!(outcome, crate::world::KnockoutOutcome::Downed { .. }) {
                world
                    .revive_downed(permadead, giant, (i as u64) + 1)
                    .expect("revive");
            }
        }
        assert!(world.permadead(permadead).is_some());
        assert!(world.throw_target(giant, permadead, dest, 2).is_err());
        assert!(
            world
                .shove_target(giant, permadead, Direction::East)
                .is_err()
        );

        // Ridden mount.
        let rider = world
            .spawn_mobile("Rider", Some("Human"), Facet::Felucca, origin, None)
            .expect("rider");
        let horse = world
            .spawn_mobile("Horse", Some("Human"), Facet::Felucca, origin, Some(0x00C8))
            .expect("horse");
        world.set_body_scale(horse, 70).expect("pony");
        world
            .set_creature(
                horse,
                crate::components::Creature {
                    home: origin,
                    range: 0,
                    temper: crate::components::Temper::Calm,
                    damage: None,
                },
            )
            .expect("creature");
        world.tame(horse, rider).expect("tame");
        let _ = world.mount(rider, horse).expect("mount");
        assert!(world.throw_target(giant, horse, dest, 2).is_err());
        assert!(world.shove_target(giant, horse, Direction::East).is_err());
    }

    #[test]
    fn scrutinize_rejects_hidden_target_for_other_actors() {
        let mut world = EcsrWorld::new();
        let origin = Point3D::new(100, 100, 0);
        let scout = world
            .spawn_mobile("Scout", Some("Human"), Facet::Felucca, origin, None)
            .expect("scout");
        let rogue = world
            .spawn_mobile(
                "Rogue",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(102, 100, 0),
                None,
            )
            .expect("rogue");
        world.hide(rogue, 5).expect("hide rogue");

        // Another actor cannot scrutinize a hidden target.
        assert!(matches!(
            world.scrutinize_target(scout, rogue),
            Err(EcsrError::OutOfReach { .. })
        ));
        // Self-scrutiny remains allowed.
        let self_report = world.scrutinize_target(rogue, rogue).expect("self");
        assert_eq!(self_report.status, "hidden");

        // An item worn or held by a hidden mobile is also hidden from other actors, and
        // `mobile_snapshot` rejects item serials.
        let shirt = world
            .spawn_worn(rogue, "shirt", uo_types::Layer::Shirt, 0x1517, 0)
            .expect("shirt");
        assert!(matches!(
            world.mobile_snapshot(shirt),
            Err(EcsrError::NotAMobile(serial)) if serial == shirt
        ));
        assert!(matches!(
            world.scrutinize_target(scout, shirt),
            Err(EcsrError::OutOfReach { .. })
        ));
        let rogue_shirt = world.scrutinize_target(rogue, shirt).expect("own shirt");
        assert_eq!(rogue_shirt.status, "intact");
    }
}
