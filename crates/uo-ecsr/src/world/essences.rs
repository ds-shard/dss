//! Essences and stones (RFC-0033 §3): the essences creatures leave behind, the explorers who
//! absorb and tame them, and the magic and fragment stones.
//!
//! An essence kind is an `IsA` prefab owning [`EssenceProps`] (`Essence_Goblin_Green`); a drop
//! is an item of that kind lying on the ground with an [`EssenceDrop`]. Absorbing one takes it
//! off the ground and ties it to its explorer by a non-fragmenting `(AbsorbedEssence, essence)`
//! pair that carries its taming. Every change here is a world fact, and the shard's rules (how
//! fast taming goes, what a temple charges) arrive as arguments.

use super::*;
use crate::components::{
    AbsorbedEssence, DOWNED_TICKS, ESSENCE_TAMING_MAX, EssenceColor, EssenceDrop, EssenceProps,
    ExplorerProgress, FragmentStone, GRADE_HIGHEST, GRADE_LOWEST, MagicStone, grade_rank,
};

/// How long an explorer must wait between essence active casts: 2 seconds at 20 Hz.
pub const ESSENCE_CAST_COOLDOWN_TICKS: u64 = 40;
/// Maximum range (Chebyshev tiles) of a targeted essence active.
pub const ESSENCE_CAST_RANGE: u16 = 8;
/// Default taming progress gained when casting an essence active.
pub const ESSENCE_CAST_TAMING_GAIN: u16 = 50;

/// Deterministic passive combat/stat bonuses derived from all absorbed essences
/// (RFC-0033 §3.1). Integer-only, zero floats.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EssencePassiveBonus {
    /// Flat bonus added to minimum melee damage.
    pub damage_min: u16,
    /// Flat bonus added to maximum melee damage.
    pub damage_max: u16,
    /// Flat bonus added to total armor rating.
    pub armor: u16,
    /// Flat bonus added to melee hit chance (out of `10_000`).
    pub hit_bonus: u64,
}

/// Result of casting an absorbed essence active (RFC-0033 §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EssenceCastOutcome {
    /// Essence color that drove the effect.
    pub color: EssenceColor,
    /// Active ID from `EssenceProps::active_ids[active_slot]`.
    pub active_id: u16,
    /// Soul power spent by this cast.
    pub soul_spent: u16,
    /// Soul power remaining after the cast.
    pub soul_left: u16,
    /// New `taming_progress` after the cast.
    pub taming_progress: u16,
    /// Whether the untamed essence suffered deterministic behavioral drift.
    pub drifted: bool,
    /// Damage applied to `target` (`0` for self-utility casts).
    pub damage: u16,
    /// Hits restored to the recipient (`Black` siphon or `Blue` mend).
    pub healed: u16,
    /// Recoil hits taken by the caster due to behavioral drift (`0` when controlled).
    pub recoil: u16,
    /// Whether poison was applied to `target`.
    pub poisoned: bool,
    /// Whether poison was cured on the recipient.
    pub cured: bool,
    /// Corpse serial if the cast killed a non-explorer target (or permadead explorer).
    pub corpse: Option<Serial>,
}

/// A cast that passed every check ([`EcsrWorld::cast_essence_active`]): what it goes by.
struct ReadyCast {
    /// The caster's entity.
    id: Entity,
    absorbed: AbsorbedEssence,
    props: EssenceProps,
    active_id: u16,
    soul_cost: u16,
    /// The caster's progression, before the cast is paid.
    progress: ExplorerProgress,
    is_utility: bool,
    /// Whom the cast lands on.
    recipient: Serial,
}

/// Soul power cost to invoke one active power of an essence with `props`.
/// Grade 9 costs `2`, grade 8 costs `3`, ..., grade 1 costs `10`.
#[must_use]
pub const fn essence_cast_soul_cost(props: EssenceProps) -> u16 {
    1 + grade_rank(props.grade) as u16
}

/// Drift odds out of [`ESSENCE_TAMING_MAX`] for an essence at `taming_progress`.
/// Starts at 500/1000 (50%) when untamed and falls linearly to `0` at full taming.
#[must_use]
pub const fn essence_drift_chance(taming_progress: u16) -> u16 {
    if taming_progress >= ESSENCE_TAMING_MAX {
        return 0;
    }
    (ESSENCE_TAMING_MAX - taming_progress) / 2
}

/// Deterministic splitmix-style mixer for integer-only drift checks.
const fn mix_u64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Whether casting `essence` held by `explorer` at `taming_progress` and tick `now` suffers
/// untamed behavioral drift. Fully deterministic and replay-safe (zero RNG, zero floats).
#[must_use]
pub const fn essence_will_drift(
    explorer: Serial,
    essence: Serial,
    taming_progress: u16,
    now: u64,
) -> bool {
    let chance = essence_drift_chance(taming_progress);
    if chance == 0 {
        return false;
    }
    let seed =
        (explorer.raw() as u64) ^ (essence.raw() as u64).rotate_left(19) ^ now.rotate_left(37);
    (mix_u64(seed) % ESSENCE_TAMING_MAX as u64) < chance as u64
}

/// Whether `(color, active_slot)` is a self/ally utility active rather than an offensive strike.
#[must_use]
pub const fn essence_active_is_utility(color: EssenceColor, active_slot: u8) -> bool {
    matches!(
        (color, active_slot),
        (EssenceColor::Blue, _) | (EssenceColor::Rainbow, 3)
    )
}

/// Effective color behavior for `(color, active_slot)` (expanding `Rainbow` slots `0..4`).
const fn effective_color(color: EssenceColor, active_slot: u8) -> EssenceColor {
    match (color, active_slot) {
        (EssenceColor::Rainbow, 1) => EssenceColor::Green,
        (EssenceColor::Rainbow, 2) => EssenceColor::Black,
        (EssenceColor::Rainbow, 3) => EssenceColor::Blue,
        (EssenceColor::Rainbow, _) => EssenceColor::Red,
        (other, _) => other,
    }
}

/// Hits the active power in `active_slot` of an essence with `props` takes from its target when it
/// does not drift; `0` for a power that strikes nobody.
#[must_use]
pub const fn essence_strike_damage(props: EssenceProps, active_slot: u8) -> u16 {
    strike_damage(effective_color(props.color, active_slot), props.grade)
}

/// How far above the lowest an essence of `grade` is ([`grade_rank`]): `1` for grades 10 and 9,
/// `9` for grade 1.
const fn tier_of(grade: u8) -> u16 {
    grade_rank(grade) as u16
}

/// Hits a strike of `color`, already expanded ([`effective_color`]), takes at `grade`.
const fn strike_damage(color: EssenceColor, grade: u8) -> u16 {
    let tier = tier_of(grade);
    match color {
        EssenceColor::Green | EssenceColor::Black => 4 + tier * 2,
        EssenceColor::Yellow => 5 + tier * 2,
        EssenceColor::White => 6 + tier * 3,
        EssenceColor::Red | EssenceColor::Rainbow => 7 + tier * 3,
        EssenceColor::Blue => 0,
    }
}

/// Hits a strike of `color` gives its caster back at `grade`.
const fn siphon(color: EssenceColor, grade: u8) -> u16 {
    match color {
        EssenceColor::Black => 2 + tier_of(grade),
        _ => 0,
    }
}

/// Gives the essence relation its Flecs traits; `EcsrWorld::new` calls it once.
pub(super) fn register_components(world: &World) {
    world
        .component::<AbsorbedEssence>()
        .add(flecs::DontFragment);
}

impl EcsrWorld {
    /// Defines essence kind `name` (RFC-0033 §3.1): a prefab its drops share, with `props`,
    /// the `graphic` and `hue` a drop shows, and the name "an essence".
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] for a bad name or a grade outside 9..=1, before anything
    /// changes.
    pub fn define_essence(
        &mut self,
        name: &str,
        props: EssenceProps,
        graphic: u16,
        hue: u16,
    ) -> Result<(), EcsrError> {
        if !(GRADE_HIGHEST..=GRADE_LOWEST).contains(&props.grade) {
            return Err(EcsrError::InvalidPrefab(format!(
                "essence {name} has grade {}, outside {GRADE_LOWEST}..={GRADE_HIGHEST}",
                props.grade
            )));
        }
        self.define_prefab(
            name,
            &[
                SnapshotComponent::Body(Body(graphic)),
                SnapshotComponent::EssenceProps(props),
                SnapshotComponent::Hue(Hue(hue)),
                SnapshotComponent::Name(Name("an essence".to_string())),
            ],
        )
    }

    /// Defines `item_type`, an item type of magic stones of `grade` (RFC-0033 §3.1).
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] for a grade outside `1..=10`, and the errors of
    /// [`Self::define_item_type`].
    pub fn define_magic_stone(
        &mut self,
        item_type: &str,
        look: (&str, u16, u16, u16),
        grade: u8,
    ) -> Result<(), EcsrError> {
        if !(GRADE_HIGHEST..=GRADE_LOWEST).contains(&grade) {
            return Err(EcsrError::InvalidPrefab(format!(
                "magic stone {item_type} has grade {grade}, outside {GRADE_LOWEST}..={GRADE_HIGHEST}"
            )));
        }
        let (name, graphic, hue, weight) = look;
        self.define_item_type(
            item_type,
            &[
                SnapshotComponent::Name(Name(name.to_string())),
                SnapshotComponent::Body(Body(graphic)),
                SnapshotComponent::Hue(Hue(hue)),
                SnapshotComponent::Weight(Weight(weight)),
                SnapshotComponent::MagicStone(MagicStone { grade }),
            ],
        )
    }

    /// What essence `serial` grants, shared from its kind, if it is an essence.
    #[must_use]
    pub fn essence_props(&self, serial: Serial) -> Option<EssenceProps> {
        let id = self.by_serial.get(&serial)?;
        self.world
            .entity_from_id(*id)
            .try_get::<&EssenceProps>(|props| *props)
    }

    /// The name of the kind essence `serial` is of (`Essence_Goblin_Green`), if it is an essence.
    #[must_use]
    pub fn essence_kind(&self, serial: Serial) -> Option<String> {
        self.essence_props(serial)?;
        let id = self.by_serial.get(&serial)?;
        self.prefab_name_of(self.world.entity_from_id(*id))
    }

    /// The essence still to be absorbed that `serial` is, if it is one: when it fades. It may
    /// lie on the ground or be held, carried or in a corpse.
    #[must_use]
    pub fn essence_drop(&self, serial: Serial) -> Option<EssenceDrop> {
        let id = self.by_serial.get(&serial)?;
        self.world
            .entity_from_id(*id)
            .try_get::<&EssenceDrop>(|drop| *drop)
    }

    /// Every essence still to be absorbed, wherever it is, by serial. What the fading planner
    /// reads is [`Self::fading_essences`].
    #[must_use]
    pub fn essence_drops(&self) -> Vec<(Serial, EssenceDrop)> {
        let mut out = Vec::new();
        self.queries
            .essence_drops
            .each(|(serial, drop)| out.push((serial.0, *drop)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Lays an essence of kind `prefab` on the ground at `pos` of `facet`, to fade at
    /// `expires_tick` (RFC-0033 §3.2). Returns the new item.
    ///
    /// # Errors
    /// An error if no prefab is named `prefab`, it is not an essence kind, or `pos` lies off
    /// `facet`; nothing changes then.
    pub fn spawn_essence_drop(
        &mut self,
        prefab: &str,
        facet: Facet,
        pos: Point3D,
        expires_tick: u64,
    ) -> Result<Serial, EcsrError> {
        let &prefab_id = self
            .prefabs
            .get(prefab)
            .ok_or_else(|| EcsrError::UnknownPrefab(prefab.to_string()))?;
        if !self.world.entity_from_id(prefab_id).has(EssenceProps::id()) {
            return Err(DungeonRefusal::NotAnEssenceKind(prefab.to_string()).into());
        }
        self.facet_entity(facet, pos)?;
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, Some(prefab));
        self.set_component(
            serial,
            id,
            SnapshotComponent::EssenceDrop(EssenceDrop { expires_tick }),
        );
        self.place_item_on_ground(serial, facet, pos)?;
        Ok(serial)
    }

    /// The essences to fade at tick `now`, by serial: those lying on the ground whose time is
    /// up, each of which [`Self::fade_essence`] takes. One that is held, carried or in a
    /// corpse is not among them, however late, until it is back on the ground.
    #[must_use]
    pub fn fading_essences(&self, now: u64) -> Vec<Serial> {
        let mut due = Vec::new();
        self.queries.essence_drops.each(|(serial, drop)| {
            if drop.expires_tick <= now {
                due.push(serial.0);
            }
        });
        due.retain(|&essence| self.grid.contains(essence));
        due.sort_unstable();
        due
    }

    /// The essence lying on the ground as `essence` fades at tick `now` (RFC-0033 §3.3): it is
    /// gone.
    ///
    /// # Errors
    /// An error if `essence` is no essence still to be absorbed, it is not on the ground, or
    /// its time is not up; nothing changes then.
    pub fn fade_essence(&mut self, essence: Serial, now: u64) -> Result<(), EcsrError> {
        let drop = self
            .essence_drop(essence)
            .ok_or(DungeonRefusal::NotAnEssenceDrop(essence))?;
        if !self.grid.contains(essence) {
            return Err(EcsrError::NotOnGround(essence));
        }
        if now < drop.expires_tick {
            return Err(DungeonRefusal::TooSoonToFade {
                essence,
                expires_tick: drop.expires_tick,
            }
            .into());
        }
        self.despawn(essence)
    }

    /// The essences `explorer` holds, by serial, with their taming.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile.
    pub fn held_essences(
        &self,
        explorer: Serial,
    ) -> Result<Vec<(Serial, AbsorbedEssence)>, EcsrError> {
        let id = self.require_mobile(explorer)?;
        // A non-fragmenting pair that carries data reads through a query, as for kill counts.
        let mut held = Vec::new();
        self.queries.essences_held_by.run(id, |mut it| {
            while it.next() {
                let essence_id = it.pair(0).second_id().id();
                let absorbed = it.field_at::<AbsorbedEssence>(0, 0usize);
                if let Some(serial) = self.serial_of(essence_id) {
                    held.push((serial, *absorbed));
                }
            }
        });
        held.sort_by_key(|(serial, _)| *serial);
        Ok(held)
    }

    /// The progression `explorer` would be left with by absorbing the essence lying as
    /// `essence` (RFC-0033 §3.1): the rule of [`Self::absorb_essence`], for a caller that has
    /// to say why it is refused. It takes one of the explorer's essence places (as many as its
    /// level) and pays the essence's soul cost from its soul power.
    ///
    /// # Errors
    /// An error if `explorer` cannot act, `essence` is no essence still to be absorbed, every
    /// place is taken, or its soul power is short.
    pub fn progress_after_absorbing(
        &self,
        explorer: Serial,
        essence: Serial,
    ) -> Result<ExplorerProgress, EcsrError> {
        self.require_standing(explorer)?;
        self.lookup_id(essence)?;
        let props = self
            .essence_props(essence)
            .filter(|_| self.essence_drop(essence).is_some())
            .ok_or(DungeonRefusal::NotAnEssenceDrop(essence))?;
        let mut progress = self.explorer_progress(explorer)?;
        let held = self.held_essences(explorer)?.len();
        if held >= usize::from(progress.level) {
            return Err(DungeonRefusal::EssencePlacesFull {
                explorer,
                places: progress.level,
            }
            .into());
        }
        if progress.soul_power < props.soul_cost {
            return Err(DungeonRefusal::SoulPowerShort {
                explorer,
                needed: props.soul_cost,
                left: progress.soul_power,
            }
            .into());
        }
        progress.soul_power -= props.soul_cost;
        Ok(progress)
    }

    /// `explorer` absorbs the essence lying as `essence` at tick `now` (RFC-0033 §3.1), as
    /// [`Self::progress_after_absorbing`] allows. The essence leaves the ground, or whatever
    /// held it. Returns the soul power left.
    ///
    /// # Errors
    /// The errors of [`Self::progress_after_absorbing`]; nothing changes then.
    pub fn absorb_essence(
        &mut self,
        explorer: Serial,
        essence: Serial,
        now: u64,
    ) -> Result<u16, EcsrError> {
        let progress = self.progress_after_absorbing(explorer, essence)?;
        let id = self.require_mobile(explorer)?;
        let essence_id = self.lookup_id(essence)?;
        self.set_component(explorer, id, SnapshotComponent::ExplorerProgress(progress));
        self.detach(essence, essence_id);
        self.remove_component(essence, essence_id, ComponentKind::EssenceDrop);
        self.relate_with_data(
            explorer,
            id,
            RelationKind::AbsorbedEssence,
            essence_id,
            Some(RelationData::AbsorbedEssence(AbsorbedEssence {
                taming_progress: 0,
                absorbed_tick: now,
            })),
        );
        Ok(progress.soul_power)
    }

    /// Tames the essence `explorer` holds by `delta`, up to [`ESSENCE_TAMING_MAX`] (RFC-0033
    /// §3.1; the Essence Taming skill sets the pace). Returns its taming after.
    ///
    /// # Errors
    /// An error if `explorer` does not hold `essence`, `delta` is 0, or it is fully tamed.
    pub fn advance_essence_taming(
        &mut self,
        explorer: Serial,
        essence: Serial,
        delta: u16,
    ) -> Result<u16, EcsrError> {
        let (id, essence_id, mut absorbed) = self.require_held(explorer, essence)?;
        if delta == 0 || absorbed.taming_progress >= ESSENCE_TAMING_MAX {
            return Err(DungeonRefusal::TamingStill { explorer, essence }.into());
        }
        absorbed.taming_progress = absorbed
            .taming_progress
            .saturating_add(delta)
            .min(ESSENCE_TAMING_MAX);
        self.relate_with_data(
            explorer,
            id,
            RelationKind::AbsorbedEssence,
            essence_id,
            Some(RelationData::AbsorbedEssence(absorbed)),
        );
        Ok(absorbed.taming_progress)
    }

    /// Takes the essence `explorer` holds out of it: its soul cost comes back and the essence
    /// is gone. The temple does it for a fee ([`Self::pay_to_remove_essence`]).
    ///
    /// # Errors
    /// An error if `explorer` cannot act or does not hold `essence`.
    pub fn remove_essence(&mut self, explorer: Serial, essence: Serial) -> Result<(), EcsrError> {
        self.require_standing(explorer)?;
        let (id, essence_id, _) = self.require_held(explorer, essence)?;
        let cost = self
            .essence_props(essence)
            .map_or(0, |props| props.soul_cost);
        let mut progress = self.explorer_progress(explorer)?;
        progress.soul_power = progress
            .soul_power
            .saturating_add(cost)
            .min(progress.soul_power_max.max(progress.soul_power));
        self.set_component(explorer, id, SnapshotComponent::ExplorerProgress(progress));
        remove_relation(
            self.world.entity_from_id(id),
            RelationKind::AbsorbedEssence,
            essence_id,
        );
        self.record(Fact::RemoveRelation(SnapshotRelation {
            subject: explorer,
            kind: RelationKind::AbsorbedEssence,
            target: RelationTarget::Entity(essence),
            data: None,
        }));
        self.despawn(essence)
    }

    /// Aggregated passive combat/stat bonuses from all essences held by `mobile`
    /// (RFC-0033 §3.1). Returns zeros in O(1) for non-explorers.
    #[must_use]
    pub fn essence_passive_bonus(&self, mobile: Serial) -> EssencePassiveBonus {
        if !self.is_explorer(mobile) {
            return EssencePassiveBonus::default();
        }
        let Ok(held) = self.held_essences(mobile) else {
            return EssencePassiveBonus::default();
        };
        let mut bonus = EssencePassiveBonus::default();
        for (essence, absorbed) in held {
            let Some(props) = self.essence_props(essence) else {
                continue;
            };
            let tier = tier_of(props.grade);
            match props.color {
                EssenceColor::Green => {
                    bonus.damage_min = bonus.damage_min.saturating_add(tier);
                    bonus.damage_max = bonus.damage_max.saturating_add(tier);
                    bonus.hit_bonus = bonus.hit_bonus.saturating_add(u64::from(tier) * 200);
                }
                EssenceColor::Yellow => {
                    bonus.damage_max = bonus.damage_max.saturating_add(tier);
                    bonus.armor = bonus.armor.saturating_add(tier);
                    bonus.hit_bonus = bonus.hit_bonus.saturating_add(u64::from(tier) * 150);
                }
                EssenceColor::Black => {
                    bonus.damage_min = bonus.damage_min.saturating_add(tier);
                    bonus.damage_max = bonus.damage_max.saturating_add(tier.saturating_mul(2));
                }
                EssenceColor::White => {
                    bonus.damage_min = bonus.damage_min.saturating_add(tier.saturating_mul(2));
                    bonus.damage_max = bonus.damage_max.saturating_add(tier.saturating_mul(2));
                }
                EssenceColor::Red => {
                    bonus.damage_min = bonus.damage_min.saturating_add(tier.saturating_mul(2));
                    bonus.damage_max = bonus.damage_max.saturating_add(tier.saturating_mul(2));
                    bonus.armor = bonus.armor.saturating_add(tier);
                }
                EssenceColor::Blue => {
                    bonus.armor = bonus.armor.saturating_add(tier.saturating_mul(2));
                    bonus.hit_bonus = bonus.hit_bonus.saturating_add(u64::from(tier) * 100);
                }
                EssenceColor::Rainbow => {
                    bonus.damage_min = bonus.damage_min.saturating_add(tier.saturating_mul(2));
                    bonus.damage_max = bonus.damage_max.saturating_add(tier.saturating_mul(2));
                    bonus.armor = bonus.armor.saturating_add(tier.saturating_mul(2));
                    bonus.hit_bonus = bonus.hit_bonus.saturating_add(u64::from(tier) * 200);
                }
            }
            // Fully tamed essences grant a small mastery bonus.
            if absorbed.taming_progress >= ESSENCE_TAMING_MAX {
                bonus.damage_max = bonus.damage_max.saturating_add(1);
                bonus.armor = bonus.armor.saturating_add(1);
            }
        }
        bonus
    }

    /// Whether `who` can be the target of an essence active: alive, on its feet, with hits left,
    /// no pet put away, and not a character whose player is logged out (both stay in
    /// the world, out of every fight).
    fn essence_can_reach(&self, who: Serial) -> bool {
        self.dead(who).is_none()
            && self.permadead(who).is_none()
            && self.downed(who).is_none()
            && !self.put_away(who)
            && self.vitals_of(who).is_ok_and(|vitals| vitals.hits > 0)
            && self
                .player_character(who)
                .is_none_or(|character| character.online)
    }

    /// Refuses a strike of `caster`, that stands as `me`, at whoever no essence of its reaches.
    fn require_strikable(
        &self,
        caster: Serial,
        me: &MobileSnapshot,
        who: Serial,
    ) -> Result<(), EcsrError> {
        if who == caster {
            return Err(EcsrError::SelfTarget(caster));
        }
        let target_snap = self.mobile_snapshot(who)?;
        if target_snap.notoriety == Notoriety::Invulnerable {
            return Err(EcsrError::Invulnerable(who));
        }
        if !self.essence_can_reach(who) {
            return Err(DungeonRefusal::EssenceCastInvalidTarget {
                explorer: caster,
                target: who,
            }
            .into());
        }
        if target_snap.facet != me.facet
            || target_snap.pos.chebyshev_distance(me.pos) > ESSENCE_CAST_RANGE
        {
            return Err(EcsrError::OutOfReach {
                attacker: caster,
                defender: who,
            });
        }
        Ok(())
    }

    /// Whether [`Self::cast_innate_active`] would land this cast now.
    ///
    /// # Errors
    /// Whatever the cast would be refused for.
    pub fn check_innate_cast(
        &self,
        creature: Serial,
        color: EssenceColor,
        grade: u8,
        target: Serial,
    ) -> Result<(), EcsrError> {
        self.require_mobile(creature)?;
        if self.creature(creature).is_none() {
            return Err(EcsrError::InvalidFact(format!("{creature} is no creature")));
        }
        if !(GRADE_HIGHEST..=GRADE_LOWEST).contains(&grade) || essence_active_is_utility(color, 0) {
            return Err(EcsrError::InvalidFact(format!(
                "no creature strikes with a {color:?} essence of grade {grade}"
            )));
        }
        if self.vitals_of(creature)?.hits == 0 {
            return Err(EcsrError::Dead(creature));
        }
        let me = self.mobile_snapshot(creature)?;
        self.require_strikable(creature, &me, target)
    }

    /// `creature` strikes `target` at tick `now` with the power its kind is made of (RFC-0033
    /// §3.3): what the first active of an essence of `color` and `grade` does. It is its own
    /// power, so it pays no soul for it and never drifts. Returns the corpse, if one is left.
    ///
    /// # Errors
    /// Refuses, and changes nothing, if `creature` is no living creature, no essence of that
    /// color and grade strikes, or `target` is out of range or beyond the reach of an essence.
    pub fn cast_innate_active(
        &mut self,
        creature: Serial,
        color: EssenceColor,
        grade: u8,
        target: Serial,
        now: u64,
    ) -> Result<Option<Serial>, EcsrError> {
        self.check_innate_cast(creature, color, grade, target)?;
        let color = effective_color(color, 0);
        let damage = strike_damage(color, grade);
        let (_, corpse) =
            self.land_strike(creature, target, damage, color == EssenceColor::Green, now)?;
        let heal = siphon(color, grade);
        if heal > 0 {
            self.regenerate(creature, heal, 0, 0)?;
        }
        Ok(corpse)
    }

    /// `caster`'s essence takes `damage` hits from `struck`, which falls with none left and is
    /// else poisoned if the essence is `poisonous` and no poison is in it yet. Returns whether
    /// this poisoned it, and the corpse, if one is left.
    fn land_strike(
        &mut self,
        caster: Serial,
        struck: Serial,
        damage: u16,
        poisonous: bool,
        now: u64,
    ) -> Result<(bool, Option<Serial>), EcsrError> {
        let left = self.vitals_of(struck)?.hits.saturating_sub(damage);
        self.set_hits(struck, left)?;
        if left == 0 {
            let wake = now.saturating_add(DOWNED_TICKS);
            let gone = !self.is_explorer(struck)
                || matches!(
                    self.knock_out(struck, Some(caster), now, wake)?,
                    KnockoutOutcome::Permadead
                );
            let corpse = if gone { Some(self.kill(struck)?) } else { None };
            return Ok((false, corpse));
        }
        if poisonous && self.poison_of(struck).is_none() {
            self.poison(struck, 0)?;
            return Ok((true, None));
        }
        Ok((false, None))
    }

    /// Whether [`Self::cast_essence_active`] would land this cast now. The shard asks before
    /// the law weighs the cast, so one that does nothing is no attack.
    ///
    /// # Errors
    /// Whatever the cast would be refused for.
    pub fn check_essence_cast(
        &self,
        explorer: Serial,
        essence: Serial,
        active_slot: u8,
        target: Option<Serial>,
    ) -> Result<(), EcsrError> {
        self.ready_cast(explorer, essence, active_slot, target)
            .map(|_| ())
    }

    /// Checks everything a cast needs and returns what it goes by. Changes nothing.
    fn ready_cast(
        &self,
        explorer: Serial,
        essence: Serial,
        active_slot: u8,
        target: Option<Serial>,
    ) -> Result<ReadyCast, EcsrError> {
        let id = self.require_standing(explorer)?;
        let (_, _, absorbed) = self.require_held(explorer, essence)?;
        let props = self
            .essence_props(essence)
            .ok_or(DungeonRefusal::NotHeld { explorer, essence })?;
        let slot_ok = active_slot < 4
            && (active_slot == 0 || props.is_guardian || props.color == EssenceColor::Rainbow);
        let active_id = if slot_ok {
            props.active_ids[usize::from(active_slot)]
        } else {
            0
        };
        if active_id == 0 {
            return Err(DungeonRefusal::InvalidEssenceSlot {
                explorer,
                essence,
                slot: active_slot,
            }
            .into());
        }
        let soul_cost = essence_cast_soul_cost(props);
        let progress = self.explorer_progress(explorer)?;
        if progress.soul_power < soul_cost {
            return Err(DungeonRefusal::SoulPowerShort {
                explorer,
                needed: soul_cost,
                left: progress.soul_power,
            }
            .into());
        }
        let is_utility = essence_active_is_utility(props.color, active_slot);
        let caster_snap = self.mobile_snapshot(explorer)?;
        let recipient = if is_utility {
            let who = target.unwrap_or(explorer);
            if who != explorer {
                let target_snap = self.mobile_snapshot(who)?;
                if !self.essence_can_reach(who) {
                    return Err(DungeonRefusal::EssenceCastInvalidTarget {
                        explorer,
                        target: who,
                    }
                    .into());
                }
                if target_snap.facet != caster_snap.facet
                    || target_snap.pos.chebyshev_distance(caster_snap.pos) > ESSENCE_CAST_RANGE
                {
                    return Err(EcsrError::OutOfReach {
                        attacker: explorer,
                        defender: who,
                    });
                }
            }
            who
        } else {
            let who =
                target.ok_or(DungeonRefusal::EssenceCastTargetRequired { explorer, essence })?;
            self.require_strikable(explorer, &caster_snap, who)?;
            who
        };
        Ok(ReadyCast {
            id,
            absorbed,
            props,
            active_id,
            soul_cost,
            progress,
            is_utility,
            recipient,
        })
    }

    /// `explorer` casts active slot `active_slot` (`0..4`) of held `essence` at tick `now`
    /// (RFC-0033 §3.1). Validates all preconditions before mutating world state.
    ///
    /// # Errors
    /// Refuses if `explorer` cannot act, does not hold `essence`, the slot is invalid/empty
    /// (or non-zero on a non-guardian non-rainbow essence), soul power is short, or `target`
    /// is missing/invalid/out of range/invulnerable/dead/knocked out.
    pub fn cast_essence_active(
        &mut self,
        explorer: Serial,
        essence: Serial,
        active_slot: u8,
        target: Option<Serial>,
        taming_delta: u16,
        now: u64,
    ) -> Result<EssenceCastOutcome, EcsrError> {
        let ReadyCast {
            id,
            absorbed,
            props,
            active_id,
            soul_cost,
            mut progress,
            is_utility,
            recipient,
        } = self.ready_cast(explorer, essence, active_slot, target)?;

        // All preconditions verified — now mutate via fact-emitting primitives.
        progress.soul_power -= soul_cost;
        self.set_component(explorer, id, SnapshotComponent::ExplorerProgress(progress));

        let tier = u16::from(grade_rank(props.grade));
        let drifted = essence_will_drift(explorer, essence, absorbed.taming_progress, now);
        let eff = effective_color(props.color, active_slot);

        let base_damage = essence_strike_damage(props, active_slot);
        let (base_heal, base_stam, base_recoil, applies_poison, cures_poison) = match eff {
            EssenceColor::Green => (0, 0, 2, true, false),
            EssenceColor::Yellow => (0, 0, 2, false, false),
            EssenceColor::Black => (siphon(eff, props.grade), 0, 2, false, false),
            EssenceColor::White | EssenceColor::Red | EssenceColor::Rainbow => {
                (0, 0, 3, false, false)
            }
            EssenceColor::Blue => (6 + tier * 3, 4 + tier * 2, 1, false, true),
        };

        let mut damage = 0;
        let mut healed = 0;
        let mut poisoned = false;
        let mut cured = false;
        let mut corpse = None;

        if base_damage > 0 {
            damage = if drifted {
                (base_damage / 2).max(1)
            } else {
                base_damage
            };
            (poisoned, corpse) =
                self.land_strike(explorer, recipient, damage, applies_poison && !drifted, now)?;
        }

        if base_heal > 0 {
            let heal = if drifted {
                (base_heal / 2).max(1)
            } else {
                base_heal
            };
            let stam = if drifted { base_stam / 2 } else { base_stam };
            let heal_target = if is_utility { recipient } else { explorer };
            let before = self.vitals_of(heal_target)?.hits;
            self.regenerate(heal_target, heal, stam, 0)?;
            healed = self.vitals_of(heal_target)?.hits.saturating_sub(before);
        }

        if cures_poison && !drifted && self.poison_of(recipient).is_some() {
            cured = self.cure(recipient)?;
        }

        let mut recoil = 0;
        if drifted && base_recoil > 0 {
            let caster_hits = self.vitals_of(explorer)?.hits;
            if caster_hits > 1 {
                let next_hits = caster_hits.saturating_sub(base_recoil).max(1);
                recoil = caster_hits - next_hits;
                self.set_hits(explorer, next_hits)?;
            }
        }

        let taming_progress = if taming_delta > 0 && absorbed.taming_progress < ESSENCE_TAMING_MAX {
            self.advance_essence_taming(explorer, essence, taming_delta)?
        } else {
            absorbed.taming_progress
        };

        Ok(EssenceCastOutcome {
            color: props.color,
            active_id,
            soul_spent: soul_cost,
            soul_left: progress.soul_power,
            taming_progress,
            drifted,
            damage,
            healed,
            recoil,
            poisoned,
            cured,
            corpse,
        })
    }

    /// The fragment stone `item` is, if it is one.
    #[must_use]
    pub fn fragment_stone(&self, item: Serial) -> Option<FragmentStone> {
        let id = self.by_serial.get(&item)?;
        self.world
            .entity_from_id(*id)
            .try_get::<&FragmentStone>(|stone| *stone)
    }

    /// Makes `item` a fragment stone with `stone`'s charges and reach (RFC-0033 §3.1); a
    /// reading spends a charge through the same call.
    ///
    /// # Errors
    /// An error if `item` is not an item.
    pub fn set_fragment_stone(
        &mut self,
        item: Serial,
        stone: FragmentStone,
    ) -> Result<(), EcsrError> {
        let id = self.require_item(item)?;
        self.set_component(item, id, SnapshotComponent::FragmentStone(stone));
        Ok(())
    }

    /// `mobile` reads the past with the fragment stone `stone` it carries, from `target_tick`
    /// up to `now` (RFC-0033 §3.2): one charge is spent. What the stone shows is read from the
    /// op-log by the shard and is no part of the world.
    ///
    /// # Errors
    /// An error if `mobile` cannot act, `stone` is no fragment stone it carries, the stone is
    /// spent, or `target_tick` is not between the stone's reach back and `now`.
    pub fn inspect_fragment_stone(
        &mut self,
        mobile: Serial,
        stone: Serial,
        target_tick: u64,
        now: u64,
    ) -> Result<FragmentStone, EcsrError> {
        self.require_standing(mobile)?;
        let item = self.require_item(stone)?;
        let mut fragment = self
            .fragment_stone(stone)
            .ok_or(DungeonRefusal::NotAFragmentStone(stone))?;
        if !matches!(self.item_root(stone)?, ItemRoot::Worn { mobile: holder, .. } if holder == mobile)
        {
            return Err(DungeonRefusal::NotCarried {
                mobile,
                item: stone,
            }
            .into());
        }
        if fragment.charges == 0 {
            return Err(DungeonRefusal::StoneSpent(stone).into());
        }
        let earliest = now.saturating_sub(fragment.lookback_ticks);
        if target_tick < earliest || target_tick > now {
            return Err(DungeonRefusal::BeyondLookback {
                target_tick,
                earliest,
                now,
            }
            .into());
        }
        fragment.charges -= 1;
        self.set_component(stone, item, SnapshotComponent::FragmentStone(fragment));
        Ok(fragment)
    }

    /// What the essence queries say about `serial`, for [`Self::query_view`].
    pub(super) fn essence_view(&self, serial: Serial) -> String {
        format!(
            "essence {:?} {:?} {:?} {:?}",
            self.essence_props(serial),
            self.essence_drop(serial),
            self.held_essences(serial).ok(),
            self.fragment_stone(serial),
        )
    }

    /// `explorer`'s entity, `essence`'s, and the absorption `explorer` holds it by.
    pub(super) fn require_held(
        &self,
        explorer: Serial,
        essence: Serial,
    ) -> Result<(Entity, Entity, AbsorbedEssence), EcsrError> {
        let id = self.require_mobile(explorer)?;
        let essence_id = self.lookup_id(essence)?;
        let absorbed = self
            .read_pair_data::<AbsorbedEssence>(id, essence_id)
            .ok_or(DungeonRefusal::NotHeld { explorer, essence })?;
        Ok((id, essence_id, absorbed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{Creature, EssenceColor, ExplorerProgress, Temper};

    const AT: Point3D = Point3D::new(100, 100, 0);

    fn goblin(soul_cost: u16) -> EssenceProps {
        EssenceProps {
            grade: 9,
            color: EssenceColor::Green,
            is_guardian: false,
            passive_id: 7,
            active_ids: [21, 0, 0, 0],
            soul_cost,
        }
    }

    fn world() -> (EcsrWorld, Serial) {
        let mut w = EcsrWorld::new();
        w.define_essence("Essence_Goblin_Green", goblin(0), 0x1F19, 0x0044)
            .unwrap_or_else(|e| panic!("define: {e}"));
        w.define_essence("Essence_Ghoul_Black", goblin(5), 0x1F19, 0x0455)
            .unwrap_or_else(|e| panic!("define: {e}"));
        let explorer = w
            .spawn_mobile("Ann", Some("Human"), Facet::Felucca, AT, None)
            .unwrap_or_else(|e| panic!("spawn: {e}"));
        (w, explorer)
    }

    fn refusal(err: EcsrError) -> DungeonRefusal {
        match err {
            EcsrError::Dungeon(refusal) => refusal,
            other => panic!("not a dungeon refusal: {other}"),
        }
    }

    #[test]
    fn a_drop_is_absorbed_tamed_and_taken_out() {
        let (mut w, ann) = world();
        let drop = w
            .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        assert_eq!(
            w.essence_props(drop),
            Some(goblin(0)),
            "shared from its kind"
        );
        assert_eq!(
            w.essence_drops(),
            vec![(
                drop,
                EssenceDrop {
                    expires_tick: 5_000
                }
            )]
        );
        assert!(w.grid().contains(drop), "it lies on the ground");

        w.absorb_essence(ann, drop, 10)
            .unwrap_or_else(|e| panic!("absorb: {e}"));
        assert!(w.essence_drops().is_empty());
        assert!(!w.grid().contains(drop), "absorbed, it is off the ground");
        assert_eq!(
            w.held_essences(ann).ok(),
            Some(vec![(
                drop,
                AbsorbedEssence {
                    taming_progress: 0,
                    absorbed_tick: 10
                }
            )])
        );

        let second = w
            .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        assert_eq!(
            refusal(
                w.absorb_essence(ann, second, 11)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::EssencePlacesFull {
                explorer: ann,
                places: 1
            },
            "level 1 holds one essence"
        );

        assert_eq!(w.advance_essence_taming(ann, drop, 600), Ok(600));
        assert_eq!(
            w.advance_essence_taming(ann, drop, 600),
            Ok(ESSENCE_TAMING_MAX)
        );
        assert!(
            w.advance_essence_taming(ann, drop, 1).is_err(),
            "fully tamed"
        );
        w.remove_essence(ann, drop)
            .unwrap_or_else(|e| panic!("remove: {e}"));
        assert_eq!(w.held_essences(ann).ok(), Some(Vec::new()));
        assert!(!w.contains(drop), "a taken-out essence is gone");
        w.absorb_essence(ann, second, 12)
            .unwrap_or_else(|e| panic!("absorb the second: {e}"));
    }

    /// RFC-0033 §3.3: only an essence on the ground fades, from its tick on. The clock runs
    /// wherever it is, so one put back on the ground late is due at once.
    #[test]
    fn only_an_essence_on_the_ground_fades_and_never_early() {
        let (mut w, ann) = world();
        let mut lay = || {
            w.spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 100)
                .unwrap_or_else(|e| panic!("drop: {e}"))
        };
        let (lying, held, carried, absorbed) = (lay(), lay(), lay(), lay());
        let pack = w
            .spawn_item("a backpack", None, Some(0x0E75))
            .unwrap_or_else(|e| panic!("pack: {e}"));
        w.equip_item(pack, ann, Layer::Backpack)
            .unwrap_or_else(|e| panic!("equip: {e}"));
        w.put_in_container(carried, pack)
            .unwrap_or_else(|e| panic!("put: {e}"));
        w.absorb_essence(ann, absorbed, 1)
            .unwrap_or_else(|e| panic!("absorb: {e}"));
        w.lift_item(ann, held)
            .unwrap_or_else(|e| panic!("lift: {e}"));

        assert_eq!(w.fading_essences(99), []);
        assert_eq!(
            w.fade_essence(lying, 99),
            Err(DungeonRefusal::TooSoonToFade {
                essence: lying,
                expires_tick: 100
            }
            .into())
        );
        assert_eq!(w.fading_essences(100), [lying]);
        for elsewhere in [held, carried] {
            assert_eq!(
                w.fade_essence(elsewhere, 1_000),
                Err(EcsrError::NotOnGround(elsewhere))
            );
        }
        for no_drop in [absorbed, pack, ann] {
            assert_eq!(
                w.fade_essence(no_drop, 1_000),
                Err(DungeonRefusal::NotAnEssenceDrop(no_drop).into())
            );
        }
        assert_eq!(w.fade_essence(lying, 100), Ok(()));
        assert!(!w.contains(lying));

        w.rollback_held_item(ann)
            .unwrap_or_else(|e| panic!("put back: {e}"));
        assert_eq!(w.fading_essences(1_000), [held], "back where it lay");
        assert!(w.contains(carried) && w.contains(absorbed));
    }

    /// What an explorer absorbed is on no tile and in no container: it goes with the explorer.
    #[test]
    fn a_deleted_character_takes_its_essences_with_it() {
        let (mut w, _) = world();
        let bob = w
            .spawn_character(1, 0, "Bob", Facet::Felucca, AT)
            .unwrap_or_else(|e| panic!("spawn: {e}"));
        let drop = w
            .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        w.absorb_essence(bob, drop, 1)
            .unwrap_or_else(|e| panic!("absorb: {e}"));
        w.delete_character(bob)
            .unwrap_or_else(|e| panic!("delete: {e}"));
        assert!(!w.contains(bob));
        assert!(!w.contains(drop), "left in the world with nowhere to be");
    }

    #[test]
    fn soul_power_pays_for_an_essence() {
        let (mut w, ann) = world();
        let ghoul = w
            .spawn_essence_drop("Essence_Ghoul_Black", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        let id = w.lookup_id(ann).unwrap_or_else(|e| panic!("{e}"));
        w.set_component(
            ann,
            id,
            SnapshotComponent::ExplorerProgress(ExplorerProgress {
                soul_power: 4,
                ..ExplorerProgress::NEW
            }),
        );
        assert_eq!(
            refusal(
                w.absorb_essence(ann, ghoul, 1)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::SoulPowerShort {
                explorer: ann,
                needed: 5,
                left: 4
            }
        );
        w.set_component(
            ann,
            id,
            SnapshotComponent::ExplorerProgress(ExplorerProgress {
                soul_power: 8,
                soul_power_max: 8,
                ..ExplorerProgress::NEW
            }),
        );
        assert_eq!(w.absorb_essence(ann, ghoul, 2), Ok(3));
        w.remove_essence(ann, ghoul)
            .unwrap_or_else(|e| panic!("remove: {e}"));
        assert_eq!(
            w.explorer_progress(ann).map(|p| p.soul_power),
            Ok(8),
            "the soul cost comes back"
        );
        assert!(matches!(
            refusal(
                w.spawn_essence_drop("Human", Facet::Felucca, AT, 1)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::NotAnEssenceKind(_)
        ));
    }

    #[test]
    fn a_reading_spends_a_charge_of_a_carried_stone() {
        let (mut w, ann) = world();
        let stone = w
            .spawn_item("a fragment stone", None, Some(0x1F1C))
            .unwrap_or_else(|e| panic!("stone: {e}"));
        let reach = |w: &mut EcsrWorld, target_tick| {
            w.inspect_fragment_stone(ann, stone, target_tick, 10_000)
        };
        assert!(matches!(
            refusal(reach(&mut w, 9_000).err().unwrap_or_else(|| panic!())),
            DungeonRefusal::NotAFragmentStone(_)
        ));
        w.set_fragment_stone(
            stone,
            FragmentStone {
                charges: 1,
                lookback_ticks: 6_000,
            },
        )
        .unwrap_or_else(|e| panic!("fragment: {e}"));
        assert!(matches!(
            refusal(reach(&mut w, 9_000).err().unwrap_or_else(|| panic!())),
            DungeonRefusal::NotCarried { .. }
        ));
        let pack = w
            .spawn_item("a backpack", None, Some(0x0E75))
            .unwrap_or_else(|e| panic!("pack: {e}"));
        w.equip_item(pack, ann, Layer::Backpack)
            .unwrap_or_else(|e| panic!("equip: {e}"));
        w.put_in_container(stone, pack)
            .unwrap_or_else(|e| panic!("put: {e}"));
        for too_far in [3_999, 10_001] {
            assert!(matches!(
                refusal(reach(&mut w, too_far).err().unwrap_or_else(|| panic!())),
                DungeonRefusal::BeyondLookback {
                    earliest: 4_000,
                    ..
                }
            ));
        }
        let left = reach(&mut w, 4_000).unwrap_or_else(|e| panic!("read: {e}"));
        assert_eq!(left.charges, 0);
        assert_eq!(w.fragment_stone(stone).map(|s| s.charges), Some(0));
        assert!(matches!(
            refusal(reach(&mut w, 9_000).err().unwrap_or_else(|| panic!())),
            DungeonRefusal::StoneSpent(_)
        ));
    }

    #[test]
    fn a_magic_stone_type_has_a_grade_and_its_piles_count() {
        let (mut w, _) = world();
        for grade in [0, 11] {
            let refused = w.define_magic_stone("MagicStone", ("magic stone", 0x0F10, 0, 0), grade);
            assert!(refused.is_err(), "grade {grade}");
        }
        w.define_magic_stone("MagicStone", ("magic stone", 0x0F10, 0, 0), 10)
            .unwrap_or_else(|e| panic!("define: {e}"));
        assert!(w.is_item_type("MagicStone"));
        assert!(w.is_spawnable_item("MagicStone"));
        let pile = w
            .spawn_ground_item("MagicStone", Facet::Felucca, AT, 5, None)
            .unwrap_or_else(|e| panic!("pile: {e}"));
        assert!(w.is_magic_stone(pile));
    }

    #[test]
    fn essences_and_stones_survive_a_snapshot() {
        let (mut w, ann) = world();
        let held = w
            .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        w.absorb_essence(ann, held, 3)
            .unwrap_or_else(|e| panic!("absorb: {e}"));
        w.advance_essence_taming(ann, held, 40)
            .unwrap_or_else(|e| panic!("tame: {e}"));
        let lying = w
            .spawn_essence_drop("Essence_Ghoul_Black", Facet::Felucca, AT, 6_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        let stone = w
            .spawn_item("a fragment stone", None, Some(0x1F1C))
            .unwrap_or_else(|e| panic!("stone: {e}"));
        w.set_fragment_stone(
            stone,
            FragmentStone {
                charges: 3,
                lookback_ticks: 72_000,
            },
        )
        .unwrap_or_else(|e| panic!("fragment: {e}"));
        let restored =
            EcsrWorld::from_snapshot(&w.snapshot()).unwrap_or_else(|e| panic!("restore: {e}"));
        assert_eq!(restored.snapshot(), w.snapshot());
        assert_eq!(restored.query_view(), w.query_view());
        assert_eq!(restored.held_essences(ann), w.held_essences(ann));
        assert_eq!(restored.essence_drop(lying), w.essence_drop(lying));
    }

    #[test]
    fn cast_essence_active_spends_soul_applies_effect_and_tames() {
        let (mut w, ann) = world();
        let target = w
            .spawn_mobile(
                "gob".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(102, 100, 0),
                None,
            )
            .unwrap_or_else(|e| panic!("spawn target: {e}"));
        let drop = w
            .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        // Non-explorer returns zero passive bonus.
        assert_eq!(w.essence_passive_bonus(ann), EssencePassiveBonus::default());
        w.absorb_essence(ann, drop, 10)
            .unwrap_or_else(|e| panic!("absorb: {e}"));
        let bonus = w.essence_passive_bonus(ann);
        assert!(bonus.damage_min > 0 && bonus.hit_bonus > 0, "{bonus:?}");

        // Find a tick with no drift and one with drift (taming == 0 => 50% drift).
        let controlled_tick = (11..200)
            .find(|&t| !essence_will_drift(ann, drop, 0, t))
            .unwrap_or_else(|| panic!("expected controlled tick"));
        let outcome = w
            .cast_essence_active(ann, drop, 0, Some(target), 50, controlled_tick)
            .unwrap_or_else(|e| panic!("cast: {e}"));
        assert!(!outcome.drifted);
        assert_eq!(outcome.soul_spent, 2);
        assert_eq!(outcome.soul_left, 13);
        assert_eq!(outcome.damage, 6);
        assert!(outcome.poisoned);
        assert_eq!(outcome.taming_progress, 50);
        assert_eq!(w.poison_of(target), Some(0));

        // Slot 1 on a non-guardian essence is rejected without spending soul power.
        assert!(matches!(
            refusal(
                w.cast_essence_active(ann, drop, 1, Some(target), 50, controlled_tick + 1)
                    .err()
                    .unwrap_or_else(|| panic!("slot 1 should fail"))
            ),
            DungeonRefusal::InvalidEssenceSlot { slot: 1, .. }
        ));
        assert_eq!(
            w.explorer_progress(ann).map(|p| p.soul_power),
            Ok(13),
            "rejected cast spends nothing"
        );

        // Drift halves damage and applies minor recoil while still advancing taming.
        let drift_tick = (11..200)
            .find(|&t| essence_will_drift(ann, drop, 50, t))
            .unwrap_or_else(|| panic!("expected drift tick"));
        let hits_before = w.vitals_of(ann).map(|v| v.hits).unwrap_or(0);
        let drifted = w
            .cast_essence_active(ann, drop, 0, Some(target), 50, drift_tick)
            .unwrap_or_else(|e| panic!("drift cast: {e}"));
        assert!(drifted.drifted);
        assert_eq!(drifted.damage, 3);
        assert_eq!(drifted.recoil, 2);
        assert_eq!(drifted.taming_progress, 100);
        assert_eq!(w.vitals_of(ann).map(|v| v.hits), Ok(hits_before - 2));

        // Fully tamed essence never drifts.
        assert_eq!(essence_drift_chance(ESSENCE_TAMING_MAX), 0);
        assert!(!essence_will_drift(
            ann,
            drop,
            ESSENCE_TAMING_MAX,
            drift_tick
        ));

        // Refused when explorer lacks enough soul power.
        let id = w.lookup_id(ann).unwrap_or_else(|e| panic!("{e}"));
        w.set_component(
            ann,
            id,
            SnapshotComponent::ExplorerProgress(ExplorerProgress {
                soul_power: 1,
                ..ExplorerProgress::NEW
            }),
        );
        assert!(matches!(
            refusal(
                w.cast_essence_active(ann, drop, 0, Some(target), 50, controlled_tick + 2)
                    .err()
                    .unwrap_or_else(|| panic!("short soul power should fail"))
            ),
            DungeonRefusal::SoulPowerShort {
                needed: 2,
                left: 1,
                ..
            }
        ));
    }

    /// Ann holds a rainbow essence, which strikes with its first power and mends with its last,
    /// and Bob, an explorer too, is two tiles away: `(world, ann, bob, essence)`.
    fn rainbow_and_bob() -> (EcsrWorld, Serial, Serial, Serial) {
        let (mut w, ann) = world();
        let at = Point3D::new(102, 100, 0);
        let bob = w
            .spawn_mobile("Bob", Some("Human"), Facet::Felucca, at, None)
            .unwrap_or_else(|e| panic!("spawn: {e}"));
        w.enlist_explorer(bob)
            .unwrap_or_else(|e| panic!("enlist: {e}"));
        let rainbow = EssenceProps {
            color: EssenceColor::Rainbow,
            active_ids: [1, 2, 3, 4],
            ..goblin(0)
        };
        w.define_essence("Essence_Of_All", rainbow, 0x1F19, 0x0489)
            .unwrap_or_else(|e| panic!("define: {e}"));
        let held = w
            .spawn_essence_drop("Essence_Of_All", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        w.absorb_essence(ann, held, 10)
            .unwrap_or_else(|e| panic!("absorb: {e}"));
        (w, ann, bob, held)
    }

    /// Who no cast reaches, and that being refused costs nothing: somebody past its range, on
    /// another facet, invulnerable or dead, and a mount under its rider, which still stands
    /// where it was mounted.
    #[test]
    fn a_cast_is_refused_at_whom_it_cannot_reach() {
        type Spoil = fn(&mut EcsrWorld, Serial) -> Result<(), EcsrError>;
        type Refusal = fn(Serial, Serial) -> EcsrError;
        const FAR: Refusal = |attacker, defender| EcsrError::OutOfReach { attacker, defender };
        const INVALID: Refusal =
            |explorer, target| DungeonRefusal::EssenceCastInvalidTarget { explorer, target }.into();
        const STRIKE: u8 = 0;
        const MEND: u8 = 3;
        let far: Spoil =
            |w, bob| w.set_mobile_position(bob, Facet::Felucca, Point3D::new(109, 100, 0));
        let edge: Spoil =
            |w, bob| w.set_mobile_position(bob, Facet::Felucca, Point3D::new(108, 100, 0));
        let away: Spoil = |w, bob| w.set_mobile_position(bob, Facet::Trammel, AT);
        let invulnerable: Spoil = |w, bob| w.set_notoriety(bob, Notoriety::Invulnerable);
        let dead: Spoil = |w, bob| w.kill(bob).map(|_| ());
        let cases: [(&str, Spoil, u8, Option<Refusal>); 9] = [
            ("at its range", edge, STRIKE, None),
            ("past its range", far, STRIKE, Some(FAR)),
            ("past its range", far, MEND, Some(FAR)),
            ("another facet", away, STRIKE, Some(FAR)),
            ("another facet", away, MEND, Some(FAR)),
            (
                "invulnerable",
                invulnerable,
                STRIKE,
                Some(|_, who| EcsrError::Invulnerable(who)),
            ),
            ("invulnerable", invulnerable, MEND, None),
            ("dead", dead, STRIKE, Some(INVALID)),
            ("dead", dead, MEND, Some(INVALID)),
        ];
        for (case, spoil, power, refusal) in cases {
            let (mut w, ann, bob, held) = rainbow_and_bob();
            spoil(&mut w, bob).unwrap_or_else(|e| panic!("{case}: {e}"));
            let asked = w.check_essence_cast(ann, held, power, Some(bob));
            let expected = refusal.map_or(Ok(()), |refusal| Err(refusal(ann, bob)));
            assert_eq!(asked, expected, "{case}, power {power}");
            if refusal.is_some() {
                w.set_fact_recording(true);
                let _ = w.drain_facts();
                let cast = w.cast_essence_active(ann, held, power, Some(bob), 50, 20);
                assert_eq!(cast.map(|_| ()), expected, "{case}, power {power}");
                assert_eq!(
                    w.drain_facts(),
                    [],
                    "{case}: a refused cast changes nothing"
                );
            }
        }

        let (mut w, ann, bob, held) = rainbow_and_bob();
        let at = Point3D::new(102, 100, 0);
        let horse = w
            .spawn_mobile("a horse", None, Facet::Felucca, at, Some(0x00C8))
            .unwrap_or_else(|e| panic!("spawn: {e}"));
        let calm = Creature {
            home: at,
            range: 0,
            temper: Temper::Calm,
            damage: None,
        };
        w.set_creature(horse, calm)
            .and_then(|()| w.tame(horse, bob))
            .unwrap_or_else(|e| panic!("tame: {e}"));
        for power in [STRIKE, MEND] {
            let asked = w.check_essence_cast(ann, held, power, Some(horse));
            assert_eq!(asked, Ok(()), "on its own feet");
        }
        w.mount(bob, horse).unwrap_or_else(|e| panic!("mount: {e}"));
        for power in [STRIKE, MEND] {
            let asked = w.check_essence_cast(ann, held, power, Some(horse));
            assert_eq!(asked, Err(INVALID(ann, horse)), "ridden");
        }
    }

    /// Someone knocked out may have hits again (a world saved before #300): no cast reaches it
    /// even so, to hurt or to mend, and a refused one costs nothing.
    #[test]
    fn no_cast_reaches_someone_knocked_out() {
        let (mut w, ann, bob, held) = rainbow_and_bob();
        w.knock_out(bob, Some(ann), 10, 10 + DOWNED_TICKS)
            .unwrap_or_else(|e| panic!("fall: {e}"));

        w.set_fact_recording(true);
        for hits in [30, 1] {
            w.set_hits(bob, hits)
                .unwrap_or_else(|e| panic!("hits: {e}"));
            let _ = w.drain_facts();
            for power in [0, 3] {
                let refused = Err(DungeonRefusal::EssenceCastInvalidTarget {
                    explorer: ann,
                    target: bob,
                }
                .into());
                assert_eq!(w.check_essence_cast(ann, held, power, Some(bob)), refused);
                let cast = w.cast_essence_active(ann, held, power, Some(bob), 50, 20);
                assert_eq!(cast.map(|_| ()), refused);
                assert_eq!(w.drain_facts(), [], "a refused cast changes nothing");
            }
        }
        w.revive_downed(bob, ann, 30)
            .unwrap_or_else(|e| panic!("revive: {e}"));
        for power in [0, 3] {
            assert_eq!(w.check_essence_cast(ann, held, power, Some(bob)), Ok(()));
        }
    }
}
