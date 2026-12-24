//! The first rift, the Bloody Citadel (RFC-0033 §1, Phase 2): an explorer in the running cycle
//! says "offer" by the monument at the heart of the first floor and gives it [`OFFERING`] magic
//! stones. A rift opens beside the monument (`OpenRift`), and the citadel's six blood knights
//! and its guardian, the Bloody Castellan, rise in a corner of the same floor. The floor's
//! expulsion closes the rift.
//!
//! When the Castellan dies its Guardian Essence lies where it fell, the rift closes
//! (`CloseRift`) and a way out opens in the citadel (`OpenRiftExit`, RFC-0043 §6): a portal back
//! to the monument, whose other end stands where the rift did and lets nobody in. Nobody is sent
//! back: whoever is there leaves when they like, with the essence or without it. The way out
//! stands until the floor's expulsion, which takes whoever stayed, or until the next offering,
//! which the monument refuses while a player is still in the citadel. Whoever logged out there
//! holds nobody up: the next offering puts them by the monument, with the pets that follow them.
//!
//! The planner keeps nothing: the rift, the way out and who is in the citadel are read from the
//! world, so a restart or a late login changes nothing.
//!
//! The numbers are Clara's (2026-12-21): the offering, the knights' 80 hits and the guardian's
//! 600. The citadel's hall (`data/floors/bloody_citadel.toml`, laid by `floor1::map`), the
//! creatures' looks, the essence's grade 7 and its active are placeholders.

use uo_ecsr::{
    Creature, CreatureStats, DamageRange, EssenceColor, EssenceProps, FIXED_WEIGHT, GameCommand,
    MobileSnapshot, PortalKind, Stats, Temper,
};
use uo_types::{Facet, Point3D, Serial};

use crate::bestiary::Page;
use crate::creatures::{self, CreatureSpawn, MAX_SPAWNS_PER_TICK};
use crate::floor1::{ESSENCE_FADE_TICKS, FLOOR1_HOME};
use crate::items::ItemType;
use crate::loot::Loot;
use crate::npcs;
use crate::state::ShardState;

/// Magic stones the monument takes to open a rift.
pub(crate) const OFFERING: u32 = 200;
/// Where the citadel lies on the first floor, and how far from it its creatures roam and its
/// visitors arrive.
pub(crate) const CITADEL: Point3D = Point3D::new(2336, 1024, 0);
pub(crate) const CITADEL_SPREAD: u16 = 3;
const CITADEL_RANGE: u8 = 6;
/// How far from the citadel a player still counts as in it.
const CITADEL_REACH: u16 = 24;
/// Where the citadel's way out may open: on whichever of the two is further from where the
/// Castellan fell, so nobody who goes for its essence walks out by mistake.
pub(crate) const EXITS: [Point3D; 2] = [
    Point3D::new(CITADEL.x, CITADEL.y - 3, CITADEL.z),
    Point3D::new(CITADEL.x, CITADEL.y + 3, CITADEL.z),
];
/// The monument stands a tile north of the first floor's home; the rift opens two tiles east of
/// it.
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
const GUARDIAN_GRADE: u8 = 7;
/// Mithril ore in the Castellan's corpse, fewest and most (provisional, 2026-12-23): the only
/// mithril of Rafdonia, which no vein holds ([`crate::veins`]).
pub(crate) const GUARDIAN_MITHRIL: [u16; 2] = [2, 4];
/// The item type of mithril ore.
const MITHRIL_ORE: &str = crate::metal_tiers::ore_type_for(crate::metal_tiers::MetalTier::Mithril);
/// The active its essence casts, after the five of the first floor's species.
const GUARDIAN_ACTIVE: u16 = 6;

/// The essence the citadel's creature called `name` leaves, with its color and grade. Its knights
/// leave none.
pub(crate) fn essence_of(name: &str) -> Option<(&'static str, EssenceColor, u8)> {
    (name == GUARDIAN).then_some((GUARDIAN_ESSENCE, EssenceColor::Red, GUARDIAN_GRADE))
}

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
pub(crate) fn citadel_rules(facet: Facet) -> [CreatureSpawn; 2] {
    let rule = |name: &str,
                body,
                count,
                hits,
                [str_val, dex_val, int_val]: [u16; 3],
                (min, max),
                loot: Vec<Loot>| {
        CreatureSpawn {
            name: name.to_string(),
            body,
            hue: BLOOD_HUE,
            temper: Temper::Aggressive,
            facet,
            home: CITADEL,
            range: CITADEL_RANGE,
            count,
            loot,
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
        rule(
            KNIGHT,
            0x0039,
            KNIGHTS,
            80,
            [60, 50, 20],
            (6, 12),
            Vec::new(),
        ),
        rule(
            GUARDIAN,
            0x0018,
            1,
            600,
            [200, 90, 90],
            (18, 30),
            vec![Loot {
                item_type: MITHRIL_ORE.to_string(),
                chance: 100,
                min: GUARDIAN_MITHRIL[0],
                max: GUARDIAN_MITHRIL[1],
            }],
        ),
    ]
}

/// What the bestiary says of the Castellan, whose essence is [`GUARDIAN_ESSENCE`]. Its knights
/// leave none, and have no page.
pub(crate) fn page(essence: &str) -> Option<Page> {
    let rules = citadel_rules(Facet::Trammel);
    let guardian = rules.iter().find(|rule| rule.name == GUARDIAN)?;
    let stats = guardian.stats.as_ref()?;
    (essence == GUARDIAN_ESSENCE).then(|| Page {
        name: guardian.name.clone(),
        grade: GUARDIAN_GRADE,
        color: EssenceColor::Red,
        hits: stats.hits,
        damage: [stats.damage.min, stats.damage.max],
        stones: [0, 0],
    })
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
    /// go and the rift opens; asking, short of it, with a rift already open or with someone still in the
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
        if !self.world.portals_of(PortalKind::Rift).is_empty() {
            self.tell_mobile(explorer, "A rift already stands open.")
                .await;
            return;
        }
        // A rift now would raise the next guardian over whoever still stands there.
        let last = self.players_near(me.facet, CITADEL, CITADEL_REACH);
        if !last.is_empty() {
            self.tell_mobile(
                explorer,
                "Someone is still in the citadel of the last rift.",
            )
            .await;
            return;
        }
        let stones = self.stones_for(explorer, OFFERING);
        if stones.amount < OFFERING || npcs::asks(text) {
            self.tell_mobile(
                explorer,
                &format!("The monument asks {OFFERING} magic stones. Say \"offer\"."),
            )
            .await;
            return;
        }
        let stood = self.portals_standing();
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
        self.hide_fallen_portals(stood).await;
        self.announce_item(rift).await;
        self.see_the_absent_out(me.facet).await;
        self.raise_citadel(me.facet);
        for player in self.players_on(me.facet) {
            self.tell_mobile(
                player.serial(),
                "The monument drinks the stones. A rift to the Bloody Citadel opens beside it.",
            )
            .await;
        }
    }

    /// Puts by the monument every character that logged out in the citadel of the last rift, as
    /// it is, awake or not, alive or dead, with the pets that follow it: the offering just took
    /// the way out it would have found (RFC-0043 §6). Nobody sees the character move, for it is
    /// not in play.
    async fn see_the_absent_out(&mut self, facet: Facet) {
        let characters = self.world.characters().into_iter();
        let absent: Vec<(Serial, Point3D)> = characters
            .filter(|(_, character)| !character.online)
            .filter_map(|(mobile, _)| self.world.mobile_snapshot(mobile).ok())
            .filter(|m| m.facet == facet && m.pos.chebyshev_distance(CITADEL) <= CITADEL_REACH)
            .map(|m| (m.serial, m.pos))
            .collect();
        for (mobile, from) in absent {
            let out = GameCommand::Teleport {
                mobile,
                facet,
                to: FLOOR1_HOME,
            };
            if self.apply_command(out).is_ok() {
                self.bring_pets(mobile, (facet, from)).await;
            }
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
        let (risen, _) = creatures::spawn_commands(
            &self.world,
            terrain.as_deref(),
            &citadel_rules(facet),
            self.tick,
        );
        for command in risen {
            let _ = self.apply_command(command);
        }
    }

    /// `creature` died as `fallen` stood, whatever killed it: if it was the Castellan, its
    /// Guardian Essence lies where it fell, the rift closes and the way out opens. A namesake is
    /// none. The kill counts for `killer`, if known.
    pub(crate) async fn guardian_fell(
        &mut self,
        creature: &Creature,
        fallen: &MobileSnapshot,
        killer: Option<Serial>,
    ) {
        if !of_the_citadel(creature) || fallen.name != GUARDIAN {
            return;
        }
        if self.world.prefab_definition(GUARDIAN_ESSENCE).is_none() {
            let _ = self.apply_command(GameCommand::DefineEssence {
                name: GUARDIAN_ESSENCE.to_string(),
                props: EssenceProps {
                    grade: GUARDIAN_GRADE,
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
        if let Some(killer) = killer {
            self.count_kill(killer, GUARDIAN, GUARDIAN_ESSENCE, GUARDIAN_GRADE)
                .await;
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
        for portal in self.world.portals_of(PortalKind::Rift) {
            let _ = self.apply_command(GameCommand::CloseRift { portal });
        }
        let [north, south] = EXITS;
        let away = |exit: Point3D| exit.chebyshev_distance(fallen.pos);
        let at = if away(north) > away(south) {
            north
        } else {
            south
        };
        let opened = self.apply_command(GameCommand::OpenRiftExit {
            facet: fallen.facet,
            at,
            far_end: RIFT_AT,
        });
        self.hide_fallen_portals(stood).await;
        if opened.is_err() {
            return;
        }
        for end in self.world.portals_of(PortalKind::RiftExit) {
            self.announce_item(end).await;
        }
        for visitor in self.players_near(fallen.facet, CITADEL, CITADEL_REACH) {
            self.tell_mobile(
                visitor.serial(),
                "The Castellan falls, and the rift closes. A portal opens here that leads back to \
                 the monument, and only out.",
            )
            .await;
        }
    }
}
