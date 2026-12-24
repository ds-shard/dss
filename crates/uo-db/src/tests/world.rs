//! Tests for saving and loading the world snapshot.

use uo_ecsr::{
    LiftOrigin, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION, SkillValue, Skills,
    SnapshotComponent, WorldSnapshot,
};
use uo_types::{Layer, Point3D, Serial, SkillLock};

use super::{
    ALDRIC, BACKPACK, DAGGER, GOLD, GRISHNAK, LONGSWORD, LOOT, POUCH, TempDir, body, canonicalize,
    count, empty_snapshot, entity, entity_target, equip_slot, lift, name, plant_component_json,
    plant_relation, raw, relation, rich_snapshot, saved, shuffle, weight,
};
use crate::{DbError, WorldDb};

/// Row counts of the six world tables.
const WORLD_TABLES: [&str; 6] = [
    "world_meta",
    "entities",
    "components",
    "relations",
    "prefabs",
    "factions",
];

fn world_counts(db: &WorldDb) -> Result<Vec<i64>, DbError> {
    let mut counts = Vec::new();
    for table in WORLD_TABLES {
        counts.push(count(&db.conn, table)?);
    }
    Ok(counts)
}

/// The row counts that storing `snapshot` must produce.
fn snapshot_counts(snapshot: &WorldSnapshot) -> Vec<i64> {
    vec![
        1,
        snapshot.entities.len() as i64,
        snapshot
            .entities
            .iter()
            .map(|entity| entity.components.len())
            .sum::<usize>() as i64,
        snapshot.relations.len() as i64,
        snapshot.prefabs.len() as i64,
        snapshot.factions.len() as i64,
    ]
}

fn empty_counts() -> Vec<i64> {
    vec![1, 0, 0, 0, 0, 0]
}

#[test]
fn rich_snapshot_round_trips_exactly() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let expected = canonicalize(rich_snapshot());
    db.save_world(&expected)?;
    let loaded = db.load_world()?.expect("a saved world loads back");

    assert_eq!(loaded, expected);

    // Spell out the cases the round trip has to preserve.
    assert_eq!(loaded.format_version, SNAPSHOT_FORMAT_VERSION);
    assert_eq!(
        loaded.cursors,
        uo_ecsr::SerialCursors {
            next_mobile: 7,
            next_item: 0x4000_0021,
            next_social: 0x8000_0000,
        }
    );
    assert_eq!(loaded.entities.iter().filter(|e| e.mobile).count(), 3);
    assert_eq!(loaded.entities.iter().filter(|e| e.item).count(), 7);

    let has_relation = |subject: u32, kind: RelationKind, target: RelationTarget| {
        loaded
            .relations
            .iter()
            .any(|r| r.subject == Serial::new(subject) && r.kind == kind && r.target == target)
    };

    // An item two containers deep.
    assert!(has_relation(
        POUCH,
        RelationKind::ContainedIn,
        entity_target(BACKPACK)
    ));
    assert!(has_relation(
        GOLD,
        RelationKind::ContainedIn,
        entity_target(POUCH)
    ));

    // An equipped item with its layer.
    assert!(has_relation(
        LONGSWORD,
        RelationKind::EquippedBy,
        entity_target(ALDRIC)
    ));
    let sword = loaded
        .entities
        .iter()
        .find(|e| e.serial.raw() == LONGSWORD)
        .expect("the longsword is in the snapshot");
    assert_eq!(
        sword.components,
        vec![
            body(0x0F61),
            equip_slot(Layer::OneHanded),
            name("Runic Longsword"),
            weight(7),
        ]
    );

    // Symmetric hostility is two directed relations.
    assert!(has_relation(
        ALDRIC,
        RelationKind::HostileTo,
        entity_target(GRISHNAK)
    ));
    assert!(has_relation(
        GRISHNAK,
        RelationKind::HostileTo,
        entity_target(ALDRIC)
    ));

    // A mobile in two factions.
    assert_eq!(
        loaded
            .relations
            .iter()
            .filter(|r| r.subject == Serial::new(ALDRIC) && r.kind == RelationKind::MemberOf)
            .count(),
        2
    );
    assert_eq!(loaded.factions, vec!["ArcaneGuild", "OrderOfSilver"]);

    // A held item with its lift origin.
    let dagger = loaded
        .entities
        .iter()
        .find(|e| e.serial.raw() == DAGGER)
        .expect("the dagger is in the snapshot");
    assert_eq!(
        dagger.components,
        vec![
            body(0x0F51),
            lift(LiftOrigin::Container {
                container: Serial::new(POUCH),
            }),
            name("Dagger"),
        ]
    );
    assert!(has_relation(
        DAGGER,
        RelationKind::HeldBy,
        entity_target(ALDRIC)
    ));

    // Prefabs with components.
    let human = loaded
        .prefabs
        .iter()
        .find(|p| p.name == "Human")
        .expect("the Human prefab is in the snapshot");
    assert_eq!(human.components.len(), 4);
    Ok(())
}

#[test]
fn saved_rows_follow_the_relational_layout() -> Result<(), DbError> {
    let db = saved()?;

    let stored_entity: (i64, bool, bool, Option<String>) = db.conn.query_row(
        "SELECT serial, is_mobile, is_item, prefab_name FROM entities WHERE serial = ?1",
        [ALDRIC],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    assert_eq!(stored_entity, (1, true, false, Some("Human".to_string())));

    let component: (i64, String, String) = db.conn.query_row(
        "SELECT serial, component_type, data_json FROM components \
         WHERE serial = ?1 AND component_type = 'Position'",
        [ALDRIC],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    assert_eq!(
        component,
        (
            1,
            "Position".to_string(),
            r#"{"x":1495,"y":1629,"z":10}"#.to_string()
        )
    );

    let skills: String = db.conn.query_row(
        "SELECT data_json FROM components WHERE serial = ?1 AND component_type = 'Skills'",
        [ALDRIC],
        |row| row.get(0),
    )?;
    assert_eq!(
        skills,
        concat!(
            r#"{"skills":[{"id":1,"base":500,"lock":"Up"},"#,
            r#"{"id":25,"base":300,"lock":"Locked"},{"id":40,"base":0,"lock":"Down"}]}"#
        ),
        "only skills that differ from 0.0 and Up are stored"
    );

    let creature: String = db.conn.query_row(
        "SELECT data_json FROM components WHERE serial = ?1 AND component_type = 'Creature'",
        [GRISHNAK],
        |row| row.get(0),
    )?;
    assert_eq!(creature, r#"{"home":{"x":1498,"y":1627,"z":10},"range":6}"#);

    let stored_relation: (i64, String, String, Option<String>) = db.conn.query_row(
        "SELECT subject_serial, relation, object_key, payload_json FROM relations \
         WHERE subject_serial = ?1 AND relation = 'ContainedIn'",
        [POUCH],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    assert_eq!(
        stored_relation,
        (
            i64::from(POUCH),
            "ContainedIn".to_string(),
            format!("serial:{}", Serial::new(BACKPACK)),
            None,
        )
    );

    let prefab: (String, String) = db.conn.query_row(
        "SELECT name, components_json FROM prefabs WHERE name = 'IronLongsword'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(
        prefab,
        (
            "IronLongsword".to_string(),
            r#"[{"type":"Body","data":{"body":3937}},{"type":"Hue","data":{"hue":0}},{"type":"Weight","data":{"weight":7}}]"#
                .to_string()
        )
    );

    let meta: (i64, i64, i64, i64, i64) = db.conn.query_row(
        "SELECT id, format_version, next_mobile, next_item, next_social FROM world_meta",
        [],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        },
    )?;
    assert_eq!(
        meta,
        (
            1,
            i64::from(SNAPSHOT_FORMAT_VERSION),
            7,
            i64::from(0x4000_0021),
            i64::from(0x8000_0000u32),
        )
    );
    Ok(())
}

#[test]
fn load_returns_none_until_a_world_is_saved() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    assert_eq!(db.load_world()?, None);

    // A saved empty world is a world, and must not be mistaken for "never saved".
    db.save_world(&empty_snapshot())?;
    assert_eq!(db.load_world()?, Some(empty_snapshot()));
    assert_eq!(world_counts(&db)?, empty_counts());
    Ok(())
}

#[test]
fn saving_twice_leaves_exactly_one_copy() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let snapshot = canonicalize(rich_snapshot());

    db.save_world(&snapshot)?;
    assert_eq!(world_counts(&db)?, snapshot_counts(&snapshot));
    db.save_world(&snapshot)?;
    assert_eq!(world_counts(&db)?, snapshot_counts(&snapshot));
    assert_eq!(db.load_world()?, Some(snapshot));

    // A smaller world replaces the larger one completely: nothing of it is left behind.
    db.save_world(&empty_snapshot())?;
    assert_eq!(world_counts(&db)?, empty_counts());
    assert_eq!(db.load_world()?, Some(empty_snapshot()));
    Ok(())
}

#[test]
fn load_returns_the_snapshot_in_canonical_order() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let unordered = shuffle(rich_snapshot());
    assert_ne!(unordered, canonicalize(unordered.clone()));

    db.save_world(&unordered)?;
    assert_eq!(db.load_world()?, Some(canonicalize(unordered)));
    Ok(())
}

#[test]
fn deleting_an_entity_cascades_to_its_components_and_relations() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_world(&canonicalize(rich_snapshot()))?;
    let before = db.load_world()?.expect("world is saved");
    let aldric = &before.entities[0];
    assert_eq!(aldric.serial, Serial::new(ALDRIC));

    raw(&db, "DELETE FROM entities WHERE serial = 1");

    let remaining_subjects: i64 = db.conn.query_row(
        "SELECT COUNT(*) FROM relations WHERE subject_serial = 1",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(
        remaining_subjects, 0,
        "relations cascade with their subject"
    );
    let remaining_components: i64 = db.conn.query_row(
        "SELECT COUNT(*) FROM components WHERE serial = 1",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(
        remaining_components, 0,
        "components cascade with their entity"
    );

    let after = db.load_world()?.expect("the world still loads");
    assert_eq!(after.entities.len(), before.entities.len() - 1);
    // Relations and components of every other entity are untouched.
    assert_eq!(
        after.relations.len(),
        before.relations.len()
            - before
                .relations
                .iter()
                .filter(|r| r.subject == Serial::new(ALDRIC))
                .count()
    );
    assert_eq!(
        count(&db.conn, "components")?,
        i64::try_from(
            before
                .entities
                .iter()
                .map(|e| e.components.len())
                .sum::<usize>()
                - aldric.components.len()
        )
        .expect("component count fits an i64")
    );
    Ok(())
}

#[test]
fn rejected_save_leaves_the_previous_world_untouched() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let good = canonicalize(rich_snapshot());
    db.save_world(&good)?;

    let mut rejects = |label: &str, bad: WorldSnapshot, fragment: &str| -> Result<(), DbError> {
        let err = db
            .save_world(&bad)
            .expect_err("a malformed snapshot must be rejected");
        let DbError::InvalidSnapshot(message) = &err else {
            panic!("{label}: expected InvalidSnapshot, got {err:?}");
        };
        assert!(
            message.contains(fragment),
            "{label}: {message:?} does not mention {fragment:?}"
        );
        assert_eq!(db.load_world()?, Some(good.clone()), "{label}");
        assert_eq!(world_counts(&db)?, snapshot_counts(&good), "{label}");
        Ok(())
    };

    let mut snapshot = good.clone();
    snapshot.entities.push(snapshot.entities[0].clone());
    rejects("duplicate entity", snapshot, "entity 0x00000001")?;

    let mut snapshot = good.clone();
    snapshot.entities[0].components.push(name("Twice"));
    rejects(
        "duplicate component",
        snapshot,
        "component Name of entity 0x00000001",
    )?;

    let mut snapshot = good.clone();
    snapshot.relations.push(snapshot.relations[0].clone());
    rejects(
        "duplicate relation",
        snapshot,
        "database rejected relation (",
    )?;

    let mut snapshot = good.clone();
    snapshot.factions.push("OrderOfSilver".to_string());
    rejects("duplicate faction", snapshot, "faction \"OrderOfSilver\"")?;

    let mut snapshot = good.clone();
    snapshot.prefabs.push(snapshot.prefabs[0].clone());
    rejects("duplicate prefab", snapshot, "prefab \"Human\"")?;

    let mut snapshot = good.clone();
    snapshot.prefabs[0].components.push(body(1));
    rejects(
        "prefab with a duplicate component type",
        snapshot,
        "prefab \"Human\": duplicate component type Body",
    )?;

    let mut snapshot = good.clone();
    snapshot.relations.push(relation(
        0x0000_000F,
        RelationKind::Targeting,
        entity_target(ALDRIC),
    ));
    rejects(
        "relation without a subject entity",
        snapshot,
        "relation (0x0000000F, Targeting, serial:0x00000001)",
    )?;
    Ok(())
}

#[test]
fn save_rejects_every_other_snapshot_format_version() -> Result<(), DbError> {
    for found in [0, 1, 3, u32::MAX] {
        let mut db = WorldDb::open_in_memory()?;
        let mut snapshot = rich_snapshot();
        snapshot.format_version = found;
        let err = db
            .save_world(&snapshot)
            .expect_err("another format version must be rejected");
        assert!(
            matches!(
                err,
                DbError::UnsupportedFormatVersion {
                    found: actual,
                    supported: SNAPSHOT_FORMAT_VERSION
                } if actual == found
            ),
            "got {err:?}"
        );
        assert_eq!(db.load_world()?, None, "nothing may be written");
    }
    Ok(())
}

#[test]
fn saved_world_survives_closing_and_reopening_the_file() -> Result<(), DbError> {
    let mut dir = TempDir::new("durability")?;
    let path = dir.db_path();
    let expected = canonicalize(rich_snapshot());
    {
        let mut db = WorldDb::open(&path)?;
        assert_eq!(db.load_world()?, None);
        db.save_world(&expected)?;
    }
    assert!(
        path.is_file(),
        "the database file exists once the handle is dropped"
    );

    // A fresh connection, opened only from what is on disk, reads the same world back.
    let db = WorldDb::open(&path)?;
    assert_eq!(db.load_world()?, Some(expected));

    dir.cleanup()?;
    assert!(!dir.path().exists());
    Ok(())
}

#[test]
fn malformed_component_json_is_rejected() -> Result<(), DbError> {
    let cases = [
        ("Position", ALDRIC, r#"{"x": 1, oops}"#, "malformed JSON"),
        ("Position", ALDRIC, r#"[1, 2, 3]"#, "expected an object"),
        (
            "Position",
            ALDRIC,
            r#"{"x": 1, "y": 2}"#,
            "missing field `z`",
        ),
        (
            "Position",
            ALDRIC,
            r#"{"x": 1, "y": 2, "z": 3, "w": 4}"#,
            "unknown field `w`",
        ),
        (
            "Position",
            ALDRIC,
            r#"{"x": 65536, "y": 2, "z": 3}"#,
            "invalid value",
        ),
        (
            "Position",
            ALDRIC,
            r#"{"x": 1, "y": 2, "z": 200}"#,
            "invalid value",
        ),
        (
            "Position",
            ALDRIC,
            r#"{"x": -1, "y": 2, "z": 3}"#,
            "invalid value",
        ),
        (
            "Position",
            ALDRIC,
            r#"{"x": 1.5, "y": 2, "z": 3}"#,
            "invalid type",
        ),
        ("Name", ALDRIC, r#"{"name": 5}"#, "invalid type"),
        (
            "Name",
            ALDRIC,
            r#"{"name": "x"} trailing"#,
            "malformed JSON",
        ),
        ("Name", ALDRIC, r#"null"#, "malformed JSON"),
        // A document whose shape belongs to another component type.
        (
            "Name",
            ALDRIC,
            r#"{"x": 1, "y": 2, "z": 3}"#,
            "unknown field `x`",
        ),
    ];
    for (type_name, serial, json, fragment) in cases {
        let db = saved()?;
        plant_component_json(&db, serial, type_name, json);
        let err = db
            .load_world()
            .expect_err("malformed component JSON must be rejected");
        let DbError::InvalidSnapshot(message) = &err else {
            panic!("{json:?}: expected InvalidSnapshot, got {err:?}");
        };
        let location = format!("component {type_name} of entity 0x{serial:08X}");
        assert!(message.contains(&location), "{json:?}: {message}");
        assert!(message.contains(fragment), "{json:?}: {message}");
    }
    Ok(())
}

#[test]
fn unknown_component_type_is_rejected() -> Result<(), DbError> {
    let db = saved()?;
    raw(
        &db,
        "UPDATE components SET component_type = 'Shield' \
         WHERE serial = 1 AND component_type = 'Hue'",
    );
    let err = db
        .load_world()
        .expect_err("an unknown component type must be rejected");
    assert!(
        matches!(
            &err,
            DbError::InvalidSnapshot(message) if message.contains(
                "component Shield of entity 0x00000001: unknown component type \"Shield\""
            )
        ),
        "got {err:?}"
    );
    Ok(())
}

#[test]
fn unknown_uo_types_enum_names_are_rejected() -> Result<(), DbError> {
    let cases = [
        (
            "Facing",
            ALDRIC,
            r#"{"direction": "Diagonal", "running": false}"#,
            "unknown direction \"Diagonal\"",
        ),
        (
            "Facing",
            ALDRIC,
            r#"{"direction": "east", "running": false}"#,
            "unknown direction \"east\"",
        ),
        (
            "EquipSlot",
            LONGSWORD,
            r#"{"layer": "Pocket"}"#,
            "unknown layer \"Pocket\"",
        ),
        ("EquipSlot", LONGSWORD, r#"{"layer": 1}"#, "invalid type"),
        (
            "WarMode",
            ALDRIC,
            r#"{"active": false, "notoriety": "Pink"}"#,
            "unknown notoriety \"Pink\"",
        ),
        (
            "WarMode",
            ALDRIC,
            r#"{"active": false, "notoriety": 6}"#,
            "invalid type",
        ),
        (
            "LiftOrigin",
            DAGGER,
            r#"{"Equipped": {"mobile": "0x00000002", "layer": "Hat"}}"#,
            "unknown layer \"Hat\"",
        ),
        (
            "Skills",
            ALDRIC,
            r#"{"skills": [{"skill": 1, "base": 500, "lock": "Sideways"}]}"#,
            "unknown skill lock \"Sideways\"",
        ),
        (
            "Skills",
            ALDRIC,
            r#"{"skills": [{"id": 1, "base": 5, "lock": "Up"}, {"id": 1, "base": 6, "lock": "Up"}]}"#,
            "skill 1 listed twice",
        ),
        (
            "Skills",
            ALDRIC,
            r#"{"skills": [{"id": 262, "base": 500, "lock": "Up"}]}"#,
            "unknown skill 262",
        ),
        (
            "Skills",
            ALDRIC,
            r#"{"skills": [{"id": 1, "skill": 1, "base": 500, "lock": "Up"}]}"#,
            "and by only one",
        ),
    ];
    for (type_name, serial, json, fragment) in cases {
        let db = saved()?;
        plant_component_json(&db, serial, type_name, json);
        let err = db
            .load_world()
            .expect_err("an unknown enum name must be rejected");
        let DbError::InvalidSnapshot(message) = &err else {
            panic!("{json:?}: expected InvalidSnapshot, got {err:?}");
        };
        assert!(message.contains(fragment), "{json:?}: {message}");
    }
    Ok(())
}

#[test]
fn sparse_u16_skills_and_decay_metadata_round_trip() -> Result<(), DbError> {
    let mut world = rich_snapshot();
    let mut extended = Skills::default();
    extended.set(
        250,
        SkillValue {
            base: 800,
            lock: SkillLock::Up,
            peak_base: 850,
            last_used_tick: 12_345,
        },
    );
    extended.set(1, SkillValue::new(500, SkillLock::Locked));
    let aldric = world
        .entities
        .iter_mut()
        .find(|e| e.serial == Serial(ALDRIC))
        .expect("aldric");
    aldric
        .components
        .retain(|c| !matches!(c, SnapshotComponent::Skills(_)));
    aldric
        .components
        .push(SnapshotComponent::Skills(Box::new(extended)));
    aldric.components.sort_by_key(SnapshotComponent::type_name);
    let expected = canonicalize(world.clone());

    let mut db = WorldDb::open_in_memory()?;
    db.save_world(&world)?;
    assert_eq!(db.load_world()?.map(canonicalize), Some(expected));

    // Classic-id JSON (RFC-0015, without peak_base/last_used_tick) still decodes, as no skills:
    // saved skills were zeroed (RFC-0046).
    plant_component_json(
        &db,
        ALDRIC,
        "Skills",
        r#"{"skills":[{"skill":43,"base":650,"lock":"Up"}]}"#,
    );
    let legacy = db.load_world()?.expect("world");
    let aldric = legacy
        .entities
        .iter()
        .find(|e| e.serial == Serial(ALDRIC))
        .expect("aldric");
    let loaded_skills = aldric
        .components
        .iter()
        .find_map(|c| match c {
            SnapshotComponent::Skills(s) => Some(s.as_ref()),
            _ => None,
        })
        .expect("skills");
    assert_eq!(*loaded_skills, Skills::default());
    Ok(())
}

#[test]
fn malformed_lift_origin_is_rejected() -> Result<(), DbError> {
    let cases = [
        (
            r#"{"Container": {"container": "gold"}}"#,
            "invalid serial \"gold\"",
        ),
        (
            r#"{"Container": {"container": "1073741825"}}"#,
            "invalid serial \"1073741825\"",
        ),
        (
            r#"{"Container": {"container": "0x100000000"}}"#,
            "invalid serial \"0x100000000\"",
        ),
        (
            r#"{"Container": {"mobile": "0x00000002"}}"#,
            "unknown field `mobile`",
        ),
        (
            r#"{"Sky": {"pos": {"x": 1, "y": 2, "z": 3}}}"#,
            "unknown variant",
        ),
        (r#"{"Ground": 5}"#, "malformed JSON"),
        (
            r#"{"Ground": {"pos": {"x": 1, "y": 2, "z": 3}, "extra": true}}"#,
            "unknown field `extra`",
        ),
        (
            r#"{"Ground": {"pos": {"x": 1, "y": 2, "z": 3}, "pos": {"x": 1, "y": 2, "z": 3}}}"#,
            "duplicate field `pos`",
        ),
    ];
    for (json, fragment) in cases {
        let db = saved()?;
        plant_component_json(&db, DAGGER, "LiftOrigin", json);
        let err = db
            .load_world()
            .expect_err("a malformed lift origin must be rejected");
        let DbError::InvalidSnapshot(message) = &err else {
            panic!("{json:?}: expected InvalidSnapshot, got {err:?}");
        };
        assert!(message.contains(fragment), "{json:?}: {message}");
    }
    Ok(())
}

#[test]
fn every_lift_origin_variant_round_trips() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let origins = [
        (
            0x4000_0010,
            LiftOrigin::Ground {
                pos: Point3D::new(1, 2, -128),
            },
        ),
        (
            0x4000_0011,
            LiftOrigin::Container {
                container: Serial::new(0x7FFF_FFFF),
            },
        ),
        (
            0x4000_0012,
            LiftOrigin::Equipped {
                mobile: Serial::new(0x3FFF_FFFF),
                layer: Layer::Bank,
            },
        ),
    ];
    let mut snapshot = empty_snapshot();
    snapshot.entities = origins
        .iter()
        .map(|(serial, origin)| entity(*serial, false, true, None, vec![lift(*origin)]))
        .collect();
    db.save_world(&snapshot)?;
    assert_eq!(db.load_world()?, Some(snapshot));
    Ok(())
}

#[test]
fn unknown_relation_rows_are_rejected() -> Result<(), DbError> {
    for kind in ["AfraidOf", "containedin", "", "InFacet "] {
        let db = saved()?;
        plant_relation(&db, "relation", kind);
        let err = db
            .load_world()
            .expect_err("an unknown relation kind must be rejected");
        assert!(
            matches!(
                &err,
                DbError::InvalidSnapshot(message)
                    if message.contains("unknown relation kind")
                        && message.contains(&format!("({}, {kind}, ", Serial::new(POUCH)))
            ),
            "{kind:?}: got {err:?}"
        );
    }

    for key in [
        "robot:5",
        "serial:zz",
        "serial:",
        "facet:Mercury",
        "entity:0x00000001",
        "x",
    ] {
        let db = saved()?;
        plant_relation(&db, "object_key", key);
        let err = db
            .load_world()
            .expect_err("an unknown relation target must be rejected");
        assert!(
            matches!(
                &err,
                DbError::InvalidSnapshot(message)
                    if message.contains("unknown relation target") && message.contains(key)
            ),
            "{key:?}: got {err:?}"
        );
    }

    for payload in ["{}", "[]", "not json", "\"text\""] {
        let db = saved()?;
        plant_relation(&db, "payload_json", payload);
        let err = db
            .load_world()
            .expect_err("a relation payload must not be dropped silently");
        assert!(
            matches!(
                &err,
                DbError::InvalidSnapshot(message)
                    if message.contains("cannot read a relation payload")
            ),
            "{payload:?}: got {err:?}"
        );
    }
    Ok(())
}

#[test]
fn malformed_world_metadata_is_rejected() -> Result<(), DbError> {
    for (sql, found) in [
        ("UPDATE world_meta SET format_version = 0", 0),
        ("UPDATE world_meta SET format_version = 1", 1),
        ("UPDATE world_meta SET format_version = 99", 99),
    ] {
        let db = saved()?;
        raw(&db, sql);
        let err = db
            .load_world()
            .expect_err("another stored format version must be rejected");
        assert!(
            matches!(
                err,
                DbError::UnsupportedFormatVersion {
                    found: actual,
                    supported: SNAPSHOT_FORMAT_VERSION
                } if actual == found
            ),
            "{sql}: got {err:?}"
        );
    }

    for (sql, column) in [
        (
            "UPDATE world_meta SET format_version = -1",
            "world_meta.format_version",
        ),
        (
            "UPDATE world_meta SET format_version = 4294967296",
            "world_meta.format_version",
        ),
        (
            "UPDATE world_meta SET next_mobile = -1",
            "world_meta.next_mobile",
        ),
        (
            "UPDATE world_meta SET next_item = 4294967296",
            "world_meta.next_item",
        ),
        (
            "UPDATE world_meta SET next_social = -1",
            "world_meta.next_social",
        ),
    ] {
        let db = saved()?;
        raw(&db, sql);
        let err = db
            .load_world()
            .expect_err("metadata outside the u32 range must be rejected");
        assert!(
            matches!(&err, DbError::InvalidSnapshot(message) if message.contains(column)),
            "{sql}: got {err:?}"
        );
    }
    Ok(())
}

#[test]
fn missing_metadata_row_means_no_world_was_saved() -> Result<(), DbError> {
    let db = saved()?;
    raw(&db, "DELETE FROM world_meta");
    assert_eq!(db.load_world()?, None);
    Ok(())
}

#[test]
fn malformed_prefab_components_are_rejected() -> Result<(), DbError> {
    let cases = [
        ("nope", "prefab \"Human\": malformed component list"),
        ("{}", "prefab \"Human\": malformed component list"),
        (r#"[{"type": "Body"}]"#, "missing field `data`"),
        (r#"[{"data": {"body": 1}}]"#, "missing field `type`"),
        (
            r#"[{"type": "Body", "data": {"body": 1}, "extra": 1}]"#,
            "unknown field `extra`",
        ),
        (
            r#"[{"type": "Shield", "data": {}}]"#,
            "unknown component type \"Shield\"",
        ),
        (
            r#"[{"type": "Hue", "data": {"hue": 70000}}]"#,
            "invalid value",
        ),
        (
            r#"[{"type": "Body", "data": {"body": 1}}, {"type": "Body", "data": {"body": 2}}]"#,
            "duplicate component type Body",
        ),
    ];
    for (json, fragment) in cases {
        let db = saved()?;
        db.conn
            .execute(
                "UPDATE prefabs SET components_json = ?1 WHERE name = 'Human'",
                [json],
            )
            .expect("planting a prefab row succeeds");
        let err = db
            .load_world()
            .expect_err("malformed prefab components must be rejected");
        let DbError::InvalidSnapshot(message) = &err else {
            panic!("{json:?}: expected InvalidSnapshot, got {err:?}");
        };
        assert!(message.contains(fragment), "{json:?}: {message}");
    }
    Ok(())
}

#[test]
fn component_rows_without_an_entity_are_rejected() -> Result<(), DbError> {
    // Only reachable when foreign keys were off for whoever wrote the row.
    let db = saved()?;
    db.conn
        .pragma_update(None, "foreign_keys", false)
        .expect("foreign keys can be disabled for the test");
    raw(
        &db,
        "INSERT INTO components (serial, component_type, data_json) \
         VALUES (99, 'Name', '{\"name\":\"ghost\"}')",
    );
    let err = db
        .load_world()
        .expect_err("an orphan component row must be rejected");
    assert!(
        matches!(
            &err,
            DbError::InvalidSnapshot(message)
                if message.contains("1 component rows belong to no entity")
        ),
        "got {err:?}"
    );

    let db = saved()?;
    db.conn
        .pragma_update(None, "foreign_keys", false)
        .expect("foreign keys can be disabled for the test");
    raw(
        &db,
        &format!(
            "UPDATE entities SET serial = -1 WHERE serial = {}",
            i64::from(LOOT)
        ),
    );
    let err = db
        .load_world()
        .expect_err("a negative serial must be rejected");
    assert!(
        matches!(&err, DbError::InvalidSnapshot(message) if message.contains("entities.serial")),
        "got {err:?}"
    );
    Ok(())
}

#[test]
fn dangling_references_are_preserved_not_judged() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    // A prefab nobody defined and a target that is not an entity of this world.
    let mut snapshot = empty_snapshot();
    snapshot.entities = vec![entity(
        ALDRIC,
        true,
        false,
        Some("Undeclared"),
        vec![name("Aldric")],
    )];
    snapshot.relations = vec![
        relation(ALDRIC, RelationKind::Targeting, entity_target(0x0000_00FF)),
        relation(
            ALDRIC,
            RelationKind::MemberOf,
            RelationTarget::Faction("Unlisted".to_string()),
        ),
    ];
    db.save_world(&snapshot)?;
    assert_eq!(db.load_world()?, Some(canonicalize(snapshot)));
    Ok(())
}

/// RFC-0046: a snapshot saved before catalog ids names its skills by their classic `"skill"`
/// ids, in the 58-skill era's shape or with #358's decay fields, and they load as none: the
/// owner chose to start every character's skills at zero (2026-12-24).
#[test]
fn skills_saved_in_the_58_skill_era_load_as_zero() -> Result<(), DbError> {
    let db = saved()?;
    plant_component_json(
        &db,
        ALDRIC,
        "Skills",
        concat!(
            r#"{"skills":[{"skill":43,"base":800,"lock":"Up"},{"skill":17,"base":500,"lock":"Down"},"#,
            r#"{"skill":40,"base":900,"lock":"Up","peak_base":900,"last_used_tick":12}]}"#
        ),
    );
    let loaded = db.load_world()?.expect("a saved world loads back");
    let aldric = loaded
        .entities
        .iter()
        .find(|entity| entity.serial == Serial(ALDRIC))
        .expect("Aldric is saved");
    assert!(
        aldric.components.iter().any(|component| matches!(
            component,
            uo_ecsr::SnapshotComponent::Skills(skills) if **skills == uo_ecsr::Skills::default()
        )),
        "old skills load as none"
    );
    Ok(())
}
