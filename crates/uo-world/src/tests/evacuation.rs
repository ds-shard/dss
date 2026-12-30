//! Who lives in the city leaves a house that burns, calls out, and comes back (RFC-0067, Emenda 6).

use std::sync::Arc;

use uo_data::rafdonia::Building;
use uo_ecsr::StimulusKind;

use super::floor1::{replays, ticks};
use super::portals::{ANN, plaza, run, sent};
use super::townsfolk::played;
use super::*;
use crate::rafdonia_structures::{burns, extent};

const HERE: Facet = Facet::Felucca;

/// A house of two storeys at half past two in the morning, whose owner sleeps upstairs. Ann is in
/// the plaza.
struct Night {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    owner: Serial,
    bed: Point3D,
    building: Building,
}

async fn a_night(wood: bool) -> Result<Night, String> {
    let (land, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let (mut state, rx, ann, _) = plaza().await?;
    let config = played(Some(Arc::clone(&island)));
    let sleeps_in = |it: &Building, at: Point3D| {
        let (west, north, east, south) = extent(it);
        (west..=east).contains(&at.x) && (north..=south).contains(&at.y)
    };
    let homes = island.buildings().iter().filter(|it| {
        let mut walls = it.storeys().flat_map(|plan| &plan.walls);
        it.kind.is_home() && it.lived_in && walls.all(|wall| burns(wall.material) == wood)
    });
    let (building, day) = homes
        .filter_map(|it| {
            let mut days = config.routines.iter();
            let day = days.find(|day| day.home.is_some_and(|home| sleeps_in(it, home)))?;
            let bed = day.shifts.first()?.at;
            (bed.z > 0 && sleeps_in(it, bed)).then_some((it, day))
        })
        .next()
        .ok_or("no such house")?;
    let (home, bed) = (day.home.ok_or("a home")?, day.shifts[0].at);
    let npcs = config.npcs.iter();
    state.config.npcs = npcs.filter(|it| it.home == home).cloned().collect();
    state.config.routines = vec![day.clone()];
    state.config.doors.clone_from(&config.doors);
    state.config.terrain = Some(land);
    let building = building.clone();
    state.config.rafdonia = Some(island);
    state.config.live_map = true;
    state.config.labyrinth = None;
    state.config.creatures = Vec::new();
    state.open_doors = None;
    state.breaches = None;
    state.burnt_houses = None;
    let night = (1..200_000).find(|&tick| crate::sky::time_at(tick, HERE, home.x) == (2, 30));
    state.tick = night.ok_or("no night")?;
    ticks(&mut state, 401).await;
    let npcs = crate::npcs::at_their_posts(&state.world, &state.config.npcs);
    let &(owner, _) = npcs.first().ok_or("nobody lives there")?;
    let night = Night {
        state,
        rx,
        ann,
        owner,
        bed,
        building,
    };
    assert_eq!(night.at(owner)?, bed);
    assert!(night.state.is_asleep(owner));
    Ok(night)
}

impl Night {
    fn at(&self, who: Serial) -> Result<Point3D, String> {
        let me = self.state.world.mobile_snapshot(who);
        Ok(me.map_err(|e| e.to_string())?.pos)
    }

    fn is_in(&self, who: Serial) -> Result<bool, String> {
        let (at, (west, north, east, south)) = (self.at(who)?, extent(&self.building));
        Ok((west..=east).contains(&at.x) && (north..=south).contains(&at.y))
    }

    /// Sets `count` chests alight on the ground floor, in the room under the bed or the one one
    /// comes into, whichever has a free tile.
    fn light(&mut self, count: usize) -> Result<Point3D, String> {
        let land = self.state.config.terrain.clone().ok_or("a land")?;
        let plan = &self.building.plan;
        let under = plan.room_at(self.bed.x, self.bed.y);
        let mut rooms: Vec<_> = plan.rooms.iter().collect();
        rooms.sort_by_key(|it| Some(it.id) != under);
        let tiles = rooms.into_iter().flat_map(|it| &it.floor).flat_map(|it| {
            let [west, north, east, south] = *it;
            (north..=south).flat_map(move |y| (west..=east).map(move |x| (x, y)))
        });
        let mut free = tiles.filter(|&(x, y)| {
            let stands = land.rest_z(HERE, x, y, 0).ok().flatten() == Some(0);
            stands && !self.building.stairs.iter().any(|it| it.foot == (x, y))
        });
        let (x, y) = free.next().ok_or("no floor")?;
        let at = Point3D::new(x, y, 0);
        self.light_at(at, count)?;
        Ok(at)
    }

    /// Sets `count` chests alight at `at`.
    fn light_at(&mut self, at: Point3D, count: usize) -> Result<(), String> {
        for _ in 0..count {
            let chest = GameCommand::SpawnItem {
                item_type: "oak_chest".to_string(),
                facet: HERE,
                at,
                amount: 1,
                hue: None,
            };
            let chest = run(&mut self.state, chest)?.ok_or("a chest")?;
            let spark = GameCommand::ApplyStimulus {
                facet: HERE,
                at,
                radius: 0,
                target: Some(chest),
                kind: StimulusKind::Thermal,
                intensity: 1_000,
                tick: self.state.tick,
            };
            run(&mut self.state, spark)?;
        }
        Ok(())
    }

    /// A guest, whom fire can hurt, on the tile of the bed.
    fn guest(&mut self) -> Result<Serial, String> {
        let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a guest".to_string(),
            key: Some(RuleKey::of("a_guest")),
            body: 0x0190,
            hue: 0,
            facet: HERE,
            at: self.bed,
            home: self.bed,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        });
        run(&mut self.state, spawn)?.ok_or_else(|| "a guest".to_string())
    }

    fn hits(&self, who: Serial) -> Result<u16, String> {
        let vitals = self.state.world.vitals_of(who);
        Ok(vitals.map_err(|e| e.to_string())?.hits)
    }
}

/// Nobody looks on, all doors are shut, and the room below burns: both who sleep upstairs are in
/// the street before the storey comes down.
#[tokio::test]
async fn whoever_sleeps_over_a_fire_gets_out_alive() -> Result<(), String> {
    let mut night = a_night(true).await?;
    let guest = night.guest()?;
    let owner = night.owner;
    night.light(2)?;
    let mut out = None;
    for tick in 1..=400 {
        ticks(&mut night.state, 1).await;
        if out.is_none() && !night.is_in(owner)? && !night.is_in(guest)? {
            out = Some((tick, night.state.pending_collapses.is_empty()));
        }
        if out.is_none() {
            assert!(!night.state.is_asleep(owner) || tick <= 40, "still asleep");
        }
        let burns = night.state.world.has_active_atmosphere();
        if out.is_some() && burns {
            assert!(
                !night.is_in(owner)? && !night.is_in(guest)?,
                "{tick}: back into it"
            );
        }
    }
    let (_, stood) = out.ok_or("somebody stays in")?;
    assert!(stood, "the house stood when they came out");
    assert!(night.hits(guest)? > 0);
    replays(&night.state)?;
    Ok(())
}

/// Stone does not burn. Once the smoke is gone, whoever lives there is back in bed.
#[tokio::test]
async fn they_go_back_to_bed_once_the_air_is_calm() -> Result<(), String> {
    let mut night = a_night(false).await?;
    let owner = night.owner;
    night.light(2)?;
    ticks(&mut night.state, 200).await;
    assert!(!night.is_in(owner)?, "out");
    for _ in 200..2_000 {
        let calm = !night.state.world.has_active_atmosphere();
        ticks(&mut night.state, 1).await;
        if night.state.is_asleep(owner) {
            assert!(calm, "back into the smoke");
            replays(&night.state)?;
            return Ok(());
        }
    }
    Err("never back in bed".to_string())
}

/// Whoever is in the street hears of it, a few times and not from everybody at once.
#[tokio::test]
async fn they_call_out_and_not_all_at_once() -> Result<(), String> {
    let mut night = a_night(true).await?;
    let mut guests = Vec::new();
    for _ in 0..4 {
        guests.push(night.guest()?);
    }
    let (x, y) = night.building.door;
    let go = GameCommand::Teleport {
        mobile: night.ann,
        facet: HERE,
        to: Point3D::new(x, y, 0),
    };
    run(&mut night.state, go)?;
    night.light(2)?;
    sent(&mut night.rx);
    let mut calls = Vec::new();
    let mut inside = night.is_in(night.owner)?;
    for tick in 1..=400_u64 {
        ticks(&mut night.state, 1).await;
        inside &= night.is_in(night.owner)?;
        for (to, packet) in sent(&mut night.rx) {
            if let ServerPacket::UnicodeMessage { serial, text, .. } = packet
                && to == ANN
                && (serial == night.owner || guests.contains(&serial))
            {
                calls.push((tick, serial, text));
            }
        }
    }
    // Once it is over the owner says good night, as on any other.
    calls.retain(|(_, _, text)| !text.starts_with("Boa noite"));
    assert!(calls.len() >= 3, "{calls:?}");
    assert!(
        calls
            .iter()
            .any(|(_, _, text)| text.starts_with("Tem fogo "))
    );
    assert!(
        calls.windows(2).all(|it| it[1].0 - it[0].0 >= 60),
        "{calls:?}"
    );
    for who in guests.into_iter().chain([night.owner]) {
        assert!(calls.iter().filter(|it| it.1 == who).count() <= 2);
    }
    assert!(!inside, "the owner left");
    Ok(())
}

/// Whoever comes down goes round what burns on the way it would have taken.
#[tokio::test]
async fn nobody_walks_through_fire_while_another_way_is_free() -> Result<(), String> {
    let mut night = a_night(false).await?;
    let owner = night.owner;
    night.light(2)?;
    let mut walked = Vec::new();
    for _ in 0..200 {
        ticks(&mut night.state, 1).await;
        let at = night.at(owner)?;
        if at.z == 0 && night.is_in(owner)? && walked.last() != Some(&at) {
            walked.push(at);
        }
    }
    let mut round = 0;
    for &on_the_way in &walked {
        let mut night = a_night(false).await?;
        let owner = night.owner;
        let land = night.state.config.terrain.clone().ok_or("a land")?;
        let (x, y) = night.building.door;
        let way = (night.bed, Point3D::new(x, y, 0));
        let walker = (HERE, Some(owner));
        let nodes = crate::creatures::ERRAND_PATH_NODES;
        let on = |at: Point3D| at == on_the_way;
        let world = &night.state.world;
        if crate::doors::way_round_but(world, &land, walker, way, nodes, on).is_none() {
            continue;
        }
        if round == 2 {
            break;
        }
        round += 1;
        night.light_at(on_the_way, 1)?;
        let mut left = false;
        for tick in 1..=200 {
            ticks(&mut night.state, 1).await;
            let burning = night.state.world.burning_matter();
            let at = night.at(owner)?;
            let caught = burning.iter().any(|&(_, fire, _)| fire == at);
            assert!(!caught, "{tick}: in the fire at {at:?}");
            left |= !night.is_in(owner)?;
        }
        assert!(left, "it gets out past {on_the_way:?}");
    }
    assert!(round > 0, "no way round anything of {walked:?}");
    Ok(())
}

impl Night {
    /// The shard starts again: nothing is left but the world it saved, on land made anew.
    fn restart(&mut self) -> Result<(), String> {
        let (land, _) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
        let world = EcsrWorld::from_snapshot(&self.state.world.snapshot());
        self.state.world = world.map_err(|e| e.to_string())?;
        self.state.config.terrain = Some(land);
        self.state.breaches = None;
        self.state.burnt_houses = None;
        self.state.pending_collapses.clear();
        self.state.evacuation = crate::evacuation::Evacuation::default();
        self.state.routines = crate::routines::Routines::default();
        self.state.wander = crate::creatures::Wander::default();
        Ok(())
    }

    fn smoke(&self) -> u32 {
        let cells = self.state.world.structures_on_map().into_iter();
        let cells = cells.filter_map(|it| self.state.world.structure(it));
        let smoke = cells.flat_map(|it| it.cells).map(|it| it.atmosphere.smoke);
        smoke.max().unwrap_or_default()
    }
}

/// Whoever waits in the street when the shard starts again goes on waiting there until the air is
/// calm, early in the fire and late, and whether or not somebody looks on.
#[tokio::test]
async fn a_restart_sends_nobody_back_into_the_fire() -> Result<(), String> {
    for (late, seen) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = format!("late {late}, seen {seen}");
        let mut night = a_night(true).await?;
        let owner = night.owner;
        night.light(2)?;
        ticks(&mut night.state, 100).await;
        assert!(!night.is_in(owner)?, "{what}: out");
        while late && night.smoke() >= uo_ecsr::SMOKE_WARNING_THRESHOLD / 2 {
            ticks(&mut night.state, 1).await;
        }
        while night.state.tick % 20 != 7 {
            ticks(&mut night.state, 1).await;
        }
        assert!(
            night.state.world.has_active_atmosphere(),
            "{what}: it burns"
        );
        if seen {
            let go = GameCommand::Teleport {
                mobile: night.ann,
                facet: HERE,
                to: night.at(owner)?,
            };
            run(&mut night.state, go)?;
        }
        let waits_at = night.at(owner)?;
        night.restart()?;
        let mut waited = 0;
        while night.state.world.has_active_atmosphere() {
            assert!(!night.is_in(owner)?, "{what}: in after {waited}");
            let strays = night.at(owner)?.chebyshev_distance(waits_at);
            assert!(strays <= 2, "{what}: {strays} tiles off after {waited}");
            ticks(&mut night.state, 1).await;
            waited += 1;
        }
        assert!(waited > 20, "{what}: only {waited} ticks");
    }
    Ok(())
}

/// A fire on the storey above the way out is in nobody's way: the way is not looked for again.
#[tokio::test]
async fn a_fire_upstairs_is_not_on_the_way_below() -> Result<(), String> {
    let mut night = a_night(false).await?;
    let owner = night.owner;
    night.light(2)?;
    while night.at(owner)?.z != 0 {
        ticks(&mut night.state, 1).await;
        assert!(night.is_in(owner)?, "it came by the ground floor");
    }
    let steps = night.state.wander.steps_left(owner).ok_or("it runs")?;
    let step = *steps.front().ok_or("a step")?;
    let (width, height) = HERE.dimensions();
    let next = night.at(owner)?.stepped(step, width, height);
    assert!(night.state.runs_clear(owner));
    night.light_at(Point3D::new(next.x, next.y, 20), 1)?;
    assert!(night.state.runs_clear(owner), "above it");
    night.light_at(next, 1)?;
    assert!(!night.state.runs_clear(owner), "on it");
    Ok(())
}

/// Whoever keeps a shop with no routine goes back to it all the same, out of the largest building
/// there is, whether or not somebody looks on.
#[tokio::test]
async fn whoever_has_no_routine_goes_back_too() -> Result<(), String> {
    for seen in [false, true] {
        let (mut state, rx, ann, _) = plaza().await?;
        let (land, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
        let config = played(Some(Arc::clone(&island)));
        let has_a_day = |npc: &NpcSpawn| {
            let mut days = config.routines.iter();
            days.any(|day| day.home == Some(npc.home))
        };
        let keeps = |it: &Building| {
            let (west, north, east, south) = extent(it);
            let mut npcs = config.npcs.iter().filter(|npc| !has_a_day(npc));
            npcs.find(|npc| {
                let at = npc.home;
                (west..=east).contains(&at.x) && (north..=south).contains(&at.y)
            })
        };
        let size = |it: &Building| {
            let (west, north, east, south) = extent(it);
            (east - west) * (south - north)
        };
        let kept = island.buildings().iter().filter(|it| !it.kind.is_home());
        let kept = kept.filter_map(|it| Some((it, keeps(it)?)));
        let (building, npc) = kept.max_by_key(|(it, _)| size(it)).ok_or("no shop")?;
        let (building, npc) = (building.clone(), npc.clone());
        let home = npc.home;
        state.config.npcs = vec![npc];
        state.config.routines = Vec::new();
        state.config.doors.clone_from(&config.doors);
        state.config.terrain = Some(land);
        state.config.rafdonia = Some(island);
        state.config.live_map = true;
        state.config.labyrinth = None;
        state.config.creatures = Vec::new();
        state.open_doors = None;
        state.breaches = None;
        state.burnt_houses = None;
        ticks(&mut state, 200).await;
        let npcs = crate::npcs::at_their_posts(&state.world, &state.config.npcs);
        let &(owner, _) = npcs.first().ok_or("nobody keeps it")?;
        let mut night = Night {
            state,
            rx,
            ann,
            owner,
            bed: home,
            building,
        };
        assert_eq!(night.at(owner)?, home);
        // It takes more than a chest or two to fill so large a room with smoke.
        for _ in 0..5 {
            night.light(2)?;
            ticks(&mut night.state, 5).await;
        }
        let mut ran = 25;
        while night.is_in(owner)? {
            ticks(&mut night.state, 1).await;
            ran += 1;
            assert!(ran < 300, "seen {seen}: still in there");
        }
        if seen {
            let go = GameCommand::Teleport {
                mobile: ann,
                facet: HERE,
                to: night.at(owner)?,
            };
            run(&mut night.state, go)?;
        }
        let mut waited = 0;
        while night.at(owner)? != home {
            ticks(&mut night.state, 1).await;
            waited += 1;
            assert!(
                waited < 3_000,
                "seen {seen}: still at {:?}",
                night.at(owner)?
            );
        }
        assert!(!night.state.world.has_active_atmosphere());
    }
    Ok(())
}
