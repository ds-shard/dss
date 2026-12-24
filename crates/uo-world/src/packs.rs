//! Pack animals' packs (RFC-0033 §1: Rafdonia's beasts of burden; an RFC-0032 follow-up).
//!
//! A tamed pack horse or pack llama carries a backpack of its own, made the first time its
//! master needs it. Its master double-clicks it within reach to open the pack, drops things
//! on it or into the open pack, and takes them out again; nobody else can. The pack holds up
//! to [`PACK_MAX_WEIGHT`] stones (ModernUO's `StrongBackpack`), and what is in it weighs
//! nothing on its master. When the animal dies, the pack goes into its corpse like anything
//! a creature wears.

use uo_ecsr::DropTarget;
use uo_net::SessionId;
use uo_types::{Layer, Serial};

use crate::ITEM_REACH;
use crate::state::ShardState;

/// The most stones a pack animal's pack holds (ModernUO `StrongBackpack.MaxWeight`).
pub(crate) const PACK_MAX_WEIGHT: u32 = 1_600;

/// Whether a creature of `body` carries a pack: the pack horse and the pack llama.
pub(crate) const fn is_pack_animal(body: u16) -> bool {
    matches!(body, 0x0123 | 0x0124)
}

impl ShardState {
    /// Whether `animal` is a living pack animal that `master` controls, within reach of it, and
    /// `master` is on its feet: whoever lies knocked out has no hand in the pack (RFC-0043 §3).
    pub(crate) fn carries_for(&self, master: Serial, animal: Serial) -> bool {
        self.carries_within(master, animal, ITEM_REACH)
    }

    /// [`Self::carries_for`] with the animal `range` tiles away at most.
    pub(crate) fn carries_within(&self, master: Serial, animal: Serial, range: u16) -> bool {
        let (Ok(me), Ok(it)) = (
            self.world.mobile_snapshot(master),
            self.world.mobile_snapshot(animal),
        ) else {
            return false;
        };
        is_pack_animal(it.body)
            && self.world.controlled_by(animal) == Some(master)
            && self.world.dead(master).is_none()
            && self.world.downed(master).is_none()
            && self.world.dead(animal).is_none()
            && me.facet == it.facet
            && me.pos.chebyshev_distance(it.pos) <= range
    }

    /// The pack `animal` wears, given to it first if it has none.
    pub(crate) fn pack_of(&mut self, animal: Serial) -> Option<Serial> {
        self.ensure_backpack(animal);
        self.world
            .worn_items(animal)
            .ok()?
            .into_iter()
            .find(|worn| worn.layer == Layer::Backpack)
            .map(|worn| worn.serial)
    }

    /// `own` double-clicked the mobile `target` (`0x06`): opens its pack when it is `own`'s pack
    /// animal in reach. Returns whether the click was about a pack.
    pub(crate) async fn try_open_pack(
        &mut self,
        session: SessionId,
        own: Serial,
        target: Serial,
    ) -> bool {
        let Ok(it) = self.world.mobile_snapshot(target) else {
            return false;
        };
        if !is_pack_animal(it.body) || self.world.controlled_by(target) != Some(own) {
            return false;
        }
        if self.refuse_the_fallen(session).await {
            return true;
        }
        if !self.carries_for(own, target) {
            self.tell(session, "That is too far away.").await;
            return true;
        }
        if let Some(pack) = self.pack_of(target) {
            self.open_container(session, pack).await;
        }
        true
    }

    /// Where a drop on `own`'s pack animal `animal` puts the held item: into its pack.
    pub(crate) fn pack_drop_target(&mut self, own: Serial, animal: Serial) -> Option<DropTarget> {
        if !self.carries_for(own, animal) {
            return None;
        }
        Some(DropTarget::Container {
            container: self.pack_of(animal)?,
            pos: None,
        })
    }
}
