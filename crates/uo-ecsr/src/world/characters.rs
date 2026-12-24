//! Player characters (RFC-0012): spawning, logging in and out, deleting.

use super::*;

impl EcsrWorld {
    /// Deletes an offline player character with everything it wears and carries.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a player character or is online.
    pub fn delete_character(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        let character = self
            .player_character(mobile)
            .ok_or(EcsrError::UnknownSerial(mobile))?;
        if character.online {
            return Err(EcsrError::CharacterOnline(mobile));
        }
        if self.mount_of(mobile).is_some() {
            self.dismount(mobile)?;
        }
        self.sell_stabled_pets_of(mobile)?;
        self.despawn_with_worn(mobile)
    }

    /// A guest's mobile leaves the world for good (`GameCommand::LeaveWorld`): off its mount,
    /// which stays behind on its tile, then despawned with everything it wears, contents
    /// first, so nothing it carried is left in the world with nowhere to be.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn leave_world(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        self.require_mobile(mobile)?;
        if self.mount_of(mobile).is_some() {
            self.dismount(mobile)?;
        }
        self.sell_stabled_pets_of(mobile)?;
        self.despawn_with_worn(mobile)
    }

    /// Spawns a new player character of `account` in `slot`, offline at `pos`: it is saved and
    /// logged like any mobile, and appears once [`Self::set_character_online`] brings it in.
    pub fn spawn_character(
        &mut self,
        account: u64,
        slot: u8,
        name: impl Into<String>,
        facet: Facet,
        pos: Point3D,
    ) -> Result<Serial, EcsrError> {
        let serial = self.spawn_mobile(name, Some("Human"), facet, pos, None)?;
        let id = self.lookup_id(serial)?;
        self.set_component(
            serial,
            id,
            SnapshotComponent::PlayerCharacter(PlayerCharacter {
                account,
                slot,
                online: false,
            }),
        );
        Ok(serial)
    }

    /// Brings a player character into the world (`online`) or takes it out. Going offline
    /// first rolls back a drag in progress, so nothing stays on its cursor.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a player character.
    pub fn set_character_online(&mut self, mobile: Serial, online: bool) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let character = self
            .world
            .entity_from_id(id)
            .try_get::<&PlayerCharacter>(|c| *c)
            .ok_or(EcsrError::UnknownSerial(mobile))?;
        if !online && self.held_item(mobile).is_some() {
            self.rollback_held_item(mobile)?;
        }
        if !online {
            self.end_holds_of(mobile);
        }
        if character.online != online {
            self.set_component(
                mobile,
                id,
                SnapshotComponent::PlayerCharacter(PlayerCharacter {
                    online,
                    ..character
                }),
            );
        }
        Ok(())
    }

    /// The account binding of `mobile`, if it is a player character.
    #[must_use]
    pub fn player_character(&self, mobile: Serial) -> Option<PlayerCharacter> {
        let id = self.by_serial.get(&mobile).copied()?;
        self.world
            .entity_from_id(id)
            .try_get::<&PlayerCharacter>(|c| *c)
    }

    /// Every player character, sorted by serial.
    #[must_use]
    pub fn characters(&self) -> Vec<(Serial, PlayerCharacter)> {
        let mut out = Vec::new();
        self.queries
            .characters
            .each(|(serial, character)| out.push((serial.0, *character)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// The characters of `account` as `(slot, serial)`, sorted by slot then serial.
    #[must_use]
    pub fn characters_of(&self, account: u64) -> Vec<(u8, Serial)> {
        let mut out: Vec<(u8, Serial)> = self
            .characters()
            .into_iter()
            .filter(|(_, c)| c.account == account)
            .map(|(serial, c)| (c.slot, serial))
            .collect();
        out.sort_unstable();
        out
    }
}
