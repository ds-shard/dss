//! The day of the townsfolk (RFC-0018 §1, layer 2): when each keeps its post, eats and sits with
//! the others at the inn, runs an errand and sleeps.
//!
//! Every ten seconds the scheduler looks up. The hour, a little off for each of them on each
//! day, says how much every [`Shift`] of a [`Routine`] pulls, and [`crate::minds::utility`] turns
//! that into what is worth doing. While a portal to the Labyrinth stands open, the post is worth
//! more than any of it, whatever the hour: explorers come and go then. Rules come first: nobody
//! leaves whoever waits at its post, for
//! up to an hour of the world, and an innkeeper never leaves a guest who rests.
//!
//! Where somebody is changes nothing of what it does for players: it does it wherever it stands,
//! and wakes for it. It says where it goes as it goes, and whoever asks one of the townsfolk
//! "onde está o ferreiro?" is told ([`ShardState::tell_where`]).
//!
//! They walk while a player may see it, by the wander planner, and are simply there otherwise.
//! Either way it takes logged commands, so a replay asks no routine. What each is at is planner
//! state: it is never saved, and after a restart the hour says it again.

use std::collections::BTreeMap;

use serde::Deserialize;
use uo_ecsr::{BLUE_CLOSES_TICKS, GameCommand, RED_CLOSES_TICKS, RED_OPENS_TICKS};
use uo_types::{Facet, Point3D, Serial};

use crate::creatures::{WAKE_RANGE, mix, snapped};
use crate::inn_temple::INN_TEMPLE_RANGE;
use crate::law::is_person;
use crate::minds::utility::{FULL, Reason, weigh};
use crate::npcs::{self, NpcRole, NpcSpawn};
use crate::sky::{days_gone, time_at};
use crate::state::ShardState;
use crate::words::says_one_of;

/// How often the scheduler looks up: ten seconds.
const LOOK_TICKS: u64 = 200;
/// Minutes in a day of the world.
const DAY: u16 = 24 * 60;
/// How long before its hour, and after it, a shift still pulls, in minutes of the world.
const EASE: u16 = 30;
/// How far off the clock somebody may be on a day, in minutes of the world.
const LATE: u16 = 15;
/// What keeping one's post is worth when nobody waits there.
const POST_WORTH: u16 = 500;
/// What it is worth while explorers come and go: more than anything else one is at.
const RUSH_WORTH: u16 = 1_100;
/// How long before a portal opens everybody goes to its post: a minute.
const LEAD: u64 = 1_200;
/// What anything else is worth in its hour.
const SHIFT_WORTH: u16 = 900;
/// What whatever one is at already gains, so that nobody turns back halfway.
const AT_IT: u16 = 100;
/// How near somebody waits for whoever keeps a post, in tiles.
const WAITS: u16 = 3;
/// How long whoever waits keeps somebody at its post: an hour of the world, five minutes.
const HELD_TICKS: u64 = 6_000;
/// How often one who sleeps is seen to: a minute, in looks.
const SNORES: u64 = 6;

/// What one of the townsfolk is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Keeping its post.
    Work,
    /// At home, for one whose post is where it lives.
    Home,
    /// Eating at the inn.
    Eat,
    /// Seeing to something at the shops.
    Errand,
    /// In its own kitchen.
    Cook,
    /// In its own study.
    Read,
    /// Out for a walk, or on its own doorstep.
    Stroll,
    /// Sitting with the others at the inn, where tales go round.
    Company,
    /// Asleep: it neither sees nor hears.
    Sleep,
}

impl Activity {
    /// What it says as it goes.
    const fn farewell(self) -> &'static str {
        match self {
            Self::Work => "De volta ao trabalho!",
            Self::Home => "Vou para casa.",
            Self::Eat => "Hora de comer. Quem precisar de mim me acha na estalagem.",
            Self::Errand => "Vou ali nas lojas e já volto.",
            Self::Cook => "Vou ver a panela.",
            Self::Read => "Vou ler um pouco.",
            Self::Stroll => "Vou tomar um ar.",
            Self::Company => "Por hoje chega. Quem precisar de mim me acha na estalagem.",
            Self::Sleep => "Boa noite, vou dormir. Se for preciso, me acorde.",
        }
    }

    /// Where it is, for whoever asks.
    const fn whereabouts(self) -> &'static str {
        match self {
            Self::Work => "está no posto",
            Self::Home => "está em casa",
            Self::Eat | Self::Company => "está na estalagem",
            Self::Errand => "foi às lojas",
            Self::Cook => "está fazendo comida",
            Self::Read => "está lendo",
            Self::Stroll => "saiu para tomar um ar",
            Self::Sleep => "foi dormir",
        }
    }
}

/// A part of the day somebody spends away from work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shift {
    /// What it does then.
    pub activity: Activity,
    /// From when, in minutes since midnight of the world.
    pub from: u16,
    /// Until when. Before `from`, the next day.
    pub until: u16,
    /// Where, on the facet of its post.
    pub at: Point3D,
}

impl Shift {
    /// How much the hour speaks for it at `minute` of the day: all in its hours, and less and
    /// less up to [`EASE`] minutes outside them.
    fn pull(&self, minute: u16) -> u16 {
        let after = |start: u16| (minute + DAY - start) % DAY;
        let lasts = (self.until + DAY - self.from) % DAY;
        if after(self.from) < lasts {
            return FULL;
        }
        let off = after(self.until).min(DAY - after(self.from));
        FULL - off.min(EASE) * (FULL / EASE) - u16::from(off >= EASE) * (FULL % EASE)
    }
}

/// The day of whoever keeps one post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routine {
    /// The key (RFC-0053) of the [`crate::NpcSpawn`] whose day it is.
    pub who: String,
    /// Its post, when others have the same key.
    pub home: Option<Point3D>,
    /// What it does there when it is nowhere else: [`Activity::Work`] or [`Activity::Home`].
    pub keeps: Activity,
    /// What it is called besides its name when somebody asks for it, in lower case and without
    /// accents.
    pub called: Vec<String>,
    /// What it does away from its post. The rest of the day it keeps it.
    pub shifts: Vec<Shift>,
}

impl Routine {
    /// Where the day of each of `npcs` stands in `routines`, if it has one.
    fn by_post(routines: &[Self], npcs: &[NpcSpawn]) -> Vec<Option<usize>> {
        let whose =
            |who: &str, home: Option<Point3D>| (who.to_string(), home.map(|at| (at.x, at.y)));
        let days: BTreeMap<_, usize> = (routines.iter().enumerate())
            .map(|(nth, it)| (whose(&it.who, it.home), nth))
            .collect();
        let day = |npc: &NpcSpawn| {
            let own = days.get(&whose(npc.key.as_str(), Some(npc.home)));
            own.or_else(|| days.get(&whose(npc.key.as_str(), None)))
                .copied()
        };
        npcs.iter().map(day).collect()
    }
}

/// What somebody is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Doing {
    activity: Activity,
    at: Point3D,
    /// Since when it would have gone, but for whoever waits.
    held: Option<u64>,
}

/// What each of the townsfolk is at: planner state, never saved.
#[derive(Debug, Default)]
pub(crate) struct Routines {
    doing: BTreeMap<Serial, Doing>,
    next_look: u64,
}

impl Routines {
    /// `npc` has something more pressing to do. Afterwards the hour says again what.
    pub(crate) fn forget(&mut self, npc: Serial) {
        self.doing.remove(&npc);
    }
}

/// How far off the clock of `facet` `who` is on the day of `tick`, in minutes: up to [`LATE`]
/// either way.
fn late(who: Serial, tick: u64, facet: Facet) -> i32 {
    let day = days_gone(tick, facet);
    let off = mix(u64::from(who.raw()) ^ mix(day)) % (2 * u64::from(LATE) + 1);
    i32::try_from(off).unwrap_or(0) - i32::from(LATE)
}

/// What is best done at `minute`, for one who keeps a post: the shift that is worth the most, or
/// `None` for the post itself. `now` is what it is at already, and `rush` whether explorers come
/// and go.
fn best(shifts: &[Shift], minute: u16, now: Option<Activity>, rush: bool) -> Option<Shift> {
    let gains = |activity| if now == Some(activity) { AT_IT } else { 0 };
    let post = if rush { RUSH_WORTH } else { POST_WORTH };
    let post = post + gains(Activity::Work);
    let worth = |shift: &Shift| {
        let hour = Reason {
            what: "it is the hour",
            weight: shift.pull(minute),
        };
        let worth = weigh(SHIFT_WORTH, &[hour]);
        worth + if worth > 0 { gains(shift.activity) } else { 0 }
    };
    let mut best = (post, None);
    for shift in shifts {
        let worth = worth(shift);
        if worth > best.0 {
            best = (worth, Some(*shift));
        }
    }
    best.1
}

/// Whether explorers come and go `since` ticks into a cycle of the Labyrinth that lasts `lasts`:
/// a portal to it stands open or soon will. The next cycle opens as this one ends.
fn is_rush(since: u64, lasts: u64) -> bool {
    since < BLUE_CLOSES_TICKS
        || (RED_OPENS_TICKS - LEAD..RED_CLOSES_TICKS).contains(&since)
        || since.saturating_add(LEAD) >= lasts
}

/// Which way `to` lies from `from`, as one says it.
pub(crate) fn way(from: Point3D, to: Point3D) -> &'static str {
    let (dx, dy) = (
        i32::from(to.x) - i32::from(from.x),
        i32::from(to.y) - i32::from(from.y),
    );
    if dx.abs().max(dy.abs()) <= 2 {
        return "bem aqui ao lado";
    }
    // Twice as far one way as the other is straight that way.
    let dx = if dx.abs() * 2 < dy.abs() { 0 } else { dx };
    let dy = if dy.abs() * 2 < dx.abs() { 0 } else { dy };
    match (dx.signum(), dy.signum()) {
        (0, -1) => "ao norte daqui",
        (1, -1) => "a nordeste daqui",
        (1, 0) => "a leste daqui",
        (1, 1) => "a sudeste daqui",
        (0, 1) => "ao sul daqui",
        (-1, 1) => "a sudoeste daqui",
        (-1, 0) => "a oeste daqui",
        _ => "a noroeste daqui",
    }
}

impl ShardState {
    /// Has everybody with a [`Routine`] do what the hour asks, every [`LOOK_TICKS`]. On a hurried
    /// shard (`hurry.rs`) nobody goes anywhere: its clock leaps over whole parts of the day.
    pub(crate) async fn run_routines(&mut self) {
        if self.config.routines.is_empty()
            || self.config.labyrinth_hurry.is_some()
            || self.tick < self.routines.next_look
        {
            return;
        }
        self.routines.next_look = self.tick.saturating_add(LOOK_TICKS);
        let rush = self.world.active_cycle().is_some_and(|(_, cycle)| {
            let start = cycle.start_tick;
            let lasts = cycle.floor1_expulsion_tick.saturating_sub(start);
            is_rush(self.tick.saturating_sub(start), lasts)
        });
        let townsfolk = npcs::at_their_posts(&self.world, &self.config.npcs);
        self.routines
            .doing
            .retain(|npc, _| townsfolk.iter().any(|(who, _)| who == npc));
        let days = Routine::by_post(&self.config.routines, &self.config.npcs);
        for (npc, post) in townsfolk {
            if let Some(day) = days[post]
                && !self.evacuation.has_fled(npc)
            {
                self.go_about(npc, post, day, rush).await;
            }
        }
    }

    /// `npc`, who keeps the post of rule `post`, does what the hour asks of it by the routine `day`,
    /// or keeps the post in a `rush`.
    async fn go_about(&mut self, npc: Serial, post: usize, day: usize, rush: bool) {
        let routine = &self.config.routines[day];
        let keeps = routine.keeps;
        let rule = &self.config.npcs[post];
        let (facet, home, range) = (rule.facet, rule.home, rule.range);
        let terrain = self.config.terrain.clone();
        let Ok(me) = self.world.mobile_snapshot(npc) else {
            return;
        };
        let (hours, minutes) = time_at(self.tick, facet, home.x);
        let clock = i32::from(hours) * 60 + i32::from(minutes) + late(npc, self.tick, facet);
        let minute = u16::try_from(clock.rem_euclid(i32::from(DAY))).unwrap_or(0);
        let work = Doing {
            activity: keeps,
            at: snapped(terrain.as_deref(), facet, home),
            held: None,
        };
        // Whoever stands at its post when the shard starts keeps it.
        let at_post = me.pos.chebyshev_distance(home) <= u16::from(range);
        let was = self.routines.doing.get(&npc).copied();
        let was = was.or_else(|| at_post.then_some(work));
        // At home is to one who only lives there what the post is to one who keeps it.
        let now = was.map(|was| match was.activity {
            Activity::Home => Activity::Work,
            other => other,
        });
        let rush = rush && keeps == Activity::Work;
        let shift = best(&routine.shifts, minute, now, rush);
        let mut doing = shift.map_or(work, |shift| Doing {
            activity: shift.activity,
            at: snapped(terrain.as_deref(), facet, shift.at),
            held: None,
        });
        if self.evacuation.threatens(facet, doing.at) {
            // Nobody goes to where it burns. Whoever is there runs (`evacuation.rs`).
            return;
        }
        if let Some(was) = was
            && doing.at != was.at
        {
            // A guest who rests keeps the innkeeper wherever it is. Whoever waits keeps somebody
            // at its post only.
            let held = was.held.unwrap_or(self.tick);
            let waits = was.activity == Activity::Work
                && self.tick < held.saturating_add(HELD_TICKS)
                && self.is_waited_for(npc);
            if waits || self.has_a_guest(npc, post) {
                doing = Doing {
                    held: Some(held),
                    ..was
                };
            }
        }
        let goes = was.is_none_or(|was| was.at != doing.at);
        self.routines.doing.insert(npc, doing);
        if goes {
            let range = match doing.activity {
                Activity::Work | Activity::Home => range,
                _ => 0,
            };
            self.wander.keep_to(npc, doing.at, range, self.tick);
        }
        if was.is_some_and(|was| was.activity != doing.activity) {
            self.say_aloud(npc, doing.activity.farewell()).await;
        }
        let there = me.pos.chebyshev_distance(doing.at) <= u16::from(range);
        if !there && !self.is_watched(facet, me.pos) && !self.is_watched(facet, doing.at) {
            let go = GameCommand::Teleport {
                mobile: npc,
                facet,
                to: doing.at,
            };
            let _ = self.apply_command(go);
        }
        if self.is_asleep(npc) && (self.tick / LOOK_TICKS).is_multiple_of(SNORES) {
            self.say_aloud(npc, "*dorme*").await;
        }
    }

    /// Whether a player is near enough to `pos` to see who is there.
    pub(crate) fn is_watched(&self, facet: Facet, pos: Point3D) -> bool {
        let near = self.world.mobiles_in_range(facet, pos, WAKE_RANGE);
        near.iter()
            .any(|who| self.serial_to_session.contains_key(who))
    }

    /// Whether a player stands by `npc`.
    fn is_waited_for(&self, npc: Serial) -> bool {
        let Ok(me) = self.world.mobile_snapshot(npc) else {
            return false;
        };
        let near = self.world.mobiles_in_range(me.facet, me.pos, WAITS);
        near.into_iter()
            .any(|who| who != npc && is_person(&self.world, who))
    }

    /// Whether `npc`, who keeps the post of rule `post`, is an innkeeper by whom somebody rests,
    /// or will go on resting when it logs in again.
    fn has_a_guest(&self, npc: Serial, post: usize) -> bool {
        let Ok(me) = self.world.mobile_snapshot(npc) else {
            return false;
        };
        self.config.npcs[post].role == Some(NpcRole::Innkeeper)
            && self.world.resting().into_iter().any(|(guest, _)| {
                self.world.mobile_snapshot(guest).is_ok_and(|guest| {
                    guest.facet == me.facet
                        && guest.pos.chebyshev_distance(me.pos) <= INN_TEMPLE_RANGE
                })
            })
    }

    /// Whether `mobile` sleeps: it went to, and is there.
    pub(crate) fn is_asleep(&self, mobile: Serial) -> bool {
        let doing = self.routines.doing.get(&mobile);
        doing.is_some_and(|doing| {
            doing.activity == Activity::Sleep
                && self
                    .world
                    .mobile_snapshot(mobile)
                    .is_ok_and(|me| (me.pos.x, me.pos.y) == (doing.at.x, doing.at.y))
        })
    }

    /// `teller` says aloud where whoever `text` names is, by its first name or by what it does
    /// ([`Routine::called`]), or where the building is that it names (`bearings.rs`). It says
    /// nothing when `text` names nobody and nothing of the town.
    pub(crate) async fn tell_where(&mut self, teller: Serial, text: &str) {
        let Ok(me) = self.world.mobile_snapshot(teller) else {
            return;
        };
        let here = (me.facet, me.pos);
        if let Some(line) = self.way_to_named(here, text) {
            self.say_aloud(teller, &line).await;
            return;
        }
        // Many of the city go by one name: it means those of the plaza, or else whoever is nearest.
        let mut townsfolk = npcs::at_their_posts(&self.world, &self.config.npcs);
        let days = Routine::by_post(&self.config.routines, &self.config.npcs);
        let whose = |post: usize| days[post].map(|day| &self.config.routines[day]);
        townsfolk.sort_by_key(|&(npc, post)| {
            let of_the_plaza = whose(post).is_some_and(|day| day.home.is_none());
            let at = self.world.entity_placement(npc).map(|(_, at)| at);
            let far = at.map(|at| at.chebyshev_distance(me.pos));
            (!of_the_plaza, if of_the_plaza { None } else { far }, npc)
        });
        let line = townsfolk
            .into_iter()
            .find_map(|(npc, post)| self.whereabouts(&me, (npc, post), whose(post), text))
            .or_else(|| self.way_to_a(here, text));
        if let Some(line) = line {
            self.say_aloud(teller, &line).await;
        }
    }

    /// What somebody at `from` answers when `text` asks for `npc`, who keeps the post of rule
    /// `post` by `routine`; `None` when it asks for somebody else.
    fn whereabouts(
        &self,
        from: &uo_ecsr::MobileSnapshot,
        (npc, post): (Serial, usize),
        routine: Option<&Routine>,
        text: &str,
    ) -> Option<String> {
        let rule = &self.config.npcs[post];
        let name = rule.name.split_whitespace().next()?;
        let called = routine.map_or(&[][..], |routine| &routine.called);
        let plain = crate::words::plain(name);
        let mut forms: Vec<&str> = called.iter().map(String::as_str).collect();
        forms.push(&plain);
        if !says_one_of(text, &forms) || rule.facet != from.facet {
            return None;
        }
        if npc == from.serial {
            return Some("Sou eu, bem aqui.".to_string());
        }
        let at = self.world.mobile_snapshot(npc).ok()?.pos;
        let doing = self.routines.doing.get(&npc);
        let keeps = routine.map_or(Activity::Work, |routine| routine.keeps);
        let doing = doing.map_or(keeps, |doing| doing.activity);
        let doing = if self.evacuation.has_fled(npc) {
            "fugiu do fogo"
        } else {
            doing.whereabouts()
        };
        let room = self.room_of(rule.facet, at);
        let room = room.map_or_else(String::new, |room| format!("{}, ", room.told()));
        Some(format!("{name} {doing}, {room}{}.", way(from.pos, at)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Point3D = Point3D::new(10, 10, 0);

    fn shift(activity: Activity, from: u16, until: u16) -> Shift {
        Shift {
            activity,
            from,
            until,
            at: AT,
        }
    }

    #[test]
    fn a_shift_pulls_in_its_hours_and_a_little_around_them() {
        let noon = shift(Activity::Eat, 720, 780);
        let pulls = [600, 690, 705, 720, 779, 795, 810, 900].map(|at| noon.pull(at));
        assert_eq!(pulls, [0, 0, 505, FULL, FULL, 505, 0, 0]);
        let night = shift(Activity::Sleep, 1_320, 360);
        let pulls = [1_319, 1_320, 0, 359, 360, 390].map(|at| night.pull(at));
        assert_eq!(pulls, [967, FULL, FULL, FULL, FULL, 0]);
    }

    #[test]
    fn the_hour_says_what_is_best_and_nobody_turns_back_halfway() {
        let day = [
            shift(Activity::Eat, 720, 780),
            shift(Activity::Sleep, 1_320, 360),
        ];
        let at = |minute, now| best(&day, minute, now, false).map(|shift| shift.activity);
        assert_eq!(at(600, None), None);
        assert_eq!(at(740, Some(Activity::Work)), Some(Activity::Eat));
        assert_eq!(at(0, Some(Activity::Work)), Some(Activity::Sleep));
        // Between the two, whatever it was at goes on.
        assert_eq!(at(795, Some(Activity::Eat)), Some(Activity::Eat));
        assert_eq!(at(795, Some(Activity::Work)), None);
        // Explorers come first, even for one who sleeps.
        assert_eq!(best(&day, 0, Some(Activity::Sleep), true), None);
        assert_eq!(best(&day, 740, Some(Activity::Eat), true), None);
    }

    #[test]
    fn explorers_come_and_go_while_a_portal_is_open() {
        let lasts = uo_ecsr::FLOOR1_EXPULSION_TICKS;
        let rush = |since| is_rush(since, lasts);
        assert!(rush(0) && rush(BLUE_CLOSES_TICKS - 1) && !rush(BLUE_CLOSES_TICKS));
        assert!(!rush(RED_OPENS_TICKS - LEAD - 1) && rush(RED_OPENS_TICKS - LEAD));
        assert!(rush(RED_CLOSES_TICKS - 1) && !rush(RED_CLOSES_TICKS));
        assert!(!rush(lasts - LEAD - 1) && rush(lasts - LEAD) && rush(lasts));
    }

    #[test]
    fn a_way_is_told_by_the_compass() {
        let to = |x, y| way(Point3D::new(100, 100, 0), Point3D::new(x, y, 0));
        assert_eq!(to(101, 98), "bem aqui ao lado");
        assert_eq!(to(100, 80), "ao norte daqui");
        assert_eq!(to(104, 80), "ao norte daqui");
        assert_eq!(to(112, 88), "a nordeste daqui");
        assert_eq!(to(80, 100), "a oeste daqui");
        assert_eq!(to(85, 115), "a sudoeste daqui");
    }

    #[test]
    fn everybody_is_a_little_off_and_not_the_same_each_day() {
        let day = u64::from(DAY) * crate::sky::TICKS_PER_UO_MINUTE;
        let off = |who, of: u64| late(Serial(who), of * day, Facet::Felucca);
        let all: Vec<i32> = (0..50).map(|n| off(n, 0)).collect();
        assert!(all.iter().all(|off| off.abs() <= i32::from(LATE)));
        assert!(all.iter().any(|&other| other != all[0]));
        assert!((1..20).any(|n| off(7, n) != off(7, 0)));
    }
}
