//! Unit tests for `uo-db`.
//!
//! Most tests use an in-memory database. The ones that need WAL or durability create a unique
//! directory directly under `std::env::temp_dir()` and remove it when they finish. Nothing is
//! ever written inside the repository.

#![allow(clippy::expect_used)]

mod accounts;
mod branch;
mod history;
mod oplog;
mod retention;
mod schema;
mod world;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};
use uo_ecsr::{
    Amount, Body, Creature, DamageRange, Dead, EquipSlot, Facing, Hue, LiftOrigin, Name,
    PlayerCharacter, Position, PrefabSnapshot, RelationKind, RelationTarget,
    SNAPSHOT_FORMAT_VERSION, SerialCursors, SkillValue, Skills, SnapshotComponent, SnapshotEntity,
    SnapshotRelation, Stats, Temper, Vitals, WarMode, Weight, WorldSnapshot,
};
use uo_types::{Direction, Facet, Layer, Notoriety, Point3D, Serial, SkillLock};

use crate::WorldDb;
use crate::error::DbError;

const ALDRIC: u32 = 0x0000_0001;
const GRISHNAK: u32 = 0x0000_0002;
const BRENNA: u32 = 0x0000_0003;
const BACKPACK: u32 = 0x4000_0001;
const POUCH: u32 = 0x4000_0002;
const GOLD: u32 = 0x4000_0003;
const LONGSWORD: u32 = 0x4000_0004;
const DAGGER: u32 = 0x4000_0005;
const SHIELD: u32 = 0x4000_0006;
const LOOT: u32 = 0x4000_0007;

/// A private directory directly under `std::env::temp_dir()`, removed when dropped.
struct TempDir {
    path: PathBuf,
    alive: bool,
}

impl TempDir {
    /// Creates a directory whose name cannot collide with another test's or process's.
    fn new(tag: &str) -> Result<Self, DbError> {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let name = format!(
            "uo-db-{tag}-{}-{}-{nanos}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path)?;
        Ok(Self { path, alive: true })
    }

    /// Path of the database file inside the directory.
    fn db_path(&self) -> PathBuf {
        self.path.join("world.db")
    }

    /// Path of the directory itself.
    fn path(&self) -> &Path {
        &self.path
    }

    /// Removes the directory and everything inside it.
    fn cleanup(&mut self) -> Result<(), DbError> {
        if self.alive {
            std::fs::remove_dir_all(&self.path)?;
            self.alive = false;
        }
        Ok(())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if self.alive {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// Runs SQL directly on the connection behind `db`, to plant rows that no public API produces.
fn raw(db: &WorldDb, sql: &str) {
    db.conn
        .execute_batch(sql)
        .expect("raw SQL on the test database succeeds");
}

/// Number of rows in `table`.
fn count(conn: &Connection, table: &str) -> rusqlite::Result<i64> {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
}

/// Whether the database has a table called `name`.
fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    )
}

/// Names of every table in the database, sorted.
fn table_names(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt =
        conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    rows.collect()
}

/// Text value of a PRAGMA on the connection behind `db`.
fn pragma_text(db: &WorldDb, name: &str) -> Result<String, DbError> {
    db.conn
        .pragma_query_value(None, name, |row| row.get(0))
        .map_err(DbError::from)
}

/// Integer value of a PRAGMA on the connection behind `db`.
fn pragma_int(db: &WorldDb, name: &str) -> Result<i64, DbError> {
    db.conn
        .pragma_query_value(None, name, |row| row.get(0))
        .map_err(DbError::from)
}

/// An in-memory database with `rich_snapshot()` already saved.
fn saved() -> Result<WorldDb, DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_world(&rich_snapshot())?;
    Ok(db)
}

/// An empty but valid snapshot.
fn empty_snapshot() -> WorldSnapshot {
    WorldSnapshot {
        format_version: SNAPSHOT_FORMAT_VERSION,
        prefabs: Vec::new(),
        factions: Vec::new(),
        entities: Vec::new(),
        relations: Vec::new(),
        cursors: SerialCursors {
            next_mobile: 0x0000_0001,
            next_item: 0x4000_0000,
            next_social: 0x8000_0000,
        },
    }
}

/// A snapshot that exercises every table, every component type and every relation target.
///
/// Lists are deliberately not in canonical order: tests compare against `canonicalize`d copies.
fn rich_snapshot() -> WorldSnapshot {
    WorldSnapshot {
        format_version: SNAPSHOT_FORMAT_VERSION,
        prefabs: vec![
            prefab("IronLongsword", vec![body(0x0F61), hue(0x0000), weight(7)]),
            prefab(
                "Human",
                vec![
                    body(0x0190),
                    hue(0x03EA),
                    stats(60, 50, 40),
                    vitals(100, 100, 100, 100, 100, 100),
                ],
            ),
            prefab(
                "Orc",
                vec![
                    body(0x0011),
                    hue(0x0000),
                    stats(90, 70, 20),
                    war_mode(true, Notoriety::Enemy),
                ],
            ),
            prefab(
                "KitchenSink",
                vec![
                    body(0x0E75),
                    SnapshotComponent::Creature(Creature {
                        home: Point3D::new(u16::MAX, 0, -128),
                        range: u8::MAX,
                        temper: Temper::Timid,
                        damage: Some(DamageRange {
                            min: 0,
                            max: u16::MAX,
                        }),
                    }),
                    SnapshotComponent::Dead(Dead {
                        body: 0x0191,
                        hue: u16::MAX,
                    }),
                    equip_slot(Layer::Backpack),
                    facing(Direction::Down, false),
                    hue(0x0001),
                    lift(LiftOrigin::Equipped {
                        mobile: Serial::new(BRENNA),
                        layer: Layer::Cloak,
                    }),
                    name("Kitchen Sink"),
                    SnapshotComponent::PlayerCharacter(PlayerCharacter {
                        account: u64::MAX,
                        slot: 255,
                        online: true,
                    }),
                    position(1, 2, -3),
                    skills(&[(57, u16::MAX, SkillLock::Locked)]),
                    stats(1, 2, 3),
                    vitals(1, 2, 3, 4, 5, 6),
                    war_mode(false, Notoriety::Invulnerable),
                    weight(65535),
                ],
            ),
        ],
        factions: vec!["OrderOfSilver".to_string(), "ArcaneGuild".to_string()],
        entities: vec![
            entity(
                ALDRIC,
                true,
                false,
                Some("Human"),
                vec![
                    name("Aldric"),
                    position(1495, 1629, 10),
                    facing(Direction::East, true),
                    body(0x0190),
                    hue(0x03EA),
                    stats(60, 50, 40),
                    vitals(90, 100, 80, 100, 50, 100),
                    war_mode(true, Notoriety::Murderer),
                    SnapshotComponent::PlayerCharacter(PlayerCharacter {
                        account: 1,
                        slot: 0,
                        online: false,
                    }),
                    skills(&[
                        (1, 500, SkillLock::Up),
                        (25, 300, SkillLock::Locked),
                        (40, 0, SkillLock::Down),
                    ]),
                ],
            ),
            entity(
                GRISHNAK,
                true,
                false,
                Some("Orc"),
                vec![
                    name("Grishnak"),
                    position(1500, 1629, 10),
                    facing(Direction::North, false),
                    body(0x0011),
                    hue(0x0000),
                    stats(90, 70, 20),
                    vitals(120, 120, 100, 100, 30, 60),
                    war_mode(false, Notoriety::Innocent),
                    SnapshotComponent::Creature(Creature {
                        home: Point3D::new(1498, 1627, 10),
                        range: 6,
                        temper: Temper::Calm,
                        damage: None,
                    }),
                ],
            ),
            entity(
                BRENNA,
                true,
                false,
                None,
                vec![
                    name("Brenna"),
                    position(1496, 1630, 0),
                    facing(Direction::Up, false),
                    body(0x0191),
                    war_mode(false, Notoriety::Ally),
                ],
            ),
            entity(
                BACKPACK,
                false,
                true,
                None,
                vec![body(0x0E75), hue(0x0000), name("Backpack"), weight(3)],
            ),
            entity(
                POUCH,
                false,
                true,
                None,
                vec![body(0x0E79), name("Pouch"), weight(1)],
            ),
            entity(
                GOLD,
                false,
                true,
                None,
                vec![
                    SnapshotComponent::Amount(Amount(50)),
                    body(0x0EED),
                    name("Gold"),
                ],
            ),
            entity(
                LONGSWORD,
                false,
                true,
                Some("IronLongsword"),
                vec![
                    body(0x0F61),
                    equip_slot(Layer::OneHanded),
                    name("Runic Longsword"),
                    weight(7),
                ],
            ),
            entity(
                DAGGER,
                false,
                true,
                None,
                vec![
                    body(0x0F51),
                    lift(LiftOrigin::Container {
                        container: Serial::new(POUCH),
                    }),
                    name("Dagger"),
                ],
            ),
            entity(
                SHIELD,
                false,
                true,
                None,
                vec![
                    body(0x1B76),
                    equip_slot(Layer::TwoHanded),
                    lift(LiftOrigin::Equipped {
                        mobile: Serial::new(GRISHNAK),
                        layer: Layer::TwoHanded,
                    }),
                    name("Shield"),
                ],
            ),
            entity(
                LOOT,
                false,
                true,
                None,
                vec![
                    body(0x0E76),
                    lift(LiftOrigin::Ground {
                        pos: Point3D::new(1480, 1600, -5),
                    }),
                    name("Loot"),
                ],
            ),
        ],
        relations: vec![
            relation(POUCH, RelationKind::ContainedIn, entity_target(BACKPACK)),
            relation(
                ALDRIC,
                RelationKind::MemberOf,
                faction_target("OrderOfSilver"),
            ),
            relation(
                ALDRIC,
                RelationKind::InFacet,
                RelationTarget::Facet(Facet::Felucca),
            ),
            relation(LONGSWORD, RelationKind::EquippedBy, entity_target(ALDRIC)),
            relation(GOLD, RelationKind::ContainedIn, entity_target(POUCH)),
            relation(ALDRIC, RelationKind::HostileTo, entity_target(GRISHNAK)),
            relation(
                GRISHNAK,
                RelationKind::InFacet,
                RelationTarget::Facet(Facet::Felucca),
            ),
            relation(DAGGER, RelationKind::HeldBy, entity_target(ALDRIC)),
            relation(GRISHNAK, RelationKind::HostileTo, entity_target(ALDRIC)),
            relation(
                ALDRIC,
                RelationKind::MemberOf,
                faction_target("ArcaneGuild"),
            ),
            relation(SHIELD, RelationKind::HeldBy, entity_target(GRISHNAK)),
            relation(GRISHNAK, RelationKind::AlliedWith, entity_target(BRENNA)),
            relation(
                LOOT,
                RelationKind::InFacet,
                RelationTarget::Facet(Facet::TerMur),
            ),
            relation(ALDRIC, RelationKind::Targeting, entity_target(GRISHNAK)),
            relation(LOOT, RelationKind::HeldBy, entity_target(BRENNA)),
            relation(BRENNA, RelationKind::AlliedWith, entity_target(GRISHNAK)),
            relation(
                BRENNA,
                RelationKind::InFacet,
                RelationTarget::Facet(Facet::Felucca),
            ),
        ],
        cursors: SerialCursors {
            next_mobile: 7,
            next_item: 0x4000_0021,
            next_social: 0x8000_0000,
        },
    }
}

/// Puts `snapshot` into the canonical order that [`WorldDb::load_world`] returns.
fn canonicalize(mut snapshot: WorldSnapshot) -> WorldSnapshot {
    snapshot.prefabs.sort_by(|a, b| a.name.cmp(&b.name));
    for prefab in &mut snapshot.prefabs {
        prefab.components.sort_by_key(SnapshotComponent::type_name);
    }
    snapshot.factions.sort();
    snapshot.entities.sort_by_key(|entity| entity.serial);
    for entity in &mut snapshot.entities {
        entity.components.sort_by_key(SnapshotComponent::type_name);
    }
    snapshot
        .relations
        .sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
    snapshot
}

/// Reverses every list in `snapshot`, producing a valid but thoroughly unsorted snapshot.
fn shuffle(mut snapshot: WorldSnapshot) -> WorldSnapshot {
    snapshot.prefabs.reverse();
    for prefab in &mut snapshot.prefabs {
        prefab.components.reverse();
    }
    snapshot.factions.reverse();
    snapshot.entities.reverse();
    for entity in &mut snapshot.entities {
        entity.components.reverse();
    }
    snapshot.relations.reverse();
    snapshot
}

fn prefab(name_text: &str, components: Vec<SnapshotComponent>) -> PrefabSnapshot {
    PrefabSnapshot {
        name: name_text.to_string(),
        components,
    }
}

fn entity(
    serial: u32,
    mobile: bool,
    item: bool,
    prefab: Option<&str>,
    components: Vec<SnapshotComponent>,
) -> SnapshotEntity {
    SnapshotEntity {
        serial: Serial::new(serial),
        mobile,
        item,
        prefab: prefab.map(str::to_string),
        components,
    }
}

fn relation(subject: u32, kind: RelationKind, target: RelationTarget) -> SnapshotRelation {
    SnapshotRelation {
        subject: Serial::new(subject),
        kind,
        target,
        data: None,
    }
}

fn entity_target(serial: u32) -> RelationTarget {
    RelationTarget::Entity(Serial::new(serial))
}

fn faction_target(name_text: &str) -> RelationTarget {
    RelationTarget::Faction(name_text.to_string())
}

fn name(text: &str) -> SnapshotComponent {
    SnapshotComponent::Name(Name(text.to_string()))
}

fn position(x: u16, y: u16, z: i8) -> SnapshotComponent {
    SnapshotComponent::Position(Position(Point3D::new(x, y, z)))
}

fn facing(direction: Direction, running: bool) -> SnapshotComponent {
    SnapshotComponent::Facing(Facing { direction, running })
}

fn body(graphic: u16) -> SnapshotComponent {
    SnapshotComponent::Body(Body(graphic))
}

fn hue(value: u16) -> SnapshotComponent {
    SnapshotComponent::Hue(Hue(value))
}

fn equip_slot(layer: Layer) -> SnapshotComponent {
    SnapshotComponent::EquipSlot(EquipSlot(layer))
}

fn lift(origin: LiftOrigin) -> SnapshotComponent {
    SnapshotComponent::LiftOrigin(origin)
}

fn weight(value: u16) -> SnapshotComponent {
    SnapshotComponent::Weight(Weight(value))
}

/// Skills with the given `(catalog id, base, lock)` entries; every other skill at `0.0`, `Up`.
fn skills(entries: &[(u16, u16, SkillLock)]) -> SnapshotComponent {
    let mut skills = Skills::default();
    for &(skill, base, lock) in entries {
        skills.set(skill, SkillValue::new(base, lock));
    }
    SnapshotComponent::Skills(Box::new(skills))
}

fn stats(str_val: u16, dex_val: u16, int_val: u16) -> SnapshotComponent {
    SnapshotComponent::Stats(Stats {
        str_val,
        dex_val,
        int_val,
    })
}

fn vitals(
    hits: u16,
    hits_max: u16,
    stam: u16,
    stam_max: u16,
    mana: u16,
    mana_max: u16,
) -> SnapshotComponent {
    SnapshotComponent::Vitals(Vitals {
        hits,
        hits_max,
        stam,
        stam_max,
        mana,
        mana_max,
    })
}

fn war_mode(active: bool, notoriety: Notoriety) -> SnapshotComponent {
    SnapshotComponent::WarMode(WarMode { active, notoriety })
}

/// Overwrites the stored JSON of one component, simulating a corrupted or foreign row.
fn plant_component_json(db: &WorldDb, serial: u32, type_name: &str, json: &str) {
    db.conn
        .execute(
            "UPDATE components SET data_json = ?1 WHERE serial = ?2 AND component_type = ?3",
            params![json, serial, type_name],
        )
        .expect("planting a component row succeeds");
    let changed = db.conn.changes();
    assert_eq!(changed, 1, "no component row matched {type_name}");
}

/// Overwrites one stored relation, simulating a corrupted or foreign row.
fn plant_relation(db: &WorldDb, column: &str, value: &str) {
    db.conn
        .execute(
            &format!(
                "UPDATE relations SET {column} = ?1 WHERE subject_serial = ?2 AND relation = ?3"
            ),
            params![value, POUCH, RelationKind::ContainedIn.as_str()],
        )
        .expect("planting a relation row succeeds");
    let changed = db.conn.changes();
    assert_eq!(changed, 1, "no relation row matched");
}

#[test]
fn every_temper_is_stored_by_name_and_read_back() {
    for temper in [
        Temper::Calm,
        Temper::Timid,
        Temper::Aggressive,
        Temper::Guard,
    ] {
        let stored = crate::mapping::temper_json(temper);
        assert_eq!(stored.is_none(), temper == Temper::Calm, "calm is left out");
        assert_eq!(
            crate::mapping::temper_from_json(stored.as_deref(), "test").ok(),
            Some(temper)
        );
    }
}

#[test]
fn place_documents_bind_to_cycles_with_high_bit_hashes() -> Result<(), Box<dyn std::error::Error>> {
    let db = WorldDb::open_in_memory()?;
    let hash = u64::MAX - 7;
    let src = "[document]\nformat = 1\nkind = \"floor\"\nid = \"crystal_cavern\"\n";
    db.save_place_document(hash, "floor", "crystal_cavern", src)?;
    // Re-inserting with the same hash is ignored (immutable per meaning hash).
    db.save_place_document(hash, "floor", "crystal_cavern", "different")?;
    assert_eq!(
        db.load_place_document(hash)?,
        Some((
            "floor".to_owned(),
            "crystal_cavern".to_owned(),
            src.to_owned()
        ))
    );
    db.bind_cycle_place(3, 1, hash)?;
    assert_eq!(
        db.load_cycle_place(3, 0, 1)?,
        Some((hash, "crystal_cavern".to_owned(), src.to_owned()))
    );
    assert_eq!(db.load_cycle_place(4, 0, 1)?, None);
    Ok(())
}
