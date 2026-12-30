//! What a fragment stone finds in the op-log: the acts near one spot, in one pass over the
//! commands and facts of the stretch it reaches back to. Nothing here touches the live world,
//! so it runs off the shard loop.

use std::collections::BTreeMap;
use std::path::Path;

use uo_db::{DbError, LoggedCommand, LoggedOp, WorldDb};
use uo_ecsr::{
    CORPSE_NAME_PREFIX, CombatCmd, ComponentKind, CreatureCmd, DropTarget, Fact, GameCommand,
    LabyrinthCmd, LiftOrigin, LitterCmd, PhysicalAction, RelationKind, RelationTarget,
    SnapshotComponent, SnapshotRelation,
};
use uo_types::{Facet, Point3D, Serial};

/// What someone did, or what became of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    Attacked,
    Struck,
    Cast,
    Shoved,
    Threw,
    Taunted,
    Grappled,
    Fell,
    Died,
    Executed,
    Revived,
    GotUp,
    Vanished,
    Tamed,
    Absorbed,
    TookPortal,
    PickedUp,
    PutDown,
}

/// One thing that happened, near the spot read or perhaps near it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Act {
    /// The tick it happened in.
    pub tick: u64,
    /// The id of its op in the log.
    pub op: u64,
    pub verb: Verb,
    /// Who did it, or whom it befell.
    pub who: Serial,
    /// Whom or what it was done to; for a fall or a death, who caused it.
    pub whom: Option<Serial>,
    /// What an item was taken out of or put into or onto, if not the ground.
    pub within: Option<Serial>,
    /// Whether the log places it near the spot.
    pub here: bool,
    /// Those involved who never moved over the whole stretch: the log does not place them, so
    /// they stood where they still stand.
    pub unmoved: Vec<Serial>,
    /// Those involved who stood on these tiles and only walked since, so on the facet they are
    /// still on: a step is not logged with its facet when it needs no terrain.
    pub facetless: Vec<Serial>,
}

impl Act {
    /// Whether the log leaves open where it happened.
    const fn is_open(&self) -> bool {
        !self.unmoved.is_empty() || !self.facetless.is_empty()
    }
}

/// What an item is in or on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Home {
    Ground,
    In(Serial),
    /// Worn by this mobile, or on its cursor.
    On(Serial),
}

/// Height between two floors of a building.
const STOREY: u16 = 20;

/// The spot a reading is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spot {
    pub facet: Facet,
    pub centre: Point3D,
    /// Tiles around `centre` it covers.
    pub radius: u16,
}

impl Spot {
    /// Whether the tile `pos` of `facet` is in the spot.
    pub(crate) fn covers(self, facet: Facet, pos: Point3D) -> bool {
        facet == self.facet && self.reaches(pos)
    }

    /// Whether the tile `pos` is in the spot if its facet is the spot's. The floors above and
    /// below are not.
    fn reaches(self, pos: Point3D) -> bool {
        self.centre.chebyshev_distance(pos) <= self.radius
            && i16::from(self.centre.z).abs_diff(i16::from(pos.z)) < STOREY
    }
}

/// The command whose facts are being read.
#[derive(Debug)]
struct Cause {
    id: u64,
    command: GameCommand,
    /// The corpse it left, and its name without the prefix.
    corpse: Option<(Serial, String)>,
    /// The last one it was seen to kill.
    killed: Option<Serial>,
}

/// The acts found in a stretch of the op-log, oldest first.
#[derive(Debug)]
pub(crate) struct Past {
    spot: Spot,
    /// The tick the reading was asked in. Later ops only help to place what happened by then.
    until: u64,
    /// The id of the op being read.
    op: u64,
    /// The tick of the last op read: the log says nothing of what came after.
    pub through: u64,
    /// What happened in the spot, and what may have ([`Act::unmoved`]).
    pub acts: Vec<Act>,
    /// Names of the creatures that died in the stretch: the world no longer knows them.
    pub names: BTreeMap<Serial, String>,
    /// Where each entity was last placed; the facet is missing while only steps placed it.
    places: BTreeMap<Serial, (Option<Facet>, Point3D)>,
    /// The tick each entity last took a step in.
    walked: BTreeMap<Serial, u64>,
    /// Acts still open for each entity ([`Act::is_open`]), by index.
    waiting: BTreeMap<Serial, Vec<usize>>,
    /// Every place each item was put in the stretch, with the op that put it there, oldest
    /// first; op 0 is where it was before the first of them.
    homes: BTreeMap<Serial, Vec<(u64, Home)>>,
    /// Whether each entity was hidden, once the log says so.
    hidden: BTreeMap<Serial, bool>,
    /// A position whose facet comes in a later fact.
    unplaced: Option<(Serial, Point3D)>,
    cause: Option<Cause>,
}

impl Past {
    pub(crate) const fn new(spot: Spot, until: u64) -> Self {
        Self {
            spot,
            until,
            op: 0,
            through: 0,
            acts: Vec::new(),
            names: BTreeMap::new(),
            places: BTreeMap::new(),
            walked: BTreeMap::new(),
            waiting: BTreeMap::new(),
            homes: BTreeMap::new(),
            hidden: BTreeMap::new(),
            unplaced: None,
            cause: None,
        }
    }

    /// Reads the acts of the ticks `since` to `until` from the database at `path`, beside the
    /// shard writing it.
    pub(crate) fn read(path: &Path, spot: Spot, since: u64, until: u64) -> Result<Self, DbError> {
        let mut past = Self::new(spot, until);
        WorldDb::open_read_only(path)?.visit_ops_since_tick(since, |op| past.op(op))?;
        past.acts.retain(|act| act.here || act.is_open());
        Ok(past)
    }

    /// Takes in the next op of the log.
    pub(crate) fn op(&mut self, op: LoggedOp) {
        self.through = op.tick();
        match op {
            LoggedOp::Command(logged) => {
                self.op = logged.id;
                self.command(logged);
            }
            LoggedOp::Fact(logged) => {
                self.op = logged.id;
                let caused = logged.cause.is_some()
                    && logged.cause == self.cause.as_ref().map(|cause| cause.id);
                self.fact(logged.tick, logged.fact, caused);
            }
        }
    }

    fn command(&mut self, logged: LoggedCommand) {
        self.cause = None;
        if logged.record.result.is_err() {
            return;
        }
        let tick = logged.tick;
        let command = logged.record.command;
        match &command {
            GameCommand::Combat(CombatCmd::Attack {
                mobile,
                target: Some(target),
            }) => self.act(tick, Verb::Attacked, *mobile, Some(*target)),
            GameCommand::Combat(CombatCmd::Strike {
                attacker, defender, ..
            }) => self.act(tick, Verb::Struck, *attacker, Some(*defender)),
            GameCommand::CastEssenceActive {
                explorer, target, ..
            } => self.act(tick, Verb::Cast, *explorer, *target),
            GameCommand::CastInnateActive {
                creature, target, ..
            } => self.act(tick, Verb::Cast, *creature, Some(*target)),
            GameCommand::PerformAction {
                actor,
                action: PhysicalAction::Shove { target, .. },
            } => self.act(tick, Verb::Shoved, *actor, Some(*target)),
            GameCommand::PerformAction {
                actor,
                action: PhysicalAction::Throw { target, .. },
            } => self.act(tick, Verb::Threw, *actor, Some(*target)),
            GameCommand::PerformAction {
                actor,
                action: PhysicalAction::Taunt { target },
            } => self.act(tick, Verb::Taunted, *actor, Some(*target)),
            GameCommand::PerformAction {
                actor,
                action: PhysicalAction::Grapple { target },
            } => self.act(tick, Verb::Grappled, *actor, Some(*target)),
            GameCommand::Combat(CombatCmd::ExecuteDowned { attacker, victim }) => {
                self.act(tick, Verb::Executed, *attacker, Some(*victim));
            }
            GameCommand::Combat(CombatCmd::ReviveDowned { mobile, rescuer })
                if mobile == rescuer =>
            {
                self.act(tick, Verb::GotUp, *mobile, None);
            }
            GameCommand::Combat(CombatCmd::ReviveDowned { mobile, rescuer }) => {
                self.act(tick, Verb::Revived, *rescuer, Some(*mobile));
            }
            GameCommand::Hide {
                mobile,
                stealth_steps,
            } => self.hide(tick, *mobile, *stealth_steps),
            GameCommand::Reveal { mobile } => {
                self.hidden.insert(*mobile, false);
            }
            GameCommand::Creature(CreatureCmd::Tame { tamer, creature }) => {
                self.act(tick, Verb::Tamed, *tamer, Some(*creature));
            }
            GameCommand::AbsorbEssence { explorer, .. } => {
                self.act(tick, Verb::Absorbed, *explorer, None);
            }
            GameCommand::Labyrinth(LabyrinthCmd::EnterPortal { mobile, .. }) => {
                self.act(tick, Verb::TookPortal, *mobile, None);
            }
            GameCommand::DropItem {
                mobile,
                item,
                target,
            } => {
                let (within, spot) = match target {
                    DropTarget::Ground { facet, pos } => (None, Some((*facet, *pos))),
                    DropTarget::Container { container, .. } => (Some(*container), None),
                    DropTarget::Stack { stack } => (Some(*stack), None),
                };
                self.handle(tick, Verb::PutDown, *mobile, *item, within, spot);
            }
            _ => {}
        }
        self.cause = Some(Cause {
            id: logged.id,
            command,
            corpse: None,
            killed: None,
        });
    }

    /// What `item` was in or on when the op `op` was logged; `None` when it was put nowhere in
    /// the stretch.
    pub(crate) fn home(&self, item: Serial, op: u64) -> Option<Home> {
        let put = self.homes.get(&item)?.iter();
        put.rev().find(|&&(at, _)| at <= op).map(|&(_, home)| home)
    }

    /// `relation` began, or `ended`: keeps what it says of where an item is.
    fn rehome(&mut self, relation: &SnapshotRelation, ended: bool) {
        let home = match (relation.kind, &relation.target) {
            (RelationKind::InFacet, _) => Home::Ground,
            (RelationKind::ContainedIn, RelationTarget::Entity(container)) => Home::In(*container),
            (RelationKind::EquippedBy | RelationKind::HeldBy, RelationTarget::Entity(mobile)) => {
                Home::On(*mobile)
            }
            _ => return,
        };
        if relation.subject.is_mobile() {
            return;
        }
        let homes = self.homes.entry(relation.subject).or_default();
        if !ended {
            homes.push((self.op, home));
        } else if homes.is_empty() {
            homes.push((0, home));
        }
    }

    /// The command being read took `item` from `origin`. An item lifted off the ground keeps its
    /// facet while it is on the cursor, so no relation that ended says where it was.
    fn taken_from(&mut self, item: Serial, origin: LiftOrigin) {
        let Some(command) = self.cause.as_ref().map(|cause| cause.id) else {
            return;
        };
        let homes = self.homes.entry(item).or_default();
        if homes.first().is_none_or(|&(at, _)| at > command) {
            let home = match origin {
                LiftOrigin::Ground { .. } => Home::Ground,
                LiftOrigin::Container { container } => Home::In(container),
                LiftOrigin::Equipped { mobile, .. } => Home::On(mobile),
            };
            homes.insert(0, (0, home));
        }
    }

    fn fact(&mut self, tick: u64, fact: Fact, caused: bool) {
        match &fact {
            Fact::AddRelation(relation) => self.rehome(relation, false),
            Fact::RemoveRelation(relation) => self.rehome(relation, true),
            _ => {}
        }
        match fact {
            Fact::SetComponent { serial, component } => match component {
                SnapshotComponent::Position(pos) => {
                    self.unplaced = Some((serial, pos.0));
                    if caused && self.walks(serial) {
                        self.stepped(tick, serial, pos.0);
                    }
                }
                SnapshotComponent::Hidden(_) => {
                    self.hidden.insert(serial, true);
                }
                SnapshotComponent::Name(name) if caused => {
                    if let (Some(cause), Some(of)) =
                        (&mut self.cause, name.0.strip_prefix(CORPSE_NAME_PREFIX))
                    {
                        cause.corpse = Some((serial, of.to_string()));
                    }
                }
                SnapshotComponent::Downed(_) if caused => self.fell(tick, Verb::Fell, serial),
                SnapshotComponent::Dead(_) | SnapshotComponent::Permadead(_) if caused => {
                    self.lies(serial);
                    self.fell(tick, Verb::Died, serial);
                }
                SnapshotComponent::LiftOrigin(origin) if caused => {
                    self.taken_from(serial, origin);
                    self.lifted(tick, serial, origin);
                }
                _ => {}
            },
            Fact::RemoveComponent {
                serial,
                kind: ComponentKind::Hidden,
            } => {
                self.hidden.insert(serial, false);
            }
            Fact::AddRelation(relation) if relation.kind == RelationKind::InFacet => {
                if let (RelationTarget::Facet(facet), Some((serial, pos))) =
                    (relation.target, self.unplaced)
                    && serial == relation.subject
                {
                    self.unplaced = None;
                    self.placed(serial, facet, pos, caused);
                }
            }
            Fact::Despawn { serial } if caused && serial.is_mobile() => {
                // A creature that dies leaves a corpse; one taken off the world does not.
                self.lies(serial);
                if let Some((_, name)) = self.cause.as_mut().and_then(|cause| cause.corpse.take()) {
                    self.names.insert(serial, name);
                    self.fell(tick, Verb::Died, serial);
                }
            }
            // What decays, or goes with its floor, lies on the ground, and so does all that was
            // in it.
            Fact::Despawn { serial } if caused && self.clears_the_ground() => {
                let homes = self.homes.entry(serial).or_default();
                if homes.is_empty() {
                    homes.push((0, Home::Ground));
                }
            }
            _ => {}
        }
    }

    /// Whether the command being read is a step of `serial`.
    fn walks(&self, serial: Serial) -> bool {
        matches!(&self.cause, Some(Cause { command: GameCommand::Move { mobile, .. }, .. })
            if *mobile == serial)
    }

    /// Whether the command being read takes things off the ground, with all they hold.
    fn clears_the_ground(&self) -> bool {
        let command = self.cause.as_ref().map(|cause| &cause.command);
        matches!(
            command,
            Some(
                GameCommand::DecayCorpse { .. }
                    | GameCommand::Litter(LitterCmd::Decay { .. })
                    | GameCommand::Labyrinth(LabyrinthCmd::ClearFloor { .. })
            )
        )
    }

    /// `serial` walked to `pos`, on the facet it was on. One not placed before stood a step
    /// away until now.
    fn stepped(&mut self, tick: u64, serial: Serial, pos: Point3D) {
        self.walked.insert(serial, tick);
        if let Some((_, last)) = self.places.get_mut(&serial) {
            *last = pos;
            return;
        }
        self.places.insert(serial, (None, pos));
        let mut open = self.waiting.remove(&serial).unwrap_or_default();
        for &index in &open {
            let act = &mut self.acts[index];
            act.unmoved.retain(|&other| other != serial);
            if self.spot.reaches(pos) {
                act.facetless.push(serial);
            }
        }
        if self.spot.reaches(pos) && !open.is_empty() {
            self.waiting.entry(serial).or_default().append(&mut open);
        }
    }

    /// `serial` now stands at `pos` in `facet`. If it walked, it was on that facet all along;
    /// if something else moved it, where its open acts happened is unknown.
    fn placed(&mut self, serial: Serial, facet: Facet, pos: Point3D, caused: bool) {
        let walked = caused && self.walks(serial);
        for index in self.waiting.remove(&serial).unwrap_or_default() {
            let act = &mut self.acts[index];
            act.unmoved.retain(|&other| other != serial);
            let there = act.facetless.contains(&serial);
            act.facetless.retain(|&other| other != serial);
            act.here |= walked && there && facet == self.spot.facet;
        }
        self.places.insert(serial, (Some(facet), pos));
    }

    /// The command being read killed `serial`: its corpse, if it left one, lies where it stood
    /// since it last moved, so its open acts happened there or a walk away on that facet.
    fn lies(&mut self, serial: Serial) {
        let corpse = self.cause.as_ref().and_then(|cause| cause.corpse.as_ref());
        let Some(&(Some(facet), pos)) = corpse.and_then(|(corpse, _)| self.places.get(corpse))
        else {
            return;
        };
        for index in self.waiting.remove(&serial).unwrap_or_default() {
            let act = &mut self.acts[index];
            act.here |= if act.unmoved.contains(&serial) {
                self.spot.covers(facet, pos)
            } else {
                act.facetless.contains(&serial) && facet == self.spot.facet
            };
            act.unmoved.retain(|&other| other != serial);
            act.facetless.retain(|&other| other != serial);
        }
        self.places.insert(serial, (Some(facet), pos));
    }

    /// `mobile` hid. Every step taken in hiding is logged as a `Hide` with the steps left, so
    /// only one that found it in sight is told.
    fn hide(&mut self, tick: u64, mobile: Serial, stealth_steps: u16) {
        let went_hidden = match self.hidden.insert(mobile, true) {
            Some(hidden) => !hidden,
            // Nothing says yet: a step leaves steps to take, or is the last one, just walked.
            None => stealth_steps == 0 && self.walked.get(&mobile) != Some(&tick),
        };
        if went_hidden {
            self.act(tick, Verb::Vanished, mobile, None);
        }
    }

    /// The command being read brought `serial` down.
    fn fell(&mut self, tick: u64, verb: Verb, serial: Serial) {
        let Some(cause) = &mut self.cause else {
            return;
        };
        // An execution is told as one, and a death for good is a death.
        if matches!(
            cause.command,
            GameCommand::Combat(CombatCmd::ExecuteDowned { .. })
        ) || (verb == Verb::Died && cause.killed.replace(serial) == Some(serial))
        {
            return;
        }
        let by = match &cause.command {
            GameCommand::Combat(CombatCmd::KnockoutMobile { attacker, .. }) => *attacker,
            GameCommand::Combat(CombatCmd::PoisonDamage { source, .. }) => *source,
            command => command.actor(),
        };
        self.act(tick, verb, serial, by.filter(|&by| by != serial));
    }

    /// The command being read put `item` on a cursor, taken from `origin`.
    fn lifted(&mut self, tick: u64, item: Serial, origin: LiftOrigin) {
        let Some(&GameCommand::LiftItem { mobile, .. }) =
            self.cause.as_ref().map(|cause| &cause.command)
        else {
            return;
        };
        let within = match origin {
            LiftOrigin::Ground { .. } => None,
            LiftOrigin::Container { container } => Some(container),
            // Taking off what one wears.
            LiftOrigin::Equipped { .. } => return,
        };
        self.handle(tick, Verb::PickedUp, mobile, item, within, None);
    }

    /// `who` took or left `item`; `spot` is the tile it named, if any.
    fn handle(
        &mut self,
        tick: u64,
        verb: Verb,
        who: Serial,
        item: Serial,
        within: Option<Serial>,
        spot: Option<(Facet, Point3D)>,
    ) {
        let act = Act {
            tick,
            op: self.op,
            verb,
            who,
            whom: Some(item),
            within,
            here: spot.is_some_and(|(facet, pos)| self.spot.covers(facet, pos)),
            unmoved: Vec::new(),
            facetless: Vec::new(),
        };
        self.add(act, &[who]);
    }

    fn act(&mut self, tick: u64, verb: Verb, who: Serial, whom: Option<Serial>) {
        let act = Act {
            tick,
            op: self.op,
            verb,
            who,
            whom,
            within: None,
            here: false,
            unmoved: Vec::new(),
            facetless: Vec::new(),
        };
        match whom {
            Some(whom) => self.add(act, &[who, whom]),
            None => self.add(act, &[who]),
        }
    }

    /// Keeps `act`, if it happened in time, unless everyone `involved` is known to have been
    /// elsewhere.
    fn add(&mut self, mut act: Act, involved: &[Serial]) {
        if act.tick > self.until {
            return;
        }
        for &serial in involved {
            match self.places.get(&serial) {
                Some(&(Some(facet), pos)) => act.here |= self.spot.covers(facet, pos),
                Some(&(None, pos)) if self.spot.reaches(pos) => act.facetless.push(serial),
                Some(_) => {}
                None => act.unmoved.push(serial),
            }
        }
        if !act.here && !act.is_open() {
            return;
        }
        for &serial in act.unmoved.iter().chain(&act.facetless) {
            self.waiting
                .entry(serial)
                .or_default()
                .push(self.acts.len());
        }
        self.acts.push(act);
    }
}
