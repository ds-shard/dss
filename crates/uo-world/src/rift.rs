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
//! The offering is Clara's (2026-12-21), and so are the six knights' 80 hits, the guardian's 600,
//! its essence's grade 7 and its mithril: those and the rest of the citadel's creatures and
//! essence are in the Labyrinth's catalog, `data/labyrinth/floors_1_2.toml`
//! ([`crate::catalog`]), which marks what is still a placeholder. The citadel's hall is
//! `data/places/bloody_citadel.toml`, laid by `floor1::map`.

use uo_ecsr::{
    Creature, CreatureCmd, FIXED_WEIGHT, GameCommand, LabyrinthCmd, MobileSnapshot, PortalKind,
    RuleKey,
};
use uo_types::{Facet, Point3D, Serial};

use crate::catalog::{Catalog, Place};
use crate::creatures::{self, CreatureSpawn};
use crate::floor1::{ESSENCE_FADE_TICKS, FLOOR1_HOME};
use crate::items::ItemType;
use crate::ledger::EconomyLedger;
use crate::requests::Want;
use crate::state::ShardState;

/// Magic stones the monument takes to open a rift.
pub(crate) const OFFERING: u32 = 200;
/// What an order to offer may name, as `words::plain` writes it.
pub(crate) const OFFERED: &[&str] = &[
    "pedra",
    "pedras",
    "magicas",
    "stone",
    "stones",
    "magic",
    "ao",
    "monumento",
    "monument",
];
/// Where the citadel lies on the first floor, and how far from it its visitors arrive (how far
/// its creatures roam is their `range` in the catalog).
pub(crate) const CITADEL: Point3D = Point3D::new(2336, 1024, 0);
pub(crate) const CITADEL_SPREAD: u16 = 3;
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
pub(crate) const MONUMENT_RANGE: u16 = 3;
/// Item type and art of the monument.
pub(crate) const MONUMENT: &str = "RiftMonument";
const MONUMENT_GRAPHIC: u16 = 0x1184;
/// The citadel's creatures, by the keys the catalog gives them: the knights and the guardian,
/// whose death closes the rift. Every one of them rises on the tick its rift opens (the catalog
/// refuses a citadel larger than a tick raises).
pub(crate) const KNIGHT: &str = "blood_knight";
pub(crate) const GUARDIAN: &str = "bloody_castellan";
/// The guardian's essence, defined in the catalog. Its corpse holds the only mithril of
/// Rafdonia, which no vein holds ([`crate::veins`]).
pub(crate) const GUARDIAN_ESSENCE: &str = "Essence_Castellan_Red";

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

/// The citadel's creatures on `facet`, as the catalog has them: the knights and the guardian.
pub(crate) fn citadel_rules(catalog: &Catalog, facet: Facet) -> Vec<CreatureSpawn> {
    catalog
        .creatures_of(1, Place::Citadel)
        .map(|creature| creature.spawn_at(facet, CITADEL))
        .collect()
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
        if self.monument_on(floor).is_some() || !self.ensure_builtin_type(MONUMENT) {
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

    /// Whether `mobile` stands by the monument, and points at it if at anything (`of`).
    pub(crate) fn by_the_monument(&self, mobile: Serial, of: Option<Serial>) -> bool {
        let Ok(me) = self.world.mobile_snapshot(mobile) else {
            return false;
        };
        Some(me.facet) == uo_ecsr::floor_facet(1)
            && me.pos.chebyshev_distance(MONUMENT_AT) <= MONUMENT_RANGE
            && of.is_none_or(|item| self.monument_on(me.facet) == Some(item))
    }

    /// Whether `item` is the monument.
    pub(crate) fn is_the_monument(&self, item: Serial) -> bool {
        uo_ecsr::floor_facet(1).is_some_and(|floor| self.monument_on(floor) == Some(item))
    }

    /// The monument, if it stands on `floor`.
    fn monument_on(&self, floor: Facet) -> Option<Serial> {
        self.world
            .items_in_range(floor, MONUMENT_AT, 0)
            .into_iter()
            .find(|&item| self.world.item_graphic(item) == Ok(MONUMENT_GRAPHIC))
    }

    /// `explorer` offers at the monument: with the offering in its pack, the stones go and the
    /// rift opens; asking the price, short of it, with a rift already open or with someone still
    /// in the citadel of the last, it hears why.
    pub(crate) async fn offer_stones(&mut self, explorer: Serial, want: Want) {
        let Ok(me) = self.world.mobile_snapshot(explorer) else {
            return;
        };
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
        let stones = self.ledger().stones_for(explorer, OFFERING);
        if stones.amount < OFFERING || want == Want::Price {
            self.tell_mobile(
                explorer,
                &format!("The monument asks {OFFERING} magic stones. Say \"offer\"."),
            )
            .await;
            return;
        }
        let stood = self.portals_standing();
        let Ok(Some(rift)) = self.apply_command(GameCommand::Labyrinth(LabyrinthCmd::OpenRift {
            explorer,
            at: RIFT_AT,
            cost_stones: OFFERING,
            paid: stones.paid.clone(),
        })) else {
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
    /// [`Self::offer_stones`] takes no offering while someone is.
    fn raise_citadel(&mut self, facet: Facet) {
        for (mobile, creature) in self.world.creatures() {
            if of_the_citadel(&creature) && self.world.controlled_by(mobile).is_none() {
                let _ = self.apply_command(GameCommand::Creature(CreatureCmd::DespawnCreature {
                    mobile,
                }));
            }
        }
        let terrain = self.config.terrain.clone();
        let (risen, _) = creatures::spawn_commands(
            &self.world,
            terrain.as_deref(),
            &citadel_rules(&self.config.content.catalog, facet),
            self.tick,
        );
        for command in risen {
            let _ = self.apply_command(command);
        }
    }

    /// `creature` died as `fallen` stood, whatever killed it: if it was the Castellan, its
    /// Guardian Essence lies where it fell, the rift closes and the way out opens. A namesake is
    /// none. The kill counts for `learners`.
    pub(crate) async fn guardian_fell(
        &mut self,
        creature: &Creature,
        fallen: &MobileSnapshot,
        learners: &[Serial],
    ) {
        let guardian = fallen.rule_key.as_ref().map(RuleKey::as_str) == Some(GUARDIAN);
        if !of_the_citadel(creature) || !guardian {
            return;
        }
        let guardian_essence = self
            .config
            .content
            .catalog
            .essence(GUARDIAN_ESSENCE)
            .map(|kind| (kind.define(), kind.props.grade));
        if let Some((define_cmd, grade)) = guardian_essence {
            if self.world.prefab_definition(GUARDIAN_ESSENCE).is_none() {
                let _ = self.apply_command(define_cmd);
            }
            self.count_kills(learners, &fallen.name, GUARDIAN_ESSENCE, grade)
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
            let _ = self.apply_command(GameCommand::Labyrinth(LabyrinthCmd::CloseRift { portal }));
        }
        let [north, south] = EXITS;
        let away = |exit: Point3D| exit.chebyshev_distance(fallen.pos);
        let at = if away(north) > away(south) {
            north
        } else {
            south
        };
        let opened = self.apply_command(GameCommand::Labyrinth(LabyrinthCmd::OpenRiftExit {
            facet: fallen.facet,
            at,
            far_end: RIFT_AT,
        }));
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
