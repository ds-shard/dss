//! Holes in the walls of the city (RFC-0040 §4): what makes one, who walks through, and the wall
//! that is there again a day later.

use uo_data::rafdonia::{Beyond, WallSide, wall_material};

use super::floor1::{replays, ticks};
use super::lodes::{give, said};
use super::portals::{ANN, plaza, run, sent};
use super::*;
use crate::breaches::MENDED_AFTER;
use crate::events::DomainEvent;
use crate::harvest::HARVEST_DELAY_TICKS;

const HERE: Facet = Facet::Felucca;

/// A wall of a house of the city, the tile outside before it and the one inside behind it.
struct Site {
    wall: Point3D,
    graphic: u16,
    outside: Point3D,
    inside: Point3D,
}

/// The south wall of some house of `state`, away from its corners, doors and windows, of `material`
/// if one is asked for.
fn site(state: &ShardState, material: Option<&str>) -> Result<Site, String> {
    let island = state.config.rafdonia.as_deref().ok_or("an island")?;
    let land = state.config.terrain.as_deref().ok_or("a land")?;
    let clear = |at: Point3D| land.rest_z(HERE, at.x, at.y, 0).ok().flatten() == Some(0);
    for wall in island
        .buildings()
        .iter()
        .filter(|it| it.kind.is_home())
        .flat_map(|it| &it.plan.walls)
    {
        let outdoors = wall.beyond == Beyond::Outdoors && wall.side == WallSide::South;
        if !outdoors || material.is_some_and(|it| it != wall.material) {
            continue;
        }
        for x in wall.from.0 + 1..wall.to.0 {
            let at = |dy: i16| Point3D::new(x, wall.from.1.saturating_add_signed(dy), 0);
            let statics = land
                .statics(HERE, x, wall.from.1)
                .map_err(|e| e.to_string())?;
            let stands = statics
                .iter()
                .find(|it| it.z == 0 && wall_material(it.id).is_some());
            if let Some(stands) = stands
                && clear(at(1))
                && clear(at(-1))
                && !clear(at(0))
            {
                return Ok(Site {
                    wall: at(0),
                    graphic: stands.id,
                    outside: at(1),
                    inside: at(-1),
                });
            }
        }
    }
    Err(format!("no wall of {material:?}"))
}

struct Scene {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    bob: Serial,
    pickaxe: Serial,
    site: Site,
}

/// Ann with a pickaxe before a wall of a house, and Bob beside her.
async fn before_a_wall(material: Option<&str>) -> Result<Scene, String> {
    let (land, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let middle = island.plaza();
    state.config.terrain = Some(land);
    state.config.rafdonia = Some(island);
    state.config.live_map = true;
    state.config.labyrinth = None;
    let area = crate::GuardedArea {
        name: "Rafdonia".to_string(),
        key: RuleKey::of("rafdonia"),
        facet: HERE,
        x1: middle.x - 700,
        y1: middle.y - 700,
        x2: middle.x + 700,
        y2: middle.y + 700,
    };
    state.config.guarded = vec![area];
    state.breaches = None;
    let site = site(&state, material)?;
    let beside = Point3D::new(site.outside.x + 1, site.outside.y, 0);
    for (mobile, to) in [(ann, site.outside), (bob, beside)] {
        run(
            &mut state,
            GameCommand::Teleport {
                mobile,
                facet: HERE,
                to,
            },
        )?;
    }
    state.ensure_backpack(ann);
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let pickaxe = give(&mut state, pack, "Pickaxe")?;
    ticks(&mut state, 1).await;
    sent(&mut rx);
    Ok(Scene {
        state,
        rx,
        ann,
        bob,
        pickaxe,
        site,
    })
}

impl Scene {
    /// Ann aims her pickaxe at the wall.
    async fn strike(&mut self) -> Result<(), String> {
        self.state
            .handle_double_click(ANN, self.pickaxe, false)
            .await;
        let cursor = sent(&mut self.rx)
            .into_iter()
            .find_map(|(_, packet)| match packet {
                ServerPacket::TargetCursor { cursor, .. } => Some(cursor),
                _ => None,
            });
        let Point3D { x, y, z } = self.site.wall;
        let answer = ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_GROUND,
            cursor: cursor.ok_or("a target cursor")?,
            flags: 0,
            serial: Serial::new(0),
            x,
            y,
            z,
            graphic: self.site.graphic,
        };
        self.state.handle_target_response(ANN, answer).await;
        Ok(())
    }

    fn piece(&self) -> Option<Serial> {
        let items = self.state.world.items_in_range(HERE, self.site.wall, 0);
        items
            .into_iter()
            .find(|&it| self.state.world.is_barrier(it))
    }

    fn rubble(&self) -> bool {
        let items = self.state.world.items_in_range(HERE, self.site.wall, 0);
        items.into_iter().any(|it| {
            let item = self.state.world.item_stack(it);
            item.is_ok_and(|it| it.item_type.as_deref() == Some("WallRubble"))
        })
    }

    fn walks_in(&self) -> bool {
        let land = self.state.config.terrain.as_deref();
        let way = (self.site.outside, self.site.inside);
        let walker = (HERE, None);
        let way =
            land.and_then(|it| crate::doors::way_round(&self.state.world, it, walker, way, 64));
        way.is_some_and(|way| way.len() <= 3)
    }

    /// Statics on the tile of the wall that are walls.
    fn standing(&self) -> usize {
        let land = self.state.config.terrain.as_deref();
        let there = land.and_then(|it| it.statics(HERE, self.site.wall.x, self.site.wall.y).ok());
        there.map_or(0, |it| {
            it.iter()
                .filter(|it| wall_material(it.id).is_some())
                .count()
        })
    }

    /// Strikes until the wall breaks. How many blows that took.
    async fn break_in(&mut self) -> Result<u32, String> {
        if self.piece().is_none() {
            self.strike().await?;
        }
        let mut blows = 0;
        while self.piece().is_some() && blows < 60 {
            ticks(&mut self.state, HARVEST_DELAY_TICKS).await;
            blows += 1;
        }
        ticks(&mut self.state, 10).await;
        Ok(blows)
    }
}

#[tokio::test]
async fn a_blow_at_a_wall_is_a_crime_once_the_law_hears_of_it() -> Result<(), String> {
    let mut scene = before_a_wall(None).await?;
    let known = |scene: &Scene| {
        let state = &scene.state;
        state.law.knows_criminal(scene.bob, scene.ann, state.tick)
    };
    scene.strike().await?;
    let doer = scene.ann;
    assert_eq!(
        scene.state.unheard_events(),
        [DomainEvent::CityWallStruck { doer }]
    );
    assert!(!known(&scene), "the wall knows no law");
    scene.state.deliver_events().await;
    assert!(known(&scene));
    Ok(())
}

#[tokio::test]
async fn a_wall_comes_down_and_stands_again_a_day_later() -> Result<(), String> {
    let mut scene = before_a_wall(None).await?;
    let stood = scene.standing();
    assert!(stood > 0 && !scene.walks_in());
    scene.strike().await?;
    let piece = scene.piece().ok_or("a piece of the wall")?;
    assert!(!scene.walks_in(), "it still stands");
    ticks(&mut scene.state, 1).await;
    let blows = scene.break_in().await;
    assert!(!scene.state.world.contains(piece), "{blows:?}");
    assert!(scene.rubble() && scene.walks_in() && scene.standing() < stood);
    let texts = said(&sent(&mut scene.rx));
    assert!(
        texts.contains(&"You've committed a criminal act!!".to_string()),
        "{texts:?}"
    );
    assert!(
        scene
            .state
            .law
            .knows_criminal(scene.bob, scene.ann, scene.state.tick)
    );

    // The first may only turn her round.
    let at = |scene: &Scene| {
        scene
            .state
            .world
            .mobile_snapshot(scene.ann)
            .map(|me| me.pos)
    };
    for _ in 0..3 {
        if at(&scene).ok() == Some(scene.site.inside) {
            break;
        }
        let (mobile, direction, running) = (scene.ann, Direction::North, false);
        let step = GameCommand::Move {
            mobile,
            direction,
            running,
        };
        run(&mut scene.state, step)?;
        ticks(&mut scene.state, 10).await;
    }
    assert_eq!(at(&scene).ok(), Some(scene.site.inside));

    // Somebody in the hole keeps it open.
    let (facet, to) = (HERE, scene.site.wall);
    let into = |mobile| GameCommand::Teleport { mobile, facet, to };
    run(&mut scene.state, into(scene.ann))?;
    scene.state.tick += MENDED_AFTER;
    ticks(&mut scene.state, 10).await;
    assert!(scene.rubble() && scene.walks_in());
    let to = scene.site.outside;
    run(
        &mut scene.state,
        GameCommand::Teleport {
            mobile: scene.ann,
            facet,
            to,
        },
    )?;
    ticks(&mut scene.state, 10).await;
    assert!(!scene.rubble() && !scene.walks_in());
    assert_eq!(scene.standing(), stood);
    // On land that has every wall the log alone has to say where she could walk.
    let (land, _) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    scene.state.config.terrain = Some(land);
    assert!(replays(&scene.state)? > 0);
    Ok(())
}

/// The harder a wall is built, the more blows it takes.
#[tokio::test]
async fn a_wall_is_as_hard_as_what_it_is_built_of() -> Result<(), String> {
    let mut blows = Vec::new();
    for material in ["plaster", "fieldstone"] {
        blows.push(before_a_wall(Some(material)).await?.break_in().await?);
    }
    assert!(blows[0] < blows[1] && blows[1] < 60, "{blows:?}");
    Ok(())
}

/// A shard that starts again has the hole, on land made anew.
#[tokio::test]
async fn a_hole_outlives_the_shard() -> Result<(), String> {
    let mut scene = before_a_wall(None).await?;
    scene.break_in().await?;
    let left = scene.standing();
    let (land, _) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let world = EcsrWorld::from_snapshot(&scene.state.world.snapshot());
    scene.state.world = world.map_err(|e| e.to_string())?;
    scene.state.config.terrain = Some(land);
    scene.state.breaches = None;
    assert!(scene.standing() > left && !scene.walks_in());
    scene.state.know_breaches();
    assert!(scene.standing() == left && scene.walks_in() && scene.rubble());

    // Clients that keep their own land see the wall, so there it stands.
    scene.state.config.live_map = false;
    scene.state.breaches = None;
    scene.state.know_breaches();
    assert!(!scene.rubble());
    Ok(())
}
