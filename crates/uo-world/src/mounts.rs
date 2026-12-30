//! Riding a pet (RFC-0032 §4).
//!
//! A living master double-clicks its own horse, llama or ostard within [`MOUNT_RANGE`] to
//! mount it (`Mount`): the mount leaves everyone's view and the rider wears the mount item on
//! layer `0x19`, which ClassicUO draws as the rider on the animal and moves at riding speed.
//! Double-clicking oneself while riding gets off (`Dismount`): the item goes and the mount
//! stands on the rider's tile. A rider who dies falls off first (`EcsrWorld::kill`), and the
//! mount is shown where the rider fell.

use uo_ecsr::{CreatureCmd, GameCommand};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::Serial;

use crate::interactions::{UseTarget, UseTargetHandler};
use crate::state::ShardState;

/// How near, in tiles, a rider must stand to mount.
pub(crate) const MOUNT_RANGE: u16 = 1;

/// Riding is a deed: whoever lies knocked out neither mounts nor gets off.
pub(crate) struct RefuseFallenRider;

impl UseTargetHandler for RefuseFallenRider {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        shard.rides_or_gets_off(it.own, it.target) && shard.refuse_the_fallen(it.session).await
    }
}

/// The rider itself: gets off.
pub(crate) struct GetOff;

impl UseTargetHandler for GetOff {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        it.target == it.own && shard.try_dismount(it.own).await
    }
}

/// An animal in view that can be ridden: its master gets on.
pub(crate) struct GetOn;

impl UseTargetHandler for GetOn {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        it.target != it.own
            && shard.visible_to(it.session, it.target).is_some()
            && shard.try_mount(it.session, it.own, it.target).await
    }
}

impl ShardState {
    /// Whether `own` double-clicking `target` is about riding: its own mount's back, or getting
    /// off it.
    pub(crate) fn rides_or_gets_off(&self, own: Serial, target: Serial) -> bool {
        if target == own {
            return self.world.mount_of(own).is_some();
        }
        self.world.controlled_by(target) == Some(own)
            && self
                .world
                .mobile_snapshot(target)
                .is_ok_and(|it| uo_ecsr::mount_item(it.body).is_some())
    }

    /// `own` double-clicked the mobile `target` (`0x06`): mounts it when it is `own`'s pet that
    /// can be ridden. Returns whether the click was about riding, so the paperdoll does not
    /// open.
    pub(crate) async fn try_mount(
        &mut self,
        session: SessionId,
        own: Serial,
        target: Serial,
    ) -> bool {
        let Ok(it) = self.world.mobile_snapshot(target) else {
            return false;
        };
        if target == own || uo_ecsr::mount_item(it.body).is_none() {
            return false;
        }
        if self.world.dead(own).is_some() {
            self.tell(session, "Os mortos não fazem isso.").await;
            return true;
        }
        if self.world.controlled_by(target) != Some(own) {
            self.tell(session, "Essa montaria não é sua.").await;
            return true;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return true;
        };
        if me.facet != it.facet || me.pos.chebyshev_distance(it.pos) > MOUNT_RANGE {
            self.tell(session, "Isso está longe demais.").await;
            return true;
        }
        if self.world.mount_of(own).is_some() {
            self.tell(session, "Você já está numa montaria.").await;
            return true;
        }
        let viewers = self.sessions_near(&it);
        let Ok(Some(item)) = self.apply_command(GameCommand::Creature(CreatureCmd::Mount {
            rider: own,
            mount: target,
        })) else {
            return true;
        };
        for session in viewers {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: target })
                .await;
        }
        self.show_worn_item(own, item).await;
        true
    }

    /// `own` double-clicked itself (`0x06`): gets off its mount if it rides one. Returns whether
    /// it did.
    pub(crate) async fn try_dismount(&mut self, own: Serial) -> bool {
        let Some(item) = self.mount_item_of(own) else {
            return false;
        };
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return false;
        };
        let viewers = self.sessions_near(&me);
        let Ok(mount) =
            self.apply_command(GameCommand::Creature(CreatureCmd::Dismount { rider: own }))
        else {
            return false;
        };
        self.show_dismounted(&viewers, item, mount).await;
        true
    }

    /// The mount item `rider` wears, if it rides.
    pub(crate) fn mount_item_of(&self, rider: Serial) -> Option<Serial> {
        self.world.mount_of(rider)?;
        self.world
            .equipped_items(rider)
            .ok()?
            .into_iter()
            .find(|&(_, layer)| layer == uo_types::Layer::Mount)
            .map(|(item, _)| item)
    }

    /// Gives a newly created character a tamed, mountable horse standing beside it, logged
    /// through `SpawnCreature` and `Tame` so snapshots and replay keep it without duplicating.
    pub(crate) async fn give_starter_horse(&mut self, mobile: Serial) {
        if !self.config.starter_horse {
            return;
        }
        let Ok(owner) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let plaza = &self.config.content.plaza;
        let Some(birth) = crate::fauna::starter_horse(plaza, owner.facet, owner.pos) else {
            return;
        };
        let Ok(Some(horse)) = self.apply_command(birth) else {
            return;
        };
        if self
            .apply_command(GameCommand::Creature(CreatureCmd::Tame {
                tamer: mobile,
                creature: horse,
            }))
            .is_err()
        {
            return;
        }
        let Ok(horse_snap) = self.world.mobile_snapshot(horse) else {
            return;
        };
        for session in self.sessions_that_could_see(&horse_snap) {
            if self.session_to_serial.get(&session) != Some(&mobile) {
                self.send_mobile_incoming(session, horse).await;
            }
        }
    }

    /// Tells `viewers` a rider got off: the mount item goes, and the mount appears.
    pub(crate) async fn show_dismounted(
        &mut self,
        viewers: &[SessionId],
        item: Serial,
        mount: Option<Serial>,
    ) {
        for &session in viewers {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                .await;
        }
        let Some(mount) = mount else {
            return;
        };
        let Ok(it) = self.world.mobile_snapshot(mount) else {
            return;
        };
        for session in self.sessions_that_could_see(&it) {
            self.send_mobile_incoming(session, mount).await;
        }
    }
}
