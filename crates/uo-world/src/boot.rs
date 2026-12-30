//! Booting a shard: client data, the database, the world it loads, and the handle that
//! stops it.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::{io, thread};

use tokio::sync::{oneshot, watch};
use tracing::{info, warn};
use uo_data::{ClientData, MapEdits, RafdoniaTerrain};
use uo_db::{DbError, Recovery, Retention, WorldDb};
use uo_ecsr::EcsrWorld;
use uo_net::spawn_network_server;
use uo_types::Facet;

use crate::config::ShardConfig;
use crate::content::Content;
use crate::floor1::Undug;
use crate::history::TimelineStart;
use crate::metrics::ShardMetrics;
use crate::session::advertise_ipv4_for;
use crate::state::Persistence;
use crate::tick::{LoopControl, run_shard_loop};
use crate::{accounts, history, loot};

/// Handle to a running `uo-world` shard instance.
#[derive(Debug)]
pub struct ShardHandle {
    /// Actual bound TCP address (useful when binding `127.0.0.1:0`).
    pub local_addr: SocketAddr,
    pub(crate) shutdown_tx: watch::Sender<bool>,
    pub(crate) done_rx: Option<oneshot::Receiver<()>>,
    pub(crate) metrics_rx: watch::Receiver<ShardMetrics>,
}

impl ShardHandle {
    /// The shard's measurements (RFC-0022): a new snapshot every
    /// [`crate::metrics::PUBLISH_EVERY_TICKS`] ticks and a last one after the shutdown save.
    #[must_use]
    pub fn metrics(&self) -> watch::Receiver<ShardMetrics> {
        self.metrics_rx.clone()
    }

    /// Triggers graceful shutdown of the shard loop and underlying TCP listener.
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    /// Triggers graceful shutdown and awaits shard loop teardown.
    pub async fn shutdown_and_wait(mut self) {
        self.shutdown();
        if let Some(rx) = self.done_rx.take() {
            let _ = rx.await;
        }
    }
}

impl Drop for ShardHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Opens the tile data of a UO install (`tiledata.mul`) and mounts the island of Rafdonia
/// grown from `seed` as facet 0 (RFC-0033 §1), in the middle of a sea as big as a
/// client's map 0, so exports stay readable by clients. The Labyrinth's first floor lies on facet 1, dug from the
/// same seed (`floor1::map`), and the second on facet 2, grown from it (`Wilds::map`), both by
/// the plans of the embedded content, as [`ShardConfig::content`] has them by default.
/// Returns the client data for
/// [`ShardConfig::terrain`] and the island for [`ShardConfig::rafdonia`]; new characters belong
/// on its [`RafdoniaTerrain::plaza`].
///
/// # Errors
/// A missing or malformed `tiledata.mul`, or a seed whose layout leaves a district (see [`RafdoniaTerrain::new`]) or a chamber of the first floor cut off, reported as
/// [`io::ErrorKind::InvalidData`].
pub fn open_rafdonia(dir: &Path, seed: u64) -> io::Result<(Arc<ClientData>, Arc<RafdoniaTerrain>)> {
    let data = ClientData::open(dir, &[]).map_err(|err| invalid_data(err.to_string()))?;
    grow(data, seed)
}

/// Mounts on `data` the land a shard on Rafdonia plays on, grown from `seed` ([`open_rafdonia`]).
pub(crate) fn grow(
    mut data: ClientData,
    seed: u64,
) -> io::Result<(Arc<ClientData>, Arc<RafdoniaTerrain>)> {
    let invalid = |err: uo_data::DataError| invalid_data(err.to_string());
    let plans = &Content::default_embedded().plans;
    let (width, height) = Facet::Felucca.dimensions();
    let island = Arc::new(RafdoniaTerrain::new(seed, width, height).map_err(invalid)?);
    data.mount(Facet::Felucca, island.clone())
        .map_err(invalid)?;
    data.mount(Facet::Trammel, Arc::new(crate::floor1::map(plans, seed)?))
        .map_err(invalid)?;
    data.mount(Facet::Ilshenar, Arc::new(plans.wilds.map(seed)?))
        .map_err(invalid)?;
    Ok((Arc::new(data), island))
}

/// Lays the map edits of GUO's world editor, kept in the world project in `dir`, over land just
/// opened with [`open_rafdonia`]. Clients need the same land as map
/// files. Returns the facets edited and how many 8x8 blocks of each.
///
/// # Errors
/// `dir` is no world project, one of its files is malformed, or it edits a facet or a block
/// that `terrain` does not have, reported as [`io::ErrorKind::InvalidData`]; `terrain` is
/// already shared.
pub fn lay_map_edits(terrain: &mut Arc<ClientData>, dir: &Path) -> io::Result<Vec<(Facet, usize)>> {
    let edits = MapEdits::read(dir).map_err(|err| invalid_data(err.to_string()))?;
    Arc::get_mut(terrain)
        .ok_or_else(|| io::Error::other("map edits are laid before the land is in use"))?
        .mount_edits(&edits)
        .map_err(|err| invalid_data(format!("map edits in {}: {err}", dir.display())))?;
    Ok(edits.facets().collect())
}

/// Opens the database and reads what recovery needs: the newest checkpoint and the facts
/// logged after it. The Flecs world itself is built on the shard thread (`build_world`):
/// `World` is `!Send`, so it never crosses threads.
/// Opens the world database, moves it to the timeline `timeline` asks for, and reads what
/// recovery needs.
pub(crate) fn open_db(
    db_path: Option<&Path>,
    timeline: TimelineStart,
) -> io::Result<(Option<WorldDb>, Option<Recovery>)> {
    let Some(path) = db_path else {
        if timeline == TimelineStart::default() {
            return Ok((None, None));
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "choosing a timeline branch or rewinding needs a database path",
        ));
    };
    let mut db = WorldDb::open_writer(path).map_err(|e| match e {
        DbError::InUse(_) => io::Error::new(io::ErrorKind::ResourceBusy, e.to_string()),
        e => invalid_data(format!("open {}: {e}", path.display())),
    })?;
    history::start_timeline(&mut db, timeline, path)?;
    let recovery = db
        .load_recovery()
        .map_err(|e| invalid_data(format!("load {}: {e}", path.display())))?;
    Ok((Some(db), recovery))
}

/// The world a shard set as `config` opens on, with the land of its running cycle
/// ([`land_of_the_cycle`]) and the tick it is at. The world is built on the shard thread.
///
/// With a database, the newest checkpoint is restored and every fact logged after it is
/// replayed (RFC-0008 recovery), so a crash loses at most the tick that was running. The world
/// the shard starts from is then saved as a checkpoint (at tick 0 for a new database) and fact
/// recording is switched on. So every logged fact has a world to replay onto, and the ops after
/// the newest checkpoint never span a restart: a command replay ([`replay_op_log`]) never meets
/// a player who was online before a crash and is gone from the restarted world.
///
/// # Errors
/// The world or its land cannot be made again. The database is left as it was.
pub(crate) fn open_world(
    config: &ShardConfig,
    db: Option<&mut WorldDb>,
    recovery: Option<&Recovery>,
) -> io::Result<(Option<Arc<ClientData>>, EcsrWorld, u64)> {
    let path = config.db_path.as_deref();
    let (mut world, tick) = restore(recovery, path)?;
    let land = land_of_the_cycle(config, &world, db.as_deref())?;
    begin_log(db, &mut world, tick, path)?;
    if let Some(recovery) = recovery {
        info!(
            tick,
            checkpoint_tick = recovery.checkpoint.tick,
            replayed = recovery.facts.len(),
            "world recovered from the op-log"
        );
    }
    Ok((land, world, tick))
}

/// The world and the tick of [`open_world`], whatever land it is on.
#[cfg(test)]
pub(crate) fn build_world(
    db: Option<&mut WorldDb>,
    recovery: Option<&Recovery>,
    db_path: Option<&Path>,
) -> io::Result<(EcsrWorld, u64)> {
    let (mut world, tick) = restore(recovery, db_path)?;
    begin_log(db, &mut world, tick, db_path)?;
    Ok((world, tick))
}

/// The land with the first floor of the last cycle of `world`, or `None` where it is the one in
/// `config`.
///
/// # Errors
/// The cycle is still running and its floor cannot be dug again: which cycle, why, and what the
/// operator can do. A cycle has one plan from its start to its end (RFC-0055, decision 4), so the
/// shard opens on no other, and repairs nothing. This is the one place that decides so.
pub(crate) fn land_of_the_cycle(
    config: &ShardConfig,
    world: &EcsrWorld,
    db: Option<&WorldDb>,
) -> io::Result<Option<Arc<ClientData>>> {
    let (plans, opened) = (&config.content.plans, config.terrain.as_deref());
    let err = match crate::floor1::land_of_with_db(world, plans, opened, db) {
        Ok(land) => return Ok(land),
        Err(err) => err,
    };
    let Some((_, cycle)) = world.active_cycle() else {
        warn!(%err, "the floor of a cycle that is over cannot be dug again; the next has its own");
        return Ok(None);
    };
    let path = config
        .db_path
        .as_deref()
        .unwrap_or(Path::new("no database"));
    let path = path.display();
    let what_to_do = match err {
        Undug::Saved(_) => format!(
            "The plan is in the tables cycle_places and place_documents of {path}. Restore a \
             backup of the database, or run the build that opened the cycle until the cycle ends"
        ),
        Undug::Dug(_) => format!(
            "This build or its data changed, and nothing saved in {path} is at fault. Run the \
             build that opened the cycle until the cycle ends"
        ),
    };
    Err(invalid_data(format!(
        "cycle {} of the Labyrinth is running and its floor cannot be dug again: {err}. The shard \
         does not open, since those inside would stand on another floor. {what_to_do}",
        cycle.cycle_id,
    )))
}

/// The world of `recovery`, or a new one, and its tick.
fn restore(recovery: Option<&Recovery>, db_path: Option<&Path>) -> io::Result<(EcsrWorld, u64)> {
    let path = || db_path.map(|p| p.display().to_string()).unwrap_or_default();
    Ok(match recovery {
        Some(recovery) => {
            let mut world = EcsrWorld::from_snapshot(&recovery.snapshot)
                .map_err(|e| invalid_data(format!("restore {}: {e}", path())))?;
            for logged in &recovery.facts {
                world.apply_fact(&logged.fact).map_err(|e| {
                    invalid_data(format!("replay op {} of {}: {e}", logged.id, path()))
                })?;
            }
            (world, recovery.tick)
        }
        None => (EcsrWorld::new(), 0),
    })
}

/// Saves `world` in `db`, if there is one, as the checkpoint the shard's log starts from.
fn begin_log(
    db: Option<&mut WorldDb>,
    world: &mut EcsrWorld,
    tick: u64,
    db_path: Option<&Path>,
) -> io::Result<()> {
    if let Some(db) = db {
        db.save_checkpoint(&world.snapshot(), tick).map_err(|e| {
            let path = db_path.map(|p| p.display().to_string());
            invalid_data(format!(
                "boot checkpoint of {}: {e}",
                path.unwrap_or_default()
            ))
        })?;
        world.set_fact_recording(true);
    }
    Ok(())
}

/// Applies `retention` to `db` and logs what it deleted, or why it could not.
pub(crate) fn compact(db: &mut WorldDb, retention: &Retention) {
    match db.compact_history(retention) {
        Ok(done) if done == uo_db::Compaction::default() => {}
        Ok(done) => info!(
            ops = done.ops_deleted,
            worlds = done.worlds_deleted,
            "old op-log history compacted"
        ),
        Err(err) => warn!(%err, "op-log history compaction failed"),
    }
}

pub(crate) fn invalid_data(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Boots `uo-net` and spawns the deterministic `uo-world` ECSR shard loop on a dedicated thread.
pub async fn spawn_shard(mut config: ShardConfig) -> io::Result<ShardHandle> {
    let (mut db, recovery) = open_db(config.db_path.as_deref(), config.timeline)?;
    // Taken out of the config the loop keeps, so the plain passwords are dropped here, once
    // they are hashed into the accounts.
    let seed_accounts = std::mem::take(&mut config.seed_accounts);
    let seeds = match (&db, seed_accounts.is_empty()) {
        (_, true) => Vec::new(),
        (Some(db), false) => accounts::seed_accounts(db, &seed_accounts)?,
        (None, false) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seed accounts need a database path",
            ));
        }
    };

    // The shard thread builds the world first and reports the result, so a restore error
    // still fails `spawn_shard` before the network boots; it then waits for the network.
    let (ready_tx, ready_rx) = oneshot::channel::<io::Result<()>>();
    let (start_tx, start_rx) = oneshot::channel::<(uo_net::NetHandle, SocketAddr, Ipv4Addr)>();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (done_tx, done_rx) = oneshot::channel();
    let (metrics_tx, metrics_rx) = watch::channel(ShardMetrics::new(config.tick_interval));

    // A rule that loots gold needs the gold coin type (RFC-0023 §8).
    config.item_types = loot::with_gold(std::mem::take(&mut config.item_types), &config.creatures);
    for key in config.minds.nobodys(&config.npcs) {
        warn!(%key, "nobody of this key keeps a post, so nobody thinks for it");
    }
    // The broker runs here, on the caller's runtime, so that it never takes the shard's thread.
    let minds = config.minds.broker(config.tick_interval);
    let minds = minds.map(uo_mind::spawn);
    let shard_config = config.clone();
    thread::Builder::new()
        .name("uo-world-loop".to_string())
        .spawn(move || {
            // Build everything the loop needs before reporting ready, so a failure here
            // is reported before the caller boots the network.
            let built = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .map_err(|err| io::Error::other(format!("uo-world runtime: {err}")))
                .and_then(|rt| {
                    open_world(&shard_config, db.as_mut(), recovery.as_ref())
                        .map(|world| (rt, world))
                });
            drop(recovery);
            let (rt, (land, world, tick)) = match built {
                Ok(built) => {
                    let _ = ready_tx.send(Ok(()));
                    built
                }
                Err(err) => {
                    // Close the database before the caller sees the error.
                    drop(db);
                    let _ = ready_tx.send(Err(err));
                    let _ = done_tx.send(());
                    return;
                }
            };
            // Boot runs the retention too: a shard that was down for a while catches up here.
            if let (Some(db), Some(retention)) = (db.as_mut(), shard_config.history_retention) {
                compact(db, &retention);
            }
            rt.block_on(async move {
                // The caller drops `start_tx` if the network fails to boot.
                let Ok((net_handle, local_addr, advertise_ip)) = start_rx.await else {
                    return;
                };
                run_shard_loop(
                    shard_config,
                    local_addr,
                    advertise_ip,
                    net_handle,
                    LoopControl {
                        shutdown_rx,
                        metrics_tx,
                        minds,
                        land,
                    },
                    Persistence { db, world, tick },
                    &seeds,
                )
                .await;
            });
            let _ = done_tx.send(());
        })?;

    ready_rx
        .await
        .map_err(|_| io::Error::other("uo-world thread exited before building the world"))??;

    let net_handle = spawn_network_server(config.net.clone()).await?;
    let local_addr = net_handle.local_addr;
    let advertise_ip = config
        .advertise_ip
        .unwrap_or_else(|| advertise_ipv4_for(local_addr));
    let shard_name = config.shard_name.clone();
    if let Err((net_handle, ..)) = start_tx.send((net_handle, local_addr, advertise_ip)) {
        net_handle.shutdown();
        return Err(io::Error::other(
            "uo-world thread exited before the network booted",
        ));
    }

    info!(%local_addr, %advertise_ip, %shard_name, "uo-world shard booted");

    Ok(ShardHandle {
        local_addr,
        shutdown_tx,
        done_rx: Some(done_rx),
        metrics_rx,
    })
}
