//! One game from the creation screen to the last fall and past it, played by packets like
//! `expedition.rs` and with its player: the exit criteria 2 to 6 of the vertical slice (GDD,
//! chapter 9) in one world and one op-log, which replays from its first tick.
//!
//! Ann takes one nest with what she was born with, and Bob joins her through the Red portal. She
//! turns her stones into gold and the gold into armor, hunts until a kill leaves an essence and
//! her pack holds the temple's fee, however many cycles that takes, and has the priest mend her
//! soul. Then she goes down to the second floor and fights there until it kills her for good. Her
//! player makes Eve, who knows what Ann knew and goes down in the next cycle.
//!
//! Nobody helps them: no command of the shard's, no item they did not earn or buy, and every
//! number is the shard's own. Two things are arranged, and neither gives anybody anything. The
//! tick the shard starts at is one whose first cycle lets Ann arrive a short run from a nest
//! ([`Expedition::boot_near`]), and the hours in which nobody does anything but wait are leapt
//! over (`hurry.rs`). Which kill leaves the essence is not arranged: she hunts until one does.

use std::cmp::Reverse;

use uo_ecsr::{ExplorerProgress, PortalKind};

use super::expedition::*;
use super::floor1_shape::replays;
use super::*;
use crate::armor::WornArmor;
use crate::catalog::Place;
use crate::floor1::MAGIC_STONE;
use crate::{cavern, weight, wilds};

/// Ann's and Eve's account, and Bob's.
const ACCOUNT: u64 = 7;
const BOBS_ACCOUNT: u64 = 8;
/// Whom Ann hunts: calm, and the weakest of the first floor.
const PREY: &str = "gnome_conclave";
/// She keeps away from whatever has this many times her hits: the floor's guardian.
const TOO_MUCH: u16 = 3;
/// How far past the edge of a nest she makes her camp, out of its sight.
const OUT_OF_SIGHT: u16 = 28;
/// Most cycles she may take for the essence and the fee.
const CYCLES: usize = 8;
/// How near a foe is when she calls on her essence, and how often she tries before she only
/// fights on: a blow breaks a cast.
const CAST_FROM: u16 = 6;
const CASTS: usize = 20;
/// What she buys with her first gold, as far as it goes, dearest need first.
const ARMOR: [(&str, u16); 2] = [("norse helm", 1), ("chainmail tunic", 1)];
const BANDAGES: [(&str, u16); 4] = [("clean bandage", 20); 4];

impl Expedition {
    fn progress(&self) -> Result<ExplorerProgress, String> {
        let progress = self.state.world.explorer_progress(self.me);
        progress.map_err(|e| e.to_string())
    }

    /// Whether it called on an essence it holds: only that tames one.
    fn has_cast(&self) -> bool {
        let held = self.state.world.held_essences(self.me).unwrap_or_default();
        held.iter().any(|(_, held)| held.taming_progress > 0)
    }

    /// The cycle running now.
    fn cycle(&self) -> Option<uo_ecsr::LabyrinthCycle> {
        self.state.world.active_cycle().map(|(_, cycle)| cycle)
    }

    /// Whether the portals of `kind` stand open.
    fn is_open(&self, kind: PortalKind) -> bool {
        let gates = self.state.world.portal_gates().into_iter();
        gates
            .map(|(_, gate)| gate)
            .any(|gate| gate.kind == kind && gate.open)
    }

    /// Waits until `done`, the hours leapt over.
    async fn wait_until(&mut self, done: impl Fn(&Self) -> bool) -> Result<(), String> {
        self.state.config.labyrinth_hurry = Some(WAIT);
        // There are six stretches at most to the same hour of the next cycle, and the second
        // floor's expulsion waits for none of them.
        for _ in 0..8 * WAIT {
            if done(self) {
                break;
            }
            self.wait(1).await;
        }
        self.state.config.labyrinth_hurry = None;
        if done(self) {
            Ok(())
        } else {
            Err(format!("waited in vain at tick {}", self.state.tick))
        }
    }

    /// Waits out the running cycle: the floor casts out whoever is on it, and the Blue portal
    /// opens again.
    async fn wait_for_the_next_cycle(&mut self) -> Result<(), String> {
        let over = self.cycle().map(|cycle| cycle.cycle_id);
        let next = |game: &Self| game.cycle().is_some_and(|now| Some(now.cycle_id) != over);
        self.wait_until(next).await?;
        self.step = 0;
        self.act(ClientPacket::WarModeRequest { war_mode: false }, 1)
            .await;
        Ok(())
    }

    /// Plays from here on as `(session, explorer)`, and returns who it played until now.
    fn plays_as(&mut self, who: (SessionId, Serial)) -> (SessionId, Serial) {
        let before = (self.session, self.me);
        (self.session, self.me) = who;
        self.step = 0;
        before
    }

    async fn logs_out(&mut self) {
        self.state.enqueue(NetEvent::Disconnected {
            session: self.session,
            reason: "logged out".to_string(),
        });
        self.wait(1).await;
    }

    /// Steps onto the Red portal, once it stands open.
    async fn go_down_by_red(&mut self) -> Result<(), String> {
        let red = self.state.config.labyrinth.ok_or("a plaza")?.red_at;
        self.go(red, 0, |_| false).await?;
        assert_eq!(self.place()?.0, FLOOR1, "the Red portal leads there too");
        self.step = 0;
        Ok(())
    }

    /// Whether what it keeps away from is about.
    fn fears(&self) -> Result<bool, String> {
        let (_, own) = self.hits()?;
        let foes = self.foes(90)?.into_iter();
        Ok(foes
            .filter_map(|(_, foe)| self.state.world.vitals_of(foe).ok())
            .any(|foe| foe.hits_max > own * TOO_MUCH))
    }

    /// Whether a fall took a charge nobody gave back.
    fn is_marked(&self) -> bool {
        let progress = self.progress();
        progress.is_ok_and(|now| now.knockout_charges < now.knockout_max)
    }

    /// Whether it carries what the temple asks for the first charge.
    fn is_rich(&self) -> bool {
        let stones = self.carried(MAGIC_STONE);
        stones.is_ok_and(|stones| stones >= uo_ecsr::temple_fee(0))
    }

    /// Hunts [`PREY`] until it is `sated`, from one nest to the next nearest, `nests` of them at
    /// most, and leaves a nest that has nobody left or has the guardian. It stops once one more
    /// fall would be its last, and rests from its wounds, unless a fall is all it still lacks to
    /// have something to pay the temple for.
    async fn hunt(
        &mut self,
        mut nests: usize,
        sated: impl Fn(&Self) -> bool,
    ) -> Result<(), String> {
        let mut left: Vec<cavern::Chamber> = cavern::embedded().nests(PREY).collect();
        while nests > 0 && !left.is_empty() {
            nests -= 1;
            let (_, here) = self.place()?;
            left.sort_by_key(|nest| Reverse(nest.middle.chebyshev_distance(here)));
            let Some(nest) = left.pop() else {
                break;
            };
            let edge = u16::from(nest.reach) + OUT_OF_SIGHT;
            let camp = |game: &Self| {
                let at = game.place().map(|(_, at)| at);
                at.is_ok_and(|at| at.chebyshev_distance(nest.middle) <= edge)
            };
            self.go(nest.middle, 4, camp).await?;
            let camp = self.place()?.1;
            loop {
                if sated(self) || self.progress()?.knockout_charges == 0 {
                    return Ok(());
                }
                if self.fears()? {
                    break;
                }
                let bold = self.is_rich() && !self.is_marked();
                self.rest(camp, if bold { 0 } else { 40 }, 80).await?;
                let sees = |game: &Self| game.foes(10).is_ok_and(|foes| !foes.is_empty());
                if !sees(self) {
                    self.go(nest.middle, 4, sees).await?;
                }
                let Ok(foe) = self.straggler() else {
                    break;
                };
                self.first_cast(foe).await?;
                if let Some(fell) = self.slay(foe).await? {
                    self.loot(fell).await?;
                    self.absorb().await?;
                }
            }
        }
        Ok(())
    }

    /// Double-clicks an essence that lies near, if one does and it holds none yet (criterion 4).
    async fn absorb(&mut self) -> Result<(), String> {
        let (_, here) = self.place()?;
        let drops = self.state.world.essence_drops().into_iter();
        let near = drops.filter_map(|(essence, _)| {
            let at = self.state.world.ground_item(essence).ok()?.pos;
            (at.chebyshev_distance(here) <= 2).then_some((essence, at))
        });
        let near: Vec<_> = near.collect();
        let before = self.progress()?;
        let Some(&(essence, at)) = near.first() else {
            return Ok(());
        };
        if !self.held()?.is_empty() {
            return Ok(());
        }
        self.go(at, 1, |_| false).await?;
        self.double_click(essence).await;
        assert_eq!(self.held()?, [essence], "it takes the one place there is");
        let props = self
            .state
            .world
            .essence_props(essence)
            .ok_or("an essence")?;
        let after = self.progress()?;
        assert_eq!(after.soul_power, before.soul_power - props.soul_cost);
        Ok(())
    }

    /// The essences it holds.
    fn held(&self) -> Result<Vec<Serial>, String> {
        let held = self.state.world.held_essences(self.me);
        let held = held.map_err(|e| e.to_string())?.into_iter();
        Ok(held.map(|(essence, _)| essence).collect())
    }

    /// Calls on its essence against `foe`, if it holds one and never did (criterion 4).
    async fn first_cast(&mut self, foe: Serial) -> Result<(), String> {
        let Some(&essence) = self.held()?.first() else {
            return Ok(());
        };
        if self.has_cast() {
            return Ok(());
        }
        let props = self
            .state
            .world
            .essence_props(essence)
            .ok_or("an essence")?;
        let soul = self.progress()?.soul_power;
        self.act(ClientPacket::WarModeRequest { war_mode: true }, 1)
            .await;
        self.act(ClientPacket::AttackRequest { serial: foe }, 1)
            .await;
        for _ in 0..CASTS {
            let Ok(there) = self.state.world.mobile_snapshot(foe) else {
                break;
            };
            self.go(there.pos, CAST_FROM, |_| false).await?;
            self.say("essence 0").await;
            self.wait(crate::essences::ESSENCE_CAST_WINDUP_TICKS + 1)
                .await;
            if self.has_cast() {
                let cost = uo_ecsr::essence_cast_soul_cost(props);
                assert_eq!(self.progress()?.soul_power, soul - cost);
                return Ok(());
            }
        }
        Ok(())
    }

    /// Goes down the nearest way to the second floor, once they stand open.
    async fn go_deeper(&mut self) -> Result<(), String> {
        let (_, here) = self.place()?;
        let gates = self.state.world.portal_gates().into_iter();
        let ways = gates.filter(|(_, gate)| gate.kind == PortalKind::Descent);
        let ways = ways.filter_map(|(way, _)| self.state.world.ground_item(way).ok());
        let way = ways.min_by_key(|way| way.pos.chebyshev_distance(here));
        let way = way.ok_or("no way down")?.pos;
        self.go(way, 0, |_| false).await?;
        assert_eq!(self.place()?.0, FLOOR2, "the way down leads there");
        self.step = 0;
        Ok(())
    }

    /// Goes to the nearest nest of the second floor until it sees somebody.
    async fn look_for_a_fight(&mut self) -> Result<(), String> {
        let (_, here) = self.place()?;
        let species = crate::Content::test_embedded()
            .catalog
            .creatures_of(2, Place::Floor);
        let nests = species.filter_map(|species| species.nest.as_deref());
        let nests = nests
            .flat_map(|nest| wilds::embedded().nests(nest))
            .map(|nest| nest.middle);
        let nearest = nests.min_by_key(|nest| nest.chebyshev_distance(here));
        let sees = |game: &Self| game.foes(10).is_ok_and(|foes| !foes.is_empty());
        self.go(nearest.ok_or("a nest")?, 4, sees).await
    }
}

#[tokio::test]
#[ignore = "plays for more than an hour of the shard's time; run it with --release"]
async fn a_whole_game_ends_with_the_last_fall_and_the_account_plays_on() -> Result<(), String> {
    let mut game = Expedition::new(Expedition::boot_near(PREY).await?).await?;
    game.state.config.labyrinth_hurry = None;
    let ann = (game.session, game.me);
    assert_eq!(game.progress()?, ExplorerProgress::NEW);

    // Bob, another swordsman on the plaza, joins her party there: companions arrive together.
    let bob = SessionId(2);
    game.plays_as((bob, Serial::ZERO));
    game.is_born("Bob", BOBS_ACCOUNT).await?;
    let bob = game.plays_as(ann);
    game.act(ClientPacket::Party(PartyRequest::Add), 1).await;
    game.pick(bob.1).await?;
    game.plays_as(bob);
    let accept = PartyRequest::Accept(ann.1);
    game.act(ClientPacket::Party(accept), 1).await;
    game.plays_as(ann);

    // She takes one nest with what she was born with, and is back where she arrived when the Red
    // portal brings Bob: to her side, on the same floor of the same cycle (criterion 2).
    game.go_down().await?;
    let (_, landed) = game.place()?;
    game.hunt(1, |_| false).await?;
    assert!(game.carried(MAGIC_STONE)? > 0, "a nest is worth stones");
    game.go(landed, 0, |_| false).await?;
    game.wait_until(|game| game.is_open(PortalKind::Red))
        .await?;
    game.plays_as(bob);
    game.seen.clear();
    game.go_down_by_red().await?;
    let shown = |to: SessionId, whom: Serial| {
        game.seen.iter().any(|(whose, packet)| match packet {
            ServerPacket::MobileIncoming { serial, .. } => *whose == to && *serial == whom,
            _ => false,
        })
    };
    assert!(shown(ann.0, bob.1), "Ann sees Bob arrive");
    assert!(shown(bob.0, ann.1), "and he sees her there");
    let entries = [ann.1, bob.1].map(|who| game.state.world.cycle_entry(who));
    let entries = entries.map(|entry| entry.map(|entry| entry.cycle_id));
    assert_eq!(entries, [Some(1), Some(1)]);

    // The floor casts both back at its hour, on one tick.
    game.plays_as(ann);
    let hour = game.cycle().ok_or("a cycle")?.floor1_expulsion_tick;
    let below = |game: &Expedition| {
        let there = [ann.1, bob.1].map(|who| game.state.world.mobile_snapshot(who));
        there.map(|who| who.is_ok_and(|who| who.facet == FLOOR1))
    };
    game.wait_until(|game| below(game) != [true, true]).await?;
    assert_eq!((below(&game), game.state.tick), ([false, false], hour));
    game.plays_as(bob);
    game.logs_out().await;
    game.plays_as(ann);
    game.wait_until(|game| game.is_open(PortalKind::Blue))
        .await?;
    game.step = 0;

    // Her stones buy armor and bandages (criterion 6).
    let stones = game.carried(MAGIC_STONE)?;
    game.ask("Livia", "exchange").await?;
    let gold = weight::gold_inside(&game.state.world, game.pack()?);
    assert_eq!((game.carried(MAGIC_STONE)?, gold), (0, stones * 20));
    game.ask("Petra", "buy").await?;
    let bought = game.buy(&ARMOR).await?;
    game.put_on(&bought).await?;
    assert!(WornArmor::of(&game.state.world, game.me).total() > 0);
    game.ask("Nadia", "buy").await?;
    game.buy(&BANDAGES).await?;

    // Cycle after cycle, until a kill left her its essence, she called on it, and the temple's
    // fee mended a soul a fall had marked.
    let mut mended = 0;
    for _ in 0..CYCLES {
        if game.is_rich() && game.is_marked() {
            let (stones, charges) = (
                game.carried(MAGIC_STONE)?,
                game.progress()?.knockout_charges,
            );
            game.ask("Ilda", "recover").await?;
            let fee = uo_ecsr::temple_fee(0);
            assert_eq!(game.carried(MAGIC_STONE)?, stones - fee);
            assert_eq!(game.progress()?.knockout_charges, charges + 1);
            mended += 1;
        }
        if mended > 0 && game.has_cast() {
            break;
        }
        game.go_down().await?;
        let due = mended == 0;
        let sated =
            |game: &Expedition| game.has_cast() && (!due || game.is_rich() && game.is_marked());
        game.hunt(usize::MAX, sated).await?;
        assert!(!game.is_gone(), "she stopped a fall short of the last");
        game.wait_for_the_next_cycle().await?;
    }
    assert_eq!(mended, 1, "the temple mended her soul once");
    assert!(game.has_cast(), "she called on her essence");

    // She learned from the first she killed of each species, and from no other (criterion 3).
    let db = game.state.db.as_ref().ok_or("a database")?;
    let logged = db.commands_after(0).map_err(|e| e.to_string())?;
    let learned = logged.iter().map(|logged| &logged.record);
    let learned = learned.filter(|record| record.result.is_ok());
    let mut lessons: BTreeMap<&str, u32> = BTreeMap::new();
    for record in learned {
        if let GameCommand::RecordFirstKill {
            explorer,
            species_prefab,
            ..
        } = &record.command
            && *explorer == ann.1
        {
            *lessons.entry(species_prefab).or_default() += 1;
        }
    }
    assert!(lessons.values().all(|&lessons| lessons == 1), "{lessons:?}");
    let kills = |species: &str| game.state.world.species_kills(ann.1, species);
    assert!(
        lessons
            .keys()
            .any(|species| kills(species).is_ok_and(|kills| kills > 1))
    );

    // Down to the second floor, and there she fights until it is over: every fall takes a
    // charge, and the one that finds none left is the last (criterion 5).
    game.go_down().await?;
    game.wait_until(|game| game.is_open(PortalKind::Descent))
        .await?;
    game.go_deeper().await?;
    let mut charges = game.progress()?.knockout_charges;
    while !game.is_gone() {
        let falls = game.falls;
        let foe = game.straggler();
        match foe {
            Ok(foe) => game.slay(foe).await.map(|_| ())?,
            Err(_) => game.look_for_a_fight().await?,
        }
        let now = game.progress()?.knockout_charges;
        if game.is_gone() {
            assert_eq!((charges, now), (0, 0), "with no charge left");
        } else {
            assert_eq!(u32::from(charges - now), game.falls - falls, "one each");
        }
        charges = now;
    }
    assert_eq!(game.falls, 3 + mended, "it took all she could survive");

    // Her player logs out and makes another on the same account.
    let ann_knew = game.state.world.species_known_to(ann.1);
    game.logs_out().await;
    game.plays_as((SessionId(3), Serial::ZERO));
    game.is_born("Eve", ACCOUNT).await?;
    assert_eq!(game.progress()?, ExplorerProgress::NEW, "nothing of Ann's");
    assert_eq!(game.state.world.species_known_to(game.me), ann_knew);
    let epitaphs = game.state.epitaphs_known_to(game.me);
    let epitaphs: Vec<_> = epitaphs.iter().map(|it| (&*it.name, it.facet)).collect();
    assert_eq!(epitaphs, [("Ann", FLOOR2)], "but her epitaph");
    game.wait_for_the_next_cycle().await?;
    game.go_down().await?;
    assert_eq!(game.progress()?.cycles_entered, 1);

    // All of it replays from the checkpoint of the boot, the first tick.
    replays(&game.state, &game.opened, 1_000)
}
