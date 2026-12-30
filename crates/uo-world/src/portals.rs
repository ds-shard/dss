//! The Labyrinth on the shard (RFC-0033 §2.2): a new cycle opens on the plaza whenever none is
//! running, a player who steps onto an open portal goes down to the first floor, or from there
//! to the second (`floor2.rs`), and the players a floor's expulsion sends back are shown
//! arriving. Every change is a logged command (`StartLabyrinthCycle`, `StandDescent`,
//! `StandAscent`, `EnterPortal`, `ExpelFloor`); the planners keep nothing.

use std::collections::BTreeSet;

use tracing::{error, info};
use uo_db::WorldDb;
use uo_ecsr::{GameCommand, LabyrinthCmd, MobileSnapshot, PortalKind};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Facet, Point3D, Serial};

use crate::atlas;
use crate::config::Landing;
use crate::content::Content;
use crate::creatures::{SPAWN_PERIOD, mix};
use crate::doors::way_round;
use crate::floor1::FLOOR1_HOME;
use crate::plans;
use crate::rift::{CITADEL, CITADEL_SPREAD};
use crate::state::ShardState;

/// How far from the landing drawn for it a player arrives (`random_arrival`), in tiles.
pub(crate) const ARRIVAL_SPREAD: u16 = 8;
/// How many tiles are tried for one the player can stand on.
const ARRIVAL_DRAWS: u64 = 32;
/// Most tiles looked at for a walk from an arrival to the middle of it.
const ARRIVAL_NODES: usize = 400;

/// A player about to be moved, as it stood: its session, its place and what it saw.
pub(crate) struct Leaving {
    session: SessionId,
    serial: Serial,
    from: (Facet, Point3D),
    in_view: BTreeSet<Serial>,
    items: BTreeSet<Serial>,
    /// Whether it was fighting someone.
    fighting: bool,
}

impl Leaving {
    /// The player's mobile.
    pub(crate) const fn serial(&self) -> Serial {
        self.serial
    }
}

/// Why the next cycle does not open: its plans cannot be saved.
pub(crate) struct Unbound {
    pub(crate) why: String,
    /// The tick at which the shard tries again.
    again: u64,
}

/// Saves the documents the first floor is dug from as `content` has them, with cycle `cycle_id`,
/// which opens at `opens`, and reads each back as a restart will.
///
/// # Errors
/// Which document the database does not take or give back, and why.
fn save_floor1(db: &WorldDb, content: &Content, cycle_id: u64, opens: u64) -> Result<(), String> {
    for (number, id) in plans::FLOOR1 {
        let path = plans::path_of(id);
        let source = content.text(&path).ok_or(format!("no data/{path}"))?;
        let key = plans::key_of(source);
        let saved = db.save_place_document(key, "floor", id, source);
        let saved = saved.and_then(|()| db.bind_cycle_place(cycle_id, number, key));
        let saved = saved.and_then(|()| db.load_cycle_place(cycle_id, opens, number));
        match saved {
            Ok(Some((_, _, text))) if text == source => {}
            Ok(_) => {
                return Err(format!(
                    "data/{path} is saved under {key:016x} in the tables cycle_places and \
                     place_documents, which give back another text. Restore a backup of the database"
                ));
            }
            Err(err) => return Err(format!("data/{path}: {err}")),
        }
    }
    Ok(())
}

impl ShardState {
    /// Saves with cycle `cycle_id`, before it opens, the plans of its first floor, so that a restart
    /// digs the floor from them whatever the shard's data say by then (RFC-0055, decision 4).
    /// Returns whether the cycle may open. One whose plans are not saved does not: the shard tries
    /// again every [`SPAWN_PERIOD`], and says why once for each cause.
    fn bind_cycle(&mut self, cycle_id: u64) -> bool {
        let Some(db) = &self.db else {
            return true;
        };
        if self.unbound.as_ref().is_some_and(|it| self.tick < it.again) {
            return false;
        }
        // The cycle opens on the next tick, and what counts is what a restart will read then.
        let opens = self.tick.saturating_add(1);
        let Err(why) = save_floor1(db, &self.config.content, cycle_id, opens) else {
            if self.unbound.take().is_some() {
                info!(cycle_id, "the cycle's plans are saved at last");
            }
            return true;
        };
        self.metrics.cycles_unbound += 1;
        if self.unbound.as_ref().is_none_or(|it| it.why != why) {
            error!(cycle_id, %why, "no cycle opens: the plans of its first floor cannot be saved");
        }
        let again = self.tick + SPAWN_PERIOD;
        self.unbound = Some(Unbound { why, again });
        false
    }

    /// Opens the next cycle when the shard has a plaza and no cycle runs, shows its portals to
    /// whoever is near, and tells the players in the world that the Blue portal stands open. What
    /// the last cycle left loose on the first floor goes, and the floor's creatures rise as the
    /// cycle begins (RFC-0043 §5), and the cycle's ways down to the second floor stand. A floor
    /// below the first is expelled at its own hour first, and fills when its own begins.
    pub(crate) async fn run_labyrinth(&mut self) {
        let Some(plaza) = self.config.labyrinth else {
            return;
        };
        self.run_lower_floors().await;
        self.raise_floor2().await;
        if let Some((_, cycle)) = self.world.active_cycle() {
            self.raise_floor1(&cycle).await;
            return;
        }
        let next = self
            .world
            .labyrinth_cycles()
            .into_iter()
            .map(|(_, cycle)| cycle.cycle_id)
            .max()
            .unwrap_or(0)
            + 1;
        if !self.bind_cycle(next) {
            return;
        }
        let floor = self.next_floor1(next);
        let opened =
            self.apply_command(GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle {
                cycle_id: next,
                plaza: plaza.facet,
                blue_at: plaza.blue_at,
                red_at: plaza.red_at,
                floor1_seed: floor.seed,
            }));
        if opened.is_ok() {
            // First of all, as a replay does: whatever follows happens on this cycle's floor.
            self.renew_floor_content();
            if let Some(land) = floor.land {
                self.lay_floor1(land);
                atlas::redraw(&self.config, &self.floor_content, atlas::Part::FirstFloor);
            }
            self.clear_floor1().await;
            self.build_floor1(floor.built);
            // Before the veins, which keep off a tile with an item on it.
            self.ensure_monument();
            if let Some((_, cycle)) = self.world.active_cycle() {
                self.stand_descents(cycle.start_tick);
                self.raise_floor1(&cycle).await;
            }
            for (gate, _) in self.world.portal_gates() {
                self.announce_item(gate).await;
            }
            let players: Vec<Serial> = self.serial_to_session.keys().copied().collect();
            for player in players {
                self.tell_mobile(
                    player,
                    "The Blue portal to the Labyrinth opens on the plaza.",
                )
                .await;
            }
        }
    }

    /// A player's accepted step onto an open portal: it goes down to the first floor, near its
    /// home, from there down to the second, in the region that way leads to, and back up to that
    /// same way (RFC-0045 §4), through a rift into the Bloody Citadel, or out of it by the
    /// monument. Returns whether it went. One who steps onto the outer end of the citadel's way
    /// out hears that it leads nowhere from there (RFC-0043 §6).
    pub(crate) async fn take_portal(
        &mut self,
        session: SessionId,
        serial: Serial,
        snapshot: &MobileSnapshot,
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) -> bool {
        let here = self.world.items_in_range(snapshot.facet, snapshot.pos, 0);
        let gates: Vec<_> = here
            .into_iter()
            .filter_map(|item| Some((item, self.world.portal_gate(item)?)))
            .collect();
        let Some(&(portal, gate)) = gates.iter().find(|(_, gate)| gate.open) else {
            if gates
                .iter()
                .any(|(_, gate)| gate.kind == PortalKind::RiftExit)
            {
                self.tell_mobile(serial, "This portal only leads out of the citadel.")
                    .await;
            }
            return false;
        };
        let rift = gate.kind == PortalKind::Rift;
        let way_out = gate.kind == PortalKind::RiftExit;
        let down = gate.kind == PortalKind::Descent;
        let up = gate.kind == PortalKind::Ascent;
        let cycle = self.world.active_cycle();
        let start_tick = cycle.map_or(0, |(_, cycle)| cycle.start_tick);
        let leader = self.parties.group_of(serial);
        let dest_pos = if rift {
            self.arrival(serial, gate.target_facet, CITADEL, CITADEL_SPREAD)
        } else if way_out {
            FLOOR1_HOME
        } else if down {
            let wilds = &self.floor_content.plans.wilds;
            let Some(home) = wilds.landing(snapshot.pos, start_tick, leader) else {
                return false;
            };
            self.arrival(serial, gate.target_facet, home, ARRIVAL_SPREAD)
        } else if up {
            let Some(home) = self.way_above(snapshot.pos) else {
                return false;
            };
            self.arrival(serial, gate.target_facet, home, ARRIVAL_SPREAD)
        } else {
            let home = self.landing(start_tick, leader);
            self.arrival(serial, gate.target_facet, home, ARRIVAL_SPREAD)
        };
        let from = Some((snapshot.facet, snapshot.pos));
        let enter = GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
            mobile: serial,
            portal,
            dest_pos,
        });
        if self.apply_command(enter).is_err() {
            if let Some(grappler) = self.world.grappled_by(serial) {
                let why = format!(
                    "{} segura você: não dá para entrar no portal!",
                    self.name_of(grappler)
                );
                self.tell_mobile(serial, &why).await;
            } else if self.went_in_this_cycle(serial)
                && matches!(gate.kind, PortalKind::Blue | PortalKind::Red)
            {
                self.tell_mobile(serial, "The Labyrinth lets nobody in twice in one cycle.")
                    .await;
            }
            return false;
        }
        self.show_arrival(session, serial, from, in_view_before, items_before)
            .await;
        self.lead_pets(serial, (snapshot.facet, snapshot.pos)).await;
        if rift {
            self.tell_mobile(serial, "You step through the rift into the Bloody Citadel.")
                .await;
            return true;
        }
        if way_out {
            self.tell_mobile(
                serial,
                "You step out of the Bloody Citadel and stand by the monument again.",
            )
            .await;
            return true;
        }
        if down {
            self.tell_mobile(serial, "You go down to the second floor of the Labyrinth.")
                .await;
            return true;
        }
        if up {
            self.tell_mobile(
                serial,
                "You go back up to the first floor of the Labyrinth.",
            )
            .await;
            return true;
        }
        self.tell_mobile(serial, "You step through the portal into the Labyrinth.")
            .await;
        self.count_residence(serial).await;
        true
    }

    /// Whether `mobile` already went down in the running cycle (RFC-0033 §2.1: once each).
    fn went_in_this_cycle(&self, mobile: Serial) -> bool {
        let entry = self.world.cycle_entry(mobile);
        let cycle = self.world.active_cycle();
        entry.is_some_and(|entry| cycle.is_some_and(|(_, now)| now.cycle_id == entry.cycle_id))
    }

    /// The tile of the first floor the party `leader` stands for arrives around, or `leader`
    /// alone, in the cycle that started at `start_tick` ([`crate::cavern::Cavern::landing`]), or
    /// the one the config asks for ([`crate::ShardConfig::labyrinth_landing`]).
    pub(crate) fn landing(&self, start_tick: u64, leader: Serial) -> Point3D {
        let cavern = &self.floor_content.plans.cavern;
        let floor = uo_ecsr::floor_facet(1);
        let ground = |x, y| match floor {
            Some(floor) => self.free_ground(floor, Point3D::new(x, y, FLOOR1_HOME.z)),
            None => Some(FLOOR1_HOME.z),
        };
        let asked = match self.config.labyrinth_landing {
            Some(Landing::Tile(x, y)) if cavern.is_on_the_plan(x, y) => {
                ground(x, y).map(|z| Point3D::new(x, y, z))
            }
            Some(Landing::Nests) => cavern.landing_in_a_nest(start_tick, leader, ground),
            Some(Landing::Tile(..)) | None => None,
        };
        asked.unwrap_or_else(|| cavern.landing(start_tick, leader, ground))
    }

    /// The height somebody put near `at` stands at on its tile: `None` where the land has no
    /// ground, or a barrier stands (RFC-0040 §1).
    fn free_ground(&self, floor: Facet, at: Point3D) -> Option<i8> {
        if self.world.barrier_at(floor, at).is_some() {
            return None;
        }
        match self.config.terrain.as_deref() {
            Some(terrain) => terrain.walk_height(floor, at.x, at.y, at.z).ok()?,
            None => Some(at.z),
        }
    }

    /// Where `mobile` arrives on the floor on `floor`: a tile it can stand on, and walk to `home`
    /// from, within `spread` tiles of it, drawn from this tick, or `home` when
    /// [`ARRIVAL_DRAWS`] draws find none.
    pub(crate) fn arrival(
        &self,
        mobile: Serial,
        floor: Facet,
        home: Point3D,
        spread: u16,
    ) -> Point3D {
        let near = |base: u16, bits: u64| {
            let delta = i32::try_from(bits % u64::from(2 * spread + 1)).unwrap_or(0);
            u16::try_from((i32::from(base) + delta - i32::from(spread)).max(0)).unwrap_or(base)
        };
        (0..ARRIVAL_DRAWS)
            .find_map(|draw| {
                let roll = mix(u64::from(mobile.raw()) ^ mix(self.tick ^ draw));
                let (x, y) = (near(home.x, roll), near(home.y, roll >> 16));
                let z = self.free_ground(floor, Point3D::new(x, y, home.z))?;
                let at = Point3D::new(x, y, z);
                let Some(terrain) = self.config.terrain.as_deref() else {
                    return Some(at);
                };
                // The next tunnel may be a few tiles away and a long walk.
                let way = way_round(
                    &self.world,
                    terrain,
                    (floor, None),
                    (at, home),
                    ARRIVAL_NODES,
                );
                way.map(|_| at)
            })
            .unwrap_or(home)
    }

    /// The portals that stand now, with where they stand.
    pub(crate) fn portals_standing(&self) -> Vec<(Serial, Facet, Point3D)> {
        self.world
            .portal_gates()
            .into_iter()
            .filter_map(|(gate, _)| {
                let ground = self.world.ground_item(gate).ok()?;
                Some((gate, ground.facet, ground.pos))
            })
            .collect()
    }

    /// Takes the portals of `stood` that are gone from the world off the screens around them.
    pub(crate) async fn hide_fallen_portals(&mut self, stood: Vec<(Serial, Facet, Point3D)>) {
        for (gate, facet, pos) in stood {
            if !self.world.contains(gate) {
                self.remove_ground_item_from_view(facet, pos, gate).await;
            }
        }
    }

    /// The player of `serial` as it stands before a move, if it has a session.
    fn leaving(&self, serial: Serial) -> Option<Leaving> {
        let &session = self.serial_to_session.get(&serial)?;
        let before = self.world.mobile_snapshot(serial).ok()?;
        Some(Leaving {
            session,
            serial,
            from: (before.facet, before.pos),
            in_view: self.others_in_view(&before),
            items: self.items_in_view(&before),
            fighting: self.world.combatant(serial).is_some(),
        })
    }

    /// The players with a session standing on `facet`, as they stand before a move.
    pub(crate) fn players_on(&self, facet: Facet) -> Vec<Leaving> {
        let there = |serial: &&Serial| {
            let before = self.world.mobile_snapshot(**serial);
            before.is_ok_and(|m| m.facet == facet)
        };
        let players = self.serial_to_session.keys().filter(there);
        players.filter_map(|&serial| self.leaving(serial)).collect()
    }

    /// The players with a session standing within `range` tiles of `pos` on `facet`, as they
    /// stand before a move.
    pub(crate) fn players_near(&self, facet: Facet, pos: Point3D, range: u16) -> Vec<Leaving> {
        let near = self.world.mobiles_in_range(facet, pos, range);
        near.into_iter()
            .filter_map(|mobile| self.leaving(mobile))
            .collect()
    }

    /// Shows a player the floor's expulsion moved where it arrives. What it was casting ends
    /// with the floor, as its fights do (`EcsrWorld::expel_floor`).
    pub(crate) async fn show_expelled(&mut self, leaving: Leaving) {
        self.show_moved(
            leaving,
            "The first floor closes, and the Labyrinth casts you back to the plaza.",
        )
        .await;
    }

    /// Shows a player something moved where it arrives, and tells it `why`.
    pub(crate) async fn show_moved(&mut self, leaving: Leaving, why: &str) {
        let moved = self
            .world
            .mobile_snapshot(leaving.serial)
            .is_ok_and(|now| (now.facet, now.pos) != leaving.from);
        if !moved {
            return;
        }
        self.interrupt_execution(leaving.serial).await;
        if leaving.fighting && self.world.combatant(leaving.serial).is_none() {
            // `0xAA`: its client marks the old foe until it is told of none.
            let combatant = Serial::ZERO;
            self.send_packet(leaving.session, ServerPacket::ChangeCombatant { combatant })
                .await;
        }
        self.show_arrival(
            leaving.session,
            leaving.serial,
            Some(leaving.from),
            &leaving.in_view,
            &leaving.items,
        )
        .await;
        self.tell_mobile(leaving.serial, why).await;
        self.bring_pets(leaving.serial, leaving.from).await;
    }
}
