//! What the windows on an explorer hold (`windows.rs`, RFC-0033 §8 phase 3): how it stands, the
//! species its account knows, the explorers that died for good and what a fragment stone showed it.
//! The same as `bestiary.rs` and `fragment.rs` say in text, laid out in lines and turned a page at
//! a time.

use uo_ecsr::{ESSENCE_TAMING_MAX, ExplorerProgress, xp_for_level};
use uo_net::SessionId;
use uo_protocol::{UiNode, UiWidget};
use uo_types::Serial;

use crate::bestiary::{color_name, place};
use crate::hearsay::some_of;
use crate::state::ShardState;
use crate::windows::{Page, button, node, text};

/// The buttons that turn a table a page back and on, in any window.
pub(crate) const BACK: u16 = 91;
pub(crate) const ON: u16 = 93;

/// The buttons of the explorer's sheet that answer as `[bestiary`, `[epitaphs` and `[tales` do.
pub(crate) const BESTIARY: u16 = 41;
pub(crate) const EPITAPHS: u16 = 42;
pub(crate) const TALES: u16 = 43;

/// Lines of a table on a page: a window with no more than the table fits on the smallest screen,
/// 480 pixels tall. The explorer's sheet has more above it, and scrolls there once it is full.
const LINES: usize = 8;

/// The page `nth` of a table, or its last: a column for each of `heads`, and under them buttons
/// to turn it when it has more pages than one. Gives how many it has too.
///
/// A column is a widget of its own, so that what it holds stands in line. Its numbers go from
/// 100: a hundred for each column, whose head is the first.
fn table<const COLUMNS: usize>(
    heads: [&str; COLUMNS],
    lines: &[[UiWidget; COLUMNS]],
    nth: u16,
) -> (Vec<UiNode>, u16) {
    let pages = u16::try_from(lines.len().div_ceil(LINES)).unwrap_or(u16::MAX);
    let nth = nth.min(pages.saturating_sub(1));
    let there = lines.iter().skip(usize::from(nth) * LINES).take(LINES);
    let columns = (1..)
        .zip(heads)
        .enumerate()
        .map(|(column, (hundred, head))| {
            let first: u16 = hundred * 100;
            let cells = (first + 2..).zip(there.clone());
            let cells = cells.map(|(id, line)| node(id, line[column].clone()));
            let held = [text(first + 1, head)].into_iter().chain(cells);
            node(first, UiWidget::Column(held.collect()))
        });
    let mut held = vec![node(80, UiWidget::Row(columns.collect()))];
    if pages > 1 {
        let turn = vec![
            button(BACK, "Voltar"),
            text(92, format!("{} de {pages}", nth + 1)),
            button(ON, "Avançar"),
        ];
        held.push(node(90, UiWidget::Row(turn)));
    }
    (held, pages.max(1))
}

/// The page of a window that is a table and no more. `None` when it has no line.
fn only_table<const COLUMNS: usize>(
    heads: [&str; COLUMNS],
    lines: &[[UiWidget; COLUMNS]],
    nth: u16,
) -> Option<Page> {
    if lines.is_empty() {
        return None;
    }
    let (held, pages) = table(heads, lines, nth);
    let root = node(1, UiWidget::Column(held));
    Some(Page { root, pages })
}

fn say(words: impl ToString) -> UiWidget {
    UiWidget::Text(words.to_string())
}

/// A line of a sheet: what it is of, how full it is, and that in numbers.
fn gauge(id: u16, what: String, value: u32, max: u32, numbers: String) -> UiNode {
    let max = max.max(1);
    let value = value.min(max);
    let bar = node(id + 2, UiWidget::Bar { value, max });
    let held = vec![text(id + 1, what), bar, text(id + 3, numbers)];
    node(id, UiWidget::Row(held))
}

impl ShardState {
    /// How `explorer` stands: its level, soul power and falls, and each essence it holds with how
    /// far it is tamed and the word that calls its power. `None` when it is no explorer.
    pub(crate) fn progress_page(&self, explorer: Serial, nth: u16) -> Option<Page> {
        if !self.world.is_explorer(explorer) {
            return None;
        }
        let now = self.world.explorer_progress(explorer);
        let now = now.unwrap_or(ExplorerProgress::NEW);
        let level = format!("Nível {}", now.level);
        let mut held = vec![match now.level.checked_add(1) {
            Some(next) => {
                let (from, to) = (xp_for_level(now.level), xp_for_level(next));
                let numbers = format!("{} de {to} de experiência", now.xp);
                gauge(10, level, now.xp.saturating_sub(from), to - from, numbers)
            }
            None => text(10, format!("{level}, {} de experiência", now.xp)),
        }];
        let (soul, most) = (now.soul_power, now.soul_power_max);
        let numbers = format!("{soul} de {most}");
        let soul_power = "Poder da alma".to_string();
        held.push(gauge(20, soul_power, soul.into(), most.into(), numbers));
        let (falls, most) = (now.knockout_charges, now.knockout_max);
        let falls = format!("Quedas que você ainda aguenta: {falls} de {most}");
        held.push(text(30, falls));
        let (cycles, unfallen) = (now.cycles_entered, now.cycles_unfallen());
        let cycles = format!("Ciclos no Labirinto: {cycles}; seguidos sem cair: {unfallen}");
        held.push(text(31, cycles));

        let known = self.world.species_known_to(explorer);
        let essences = self.world.held_essences(explorer).unwrap_or_default();
        let count = essences.len();
        held.push(text(32, format!("Essências: {count} de {}", now.level)));
        let lines = essences
            .into_iter()
            .enumerate()
            .map(|(slot, (essence, taken))| {
                let kind = self.world.essence_kind(essence);
                // One bought or picked up tells nothing of a creature its account never killed.
                let kind = kind.filter(|kind| known.contains(kind));
                let page = kind.and_then(|kind| self.config.content.catalog.page(&kind));
                let props = self.world.essence_props(essence);
                let (grade, color, power) = props.map_or(("?".to_string(), "?", false), |props| {
                    let power = props.active_ids[0] != 0;
                    (props.grade.to_string(), color_name(props.color), power)
                });
                let tamed = UiWidget::Bar {
                    value: taken.taming_progress.min(ESSENCE_TAMING_MAX).into(),
                    max: ESSENCE_TAMING_MAX.into(),
                };
                // What the player says to use it (`essences.rs`).
                let call = if power {
                    format!("\"essência {slot}\"")
                } else {
                    "nenhum".to_string()
                };
                let of = page.map_or_else(|| "desconhecida".to_string(), |page| page.name);
                [say(of), say(grade), say(color), tamed, say(call)]
            });
        let lines: Vec<_> = lines.collect();
        let mut pages = 1;
        if !lines.is_empty() {
            let heads = ["Criatura", "Grau", "Cor", "Domada", "Poder"];
            let (table, turns) = table(heads, &lines, nth);
            held.extend(table);
            pages = turns;
        }
        let more = vec![
            button(BESTIARY, "Bestiário"),
            button(EPITAPHS, "Epitáfios"),
            button(TALES, "Boatos"),
        ];
        held.push(node(40, UiWidget::Row(more)));
        let root = node(1, UiWidget::Column(held));
        Some(Page { root, pages })
    }

    /// The species `explorer` knows, a line each. `None` while it knows none.
    pub(crate) fn bestiary_page(&self, explorer: Serial, nth: u16) -> Option<Page> {
        let known = self.known_species(explorer).into_iter();
        let lines = known.map(|(page, kills)| {
            let range = |[least, most]: [u16; 2]| match most {
                0 => "nada".to_string(),
                _ if least == most => most.to_string(),
                _ => format!("{least} a {most}"),
            };
            [
                say(page.name),
                say(page.grade),
                say(page.hits),
                say(range(page.damage)),
                say(color_name(page.color)),
                say(range(page.stones)),
                say(kills),
            ]
        });
        let heads = [
            "Espécie",
            "Grau",
            "Vida",
            "Dano",
            "Essência",
            "Pedras",
            "Mortes",
        ];
        only_table(heads, &lines.collect::<Vec<_>>(), nth)
    }

    /// The explorers of the account of `explorer` that are dead for good, a line each. `None`
    /// while there is none.
    pub(crate) fn epitaphs_page(&self, explorer: Serial, nth: u16) -> Option<Page> {
        let dead = self.epitaphs_known_to(explorer).into_iter();
        let lines = dead.map(|dead| {
            [
                say(dead.name),
                say(dead.level),
                say(dead.cycles_entered),
                say(place(dead.facet)),
                say(dead.killer.unwrap_or_else(|| "não se sabe".to_string())),
            ]
        });
        let heads = ["Nome", "Nível", "Ciclos", "Onde caiu", "Quem matou"];
        only_table(heads, &lines.collect::<Vec<_>>(), nth)
    }

    /// The tales `listener` was told, a line each: what is said, who says so and who denies it.
    /// `None` while it was told none.
    pub(crate) fn tales_page(&self, listener: Serial, nth: u16) -> Option<Page> {
        let told = self.tales_told_to(listener).into_iter();
        let lines = told.map(|told| {
            [
                say(told.what),
                say(some_of(&told.said_by, "ninguém")),
                say(some_of(&told.denied_by, "ninguém")),
            ]
        });
        let heads = ["O que dizem", "Quem diz", "Quem nega"];
        only_table(heads, &lines.collect::<Vec<_>>(), nth)
    }

    /// What a fragment stone last showed the player of `session`, a line each, newest first.
    /// `None` before it was shown any.
    pub(crate) fn replay_page(&self, session: SessionId, nth: u16) -> Option<Page> {
        let replay = self.sessions.get(&session)?.replay.as_ref()?;
        let rows = replay.rows(self.tick).into_iter();
        let lines = rows.map(|row| row.map(UiWidget::Text));
        only_table(
            ["Quando", "O que aconteceu"],
            &lines.collect::<Vec<_>>(),
            nth,
        )
    }
}
