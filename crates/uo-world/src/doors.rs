//! The doors of the city's buildings (RFC-0040 §1): where the plan hangs them, who opens them, and
//! how they shut by themselves.
//!
//! Whoever has hands opens a door: a player with a double click or the client's own command
//! (`0x12`), a person of the city by walking into it. A beast waits outside. An open door shuts
//! after [`STANDS_OPEN`] ticks, or as soon after as nobody stands in it.

use uo_data::ClientData;
use uo_data::rafdonia::{Leaf, RafdoniaTerrain, STOREY};
use uo_ecsr::{Door, EcsrError, EcsrWorld, GameCommand, WallPortalState};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Direction, Facet, Point3D, Serial};

use crate::DEFAULT_AOI_RANGE;
use crate::bodies::BodyKind;
use crate::creatures::{mix, snapped};
use crate::state::ShardState;

/// The type of every leaf: wood.
pub(crate) const CITY_DOOR: &str = "CityDoor";
/// What a shut leaf looks like: dark, medium, light and strong wood, the first of the sixteen
/// graphics each comes in.
const WOODS: [u16; 4] = [DOOR, 0x06B5, 0x06D5, 0x06E5];
/// The first graphic of the first wood.
pub(crate) const DOOR: u16 = 0x06A5;
/// Ticks a door stands open: 20 seconds, as in the classic game.
const STANDS_OPEN: u64 = 200;
/// How near a door one opens it from.
pub(crate) const REACH: u16 = 2;
/// The sounds of a wooden door.
const OPENS: u16 = 0x00EA;
const SHUTS: u16 = 0x00F1;

/// How a leaf hangs: which pair of its wood's graphics shows it, and how far aside it stands when
/// open. The first leaf leans on the wall beside the doorway, where nobody walks.
const fn hung(leaf: Leaf) -> (u16, (i8, i8)) {
    match (leaf.across, leaf.second) {
        (true, false) => (2, (-1, 0)),
        (true, true) => (3, (1, -1)),
        (false, false) => (7, (0, -1)),
        (false, true) => (4, (1, 1)),
    }
}

/// The door of every doorway of `island` that has one. The doors of a building are of one wood.
pub(crate) fn of_the_city(island: &RafdoniaTerrain) -> Vec<Door> {
    let mut doors = Vec::new();
    for (nth, building) in island.buildings().iter().enumerate() {
        let wood = WOODS[usize::try_from(mix(nth as u64) % 4).unwrap_or(0)];
        for (storey, plan) in (0..).zip(building.storeys()) {
            doors.extend(plan.leaves().map(|leaf| {
                let (pair, aside) = hung(leaf);
                Door {
                    at: Point3D::new(leaf.at.0, leaf.at.1, storey * STOREY),
                    graphic: wood + 2 * pair,
                    aside,
                }
            }));
        }
    }
    doors
}

/// Whether `mobile` can open a door: a living one with hands.
pub(crate) fn opens_doors(world: &EcsrWorld, mobile: Serial) -> bool {
    let body = world.mobile_snapshot(mobile).map(|me| me.body);
    body.is_ok_and(|body| BodyKind::of(body) == BodyKind::Human) && world.dead(mobile).is_none()
}

/// The shut door that keeps `mobile` from a step to `way`, if it can open that.
fn before(world: &EcsrWorld, mobile: Serial, way: Direction) -> Option<Serial> {
    if !matches!(world.step_target(mobile, way), Err(EcsrError::Barred(_))) {
        return None;
    }
    let me = world.mobile_snapshot(mobile).ok()?;
    let (width, height) = me.facet.dimensions();
    let at = me.pos.stepped(way, width, height);
    let leaf = world.shut_door_at(me.facet, at)?;
    opens_doors(world, mobile).then_some(leaf)
}

/// The shut BIM-lite door portal that keeps `mobile` from a step to `way`, if it can open it.
fn before_wall_portal(world: &EcsrWorld, mobile: Serial, way: Direction) -> Option<Serial> {
    if !opens_doors(world, mobile) {
        return None;
    }
    let me = world.mobile_snapshot(mobile).ok()?;
    let (width, height) = me.facet.dimensions();
    let at = me.pos.stepped(way, width, height);
    world.structure_closed_door_between(me.facet, me.pos, at)
}

/// Whether `mobile` can take a step to `way`, if need be through a door it opens.
pub(crate) fn can_step(world: &EcsrWorld, mobile: Serial, way: Direction) -> bool {
    world.step_target(mobile, way).is_ok()
        || before(world, mobile, way).is_some()
        || before_wall_portal(world, mobile, way).is_some()
}

/// Whether something keeps whoever `opens` doors, or does not, from standing at `at`.
pub(crate) fn bars(world: &EcsrWorld, facet: Facet, at: Point3D, opens: bool) -> bool {
    match world.grid().bar_at(facet, at) {
        Some(bar) => !opens || world.door(bar).is_none(),
        None => false,
    }
}

impl ShardState {
    /// Hangs the doors the plan of the city has, unless they hang already, and takes down any
    /// other: a logged `HangDoors`. Those that stood open when the shard stopped are due to shut.
    pub(crate) fn hang_doors(&mut self) {
        let facet = Facet::Felucca;
        let terrain = self.config.terrain.clone();
        let ground = |door: &Door| Door {
            at: snapped(terrain.as_deref(), facet, door.at),
            ..*door
        };
        let mut doors: Vec<Door> = self.config.doors.iter().map(ground).collect();
        let place = |door: &Door| (door.at.x, door.at.y, door.at.z);
        doors.sort_unstable_by_key(place);
        let mut hang: Vec<Door> = self.world.doors(facet).into_iter().map(|it| it.1).collect();
        hang.sort_unstable_by_key(place);
        if hang != doors && self.ensure_builtin_type(CITY_DOOR) {
            let hung = self.apply_command(GameCommand::HangDoors {
                item_type: CITY_DOOR.to_string(),
                facet,
                doors,
            });
            if let Err(why) = hung {
                tracing::warn!(?why, "the city has no doors");
            }
        }
        let open = self.world.doors(facet).into_iter().map(|(leaf, _)| leaf);
        let open = open.filter(|&leaf| !self.world.is_barrier(leaf));
        self.open_doors = Some(open.map(|leaf| (leaf, self.tick + STANDS_OPEN)).collect());
    }

    /// Opens or shuts the door `leaf`, a logged `SetDoor`, for everyone near to see and hear.
    /// Whether it could.
    async fn swing_door(&mut self, leaf: Serial, open: bool) -> bool {
        let Some(door) = self.world.door(leaf) else {
            self.open_doors.get_or_insert_default().remove(&leaf);
            return false;
        };
        if self
            .apply_command(GameCommand::SetDoor { door: leaf, open })
            .is_err()
        {
            return false;
        }
        let stand = self.open_doors.get_or_insert_default();
        if open {
            stand.insert(leaf, self.tick + STANDS_OPEN);
        } else {
            stand.remove(&leaf);
        }
        self.announce_item(leaf).await;
        let sound = if open { OPENS } else { SHUTS };
        let facet = self.world.entity_tile(leaf).map(|(facet, _)| facet);
        let near = facet.as_ref().map(|&facet| {
            self.world
                .mobiles_in_range(facet, door.at, DEFAULT_AOI_RANGE)
        });
        for mobile in near.unwrap_or_default() {
            if let Some(&session) = self.serial_to_session.get(&mobile) {
                let pos = door.at;
                self.send_packet(session, ServerPacket::PlaySound { sound, pos })
                    .await;
            }
        }
        if let Ok(facet) = facet {
            self.look_again(facet, door.at).await;
        }
        true
    }

    /// Opens the door before `mobile`, which is about to step to `way`, if there is one it can
    /// open.
    pub(crate) async fn open_the_way(&mut self, mobile: Serial, way: Direction) {
        if let Some(leaf) = before(&self.world, mobile, way) {
            self.swing_door(leaf, true).await;
        } else if let Some(portal) = before_wall_portal(&self.world, mobile, way) {
            self.toggle_wall_portal(None, mobile, portal, WallPortalState::Closed)
                .await;
        }
    }

    /// `own` opens the door `leaf`, or shuts it.
    pub(crate) async fn use_door(&mut self, session: SessionId, own: Serial, leaf: Serial) {
        let (Some(door), Ok((facet, _))) = (self.world.door(leaf), self.world.entity_tile(leaf))
        else {
            return;
        };
        let near = self.world.mobile_snapshot(own).is_ok_and(|me| {
            me.facet == facet
                && me.pos.chebyshev_distance(door.at) <= REACH
                && me.pos.z.abs_diff(door.at.z) < STOREY.unsigned_abs()
        });
        if !near {
            self.tell(session, "You are too far away to do that.").await;
            return;
        }
        let open = self.world.is_barrier(leaf);
        if !self.swing_door(leaf, open).await && !open {
            self.tell(session, "Something is in the way.").await;
        }
    }

    /// The client's own command to open a door (`0x12`): the one `session`'s player looks at,
    /// whether a city door item or a BIM-lite wall portal with a leaf.
    pub(crate) async fn open_the_door_ahead(&mut self, session: SessionId) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        if let Some(leaf) = before(&self.world, own, me.direction) {
            if !self.refuse_the_fallen(session).await {
                self.swing_door(leaf, true).await;
            }
            return;
        }
        let (width, height) = me.facet.dimensions();
        let ahead = me.pos.stepped(me.direction, width, height);
        if let Some(portal) = self.world.structure_portal_between(me.facet, me.pos, ahead)
            && portal.portal.kind.has_leaf()
            && !self.refuse_the_fallen(session).await
        {
            self.toggle_wall_portal(Some(session), own, portal.serial, portal.portal.state)
                .await;
            return;
        }
        let _ = self.use_stair_ahead(session).await;
    }

    /// Shuts the doors that stood open long enough, but the ones somebody stands in. Hangs them all
    /// first, unless that was done as the shard started.
    pub(crate) async fn run_doors(&mut self) {
        if self.open_doors.is_none() {
            self.hang_doors();
        }
        let due = self.open_doors.iter().flatten();
        let due: Vec<Serial> = due
            .filter(|&(_, &until)| until <= self.tick)
            .map(|(&leaf, _)| leaf)
            .collect();
        for leaf in due {
            if !self.swing_door(leaf, false).await
                && let Some(until) = self.open_doors.as_mut().and_then(|it| it.get_mut(&leaf))
            {
                *until = self.tick + STANDS_OPEN / 10;
            }
        }
    }
}

/// The walk `walker` takes from `from` to `to` over `terrain`, looking at `nodes` places at most,
/// round the barriers of `facet` and through the doors it can open. `None` when it finds none.
pub(crate) fn way_round(
    world: &EcsrWorld,
    terrain: &ClientData,
    (facet, walker): (Facet, Option<Serial>),
    (from, to): (Point3D, Point3D),
    nodes: usize,
) -> Option<Vec<Direction>> {
    let opens = walker.is_some_and(|walker| opens_doors(world, walker));
    let ghost = walker.is_some_and(|walker| world.dead(walker).is_some());
    let way = world.grid().with_bars(facet, |bars| {
        let barred = |step_from, step_to| {
            let bar = bars.at(step_to);
            if bar.is_some_and(|bar| !opens || world.door(bar).is_none()) {
                return true;
            }
            world.structure_blocks_step(facet, step_from, step_to, ghost)
                && (!opens
                    || world
                        .structure_closed_door_between(facet, step_from, step_to)
                        .is_none())
        };
        terrain.find_path_around_steps(facet, from, to, nodes, barred)
    });
    way.ok().flatten()
}
