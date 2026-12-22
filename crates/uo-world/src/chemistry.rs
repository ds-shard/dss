//! What a chemistry step does to the screens (RFC-0006 B1).
//!
//! `uo-ecsr` decides what burns, corrodes and fades (`EcsrWorld::step_chemistry`); the shard runs
//! one step a tick while anything is active. An item the step destroys is nowhere afterwards, so
//! where each one that could go lies is noted before the step, and whoever saw it there loses it.
//! An item that only changed is not sent again: nothing of its state is drawn.
//!
//! What a destroyed container held is not destroyed with it. The step leaves it in the container
//! that one lay in or, when it lay in none, on the ground below. A client that removes a
//! container removes everything in it (ClassicUO `World.RemoveItem`), so what is left is shown
//! where it now lies after all the removals.

use std::collections::BTreeSet;

use uo_ecsr::{CORPSE_GRAPHIC, GameCommand, ItemRoot};
use uo_protocol::ServerPacket;
use uo_types::{Facet, Point3D, Serial};

use crate::state::ShardState;

/// Where a client shows an item.
#[derive(Debug, Clone, Copy)]
enum Place {
    /// On this tile.
    Ground(Facet, Point3D),
    /// In this container's window, or drawn on it when it is a corpse.
    Inside(Serial),
    /// On this mobile.
    Worn(Serial),
}

/// An item the step may destroy, as it was before it.
struct Perishable {
    item: Serial,
    place: Place,
    /// The mobile that carries it, however deep.
    carrier: Option<Serial>,
    /// What lies directly in it.
    held: Vec<Serial>,
}

impl ShardState {
    /// One step of the world's chemistry, while anything in it is active, and the screens after
    /// it.
    pub(crate) async fn run_chemistry(&mut self) {
        if !self.world.has_active_chemistry() {
            return;
        }
        let before = self.perishables();
        let step = GameCommand::StepChemistryTick { tick: self.tick };
        if self.apply_command(step).is_err() {
            return;
        }
        let destroyed: Vec<Perishable> = before
            .into_iter()
            .filter(|was| !self.world.contains(was.item))
            .collect();
        for was in &destroyed {
            self.show_destroyed(was.item, was.place).await;
        }
        for was in &destroyed {
            for state in self.sessions.values_mut() {
                state.open_containers.remove(&was.item);
            }
        }
        for &left in destroyed.iter().flat_map(|was| &was.held) {
            let root = self.world.item_root(left);
            match root.ok().and_then(|root| self.place_of(left, root)) {
                Some(Place::Ground(..)) => self.announce_item(left).await,
                Some(Place::Inside(container)) => self.show_in_container(container, left).await,
                Some(Place::Worn(_)) | None => {}
            }
        }
        // What it carries and wears shows on its status bar (weight, damage, armor).
        let carriers: BTreeSet<Serial> = destroyed.iter().filter_map(|was| was.carrier).collect();
        for carrier in carriers {
            if let Some(&session) = self.serial_to_session.get(&carrier) {
                self.send_status(session, carrier, carrier).await;
            }
        }
    }

    /// Every item the next step may destroy that is somewhere to be seen. None while nobody is
    /// there to see it.
    fn perishables(&self) -> Vec<Perishable> {
        if self.serial_to_session.is_empty() {
            return Vec::new();
        }
        let perishable = |item| {
            let root = self.world.item_root(item).ok()?;
            Some(Perishable {
                item,
                place: self.place_of(item, root)?,
                carrier: match root {
                    ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile } => Some(mobile),
                    ItemRoot::Ground { .. } | ItemRoot::Nowhere => None,
                },
                held: self.world.items_in_container(item).unwrap_or_default(),
            })
        };
        let items = self.world.perishables();
        items.into_iter().filter_map(perishable).collect()
    }

    /// Where clients show `item`, whose chain of containers ends at `root`; `None` for one on a
    /// cursor or nowhere.
    fn place_of(&self, item: Serial, root: ItemRoot) -> Option<Place> {
        match root {
            ItemRoot::Ground {
                item: top,
                facet,
                pos,
            } if top == item => Some(Place::Ground(facet, pos)),
            ItemRoot::Worn { item: top, mobile } if top == item => Some(Place::Worn(mobile)),
            _ => {
                let contained = self.world.contained_item(item).ok()?;
                Some(Place::Inside(contained.container))
            }
        }
    }

    /// Takes `item`, which is gone from the world, off the screens that showed it at `place`.
    async fn show_destroyed(&self, item: Serial, place: Place) {
        match place {
            Place::Ground(facet, pos) => self.remove_ground_item_from_view(facet, pos, item).await,
            Place::Worn(wearer) => {
                if let Ok(wearer) = self.world.mobile_snapshot(wearer) {
                    self.remove_from_viewers_of(&wearer, item).await;
                }
            }
            Place::Inside(container) => {
                self.show_gone(item, Some(container), None).await;
                if self.world.item_graphic(container) == Ok(CORPSE_GRAPHIC) {
                    self.undress_corpse(None, container, item).await;
                }
                // `run_trades` withdraws a lost offer from the partner's window alone, as after a
                // lift. The owner's window shows it too, even while its pack is closed.
                if let Some(owner) = self.trades.offered_by(item)
                    && let Some(&session) = self.serial_to_session.get(&owner)
                    && let Some(state) = self.sessions.get(&session)
                    && !state.open_containers.contains(&container)
                {
                    self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                        .await;
                }
            }
        }
    }
}
