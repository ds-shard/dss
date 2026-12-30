//! The whole loop of the game (RFC-0033 §2, §3.3, §7), played by packets on Rafdonia's own land
//! and the cavern as its seed digs it: an explorer is made, goes down through the Blue portal,
//! finds a nest, fights, loots, is cast back, turns stones into gold and gold into armor, and
//! goes down again better off. Nobody helps it: no command of the shard's, no item it did not
//! earn. Its eyes are the world itself, but everything it does is a packet a client sends.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use uo_data::{RafdoniaTerrain, StepOutcome};

use super::floor1_shape::replays;
use super::portals::sent;
use super::*;
use crate::armor::WornArmor;
use crate::cavern;
use crate::floor1::MAGIC_STONE;
use crate::plaza::play_rafdonia_plaza;
use crate::uses::BANDAGE_TYPE;
use crate::weight;

pub(super) const FLOOR1: Facet = Facet::Trammel;
pub(super) const FLOOR2: Facet = Facet::Ilshenar;
/// Ticks each stretch of the timetable lasts here (`hurry.rs`), long enough to reach a nest,
/// fight in it and tend one's wounds between the fights, or sleep off a knockout.
const STRETCH: u16 = 6_000;
/// The same, once it has nothing left to do on the floor but wait.
pub(super) const WAIT: u16 = 20;
/// How many ticks for a shard to start at are looked over for a short way to the goblins, and
/// how many of the best are walked in thought.
const BOOTS: u64 = 256;
const WALKED: usize = 4;
/// Ticks of a running step.
pub(super) const STEP: u64 = 4;
/// Ticks the longest fight may last.
const FIGHT: u64 = 1_200;
/// Ticks from one bandage to the next: a little more than one takes with 20 Dexterity
/// (`healing.rs`).
const BANDAGE: u64 = 312;
/// How near a goblin is when it comes for somebody (`creatures.rs`), and brings its kin along.
const NEAR: u16 = 8;

/// What an explorer here may buy to wear or wield, by the name its shop gives it, with the layer
/// it is worn on.
const WORN: [(&str, u16, Layer); 7] = [
    ("ringmail tunic", 0x13EC, Layer::InnerTorso),
    ("chainmail coif", 0x13BB, Layer::Helm),
    ("norse helm", 0x140E, Layer::Helm),
    ("chainmail tunic", 0x13BF, Layer::InnerTorso),
    ("chainmail leggings", 0x13BE, Layer::Pants),
    ("ringmail sleeves", 0x13EE, Layer::Arms),
    ("ringmail gloves", 0x13EB, Layer::Gloves),
];
/// How far from a nest a way keeps where it can, and how many steps of a detour each step nearer
/// is worth.
const KEEP_OFF: u16 = 16;
const TOLL: u32 = 2;
/// How far a nest reaches at most from where one stands in it or by it.
const AT_THE_NEST: u16 = 120;
/// The armor the first expedition pays for.
const SUIT: [&str; 2] = ["ringmail tunic", "chainmail coif"];

/// The explorer and the shard it plays on.
pub(super) struct Expedition {
    pub(super) state: ShardState,
    pub(super) rx: mpsc::Receiver<NetCommand>,
    /// The connection of the one who plays, and its explorer.
    pub(super) session: SessionId,
    pub(super) me: Serial,
    pub(super) opened: Arc<ClientData>,
    /// Sequence of the next step.
    pub(super) step: u8,
    /// The tick its last bandage is done at.
    pub(super) tended: u64,
    /// How many times it was knocked out.
    pub(super) falls: u32,
    /// Everything it and whoever else is connected were sent since [`Self::look_back`].
    pub(super) seen: Vec<(SessionId, ServerPacket)>,
}

/// A packet known only by its number: `id`, then `fields`.
pub(super) fn raw(packet_id: u8, fields: &[&[u8]]) -> ClientPacket {
    let mut raw = vec![packet_id];
    for field in fields {
        raw.extend_from_slice(field);
    }
    ClientPacket::Unknown { packet_id, raw }
}

/// The middle of the nest of `people`, as the floor's plan calls them, nearest to `at`.
pub(super) fn nest_by(people: &str, at: Point3D) -> Point3D {
    let nests = cavern::embedded().nests(people).map(|nest| nest.middle);
    let nearest = nests.min_by_key(|nest| nest.chebyshev_distance(at));
    nearest.unwrap_or(at)
}

impl Expedition {
    /// A shard that plays Rafdonia as `uo-server --rafdonia` does, and a swordsman straight from
    /// the creation screen. The shard starts at tick `boot`: the tick its first cycle opens at
    /// draws where explorers arrive.
    pub(super) async fn new(boot: u64) -> Result<Self, String> {
        let worn = WORN.map(|(_, graphic, layer)| (graphic, layer));
        // Gold, magic stones and bandages.
        let bare = bare_land(&worn, &[0x0EED, 0x0F10, 0x0E21])?;
        let (width, height) = Facet::Felucca.dimensions();
        let island = RafdoniaTerrain::new(42, width, height).map_err(|e| e.to_string())?;
        let island = Arc::new(island);
        let floor = crate::floor1::map(&crate::Content::test_embedded().plans, 42)
            .map_err(|e| e.to_string())?;
        let below = crate::wilds::embedded()
            .map(42)
            .map_err(|e| e.to_string())?;
        let land = bare
            .with_land(FLOOR1, Arc::new(floor))
            .and_then(|land| land.with_land(FLOOR2, Arc::new(below)))
            .and_then(|land| land.with_land(Facet::Felucca, island.clone()));
        let opened = Arc::new(land.map_err(|e| e.to_string())?);
        let plaza = island.plaza();
        let mut config = ShardConfig {
            spawn: (Facet::Felucca, plaza),
            terrain: Some(Arc::clone(&opened)),
            rafdonia: Some(island),
            live_map: true,
            labyrinth_hurry: Some(STRETCH),
            starter_horse: false,
            ..ShardConfig::default()
        };
        play_rafdonia_plaza(&mut config, plaza);

        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel(1 << 16);
        let state = ShardState::new(
            config,
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick: tick + boot,
            },
        );
        let mut new = Self {
            state,
            rx,
            session: SessionId(1),
            me: Serial::ZERO,
            opened,
            step: 0,
            tended: 0,
            falls: 0,
            seen: Vec::new(),
        };
        new.is_born("Ann", 7).await?;
        Ok(new)
    }

    /// Plays from here on as `name`, a swordsman straight from the creation screen of `account`,
    /// on the connection `self.session`.
    pub(super) async fn is_born(&mut self, name: &str, account: u64) -> Result<(), String> {
        // The login before the creation screen is `session.rs`'s to test.
        let session = self.state.sessions.entry(self.session).or_default();
        session.account = Some(account);
        self.state.online_accounts.insert(account, self.session);
        // Swordsmanship, Tactics, Healing and Alchemy, by the numbers the screen has for them.
        let swordsman = CharacterCreation {
            strength: 60,
            dexterity: 20,
            intelligence: 10,
            skills: vec![(40, 50), (27, 40), (17, 30), (0, 0)],
            ..creation(name)
        };
        self.act(ClientPacket::CreateCharacter(swordsman), 2).await;
        let born = self.state.session_to_serial.get(&self.session);
        self.me = *born.ok_or("no explorer")?;
        Ok(())
    }

    /// The tick to start a shard at so that its explorer arrives a short run from a nest of
    /// `people`, as the floor's plan calls them. Explorers arrive anywhere on the floor (RFC-0045 §3), mostly minutes away from a nest, so one
    /// shard is asked where the others' would.
    pub(super) async fn boot_near(people: &str) -> Result<u64, String> {
        let mut scout = Self::new(0).await?;
        while scout.state.world.active_cycle().is_none() {
            scout.wait(1).await;
        }
        let opens = scout.state.world.active_cycle();
        let opens = opens.map(|(_, cycle)| cycle.start_tick).ok_or("a cycle")?;
        let mut near: Vec<(u16, u64, Point3D)> = (0..BOOTS)
            .map(|boot| {
                let at = scout.state.landing(opens + boot, scout.me);
                (nest_by(people, at).chebyshev_distance(at), boot, at)
            })
            .collect();
        near.sort_unstable_by_key(|&(far, boot, _)| (far, boot));
        near.truncate(WALKED);
        let ways = near.into_iter().filter_map(|(_, boot, at)| {
            let way = scout.way_from(FLOOR1, at, nest_by(people, at), 4).ok()?;
            Some((way.len(), boot))
        });
        let (_, boot) = ways.min().ok_or("no way to any of them")?;
        Ok(boot)
    }

    /// Sends `packet` and lets `ticks` go by.
    pub(super) async fn act(&mut self, packet: ClientPacket, ticks: u64) {
        self.state.enqueue(NetEvent::Packet {
            session: self.session,
            client_version: ClientVersion::DEFAULT_CLASSIC_UO,
            packet,
        });
        self.wait(ticks).await;
    }

    pub(super) async fn wait(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.state.run_tick(0.05).await;
            for (to, packet) in sent(&mut self.rx) {
                if to == self.session && matches!(packet, ServerPacket::MoveReject { .. }) {
                    self.step = 0;
                }
                self.seen.push((to, packet));
            }
        }
    }

    /// What it was sent since the last call.
    pub(super) fn look_back(&mut self) -> Vec<ServerPacket> {
        let seen = std::mem::take(&mut self.seen).into_iter();
        let own = seen.filter(|(to, _)| *to == self.session);
        own.map(|(_, packet)| packet).collect()
    }

    pub(super) fn place(&self) -> Result<(Facet, Point3D), String> {
        let me = self.state.world.mobile_snapshot(self.me);
        me.map(|me| (me.facet, me.pos)).map_err(|e| e.to_string())
    }

    pub(super) fn pack(&self) -> Result<Serial, String> {
        self.state.worn_backpack(self.me).ok_or("no pack".into())
    }

    /// Units of `item_type` in its pack.
    pub(super) fn carried(&self, item_type: &str) -> Result<u32, String> {
        let inside = self.state.world.items_in_container(self.pack()?);
        let stacks = inside.map_err(|e| e.to_string())?.into_iter();
        Ok(stacks
            .filter_map(|item| self.state.world.item_stack(item).ok())
            .filter(|stack| stack.item_type.as_deref() == Some(item_type))
            .map(|stack| u32::from(stack.amount))
            .sum())
    }

    pub(super) async fn say(&mut self, text: &str) {
        let speech = ClientPacket::UnicodeSpeechRequest {
            speech_type: 0,
            hue: 0,
            font: 3,
            lang: "ENU".to_string(),
            keywords: Vec::new(),
            text: text.to_string(),
        };
        self.act(speech, 2).await;
    }

    /// The steps of a way to within `reach` tiles of `to`, as a client's pathfinder finds one on
    /// the land it has.
    pub(super) fn way(&self, to: Point3D, reach: u16) -> Result<Vec<Direction>, String> {
        let (facet, from) = self.place()?;
        self.way_from(facet, from, to, reach)
    }

    /// [`Self::way`], for someone who stands at `from`.
    pub(super) fn way_from(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
        reach: u16,
    ) -> Result<Vec<Direction>, String> {
        let land = self.state.config.terrain.as_ref().ok_or("land")?;
        let fallen_in = self.state.world.barriers(facet);
        // Nobody walks through a nest who can go round it, but for the one they go to or leave.
        let toll = |at: Point3D| {
            let on_the_way = [from, to].map(|end| at.chebyshev_distance(end) > AT_THE_NEST);
            let nest = facet == FLOOR1
                && on_the_way == [true, true]
                && cavern::embedded().by_a_nest(at.x, at.y, KEEP_OFF);
            if nest { TOLL } else { 0 }
        };
        // Weighed three times, it finds a good way fast rather than the best one.
        let far = |at: Point3D| 3 * u32::from(at.chebyshev_distance(to));
        let mut open = BinaryHeap::from([Reverse((far(from), 0, from.x, from.y, from.z))]);
        let mut came = BTreeMap::from([((from.x, from.y), None)]);
        while let Some(Reverse((_, steps, x, y, z))) = open.pop() {
            let here = Point3D::new(x, y, z);
            if here.chebyshev_distance(to) <= reach {
                let mut way = Vec::new();
                let mut at = (x, y);
                while let Some(&Some((before, direction))) = came.get(&at) {
                    way.push(direction);
                    at = before;
                }
                way.reverse();
                return Ok(way);
            }
            for facing in 0..8 {
                let (facing, _) = Direction::from_wire(facing);
                let Ok(StepOutcome::Stepped {
                    position: next,
                    direction,
                }) = land.resolve_step(facet, here, facing)
                else {
                    continue;
                };
                let barred = fallen_in.contains(&(next.x, next.y));
                if direction == facing && !barred && !came.contains_key(&(next.x, next.y)) {
                    came.insert((next.x, next.y), Some(((x, y), facing)));
                    let steps = steps + 1 + toll(next);
                    open.push(Reverse((steps + far(next), steps, next.x, next.y, next.z)));
                }
            }
        }
        Err(format!("no way from {from:?} to {to:?}"))
    }

    /// Runs to within `reach` tiles of `to`, or until `enough` or a portal takes it elsewhere.
    pub(super) async fn go(
        &mut self,
        to: Point3D,
        reach: u16,
        enough: impl Fn(&Self) -> bool,
    ) -> Result<(), String> {
        let (facet, _) = self.place()?;
        // Someone in the way makes it look for another.
        for _ in 0..20 {
            let way = self.way(to, reach)?;
            if way.is_empty() {
                return Ok(());
            }
            for direction in way {
                let (_, before) = self.place()?;
                let me = self.state.world.mobile_snapshot(self.me);
                let turns = me.is_ok_and(|me| me.direction != direction);
                for ticks in [0, STEP].into_iter().skip(usize::from(!turns)) {
                    let step = ClientPacket::MoveRequest {
                        direction,
                        running: true,
                        sequence: self.step,
                        fastwalk_key: 0,
                    };
                    self.step = self.step.checked_add(1).unwrap_or(1);
                    self.act(step, ticks).await;
                }
                let (now, at) = self.place()?;
                if now != facet || self.is_gone() || enough(self) {
                    return Ok(());
                }
                if at == before {
                    self.comes_to().await;
                    break;
                }
            }
        }
        Err(format!("never got to {to:?}"))
    }

    /// The creatures within `range` tiles, nearest first.
    pub(super) fn foes(&self, range: u16) -> Result<Vec<(u16, Serial)>, String> {
        let (facet, at) = self.place()?;
        let near = self.state.world.mobiles_in_range(facet, at, range);
        let mut foes: Vec<(u16, Serial)> = near
            .into_iter()
            .filter(|&other| self.state.world.creature(other).is_some())
            .filter_map(|other| {
                let there = self.state.world.mobile_snapshot(other).ok()?.pos;
                Some((there.chebyshev_distance(at), other))
            })
            .collect();
        foes.sort_unstable();
        Ok(foes)
    }

    /// The goblin to pick a fight with: the one with the fewest others around it, then the
    /// nearest.
    pub(super) fn straggler(&self) -> Result<Serial, String> {
        let foes = self.foes(90)?;
        let there = |foe| self.state.world.mobile_snapshot(foe).map(|foe| foe.pos);
        let alone = foes.iter().filter_map(|&(far, foe)| {
            let at = there(foe).ok()?;
            let others = foes.iter().filter_map(|&(_, other)| there(other).ok());
            let around = others.filter(|other| other.chebyshev_distance(at) <= NEAR);
            Some((around.count(), far, foe))
        });
        // One already upon it leaves no choice.
        match foes.first() {
            Some(&(0..=3, foe)) => Ok(foe),
            _ => alone.min().map(|(.., foe)| foe).ok_or("no goblin".into()),
        }
    }

    /// Lies where it was knocked out, if it was, until it wakes (RFC-0033 §6). A knockout costs
    /// time, not the expedition: only a fall for good would.
    pub(super) async fn comes_to(&mut self) {
        if self.state.world.downed(self.me).is_some() {
            self.falls += 1;
        }
        while self.state.world.downed(self.me).is_some() {
            self.wait(STEP).await;
        }
    }

    /// Whether it fell for good.
    pub(super) fn is_gone(&self) -> bool {
        self.state.world.permadead(self.me).is_some()
    }

    /// The floor is still open: what it came for is not in its pack yet.
    pub(super) fn in_time(&self) -> Result<(), String> {
        let below = [FLOOR1, FLOOR2].contains(&self.place()?.0);
        assert!(below, "the floor closed on its fights");
        Ok(())
    }

    /// Its hits, and how many it has when well.
    pub(super) fn hits(&self) -> Result<(u16, u16), String> {
        let vitals = self.state.world.vitals_of(self.me);
        vitals
            .map(|vitals| (vitals.hits, vitals.hits_max))
            .map_err(|e| e.to_string())
    }

    /// Puts one of the bandages it was born with on itself, once hurt and done with the last. On
    /// a poisoned wound it would be wasted on so new a healer.
    pub(super) async fn bandage(&mut self) -> Result<(), String> {
        let (hits, well) = self.hits()?;
        let poisoned = self.state.world.poison_of(self.me).is_some();
        if hits == well || poisoned || self.state.tick < self.tended {
            return Ok(());
        }
        let inside = self.state.world.items_in_container(self.pack()?);
        let mut inside = inside.map_err(|e| e.to_string())?.into_iter();
        let bandage = inside.find(|&item| {
            let stack = self.state.world.item_stack(item);
            stack.is_ok_and(|stack| stack.item_type.as_deref() == Some(BANDAGE_TYPE))
        });
        // With none left, time heals too.
        if let Some(bandage) = bandage {
            self.use_on(bandage, self.me).await?;
        }
        self.tended = self.state.tick + BANDAGE;
        Ok(())
    }

    /// Double-clicks `serial`.
    pub(super) async fn double_click(&mut self, serial: Serial) {
        let paperdoll = false;
        self.act(ClientPacket::DoubleClick { serial, paperdoll }, 1)
            .await;
    }

    /// Double-clicks `item` and picks `whom` when asked whom to use it on.
    pub(super) async fn use_on(&mut self, item: Serial, whom: Serial) -> Result<(), String> {
        self.look_back();
        self.double_click(item).await;
        self.pick(whom).await
    }

    /// Picks `whom` with the cursor it was just given.
    pub(super) async fn pick(&mut self, whom: Serial) -> Result<(), String> {
        let seen = self.look_back();
        let cursor = seen.iter().find_map(|packet| match packet {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        });
        let picked = ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor: cursor.ok_or("nobody asked it to pick anyone")?,
            flags: 0,
            serial: whom,
            x: 0,
            y: 0,
            z: 0,
            graphic: 0,
        };
        self.act(picked, 1).await;
        Ok(())
    }

    /// Goes back to `camp`, out of the nest's sight, with less than `hurt` percent of its hits,
    /// and tends its wounds there until it has `well` percent or a foe finds it.
    pub(super) async fn rest(&mut self, camp: Point3D, hurt: u16, well: u16) -> Result<(), String> {
        let found = |ann: &Self| ann.foes(1).is_ok_and(|foes| !foes.is_empty());
        let has = |ann: &Self, percent| {
            let hits = ann.hits();
            hits.is_ok_and(|(hits, most)| hits * 100 >= most * percent)
        };
        if has(self, hurt) || found(self) {
            return Ok(());
        }
        self.go(camp, 3, found).await?;
        while !has(self, well) && !found(self) {
            self.bandage().await?;
            self.wait(STEP).await;
            self.comes_to().await;
            self.in_time()?;
        }
        Ok(())
    }

    /// Fights `foe` until it dies, and returns where it stood last, or `None` when the foe was
    /// the better one, or lost its nerve and got away.
    pub(super) async fn slay(&mut self, foe: Serial) -> Result<Option<Point3D>, String> {
        self.act(ClientPacket::WarModeRequest { war_mode: true }, 1)
            .await;
        self.act(ClientPacket::AttackRequest { serial: foe }, 1)
            .await;
        let (mut last, falls) = (self.place()?.1, self.falls);
        for _ in 0..FIGHT / STEP {
            let Ok(there) = self.state.world.mobile_snapshot(foe) else {
                return Ok(Some(last));
            };
            last = there.pos;
            if last.chebyshev_distance(self.place()?.1) > 1 {
                self.go(last, 1, |_| true).await?;
            } else {
                self.bandage().await?;
                self.wait(STEP).await;
            }
            self.comes_to().await;
            if self.falls > falls || self.is_gone() {
                return Ok(None);
            }
            self.in_time()?;
        }
        Ok(None)
    }

    /// Opens the corpse nearest to `at` and puts its magic stones in the pack.
    pub(super) async fn loot(&mut self, at: Point3D) -> Result<(), String> {
        self.go(at, 1, |_| false).await?;
        let (facet, here) = self.place()?;
        let corpses = self.state.world.items_in_range(facet, here, 2).into_iter();
        for corpse in corpses {
            let stack = self.state.world.item_stack(corpse);
            if stack.is_ok_and(|stack| stack.graphic == uo_ecsr::CORPSE_GRAPHIC) {
                self.double_click(corpse).await;
                for item in self
                    .state
                    .world
                    .items_in_container(corpse)
                    .unwrap_or_default()
                {
                    let stack = self.state.world.item_stack(item);
                    if let Ok(stack) = stack
                        && stack.item_type.as_deref() == Some(MAGIC_STONE)
                    {
                        self.lift(item, stack.amount).await;
                        self.stow(item).await?;
                    }
                }
            }
        }
        Ok(())
    }

    /// `0x07`: takes `amount` of `item` on the cursor.
    pub(super) async fn lift(&mut self, item: Serial, amount: u16) {
        let (item, amount) = (item.raw().to_be_bytes(), amount.to_be_bytes());
        self.act(raw(0x07, &[&item, &amount]), 1).await;
    }

    /// `0x08`: drops what it holds into its pack.
    pub(super) async fn stow(&mut self, item: Serial) -> Result<(), String> {
        let pack = self.pack()?.raw().to_be_bytes();
        let anywhere = [0xFF, 0xFF, 0xFF, 0xFF, 0, 0];
        let item = item.raw().to_be_bytes();
        self.act(raw(0x08, &[&item, &anywhere, &pack]), 1).await;
        Ok(())
    }

    /// `0x13`: wears what it holds.
    pub(super) async fn wear(&mut self, item: Serial, layer: Layer) {
        let (item, me) = (item.raw().to_be_bytes(), self.me.raw().to_be_bytes());
        self.act(raw(0x13, &[&item, &[layer.to_wire()], &me]), 1)
            .await;
    }

    /// Goes to the post of the one called `name` and says `text`.
    pub(super) async fn ask(&mut self, name: &str, text: &str) -> Result<(), String> {
        let npcs = self.state.config.npcs.iter();
        let post = npcs.filter(|npc| npc.name.starts_with(name));
        let post = post.map(|npc| npc.home).next().ok_or(name)?;
        self.go(post, 2, |_| false).await?;
        // The townsfolk have a day of their own, so whoever is not at the post is walked up to.
        let (facet, _) = self.place()?;
        let near = self.state.world.mobiles_in_range(facet, post, 18);
        let who = near.into_iter().find(|&serial| {
            let who = self.state.world.mobile_snapshot(serial);
            who.is_ok_and(|who| who.name.starts_with(name))
        });
        if let Some(who) = who {
            let at = self.state.world.mobile_snapshot(who);
            let at = at.map_err(|e| e.to_string())?.pos;
            self.go(at, 2, |_| false).await?;
        }
        self.look_back();
        self.say(text).await;
        Ok(())
    }

    /// Buys as many of each of `wares` as it says from the shop that just opened, in that order
    /// and as far as its gold goes. Returns what it bought.
    pub(super) async fn buy<'a>(
        &mut self,
        wares: &[(&'a str, u16)],
    ) -> Result<Vec<&'a str>, String> {
        let mut gold = weight::gold_inside(&self.state.world, self.pack()?);
        let seen = self.look_back();
        let (mut vendor, mut serials, mut names) = (None, Vec::new(), Vec::new());
        for packet in &seen {
            match packet {
                ServerPacket::OpenContainer { serial, .. } => vendor = Some(*serial),
                // Last first, as the gump wants them.
                ServerPacket::ContainerContents { items, .. } => {
                    serials = items.iter().rev().map(|item| item.serial).collect();
                }
                ServerPacket::VendorBuyList { wares, .. } => {
                    names = wares.clone();
                }
                _ => {}
            }
        }
        let vendor = vendor.ok_or_else(|| format!("no shop opened: {seen:?}"))?;
        let (mut order, mut bought) = (Vec::new(), Vec::new());
        for &(ware, amount) in wares {
            let nth = names.iter().position(|sold| sold.name == ware);
            let sold = nth.and_then(|nth| Some((names[nth].price, serials.get(nth)?)));
            let (price, serial) = sold.ok_or_else(|| format!("no {ware} in {names:?}"))?;
            let paid = u32::from(amount) * price;
            if paid > gold {
                continue;
            }
            gold -= paid;
            order.push(Layer::ShopBuy.to_wire());
            order.extend_from_slice(&serial.raw().to_be_bytes());
            order.extend_from_slice(&amount.to_be_bytes());
            bought.push(ware);
        }
        let len = u16::try_from(8 + order.len()).map_err(|e| e.to_string())?;
        let vendor = vendor.raw().to_be_bytes();
        let order = raw(0x3B, &[&len.to_be_bytes(), &vendor, &[0x02], &order]);
        self.act(order, 1).await;
        let left = weight::gold_inside(&self.state.world, self.pack()?);
        assert_eq!(left, gold, "it paid what the shop asks");
        Ok(bought)
    }

    /// Puts on each of `bought` that is worn or wielded.
    pub(super) async fn put_on(&mut self, bought: &[&str]) -> Result<(), String> {
        for (name, graphic, layer) in WORN {
            if !bought.contains(&name) {
                continue;
            }
            let inside = self.state.world.items_in_container(self.pack()?);
            let mut inside = inside.map_err(|e| e.to_string())?.into_iter();
            let piece = inside.find(|&item| self.state.world.item_graphic(item) == Ok(graphic));
            let piece = piece.ok_or_else(|| format!("no {name} in the pack"))?;
            self.lift(piece, 1).await;
            self.wear(piece, layer).await;
        }
        Ok(())
    }

    /// Steps onto the portal that takes explorers down first, once it stands open.
    pub(super) async fn go_down(&mut self) -> Result<(), String> {
        let blue = self.state.config.labyrinth.ok_or("a plaza")?.blue_at;
        // Whoever was cast back stands on it: it takes a step to be taken.
        if self.place()?.1.chebyshev_distance(blue) == 0 {
            let away = Point3D::new(blue.x + 2, blue.y, blue.z);
            self.go(away, 0, |_| false).await?;
        }
        self.go(blue, 0, |_| false).await?;
        let (facet, _) = self.place()?;
        assert_eq!(facet, FLOOR1, "the Blue portal leads to the first floor");
        self.step = 0;
        self.wait(1).await;
        Ok(())
    }
}

#[tokio::test]
async fn an_explorer_plays_the_whole_loop_and_goes_down_again_better_off() -> Result<(), String> {
    let boot = Expedition::boot_near("goblin_pack").await?;
    let mut ann = Expedition::new(boot).await?;
    let protection = |ann: &Expedition| WornArmor::of(&ann.state.world, ann.me).total();
    let born = ann
        .state
        .world
        .skills_of(ann.me)
        .map_err(|e| e.to_string())?;
    assert_eq!(protection(&ann), 0, "one is born in a shirt");

    // Down through the portal, and to the nearest goblins.
    ann.go_down().await?;
    let (_, landed) = ann.place()?;
    let nest = nest_by("goblin_pack", landed);

    // Fights and loots until it can pay for what it wants, resting out of the nest in between.
    while ann.carried(MAGIC_STONE)? < 8 {
        ann.rest(landed, 90, 90).await?;
        let sees = |ann: &Expedition| ann.foes(10).is_ok_and(|foes| !foes.is_empty());
        if !sees(&ann) {
            ann.go(nest, 4, sees).await?;
        }
        let foe = ann.straggler()?;
        if let Some(fell) = ann.slay(foe).await? {
            ann.loot(fell).await?;
        }
        assert!(!ann.is_gone(), "goblins one by one kill no swordsman");
    }
    let progress = ann.state.world.explorer_progress(ann.me);
    let progress = progress.map_err(|e| e.to_string())?;
    assert!(progress.xp > 0, "the first goblin teaches something");

    // The floor closes, whoever is on it comes back, and the next cycle opens.
    let cycle = |ann: &Expedition| ann.state.world.active_cycle().map(|(_, c)| c.cycle_id);
    ann.state.config.labyrinth_hurry = Some(WAIT);
    for _ in 0..8 * WAIT {
        if cycle(&ann) == Some(2) {
            break;
        }
        ann.wait(1).await;
    }
    assert_eq!(cycle(&ann), Some(2));
    ann.state.config.labyrinth_hurry = Some(STRETCH);
    assert_eq!(ann.place()?.0, Facet::Felucca, "back in Rafdonia");
    ann.act(ClientPacket::WarModeRequest { war_mode: false }, 1)
        .await;

    // Stones into gold, gold into armor, armor on.
    let stones = ann.carried(MAGIC_STONE)?;
    ann.step = 0;
    ann.ask("Livia", "exchange").await?;
    let gold = weight::gold_inside(&ann.state.world, ann.pack()?);
    assert_eq!((ann.carried(MAGIC_STONE)?, gold), (0, stones * 20));
    ann.ask("Petra", "buy").await?;
    let bought = ann.buy(&SUIT.map(|name| (name, 1))).await?;
    assert_eq!(bought, SUIT);
    ann.put_on(&bought).await?;

    // Down again, harder to hurt and better with a sword.
    ann.go_down().await?;
    assert!(protection(&ann) > 0, "what it bought protects it");
    let now = ann
        .state
        .world
        .skills_of(ann.me)
        .map_err(|e| e.to_string())?;
    assert_ne!(now, born, "fighting taught it something");
    let progress = ann.state.world.explorer_progress(ann.me);
    assert_eq!(progress.map(|p| p.cycles_entered), Ok(2));

    replays(&ann.state, &ann.opened, 100)
}
