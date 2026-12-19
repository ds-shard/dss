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

    /// Reads a mobile's [`Skills`]: its own, else its prefab's, else every skill at `0.0`.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn skills_of(&self, mobile: Serial) -> Result<Skills, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Skills>(|s| *s).unwrap_or_default())
    }

    /// Sets which way one of a mobile's skills may move.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world or no skill has id `skill`.
    pub fn set_skill_lock(
        &mut self,
        mobile: Serial,
        skill: u8,
        lock: SkillLock,
    ) -> Result<(), EcsrError> {
        let mut skills = self.skills_of(mobile)?;
        let entry = skills
            .0
            .get_mut(usize::from(skill))
            .ok_or(EcsrError::UnknownSkill(skill))?;
        entry.lock = lock;
        self.set_skills(mobile, skills)
    }

    /// Has `mobile`'s skill `skill` gain `amount` tenths from use, by [`Skills::gain`]
    /// (RFC-0015 phase 2). Returns whether any skill moved; a gain the rules turn down (a skill
    /// not set to rise, at its cap, or the total cap with nothing set to fall) changes nothing.
    ///
    /// # Errors
    ///
    /// [`EcsrError::UnknownSkill`] past the last skill, [`EcsrError::Dead`] for a ghost, or an
    /// error if `mobile` is not a mobile in this world.
    pub fn gain_skill(
        &mut self,
        mobile: Serial,
        skill: u8,
        amount: u16,
        lower: bool,
    ) -> Result<bool, EcsrError> {
        let skills = self.skills_of(mobile)?;
        if skills.get(skill).is_none() {
            return Err(EcsrError::UnknownSkill(skill));
        }
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        match skills.gain(skill, amount, lower) {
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
