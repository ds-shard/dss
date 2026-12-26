//! The stablemaster and pets' names (RFC-0032 §5 and §6).
//!
//! A player says "stable" near a stablemaster and picks one of its pets near them both: for
//! [`STABLE_FEE`] magic stones the animal goes into the stable, off the land and out of its
//! master's followers, until its master says "claim" (every pet it can lead) or "claim" and a name
//! to the same stablemaster. Another one only says who has it. A pet's name is what its master
//! types on its health bar (`0x75`).
//!
//! The words, the rules and the number of stalls are ModernUO's (`AnimalTrainer`); its price is
//! 30 gold, and the plaza of Rafdonia takes magic stones. The price is provisional.

use uo_ecsr::GameCommand;
use uo_net::SessionId;
use uo_protocol::{RenameRequest, ServerPacket, TargetFlags};
use uo_types::Serial;

use crate::npcs::{self, NpcRole};
use crate::state::ShardState;
use crate::taming::MAX_FOLLOWERS;
use crate::targeting::{Picked, Purpose};
use crate::words::{self, Word};
use crate::{healing, pets, taming};

/// How near a stablemaster a player must be, to ask and to hand the animal over.
pub(crate) const STABLEMASTER_RANGE: u16 = 4;
/// How near the stablemaster the animal must be (ModernUO `StableTarget`, 12 tiles).
pub(crate) const PET_RANGE: u16 = 12;
/// How near its master a pet must be to be named (ModernUO `RenameRequests`, 12 tiles).
pub(crate) const RENAME_RANGE: u16 = 12;
/// Magic stones for one animal, however long it stays.
pub(crate) const STABLE_FEE: u32 = 2;

/// How many animals a master with these skills, in tenths, may leave in stables (ModernUO
/// `AnimalTrainer.GetMaxStabled`): 2 to 5 by the sum of the three, and one more for each at 100.
fn stalls(taming: u16, lore: u16, veterinary: u16) -> usize {
    let by_sum = match u32::from(taming) + u32::from(lore) + u32::from(veterinary) {
        2_400.. => 5,
        2_000.. => 4,
        1_600.. => 3,
        _ => 2,
    };
    let mastered = |skill: u16| usize::from(skill.saturating_sub(900) / 100);
    by_sum + mastered(taming) + mastered(lore) + mastered(veterinary)
}

/// How a line may name all the animals one left, as [`words::plain`] writes it.
const ANIMALS: &[&str] = &[
    "animal", "animais", "bicho", "bichos", "pet", "pets", "animals", "them", "back",
];

impl ShardState {
    /// "guardar" or "buscar" said near a stablemaster.
    pub(crate) async fn hear_stablemaster(
        &mut self,
        session: SessionId,
        master: Serial,
        text: &str,
    ) {
        let (stable, claim) = (
            words::says(text, Word::Stable),
            words::says(text, Word::Claim),
        );
        if !stable && !claim {
            return;
        }
        let Some(keeper) = self.stablemaster_by(master) else {
            return;
        };
        if words::asks(text) {
            let price = format!(
                "I keep an animal for {STABLE_FEE} magic stones, however long. Say \"stable\" to \
                 leave one and \"claim\" to take thine back."
            );
            self.npc_say(keeper, &price).await;
        } else if stable {
            self.ask_target(session, Purpose::Stable, TargetFlags::Neutral, false)
                .await;
            self.npc_say(keeper, "Which animal wouldst thou like to stable here?")
                .await;
        } else {
            // "buscar o Rex" names the pet; "quero buscar meus animais" asks for all of them.
            let named = words::named_after(text, Word::Claim)
                .filter(|_| !words::only_says(text, Word::Claim, ANIMALS));
            self.claim_pets(master, keeper, named.as_deref()).await;
        }
    }

    /// The `0x6C` pick for [`Purpose::Stable`].
    pub(crate) async fn stable_target(&mut self, session: SessionId, picked: Picked) {
        let Some(&master) = self.session_to_serial.get(&session) else {
            return;
        };
        let Some(keeper) = self.stablemaster_by(master) else {
            self.system_message(session, "The stablemaster cannot take it from you there.")
                .await;
            return;
        };
        let answer = match picked {
            Picked::Object(pet) => self.take_in(master, pet, keeper).await,
            Picked::Ground { .. } => "You can't stable that!".to_string(),
        };
        self.npc_say(keeper, &answer).await;
    }

    /// `keeper` takes in `pet` for `master`, if it can. Returns what it answers.
    async fn take_in(&mut self, master: Serial, pet: Serial, keeper: Serial) -> String {
        let refusal = |why: &str| why.to_string();
        let (Ok(it), Ok(them)) = (
            self.world.mobile_snapshot(pet),
            self.world.mobile_snapshot(keeper),
        ) else {
            return refusal("You can't stable that!");
        };
        match self.world.controlled_by(pet) {
            Some(owner) if owner == master => {}
            Some(_) => return refusal("You do not own that pet!"),
            None if self.world.player_character(pet).is_some() => {
                return refusal("HA HA HA! Sorry, I am not an inn.");
            }
            None => return refusal("You can't stable that!"),
        }
        if self.world.dead(pet).is_some() {
            return refusal("Living pets only, please.");
        }
        if self.world.put_away(pet)
            || it.facet != them.facet
            || it.pos.chebyshev_distance(them.pos) > PET_RANGE
        {
            return refusal("Bring it here first.");
        }
        if self.world.pet_is_loaded(pet) {
            return refusal("You need to unload your pet.");
        }
        if self.world.combatant(pet).is_some() {
            return refusal("I'm sorry. Your pet seems to be busy.");
        }
        if self.world.stabled_pets_of(master).len() >= self.stalls_of(master) {
            return refusal("You have too many pets in the stables!");
        }
        let stones = self.stones_for(master, STABLE_FEE);
        if stones.amount < STABLE_FEE {
            return format!("I ask {STABLE_FEE} magic stones to keep an animal for thee.");
        }
        let viewers = self.sessions_near(&it);
        let stable = GameCommand::StablePet {
            master,
            pet,
            keeper,
            cost_stones: STABLE_FEE,
            paid: stones.paid.clone(),
        };
        if self.apply_command(stable).is_err() {
            return refusal("You can't stable that!");
        }
        for session in viewers {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: pet })
                .await;
        }
        self.show_stones_paid(master, &stones).await;
        "Very well, thy pet is stabled. Thou mayst recover it by saying 'claim' to me.".to_string()
    }

    /// `master` takes back the pets it left with `keeper`, or those of them answering to `named`,
    /// as many as it can lead. Of the ones left elsewhere, `keeper` says who has them.
    async fn claim_pets(&mut self, master: Serial, keeper: Serial, named: Option<&str>) {
        let stabled = self.world.stabled_pets_of(master);
        if stabled.is_empty() {
            self.npc_say(
                keeper,
                "But I have no animals stabled with me at the moment!",
            )
            .await;
            return;
        }
        let mut claimed = false;
        let mut found = false;
        let mut elsewhere = Vec::new();
        for pet in stabled {
            let name = self.world.entity_name(pet).unwrap_or_default();
            if named.is_some_and(|called| !pets::answers_to(&name, called)) {
                continue;
            }
            found = true;
            if let Some(other) = self.kept_elsewhere(pet, keeper) {
                elsewhere.push(format!("{name} is with {other}. Claim it there."));
                continue;
            }
            if self.world.followers_of(master).len() >= MAX_FOLLOWERS {
                let left =
                    format!("{name} remained in the stables because you have too many followers.");
                self.npc_say(keeper, &left).await;
                continue;
            }
            if self
                .apply_command(GameCommand::ClaimPet { master, pet })
                .is_err()
            {
                continue;
            }
            claimed = true;
            if let Ok(it) = self.world.mobile_snapshot(pet) {
                for session in self.sessions_seeing(&it) {
                    self.send_mobile_incoming(session, pet).await;
                }
            }
        }
        for whereabouts in elsewhere {
            self.npc_say(keeper, &whereabouts).await;
        }
        if claimed {
            self.npc_say(keeper, "Here you go... and good day to you!")
                .await;
        } else if !found {
            self.npc_say(keeper, "I keep no animal of thine by that name.")
                .await;
        }
    }

    /// The name of the stablemaster other than `keeper` who has `pet`. `None` too when whoever took
    /// it in is a stablemaster no longer, as after a change of the shard's people: any other gives
    /// it back then, or nobody ever would.
    fn kept_elsewhere(&self, pet: Serial, keeper: Serial) -> Option<String> {
        let other = self.world.stabled_by(pet).filter(|&by| by != keeper)?;
        let post = npcs::rule_of(&self.world, &self.config.npcs, other)?;
        (post.role == Some(NpcRole::Stablemaster)).then(|| post.name.clone())
    }

    /// `0x75`: the player typed a new name on a pet's health bar. Whoever sees the pet is sent
    /// its status, which carries the name.
    pub(crate) async fn handle_rename(&mut self, session: SessionId, asked: RenameRequest) {
        let Some(&master) = self.session_to_serial.get(&session) else {
            return;
        };
        let RenameRequest { serial: pet, name } = asked;
        let (Ok(me), Ok(it)) = (
            self.world.mobile_snapshot(master),
            self.world.mobile_snapshot(pet),
        ) else {
            return;
        };
        if self.world.controlled_by(pet) != Some(master)
            || self.world.put_away(pet)
            || me.facet != it.facet
            || me.pos.chebyshev_distance(it.pos) > RENAME_RANGE
            || self.refuse_the_fallen(session).await
        {
            return;
        }
        let name = name.trim().to_string();
        let rename = GameCommand::RenamePet {
            master,
            pet,
            name: name.clone(),
        };
        if !uo_ecsr::is_pet_name(&name) || self.apply_command(rename).is_err() {
            let letters = uo_ecsr::PET_NAME_MAX;
            let why = format!("That name is unacceptable: a pet's is 1 to {letters} letters.");
            self.system_message(session, &why).await;
            // The health bar still shows what the player typed.
            self.send_status(session, master, pet).await;
            return;
        }
        for viewer in self.sessions_seeing(&it) {
            if let Some(&own) = self.session_to_serial.get(&viewer) {
                self.send_status(viewer, own, pet).await;
            }
        }
        let told = format!("Pet {} renamed to {name}.", it.name);
        self.system_message(session, &told).await;
    }

    /// The stablemaster nearest to `mobile`, which is alive and on its feet, if one is in reach.
    fn stablemaster_by(&self, mobile: Serial) -> Option<Serial> {
        if self.world.dead(mobile).is_some() || self.world.downed(mobile).is_some() {
            return None;
        }
        let me = self.world.mobile_snapshot(mobile).ok()?;
        npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Stablemaster,
            me.facet,
            me.pos,
            STABLEMASTER_RANGE,
        )
        .first()
        .copied()
    }

    /// How many animals `master` may leave in stables.
    fn stalls_of(&self, master: Serial) -> usize {
        let of = |skill| crate::gains::effective(&self.world, master, skill);
        stalls(
            of(taming::ANIMAL_TAMING),
            of(healing::ANIMAL_LORE),
            of(healing::VETERINARY),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stalls_grow_with_the_three_animal_skills() {
        for (skills, expected) in [
            ((0, 0, 0), 2),
            ((800, 799, 0), 2),
            ((800, 800, 0), 3),
            ((999, 999, 2), 4),
            ((1_000, 999, 1), 5),
            ((800, 800, 800), 5),
            ((1_000, 1_000, 1_000), 8),
        ] {
            let (taming, lore, veterinary) = skills;
            assert_eq!(stalls(taming, lore, veterinary), expected, "{skills:?}");
        }
    }
}
