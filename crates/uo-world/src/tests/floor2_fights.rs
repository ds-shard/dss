//! What the second floor's creatures do to an explorer who has trained (RFC-0033 §3.3): each
//! is a worse foe than the first floor's ghouls, and in each region one of the two species is
//! the greater danger.

use super::floor1_fights::{RINGMAIL, duels};
use super::*;
use crate::{floor1, floor2};

/// The lesser and the greater species of each region.
const REGIONS: [(&str, &str); 4] = [
    ("a goblin swordsman", "a hobgoblin"),
    ("a dire blade wolf", "a sabertooth tiger"),
    ("a skeleton warrior", "an elder ghoul"),
    ("a kobold", "a stone golem"),
];

/// Hits a trained explorer in ringmail loses in its duels against the species called `name`,
/// all of which it must win.
async fn harm(rules: &[CreatureSpawn], name: &str) -> Result<u64, String> {
    let rule = rules.iter().find(|rule| rule.name == name).ok_or(name)?;
    let stats = uo_ecsr::Stats {
        str_val: 90,
        dex_val: 60,
        int_val: 25,
    };
    let went = duels(rule, Some((stats, 700)), &RINGMAIL).await?;
    assert_eq!(went.won, 16, "{name} alone: {went:?}");
    Ok(went.lost)
}

#[tokio::test]
async fn every_region_has_a_danger_and_a_greater_one() -> Result<(), String> {
    let ghoul = harm(
        &floor1::creatures(&crate::Content::test_embedded().catalog),
        "a ghoul",
    )
    .await?;
    let rules = floor2::creatures(&crate::Content::test_embedded().catalog);
    for (lesser, greater) in REGIONS {
        let (less, more) = (harm(&rules, lesser).await?, harm(&rules, greater).await?);
        assert!(less > ghoul, "{lesser}: {less}, a ghoul {ghoul}");
        assert!(more > less, "{greater}: {more}, {lesser}: {less}");
    }
    // The guardian is for a party, and no duel measures it; but it does know how to fight.
    assert!(rules.iter().all(|rule| {
        let stats = rule.stats.as_ref();
        stats.is_some_and(|stats| !stats.skills.is_empty())
    }));
    Ok(())
}
