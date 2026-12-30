//! What the shard's rules know a creature, a townsperson or a collective by (RFC-0053): a
//! [`RuleKey`], never its name. This file reads the keys the configuration gives and hands one,
//! once, to whoever a save from before the keys holds.
//!
//! Such a save says who somebody is only by where it lives, what it looks like and what it is
//! called. So an entity with no key is matched to the rule it lives by when the shard boots, by
//! place and body, and by its name only where two rules share those. Names may have changed in the
//! meantime, and nobody comes twice for it. From then on its key alone says what it is.

use tracing::{info, warn};
use uo_ecsr::{GameCommand, RuleKey, Temper};
use uo_types::Serial;

use crate::creatures::CreatureSpawn;
use crate::state::ShardState;
use crate::{floor1, gossip, npcs, rift, taxes};

/// The key a table of the configuration gives, or what to write in it: `table` is `"creatures"`,
/// `"npcs"` or `"guarded"`, and `name` what the entry is called.
///
/// # Errors
/// The table gives none, or one that is no key.
pub fn required(table: &str, name: &str, key: Option<&str>) -> Result<RuleKey, String> {
    let Some(key) = key else {
        return Err(format!(
            "{table} {name:?}: needs a key, such as key = {:?}: saved worlds know it by that, so \
             the name may change and the key never does",
            suggested(name)
        ));
    };
    RuleKey::new(key).ok_or_else(|| {
        format!(
            "{table} {name:?}: key {key:?} is not 1 to 64 lowercase letters, digits or \
             underscores starting with a letter"
        )
    })
}

/// A key for something called `name`: `"rabbit"` for `"a rabbit"`.
pub(crate) fn suggested(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let words = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !matches!(*word, "" | "a" | "an" | "the"));
    let key = words.collect::<Vec<_>>().join("_");
    match RuleKey::new(&key) {
        Some(_) => key,
        None => "my_key".to_string(),
    }
}

/// The one key of `candidates`, each a rule's key and name: theirs when they all have the same, or
/// that of the only ones called `name`.
fn only_one<'a>(
    candidates: impl Iterator<Item = (&'a RuleKey, &'a str)> + Clone,
    name: &str,
) -> Option<&'a RuleKey> {
    let shared = |mut keys: Box<dyn Iterator<Item = &'a RuleKey> + '_>| {
        let first = keys.next()?;
        keys.all(|key| key == first).then_some(first)
    };
    shared(Box::new(candidates.clone().map(|(key, _)| key))).or_else(|| {
        let namesakes = candidates.filter(|&(_, called)| called == name);
        shared(Box::new(namesakes.map(|(key, _)| key)))
    })
}

impl ShardState {
    /// Gives a key to every creature, townsperson and collective of a save from before the keys,
    /// as the shard boots and before any rule looks for its own. Whoever lives by no rule any more
    /// gets none, as it had none before.
    pub(crate) fn give_rule_keys(&mut self) {
        let mobiles = self.keyless_mobiles();
        let mut given = self.give(mobiles);
        // A town is told by who belongs to it, so its people come first.
        let collectives = self.keyless_collectives();
        given += self.give(collectives);
        if given > 0 {
            info!(
                given,
                "a save from before the rule keys: what it holds got theirs"
            );
        }
    }

    /// Gives each of `found` its key. Returns how many got it.
    fn give(&mut self, found: Vec<(Serial, RuleKey)>) -> usize {
        let mut given = 0;
        for (entity, key) in found {
            match self.apply_command(GameCommand::SetRuleKey {
                entity,
                key: key.clone(),
            }) {
                Ok(_) => given += 1,
                Err(rejection) => warn!(%entity, %key, ?rejection, "rule key not given"),
            }
        }
        given
    }

    /// The creatures and townsfolk with no key, each with the one of the rule it lives by.
    fn keyless_mobiles(&self) -> Vec<(Serial, RuleKey)> {
        let catalog = &self.config.content.catalog;
        let mut citadel = Vec::new();
        if let Some(floor) = uo_ecsr::floor_facet(1) {
            citadel = rift::citadel_rules(catalog, floor);
        }
        let echo = floor1::echo_rules(catalog);
        let rules: Vec<&CreatureSpawn> = self
            .config
            .creatures
            .iter()
            .chain(&citadel)
            .chain(&echo)
            .collect();
        let mut found = Vec::new();
        for (serial, creature) in self.world.creatures() {
            let Ok(mobile) = self.world.mobile_snapshot(serial) else {
                continue;
            };
            if mobile.rule_key.is_some() || creature.temper == Temper::Guard {
                continue;
            }
            let posts = self.config.npcs.iter();
            let posts = posts.filter(|npc| npc.is_the_post_of(&creature, &mobile));
            let lives_by = rules.iter().filter(|rule| {
                (rule.home.x, rule.home.y) == (creature.home.x, creature.home.y)
                    && rule.facet == mobile.facet
                    && rule.body == mobile.body
                    && rule.temper == creature.temper
            });
            let key = only_one(posts.map(|npc| (&npc.key, npc.name.as_str())), &mobile.name)
                .or_else(|| {
                    let rules = lives_by.map(|rule| (&rule.key, rule.name.as_str()));
                    only_one(rules, &mobile.name)
                });
            match key {
                Some(key) => found.push((serial, key.clone())),
                None => warn!(
                    %serial,
                    name = %mobile.name,
                    "a creature of an old save lives by no rule of this shard"
                ),
            }
        }
        found
    }

    /// The Crown and the towns with no key, each with its own.
    fn keyless_collectives(&self) -> Vec<(Serial, RuleKey)> {
        let mut keyless = self.world.collectives();
        keyless.retain(|(serial, _)| self.world.rule_key(*serial).is_none());
        let polities = keyless.iter().filter(|(_, it)| it.kind == taxes::POLITY);
        let polities = polities.count();
        let mut found = Vec::new();
        for (serial, collective) in keyless {
            let name = self.world.entity_name(serial).unwrap_or_default();
            let key = match collective.kind.as_str() {
                // The shard never made another.
                taxes::POLITY if polities == 1 || name == taxes::CROWN => Some(taxes::crown_key()),
                gossip::TOWN => self.town_of_its_people(serial, &name),
                _ => None,
            };
            found.extend(key.map(|key| (serial, key)));
        }
        found
    }

    /// The key of the town `collective`, called `name`, is: the one its people have their posts in.
    fn town_of_its_people(&self, collective: Serial, name: &str) -> Option<RuleKey> {
        let people = npcs::at_their_posts(&self.world, &self.config.npcs);
        let theirs = people.into_iter().filter(|&(who, _)| {
            let belongs = self.world.collectives_of(who);
            belongs.iter().any(|&(town, _)| town == collective)
        });
        let towns: Vec<_> = theirs
            .map(|(_, post)| self.town_of(&self.config.npcs[post]))
            .collect();
        let towns = towns.iter().map(|(key, called)| (key, called.as_str()));
        only_one(towns, name).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_with_no_key_hears_which_to_write() {
        assert_eq!(
            required("creatures", "a rabbit", Some("rabbit")),
            Ok(RuleKey::of("rabbit"))
        );
        for (name, key) in [
            ("a rabbit", "rabbit"),
            ("an elder ghoul", "elder_ghoul"),
            ("The Dimensional Plaza", "dimensional_plaza"),
            ("É", "my_key"),
        ] {
            let why = required("creatures", name, None).err().unwrap_or_default();
            assert!(why.contains(&format!("key = {key:?}")), "{why}");
        }
        for bad in ["", "a rabbit", "Rabbit", "1st", "coração"] {
            assert!(required("npcs", "x", Some(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_name_settles_only_what_place_and_body_leave_open() {
        let (cat, dog) = (RuleKey::of("cat"), RuleKey::of("dog"));
        let one = [(&cat, "um gato")];
        assert_eq!(only_one(one.into_iter(), "a cat"), Some(&cat));
        let twice = [(&cat, "um gato"), (&cat, "outro gato")];
        assert_eq!(only_one(twice.into_iter(), "a cat"), Some(&cat));
        let two = [(&cat, "a cat"), (&dog, "a dog")];
        assert_eq!(only_one(two.into_iter(), "a dog"), Some(&dog));
        assert_eq!(only_one(two.into_iter(), "a fox"), None);
        assert_eq!(only_one([].into_iter(), "a fox"), None);
    }
}
