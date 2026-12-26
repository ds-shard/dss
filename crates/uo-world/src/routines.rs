//! The day of the townsfolk (RFC-0018 §1, layer 2): when each keeps its post, eats and sits with
//! the others at the inn, runs an errand and sleeps.
//!
//! Every ten seconds the scheduler looks up. The hour, a little off for each of them on each
//! day, says how much every [`Shift`] of a [`Routine`] pulls, and [`crate::minds::utility`] turns
//! that into what is worth doing. Rules come first: nobody leaves whoever waits at its post, for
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

use uo_ecsr::GameCommand;
use uo_types::{Point3D, Serial};

use crate::creatures::{is_awake, mix, snapped};
use crate::inn_temple::INN_TEMPLE_RANGE;
use crate::law::is_person;
use crate::minds::utility::{FULL, Reason, weigh};
use crate::npcs::{self, NpcRole};
use crate::sky::time_at;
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// Keeping its post.
    Work,
    /// Eating at the inn.
    Eat,
    /// Seeing to something at the shops.
    Errand,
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
            Self::Eat => "Hora de comer. Quem precisar de mim me acha na estalagem.",
            Self::Errand => "Vou ali nas lojas e já volto.",
            Self::Company => "Por hoje chega. Quem precisar de mim me acha na estalagem.",
            Self::Sleep => "Boa noite, vou dormir. Se for preciso, me acorde.",
        }
    }

    /// Where it is, for whoever asks.
    const fn whereabouts(self) -> &'static str {
        match self {
            Self::Work => "está no posto",
            Self::Eat | Self::Company => "está na estalagem",
            Self::Errand => "foi às lojas",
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
    /// What it is called besides its name when somebody asks for it, in lower case and without
    /// accents.
    pub called: Vec<String>,
    /// What it does away from its post. The rest of the day it keeps it.
    pub shifts: Vec<Shift>,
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

/// How far off the clock `who` is on the day of `tick`, in minutes: up to [`LATE`] either way.
fn late(who: Serial, tick: u64) -> i32 {
    let day = tick / (u64::from(DAY) * crate::sky::TICKS_PER_UO_MINUTE);
    let off = mix(u64::from(who.raw()) ^ mix(day)) % (2 * u64::from(LATE) + 1);
    i32::try_from(off).unwrap_or(0) - i32::from(LATE)
}

/// What is best done at `minute`, for one who keeps a post: the shift that is worth the most, or
/// `None` for the post itself. `now` is what it is at already.
fn best(shifts: &[Shift], minute: u16, now: Option<Activity>) -> Option<Shift> {
    let gains = |activity| if now == Some(activity) { AT_IT } else { 0 };
    let post = POST_WORTH + gains(Activity::Work);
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

/// Which way `to` lies from `from`, as one says it.
fn way(from: Point3D, to: Point3D) -> &'static str {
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
        let townsfolk = npcs::at_their_posts(&self.world, &self.config.npcs);
        self.routines
            .doing
            .retain(|npc, _| townsfolk.iter().any(|(who, _)| who == npc));
        for (npc, post) in townsfolk {
            let key = self.config.npcs[post].key.as_str();
            let mut routines = self.config.routines.iter();
            let Some(shifts) = routines
                .find(|routine| routine.who == key)
                .map(|routine| routine.shifts.clone())
            else {
                continue;
            };
            self.go_about(npc, post, &shifts).await;
        }
    }

    /// `npc`, who keeps the post of rule `post`, does what the hour asks of it.
    async fn go_about(&mut self, npc: Serial, post: usize, shifts: &[Shift]) {
        let rule = &self.config.npcs[post];
        let (facet, home, range) = (rule.facet, rule.home, rule.range);
        let terrain = self.config.terrain.clone();
        let Ok(me) = self.world.mobile_snapshot(npc) else {
            return;
        };
        let (hours, minutes) = time_at(self.tick, facet, home.x);
        let clock = i32::from(hours) * 60 + i32::from(minutes) + late(npc, self.tick);
        let minute = u16::try_from(clock.rem_euclid(i32::from(DAY))).unwrap_or(0);
        let work = Doing {
            activity: Activity::Work,
            at: snapped(terrain.as_deref(), facet, home),
            held: None,
        };
        // Whoever stands at its post when the shard starts keeps it.
        let at_post = me.pos.chebyshev_distance(home) <= u16::from(range);
        let was = self.routines.doing.get(&npc).copied();
        let was = was.or_else(|| at_post.then_some(work));
        let shift = best(shifts, minute, was.map(|was| was.activity));
        let mut doing = shift.map_or(work, |shift| Doing {
            activity: shift.activity,
            at: snapped(terrain.as_deref(), facet, shift.at),
            held: None,
        });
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
                Activity::Work => range,
                _ => 0,
            };
            self.wander.keep_to(npc, doing.at, range, self.tick);
        }
        if was.is_some_and(|was| was.activity != doing.activity) {
            self.say_aloud(npc, doing.activity.farewell()).await;
        }
        let there = me.pos.chebyshev_distance(doing.at) <= u16::from(range);
        let sees = |pos| is_awake(&self.world, &self.serial_to_session, facet, pos);
        if !there && !sees(me.pos) && !sees(doing.at) {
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
    /// ([`Routine::called`]). It says nothing when `text` names nobody of the town.
    pub(crate) async fn tell_where(&mut self, teller: Serial, text: &str) {
        let Ok(me) = self.world.mobile_snapshot(teller) else {
            return;
        };
        let line = npcs::at_their_posts(&self.world, &self.config.npcs)
            .into_iter()
            .find_map(|(npc, post)| self.whereabouts(&me, npc, post, text));
        if let Some(line) = line {
            self.say_aloud(teller, &line).await;
        }
    }

    /// What somebody at `from` answers when `text` asks for `npc`, who keeps the post of rule
    /// `post`; `None` when it asks for somebody else.
    fn whereabouts(
        &self,
        from: &uo_ecsr::MobileSnapshot,
        npc: Serial,
        post: usize,
        text: &str,
    ) -> Option<String> {
        let rule = &self.config.npcs[post];
        let name = rule.name.split_whitespace().next()?;
        let mut routines = self.config.routines.iter();
        let routine = routines.find(|routine| routine.who == rule.key.as_str());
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
        let doing = doing.map_or(Activity::Work, |doing| doing.activity);
        Some(format!(
            "{name} {}, {}.",
            doing.whereabouts(),
            way(from.pos, at)
        ))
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
        let at = |minute, now| best(&day, minute, now).map(|shift| shift.activity);
        assert_eq!(at(600, None), None);
        assert_eq!(at(740, Some(Activity::Work)), Some(Activity::Eat));
        assert_eq!(at(0, Some(Activity::Work)), Some(Activity::Sleep));
        // Between the two, whatever it was at goes on.
        assert_eq!(at(795, Some(Activity::Eat)), Some(Activity::Eat));
        assert_eq!(at(795, Some(Activity::Work)), None);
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
        let off = |who, of: u64| late(Serial(who), of * day);
        let all: Vec<i32> = (0..50).map(|n| off(n, 0)).collect();
        assert!(all.iter().all(|off| off.abs() <= i32::from(LATE)));
        assert!(all.iter().any(|&other| other != all[0]));
        assert!((1..20).any(|n| off(7, n) != off(7, 0)));
    }
}
