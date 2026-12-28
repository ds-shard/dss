//! RFC-0065 §6 and §7: the canonical cottage compiles, for all it takes, and each guard finds what
//! it is there for.
#![allow(clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dss_bim_compiler::snapshot::{SnapshotError, decode, encode, hash};
use dss_bim_compiler::{
    Blueprint, Building, Compiled, Enclosure, Guard, Library, PortalState, plan, suite,
};

const COTTAGE: &str = include_str!("../../../blueprints/buildings/stone_cottage_v1.toml");
const WRONG: &str = include_str!("fixtures/sealed_room_and_narrow_door.toml");

fn blueprints() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints")
}

fn library() -> Library {
    Library::open(&blueprints()).expect("the repository's own")
}

fn compile(text: &str, params: &[(&str, i64)]) -> Compiled {
    let source = Blueprint::parse(text).expect("a blueprint");
    let chosen: BTreeMap<_, _> = params.iter().map(|&(k, v)| (k.to_string(), v)).collect();
    let compiled = library().compile(&source, &chosen, 0);
    compiled.expect("its profile is there")
}

fn cottage() -> Building {
    compile(COTTAGE, &[]).sound().expect("a sound one")
}

/// What is found in the cottage once `from` is `to` in it.
fn found(from: &str, to: &str) -> Vec<(Guard, String)> {
    assert!(COTTAGE.contains(from), "the cottage has no `{from}`");
    let compiled = compile(&COTTAGE.replacen(from, to, 1), &[]);
    let findings = compiled.findings.into_iter();
    findings.map(|it| (it.guard, it.place)).collect()
}

fn one(guard: Guard, place: &str) -> Vec<(Guard, String)> {
    vec![(guard, place.to_string())]
}

#[test]
fn the_cottage_has_its_two_rooms_and_one_wall_between_them() {
    let it = cottage();
    let cells: Vec<_> = it
        .cells
        .iter()
        .map(|c| (c.id.as_str(), c.min_q, c.max_q))
        .collect();
    assert_eq!(
        cells,
        [("bedroom", [20, 0], [36, 16]), ("hall", [0, 0], [20, 16]),]
    );
    assert!(it.cells.iter().all(|c| c.enclosure == Enclosure::Indoor));
    // 4 m by 4 m by 3 m, and 5 m by 4 m by 3 m.
    let air: Vec<_> = it.cells.iter().map(|c| c.volume_dm3).collect();
    assert_eq!(air, [48_000, 60_000]);

    assert_eq!(it.walls.len(), 7);
    let inner: Vec<_> = it.walls.iter().filter(|w| !w.exterior()).collect();
    assert_eq!(inner.len(), 1, "a shared edge is one wall");
    assert_eq!((inner[0].p0_q, inner[0].p1_q), ([20, 0], [20, 16]));
    assert_eq!((inner[0].thickness_mm, inner[0].max_hp), (120, 600));

    let portals: Vec<_> = it
        .portals
        .iter()
        .map(|p| {
            let ends = p.sides.map(|side| it.side_name(side));
            (p.id.as_str(), ends, p.width_q, p.state)
        })
        .collect();
    assert_eq!(
        portals,
        [
            ("bedroom_door", ["hall", "bedroom"], 4, PortalState::Open),
            ("front_door", ["exterior", "hall"], 4, PortalState::Closed),
            (
                "hall_south_window",
                ["exterior", "hall"],
                4,
                PortalState::Open
            ),
        ]
    );
}

#[test]
fn every_blueprint_of_the_repository_is_sound_for_all_it_takes() {
    let (blueprints, instances) = suite::check_all(&blueprints()).expect("nothing wrong");
    assert!(blueprints >= 1);
    // Four parameters with bounds, two of whose default is their least: 3 * 3 * 3 * 2.
    assert!(instances >= 54, "{instances}");
}

#[test]
fn a_sealed_room_and_a_narrow_door_are_found_the_same_each_time() {
    let first = compile(WRONG, &[]);
    let said: Vec<_> = first.findings.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            "bim::tile_grid: portal/front_door: 2 Q wide (500 mm): a door, archway or window \
             takes whole tiles, a multiple of 4 Q (1000 mm)",
            "bim::navigation_clearance: portal/front_door: 500 mm wide and 2100 mm high: one needs \
             800 by 2000",
            "bim::reachability: cell/cellar: no door leads there from outside",
        ]
    );
    assert_eq!(compile(WRONG, &[]).findings, first.findings);
    let drawn = plan::draw(first.building.as_ref(), &first.findings);
    assert!(drawn.contains("no door leads there from outside"));
    assert!(first.sound().is_err());
    let suite = suite::check(&library(), WRONG).expect("a blueprint");
    assert_eq!(suite.len(), 3);
}

#[test]
fn the_dag_guard_finds_a_ring_and_a_name_there_is_not() {
    let ring = found(
        "total_width_q = \"hall_width_q + bedroom_width_q\"",
        "total_width_q = \"hall_area_m2_x16 + needs\"\nneeds = \"total_width_q\"",
    );
    assert!(ring.iter().all(|(guard, _)| *guard == Guard::DagIntegrity));
    assert!(!ring.is_empty());
    let lost = found("B = \"hall_width_q\"", "B = \"hal_width_q\"");
    assert_eq!(lost[0].0, Guard::DagIntegrity);
}

#[test]
fn the_quantization_guard_finds_a_height_between_two_steps() {
    let it = found("default = 3000, step = 500", "default = 3100");
    assert!(!it.is_empty());
    assert!(
        it.iter()
            .all(|(guard, _)| *guard == Guard::QuantizationContract)
    );
}

#[test]
fn the_airtightness_guard_finds_an_archway_to_the_weather() {
    let arch = found(
        "kind = \"door\"\nlevel = 0\nbetween = [\"exterior\", \"hall\"]",
        "kind = \"archway\"\nlevel = 0\nbetween = [\"exterior\", \"hall\"]",
    );
    // It still has a leaf, which is wrong first.
    assert_eq!(arch, one(Guard::ClashAndSupport, "portal/front_door"));
    let bare = COTTAGE
        .replacen("kind = \"door\"", "kind = \"archway\"", 1)
        .replacen(
            "default_state = \"closed\"\nmaterial = \"oak_heavy\"",
            "default_state = \"open\"",
            1,
        );
    let findings = compile(&bare, &[]).findings;
    let found: Vec<_> = findings
        .into_iter()
        .map(|it| (it.guard, it.place))
        .collect();
    assert_eq!(found, one(Guard::CellAirtightness, "portal/front_door"));
}

#[test]
fn the_clearance_guard_finds_a_low_door_and_a_door_in_a_corner() {
    let low = found("head_mm = 2100", "head_mm = 1900");
    assert_eq!(low, one(Guard::NavigationClearance, "portal/front_door"));
    // A metre at the corner keeps 875 mm of the wall that meets it; 750 mm does not.
    assert_eq!(found("offset_q = 4", "offset_q = 0"), []);
    let corner = found(
        "offset_q = 4\nwidth_q = \"door_width_q\"",
        "offset_q = 0\nwidth_q = 3",
    );
    assert_eq!(
        corner,
        [
            (Guard::TileGrid, "portal/front_door".to_string()),
            (Guard::NavigationClearance, "portal/front_door".to_string()),
        ]
    );
}

#[test]
fn the_reachability_guard_finds_a_room_behind_a_window() {
    let it = found(
        "id = \"bedroom_door\"\nkind = \"door\"",
        "id = \"bedroom_door\"\nkind = \"window\"",
    );
    assert_eq!(it, one(Guard::Reachability, "cell/bedroom"));
}

#[test]
fn the_support_guard_finds_a_long_roof_and_two_portals_in_one_place() {
    let long = found("max_clear_span_q = 24", "max_clear_span_q = 15");
    // Both rooms are 16 Q wide and 16 Q deep, so both covers fail the shorter span.
    let both = vec![
        (Guard::ClashAndSupport, "cell/bedroom".to_string()),
        (Guard::ClashAndSupport, "cell/hall".to_string()),
    ];
    assert_eq!(long, both);
    let clash = found("offset_q = 12", "offset_q = 4");
    assert_eq!(clash, one(Guard::ClashAndSupport, "portal/front_door"));
}

#[test]
fn the_projection_guard_finds_an_assembly_the_client_cannot_draw() {
    let it = COTTAGE.replace("timber_roof", "slate_roof");
    let findings = compile(&it, &[]).findings;
    assert!(!findings.is_empty());
    assert!(
        findings
            .iter()
            .all(|it| it.guard == Guard::ProjectionParity)
    );
}

#[test]
fn a_parameter_out_of_its_bounds_is_no_building() {
    let compiled = compile(COTTAGE, &[("hall_width_q", 40)]);
    assert!(compiled.building.is_none());
    assert!(!compiled.findings.is_empty());
    assert!(
        !compile(COTTAGE, &[("no_such_thing", 1)])
            .findings
            .is_empty()
    );
}

#[test]
fn a_building_comes_back_from_its_bytes() {
    let it = cottage();
    let bytes = encode(&it);
    assert_eq!(decode(&bytes), Ok(it.clone()));
    assert_eq!(encode(&it), bytes);
    let other = compile(COTTAGE, &[("hall_width_q", 24)])
        .sound()
        .expect("sound");
    assert_ne!(hash(&bytes), hash(&encode(&other)));
}

#[test]
fn bytes_that_are_no_building_are_refused() {
    let bytes = encode(&cottage());
    for cut in 0..bytes.len() {
        assert!(decode(&bytes[..cut]).is_err(), "cut at {cut}");
    }
    for at in 0..bytes.len() {
        let mut bent = bytes.clone();
        bent[at] ^= 1;
        assert!(decode(&bent).is_err(), "bent at {at}");
    }
    assert_eq!(decode(b"DSSBIM"), Err(SnapshotError::Format));

    // Whole, but it says what is not there: the content is read with as much care as the hash.
    let mut wrong = cottage();
    wrong.portals[0].wall = 99;
    assert!(matches!(
        decode(&encode(&wrong)),
        Err(SnapshotError::Content(_))
    ));
}

#[test]
fn another_seed_gives_other_keys_and_the_same_shape() {
    let source = Blueprint::parse(COTTAGE).expect("a blueprint");
    let compiled = library().compile(&source, &BTreeMap::new(), 7);
    let it = compiled
        .expect("its profile is there")
        .sound()
        .expect("sound");
    let first = cottage();
    assert_ne!(it.cells[0].key, first.cells[0].key);
    assert_eq!(it.cells[0].max_q, first.cells[0].max_q);
    let mut keys: Vec<_> = it.cells.iter().map(|c| c.key).collect();
    keys.extend(it.walls.iter().map(|w| w.key));
    keys.extend(it.portals.iter().map(|p| p.key));
    let all = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), all);
}

const TWO_STOREY: &str = include_str!("fixtures/two_storey_house_v2.toml");

#[test]
fn two_storey_blueprint_passes_all_guards_roundtrips_v2_and_draws_side_by_side() {
    let findings = suite::check(&library(), TWO_STOREY).expect("valid v2 blueprint");
    assert!(findings.is_empty(), "unexpected findings: {findings:?}");

    let compiled = compile(TWO_STOREY, &[]);
    let building = compiled.sound().expect("sound two-storey building");
    assert_eq!(building.cells.len(), 2);
    assert_eq!(building.stairs.len(), 1);
    assert_eq!(building.stairs[0].id, "main_stair");

    let bytes = encode(&building);
    assert_eq!(decode(&bytes), Ok(building.clone()));

    let svg = plan::draw(Some(&building), &[]);
    assert!(svg.contains("Level 0"));
    assert!(svg.contains("Level 1"));
    assert!(svg.contains("▲ main_stair"));
    assert!(svg.contains("▼ main_stair"));
}

#[test]
fn upper_storey_without_stair_fails_reachability_guard() {
    let no_stair = TWO_STOREY.split("[[stairs]]").next().expect("head");
    let compiled = compile(no_stair, &[]);
    assert!(
        compiled
            .findings
            .iter()
            .any(|f| f.guard == Guard::Reachability && f.place == "cell/upper_hall"),
        "expected reachability finding on upper_hall: {:?}",
        compiled.findings
    );
}

#[test]
fn unsupported_upper_load_bearing_wall_fails_support_guard() {
    // Shift upper storey out beyond ground-floor load-bearing walls on X.
    let shifted = TWO_STOREY
        .replace("B = \"hall_width_q\"", "B = \"hall_width_q\"\nC = 24")
        .replace(
            "id = \"upper_hall\"\nlevel = 1\nx = [\"A\", \"B\"]",
            "id = \"upper_hall\"\nlevel = 1\nx = [\"A\", \"C\"]",
        );
    let compiled = compile(&shifted, &[]);
    assert!(
        compiled
            .findings
            .iter()
            .any(|f| f.guard == Guard::ClashAndSupport && f.place.starts_with("wall/1/")),
        "expected vertical support finding on storey 1 load-bearing wall: {:?}",
        compiled.findings
    );
}

const DOOR_ONE_AND_HALF_TILES: &str = include_str!("fixtures/door_one_and_half_tiles.toml");
const DOOR_OFF_TILE_START: &str = include_str!("fixtures/door_off_tile_start.toml");

#[test]
fn the_tile_grid_guard_refuses_half_tile_and_off_tile_openings() {
    let half = compile(DOOR_ONE_AND_HALF_TILES, &[]);
    let half_findings: Vec<_> = half
        .findings
        .iter()
        .filter(|f| f.guard == Guard::TileGrid)
        .collect();
    assert_eq!(half_findings.len(), 1, "{:?}", half.findings);
    assert_eq!(half_findings[0].place, "portal/front_door");
    assert!(
        half_findings[0].why.contains("6 Q wide")
            && half_findings[0].why.contains("multiple of 4 Q"),
        "{}",
        half_findings[0]
    );

    let off = compile(DOOR_OFF_TILE_START, &[]);
    let off_findings: Vec<_> = off
        .findings
        .iter()
        .filter(|f| f.guard == Guard::TileGrid)
        .collect();
    assert_eq!(off_findings.len(), 1, "{:?}", off.findings);
    assert_eq!(off_findings[0].place, "portal/front_door");
    assert!(
        off_findings[0].why.contains("starts at 3 Q")
            && off_findings[0].why.contains("multiple of 4 Q"),
        "{}",
        off_findings[0]
    );

    let off_param = compile(COTTAGE, &[("door_width_q", 6)]);
    assert!(off_param.building.is_none());
    assert!(
        off_param.findings.iter().any(|f| {
            f.guard == Guard::DagIntegrity
                && f.place == "params/door_width_q"
                && f.why.contains("multiple of 4")
        }),
        "{:?}",
        off_param.findings
    );
}

#[test]
fn every_blueprint_projects_statics_doors_and_a_room_graph_deterministically() {
    let dir = blueprints().join("buildings");
    let mut found = 0;
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("blueprints/buildings")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    paths.sort();
    for path in paths {
        let text = std::fs::read_to_string(&path).expect("blueprint text");
        let source = Blueprint::parse(&text).expect("a blueprint");
        let compiled = library()
            .compile(&source, &BTreeMap::new(), 0)
            .expect("a compilation");
        let building = compiled.sound().expect("a sound blueprint");
        let map = dss_bim_compiler::map::project(&building, &library().projection)
            .expect("a map projection");
        assert_eq!(
            dss_bim_compiler::map::decode(&dss_bim_compiler::map::encode(&map)),
            Ok(map.clone()),
            "{} map snapshot",
            building.id
        );
        assert!(!map.statics.is_empty(), "{}", building.id);
        assert_eq!(map.rooms.len(), building.cells.len(), "{}", building.id);
        assert!(
            map.statics
                .iter()
                .all(|piece| map.bounds.contains(piece.at)),
            "{}",
            building.id
        );
        assert!(
            map.doors.iter().all(|door| map.bounds.contains(door.at)),
            "{}",
            building.id
        );
        // Each door portal produces one leaf per whole tile of its opening.
        for portal in building
            .portals
            .iter()
            .filter(|p| p.kind == dss_bim_compiler::PortalKind::Door)
        {
            let leaves = map.doors.iter().filter(|d| d.portal == portal.id).count();
            assert_eq!(
                leaves,
                usize::from(portal.width_q) / 4,
                "{} {}",
                building.id,
                portal.id
            );
        }
        // The room graph reaches every playable room from outside, as the compile guard says.
        let mut reached = vec![false; map.rooms.len()];
        let mut open: Vec<Option<u16>> = vec![None];
        while let Some(here) = open.pop() {
            for link in &map.links {
                if matches!(
                    link.kind,
                    dss_bim_compiler::RoomLinkKind::Portal {
                        kind: dss_bim_compiler::PortalKind::Window,
                        ..
                    }
                ) {
                    continue;
                }
                let [a, b] = link.sides;
                for (from, to) in [(a, b), (b, a)] {
                    if from == here
                        && let Some(nth) = to
                        && let Some(seen) = reached.get_mut(usize::from(nth))
                        && !*seen
                    {
                        *seen = true;
                        open.push(Some(nth));
                    }
                }
            }
        }
        for (room, seen) in map.rooms.iter().zip(reached) {
            assert!(!room.playable || seen, "{} {}", building.id, room.cell);
        }
        // Another compilation of the same blueprint gives the same map.
        let again = library()
            .compile(&source, &BTreeMap::new(), 0)
            .expect("a compilation")
            .sound()
            .expect("sound");
        assert_eq!(
            map,
            dss_bim_compiler::map::project(&again, &library().projection).expect("map")
        );
        // Every sound instance at the edges and samples of its parameters also projects.
        for params in dss_bim_compiler::suite::envelope(&source) {
            let compiled = library()
                .compile(&source, &params, 0)
                .expect("a compilation");
            if let Some(building) = compiled.building
                && compiled.findings.is_empty()
            {
                dss_bim_compiler::map::project(&building, &library().projection)
                    .unwrap_or_else(|err| panic!("{} with {params:?}: {err}", building.id));
            }
        }
        found += 1;
    }
    assert_eq!(found, 5);
}

#[test]
fn a_projected_map_comes_back_from_its_bytes() {
    let building = cottage();
    let library = library();
    let map = dss_bim_compiler::map::project(&building, &library.projection).expect("map");
    let bytes = dss_bim_compiler::map::encode(&map);
    assert_eq!(dss_bim_compiler::map::decode(&bytes), Ok(map.clone()));
    let hash = dss_bim_compiler::map::hash(&bytes).expect("hash");
    assert_eq!(hash.len(), 32);
    let mut bent = bytes.clone();
    bent[5] ^= 1;
    assert!(dss_bim_compiler::map::decode(&bent).is_err());
    assert!(dss_bim_compiler::map::decode(&bytes[..bytes.len() - 1]).is_err());
    assert!(dss_bim_compiler::map::encode(&map).len() == bytes.len());
}
