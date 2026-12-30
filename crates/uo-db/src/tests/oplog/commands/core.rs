//! Op-log cases: Entering and leaving the world, movement, combat, death, characters, creatures and items.

use uo_ecsr::{
    CharacterLook, CombatCmd, CommandRejection, CreatureCmd, CreatureStats, DamageRange,
    GameCommand, Stats, Temper, WornLook,
};
use uo_types::{Direction, Facet, Layer, Point3D, Serial, SkillLock};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::EnterWorld {
                    name: "Ann \"the Bold\"".to_string(),
                },
                Ok(()),
            ),
            kind: 100,
            payload: r#"{"name":"Ann \"the Bold\"","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Move {
                    mobile,
                    direction: Direction::Up,
                    running: true,
                },
                Ok(()),
            ),
            kind: 102,
            payload: r#"{"mobile":"0x00000001","direction":7,"running":true,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Move {
                    mobile,
                    direction: Direction::North,
                    running: false,
                },
                Err(CommandRejection::Blocked),
            ),
            kind: 102,
            payload: r#"{"mobile":"0x00000001","direction":0,"running":false,"result":"blocked"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::SetWarMode {
                    mobile,
                    war_mode: true,
                }),
                Ok(()),
            ),
            kind: 103,
            payload: r#"{"mobile":"0x00000001","war_mode":true,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::Attack {
                    mobile,
                    target: Some(Serial::new(0x22)),
                }),
                Ok(()),
            ),
            kind: 113,
            payload: r#"{"mobile":"0x00000001","target":"0x00000022","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::Attack {
                    mobile,
                    target: None,
                }),
                Ok(()),
            ),
            kind: 113,
            payload: r#"{"mobile":"0x00000001","target":null,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::Strike {
                    attacker: mobile,
                    defender: Serial::new(0x22),
                    damage: 7,
                }),
                Err(CommandRejection::Failed),
            ),
            kind: 114,
            payload: r#"{"attacker":"0x00000001","defender":"0x00000022","damage":7,"result":"failed"}"#,
        },
        Case {
            record: record(GameCommand::Combat(CombatCmd::Resurrect { mobile }), Ok(())),
            kind: 115,
            payload: r#"{"mobile":"0x00000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::DecayCorpse {
                    item: Serial::new(0x4000_0009),
                },
                Err(CommandRejection::Failed),
            ),
            kind: 116,
            payload: r#"{"item":"0x40000009","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::CountMurder {
                    murderer: mobile,
                    victim: Serial::new(0x22),
                }),
                Ok(()),
            ),
            kind: 200,
            payload: r#"{"murderer":"0x00000001","victim":"0x00000022","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::DespawnCreature {
                    mobile: Serial::new(0x23),
                }),
                Err(CommandRejection::Failed),
            ),
            kind: 201,
            payload: r#"{"mobile":"0x00000023","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::SpawnItemIn {
                    item_type: "GoldCoin".to_string(),
                    container: Serial::new(0x4000_0009),
                    at: Point3D::new(44, 90, 0),
                    amount: 23,
                    hue: Some(0x0035),
                },
                Ok(()),
            ),
            kind: 117,
            payload: concat!(
                r#"{"item_type":"GoldCoin","container":"0x40000009","#,
                r#""at":{"x":44,"y":90,"z":0},"amount":23,"hue":53,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::SpawnItemIn {
                    item_type: "Nowhere".to_string(),
                    container: Serial::new(0x4000_000A),
                    at: Point3D::new(0, 0, 0),
                    amount: 1,
                    hue: None,
                },
                Err(CommandRejection::Failed),
            ),
            kind: 117,
            payload: concat!(
                r#"{"item_type":"Nowhere","container":"0x4000000A","#,
                r#""at":{"x":0,"y":0,"z":0},"amount":1,"result":"failed"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Regenerate {
                    mobile,
                    hits: 1,
                    stam: 0,
                    mana: 1,
                },
                Ok(()),
            ),
            kind: 118,
            payload: r#"{"mobile":"0x00000001","hits":1,"stam":0,"mana":1,"result":"ok"}"#,
        },
        Case {
            record: record(GameCommand::Tire { mobile, stam: 6 }, Ok(())),
            kind: 119,
            payload: r#"{"mobile":"0x00000001","stam":6,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::LeaveWorld { mobile },
                Err(CommandRejection::Failed),
            ),
            kind: 101,
            payload: r#"{"mobile":"0x00000001","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::CreateCharacter {
                    account: 7,
                    slot: 0,
                    name: "Ann".to_string(),
                    look: None,
                },
                Ok(()),
            ),
            kind: 104,
            payload: r#"{"account":7,"slot":0,"name":"Ann","result":"ok"}"#,
        },
        Case {
            record: record(GameCommand::LogIn { mobile }, Ok(())),
            kind: 105,
            payload: r#"{"mobile":"0x00000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::LogOut { mobile },
                Err(CommandRejection::Failed),
            ),
            kind: 106,
            payload: r#"{"mobile":"0x00000001","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::CreateCharacter {
                    account: 7,
                    slot: 1,
                    name: "Bo".to_string(),
                    look: Some(CharacterLook {
                        body: 0x0191,
                        hue: 0x83EA,
                        stats: Stats {
                            str_val: 40,
                            dex_val: 30,
                            int_val: 20,
                        },
                        worn: vec![WornLook {
                            layer: Layer::Hair,
                            graphic: 0x203B,
                            hue: 0x044E,
                        }],
                        skills: vec![(1, 500), (25, 300)],
                    }),
                },
                Ok(()),
            ),
            kind: 104,
            payload: concat!(
                r#"{"account":7,"slot":1,"name":"Bo","look":{"body":401,"hue":33770,"#,
                r#""str":40,"dex":30,"int":20,"worn":[{"layer":11,"graphic":8251,"hue":1102}],"#,
                r#""skills":[{"id":1,"base":500},{"id":25,"base":300}]},"result":"ok"}"#
            ),
        },
        Case {
            record: record(GameCommand::DeleteCharacter { mobile }, Ok(())),
            kind: 107,
            payload: r#"{"mobile":"0x00000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetSkillLock {
                    mobile,
                    skill: 25,
                    lock: SkillLock::Locked,
                },
                Ok(()),
            ),
            kind: 108,
            payload: r#"{"mobile":"0x00000001","id":25,"lock":2,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::SpawnCreature {
                    name: "a rabbit".to_string(),
                    key: None,
                    body: 0x00CD,
                    hue: 0,
                    facet: Facet::Trammel,
                    at: Point3D::new(1497, 1630, 10),
                    home: Point3D::new(1495, 1629, 10),
                    range: 8,
                    temper: Temper::Timid,
                    stats: Some(CreatureStats {
                        hits: 5,
                        stats: Stats {
                            str_val: 8,
                            dex_val: 32,
                            int_val: 10,
                        },
                        damage: DamageRange { min: 1, max: 1 },
                        skills: vec![(uo_types::skill_ids::BRIGA, 75)],
                    }),
                }),
                Ok(()),
            ),
            kind: 109,
            payload: concat!(
                r#"{"name":"a rabbit","body":205,"hue":0,"facet":1,"#,
                r#""at":{"x":1497,"y":1630,"z":10},"home":{"x":1495,"y":1629,"z":10},"#,
                r#""range":8,"temper":"timid","stats":{"hits":5,"str":8,"dex":32,"int":10,"#,
                r#""damage":[1,1],"skills":[{"id":15,"base":75}]},"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::DefineItemType {
                    item_type: "GoldCoin".to_string(),
                    name: "gold coin".to_string(),
                    graphic: 0x0EED,
                    hue: 0,
                    weight: 0,
                },
                Ok(()),
            ),
            kind: 110,
            payload: concat!(
                r#"{"item_type":"GoldCoin","name":"gold coin","graphic":3821,"hue":0,"#,
                r#""weight":0,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::SpawnItem {
                    item_type: "GoldCoin".to_string(),
                    facet: Facet::Felucca,
                    at: Point3D::new(1498, 1629, 10),
                    amount: 50,
                    hue: Some(0x0035),
                },
                Ok(()),
            ),
            kind: 111,
            payload: concat!(
                r#"{"item_type":"GoldCoin","facet":0,"at":{"x":1498,"y":1629,"z":10},"#,
                r#""amount":50,"hue":53,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::SpawnItem {
                    item_type: "Nowhere".to_string(),
                    facet: Facet::Malas,
                    at: Point3D::new(1, 2, 3),
                    amount: 1,
                    hue: None,
                },
                Err(CommandRejection::Failed),
            ),
            kind: 111,
            payload: concat!(
                r#"{"item_type":"Nowhere","facet":3,"at":{"x":1,"y":2,"z":3},"amount":1,"#,
                r#""result":"failed"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::GiveWornItem {
                    mobile: Serial::new(1),
                    layer: Layer::Backpack,
                    graphic: 0x0E75,
                    hue: 0,
                },
                Ok(()),
            ),
            kind: 112,
            payload: r#"{"mobile":"0x00000001","layer":21,"graphic":3701,"hue":0,"result":"ok"}"#,
        },
    ]
}
