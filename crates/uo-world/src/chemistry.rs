//! What chemistry does to the screens (RFC-0006 B1).
//!
//! `uo-ecsr` decides what burns, corrodes and fades (`EcsrWorld::step_chemistry`), and what the
//! blow of a throw breaks; the shard runs one step a tick while anything is active. An item that
//! is destroyed is nowhere afterwards, so where each one that could go lies is noted before, and
//! whoever saw it there loses it. An item that only changed is not sent again: nothing of its
//! state is drawn.
//!
//! What burns also hurts the bodies near it (`EcsrWorld::plan_burns`): they lose their hits with
//! those whom smoke hurts (`run_planned`).
//!
//! What it leaves on the ground (ash, a scorch, a puddle, oil, salt) is shown to whoever is there
//! when it is laid (RFC-0043 §7), and miasma residue to nobody then: it spreads tile by tile and
//! is soon gone. Whoever comes into view of any mark is shown it as any ground item.
//!
//! What a destroyed container held is not destroyed with it. It is left in the container that one
//! lay in or, when it lay in none, on the ground below. A client that removes a container removes
//! everything in it (`World.RemoveItem`), so what is left is shown where it now lies after all
//! the removals.

use std::collections::BTreeSet;

use uo_ecsr::{CORPSE_GRAPHIC, EcsrWorld, GameCommand, ItemRoot, MarkKind};
use uo_protocol::ServerPacket;
use uo_types::{Facet, Point3D, Serial};

use crate::state::ShardState;

/// Where a client shows an item.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Place {
    /// On this tile.
    Ground(Facet, Point3D),
    /// In this container's window, or drawn on it when it is a corpse.
    Inside(Serial),
    /// On this mobile.
    Worn(Serial),
    /// On this mobile's cursor, where only its own player sees it.
    Held(Serial),
}

/// An item that may be destroyed, as it was before that.
pub(crate) struct Perishable {
    pub(crate) item: Serial,
    place: Place,
    /// The mobile that carries it, however deep.
    carrier: Option<Serial>,
    /// What lies directly in it.
    pub(crate) held: Vec<Serial>,
}

impl ShardState {
    /// One step of the world's chemistry, while anything in it is active, and the screens after
    /// it.
    pub(crate) async fn run_chemistry(&mut self) {
        if self.world.has_active_chemistry() {
            let before = self.noted(EcsrWorld::perishables);
            let step = GameCommand::StepChemistryTick { tick: self.tick };
            if self.apply_command(step).is_ok() {
                self.show_losses(before).await;
            }
            self.rain_on_fires();
            // For the tick at which what is planned is applied, as in `progress`.
            self.world.plan_burns(self.tick.saturating_add(1));
        } else if !self.houses_wait_for_heat() {
            return;
        }
        self.heat_houses();
    }

    /// Shows the marks laid on the ground since the last tick, whatever laid them, and takes off
    /// the screens those that something scrubbed or dried up.
    pub(crate) async fn run_marks(&mut self) {
        for (mark, facet, pos) in self.world.take_gone_marks() {
            self.take_off_screens(mark, Place::Ground(facet, pos)).await;
        }
        for mark in self.world.take_new_marks() {
            let shown = self.world.terrain_mark(mark).ok().flatten();
            if shown.is_some_and(|mark| mark.mark_kind != MarkKind::MiasmaResidue) {
                self.announce_item(mark).await;
            }
        }
    }

    /// The screens after something that may have destroyed items; `before` it, [`Self::noted`]
    /// noted them.
    pub(crate) async fn show_losses(&mut self, before: Vec<Perishable>) {
        let destroyed: Vec<Perishable> = before
            .into_iter()
            .filter(|was| !self.world.contains(was.item))
            .collect();
        for was in &destroyed {
            self.take_off_screens(was.item, was.place).await;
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
                Some(Place::Worn(_) | Place::Held(_)) | None => {}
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

    /// Every item of `perishable`, those that something may destroy, that is somewhere to be seen,
    /// as it is now. None while nobody is there to see it.
    pub(crate) fn noted(
        &self,
        perishable: impl FnOnce(&EcsrWorld) -> Vec<Serial>,
    ) -> Vec<Perishable> {
        if self.serial_to_session.is_empty() {
            return Vec::new();
        }
        let note = |item| {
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
        let items = perishable(&self.world);
        items.into_iter().filter_map(note).collect()
    }

    /// Where clients show `item`, whose chain of containers ends at `root`; `None` for one that is
    /// nowhere.
    pub(crate) fn place_of(&self, item: Serial, root: ItemRoot) -> Option<Place> {
        match root {
            ItemRoot::Ground {
                item: top,
                facet,
                pos,
            } if top == item => Some(Place::Ground(facet, pos)),
            ItemRoot::Worn { item: top, mobile } if top == item => Some(Place::Worn(mobile)),
            _ => match (self.world.contained_item(item), root) {
                (Ok(contained), _) => Some(Place::Inside(contained.container)),
                (Err(_), ItemRoot::Held { mobile }) => Some(Place::Held(mobile)),
                (Err(_), _) => None,
            },
        }
    }

    /// Takes `item`, which is gone from `place`, off the screens that showed it there.
    pub(crate) async fn take_off_screens(&mut self, item: Serial, place: Place) {
        match place {
            Place::Ground(facet, pos) => self.remove_ground_item_from_view(facet, pos, item).await,
            Place::Worn(wearer) => {
                if let Ok(wearer) = self.world.mobile_snapshot(wearer) {
                    self.remove_from_viewers_of(&wearer, item).await;
                }
            }
            // The client keeps drawing it on the cursor until it is told that the drag is over.
            // `0x27` would put it back where it was lifted.
            Place::Held(holder) => {
                if let Some(&session) = self.serial_to_session.get(&holder)
                    && self
                        .sessions
                        .get(&session)
                        .is_none_or(|state| state.client_version.container_grid_lines())
                {
                    self.send_packet(session, ServerPacket::DropAck).await;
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
