//! Saving and loading the world snapshot.

use std::collections::BTreeMap;
use std::fmt;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use uo_ecsr::{
    PrefabSnapshot, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION, SerialCursors,
    SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
use uo_types::Serial;

use crate::WorldDb;
use crate::error::DbError;
use crate::mapping::{
    decode_component, decode_components, decode_relation_payload_text, encode_component,
    encode_components, encode_relation_payload_text,
};
use crate::oplog::checkpoint_at_head;

/// Removes the previously saved world. Accounts are not part of the world and are kept.
const CLEAR_WORLD_SQL: &str = "
    DELETE FROM relations;
    DELETE FROM components;
    DELETE FROM entities;
    DELETE FROM prefabs;
    DELETE FROM factions;
    DELETE FROM world_meta;
";

impl WorldDb {
    /// Replaces the stored world with `snapshot`, all or nothing.
    ///
    /// The whole save runs in one transaction: if it is rejected or interrupted, the
    /// previously saved world is still intact, and saving again never duplicates or orphans
    /// rows.
    ///
    /// The snapshot must carry [`SNAPSHOT_FORMAT_VERSION`]; anything else is rejected with
    /// [`DbError::UnsupportedFormatVersion`] instead of being written in a form this build
    /// could not read back. Rows that SQLite refuses (a duplicate serial, a relation whose
    /// subject has no entity, ...) are reported as [`DbError::InvalidSnapshot`] naming the
    /// rejected row.
    ///
    /// The save is also recorded as a checkpoint ([`WorldDb::latest_checkpoint`]) at the
    /// newest tick the op-log has reached, containing every fact logged so far. Use
    /// [`WorldDb::save_checkpoint`] to name the tick explicitly.
    ///
    /// # Errors
    ///
    /// Returns an error if the snapshot uses another format version, if the database rejects
    /// one of its rows, or if SQLite fails.
    pub fn save_world(&mut self, snapshot: &WorldSnapshot) -> Result<(), DbError> {
        check_format_version(snapshot.format_version)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        write_world(&tx, snapshot)?;
        checkpoint_at_head(&tx, snapshot)?;
        tx.commit().map_err(DbError::from)
    }

    /// Loads the most recently saved world, or `None` if none was ever saved.
    ///
    /// The snapshot is rebuilt in canonical order: entities by serial, the components of each
    /// entity or prefab by type name, relations by [`uo_ecsr::SnapshotRelation::sort_key`],
    /// and factions and prefabs by name. That is the order `uo_ecsr` produces snapshots in,
    /// so a snapshot saved in that order loads back equal to itself.
    ///
    /// # Errors
    ///
    /// Every malformed row is an error rather than a silently repaired or skipped one:
    /// unreadable JSON, a component type, relation kind or object key this build does not
    /// know, numbers outside their Rust range, and a stored format other than
    /// [`SNAPSHOT_FORMAT_VERSION`].
    pub fn load_world(&self) -> Result<Option<WorldSnapshot>, DbError> {
        // One deferred transaction keeps every SELECT below on the same consistent view, so
        // a save committing concurrently can never be observed half-applied.
        let tx = self.conn.unchecked_transaction()?;
        let snapshot = read_world(&tx)?;
        tx.commit().map_err(DbError::from)?;
        Ok(snapshot)
    }
}

/// Replaces the stored world tables with `snapshot`. The caller owns the transaction and has
/// already checked the format version.
pub(crate) fn write_world(conn: &Connection, snapshot: &WorldSnapshot) -> Result<(), DbError> {
    conn.execute_batch(CLEAR_WORLD_SQL)?;
    write_meta(conn, snapshot)?;
    write_factions(conn, &snapshot.factions)?;
    write_prefabs(conn, &snapshot.prefabs)?;
    write_entities(conn, &snapshot.entities)?;
    write_relations(conn, &snapshot.relations)
}

/// Reads the stored world tables, or `None` if no world was saved. The caller owns the
/// transaction that keeps the reads consistent.
pub(crate) fn read_world(conn: &Connection) -> Result<Option<WorldSnapshot>, DbError> {
    let Some(meta) = read_meta(conn)? else {
        return Ok(None);
    };
    check_format_version(meta.format_version)?;

    let factions = read_factions(conn)?;
    let prefabs = read_prefabs(conn)?;
    let mut components = read_components(conn)?;
    let entities = read_entities(conn, &mut components)?;
    if !components.is_empty() {
        return Err(DbError::InvalidSnapshot(format!(
            "{} component rows belong to no entity",
            components.len()
        )));
    }
    let relations = read_relations(conn)?;

    Ok(Some(WorldSnapshot {
        format_version: meta.format_version,
        prefabs,
        factions,
        entities,
        relations,
        cursors: meta.cursors,
    }))
}

/// The single `world_meta` row. Its presence is what makes a database count as "a world was
/// saved".
struct WorldMeta {
    format_version: u32,
    cursors: SerialCursors,
}

/// Rejects every snapshot format but the one this build reads and writes.
pub(crate) fn check_format_version(found: u32) -> Result<(), DbError> {
    if found == SNAPSHOT_FORMAT_VERSION {
        Ok(())
    } else {
        Err(DbError::UnsupportedFormatVersion {
            found,
            supported: SNAPSHOT_FORMAT_VERSION,
        })
    }
}

/// Turns a constraint violation against one row into an error that names that row. Any other
/// SQLite failure is passed through unchanged.
fn row_rejected(err: rusqlite::Error, row: impl fmt::Display) -> DbError {
    if err.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
        DbError::InvalidSnapshot(format!("database rejected {row}: {err}"))
    } else {
        DbError::Sqlite(err)
    }
}

/// Reads an integer column that must fit a `u32`.
fn u32_column(value: i64, column: &str) -> Result<u32, DbError> {
    u32::try_from(value)
        .map_err(|_| DbError::invalid(column, format_args!("{value} is outside the u32 range")))
}

fn write_meta(conn: &Connection, snapshot: &WorldSnapshot) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO world_meta (id, format_version, next_mobile, next_item, next_social) \
         VALUES (1, ?1, ?2, ?3, ?4)",
        params![
            snapshot.format_version,
            snapshot.cursors.next_mobile,
            snapshot.cursors.next_item,
            snapshot.cursors.next_social,
        ],
    )?;
    Ok(())
}

fn write_factions(conn: &Connection, factions: &[String]) -> Result<(), DbError> {
    let mut stmt = conn.prepare_cached("INSERT INTO factions (name) VALUES (?1)")?;
    for name in factions {
        stmt.execute([name])
            .map_err(|err| row_rejected(err, format_args!("faction {name:?}")))?;
    }
    Ok(())
}

fn write_prefabs(conn: &Connection, prefabs: &[PrefabSnapshot]) -> Result<(), DbError> {
    let mut stmt =
        conn.prepare_cached("INSERT INTO prefabs (name, components_json) VALUES (?1, ?2)")?;
    for prefab in prefabs {
        let context = format!("prefab {:?}", prefab.name);
        let json = encode_components(&prefab.components, &context)?;
        stmt.execute(params![prefab.name, json])
            .map_err(|err| row_rejected(err, format_args!("{context}")))?;
    }
    Ok(())
}

fn write_entities(conn: &Connection, entities: &[SnapshotEntity]) -> Result<(), DbError> {
    let mut entity_stmt = conn.prepare_cached(
        "INSERT INTO entities (serial, is_mobile, is_item, prefab_name) VALUES (?1, ?2, ?3, ?4)",
    )?;
    let mut component_stmt = conn.prepare_cached(
        "INSERT INTO components (serial, component_type, data_json) VALUES (?1, ?2, ?3)",
    )?;
    for entity in entities {
        let serial = i64::from(entity.serial.raw());
        entity_stmt
            .execute(params![
                serial,
                entity.mobile,
                entity.item,
                entity.prefab.as_deref(),
            ])
            .map_err(|err| row_rejected(err, format_args!("entity {}", entity.serial)))?;
        for component in &entity.components {
            let context = format!(
                "component {} of entity {}",
                component.type_name(),
                entity.serial
            );
            let json =
                encode_component(component).map_err(|err| DbError::invalid(&context, err))?;
            component_stmt
                .execute(params![serial, component.type_name(), json])
                .map_err(|err| row_rejected(err, format_args!("{context}")))?;
        }
    }
    Ok(())
}

fn write_relations(conn: &Connection, relations: &[SnapshotRelation]) -> Result<(), DbError> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO relations (subject_serial, relation, object_key, payload_json) \
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for relation in relations {
        let object_key = relation.target.object_key();
        let payload_json = encode_relation_payload_text(relation.kind, relation.data)?;
        stmt.execute(params![
            i64::from(relation.subject.raw()),
            relation.kind.as_str(),
            object_key,
            payload_json,
        ])
        .map_err(|err| {
            row_rejected(
                err,
                format_args!(
                    "relation ({}, {}, {})",
                    relation.subject,
                    relation.kind.as_str(),
                    object_key
                ),
            )
        })?;
    }
    Ok(())
}

fn read_meta(conn: &Connection) -> Result<Option<WorldMeta>, DbError> {
    let row: Option<(i64, i64, i64, i64)> = conn
        .query_row(
            "SELECT format_version, next_mobile, next_item, next_social FROM world_meta WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((format_version, next_mobile, next_item, next_social)) = row else {
        return Ok(None);
    };
    Ok(Some(WorldMeta {
        format_version: u32_column(format_version, "world_meta.format_version")?,
        cursors: SerialCursors {
            next_mobile: u32_column(next_mobile, "world_meta.next_mobile")?,
            next_item: u32_column(next_item, "world_meta.next_item")?,
            next_social: u32_column(next_social, "world_meta.next_social")?,
        },
    }))
}

fn read_factions(conn: &Connection) -> Result<Vec<String>, DbError> {
    let mut stmt = conn.prepare("SELECT name FROM factions ORDER BY name")?;
    let mut rows = stmt.query([])?;
    let mut factions = Vec::new();
    while let Some(row) = rows.next()? {
        factions.push(row.get(0)?);
    }
    Ok(factions)
}

fn read_prefabs(conn: &Connection) -> Result<Vec<PrefabSnapshot>, DbError> {
    let mut stmt = conn.prepare("SELECT name, components_json FROM prefabs ORDER BY name")?;
    let mut rows = stmt.query([])?;
    let mut prefabs = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let json: String = row.get(1)?;
        let context = format!("prefab {name:?}");
        prefabs.push(PrefabSnapshot {
            name,
            components: decode_components(&json, &context)?,
        });
    }
    Ok(prefabs)
}

/// Reads every component row, grouped by the entity that owns it.
fn read_components(conn: &Connection) -> Result<BTreeMap<Serial, Vec<SnapshotComponent>>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT serial, component_type, data_json FROM components ORDER BY serial, component_type",
    )?;
    let mut rows = stmt.query([])?;
    let mut by_entity: BTreeMap<Serial, Vec<SnapshotComponent>> = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let serial = Serial::new(u32_column(row.get::<_, i64>(0)?, "components.serial")?);
        let type_name: String = row.get(1)?;
        let json: String = row.get(2)?;
        let context = format!("component {type_name} of entity {serial}");
        let component = decode_component(&type_name, &json, &context)?;
        by_entity.entry(serial).or_default().push(component);
    }
    Ok(by_entity)
}

fn read_entities(
    conn: &Connection,
    components: &mut BTreeMap<Serial, Vec<SnapshotComponent>>,
) -> Result<Vec<SnapshotEntity>, DbError> {
    let mut stmt = conn
        .prepare("SELECT serial, is_mobile, is_item, prefab_name FROM entities ORDER BY serial")?;
    let mut rows = stmt.query([])?;
    let mut entities = Vec::new();
    while let Some(row) = rows.next()? {
        let serial = Serial::new(u32_column(row.get::<_, i64>(0)?, "entities.serial")?);
        entities.push(SnapshotEntity {
            serial,
            mobile: row.get(1)?,
            item: row.get(2)?,
            prefab: row.get(3)?,
            components: components.remove(&serial).unwrap_or_default(),
        });
    }
    Ok(entities)
}

fn read_relations(conn: &Connection) -> Result<Vec<SnapshotRelation>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT subject_serial, relation, object_key, payload_json FROM relations \
         ORDER BY subject_serial, relation, object_key",
    )?;
    let mut rows = stmt.query([])?;
    let mut relations = Vec::new();
    while let Some(row) = rows.next()? {
        let subject = Serial::new(u32_column(
            row.get::<_, i64>(0)?,
            "relations.subject_serial",
        )?);
        let relation: String = row.get(1)?;
        let object_key: String = row.get(2)?;
        let context = format!("relation ({subject}, {relation}, {object_key})");
        let kind = RelationKind::parse(&relation)
            .ok_or_else(|| DbError::invalid(&context, format_args!("unknown relation kind")))?;
        let target = RelationTarget::parse_object_key(&object_key)
            .ok_or_else(|| DbError::invalid(&context, format_args!("unknown relation target")))?;
        let payload: Option<String> = row.get(3)?;
        let data = decode_relation_payload_text(kind, payload.as_deref(), &context)?;
        relations.push(SnapshotRelation {
            subject,
            kind,
            target,
            data,
        });
    }
    Ok(relations)
}
