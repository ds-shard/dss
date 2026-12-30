//! Creatures that cast (RFC-0033 §3.3): in a fight, a kind of the Labyrinth strikes now and then
//! with the power of the essence it leaves.
//!
//! This only decides who begins a cast, and when. The wind-up, what breaks it and what it does as
//! it lands are those of any essence (`essences.rs`), so it ends in a logged `CastInnateActive`.
//! A creature stands still while it winds up, glowing in the color of what comes, which is the
//! time others have to break it, or to get out of its sight or reach. What it recharges is
//! spent as it begins, so a broken cast is a cast lost.
//!
//! It costs little: a creature that fights looks at it once every [`THINK_PERIOD`] ticks, and
//! only when its power is back.

use uo_ecsr::{EcsrWorld, EssenceColor, essence_strike_damage};
use uo_types::Serial;

use crate::catalog::{Catalog, EssenceKind};
use crate::essences::{PendingCast, Power};
use crate::fight_numbers::*;
use crate::physical_verbs::in_sight;
use crate::rift::GUARDIAN_ESSENCE;
use crate::state::ShardState;
use crate::threat::fighter;

/// When a kind uses its power, besides having a foe in reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum When {
    /// As often as it can.
    Always,
    /// While no poison is in its foe.
    FoeNotPoisoned,
    /// Once it has less than this share of its hits, in percent.
    HurtBelow(u32),
}

/// The power of a kind of creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Innate {
    /// The color and the grade of the essence it leaves.
    color: EssenceColor,
    grade: u8,
    pub(crate) when: When,
    /// Ticks from the start of a cast to its landing, and to the start of the next.
    pub(crate) windup: u64,
    pub(crate) recharge: u64,
    /// Whether wounds do not break it: only being moved or held does.
    pub(crate) steady: bool,
}

impl Innate {
    /// Hits it takes in `ticks`, on average.
    pub(crate) fn damage_over(self, ticks: u64) -> u64 {
        let props = uo_ecsr::EssenceProps {
            grade: self.grade,
            color: self.color,
            is_guardian: false,
            passive_id: 0,
            active_ids: [0; 4],
            soul_cost: 0,
        };
        u64::from(essence_strike_damage(props, 0)) * ticks / self.recharge
    }
}

/// The power `creature` strikes with, if its kind has one: by the essence that kind leaves on the
/// first floor or in its citadel. A namesake elsewhere has none.
pub(crate) fn innate(catalog: &Catalog, world: &EcsrWorld, creature: Serial) -> Option<Innate> {
    world.creature(creature)?;
    let snapshot = world.mobile_snapshot(creature).ok()?;
    if Some(snapshot.facet) != uo_ecsr::floor_facet(1) {
        return None;
    }
    of_kind(catalog.essence_of(1, snapshot.rule_key.as_ref()?)?)
}

/// The power of the kind whose essence is `essence`, on the first floor.
pub(crate) fn of_kind(essence: &EssenceKind) -> Option<Innate> {
    let (color, grade) = (essence.props.color, essence.props.grade);
    let (when, recharge) = match essence.id.as_str() {
        "Essence_Goblin_Green" => (When::FoeNotPoisoned, GOBLIN_RECHARGE),
        "Essence_Gnome_Yellow" => (When::Always, GNOME_RECHARGE),
        "Essence_Ghoul_Black" => (When::HurtBelow(GHOUL_DRAINS_BELOW), GHOUL_RECHARGE),
        "Essence_Deathfiend_Red" | GUARDIAN_ESSENCE => (When::Always, CHIEF_RECHARGE),
        // The blade wolf has its teeth.
        _ => return None,
    };
    let chief = recharge == CHIEF_RECHARGE && color == EssenceColor::Red;
    Some(Innate {
        color,
        grade,
        when,
        windup: if chief { CHIEF_WINDUP } else { WINDUP },
        recharge,
        steady: chief,
    })
}

impl ShardState {
    /// The creatures that begin a cast on this tick, by ascending serial: each wild one that
    /// fights, whose power is back and serves it now, with its foe in range and in sight, unless
    /// it runs or [`CASTERS_AT_ONCE`] already wind up at that foe.
    pub(crate) async fn begin_creature_casts(&mut self) {
        if !self.config.explorers {
            return;
        }
        let tick = self.tick;
        for (creature, foe) in self.world.combatants() {
            if !(u64::from(creature.raw()) + tick).is_multiple_of(THINK_PERIOD)
                || !self.essence_casts.is_ready(creature, tick)
                || fighter(&self.world, creature).is_none()
                || self.combat.is_running(creature, tick)
            {
                continue;
            }
            let Some(power) = innate(&self.config.content.catalog, &self.world, creature) else {
                continue;
            };
            let serves = match power.when {
                When::Always => true,
                When::FoeNotPoisoned => self.world.poison_of(foe).is_none(),
                When::HurtBelow(percent) => self.world.vitals_of(creature).is_ok_and(|vitals| {
                    u32::from(vitals.hits) * 100 < u32::from(vitals.hits_max) * percent
                }),
            };
            if !serves
                || self.essence_casts.creatures_at(&self.world, foe) >= CASTERS_AT_ONCE
                || !self.creature_strikes(creature, power.color, power.grade, foe)
            {
                continue;
            }
            self.face(creature, foe).await;
            self.essence_casts.begin(
                creature,
                PendingCast {
                    power: Power::Innate {
                        color: power.color,
                        grade: power.grade,
                        steady: power.steady,
                    },
                    target: Some(foe),
                    due_tick: tick.saturating_add(power.windup),
                },
            );
            self.essence_casts
                .recharge(creature, tick.saturating_add(power.recharge));
            if let Ok(caster) = self.world.mobile_snapshot(creature) {
                self.show_windup(&caster, power.color, power.windup).await;
            }
        }
    }

    /// Whether a strike of `creature` would land on `foe` now: in range, and seen. One tamed in the
    /// meantime strikes nobody by itself.
    pub(crate) fn creature_strikes(
        &self,
        creature: Serial,
        color: EssenceColor,
        grade: u8,
        foe: Serial,
    ) -> bool {
        let terrain = self.config.terrain.as_deref();
        self.world.hidden(foe).is_none()
            && self.world.controlled_by(creature).is_none()
            && self
                .world
                .check_innate_cast(creature, color, grade, foe)
                .is_ok()
            && in_sight(&self.world, terrain, creature, foe).is_ok()
    }
}
