//! The tales a player was told, as `[tales` shows them (RFC-0038 §7): on whose word each stands and
//! who denies it. Whether it is true the shard does not say, here or anywhere: that is the player's
//! to make of it.

use std::cmp::Reverse;

use uo_types::Serial;

use crate::gossip::{Tone, line};
use crate::state::ShardState;

/// The most tales `[tales` shows: ten pages of them, the last told first.
const MOST_SHOWN: usize = 80;
/// The most tales told in system messages, where there are no pages to turn.
const MOST_LINES: usize = 8;
/// How many people a tale is said to come from by name. Of the others it says how many.
const NAMED: usize = 3;

/// A tale a player was told.
pub(crate) struct Told {
    /// "Ann murdered Bob."
    pub(crate) what: String,
    /// The names of those who stand by it, the oldest word first.
    pub(crate) said_by: Vec<String>,
    /// Those of whoever denies it, in the same order.
    pub(crate) denied_by: Vec<String>,
}

/// The first of `names`, and how many more there are: "Ann, Bob, Cid and 2 more". `nobody` for
/// none.
pub(crate) fn some_of(names: &[String], nobody: &str) -> String {
    let (first, rest) = names.split_at(names.len().min(NAMED));
    match (first, rest.len()) {
        ([], _) => nobody.to_string(),
        ([one], _) => one.clone(),
        ([most @ .., last], 0) => format!("{} and {last}", most.join(", ")),
        (_, more) => format!("{} and {more} more", first.join(", ")),
    }
}

impl ShardState {
    /// The tales `listener` was told or tells itself, the last it learned something of first.
    pub(crate) fn tales_told_to(&self, listener: Serial) -> Vec<Told> {
        let mut held = self.world.tales_held_by(listener);
        held.sort_unstable_by_key(|&(tale, holding)| (Reverse(holding.since_tick), tale));
        let name = |who: Serial| {
            if who == listener {
                "you".to_string()
            } else {
                let name = self.world.entity_name(who);
                name.unwrap_or_else(|| "somebody".to_string())
            }
        };
        held.into_iter()
            .filter_map(|(tale, holding)| {
                let said = self.world.said(tale)?;
                let about = self.world.entity_name(said.about)?;
                let against = self.world.entity_name(said.against)?;
                let mut words: Vec<_> = holding.words.iter().collect();
                words.sort_unstable_by_key(|word| (word.tick, word.voice));
                let who = |denies: bool| {
                    let words = words.iter().filter(|word| word.denies == denies);
                    words.map(|word| name(word.voice)).collect()
                };
                Some(Told {
                    what: line(said.kind, Tone::Sure, &about, &against),
                    said_by: who(false),
                    denied_by: who(true),
                })
            })
            // Those of somebody who is gone take no place.
            .take(MOST_SHOWN)
            .collect()
    }

    /// [`Self::tales_told_to`] in words, for a client that draws no windows.
    pub(crate) fn tale_lines(&self, listener: Serial) -> Vec<String> {
        let told = self.tales_told_to(listener);
        if told.is_empty() {
            return vec!["Nobody told you any tale.".to_string()];
        }
        let lines = told.into_iter().take(MOST_LINES).map(|told| {
            let said_by = some_of(&told.said_by, "nobody any more");
            let mut line = format!("{} Said by {said_by}.", told.what);
            if !told.denied_by.is_empty() {
                line += &format!(" Denied by {}.", some_of(&told.denied_by, "nobody"));
            }
            line
        });
        lines.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crowd_is_named_in_part() {
        let names: Vec<String> = ["Ann", "Bob", "Cid", "Dee", "Eve"]
            .map(str::to_string)
            .to_vec();
        for (count, reads) in [
            (0, "nobody"),
            (1, "Ann"),
            (2, "Ann and Bob"),
            (3, "Ann, Bob and Cid"),
            (4, "Ann, Bob, Cid and 1 more"),
            (5, "Ann, Bob, Cid and 2 more"),
        ] {
            assert_eq!(some_of(&names[..count], "nobody"), reads);
        }
    }
}
