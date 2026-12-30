//! What a player asks the shard about its explorer (RFC-0033 §3.1, §6.3), by typing a word after a
//! `[`: `[progresso`, `[bestiario`, `[epitafios`, `[boatos`
//! (`hearsay.rs`) and `[labirinto` (`guide.rs`). Only the one who asks sees
//! the question and the answer: a window on a client that draws them (`windows.rs`, `sheets.rs`),
//! system messages on any other, or when there is nothing to show.

use uo_ecsr::{Epitaph, EssenceColor, ExplorerProgress, xp_for_level};
use uo_types::{Facet, Serial};

use crate::state::ShardState;
use crate::windows::Window;
use crate::words;

/// What the bestiary says of a species.
pub(crate) struct Page {
    pub(crate) name: String,
    /// The grade and colour of its essence.
    pub(crate) grade: u8,
    pub(crate) color: EssenceColor,
    pub(crate) hits: u16,
    /// Least and most a blow deals before skill and strength.
    pub(crate) damage: [u16; 2],
    /// Magic stones in its corpse, fewest and most.
    pub(crate) stones: [u16; 2],
}

pub(crate) const fn color_name(color: EssenceColor) -> &'static str {
    match color {
        EssenceColor::White => "white",
        EssenceColor::Yellow => "yellow",
        EssenceColor::Red => "red",
        EssenceColor::Green => "green",
        EssenceColor::Black => "black",
        EssenceColor::Blue => "blue",
        EssenceColor::Rainbow => "rainbow",
    }
}

impl Page {
    /// The page as its reader is shown it, with `kills` of its own.
    fn text(&self, kills: u32) -> String {
        let [least, most] = self.damage;
        let mut text = format!(
            "{}: grade {}, {} hits, strikes for {least} to {most}. Its essence is {}",
            self.name,
            self.grade,
            self.hits,
            color_name(self.color)
        );
        let [fewest, most] = self.stones;
        if most > 0 {
            text += &format!(", and its body holds {fewest} to {most} magic stones");
        }
        text += &match kills {
            0 => ". You have killed none: your account knows it.".to_string(),
            1 => ". You have killed one.".to_string(),
            _ => format!(". You have killed {kills}."),
        };
        text
    }
}

/// Where `facet` is, as an epitaph tells it.
pub(crate) fn place(facet: Facet) -> String {
    (1..=u8::MAX)
        .map_while(|floor| uo_ecsr::floor_facet(floor).map(|there| (floor, there)))
        .find(|(_, there)| *there == facet)
        .map_or_else(
            || "outside the Labyrinth".to_string(),
            |(floor, _)| format!("on floor {floor} of the Labyrinth"),
        )
}

/// The window `text` asks for, if it is one of the questions of this file.
pub(crate) fn window_asked(text: &str) -> Option<Window> {
    let word = words::plain(text.trim().strip_prefix('[')?);
    match word.as_str() {
        "progresso" | "progress" => Some(Window::Progress),
        "bestiario" | "bestiary" => Some(Window::Bestiary),
        "epitafios" | "epitaphs" => Some(Window::Epitaphs),
        "labirinto" | "labyrinth" => Some(Window::Labyrinth),
        "boatos" | "tales" => Some(Window::Tales),
        _ => None,
    }
}

impl ShardState {
    /// Shows `window` to the player of `explorer`: drawn, or told in lines where its client draws
    /// none or there is nothing to show.
    pub(crate) async fn show(&mut self, explorer: Serial, window: Window) {
        if self.open_window(explorer, window).await {
            return;
        }
        let lines = match window {
            Window::Progress => self.progress_lines(explorer),
            Window::Bestiary => self.bestiary_lines(explorer),
            Window::Epitaphs => self.epitaph_lines(explorer),
            Window::Labyrinth => self.hour_lines(explorer),
            Window::Tales => self.tale_lines(explorer),
            Window::Replay => return self.tell_replay(explorer).await,
        };
        for line in lines {
            self.tell_mobile(explorer, &line).await;
        }
    }

    fn hour_lines(&self, explorer: Serial) -> Vec<String> {
        let place = self.world.mobile_snapshot(explorer);
        let hour = place
            .ok()
            .and_then(|me| self.labyrinth_hour(me.facet))
            .map(|(hour, _)| hour);
        vec![hour.unwrap_or_else(|| "No Labyrinth opens here.".to_string())]
    }

    fn progress_lines(&self, explorer: Serial) -> Vec<String> {
        if !self.world.is_explorer(explorer) {
            return vec!["You are not an explorer.".to_string()];
        }
        let now = self
            .world
            .explorer_progress(explorer)
            .unwrap_or(ExplorerProgress::NEW);
        let essences = self.world.held_essences(explorer).map_or(0, |e| e.len());
        let level = match now.level.checked_add(1) {
            Some(next) => format!(
                "Level {}, {} experience; level {next} at {}.",
                now.level,
                now.xp,
                xp_for_level(next)
            ),
            None => format!("Level {}, {} experience.", now.level, now.xp),
        };
        vec![
            level,
            format!(
                "Essences: {essences} of {}. Soul power: {} of {}.",
                now.level, now.soul_power, now.soul_power_max
            ),
            format!(
                "Falls you would survive: {} of {}. Cycles entered: {}, the last {} without a fall.",
                now.knockout_charges,
                now.knockout_max,
                now.cycles_entered,
                now.cycles_unfallen()
            ),
        ]
    }

    pub(crate) fn bestiary_lines(&self, explorer: Serial) -> Vec<String> {
        let known = self.known_species(explorer).into_iter();
        let pages: Vec<String> = known.map(|(page, kills)| page.text(kills)).collect();
        if pages.is_empty() {
            return vec!["Your bestiary is empty: kill a creature of the Labyrinth.".to_string()];
        }
        pages
    }

    /// The species `explorer` knows that the bestiary has a page of, with its own kills of each.
    pub(crate) fn known_species(&self, explorer: Serial) -> Vec<(Page, u32)> {
        let known = self.world.species_known_to(explorer).into_iter();
        let pages = known.filter_map(|species| {
            let page = self.config.content.catalog.page(&species)?;
            let kills = self.world.species_kills(explorer, &species).unwrap_or(0);
            Some((page, kills))
        });
        pages.collect()
    }

    /// The epitaphs of the account that plays `explorer`, the first to die first.
    pub(crate) fn epitaphs_known_to(&self, explorer: Serial) -> Vec<Epitaph> {
        let account = self.world.player_character(explorer).map(|c| c.account);
        let epitaphs = account.map_or_else(Vec::new, |account| self.world.epitaphs_of(account));
        epitaphs.into_iter().map(|(_, epitaph)| epitaph).collect()
    }

    fn epitaph_lines(&self, explorer: Serial) -> Vec<String> {
        let epitaphs = self.epitaphs_known_to(explorer);
        if epitaphs.is_empty() {
            return vec!["No explorer of your account has died for good.".to_string()];
        }
        let lines = epitaphs.into_iter().map(|epitaph| {
            let cycles = match epitaph.cycles_entered {
                1 => "1 cycle".to_string(),
                n => format!("{n} cycles"),
            };
            let by = epitaph
                .killer
                .map_or_else(String::new, |by| format!(", to {by}"));
            format!(
                "{}, level {}, {cycles} of the Labyrinth. Fell for the last time {}{by}.",
                epitaph.name,
                epitaph.level,
                place(epitaph.facet)
            )
        });
        lines.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_says_what_it_knows() {
        let mut page = Page {
            name: "a goblin".to_string(),
            grade: 9,
            color: EssenceColor::Green,
            hits: 40,
            damage: [3, 7],
            stones: [1, 3],
        };
        assert_eq!(
            page.text(12),
            "a goblin: grade 9, 40 hits, strikes for 3 to 7. Its essence is green, and its body \
             holds 1 to 3 magic stones. You have killed 12."
        );
        page.stones = [0, 0];
        let known = "Its essence is green. You have killed none: your account knows it.";
        assert!(page.text(0).ends_with(known), "{}", page.text(0));
    }

    #[test]
    fn an_epitaph_says_the_floor() {
        assert_eq!(place(Facet::Felucca), "outside the Labyrinth");
        let floor2 = uo_ecsr::floor_facet(2).map(place);
        assert_eq!(floor2.as_deref(), Some("on floor 2 of the Labyrinth"));
    }
}
