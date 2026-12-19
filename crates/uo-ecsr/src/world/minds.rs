//! Minds (RFC-0018): which entities think, and at what tier.

use super::*;

impl EcsrWorld {
    // ---- Tiered Minds & Chronicle Items (RFC-0018) ----

    /// Assigns or initializes a [`Mind`] component on `serial` (mobile, collective, or crisis),
    /// preserving any existing `renown` and `last_wake_tick`.
    pub fn assign_mind(
        &mut self,
        serial: Serial,
        tier: MindTier,
        budget: u16,
        plan_due_tick: u64,
    ) -> Result<Mind, EcsrError> {
        let id = self.lookup_id(serial)?;
        let existing = self.world.entity_from_id(id).try_get::<&Mind>(|m| *m);
        let mind = Mind {
            tier,
            plan_due_tick,
            last_wake_tick: existing.map_or(0, |m| m.last_wake_tick),
            budget_remaining: budget,
            renown: existing.map_or(0, |m| m.renown),
        };
        self.set_component(serial, id, SnapshotComponent::Mind(mind));
        Ok(mind)
    }

    /// Updates the [`MindTier`] of an existing [`Mind`] on `serial`.
    pub fn set_mind_tier(&mut self, serial: Serial, new_tier: MindTier) -> Result<Mind, EcsrError> {
        let id = self.lookup_id(serial)?;
        let current = self
            .world
            .entity_from_id(id)
            .try_get::<&Mind>(|m| *m)
            .ok_or(EcsrError::NotAMind(serial))?;
        let next = Mind {
            tier: new_tier,
            ..current
        };
        self.set_component(serial, id, SnapshotComponent::Mind(next));
        Ok(next)
    }

    /// Writes `mind` onto `serial` through the fact-emitting primitive.
    pub fn set_mind(&mut self, serial: Serial, mind: Mind) -> Result<(), EcsrError> {
        let id = self.lookup_id(serial)?;
        self.set_component(serial, id, SnapshotComponent::Mind(mind));
        Ok(())
    }

    /// Reads the [`Mind`] component of `serial`, if it has one.
    pub fn mind(&self, serial: Serial) -> Result<Option<Mind>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self.world.entity_from_id(id).try_get::<&Mind>(|m| *m))
    }

    /// Every entity carrying a [`Mind`], sorted by serial.
    #[must_use]
    pub fn minds(&self) -> Vec<(Serial, Mind)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &Mind)>()
            .build()
            .each(|(serial, mind)| out.push((serial.0, *mind)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }
}
