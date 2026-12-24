//! Skills and stats (RFC-0015): values, locks and gains.

use super::*;

impl EcsrWorld {
    /// Sets a mobile's own [`Skills`], over its prefab's.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_skills(&mut self, mobile: Serial, skills: Skills) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        self.set_component(mobile, id, SnapshotComponent::Skills(Box::new(skills)));
        Ok(())
    }

    /// Reads a mobile's [`Skills`]: its own, else its prefab's, else empty (every skill at `0.0`).
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn skills_of(&self, mobile: Serial) -> Result<Skills, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Skills>(|s| s.clone()).unwrap_or_default())
    }

    /// Sets which way one of a mobile's skills may move (RFC-0046).
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_skill_lock(
        &mut self,
        mobile: Serial,
        skill: u16,
        lock: SkillLock,
    ) -> Result<(), EcsrError> {
        let mut skills = self.skills_of(mobile)?;
        skills.set_lock(skill, lock);
        self.set_skills(mobile, skills)
    }

    /// Has `mobile`'s skill `skill` gain `amount` tenths from use, by [`Skills::gain`]
    /// (RFC-0046). Returns whether any skill moved.
    ///
    /// # Errors
    ///
    /// Returns [`EcsrError::Dead`] for a ghost, or an error if `mobile` is not a mobile in this
    /// world.
    pub fn gain_skill(
        &mut self,
        mobile: Serial,
        skill: u16,
        amount: u16,
        lower: bool,
        tick: u64,
    ) -> Result<bool, EcsrError> {
        let skills = self.skills_of(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        match skills.gain(skill, amount, lower, tick) {
            Some(next) => self.set_skills(mobile, next).map(|()| true),
            None => Ok(false),
        }
    }

    /// Softens unused mastery in `mobile`'s skill `skill` toward `floor`, by [`Skills::decay`]
    /// (RFC-0046). Returns whether the skill moved.
    ///
    /// # Errors
    ///
    /// Returns [`EcsrError::Dead`] for a ghost, or an error if `mobile` is not a mobile in this
    /// world.
    pub fn decay_skill(
        &mut self,
        mobile: Serial,
        skill: u16,
        amount: u16,
        floor: u16,
        tick: u64,
    ) -> Result<bool, EcsrError> {
        let skills = self.skills_of(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        match skills.decay(skill, amount, floor, tick) {
            Some(next) => self.set_skills(mobile, next).map(|()| true),
            None => Ok(false),
        }
    }

    /// The locks of `mobile`'s Str, Dex and Int: its own [`StatLocks`], else its prefab's, else
    /// every stat free to rise.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn stat_locks_of(&self, mobile: Serial) -> Result<[SkillLock; 3], EcsrError> {
        let id = self.require_mobile(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view
            .try_get::<&StatLocks>(|locks| locks.0)
            .unwrap_or_default())
    }

    /// Sets the lock of `mobile`'s `stat`, as the status gump's arrow does.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_stat_lock(
        &mut self,
        mobile: Serial,
        stat: Stat,
        lock: SkillLock,
    ) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let locks = StatLocks(self.stat_locks_of(mobile)?).with(stat, lock);
        self.set_component(mobile, id, SnapshotComponent::StatLocks(locks));
        Ok(())
    }

    /// Has `mobile`'s `stat` gain a point, with [`Stats::gain`] and its
    /// [`Self::stat_locks_of`], and tells whether its stats changed.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world or is dead.
    pub fn gain_stat(
        &mut self,
        mobile: Serial,
        stat: Stat,
        atrophy: bool,
    ) -> Result<bool, EcsrError> {
        self.require_mobile(mobile)?;
        let stats = self.stats_of(mobile)?.unwrap_or_default();
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        match stats.gain(stat, atrophy, self.stat_locks_of(mobile)?) {
            Some(next) => self.set_stats(mobile, next).map(|()| true),
            None => Ok(false),
        }
    }
}
