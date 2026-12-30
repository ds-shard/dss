//! Tests of the commands.

use super::*;

#[test]
fn actor_is_the_mobile_that_acts() {
    let mobile = Serial::new(7);
    assert_eq!(
        GameCommand::EnterWorld {
            name: "Ann".to_string()
        }
        .actor(),
        None
    );
    assert_eq!(
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a rabbit".to_string(),
            key: None,
            body: 0x00CD,
            hue: 0,
            facet: Facet::Felucca,
            at: Point3D::new(1, 2, 0),
            home: Point3D::new(1, 2, 0),
            range: 4,
            temper: Temper::Timid,
            stats: None,
        })
        .actor(),
        None
    );
    assert_eq!(GameCommand::LeaveWorld { mobile }.actor(), Some(mobile));
    assert_eq!(
        GameCommand::DeleteCharacter { mobile }.actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Move {
            mobile,
            direction: Direction::East,
            running: true
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::PerformAction {
            actor: mobile,
            action: PhysicalAction::Scrutinize {
                target: Serial::new(9),
            },
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Combat(CombatCmd::SetWarMode {
            mobile,
            war_mode: true
        })
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Combat(CombatCmd::Attack {
            mobile,
            target: None
        })
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Combat(CombatCmd::Strike {
            attacker: mobile,
            defender: Serial::new(8),
            damage: 3
        })
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Combat(CombatCmd::Resurrect { mobile }).actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Regenerate {
            mobile,
            hits: 1,
            stam: 1,
            mana: 0,
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(GameCommand::Tire { mobile, stam: 5 }.actor(), Some(mobile));
    assert_eq!(
        GameCommand::ConsumeItem {
            mobile,
            item: Serial::new(0x4000_0001),
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Restore {
            actor: mobile,
            patient: Serial::new(8),
            hits: 5,
            stam: 0,
            mana: 0,
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Eat {
            mobile,
            item: Serial::new(0x4000_0001),
            fill: 3,
            stam: 7,
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(GameCommand::GrowHungry { mobile }.actor(), Some(mobile));
    let biter = Serial::new(9);
    for (command, actor) in [
        (
            GameCommand::Combat(CombatCmd::KnockoutMobile {
                mobile,
                attacker: Some(biter),
                wake_tick: 900,
            }),
            mobile,
        ),
        (
            GameCommand::Combat(CombatCmd::ReviveDowned {
                mobile,
                rescuer: biter,
            }),
            biter,
        ),
        (
            GameCommand::Combat(CombatCmd::ExecuteDowned {
                attacker: biter,
                victim: mobile,
            }),
            biter,
        ),
        (
            GameCommand::Combat(CombatCmd::RecoverKnockoutCharge {
                mobile,
                cost_stones: 0,
                paid: Vec::new(),
            }),
            mobile,
        ),
        (
            GameCommand::RecordFirstKill {
                explorer: mobile,
                species_prefab: "Goblin".to_string(),
                xp_awarded: 50,
            },
            mobile,
        ),
        (GameCommand::EnlistExplorer { mobile }, mobile),
        (
            GameCommand::DrinkMiasmaAntidote {
                mobile,
                item: Serial::new(0x4000_0001),
                until_tick: 6_000,
            },
            mobile,
        ),
        (
            GameCommand::RestoreSoulPower {
                explorer: mobile,
                amount: 10,
            },
            mobile,
        ),
        (
            GameCommand::SetResting {
                explorer: mobile,
                resting: true,
            },
            mobile,
        ),
        (
            GameCommand::CountSpeciesKill {
                explorer: mobile,
                species_prefab: "Goblin".to_string(),
            },
            mobile,
        ),
        (
            GameCommand::AwardAchievement {
                explorer: mobile,
                achievement_id: 3,
                xp_awarded: 100,
            },
            mobile,
        ),
        (
            GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
                mobile,
                portal: biter,
                dest_pos: Point3D::new(1, 1, 0),
            }),
            mobile,
        ),
        (
            GameCommand::AbsorbEssence {
                explorer: mobile,
                essence: biter,
            },
            mobile,
        ),
        (
            GameCommand::AdvanceEssenceTaming {
                explorer: mobile,
                essence: biter,
                delta: 5,
            },
            mobile,
        ),
        (
            GameCommand::RemoveEssence {
                explorer: mobile,
                essence: biter,
                temple_fee: 40,
                paid: Vec::new(),
            },
            mobile,
        ),
        (
            GameCommand::CastEssenceActive {
                explorer: mobile,
                essence: biter,
                active_slot: 0,
                target: Some(biter),
                taming_delta: 50,
            },
            mobile,
        ),
        (
            GameCommand::CastInnateActive {
                creature: mobile,
                color: EssenceColor::Green,
                grade: 9,
                target: biter,
            },
            mobile,
        ),
        (
            GameCommand::InspectFragmentStone {
                mobile,
                stone: biter,
                target_tick: 10,
                radius: 6,
            },
            mobile,
        ),
    ] {
        assert_eq!(command.actor(), Some(actor), "{command:?}");
    }
    for command in [
        GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle {
            cycle_id: 1,
            plaza: Facet::Felucca,
            blue_at: Point3D::new(1, 1, 0),
            red_at: Point3D::new(2, 1, 0),
            floor1_seed: 0,
        }),
        GameCommand::Labyrinth(LabyrinthCmd::SetPortalState {
            portal: biter,
            open: true,
        }),
        GameCommand::Labyrinth(LabyrinthCmd::StandDescent {
            at: Point3D::new(1, 1, 0),
        }),
        GameCommand::Labyrinth(LabyrinthCmd::StandAscent {
            at: Point3D::new(1, 1, 0),
        }),
        GameCommand::Labyrinth(LabyrinthCmd::ClearFloor {
            facet: Facet::Trammel,
        }),
        GameCommand::SetNarrowPassages {
            facet: Facet::Trammel,
            passages: Vec::new(),
        },
        GameCommand::RaiseBarrier {
            item_type: "stone_pillar".to_string(),
            facet: Facet::Trammel,
            tiles: Vec::new(),
        },
        GameCommand::HangDoors {
            item_type: "stone_pillar".to_string(),
            facet: Facet::Trammel,
            doors: Vec::new(),
        },
        GameCommand::SetDoor {
            door: biter,
            open: true,
        },
        GameCommand::ClearAway { item: biter },
        GameCommand::SetFloorPlan {
            facet: Facet::Trammel,
            plan: crate::FloorPlan::default(),
        },
        GameCommand::Structure(StructureCmd::RaiseStructure {
            facet: Facet::Trammel,
            origin: Point3D::new(1, 1, 0),
            rotation: 0,
            plan: crate::StructurePlan::default(),
        }),
        GameCommand::Structure(StructureCmd::SetWallPortal {
            portal: biter,
            state: crate::WallPortalState::Open,
        }),
        GameCommand::Structure(StructureCmd::StrikeWall {
            wall: biter,
            damage: 1,
        }),
        GameCommand::Structure(StructureCmd::SettleAir),
        GameCommand::Structure(StructureCmd::RepairWall {
            wall: biter,
            amount: 1,
        }),
        GameCommand::Structure(StructureCmd::DemolishStructure { structure: biter }),
        GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell: biter,
            smoke_delta: 500,
            heat_delta_milli_c: 100_000,
        }),
        GameCommand::Structure(StructureCmd::StepStructureAtmosphere),
        GameCommand::Structure(StructureCmd::ApplyAtmosphereHazard {
            mobile: biter,
            damage: 4,
        }),
        GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor {
            facet: Facet::Trammel,
            to_facet: Facet::Felucca,
            to_pos: Point3D::new(1, 1, 0),
        }),
        GameCommand::DefineMagicStone {
            item_type: "MagicStone".to_string(),
            name: "magic stone".to_string(),
            graphic: 0x0F10,
            hue: 0,
            weight: 0,
            grade: 9,
        },
        GameCommand::FadeEssence { essence: biter },
    ] {
        assert_eq!(command.actor(), None, "the shard's clock: {command:?}");
    }
    assert_eq!(
        GameCommand::Combat(CombatCmd::Poison {
            actor: biter,
            mobile,
            level: 1
        })
        .actor(),
        Some(biter)
    );
    assert_eq!(
        GameCommand::Combat(CombatCmd::PoisonDamage {
            mobile,
            damage: 4,
            source: Some(biter)
        })
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Combat(CombatCmd::CurePoison {
            actor: biter,
            mobile
        })
        .actor(),
        Some(biter)
    );
    assert_eq!(
        GameCommand::Hide {
            mobile,
            stealth_steps: 0
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(GameCommand::Reveal { mobile }.actor(), Some(mobile));
    assert_eq!(
        GameCommand::Creature(CreatureCmd::Tame {
            tamer: mobile,
            creature: Serial::new(8)
        })
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Creature(CreatureCmd::OrderPet {
            master: mobile,
            pet: Serial::new(8),
            order: PetOrder::Stay
        })
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Creature(CreatureCmd::ReleasePet {
            master: mobile,
            pet: Serial::new(8)
        })
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Creature(CreatureCmd::Mount {
            rider: mobile,
            mount: Serial::new(8)
        })
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::Creature(CreatureCmd::Dismount { rider: mobile }).actor(),
        Some(mobile)
    );
    let pet = Serial::new(0x24);
    for named in [
        GameCommand::Creature(CreatureCmd::StablePet {
            master: mobile,
            pet,
            keeper: Serial::new(0x30),
            cost_stones: 2,
            paid: Vec::new(),
        }),
        GameCommand::Creature(CreatureCmd::ClaimPet {
            master: mobile,
            pet,
        }),
        GameCommand::Creature(CreatureCmd::RenamePet {
            master: mobile,
            pet,
            name: "Biscuit".to_string(),
        }),
    ] {
        assert_eq!(named.actor(), Some(mobile));
    }
    let swap = DragCmd::SwapWorn {
        mobile,
        item: Serial::new(0x4000_0001),
        layer: Layer::OneHanded,
        off: vec![Serial::new(0x4000_0002)],
    };
    assert_eq!(GameCommand::Drag(swap).actor(), Some(mobile));
    assert_eq!(
        GameCommand::GainSkill {
            mobile,
            skill: 43,
            amount: 1,
            lower: false
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::DecaySkill {
            mobile,
            skill: 250,
            amount: 1,
            floor: 700
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::GainStat {
            mobile,
            stat: Stat::Str,
            atrophy: false
        }
        .actor(),
        Some(mobile)
    );
    assert_eq!(
        GameCommand::DecayCorpse {
            item: Serial::new(0x4000_0001)
        }
        .actor(),
        None
    );
    assert_eq!(
        GameCommand::SpawnItemIn {
            item_type: "GoldCoin".to_string(),
            container: Serial::new(0x4000_0001),
            at: Point3D::new(40, 90, 0),
            amount: 12,
            hue: None,
        }
        .actor(),
        None
    );
}

#[test]
fn rejection_codes_round_trip() {
    for rejection in CommandRejection::ALL {
        assert_eq!(CommandRejection::parse(rejection.as_str()), Some(rejection));
    }
    assert_eq!(CommandRejection::parse("ok"), None);
}

/// Commands of a domain with an enum of its own ([`StructureCmd`]) are written, stored and applied
/// in that domain's files. How many are still outside any only goes down: a new command goes into
/// its domain's enum, or starts one.
#[test]
fn commands_outside_a_domain_only_get_fewer() {
    const MOST: usize = 83;
    let source = include_str!("../command.rs");
    let variants = source
        .split_once("pub enum GameCommand {\n")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map_or("", |(variants, _)| variants);
    let of_no_domain = variants
        .lines()
        .filter_map(|line| line.strip_prefix("    "))
        .filter(|line| line.starts_with(|first: char| first.is_ascii_uppercase()))
        .filter(|line| !line.contains('('))
        .count();
    assert_eq!(of_no_domain, MOST, "lower MOST when it goes down");
}
