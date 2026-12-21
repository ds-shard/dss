//! The first rift, the Bloody Citadel (RFC-0033 §1, Phase 2): an explorer in the running cycle
//! says "offer" by the monument at the heart of the first floor and gives it [`OFFERING`] magic
//! stones. A rift opens beside the monument (`OpenRift`), and the citadel's six blood knights
//! and its guardian, the Bloody Castellan, rise in a corner of the same floor. Whoever kills the
//! Castellan finds its Guardian Essence on the corpse, the rift closes (`CloseRift`), and
//! everyone in the citadel is sent back to the monument. The floor's expulsion closes it too.
//!
//! The numbers are Clara's (2026-12-21): the offering, the knights' 80 hits and the guardian's
//! 600. The citadel borrows a corner of the first floor's map (Skara Brae, on Trammel's map)
//! until it has a map of its own; the creatures' looks and the essence's grade 7 are
//! placeholders.

use uo_ecsr::{
    CreatureStats, DamageRange, EssenceColor, EssenceProps, GameCommand, MobileSnapshot,
    PortalKind, Stats, Temper, UnitsTaken,
};
use uo_types::{Facet, Point3D, Serial};

use crate::floor1::{ESSENCE_FADE_TICKS, FLOOR1_HOME};
use crate::items::ItemType;
use crate::state::ShardState;
use crate::{npcs, weight};

/// Magic stones the monument takes to open a rift.
pub(crate) const OFFERING: u32 = 200;
/// Where the citadel lies on the first floor, and how far from it its creatures roam and its
/// visitors arrive.
pub(crate) const CITADEL: Point3D = Point3D::new(594, 2227, 0);
pub(crate) const CITADEL_SPREAD: u16 = 3;
const CITADEL_RANGE: u8 = 6;
/// How far from the citadel its visitors are sent back from when the Castellan falls.
const CITADEL_REACH: u16 = 24;
/// The monument stands three tiles north of the first floor's home; the rift opens two tiles
/// east of it.
pub(crate) const MONUMENT_AT: Point3D =
    Point3D::new(FLOOR1_HOME.x, FLOOR1_HOME.y - 3, FLOOR1_HOME.z);
const RIFT_AT: Point3D = Point3D::new(MONUMENT_AT.x + 2, MONUMENT_AT.y, MONUMENT_AT.z);
/// How near the monument an explorer must stand to offer.
const MONUMENT_RANGE: u16 = 3;
/// Item type and art of the monument.
pub(crate) const MONUMENT: &str = "RiftMonument";
const MONUMENT_GRAPHIC: u16 = 0x1184;
/// The citadel's creatures.
pub(crate) const KNIGHT: &str = "a blood knight";
pub(crate) const GUARDIAN: &str = "the Bloody Castellan";
const KNIGHTS: usize = 6;
const BLOOD_HUE: u16 = 0x0021;
/// The guardian's essence.
pub(crate) const GUARDIAN_ESSENCE: &str = "Essence_Castellan_Red";

/// The built-in type of the monument.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    (item_type == MONUMENT).then(|| ItemType {
        item_type: MONUMENT.to_string(),
        name: "the central monument".to_string(),
        graphic: MONUMENT_GRAPHIC,
        hue: 0,
        weight: 0,
    })
}

/// The spawn command of a citadel creature: a knight, or the guardian.
fn creature(guardian: bool, facet: Facet) -> GameCommand {
    let (name, body, hits, stats, damage) = if guardian {
        (GUARDIAN, 0x0018, 600, [200, 90, 90], [18, 30])
    } else {
        (KNIGHT, 0x0039, 80, [60, 50, 20], [6, 12])
    };
    GameCommand::SpawnCreature {
        name: name.to_string(),
        body,
        hue: BLOOD_HUE,
        facet,
        at: CITADEL,
        home: CITADEL,
        range: CITADEL_RANGE,
        temper: Temper::Aggressive,
        stats: Some(CreatureStats {
            hits,
            stats: Stats {
                str_val: stats[0],
                dex_val: stats[1],
                int_val: stats[2],
            },
            damage: DamageRange {
                min: damage[0],
                max: damage[1],
            },
            skills: Vec::new(),
        }),
    }
}

impl ShardState {
    /// Puts the monument at the heart of the first floor if it is not there yet.
    pub(crate) fn ensure_monument(&mut self) {
        let Some(floor) = uo_ecsr::floor_facet(1) else {
            return;
        };
        let standing = self
            .world
            .items_in_range(floor, MONUMENT_AT, 0)
            .into_iter()
            .any(|item| self.world.item_graphic(item) == Ok(MONUMENT_GRAPHIC));
        if standing || !self.ensure_builtin_type(MONUMENT) {
            return;
        }
        let _ = self.apply_command(GameCommand::SpawnItem {
            item_type: MONUMENT.to_string(),
            facet: floor,
            at: MONUMENT_AT,
            amount: 1,
            hue: None,
        });
    }

    /// "offer" said by an explorer by the monument: with the offering in its pack, the stones
    /// go and the rift opens; short of it, or with a rift already open, it hears why.
    pub(crate) async fn hear_monument(&mut self, explorer: Serial, text: &str) {
        if !npcs::says(text, "offer") || !self.world.is_explorer(explorer) {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(explorer) else {
            return;
        };
        if Some(me.facet) != uo_ecsr::floor_facet(1)
            || me.pos.chebyshev_distance(MONUMENT_AT) > MONUMENT_RANGE
        {
            return;
        }
        if self
            .world
            .portal_gates()
            .iter()
            .any(|(_, gate)| gate.kind == PortalKind::Rift)
        {
            self.tell_mobile(explorer, "A rift already stands open.")
                .await;
            return;
        }
        let Some(paid) = self.stones_for(explorer, OFFERING) else {
            self.tell_mobile(
                explorer,
                &format!("The monument asks {OFFERING} magic stones."),
            )
            .await;
            return;
        };
        if self
            .apply_command(GameCommand::OpenRift {
                explorer,
                at: RIFT_AT,
                cost_stones: OFFERING,
                paid,
            })
            .is_err()
        {
            return;
        }
        self.raise_citadel(me.facet);
        for player in self.players_on_floor(me.facet) {
            self.tell_mobile(
                player,
                "The monument drinks the stones. A rift to the Bloody Citadel opens beside it.",
            )
            .await;
        }
    }

    /// The units of magic stones `explorer` carries that make `amount`, or `None` when it
    /// carries fewer.
    fn stones_for(&self, explorer: Serial, amount: u32) -> Option<Vec<UnitsTaken>> {
        let piles = self
            .backpack_of(explorer)
            .map(|(pack, _)| weight::stone_piles(&self.world, pack))
            .unwrap_or_default();
        let mut paid = Vec::new();
        let mut left = amount;
        for (pile, units) in piles {
            if left == 0 {
                break;
            }
            let take = u16::try_from(left.min(u32::from(units))).unwrap_or(units);
            paid.push(UnitsTaken { pile, amount: take });
            left -= u32::from(take);
        }
        (left == 0).then_some(paid)
    }

    /// The citadel's creatures: those a rift before left alive go, and the knights and the
    /// guardian rise.
    fn raise_citadel(&mut self, facet: Facet) {
        let left: Vec<Serial> = self
            .world
            .mobiles_in_range(facet, CITADEL, CITADEL_REACH)
            .into_iter()
            .filter(|&mobile| {
                self.world.creature(mobile).is_some()
                    && self
                        .world
                        .mobile_snapshot(mobile)
                        .is_ok_and(|m| m.name == KNIGHT || m.name == GUARDIAN)
            })
            .collect();
        for mobile in left {
            let _ = self.apply_command(GameCommand::DespawnCreature { mobile });
        }
        for _ in 0..KNIGHTS {
            let _ = self.apply_command(creature(false, facet));
        }
        let _ = self.apply_command(creature(true, facet));
    }

    /// The players on `facet`.
    fn players_on_floor(&self, facet: Facet) -> Vec<Serial> {
        self.serial_to_session
            .keys()
            .copied()
            .filter(|&serial| {
                self.world
                    .mobile_snapshot(serial)
                    .is_ok_and(|m| m.facet == facet)
            })
            .collect()
    }

    /// After `explorer` kills `fallen`: the Castellan leaves its
    /// Guardian Essence, the rift closes, and the citadel's visitors go back to the monument.
    pub(crate) async fn rift_kill(&mut self, explorer: Serial, fallen: &MobileSnapshot) {
        if !self.config.explorers || fallen.name != GUARDIAN || !self.world.is_explorer(explorer) {
            return;
        }
        if self.world.prefab_definition(GUARDIAN_ESSENCE).is_none() {
            let _ = self.apply_command(GameCommand::DefineEssence {
                name: GUARDIAN_ESSENCE.to_string(),
                props: EssenceProps {
                    grade: 7,
                    color: EssenceColor::Red,
                    is_guardian: true,
                    passive_id: 0,
                    active_ids: [0; 4],
                    soul_cost: 20,
                },
                graphic: 0x1F1C,
                hue: BLOOD_HUE,
            });
        }
        let _ = self.apply_command(GameCommand::SpawnEssenceDrop {
            prefab: GUARDIAN_ESSENCE.to_string(),
            facet: fallen.facet,
            pos: fallen.pos,
            expires_tick: self.tick.saturating_add(ESSENCE_FADE_TICKS),
        });
        let rifts: Vec<Serial> = self
            .world
            .portal_gates()
            .into_iter()
            .filter(|(_, gate)| gate.kind == PortalKind::Rift)
            .map(|(portal, _)| portal)
            .collect();
        for portal in rifts {
            let _ = self.apply_command(GameCommand::CloseRift { portal });
        }
        let visitors = self.players_near(fallen.facet, CITADEL, CITADEL_REACH);
        for leaving in visitors {
            let mobile = leaving.serial();
            if self
                .apply_command(GameCommand::Teleport {
                    mobile,
                    facet: fallen.facet,
                    to: FLOOR1_HOME,
                })
                .is_ok()
            {
                self.show_moved(
                    leaving,
                    "The Castellan falls, the citadel fades, and you stand by the monument again.",
                )
                .await;
            }
        }
    }
}
