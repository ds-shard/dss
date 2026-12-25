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

const ME: SessionId = SessionId(1);
const FLOOR1: Facet = Facet::Trammel;
/// Ticks each stretch of the timetable lasts here (`hurry.rs`), long enough to reach a nest,
/// fight in it and tend one's wounds between the fights, or sleep off a knockout.
const STRETCH: u16 = 6_000;
/// The same, once it has nothing left to do on the floor but wait.
const WAIT: u16 = 20;
/// How many ticks for a shard to start at are looked over for a short way to the goblins, and
/// how many of the best are walked in thought.
const BOOTS: u64 = 256;
const WALKED: usize = 4;
/// Ticks of a running step.
const STEP: u64 = 4;
/// Ticks the longest fight may last.
const FIGHT: u64 = 1_200;
/// Ticks from one bandage to the next: a little more than one takes with 20 Dexterity
/// (`healing.rs`).
const BANDAGE: u64 = 312;
/// How near a goblin is when it comes for somebody (`creatures.rs`), and brings its kin along.
const NEAR: u16 = 8;

/// The armor bought, with the layer it is worn on.
const SUIT: [(&str, u16, Layer); 2] = [
    ("ringmail tunic", 0x13EC, Layer::InnerTorso),
    ("chainmail coif", 0x13BB, Layer::Helm),
];

/// The explorer and the shard it plays on.
struct Expedition {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    me: Serial,
    opened: Arc<ClientData>,
    /// Sequence of the next step.
    step: u8,
    /// The tick its last bandage is done at.
    tended: u64,
    /// How many times it was knocked out.
    falls: u32,
    /// Everything it was sent since [`Self::look_back`].
    seen: Vec<ServerPacket>,
}

/// A packet known only by its number: `id`, then `fields`.
fn raw(packet_id: u8, fields: &[&[u8]]) -> ClientPacket {
    let mut raw = vec![packet_id];
    for field in fields {
        raw.extend_from_slice(field);
    }
    ClientPacket::Unknown { packet_id, raw }
}

/// The middle of the goblins' nest nearest to `at`.
fn goblins_by(at: Point3D) -> Point3D {
    let nests = cavern::nests("goblin_pack").map(|nest| nest.middle);
    let nearest = nests.min_by_key(|nest| nest.chebyshev_distance(at));
    nearest.unwrap_or(at)
}

impl Expedition {
    /// A shard that plays Rafdonia as `uo-server --rafdonia` does, and a swordsman straight from
    /// the creation screen. The shard starts at tick `boot`: the tick its first cycle opens at
    /// draws where explorers arrive.
    async fn new(boot: u64) -> Result<Self, String> {
        let worn = SUIT.map(|(_, graphic, layer)| (graphic, layer));
        // Gold, magic stones and bandages.
        let bare = bare_land(&worn, &[0x0EED, 0x0F10, 0x0E21])?;
        let (width, height) = Facet::Felucca.dimensions();
        let island = RafdoniaTerrain::new(42, width, height).map_err(|e| e.to_string())?;
        let island = Arc::new(island);
        let floor = crate::floor1::map(42).map_err(|e| e.to_string())?;
        let land = bare
            .with_land(FLOOR1, Arc::new(floor))
            .and_then(|land| land.with_land(Facet::Felucca, island.clone()));
        let opened = Arc::new(land.map_err(|e| e.to_string())?);
        let plaza = island.plaza();
        let mut config = ShardConfig {
            spawn: (Facet::Felucca, plaza),
            terrain: Some(Arc::clone(&opened)),
            rafdonia: Some(island),
            live_map: true,
            labyrinth_hurry: Some(STRETCH),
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
            me: Serial::ZERO,
            opened,
            step: 0,
            tended: 0,
            falls: 0,
            seen: Vec::new(),
        };
        // The login before the creation screen is `session.rs`'s to test.
        new.state.sessions.entry(ME).or_default().account = Some(7);
        new.state.online_accounts.insert(7, ME);
        // Swordsmanship, Tactics, Healing and Alchemy, by the numbers the screen has for them.
        let swordsman = CharacterCreation {
            strength: 60,
            dexterity: 20,
            intelligence: 10,
            skills: vec![(40, 50), (27, 40), (17, 30), (0, 0)],
            ..creation("Ann")
        };
        new.act(ClientPacket::CreateCharacter(swordsman), 2).await;
        new.me = *new.state.session_to_serial.get(&ME).ok_or("no explorer")?;
        Ok(new)
    }

    /// The tick to start a shard at so that its explorer arrives a short run from some goblins.
    /// They arrive anywhere on the floor (RFC-0045 §3), mostly minutes away from a nest, so one
    /// shard is asked where the others' would.
    async fn boot_near_goblins() -> Result<u64, String> {
        let mut scout = Self::new(0).await?;
        while scout.state.world.active_cycle().is_none() {
            scout.wait(1).await;
        }
        let opens = scout.state.world.active_cycle();
        let opens = opens.map(|(_, cycle)| cycle.start_tick).ok_or("a cycle")?;
        let mut near: Vec<(u16, u64, Point3D)> = (0..BOOTS)
            .map(|boot| {
                let at = scout.state.landing(opens + boot, scout.me);
                (goblins_by(at).chebyshev_distance(at), boot, at)
            })
            .collect();
        near.sort_unstable_by_key(|&(far, boot, _)| (far, boot));
        near.truncate(WALKED);
        let ways = near.into_iter().filter_map(|(_, boot, at)| {
            let way = scout.way_from(FLOOR1, at, goblins_by(at), 4).ok()?;
            Some((way.len(), boot))
        });
        let (_, boot) = ways.min().ok_or("no way to any goblins")?;
        Ok(boot)
    }

    /// Sends `packet` and lets `ticks` go by.
    async fn act(&mut self, packet: ClientPacket, ticks: u64) {
        self.state.enqueue(NetEvent::Packet {
            session: ME,
            client_version: ClientVersion::DEFAULT_CLASSIC_UO,
            packet,
        });
        self.wait(ticks).await;
    }

    async fn wait(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.state.run_tick(0.05).await;
            for (_, packet) in sent(&mut self.rx) {
                if matches!(packet, ServerPacket::MoveReject { .. }) {
                    self.step = 0;
                }
                self.seen.push(packet);
            }
        }
    }

    /// What it was sent since the last call.
    fn look_back(&mut self) -> Vec<ServerPacket> {
        std::mem::take(&mut self.seen)
    }

    fn place(&self) -> Result<(Facet, Point3D), String> {
        let me = self.state.world.mobile_snapshot(self.me);
        me.map(|me| (me.facet, me.pos)).map_err(|e| e.to_string())
    }

    fn pack(&self) -> Result<Serial, String> {
        self.state.worn_backpack(self.me).ok_or("no pack".into())
    }

    /// Units of `item_type` in its pack.
    fn carried(&self, item_type: &str) -> Result<u32, String> {
        let inside = self.state.world.items_in_container(self.pack()?);
        let stacks = inside.map_err(|e| e.to_string())?.into_iter();
        Ok(stacks
            .filter_map(|item| self.state.world.item_stack(item).ok())
            .filter(|stack| stack.item_type.as_deref() == Some(item_type))
            .map(|stack| u32::from(stack.amount))
            .sum())
    }

    async fn say(&mut self, text: &str) {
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
    fn way(&self, to: Point3D, reach: u16) -> Result<Vec<Direction>, String> {
        let (facet, from) = self.place()?;
        self.way_from(facet, from, to, reach)
    }

    /// [`Self::way`], for someone who stands at `from`.
    fn way_from(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
        reach: u16,
    ) -> Result<Vec<Direction>, String> {
        let land = self.state.config.terrain.as_ref().ok_or("land")?;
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
                if direction == facing && !came.contains_key(&(next.x, next.y)) {
                    came.insert((next.x, next.y), Some(((x, y), facing)));
                    let steps = steps + 1;
                    open.push(Reverse((steps + far(next), steps, next.x, next.y, next.z)));
                }
            }
        }
        Err(format!("no way from {from:?} to {to:?}"))
    }

    /// Runs to within `reach` tiles of `to`, or until `enough` or a portal takes it elsewhere.
    async fn go(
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
                if now != facet || enough(self) {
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
    fn foes(&self, range: u16) -> Result<Vec<(u16, Serial)>, String> {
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
    fn straggler(&self) -> Result<Serial, String> {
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
    async fn comes_to(&mut self) {
        if self.state.world.downed(self.me).is_some() {
            self.falls += 1;
        }
        while self.state.world.downed(self.me).is_some() {
            self.wait(STEP).await;
        }
        let dead = self.state.world.dead(self.me);
        assert!(dead.is_none(), "goblins one by one kill no swordsman");
    }

    /// The floor is still open: what it came for is not in its pack yet.
    fn in_time(&self) -> Result<(), String> {
        assert_eq!(self.place()?.0, FLOOR1, "the floor closed on its fights");
        Ok(())
    }

    /// Its hits, and how many it has when well.
    fn hits(&self) -> Result<(u16, u16), String> {
        let vitals = self.state.world.vitals_of(self.me);
        vitals
            .map(|vitals| (vitals.hits, vitals.hits_max))
            .map_err(|e| e.to_string())
    }

    /// Puts one of the bandages it was born with on itself, once hurt and done with the last. On
    /// a poisoned wound it would be wasted on so new a healer.
    async fn bandage(&mut self) -> Result<(), String> {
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
        let open = ClientPacket::DoubleClick {
            serial: bandage.ok_or("no bandage left")?,
            paperdoll: false,
        };
        self.look_back();
        self.act(open, 1).await;
        let seen = self.look_back();
        let cursor = seen.iter().find_map(|packet| match packet {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        });
        let on_itself = ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor: cursor.ok_or("nobody asked whom to bandage")?,
            flags: 0,
            serial: self.me,
            x: 0,
            y: 0,
            z: 0,
            graphic: 0,
        };
        self.act(on_itself, 1).await;
        self.tended = self.state.tick + BANDAGE;
        Ok(())
    }

    /// Goes back to `camp`, out of the nest's sight, when hurt, and tends its wounds there until
    /// it is nearly well or a goblin finds it.
    async fn rest(&mut self, camp: Point3D) -> Result<(), String> {
        let found = |ann: &Self| ann.foes(1).is_ok_and(|foes| !foes.is_empty());
        let well = |ann: &Self| ann.hits().is_ok_and(|(hits, well)| hits * 10 >= well * 9);
        if well(self) || found(self) {
            return Ok(());
        }
        self.go(camp, 3, found).await?;
        while !well(self) && !found(self) {
            self.bandage().await?;
            self.wait(STEP).await;
            self.comes_to().await;
            self.in_time()?;
        }
        Ok(())
    }

    /// Fights `foe` until it dies, and returns where it stood last, or `None` when the foe was
    /// the better one.
    async fn slay(&mut self, foe: Serial) -> Result<Option<Point3D>, String> {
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
                self.wait(STEP).await;
            }
            self.comes_to().await;
            if self.falls > falls {
                return Ok(None);
            }
            self.in_time()?;
        }
        Err("the fight never ended".to_string())
    }

    /// Opens the corpse nearest to `at` and puts its magic stones in the pack.
    async fn loot(&mut self, at: Point3D) -> Result<(), String> {
        self.go(at, 1, |_| false).await?;
        let (facet, here) = self.place()?;
        let corpses = self.state.world.items_in_range(facet, here, 2).into_iter();
        for corpse in corpses {
            let stack = self.state.world.item_stack(corpse);
            if stack.is_ok_and(|stack| stack.graphic == uo_ecsr::CORPSE_GRAPHIC) {
                let open = ClientPacket::DoubleClick {
                    serial: corpse,
                    paperdoll: false,
                };
                self.act(open, 1).await;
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
    async fn lift(&mut self, item: Serial, amount: u16) {
        let (item, amount) = (item.raw().to_be_bytes(), amount.to_be_bytes());
        self.act(raw(0x07, &[&item, &amount]), 1).await;
    }

    /// `0x08`: drops what it holds into its pack.
    async fn stow(&mut self, item: Serial) -> Result<(), String> {
        let pack = self.pack()?.raw().to_be_bytes();
        let anywhere = [0xFF, 0xFF, 0xFF, 0xFF, 0, 0];
        let item = item.raw().to_be_bytes();
        self.act(raw(0x08, &[&item, &anywhere, &pack]), 1).await;
        Ok(())
    }

    /// `0x13`: wears what it holds.
    async fn wear(&mut self, item: Serial, layer: Layer) {
        let (item, me) = (item.raw().to_be_bytes(), self.me.raw().to_be_bytes());
        self.act(raw(0x13, &[&item, &[layer.to_wire()], &me]), 1)
            .await;
    }

    /// Goes to the post of the one called `name` and says `text`.
    async fn ask(&mut self, name: &str, text: &str) -> Result<(), String> {
        let npcs = self.state.config.npcs.iter();
        let post = npcs.filter(|npc| npc.name.starts_with(name));
        let post = post.map(|npc| npc.home).next().ok_or(name)?;
        self.go(post, 2, |_| false).await?;
        self.look_back();
        self.say(text).await;
        Ok(())
    }

    /// Buys one of each of `wares` from the shop that just opened.
    async fn buy(&mut self, wares: &[&str]) -> Result<(), String> {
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
                    names = wares.iter().map(|ware| ware.name.clone()).collect();
                }
                _ => {}
            }
        }
        let vendor = vendor.ok_or_else(|| format!("no shop opened: {seen:?}"))?;
        let mut order = Vec::new();
        for ware in wares {
            let nth = names.iter().position(|name| name == ware);
            let serial = nth.and_then(|nth| serials.get(nth));
            let serial = serial.ok_or_else(|| format!("no {ware} in {names:?}"))?;
            order.push(Layer::ShopBuy.to_wire());
            order.extend_from_slice(&serial.raw().to_be_bytes());
            order.extend_from_slice(&1_u16.to_be_bytes());
        }
        let len = u16::try_from(8 + order.len()).map_err(|e| e.to_string())?;
        let vendor = vendor.raw().to_be_bytes();
        let order = raw(0x3B, &[&len.to_be_bytes(), &vendor, &[0x02], &order]);
        self.act(order, 1).await;
        Ok(())
    }

    /// Steps onto the portal that takes explorers down first, once it stands open.
    async fn go_down(&mut self) -> Result<(), String> {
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
    let boot = Expedition::boot_near_goblins().await?;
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
    let nest = goblins_by(landed);

    // Fights and loots until it can pay for what it wants, resting out of the nest in between.
    while ann.carried(MAGIC_STONE)? < 8 {
        ann.rest(landed).await?;
        let sees = |ann: &Expedition| ann.foes(10).is_ok_and(|foes| !foes.is_empty());
        if !sees(&ann) {
            ann.go(nest, 4, sees).await?;
        }
        let foe = ann.straggler()?;
        if let Some(fell) = ann.slay(foe).await? {
            ann.loot(fell).await?;
        }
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
    ann.buy(&SUIT.map(|(name, ..)| name)).await?;
    assert!(weight::gold_inside(&ann.state.world, ann.pack()?) < gold);
    for (name, graphic, layer) in SUIT {
        let inside = ann.state.world.items_in_container(ann.pack()?);
        let mut inside = inside.map_err(|e| e.to_string())?.into_iter();
        let piece = inside.find(|&item| ann.state.world.item_graphic(item) == Ok(graphic));
        let piece = piece.ok_or_else(|| format!("no {name} in the pack"))?;
        ann.lift(piece, 1).await;
        ann.wear(piece, layer).await;
    }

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
