//! The fragment stone that reads the past (RFC-0033 §3.2, Phase 2 forensics).
//!
//! Double-clicking a fragment stone the player carries spends one of its charges (a logged
//! `InspectFragmentStone`) and reads the op-log of the ticks it reaches back to around where
//! the player stands: who attacked, struck, felled, executed or revived whom, who cast an
//! essence, shoved or threw, who hid, tamed, absorbed an essence or went through a portal, and
//! who picked up or put down what. The reading goes to that player alone and is no part of the world, so a replay spends the
//! charge again and shows nothing.
//!
//! Where someone stood when it acted comes from the position facts in the stretch read: the
//! last one before the act, else the first one after it (a step away), else where it stands
//! now, since it has not moved since. The op-log leaves out the facts of players online
//! ([`crate::state`]), so a player is placed where it stands now; one who walked off is still
//! seen through whom it struck or what it took here.
//!
//! The numbers are provisional (RFC-0033 §3.3): an explorer gets one stone when enlisted, with
//! [`STARTER_CHARGES`] readings of [`LOOKBACK_TICKS`] each, covering [`RADIUS`] tiles.

use std::collections::BTreeMap;

use tracing::warn;
use uo_db::LoggedOp;
use uo_ecsr::{DropTarget, Fact, GameCommand, ItemRoot, PhysicalAction, SnapshotComponent};
use uo_net::SessionId;
use uo_types::{Facet, Point3D, Serial};

use crate::containers::{self, ContainerGump};
use crate::items::ItemType;
use crate::state::ShardState;

/// Item type of a fragment stone.
pub(crate) const FRAGMENT_STONE: &str = "FragmentStone";
/// Readings a new stone holds (provisional).
pub(crate) const STARTER_CHARGES: u8 = 3;
/// How far back a reading reaches: five minutes at 20 ticks a second (provisional).
pub(crate) const LOOKBACK_TICKS: u64 = 6_000;
/// Tiles around the reader a reading covers (provisional).
pub(crate) const RADIUS: u16 = 6;
/// Lines a reading shows at most: the newest.
const MAX_LINES: usize = 8;
/// Ticks in a minute, for how long ago something happened.
const TICKS_PER_MINUTE: u64 = 1_200;

/// The built-in type of fragment stones.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    (item_type == FRAGMENT_STONE).then(|| ItemType {
        item_type: FRAGMENT_STONE.to_string(),
        name: "fragment stone".to_string(),
        graphic: 0x1F1C,
        hue: 0x0480,
        weight: 1,
    })
}

/// One thing the stone saw: the line and who or what it was about.
struct Seen {
    tick: u64,
    line: String,
}

/// Where each entity read about stood, from the position facts of the stretch read.
struct Places<'a> {
    state: &'a ShardState,
    facet: Facet,
    /// Op index and tile of every position fact, in log order, per entity.
    moves: BTreeMap<Serial, Vec<(usize, Point3D)>>,
}

impl Places<'_> {
    /// Where `serial` stood at op `index`, if it is in the reader's facet.
    fn at(&self, serial: Serial, index: usize) -> Option<Point3D> {
        if let Some(moves) = self.moves.get(&serial) {
            let before = moves.iter().rev().find(|(at, _)| *at <= index);
            return before.or_else(|| moves.first()).map(|(_, pos)| *pos);
        }
        let (facet, pos) = self.now(serial)?;
        (facet == self.facet).then_some(pos)
    }

    /// Where `serial` is now.
    fn now(&self, serial: Serial) -> Option<(Facet, Point3D)> {
        if serial.is_mobile() {
            let me = self.state.world.mobile_snapshot(serial).ok()?;
            return Some((me.facet, me.pos));
        }
        match self.state.world.item_root(serial).ok()? {
            ItemRoot::Ground { facet, pos, .. } => Some((facet, pos)),
            ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile } => self.now(mobile),
            ItemRoot::Nowhere => None,
        }
    }
}

/// Whether `pos` is within `radius` tiles of `centre`.
const fn near(centre: Point3D, pos: Point3D, radius: u16) -> bool {
    centre.x.abs_diff(pos.x) <= radius && centre.y.abs_diff(pos.y) <= radius
}

impl ShardState {
    /// Gives the new explorer `mobile` a fragment stone in its backpack (provisional, RFC-0033
    /// §3.3).
    pub(crate) fn give_fragment_stone(&mut self, mobile: Serial) {
        let Some(pack) = self.worn_backpack(mobile) else {
            return;
        };
        if !self.ensure_builtin_type(FRAGMENT_STONE) {
            warn!("the fragment stone type could not be defined");
            return;
        }
        let gump: Option<ContainerGump> = containers::gump_of(containers::BACKPACK);
        let at = gump.map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(mobile));
        let Ok(Some(stone)) = self.apply_command(GameCommand::SpawnItemIn {
            item_type: FRAGMENT_STONE.to_string(),
            container: pack,
            at,
            amount: 1,
            hue: None,
        }) else {
            return;
        };
        let _ = self.apply_command(GameCommand::ChargeFragmentStone {
            item: stone,
            charges: STARTER_CHARGES,
            lookback_ticks: LOOKBACK_TICKS,
        });
    }

    /// Double-click on a fragment stone: spends a charge and shows what happened around the
    /// player in the ticks the stone reaches back to.
    pub(crate) async fn read_fragment_stone(
        &mut self,
        session: SessionId,
        own: Serial,
        stone: Serial,
    ) {
        let Some(fragment) = self.world.fragment_stone(stone) else {
            return;
        };
        if !matches!(self.world.item_root(stone), Ok(ItemRoot::Worn { mobile, .. }) if mobile == own)
        {
            self.tell(session, "You must carry the stone to read it.")
                .await;
            return;
        }
        if fragment.charges == 0 {
            self.tell(session, "The stone is spent.").await;
            return;
        }
        if self.db.is_none() {
            self.tell(session, "The stone stays dark.").await;
            return;
        }
        let now = self.tick.saturating_add(1);
        let target_tick = now.saturating_sub(fragment.lookback_ticks);
        if self
            .apply_command(GameCommand::InspectFragmentStone {
                mobile: own,
                stone,
                target_tick,
                radius: RADIUS,
            })
            .is_err()
        {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let ops = match self.db.as_ref().map(|db| db.ops_since_tick(target_tick)) {
            Some(Ok(ops)) => ops,
            Some(Err(err)) => {
                warn!(%err, "a fragment stone could not read the op-log");
                Vec::new()
            }
            None => Vec::new(),
        };
        let seen = self.seen(&ops, me.facet, me.pos, RADIUS);
        if seen.is_empty() {
            self.tell(session, "The stone shows nothing of note here.")
                .await;
            return;
        }
        self.tell(session, "The stone shows what happened here:")
            .await;
        for line in lines(&seen, now) {
            self.tell(session, line).await;
        }
    }

    /// What the stone saw in `ops` within `radius` tiles of `centre` in `facet`, oldest first.
    fn seen(&self, ops: &[LoggedOp], facet: Facet, centre: Point3D, radius: u16) -> Vec<Seen> {
        let mut moves: BTreeMap<Serial, Vec<(usize, Point3D)>> = BTreeMap::new();
        for (index, op) in ops.iter().enumerate() {
            if let LoggedOp::Fact(logged) = op
                && let Fact::SetComponent {
                    serial,
                    component: SnapshotComponent::Position(pos),
                } = &logged.fact
            {
                moves.entry(*serial).or_default().push((index, pos.0));
            }
        }
        let places = Places {
            state: self,
            facet,
            moves,
        };
        let mut seen = Vec::new();
        for (index, op) in ops.iter().enumerate() {
            let LoggedOp::Command(logged) = op else {
                continue;
            };
            if logged.record.result.is_err() {
                continue;
            }
            let Some((line, involved, spot)) = self.describe(&logged.record.command, facet) else {
                continue;
            };
            let here = spot.is_some_and(|pos| near(centre, pos, radius))
                || involved
                    .iter()
                    .filter_map(|&serial| places.at(serial, index))
                    .any(|pos| near(centre, pos, radius));
            if here {
                seen.push(Seen {
                    tick: logged.tick,
                    line,
                });
            }
        }
        seen
    }

    /// A line for `command`, the entities it involves, and the tile it names, if it is one the
    /// stone shows.
    pub(crate) fn describe(
        &self,
        command: &GameCommand,
        facet: Facet,
    ) -> Option<(String, Vec<Serial>, Option<Point3D>)> {
        let name = |serial: Serial| {
            self.world.entity_name(serial).unwrap_or_else(|| {
                if serial.is_mobile() {
                    "someone"
                } else {
                    "something"
                }
                .to_string()
            })
        };
        Some(match command {
            GameCommand::Attack {
                mobile,
                target: Some(target),
            } => (
                format!("{} attacked {}.", name(*mobile), name(*target)),
                vec![*mobile, *target],
                None,
            ),
            GameCommand::Strike {
                attacker, defender, ..
            } => (
                format!("{} struck {}.", name(*attacker), name(*defender)),
                vec![*attacker, *defender],
                None,
            ),
            GameCommand::CastEssenceActive {
                explorer, target, ..
            } => (
                match target {
                    Some(target) => {
                        format!("{} cast an essence at {}.", name(*explorer), name(*target))
                    }
                    None => format!("{} cast an essence.", name(*explorer)),
                },
                target.iter().copied().chain([*explorer]).collect(),
                None,
            ),
            GameCommand::PerformAction {
                actor,
                action: PhysicalAction::Shove { target, .. },
            } => (
                format!("{} shoved {}.", name(*actor), name(*target)),
                vec![*actor, *target],
                None,
            ),
            GameCommand::PerformAction {
                actor,
                action: PhysicalAction::Throw { target, .. },
            } => (
                format!("{} threw {}.", name(*actor), name(*target)),
                vec![*actor, *target],
                None,
            ),
            GameCommand::KnockoutMobile {
                mobile, attacker, ..
            } => (
                match attacker {
                    Some(by) => format!("{} fell to {}.", name(*mobile), name(*by)),
                    None => format!("{} fell.", name(*mobile)),
                },
                attacker.iter().copied().chain([*mobile]).collect(),
                None,
            ),
            GameCommand::ExecuteDowned { attacker, victim } => (
                format!("{} executed {}.", name(*attacker), name(*victim)),
                vec![*attacker, *victim],
                None,
            ),
            GameCommand::ReviveDowned { mobile, rescuer } => (
                format!("{} revived {}.", name(*rescuer), name(*mobile)),
                vec![*rescuer, *mobile],
                None,
            ),
            GameCommand::Hide { mobile, .. } => (
                format!("{} vanished from sight.", name(*mobile)),
                vec![*mobile],
                None,
            ),
            GameCommand::Tame { tamer, creature } => (
                format!("{} tamed {}.", name(*tamer), name(*creature)),
                vec![*tamer, *creature],
                None,
            ),
            GameCommand::AbsorbEssence { explorer, .. } => (
                format!("{} absorbed an essence.", name(*explorer)),
                vec![*explorer],
                None,
            ),
            GameCommand::EnterPortal { mobile, .. } => (
                format!("{} stepped through a portal.", name(*mobile)),
                vec![*mobile],
                None,
            ),
            GameCommand::LiftItem { mobile, item, .. } => (
                format!("{} picked up {}.", name(*mobile), name(*item)),
                vec![*mobile],
                None,
            ),
            GameCommand::DropItem {
                mobile,
                item,
                target,
            } => (
                format!("{} put down {}.", name(*mobile), name(*item)),
                vec![*mobile],
                match target {
                    DropTarget::Ground { facet: at, pos } if *at == facet => Some(*pos),
                    _ => None,
                },
            ),
            _ => return None,
        })
    }
}

/// The lines to show for `seen` at tick `now`: runs of the same line made one, newest last,
/// at most [`MAX_LINES`].
fn lines(seen: &[Seen], now: u64) -> Vec<String> {
    let mut runs: Vec<(&Seen, usize)> = Vec::new();
    for item in seen {
        match runs.last_mut() {
            Some((last, count)) if last.line == item.line => {
                *last = item;
                *count += 1;
            }
            _ => runs.push((item, 1)),
        }
    }
    let skip = runs.len().saturating_sub(MAX_LINES);
    runs.into_iter()
        .skip(skip)
        .map(|(item, count)| {
            let minutes = now.saturating_sub(item.tick) / TICKS_PER_MINUTE;
            let when = match minutes {
                0 => "moments ago".to_string(),
                1 => "a minute ago".to_string(),
                n => format!("{n} minutes ago"),
            };
            if count > 1 {
                format!("[{when}] {} ({count} times)", item.line)
            } else {
                format!("[{when}] {}", item.line)
            }
        })
        .collect()
}
