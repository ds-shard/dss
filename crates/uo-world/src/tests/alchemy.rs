//! Brewing Rafdonia's draughts through the craft menu (RFC-0028 §6, RFC-0033 §3.3).

use super::*;
use crate::alchemy::{ALCHEMY, MORTAR_GRAPHIC};
use crate::crafting::{CRAFT_DELAY_TICKS, CRAFT_GUMP};
use uo_ecsr::SkillValue;

/// The tile data flag of a graphic that stacks.
const STACKS: u64 = 0x800;
/// The menu's buttons for the first and the second draught.
const WATER: u32 = 2;
const ANTIDOTE: u32 = 9;
/// The bottles they come in, and the hue of the first.
const WATER_GRAPHIC: u16 = 0x0F09;
const WATER_HUE: u16 = 0x0481;
const ANTIDOTE_GRAPHIC: u16 = 0x0F06;
/// "You create the item." and "You don't have the required skills to attempt this item."
const CREATED: &str = "1044154";
const NO_SKILL: &str = "1044153";
const FAILED: &str = "1044043";

/// A shard with one new character who picked Alchemy, and what it is sent.
struct Lab {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    session: SessionId,
    ann: Serial,
    pack: Serial,
}

impl Lab {
    async fn open() -> Result<Self, String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel(65_536);
        let draughts = [WATER_GRAPHIC, ANTIDOTE_GRAPHIC].map(|it| (usize::from(it), STACKS, 0));
        let config = ShardConfig {
            terrain: Some(tiny_terrain_with(&draughts)?),
            spawn: (Facet::Felucca, Point3D::new(20, 20, 0)),
            explorers: true,
            ..ShardConfig::default()
        };
        let mut state = ShardState::new(
            config,
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        let mut request = creation("Ann");
        request.skills = vec![(classic(ALCHEMY), 50), (1, 50), (2, 0), (3, 0)];
        state.handle_create_character(session, request).await;
        let ann = *state.session_to_serial.get(&session).ok_or("no Ann")?;
        let pack = state.worn_backpack(ann).ok_or("a backpack")?;
        Ok(Self {
            state,
            rx,
            session,
            ann,
            pack,
        })
    }

    /// `amount` units of `item_type` in the pack.
    fn give(&mut self, item_type: &str, amount: u16) -> Result<Serial, String> {
        assert!(self.state.ensure_builtin_type(item_type));
        self.state
            .apply_command(GameCommand::Economy(EconomyCmd::Gather {
                mobile: self.ann,
                item_type: item_type.to_string(),
                amount,
                into: self.pack,
                joins: None,
                at: Point3D::new(60, 80, 0),
            }))
            .map_err(|e| format!("{e:?}"))?
            .ok_or_else(|| format!("no {item_type}"))
    }

    /// The piles of `graphic` in the pack.
    fn piles(&self, graphic: u16) -> Vec<(Serial, u16)> {
        let world = &self.state.world;
        let held = world.items_in_container(self.pack).unwrap_or_default();
        held.into_iter()
            .filter_map(|item| world.item_stack(item).ok().map(|stack| (item, stack)))
            .filter(|(_, stack)| stack.graphic == graphic)
            .map(|(item, stack)| (item, stack.amount.max(1)))
            .collect()
    }

    /// The last craft menu sent, layout and texts together.
    fn menu(&mut self) -> Option<String> {
        let mut menu = None;
        while let Ok(command) = self.rx.try_recv() {
            if let NetCommand::Send {
                packet:
                    ServerPacket::CompressedGump {
                        gump_id: CRAFT_GUMP,
                        layout,
                        texts,
                        ..
                    },
                ..
            } = command
            {
                menu = Some(layout + &texts.join("\n"));
            }
        }
        menu
    }

    /// Presses `button` and waits out the craft it may start; the menu that follows.
    async fn press(&mut self, button: u32) -> Result<String, String> {
        let press = ClientPacket::GumpResponse {
            serial: self.ann,
            gump_id: CRAFT_GUMP,
            button,
            switches: Vec::new(),
            texts: Vec::new(),
        };
        self.state
            .handle_packet(self.session, ClientVersion::DEFAULT_CLASSIC_UO, press)
            .await;
        for _ in 0..=CRAFT_DELAY_TICKS {
            self.state.run_tick(0.05).await;
        }
        self.menu().ok_or_else(|| format!("no menu after {button}"))
    }

    fn alchemy(&self) -> u16 {
        self.state.skill_base(self.ann, ALCHEMY)
    }

    fn set_alchemy(&mut self, base: u16) -> Result<(), String> {
        let world = &mut self.state.world;
        let mut skills = world.skills_of(self.ann).map_err(|e| e.to_string())?;
        skills.set(
            ALCHEMY,
            SkillValue {
                base,
                ..SkillValue::default()
            },
        );
        world
            .set_skills(self.ann, skills)
            .map_err(|e| e.to_string())
    }
}

/// A new alchemist finds a mortar in the pack; it opens the menu with both draughts and what
/// each takes. Magic water, sure at 50.0, uses two stones, and the bottles pile up; without the
/// stones the notice says so and nothing is made.
#[tokio::test]
async fn an_alchemist_brews_magic_water_from_two_magic_stones() -> Result<(), String> {
    let mut lab = Lab::open().await?;
    let (mortar, _) = *lab.piles(MORTAR_GRAPHIC).first().ok_or("a mortar")?;
    let stones = lab.give("MagicStone", 5)?;
    lab.menu();

    lab.state
        .handle_double_click(lab.session, mortar, false)
        .await;
    let menu = lab.menu().ok_or("the menu")?;
    for words in [
        "1044001",
        "Draughts",
        "magic water (2 magic stones)",
        "miasma antidote (3 logs)",
    ] {
        assert!(menu.contains(words), "{words} in {menu}");
    }

    assert!(lab.press(WATER).await?.contains(CREATED));
    assert_eq!(lab.state.world.amount_of(stones), Ok(3));
    assert!(lab.press(WATER).await?.contains(CREATED));
    let water = lab.piles(WATER_GRAPHIC);
    assert!(matches!(water[..], [(_, 2)]), "one pile of two: {water:?}");
    let look = lab.state.world.item_stack(water[0].0);
    assert_eq!(look.map(|s| s.hue), Ok(WATER_HUE));

    let short = lab.press(WATER).await?;
    assert!(short.contains("You do not have enough magic stones to make that."));
    assert_eq!(lab.state.world.amount_of(stones), Ok(1));
    let db = lab.state.db.as_ref().ok_or("a database")?;
    let logged = db.commands_after(0).map_err(|e| e.to_string())?;
    let brewed: Vec<bool> = logged
        .into_iter()
        .filter_map(|logged| match logged.record.command {
            GameCommand::Economy(EconomyCmd::Craft { used, made, .. }) => {
                assert!(used.len() == 1 && used[0].pile == stones && used[0].amount == 2);
                Some(made.is_some_and(|m| m.item_type == "MagicWater" && m.into == lab.pack))
            }
            _ => None,
        })
        .collect();
    assert_eq!(brewed, [true, true]);
    Ok(())
}

/// Below 50.0 nobody may try the antidote. From there half the brews come out, a failure loses
/// a log of the three, the skill rises, and what is brewed shields who drinks it.
#[tokio::test]
async fn an_antidote_needs_an_adept_and_shields_who_drinks_it() -> Result<(), String> {
    let mut lab = Lab::open().await?;
    let (mortar, _) = *lab.piles(MORTAR_GRAPHIC).first().ok_or("a mortar")?;
    let logs = lab.give("Log", 200)?;
    lab.set_alchemy(499)?;
    lab.state
        .handle_double_click(lab.session, mortar, false)
        .await;
    assert!(lab.press(ANTIDOTE).await?.contains(NO_SKILL));
    assert_eq!(lab.state.world.amount_of(logs), Ok(200));

    lab.set_alchemy(500)?;
    let (mut made, mut failed) = (0_u16, 0_u16);
    for _ in 0..40 {
        let menu = lab.press(ANTIDOTE).await?;
        if menu.contains(CREATED) {
            made += 1;
        } else {
            assert!(menu.contains(FAILED), "{menu}");
            failed += 1;
        }
    }
    assert!(made > 5 && failed > 5, "{made} made, {failed} failed");
    let left = 200 - 3 * made - failed;
    assert_eq!(lab.state.world.amount_of(logs), Ok(left));
    assert!(lab.alchemy() > 500, "brewing trains alchemy");

    let bottles = lab.piles(ANTIDOTE_GRAPHIC);
    let [(antidote, amount)] = bottles[..] else {
        return Err(format!("one pile of antidotes: {bottles:?}"));
    };
    assert_eq!(amount, made);
    let tick = lab.state.tick;
    assert!(!crate::alchemy::is_shielded(
        &lab.state.world,
        lab.ann,
        tick
    ));
    assert!(lab.state.use_item(lab.session, antidote).await);
    assert!(crate::alchemy::is_shielded(&lab.state.world, lab.ann, tick));
    assert_eq!(lab.state.world.amount_of(antidote), Ok(made - 1));
    Ok(())
}

/// A character whose skills start at zero learns alchemy on magic water, though half its first
/// brews fail and lose a stone.
#[tokio::test]
async fn a_novice_learns_alchemy_on_magic_water() -> Result<(), String> {
    let mut lab = Lab::open().await?;
    let (mortar, _) = *lab.piles(MORTAR_GRAPHIC).first().ok_or("a mortar")?;
    let stones = lab.give("MagicStone", 100)?;
    lab.set_alchemy(0)?;
    lab.state
        .handle_double_click(lab.session, mortar, false)
        .await;
    for _ in 0..20 {
        lab.press(WATER).await?;
    }
    let water: u16 = lab.piles(WATER_GRAPHIC).iter().map(|&(_, n)| n).sum();
    assert!((1..20).contains(&water), "{water} of 20");
    assert_eq!(
        lab.state.world.amount_of(stones),
        Ok(100 - 2 * water - (20 - water))
    );
    assert!(lab.alchemy() >= 20, "at {}", lab.alchemy());
    Ok(())
}
