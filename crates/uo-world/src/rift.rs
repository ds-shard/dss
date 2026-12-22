//! The first rift, the Bloody Citadel (RFC-0033 §1, Phase 2): an explorer in the running cycle
//! says "offer" by the monument at the heart of the first floor and gives it [`OFFERING`] magic
//! stones. A rift opens beside the monument (`OpenRift`), and the citadel's six blood knights
//! and its guardian, the Bloody Castellan, rise in a corner of the same floor. When the
//! Castellan dies its Guardian Essence lies where it fell and the rift closes (`CloseRift`);
//! once the essence is in someone's pack, is absorbed or fades, everyone in the citadel is sent
//! back to the monument, and only then does it take another offering. The floor's expulsion
//! closes it too.
//!
//! The planner keeps nothing: that a citadel is over is read from the world (no rift stands
//! open, and no essence waits there), so a restart or a late login changes nothing.
//!
//! The numbers are Clara's (2026-12-21): the offering, the knights' 80 hits and the guardian's
//! 600. The citadel borrows a corner of the first floor's map (Skara Brae, on Trammel's map)
//! until it has a map of its own; the creatures' looks, the essence's grade 7 and its active
//! are placeholders.

use uo_ecsr::{
    Creature, CreatureStats, DamageRange, EssenceColor, EssenceProps, FIXED_WEIGHT, GameCommand,
    MobileSnapshot, PortalKind, Stats, Temper,
};
use uo_types::{Facet, Point3D, Serial};

use crate::creatures::{self, CreatureSpawn, MAX_SPAWNS_PER_TICK};
use crate::floor1::{ESSENCE_FADE_TICKS, FLOOR1_HOME};
use crate::items::ItemType;
use crate::npcs;
use crate::portals::Leaving;
use crate::state::ShardState;

/// Magic stones the monument takes to open a rift.
pub(crate) const OFFERING: u32 = 200;
/// Where the citadel lies on the first floor, and how far from it its creatures roam and its
/// visitors arrive.
pub(crate) const CITADEL: Point3D = Point3D::new(594, 2227, 0);
pub(crate) const CITADEL_SPREAD: u16 = 3;
const CITADEL_RANGE: u8 = 6;
/// How far from the citadel its visitors are sent back from when it is over.
const CITADEL_REACH: u16 = 24;
/// The monument stands a tile north of the first floor's home, on open ground (a building
/// begins two tiles further); the rift opens two tiles east of it.
pub(crate) const MONUMENT_AT: Point3D =
    Point3D::new(FLOOR1_HOME.x, FLOOR1_HOME.y - 1, FLOOR1_HOME.z);
pub(crate) const RIFT_AT: Point3D = Point3D::new(MONUMENT_AT.x + 2, MONUMENT_AT.y, MONUMENT_AT.z);
/// How near the monument an explorer must stand to offer.
const MONUMENT_RANGE: u16 = 3;
/// Item type and art of the monument.
pub(crate) const MONUMENT: &str = "RiftMonument";
const MONUMENT_GRAPHIC: u16 = 0x1184;
/// The citadel's creatures.
pub(crate) const KNIGHT: &str = "a blood knight";
pub(crate) const GUARDIAN: &str = "the Bloody Castellan";
const KNIGHTS: u16 = 6;
// Every creature of the citadel rises on the tick its rift opens.
const _: () = assert!((KNIGHTS as usize) < MAX_SPAWNS_PER_TICK);
const BLOOD_HUE: u16 = 0x0021;
/// The guardian's essence.
pub(crate) const GUARDIAN_ESSENCE: &str = "Essence_Castellan_Red";
/// The active its essence casts, after the five of the first floor's species.
const GUARDIAN_ACTIVE: u16 = 6;

/// The built-in type of the monument.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    (item_type == MONUMENT).then(|| ItemType {
        item_type: MONUMENT.to_string(),
        name: "the central monument".to_string(),
        graphic: MONUMENT_GRAPHIC,
        hue: 0,
        weight: FIXED_WEIGHT,
    })
}

/// The citadel's creatures on `facet`: the knights and the guardian.
fn rules(facet: Facet) -> [CreatureSpawn; 2] {
    let rule =
        |name: &str, body, count, hits, [str_val, dex_val, int_val]: [u16; 3], (min, max)| {
            CreatureSpawn {
                name: name.to_string(),
                body,
                hue: BLOOD_HUE,
                temper: Temper::Aggressive,
                facet,
                home: CITADEL,
                range: CITADEL_RANGE,
                count,
                loot: Vec::new(),
                stats: Some(CreatureStats {
                    hits,
                    stats: Stats {
                        str_val,
                        dex_val,
                        int_val,
                    },
                    damage: DamageRange { min, max },
                    skills: Vec::new(),
                }),
                poison: None,
            }
        };
    [
        rule(KNIGHT, 0x0039, KNIGHTS, 80, [60, 50, 20], (6, 12)),
        rule(GUARDIAN, 0x0018, 1, 600, [200, 90, 90], (18, 30)),
    ]
}

/// Whether `creature` is one the citadel raised: its home is there, whatever its name.
fn of_the_citadel(creature: &Creature) -> bool {
    (creature.home.x, creature.home.y) == (CITADEL.x, CITADEL.y)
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
    /// go and the rift opens; short of it, with a rift already open or with someone still in the
    /// citadel of the last, it hears why.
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
        // A rift now would raise the next guardian over whoever still stands there.
        let last = self.players_near(me.facet, CITADEL, CITADEL_REACH);
        if !last.is_empty() {
            self.tell_mobile(explorer, "The citadel of the last rift has not faded yet.")
                .await;
            return;
        }
        let stones = self.stones_for(explorer, OFFERING);
        if stones.amount < OFFERING {
            self.tell_mobile(
                explorer,
                &format!("The monument asks {OFFERING} magic stones."),
            )
            .await;
            return;
        }
        let Ok(Some(rift)) = self.apply_command(GameCommand::OpenRift {
            explorer,
            at: RIFT_AT,
            cost_stones: OFFERING,
            paid: stones.paid.clone(),
        }) else {
            self.tell_mobile(explorer, "The monument does not heed you.")
                .await;
            return;
        };
        self.show_stones_paid(explorer, &stones).await;
        self.announce_item(rift).await;
        self.raise_citadel(me.facet);
        for player in self.players_on(me.facet) {
            self.tell_mobile(
                player.serial(),
                "The monument drinks the stones. A rift to the Bloody Citadel opens beside it.",
            )
            .await;
        }
    }

    /// The citadel's creatures: those a rift before left alive go, and the knights and the
    /// guardian rise, each on a tile it can stand on. Nobody is there to see it:
    /// [`Self::hear_monument`] takes no offering while someone is.
    fn raise_citadel(&mut self, facet: Facet) {
        for (mobile, creature) in self.world.creatures() {
            if of_the_citadel(&creature) && self.world.controlled_by(mobile).is_none() {
                let _ = self.apply_command(GameCommand::DespawnCreature { mobile });
            }
        }
        let terrain = self.config.terrain.clone();
        let (risen, _) =
            creatures::spawn_commands(&self.world, terrain.as_deref(), &rules(facet), self.tick);
        for command in risen {
            let _ = self.apply_command(command);
        }
    }

    /// The rifts that stand open.
    fn rifts(&self) -> Vec<Serial> {
        self.world
            .portal_gates()
            .into_iter()
            .filter(|(_, gate)| gate.kind == PortalKind::Rift)
            .map(|(portal, _)| portal)
            .collect()
    }

    /// `creature` died as `fallen` stood, whatever killed it: if it was the Castellan, its
    /// Guardian Essence lies where it fell, and the rift closes. A namesake is none.
    pub(crate) async fn guardian_fell(&mut self, creature: &Creature, fallen: &MobileSnapshot) {
        if !of_the_citadel(creature) || fallen.name != GUARDIAN {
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
                    active_ids: [GUARDIAN_ACTIVE, 0, 0, 0],
                    soul_cost: 20,
                },
                graphic: 0x1F1C,
                hue: BLOOD_HUE,
            });
        }
        if let Ok(Some(essence)) = self.apply_command(GameCommand::SpawnEssenceDrop {
            prefab: GUARDIAN_ESSENCE.to_string(),
            facet: fallen.facet,
            pos: fallen.pos,
            expires_tick: self.tick.saturating_add(ESSENCE_FADE_TICKS),
        }) {
            self.announce_item(essence).await;
        }
        let stood = self.portals_standing();
        for portal in self.rifts() {
            let _ = self.apply_command(GameCommand::CloseRift { portal });
        }
        self.hide_fallen_portals(stood).await;
        for visitor in self.players_near(fallen.facet, CITADEL, CITADEL_REACH) {
            self.tell_mobile(
                visitor.serial(),
                "The Castellan falls, and the rift closes. Take its essence, and the citadel \
                 lets you go.",
            )
            .await;
        }
    }

    /// Sends whoever is in the citadel back to the monument once it is over: no rift stands
    /// open and no essence waits there, for it was taken or it faded.
    pub(crate) async fn run_citadel(&mut self) {
        let Some(floor) = uo_ecsr::floor_facet(1) else {
            return;
        };
        if self.config.labyrinth.is_none() || !self.rifts().is_empty() {
            return;
        }
        let visitors = self.players_near(floor, CITADEL, CITADEL_REACH);
        if visitors.is_empty() || self.essence_waits_in_citadel(floor, &visitors) {
            return;
        }
        for leaving in visitors {
            let back = GameCommand::Teleport {
                mobile: leaving.serial(),
                facet: floor,
                to: FLOOR1_HOME,
            };
            if self.apply_command(back).is_ok() {
                self.show_moved(
                    leaving,
                    "The citadel fades, and you stand by the monument again.",
                )
                .await;
            }
        }
    }

    /// Whether an essence that has not faded still waits in the citadel: on its ground, or in
    /// the hand of one of the `visitors`, whose pack may refuse it. One on a cursor does not
    /// fade (`FadeEssence`), so past its time it is not waited for.
    fn essence_waits_in_citadel(&self, floor: Facet, visitors: &[Leaving]) -> bool {
        let held = |essence| {
            let holds = |v: &Leaving| self.world.held_item(v.serial()) == Some(essence);
            visitors.iter().any(holds)
        };
        self.world
            .essence_drops()
            .into_iter()
            .filter(|(_, drop)| drop.expires_tick > self.tick)
            .any(|(essence, _)| {
                held(essence)
                    || self.world.ground_item(essence).is_ok_and(|ground| {
                        ground.facet == floor
                            && ground.pos.chebyshev_distance(CITADEL) <= CITADEL_REACH
                    })
            })
    }
}
