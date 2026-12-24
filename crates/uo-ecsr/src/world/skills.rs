//! Skills and stats (RFC-0015): values, locks and gains.

use super::*;

/// Refuses an id past the catalog ([`uo_types::skill_ids::CATALOG_LEN`]).
fn known(skill: u16) -> Result<(), EcsrError> {
    if skill < uo_types::skill_ids::CATALOG_LEN {
        Ok(())
    } else {
        Err(EcsrError::UnknownSkill(skill))
    }
}

/// Refuses an old record's id past the 58 skills of its era, as that era refused it.
fn old_era(skill: u16) -> Result<(), EcsrError> {
    if uo_types::skill_ids::is_known(skill) {
        Ok(())
    } else {
        Err(EcsrError::UnknownSkill(skill))
    }
}

impl EcsrWorld {
    /// Sets a mobile's own [`Skills`], over its prefab's.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world or a skill's id is past the
    /// catalog.
    pub fn set_skills(&mut self, mobile: Serial, skills: Skills) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        if let Some((skill, _)) = skills
            .iter()
            .find(|&(skill, _)| skill >= uo_types::skill_ids::CATALOG_LEN)
        {
            return Err(EcsrError::UnknownSkill(skill));
        }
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
        Ok(view.try_get::<&Skills>(Clone::clone).unwrap_or_default())
    }

    /// Sets which way one of a mobile's skills may move.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world or no skill has id `skill`. A
    /// lock on an old record's skill ([`uo_types::skill_ids::legacy`]) moves nothing: the
    /// skills are set again as they are, the one fact such a record logged, whose old skills
    /// now read back as none (RFC-0046, skills reset).
    pub fn set_skill_lock(
        &mut self,
        mobile: Serial,
        skill: u16,
        lock: SkillLock,
    ) -> Result<(), EcsrError> {
        if uo_types::skill_ids::is_legacy(skill) {
            old_era(skill)?;
            let skills = self.skills_of(mobile)?;
            return self.set_skills(mobile, skills);
        }
        known(skill)?;
        let mut skills = self.skills_of(mobile)?;
        let mut entry = skills.get(skill).unwrap_or_default();
        entry.lock = lock;
        skills.set(skill, entry);
        self.set_skills(mobile, skills)
    }

    /// Has `mobile`'s skill `skill` gain `amount` tenths from use, by [`Skills::gain`]
    /// (RFC-0015 phase 2). Returns whether any skill moved; a gain the rules turn down (a skill
    /// not set to rise, at its cap, or the total cap with nothing set to fall) changes nothing.
    ///
    /// # Errors
    ///
    /// [`EcsrError::UnknownSkill`] past the catalog, [`EcsrError::Dead`] for a ghost, or an
    /// error if `mobile` is not a mobile in this world. A gain of an old record's skill
    /// ([`uo_types::skill_ids::legacy`]) moves nothing, as a lock on one does.
    pub fn gain_skill(
        &mut self,
        mobile: Serial,
        skill: u16,
        amount: u16,
        lower: bool,
    ) -> Result<bool, EcsrError> {
        if uo_types::skill_ids::is_legacy(skill) {
            old_era(skill)?;
            let skills = self.skills_of(mobile)?;
            if self.dead(mobile).is_some() {
                return Err(EcsrError::Dead(mobile));
            }
            self.set_skills(mobile, skills)?;
            return Ok(false);
        }
        known(skill)?;
        let skills = self.skills_of(mobile)?;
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
