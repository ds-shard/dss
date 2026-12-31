//! RFC-0008 invariants 1 and 3 for the fact stream of `EcsrWorld`.
//!
//! A deterministic pseudo-random walk drives every public mutator (valid and invalid calls
//! alike) on a recording world. Invariant 3: each successful mutation emits at least one fact.
//! Invariant 1: a world restored from an earlier snapshot, plus the facts emitted since,
//! reproduces the live world's snapshot exactly.
#![allow(clippy::expect_used)]

use std::collections::BTreeSet;

use uo_ecsr::{
    Body, BoundarySegment, ClaimRecord, CollectiveRole, Creature, CrisisStage, DocumentPlacement,
    Door, EcsrError, EcsrWorld, EssenceColor, Fact, FloorPlan, Hue, MindTier, Name, NarrowPassage,
    Opening, PetOrder, PlannedCell, PlannedPortal, PlannedWall, RelationKind, RuleKey, Said,
    SkillValue, Skills, SnapshotComponent, SocialRelation, Space, SpaceCell, Stance, Stats,
    StructurePlan, TaleKind, Temper, WallPortal, WallPortalState, Weight,
};
use uo_types::{Direction, Facet, Layer, Point3D, Serial, SkillLock, Stat, TileRect};

/// Small deterministic generator (64-bit LCG); no `rand` dependency, same walk on every run.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next()).unwrap_or(0) % n.max(1)
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

const FACETS: [Facet; 2] = [Facet::Felucca, Facet::Trammel];
const LAYERS: [Layer; 4] = [Layer::OneHanded, Layer::Shoes, Layer::Ring, Layer::Backpack];
const DIRECTIONS: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::Down,
];
const FACTIONS: [&str; 3] = ["Britain", "Miners", "Shadowlords"];

fn tile(rng: &mut Lcg) -> Point3D {
    // Mostly in bounds, sometimes outside every facet so `OutOfFacet` paths run too.
    let x = if rng.below(20) == 0 {
        u16::MAX - 1
    } else {
        u16::try_from(10 + rng.below(30)).unwrap_or(10)
    };
    let y = u16::try_from(10 + rng.below(30)).unwrap_or(10);
    Point3D { x, y, z: 0 }
}

/// A room of four tiles by four with a door to outside, and one behind it.
fn cottage() -> StructurePlan {
    let room = |key, min_q, max_q| PlannedCell {
        key,
        name: format!("room {key}"),
        cell: SpaceCell {
            min_q,
            max_q,
            volume_dm3: 40_000,
            ..SpaceCell::default()
        },
    };
    let wall = |key, p0_q, p1_q, cells: &[u16]| PlannedWall {
        key,
        wall: BoundarySegment {
            p0_q,
            p1_q,
            height_mm: 2_500,
            hp: 100,
            max_hp: 100,
            ..BoundarySegment::default()
        },
        cells: cells.to_vec(),
    };
    let door = |key, wall| PlannedPortal {
        key,
        name: format!("door {key}"),
        wall,
        portal: WallPortal {
            offset_q: 2,
            width_q: 4,
            head_mm: 2_100,
            ..WallPortal::default()
        },
    };
    StructurePlan {
        blueprint: "cottage".to_owned(),
        blueprint_hash: [1; 32],
        cells: vec![room(1, [0, 0], [16, 16]), room(2, [16, 0], [32, 16])],
        walls: vec![
            wall(3, [0, 0], [16, 0], &[0]),
            wall(4, [16, 0], [16, 16], &[0, 1]),
        ],
        portals: vec![door(5, 0), door(6, 1)],
        walls_on_map: false,
        stairs: Vec::new(),
    }
}

/// Runs one random mutation. Returns whether it succeeded and must therefore have emitted.
fn step(
    w: &mut EcsrWorld,
    rng: &mut Lcg,
    mobiles: &mut Vec<Serial>,
    items: &mut Vec<Serial>,
    socials: &mut Vec<Serial>,
) -> bool {
    let any = |rng: &mut Lcg, list: &[Serial]| -> Serial {
        if list.is_empty() || rng.below(25) == 0 {
            Serial::new(0x3FFF_0000) // unknown serial
        } else {
            list[rng.below(list.len())]
        }
    };
    let mobile = any(rng, mobiles);
    let mobile2 = any(rng, mobiles);
    let item = any(rng, items);
    let item2 = any(rng, items);
    let social = any(rng, socials);
    let entity_any = match rng.below(3) {
        0 => mobile,
        1 => item,
        _ => social,
    };
    match rng.below(72) {
        0 => {
            let prefab = rng.pick(&[None, Some("Human"), Some("NoSuchPrefab")]);
            let body = rng.pick(&[None, Some(0x0009u16)]);
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            let serial = w
                .spawn_mobile("Mob", prefab, facet, pos, body)
                .expect("spawn mobile");
            mobiles.push(serial);
            true
        }
        1 => {
            let prefab = rng.pick(&[None, Some("IronLongsword")]);
            let gfx = rng.pick(&[None, Some(0x0E75u16)]);
            let serial = w.spawn_item("Thing", prefab, gfx).expect("spawn item");
            items.push(serial);
            true
        }
        2 => {
            let target = match rng.below(3) {
                0 => mobile,
                1 => item,
                _ => social,
            };
            let ok = w.despawn(target).is_ok();
            if ok {
                mobiles.retain(|&s| s != target);
                items.retain(|&s| s != target);
                socials.retain(|&s| s != target);
            }
            ok
        }
        3 => {
            if rng.below(2) == 0 {
                w.put_in_container(item, item2).is_ok()
            } else {
                let spot = Point3D::new(rng.pick(&[44u16, 60, 186]), rng.pick(&[65u16, 159]), 0);
                w.put_in_container_at(item, item2, Some(spot)).is_ok()
            }
        }
        4 => {
            let layer = rng.pick(&LAYERS);
            w.equip_item(item, mobile, layer).is_ok()
        }
        5 => w.set_hostile(mobile, mobile2).is_ok(),
        6 => {
            let faction = rng.pick(&FACTIONS);
            w.join_faction(mobile, faction).is_ok()
        }
        7 => {
            let active = rng.below(2) == 0;
            w.set_war_mode(mobile, active).is_ok()
        }
        8 => {
            let dir = rng.pick(&DIRECTIONS);
            let running = rng.below(2) == 0;
            w.move_mobile(mobile, dir, running).is_ok()
        }
        9 => {
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            w.place_item_on_ground(item, facet, pos).is_ok()
        }
        10 => {
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            w.set_mobile_position(mobile, facet, pos).is_ok()
        }
        11 => w.lift_item(mobile, item).is_ok(),
        12 => {
            let held = w.held_item(mobile).unwrap_or(item);
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            w.drop_item_on_ground(mobile, held, facet, pos).is_ok()
        }
        13 => {
            let held = w.held_item(mobile).unwrap_or(item);
            let spot = rng.pick(&[None, Some(Point3D::new(60, 80, 0))]);
            w.drop_item_in_container(mobile, held, item2, spot).is_ok()
        }
        14 => {
            let held = w.held_item(mobile).unwrap_or(item);
            let layer = rng.pick(&LAYERS);
            w.drop_item_equip(mobile, held, mobile2, layer).is_ok()
        }
        15 => matches!(w.rollback_held_item(mobile), Ok(Some(_))),
        16 => {
            let account = u64::try_from(rng.below(3)).unwrap_or(0);
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            match w.spawn_character(account, 0, "Hero", facet, pos) {
                Ok(serial) => {
                    mobiles.push(serial);
                    true
                }
                Err(_) => false,
            }
        }
        17 => {
            // Only a change of state is a mutation; asking for the current one changes nothing.
            let online = rng.below(2) == 0;
            let changes = w
                .player_character(mobile)
                .is_some_and(|c| c.online != online);
            w.set_character_online(mobile, online).is_ok() && changes
        }
        18 => {
            // Skill ids past the catalog (261) are refused.
            let skill = u16::try_from(rng.below(264)).unwrap_or(0);
            let lock = rng.pick(&SkillLock::ALL);
            w.set_skill_lock(mobile, skill, lock).is_ok()
        }
        19 => {
            // Only a new faction is a mutation; an existing one changes nothing.
            let name = rng.pick(&["Guild", "Britain"]);
            let new = !w.snapshot().factions.iter().any(|f| f == name);
            w.ensure_faction(name);
            new
        }
        20 => {
            let kind = rng.pick(&["guild", "village", "polity"]);
            let serial = w.spawn_collective("Guild", kind).expect("collective");
            socials.push(serial);
            true
        }
        21 => {
            let stage = rng.pick(&CrisisStage::ALL);
            match w.spawn_crisis("Miasma", Some(Facet::Felucca), tile(rng), 12, 250, stage) {
                Ok(serial) => {
                    socials.push(serial);
                    true
                }
                Err(_) => false,
            }
        }
        22 => {
            let stage = rng.pick(&CrisisStage::ALL);
            let intensity = Some(u16::try_from(rng.below(1000)).unwrap_or(100));
            w.set_crisis_stage(social, stage, intensity).is_ok()
        }
        23 => {
            let target = if rng.below(2) == 0 { mobile2 } else { social };
            let score = i16::try_from(rng.below(2400)).unwrap_or(0) - 1200;
            let debt = u32::try_from(rng.below(5000)).unwrap_or(10);
            let role = rng.pick(&CollectiveRole::ALL);
            let rel = match rng.below(5) {
                0 => SocialRelation::Knows,
                1 => SocialRelation::Opinion(score),
                2 => SocialRelation::Owes(debt),
                3 => SocialRelation::TradesWith,
                _ => SocialRelation::CollectiveMember(role),
            };
            w.set_social_relation(entity_any, target, rel).is_ok()
        }
        24 => {
            let target = if rng.below(2) == 0 { mobile2 } else { social };
            let kind = rng.pick(&[
                RelationKind::Knows,
                RelationKind::Opinion,
                RelationKind::Owes,
                RelationKind::TradesWith,
                RelationKind::CollectiveMember,
            ]);
            matches!(w.remove_social_relation(entity_any, target, kind), Ok(true))
        }
        25 => w.recompute_collective_aggregates(social).is_ok(),
        26 => {
            let tier = rng.pick(&MindTier::ALL);
            let budget = u16::try_from(rng.below(30)).unwrap_or(5);
            w.assign_mind(entity_any, tier, budget, 100).is_ok()
        }
        27 => {
            let tier = rng.pick(&MindTier::ALL);
            w.set_mind_tier(entity_any, tier).is_ok()
        }
        28 => {
            let delta = i32::try_from(rng.below(40)).unwrap_or(0) - 10;
            w.adjust_renown(entity_any, delta).is_ok()
        }
        29 => {
            let delta = i16::try_from(rng.below(200)).unwrap_or(0) - 100;
            (entity_any != mobile2) && w.adjust_opinion(entity_any, mobile2, delta).is_ok()
        }
        30 => {
            let prefab = rng.pick(&[Some("deed"), Some("contract"), Some("charter"), None]);
            let pos = tile(rng);
            let placement = DocumentPlacement::Ground {
                facet: rng.pick(&FACETS),
                pos,
            };
            match w.issue_document(
                mobile,
                prefab,
                "Writ",
                ClaimRecord {
                    subject: mobile2,
                    beneficiary: mobile,
                    obligation_amount: 100,
                    claim_label: "Writ".to_string(),
                    revoked: false,
                },
                placement,
            ) {
                Ok(doc) => {
                    items.push(doc);
                    true
                }
                Err(_) => false,
            }
        }
        31 => w.seal_document(mobile, item).is_ok(),
        32 => {
            let prefab = rng.pick(&[Some("deed"), Some("wax_seal"), None]);
            let quality = u16::try_from(rng.below(1100)).unwrap_or(500);
            let placement = DocumentPlacement::Container { container: item2 };
            match w.forge_document(
                mobile,
                mobile2,
                prefab,
                "Forged Writ",
                ClaimRecord {
                    subject: mobile2,
                    beneficiary: mobile,
                    obligation_amount: 250,
                    claim_label: "Forged Writ".to_string(),
                    revoked: false,
                },
                quality,
                placement,
            ) {
                Ok(doc) => {
                    items.push(doc);
                    true
                }
                Err(_) => false,
            }
        }
        33 => w.break_seal(mobile, item).is_ok(),
        34 => w.revoke_claim(mobile, item).is_ok(),
        35 => {
            let ok = match rng.below(2) {
                0 => w.clear_away(item).is_ok(),
                _ => w.destroy_item(item).is_ok(),
            };
            if ok {
                items.retain(|&s| s != item);
            }
            ok
        }
        36 => {
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            match w.spawn_chronicle_book(
                mobile,
                facet,
                pos,
                "Chronicle".to_string(),
                "Events transpired.".to_string(),
                10,
                42,
            ) {
                Ok(serial) => {
                    items.push(serial);
                    true
                }
                Err(_) => false,
            }
        }
        37 => {
            let body = rng.pick(&[0x0190u16, 0x0191, 0x00C9]);
            let hue = rng.pick(&[0u16, 0x0021]);
            w.set_body(mobile, body, hue).is_ok()
        }
        38 => {
            let v = u16::try_from(10 + rng.below(90)).unwrap_or(10);
            let stats = Stats {
                str_val: v,
                dex_val: 100 - v,
                int_val: 25,
            };
            w.set_stats(mobile, stats).is_ok()
        }
        39 => {
            let mut skills = Skills::default();
            let id = u16::try_from(rng.below(262)).unwrap_or(0);
            skills.set(
                id,
                SkillValue::new(
                    u16::try_from(rng.below(1000)).unwrap_or(0),
                    rng.pick(&SkillLock::ALL),
                ),
            );
            w.set_skills(mobile, skills).is_ok()
        }
        40 => {
            let layer = rng.pick(&LAYERS);
            match w.spawn_worn(mobile, "Robe", layer, 0x1F03, 0x0021) {
                Ok(serial) => {
                    items.push(serial);
                    true
                }
                Err(_) => false,
            }
        }
        41 => {
            let worn: Vec<Serial> = w
                .worn_items(mobile)
                .map(|worn| worn.iter().map(|i| i.serial).collect())
                .unwrap_or_default();
            let ok = w.delete_character(mobile).is_ok();
            if ok {
                mobiles.retain(|&s| s != mobile);
                items.retain(|s| !worn.contains(s) && w.contains(*s));
            }
            ok
        }
        42 => {
            let creature = Creature {
                home: tile(rng),
                range: u8::try_from(rng.below(8)).unwrap_or(0),
                temper: rng.pick(&[
                    Temper::Calm,
                    Temper::Timid,
                    Temper::Aggressive,
                    Temper::Guard,
                ]),
                damage: rng.pick(&[None, Some(uo_ecsr::DamageRange { min: 1, max: 4 })]),
            };
            w.set_creature(mobile, creature).is_ok()
        }
        43 | 44 => {
            // Item types, seeded prefabs included: a redefinition may drop components.
            let name = rng.pick(&["Gold", "Gem", "IronLongsword", "Human"]);
            let mut look = vec![SnapshotComponent::Body(Body(rng.pick(&[0x0EED, 0x0F26])))];
            if rng.below(2) == 0 {
                look.push(SnapshotComponent::Name(Name("a thing".into())));
            }
            if rng.below(2) == 0 {
                look.push(SnapshotComponent::Hue(Hue(rng.pick(&[0, 0x35]))));
            }
            if rng.below(3) == 0 {
                look.push(SnapshotComponent::Weight(Weight(1)));
            }
            let before = w.prefab_definition(name);
            let ok = if rng.below(4) == 0 {
                w.define_prefab(name, &look).is_ok()
            } else {
                w.define_item_type(name, &look).is_ok()
            };
            ok && w.prefab_definition(name) != before
        }
        46 => {
            // Self, an item or a mobile with no hits left is refused; the current combatant
            // again changes nothing (RFC-0023).
            let target = rng.pick(&[None, Some(mobile2), Some(mobile), Some(item)]);
            let changes = w.combatant(mobile) != target;
            w.set_combatant(mobile, target).is_ok() && changes
        }
        47 => {
            let hits = rng.pick(&[0u16, 1, 40, 500]);
            w.set_hits(mobile, hits).is_ok()
        }
        48 => {
            // A death leaves a corpse; a creature is gone, anyone else becomes a ghost.
            match w.kill(mobile) {
                Ok(corpse) => {
                    items.push(corpse);
                    mobiles.retain(|s| w.contains(*s));
                    true
                }
                Err(_) => false,
            }
        }
        49 => {
            let hits = rng.pick(&[0u16, 1, 40]);
            w.resurrect(mobile, hits).is_ok()
        }
        51 => {
            // Skill ids past the catalog (261) are refused; a gain the rules turn down
            // (locked, capped) changes nothing (RFC-0015 phase 2).
            let skill = u16::try_from(rng.below(264)).unwrap_or(0);
            let amount = rng.pick(&[1u16, 4]);
            let lower = rng.below(2) == 0;
            if rng.below(4) == 0 {
                matches!(w.decay_skill(mobile, skill, amount, 700, 10), Ok(true))
            } else {
                matches!(w.gain_skill(mobile, skill, amount, lower, 10), Ok(true))
            }
        }
        52 => {
            // A stat at its max or the sum at its cap changes nothing (RFC-0015 phase 2).
            let stat = rng.pick(&Stat::ALL);
            matches!(w.gain_stat(mobile, stat, rng.below(2) == 0), Ok(true))
        }
        53 => {
            let stat = rng.pick(&Stat::ALL);
            let lock = rng.pick(&[SkillLock::Up, SkillLock::Down, SkillLock::Locked]);
            w.set_stat_lock(mobile, stat, lock).is_ok()
        }
        54 => {
            // A stack loses one unit; the last one, or a lone item, is gone (front 8).
            match w.consume_item(item) {
                Ok(0) => {
                    items.retain(|s| w.contains(*s));
                    true
                }
                Ok(_) => true,
                Err(_) => false,
            }
        }
        55 => {
            // Hunger is capped at full; setting what it already is changes nothing (front 8).
            let hunger = rng.pick(&[0u8, 7, 20, 30]);
            matches!(w.set_hunger(mobile, hunger), Ok(true))
        }
        56 => w.count_murder(mobile).is_ok(),
        59 => {
            // Poison sets a removable component, capped at Lethal; a ghost cannot be poisoned
            // and curing the healthy changes nothing (front 12).
            if rng.below(2) == 0 {
                let level = rng.pick(&[0u8, 2, 4, 9]);
                matches!(w.poison(mobile, level), Ok(true))
            } else {
                matches!(w.cure(mobile), Ok(true))
            }
        }
        57 => {
            // Only a creature can be despawned, with all it wears (RFC-0027).
            let worn: Vec<Serial> = w
                .worn_items(mobile)
                .map(|worn| worn.iter().map(|i| i.serial).collect())
                .unwrap_or_default();
            let ok = w.despawn_creature(mobile).is_ok();
            if ok {
                mobiles.retain(|&s| s != mobile);
                items.retain(|s| !worn.contains(s) && w.contains(*s));
            }
            ok
        }
        58 => {
            // Hiding sets a removable component; revealing someone in sight changes nothing.
            if rng.below(2) == 0 {
                let steps = rng.pick(&[0u16, 4]);
                matches!(w.hide(mobile, steps), Ok(true))
            } else {
                matches!(w.reveal(mobile), Ok(true))
            }
        }
        60 => {
            // Taming relates the creature to its master; an order changes a pet's component.
            match rng.below(7) {
                0 => w.tame(mobile, mobile2).is_ok(),
                1 => {
                    let order =
                        rng.pick(&[PetOrder::Follow(mobile2), PetOrder::Guard, PetOrder::Stay]);
                    matches!(w.set_pet_order(mobile, order), Ok(true))
                }
                2 => {
                    let target = any(rng, mobiles);
                    let order = rng.pick(&[PetOrder::Attack(target), PetOrder::Stop]);
                    w.order_pet(mobile2, mobile, order).is_ok()
                }
                3 => w.release_pet_of(mobile2, mobile).is_ok(),
                4 => w.mount(mobile2, mobile).is_ok(),
                5 => w.dismount(mobile2).is_ok(),
                _ => {
                    let _ = w.pets_of(mobile2);
                    false
                }
            }
        }
        61 => {
            // Knockout charges, Downed, Permadead, the execution cooldown and kill records
            // (RFC-0033): components and non-fragmenting pairs to prefabs.
            let now = u64::try_from(rng.below(4_000)).unwrap_or(0);
            let species = rng.pick(&["Human", "IronLongsword", "NoSuchPrefab"]);
            match rng.below(11) {
                // A rest at an inn: only a tired explorer begins one, logging out pauses it.
                9 => w.begin_rest(mobile, now).is_ok(),
                10 => match rng.below(3) {
                    0 => matches!(w.pause_rest(mobile, now), Ok(true)),
                    1 => matches!(w.resume_rest(mobile, now), Ok(true)),
                    _ => w.end_rest(mobile).is_ok(),
                },
                7 => w.enlist_explorer(mobile).is_ok(),
                8 => {
                    let amount = rng.pick(&[0u16, 5, 20]);
                    let before = w.explorer_progress(mobile).map(|p| p.soul_power).ok();
                    w.restore_soul_power(mobile, amount)
                        .ok()
                        .is_some_and(|after| Some(after) != before)
                }
                0 => {
                    let cause = rng.pick(&[None, Some(mobile2)]);
                    let wake = now + u64::try_from(rng.below(1_000)).unwrap_or(0);
                    let wake = if rng.below(10) == 0 {
                        now.saturating_sub(1)
                    } else {
                        wake
                    };
                    w.knock_out(mobile, cause, now, wake).is_ok()
                }
                1 => {
                    let rescuer = rng.pick(&[mobile, mobile2]);
                    w.revive_downed(mobile, rescuer, now).is_ok()
                }
                2 => w.execute_downed(mobile2, mobile, now, now + 2_000).is_ok(),
                3 => w.recover_knockout_charge(mobile, 0, &[]).is_ok(),
                4 => w.record_first_kill(mobile, species, 10).is_ok(),
                5 => w.count_species_kill(mobile, species).is_ok(),
                _ => {
                    let xp = rng.pick(&[0u32, 5]);
                    w.award_xp(mobile, xp).is_ok() && xp > 0
                }
            }
        }
        63 => {
            // Essences (RFC-0033 §3): kinds as prefabs, drops on the ground, absorption as a
            // non-fragmenting data pair to the essence, its taming, and fragment stones.
            let now = u64::try_from(rng.below(10_000)).unwrap_or(0);
            let props = uo_ecsr::EssenceProps {
                grade: rng.pick(&[9u8, 0]),
                color: uo_ecsr::EssenceColor::Green,
                is_guardian: false,
                passive_id: 1,
                active_ids: [2, 0, 0, 0],
                soul_cost: 0,
            };
            let drops = w.essence_drops();
            let lying = drops.get(rng.below(3)).map_or(item, |(drop, _)| *drop);
            let held = w
                .held_essences(mobile)
                .ok()
                .and_then(|held| held.first().map(|(essence, _)| *essence))
                .unwrap_or(item);
            match rng.below(9) {
                0 => {
                    // Defining the same kind again changes nothing and records nothing.
                    let before = w.prefab_definition("Essence_Goblin");
                    w.define_essence("Essence_Goblin", props, 0x1F19, 0).is_ok()
                        && w.prefab_definition("Essence_Goblin") != before
                }
                1 => w
                    .spawn_essence_drop("Essence_Goblin", rng.pick(&FACETS), tile(rng), now)
                    .is_ok(),
                2 => w.absorb_essence(mobile, lying, now).is_ok(),
                3 => {
                    let delta = rng.pick(&[0u16, 300, 900]);
                    w.advance_essence_taming(mobile, held, delta).is_ok()
                }
                4 => w.remove_essence(mobile, held).is_ok(),
                5 => w
                    .cast_essence_active(mobile, held, 0, Some(mobile2), 50, now)
                    .is_ok(),
                6 => w.fade_essence(lying, now).is_ok(),
                7 => {
                    let creatures = w.creatures();
                    let creature = creatures.first().map_or(mobile, |&(creature, _)| creature);
                    let color = rng.pick(&[EssenceColor::Green, EssenceColor::Black]);
                    w.cast_innate_active(creature, color, 9, mobile2, now)
                        .is_ok()
                }
                _ => {
                    let stone = uo_ecsr::FragmentStone {
                        charges: rng.pick(&[0u8, 3]),
                        lookback_ticks: 72_000,
                    };
                    w.set_fragment_stone(item, stone).is_ok()
                }
            }
        }
        62 => {
            // The Labyrinth's cycle (RFC-0033 §2): a social cycle, a floor rule, portal items
            // and each explorer's entry; a rift's way out (RFC-0043 §6); expelling the first
            // floor ends the cycle; a way down holds the second floor until its own expulsion.
            let now = u64::try_from(rng.below(300_000)).unwrap_or(0);
            let portal = w
                .portal_gates()
                .get(rng.below(5))
                .map_or(item, |(gate, _)| *gate);
            match rng.below(8) {
                0 => {
                    let start = uo_ecsr::LabyrinthStart {
                        cycle_id: u64::try_from(rng.below(5)).unwrap_or(0),
                        plaza: Facet::Felucca,
                        blue_at: tile(rng),
                        red_at: tile(rng),
                        floor1_seed: 7,
                    };
                    w.start_labyrinth_cycle(start, now).is_ok()
                }
                1 => w.set_portal_open(portal, rng.below(2) == 0).is_ok(),
                2 => w.enter_portal(mobile, portal, tile(rng), now).is_ok(),
                3 => w
                    .open_rift_exit(Facet::Trammel, tile(rng), tile(rng), now)
                    .is_ok(),
                4 => w.stand_descent(tile(rng)).is_ok(),
                5 => w.stand_ascent(tile(rng)).is_ok(),
                6 => w
                    .expel_floor(Facet::Ilshenar, Facet::Felucca, tile(rng), now)
                    .is_ok(),
                _ => w
                    .expel_floor(Facet::Trammel, Facet::Felucca, tile(rng), now)
                    .is_ok(),
            }
        }
        50 => {
            // A corpse decays, or a floor of the Labyrinth starts anew (RFC-0033 §1): one with
            // nothing loose on it is as it was.
            let floor = rng.pick(&FACETS);
            let ok = match rng.below(8) {
                0 => !w.loose_on(floor).is_empty() && w.clear_floor(floor).is_ok(),
                _ => w.decay_corpse(item).is_ok(),
            };
            if ok {
                items.retain(|s| w.contains(*s));
            }
            ok
        }
        64 => {
            // BodyScale clamps to 50..=250; out-of-range inputs still emit the clamped component.
            let scale = rng.pick(&[0u16, 40, 70, 100, 135, 136, 180, 300]);
            w.set_body_scale(mobile, scale).is_ok()
        }
        65 => {
            // NarrowPassage lives on non-wire social entities carrying (InFacet, _).
            if rng.below(3) != 0 {
                let facet = rng.pick(&FACETS);
                let origin = tile(rng);
                let w_span = u16::try_from(rng.below(4)).unwrap_or(0);
                let h_span = u16::try_from(rng.below(4)).unwrap_or(0);
                let passage = NarrowPassage::rect(
                    origin.x,
                    origin.y,
                    origin.x.saturating_add(w_span),
                    origin.y.saturating_add(h_span),
                );
                if rng.below(4) == 0 {
                    // All those of a facet at once. The same again changes nothing.
                    let before = w.narrow_passages();
                    let ok = w.set_narrow_passages(facet, &[passage]).is_ok();
                    let now = w.narrow_passages();
                    let gone = |s: &Serial| {
                        let was = before.iter().any(|(serial, ..)| serial == s);
                        was && !now.iter().any(|(serial, ..)| serial == s)
                    };
                    socials.retain(|s| !gone(s));
                    let new = now.iter().filter(|new| !before.contains(new));
                    socials.extend(new.map(|&(serial, ..)| serial));
                    return ok && now != before;
                }
                match w.mark_narrow_passage(facet, passage) {
                    Ok(serial) => {
                        socials.push(serial);
                        true
                    }
                    Err(_) => false,
                }
            } else {
                let passages = w.narrow_passages();
                let target = if passages.is_empty() || rng.below(5) == 0 {
                    Serial::new(0xFFFF_0000)
                } else {
                    passages[rng.below(passages.len())].0
                };
                let ok = w.remove_narrow_passage(target).is_ok();
                if ok {
                    socials.retain(|&s| s != target);
                }
                ok
            }
        }
        68 => {
            // A piece in the way is an item like others, but that nobody takes it.
            let facet = rng.pick(&FACETS);
            let tiles = [(tile(rng), 0x1352)];
            match w.raise_barrier("stone_pillar", facet, &tiles) {
                Ok(raised) => {
                    items.extend(raised);
                    true
                }
                Err(_) => false,
            }
        }
        71 => {
            // A building goes up, or one that stands is worked on (RFC-0065 §4).
            let buildings = w.structures();
            if buildings.is_empty() || rng.below(6) == 0 {
                let facet = rng.pick(&FACETS);
                let turn = u8::try_from(rng.below(5)).unwrap_or(0);
                return w
                    .raise_structure(facet, tile(rng), turn, &cottage())
                    .is_ok();
            }
            let building = &buildings[rng.below(buildings.len())];
            match rng.below(5) {
                0 => w.settle_air().is_ok(),
                1 if !building.walls.is_empty() => {
                    let wall = building.walls[rng.below(building.walls.len())].serial;
                    w.strike_wall(wall, rng.pick(&[0, 40, 100])).is_ok()
                }
                2 if !building.walls.is_empty() => {
                    let wall = building.walls[rng.below(building.walls.len())].serial;
                    w.repair_wall(wall, rng.pick(&[0, 40, 100])).is_ok()
                }
                3 if !building.portals.is_empty() => {
                    let portal = building.portals[rng.below(building.portals.len())].serial;
                    let state = rng.pick(WallPortalState::ALL);
                    w.set_wall_portal(portal, state).is_ok()
                }
                4 => w.demolish_structure(building.serial).is_ok(),
                _ => false,
            }
        }
        70 => {
            // A house gets a door, or one it has swings (RFC-0040 §1).
            let facet = rng.pick(&FACETS);
            let mut doors: Vec<_> = w.doors(facet);
            if !doors.is_empty() && rng.below(3) > 0 {
                let (leaf, _) = doors[rng.below(doors.len())];
                return w.set_door(leaf, w.is_barrier(leaf)).is_ok();
            }
            if rng.below(3) == 0 {
                doors.pop();
            }
            let mut doors: Vec<_> = doors.into_iter().map(|(_, door)| door).collect();
            doors.push(Door {
                at: tile(rng),
                graphic: 0x06A5,
                aside: (-1, 0),
            });
            w.hang_doors("stone_pillar", facet, &doors).is_ok()
        }
        69 => {
            // A floor gets another plan (RFC-0040 §1): a hall and what leads out of it.
            let facet = rng.pick(&FACETS);
            let (hall, end) = (tile(rng), tile(rng));
            let area = TileRect::new(hall.x, hall.y, 20, 20);
            let sound_permille = rng.pick(&[0u16, 300, 1_000, 1_001]);
            let corridor = vec![TileRect::new(hall.x, hall.y, end.x, end.y)];
            let space = Space {
                area,
                sound_permille,
            };
            let opening = Opening {
                corridor,
                sound_permille,
                flooded: sound_permille == 300,
            };
            let plan = FloorPlan {
                spaces: vec![("hall".to_string(), space)],
                openings: vec![("tunnel".to_string(), opening)],
            };
            w.set_floor_plan(facet, &plan).is_ok()
        }
        67 => {
            // An antidote is used up, and never shortens the last one (RFC-0033 §7).
            let until_tick = rng.pick(&[0u64, 500, 6_000]);
            let ok = w.drink_miasma_antidote(mobile, item, until_tick).is_ok();
            if ok {
                items.retain(|s| w.contains(*s));
            }
            ok
        }
        66 => {
            // Physical verbs: Throw (item & mobile), Shove, Leap, Taunt, Grapple, Scrutinize (RFC-0041 §3).
            match rng.below(7) {
                0 => {
                    let target = if rng.below(2) == 0 { item } else { mobile2 };
                    let dest = match w.mobile_snapshot(mobile) {
                        Ok(snap) => {
                            let dx = rng.pick(&[0u16, 1, 2, 3]);
                            let dy = rng.pick(&[0u16, 1, 2]);
                            Point3D::new(
                                snap.pos.x.saturating_add(dx),
                                snap.pos.y.saturating_add(dy),
                                snap.pos.z,
                            )
                        }
                        Err(_) => tile(rng),
                    };
                    let tick = u64::try_from(rng.below(10_000)).unwrap_or(0);
                    let ok = w.throw_target(mobile, target, dest, tick).is_ok();
                    if ok {
                        items.retain(|s| w.contains(*s));
                        mobiles.retain(|s| w.contains(*s));
                    }
                    ok
                }
                1 => {
                    let dir = rng.pick(&DIRECTIONS);
                    w.shove_target(mobile, mobile2, dir).is_ok()
                }
                2 => {
                    let ahead = rng.pick(&[0u16, 2, 3]);
                    w.mobile_snapshot(mobile).is_ok_and(|me| {
                        let to = Point3D::new(me.pos.x, me.pos.y.saturating_add(ahead), me.pos.z);
                        w.leap(mobile, to).is_ok()
                    })
                }
                3 => w.taunt(mobile, mobile2).is_ok(),
                4 => w.grapple(mobile, mobile2).is_ok(),
                5 => w.let_go(mobile).is_ok(),
                _ => {
                    let target = if rng.below(2) == 0 { item } else { mobile2 };
                    let _ = w.scrutinize_target(mobile, target);
                    false
                }
            }
        }
        _ => {
            let name = rng.pick(&["Gold", "Gem", "IronLongsword", "Human", "Nothing"]);
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            let amount = rng.pick(&[0u16, 1, 50]);
            let hue = rng.pick(&[None, Some(0u16), Some(0x35)]);
            match w.spawn_ground_item(name, facet, pos, amount, hue) {
                Ok(serial) => {
                    items.push(serial);
                    true
                }
                Err(_) => false,
            }
        }
    }
}

/// Asserts that `other` reads exactly like `live`, snapshot and every query alike.
fn assert_same_world(live: &EcsrWorld, other: &EcsrWorld, what: &str) {
    assert_eq!(other.snapshot(), live.snapshot(), "{what}: snapshot");
    assert_eq!(other.grid(), live.grid(), "{what}: spatial grid");
    let (want, got) = (live.query_view(), other.query_view());
    if want != got {
        let first = want
            .lines()
            .zip(got.lines())
            .find(|(a, b)| a != b)
            .map_or_else(String::new, |(a, b)| format!("\n live: {a}\n {what}: {b}"));
        panic!("{what}: a query reads differently{first}");
    }
}

fn replay(from: &uo_ecsr::WorldSnapshot, facts: &[Fact]) -> EcsrWorld {
    let mut restored = EcsrWorld::from_snapshot(from).expect("restore checkpoint");
    for fact in facts {
        restored.apply_fact(fact).expect("apply fact");
    }
    restored
}

#[test]
fn facts_replay_to_the_live_snapshot() {
    for seed in [1_u64, 7, 42, 2026, 31_337, 65_521] {
        let mut rng = Lcg(seed);
        let mut w = EcsrWorld::new();
        let (mut mobiles, mut items, mut socials) = (Vec::new(), Vec::new(), Vec::new());

        // State before the first checkpoint is never recorded.
        for _ in 0..40 {
            step(&mut w, &mut rng, &mut mobiles, &mut items, &mut socials);
        }
        let checkpoint_a = w.snapshot();
        w.set_fact_recording(true);
        assert!(w.is_recording_facts());

        let mut since_a = Vec::new();
        let mut since_b = Vec::new();
        let mut checkpoint_b = None;
        for n in 0..600 {
            let succeeded = step(&mut w, &mut rng, &mut mobiles, &mut items, &mut socials);
            let facts = w.drain_facts();
            if succeeded {
                assert!(
                    !facts.is_empty(),
                    "seed {seed}, step {n}: a successful mutation emitted no fact (invariant 3)"
                );
            }
            since_a.extend(facts.iter().cloned());
            if checkpoint_b.is_some() {
                since_b.extend(facts);
            }
            if n == 300 {
                checkpoint_b = Some(w.snapshot());
            }
        }

        assert_same_world(
            &w,
            &replay(&checkpoint_a, &since_a),
            &format!("seed {seed}, facts from A"),
        );
        let checkpoint_b = checkpoint_b.expect("mid checkpoint");
        assert_same_world(
            &w,
            &replay(&checkpoint_b, &since_b),
            &format!("seed {seed}, facts from B"),
        );
        assert_same_world(
            &w,
            &EcsrWorld::from_snapshot(&w.snapshot()).expect("restore"),
            &format!("seed {seed}, restored snapshot"),
        );

        // The replayed world keeps allocating after the live world's last serial.
        let mut replayed = replay(&checkpoint_a, &since_a);
        let next = replayed.spawn_item("After", None, None).expect("alloc");
        assert!(items.iter().all(|&s| s.raw() < next.raw()));
    }
}

#[test]
fn recording_is_opt_in_and_apply_never_records() {
    let mut w = EcsrWorld::new();
    let hero = w
        .spawn_mobile(
            "Hero",
            Some("Human"),
            Facet::Trammel,
            Point3D { x: 5, y: 5, z: 0 },
            None,
        )
        .expect("spawn");
    assert!(!w.is_recording_facts());
    assert!(w.drain_facts().is_empty(), "nothing recorded while off");

    w.set_fact_recording(true);
    w.set_war_mode(hero, true).expect("war");
    let facts = w.drain_facts();
    assert_eq!(facts.len(), 1);
    assert!(w.drain_facts().is_empty(), "drain empties the buffer");

    let snapshot = w.snapshot();
    let mut restored = EcsrWorld::from_snapshot(&snapshot).expect("restore");
    assert!(
        !restored.is_recording_facts(),
        "a restored world does not record"
    );
    restored.set_fact_recording(true);
    restored.apply_fact(&facts[0]).expect("idempotent set");
    assert!(
        restored.drain_facts().is_empty(),
        "applying a fact emits nothing"
    );

    // Invalid facts are refused without touching the world.
    let before = restored.snapshot();
    assert!(
        restored
            .apply_fact(&Fact::Spawn {
                serial: hero,
                mobile: true,
                prefab: None,
            })
            .is_err(),
        "spawn of a live serial"
    );
    assert!(
        restored
            .apply_fact(&Fact::Despawn {
                serial: Serial::new(0x0000_7777),
            })
            .is_err(),
        "despawn of an unknown serial"
    );
    assert!(
        restored
            .apply_fact(&Fact::ReserveSerial {
                serial: Serial::new(0),
            })
            .is_err(),
        "reserve of a serial outside both ranges"
    );
    assert_eq!(restored.snapshot(), before);
}

/// A reserved serial is never handed out again, though no entity carries it.
#[test]
fn a_reserved_serial_moves_the_allocator_past_it() {
    let mut world = EcsrWorld::new();
    let reserved = Serial::new(0x0000_0005);
    world
        .apply_fact(&Fact::ReserveSerial { serial: reserved })
        .expect("reserve");
    assert!(!world.contains(reserved), "no entity is spawned");
    assert_eq!(world.snapshot().cursors.next_mobile, 0x0000_0006);

    let next = world
        .spawn_mobile("Next", None, Facet::Felucca, Point3D::new(1, 1, 0), None)
        .expect("spawn");
    assert_eq!(next, Serial::new(0x0000_0006));

    // Reserving an older serial moves nothing back.
    world
        .apply_fact(&Fact::ReserveSerial {
            serial: Serial::new(0x0000_0002),
        })
        .expect("reserve");
    assert_eq!(world.snapshot().cursors.next_mobile, 0x0000_0007);
}

#[test]
fn an_offline_character_is_saved_but_not_seen() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let pos = Point3D { x: 20, y: 20, z: 0 };
    let hero = w
        .spawn_character(7, 0, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    assert!(w.mobiles_in_range(Facet::Felucca, pos, 5).is_empty());
    assert_eq!(w.characters_of(7), [(0, hero)]);
    assert!(w.characters_of(8).is_empty());

    w.set_character_online(hero, true).expect("log in");
    assert_eq!(w.mobiles_in_range(Facet::Felucca, pos, 5), [hero]);
    w.move_mobile(hero, Direction::East, false).expect("turn");
    w.move_mobile(hero, Direction::East, false).expect("step");
    w.set_character_online(hero, false).expect("log out");
    assert!(w.mobiles_in_range(Facet::Felucca, pos, 5).is_empty());

    // The binding and the last position survive a save and a replay of the facts.
    let saved = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
    assert_eq!(saved.characters(), w.characters());
    assert!(saved.mobiles_in_range(Facet::Felucca, pos, 5).is_empty());
    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
    let at = replayed.mobile_snapshot(hero).expect("hero").pos;
    assert_eq!(at, Point3D { x: 21, y: 20, z: 0 });

    // A mobile that is not a character cannot log in.
    let npc = w
        .spawn_mobile("Guard", Some("Human"), Facet::Felucca, pos, None)
        .expect("spawn");
    assert!(w.set_character_online(npc, true).is_err());
}

#[test]
fn a_dressed_character_replays_and_is_deleted_with_its_clothes() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let pos = Point3D { x: 20, y: 20, z: 0 };
    let hero = w
        .spawn_character(7, 1, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    w.set_body(hero, 0x0191, 0x83F4).expect("body");
    w.set_stats(
        hero,
        uo_ecsr::Stats {
            str_val: 60,
            dex_val: 20,
            int_val: 10,
        },
    )
    .expect("stats");
    let hair = w
        .spawn_worn(hero, "Hair", Layer::Hair, 0x203B, 1120)
        .expect("hair");
    let shirt = w
        .spawn_worn(hero, "Shirt", Layer::Shirt, 0x1517, 0x30)
        .expect("shirt");
    let ring = w.spawn_item("Ring", None, None).expect("ring");
    w.put_in_container(ring, shirt).expect("in the shirt");

    let worn = w.worn_items(hero).expect("worn");
    assert_eq!(
        worn.iter()
            .map(|i| (i.serial, i.layer, i.graphic, i.hue))
            .collect::<Vec<_>>(),
        [
            (shirt, Layer::Shirt, 0x1517, 0x30),
            (hair, Layer::Hair, 0x203B, 1120)
        ]
    );
    let snap = w.mobile_snapshot(hero).expect("hero");
    assert_eq!((snap.body, snap.hue), (0x0191, 0x83F4));

    // An online character stays; an offline one goes with what it wears and holds.
    w.set_character_online(hero, true).expect("log in");
    assert!(w.delete_character(hero).is_err());
    w.set_character_online(hero, false).expect("log out");
    w.delete_character(hero).expect("delete");
    for gone in [hero, hair, shirt, ring] {
        assert!(!w.contains(gone), "{gone} is gone");
    }
    assert!(w.characters_of(7).is_empty());

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
}

#[test]
fn skills_and_their_locks_replay() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let pos = Point3D { x: 20, y: 20, z: 0 };
    let hero = w
        .spawn_character(7, 0, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    assert_eq!(
        w.skills_of(hero).expect("skills"),
        uo_ecsr::Skills::default(),
        "a mobile without skills of its own has every skill at 0.0, free to rise"
    );

    let mut skills = uo_ecsr::Skills::default();
    skills.set_base(1, 500);
    skills.set_base(25, 300);
    skills.set_base(250, 820);
    w.set_skills(hero, skills).expect("skills");
    w.set_skill_lock(hero, 25, SkillLock::Locked).expect("lock");
    w.set_skill_lock(hero, 40, SkillLock::Down).expect("lock");
    assert!(
        w.set_skill_lock(hero, 262, SkillLock::Up).is_err(),
        "no skill 262"
    );
    let item = w.spawn_item("Thing", None, None).expect("item");
    assert!(
        w.set_skill_lock(item, 1, SkillLock::Up).is_err(),
        "items have no skills"
    );

    let now = w.skills_of(hero).expect("skills");
    assert_eq!((now.get(1).base, now.get(1).lock), (500, SkillLock::Up));
    assert_eq!(
        (now.get(25).base, now.get(25).lock),
        (300, SkillLock::Locked)
    );
    assert_eq!((now.get(40).base, now.get(40).lock), (0, SkillLock::Down));
    assert_eq!(now.get(250).base, 820);
    assert_eq!(now.get(999).base, 0);
    assert_eq!(now.total(), 1620);

    // No global cap (RFC-0046): gains work past 700.0; legacy `lower: true` still lowers a Down skill.
    assert!(w.gain_skill(hero, 1, 3, false, 100).expect("gain"));
    assert!(
        !w.gain_skill(hero, 25, 1, false, 101).expect("locked"),
        "locked"
    );
    assert!(
        !w.gain_skill(hero, 40, 1, false, 102).expect("down"),
        "set to fall"
    );
    assert!(
        w.gain_skill(hero, 262, 1, false, 103).is_err(),
        "no skill 262"
    );
    let mut full = w.skills_of(hero).expect("skills");
    for id in 2..8 {
        full.set_base(id, 1_000);
    }
    full.set_base(40, 197);
    w.set_skills(hero, full).expect("skills");
    assert!(w.skills_of(hero).expect("skills").total() > 7_000);
    assert!(
        w.gain_skill(hero, 1, 1, false, 103).expect("no global cap"),
        "no global cap"
    );
    assert!(w.gain_skill(hero, 1, 1, true, 104).expect("legacy lower"));
    let now = w.skills_of(hero).expect("skills");
    assert_eq!((now.get(1).base, now.get(40).base), (505, 196));
    assert_eq!(now.get(1).last_used_tick, 104);

    // Decay softens unused mastery above floor and records peak_base.
    assert!(w.decay_skill(hero, 250, 20, 700, 500).expect("decay"));
    assert_eq!(
        (
            w.skills_of(hero).expect("skills").get(250).base,
            w.skills_of(hero).expect("skills").get(250).peak_base,
            w.skills_of(hero).expect("skills").get(250).last_used_tick,
        ),
        (800, 820, 500)
    );
    assert!(
        !w.decay_skill(hero, 1, 10, 700, 501).expect("below floor"),
        "skills at or below floor never decay"
    );

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
}

#[test]
fn stats_that_rise_replay() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let pos = Point3D { x: 20, y: 20, z: 0 };
    let hero = w
        .spawn_character(7, 0, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    let stats = |str_val, dex_val, int_val| Stats {
        str_val,
        dex_val,
        int_val,
    };
    w.set_stats(hero, stats(60, 10, 10)).expect("stats");
    assert_eq!(w.gain_stat(hero, Stat::Str, false), Ok(true));
    assert_eq!(w.stats_of(hero).expect("stats"), Some(stats(61, 10, 10)));
    assert_eq!(
        w.gain_stat(hero, Stat::Dex, true),
        Ok(true),
        "with every stat free to rise, nothing falls"
    );
    assert_eq!(w.stats_of(hero).expect("stats"), Some(stats(61, 11, 10)));

    w.set_stats(hero, stats(100, 100, 24)).expect("stats");
    assert_eq!(
        w.gain_stat(hero, Stat::Str, false),
        Ok(false),
        "Str is at its max"
    );
    assert_eq!(w.gain_stat(hero, Stat::Int, false), Ok(true));
    assert_eq!(
        w.gain_stat(hero, Stat::Int, false),
        Ok(false),
        "the sum is at the cap"
    );
    assert_eq!(w.stats_of(hero).expect("stats"), Some(stats(100, 100, 25)));

    assert_eq!(w.stat_locks_of(hero), Ok([SkillLock::Up; 3]));
    w.set_stat_lock(hero, Stat::Str, SkillLock::Down)
        .expect("lock");
    w.set_stat_lock(hero, Stat::Dex, SkillLock::Locked)
        .expect("lock");
    assert_eq!(
        w.stat_locks_of(hero),
        Ok([SkillLock::Down, SkillLock::Locked, SkillLock::Up])
    );
    assert_eq!(
        w.gain_stat(hero, Stat::Int, false),
        Ok(true),
        "Str makes room"
    );
    assert_eq!(w.stats_of(hero).expect("stats"), Some(stats(99, 100, 26)));

    let item = w.spawn_item("Thing", None, None).expect("item");
    assert!(
        w.gain_stat(item, Stat::Str, false).is_err(),
        "an item has no stats to gain"
    );
    assert!(w.set_stat_lock(item, Stat::Str, SkillLock::Down).is_err());
    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
}

#[test]
fn creatures_replay_and_are_listed_by_serial() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let home = Point3D { x: 30, y: 30, z: 0 };
    let player = w
        .spawn_mobile("Ann", None, Facet::Felucca, home, None)
        .expect("player");
    let rabbit = w
        .spawn_mobile("a rabbit", None, Facet::Felucca, home, Some(0x00CD))
        .expect("rabbit");
    let bird = w
        .spawn_mobile("a bird", None, Facet::Felucca, home, Some(0x0006))
        .expect("bird");
    let wanders = uo_ecsr::Creature {
        home,
        range: 5,
        temper: uo_ecsr::Temper::Calm,
        damage: None,
    };
    w.set_creature(bird, wanders).expect("bird is a mobile");
    w.set_creature(
        rabbit,
        uo_ecsr::Creature {
            range: 3,
            temper: uo_ecsr::Temper::Timid,
            ..wanders
        },
    )
    .expect("rabbit is a mobile");
    let item = w.spawn_item("Thing", None, None).expect("item");
    assert!(w.set_creature(item, wanders).is_err(), "items never wander");

    assert_eq!(w.creature(player), None, "a player is not a creature");
    assert_eq!(w.creature(bird), Some(wanders));
    assert_eq!(
        w.creatures(),
        vec![
            (
                rabbit,
                uo_ecsr::Creature {
                    range: 3,
                    temper: uo_ecsr::Temper::Timid,
                    ..wanders
                }
            ),
            (bird, wanders)
        ]
    );

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
    assert_eq!(replayed.creatures(), w.creatures());
}

#[test]
fn a_deletion_replayed_after_a_restore_despawns_in_the_same_order() {
    let mut w = EcsrWorld::new();
    let pos = Point3D { x: 30, y: 30, z: 0 };
    let hero = w
        .spawn_character(9, 0, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    // Worn in an order that differs from serial order, with two items in a pack.
    let shirt = w
        .spawn_worn(hero, "Shirt", Layer::Shirt, 0x1517, 0x30)
        .expect("shirt");
    w.spawn_worn(hero, "Hair", Layer::Hair, 0x203B, 1120)
        .expect("hair");
    w.spawn_worn(hero, "Pants", Layer::Pants, 0x1539, 0x40)
        .expect("pants");
    for name in ["Gem", "Coin"] {
        let item = w.spawn_item(name, None, None).expect("item");
        w.put_in_container(item, shirt).expect("in the shirt");
    }
    let before = w.snapshot();

    w.set_fact_recording(true);
    w.delete_character(hero).expect("live delete");
    let live = w.drain_facts();

    let mut restored = EcsrWorld::from_snapshot(&before).expect("restore");
    restored.set_fact_recording(true);
    restored.delete_character(hero).expect("replayed delete");
    assert_eq!(restored.drain_facts(), live);
    assert_eq!(restored.snapshot(), w.snapshot());
}

fn gold_coin(graphic: u16) -> Vec<uo_ecsr::SnapshotComponent> {
    use uo_ecsr::SnapshotComponent as C;
    vec![
        C::Weight(uo_ecsr::Weight(0)),
        C::Name(uo_ecsr::Name("gold coin".into())),
        C::Body(uo_ecsr::Body(graphic)),
        C::Hue(uo_ecsr::Hue(0)),
    ]
}

#[test]
fn ground_items_share_their_type_until_they_set_their_own() {
    use uo_ecsr::SnapshotComponent as C;
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let here = Point3D::new(100, 100, 5);

    w.define_prefab("GoldCoin", &gold_coin(0x0EED))
        .expect("define gold");
    let single = w
        .spawn_ground_item("GoldCoin", Facet::Felucca, here, 1, Some(0))
        .expect("one coin");
    let pile = w
        .spawn_ground_item("GoldCoin", Facet::Felucca, here, 50, Some(0x0035))
        .expect("a pile");

    // The single coin owns only its place; the pile also owns its amount and its hue.
    let owned = |serial| {
        w.snapshot()
            .entities
            .into_iter()
            .find(|e| e.serial == serial)
            .expect("snapped")
            .components
    };
    assert_eq!(owned(single), vec![C::Position(uo_ecsr::Position(here))]);
    assert_eq!(
        owned(pile),
        vec![
            C::Amount(uo_ecsr::Amount(50)),
            C::Hue(uo_ecsr::Hue(0x0035)),
            C::Position(uo_ecsr::Position(here)),
        ]
    );
    let coin = w.ground_item(single).expect("on the ground");
    assert_eq!(
        (coin.item_type.as_deref(), coin.name.as_str(), coin.graphic),
        (Some("GoldCoin"), "gold coin", 0x0EED)
    );
    assert_eq!(
        (coin.amount, coin.hue, coin.facet, coin.pos),
        (1, 0, Facet::Felucca, here)
    );
    let pile_view = w.ground_item(pile).expect("on the ground");
    assert_eq!((pile_view.amount, pile_view.hue), (50, 0x0035));

    // Redefining the type changes every coin that shares it, and the change replays.
    w.define_prefab("GoldCoin", &gold_coin(0x0EEE))
        .expect("redefine gold");
    assert_eq!(w.ground_item(single).expect("coin").graphic, 0x0EEE);
    assert_eq!(w.ground_item(pile).expect("pile").graphic, 0x0EEE);

    // Redefining it as it already is records nothing.
    let facts = w.drain_facts();
    w.define_prefab("GoldCoin", &gold_coin(0x0EEE))
        .expect("same definition");
    assert!(w.drain_facts().is_empty());

    let replayed = replay(&start, &facts);
    assert_eq!(replayed.snapshot(), w.snapshot());
    assert_eq!(replayed.ground_item(pile), w.ground_item(pile));
    let restored = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
    assert_eq!(restored.ground_item(single), w.ground_item(single));
}

#[test]
fn a_bad_item_type_or_ground_item_changes_nothing() {
    use uo_ecsr::{EcsrError, SnapshotComponent as C};
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let here = Point3D::new(100, 100, 5);

    for name in ["", "9Lives", "gold coin", "Prefab::Gold", &"A".repeat(65)] {
        assert!(matches!(
            w.define_prefab(name, &gold_coin(0x0EED)),
            Err(EcsrError::InvalidPrefab(_))
        ));
    }
    let mut twice = gold_coin(0x0EED);
    twice.push(C::Body(uo_ecsr::Body(1)));
    assert!(matches!(
        w.define_prefab("Gold", &twice),
        Err(EcsrError::InvalidPrefab(_))
    ));
    let mut placed = gold_coin(0x0EED);
    placed.push(C::Position(uo_ecsr::Position(here)));
    assert!(matches!(
        w.define_prefab("Gold", &placed),
        Err(EcsrError::InvalidPrefab(_))
    ));
    assert_eq!(
        w.spawn_ground_item("Gold", Facet::Felucca, here, 1, None),
        Err(EcsrError::UnknownPrefab("Gold".into()))
    );
    assert!(w.drain_facts().is_empty(), "refusals record nothing");

    w.define_prefab("Gold", &gold_coin(0x0EED)).expect("define");
    w.drain_facts();
    assert_eq!(
        w.spawn_ground_item("Gold", Facet::Felucca, here, 0, None),
        Err(EcsrError::ZeroAmount)
    );
    assert!(matches!(
        w.spawn_ground_item("Gold", Facet::Felucca, Point3D::new(60_000, 1, 0), 1, None),
        Err(EcsrError::OutOfFacet { .. })
    ));
    assert!(w.drain_facts().is_empty(), "refusals record nothing");

    let mut stacked = gold_coin(0x0EED);
    stacked.push(C::Amount(uo_ecsr::Amount(50)));
    assert!(matches!(
        w.define_prefab("Gold", &stacked),
        Err(EcsrError::InvalidPrefab(_))
    ));
    // An item type never takes over a prefab that owns more than an item's look.
    assert_eq!(
        w.define_item_type("Human", &gold_coin(0x0EED)),
        Err(EcsrError::NotAnItemType("Human".into()))
    );
    assert!(matches!(
        w.define_item_type("Gold", &[C::Stats(uo_ecsr::Stats::default())]),
        Err(EcsrError::InvalidPrefab(_))
    ));
    assert_eq!(
        w.spawn_ground_item("Human", Facet::Felucca, here, 1, None),
        Err(EcsrError::NotAnItemType("Human".into()))
    );
    assert!(w.drain_facts().is_empty(), "refusals record nothing");

    let bad = Fact::DefinePrefab {
        name: "bad name".into(),
        components: Vec::new(),
    };
    assert!(matches!(w.apply_fact(&bad), Err(EcsrError::InvalidFact(_))));
}

#[test]
fn a_redefined_seeded_prefab_keeps_its_definition_through_a_snapshot() {
    use uo_ecsr::SnapshotComponent as C;
    let mut w = EcsrWorld::new();
    w.define_item_type("IronLongsword", &[C::Body(uo_ecsr::Body(0x0F5E))])
        .expect("redefine");
    let snapshot = w.snapshot();
    let restored = EcsrWorld::from_snapshot(&snapshot).expect("restore");
    assert_eq!(
        restored.prefab_definition("IronLongsword"),
        Some(vec![C::Body(uo_ecsr::Body(0x0F5E))])
    );
    assert_eq!(restored.snapshot(), snapshot);
}

#[test]
fn a_human_shares_its_look_and_copies_its_stats() {
    use uo_ecsr::SnapshotComponent as C;
    let mut w = EcsrWorld::new();
    let ann = w
        .spawn_mobile(
            "Ann",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(5, 5, 0),
            None,
        )
        .expect("ann");
    let owned = w
        .snapshot()
        .entities
        .into_iter()
        .find(|e| e.serial == ann)
        .expect("snapped")
        .components;
    assert!(!owned.iter().any(|c| matches!(c, C::Body(_) | C::Hue(_))));
    assert!(owned.iter().any(|c| matches!(c, C::Stats(_))));
    assert_eq!(w.mobile_snapshot(ann).expect("ann").body, 0x0190);
}

#[test]
fn mirror_spirits_entanglement_and_despawn_replay_identically() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let pos = Point3D::new(1495, 1629, 10);

    let obelisk = w
        .spawn_item("Shrine Obelisk", None, Some(0x1183))
        .expect("obelisk");
    w.place_item_on_ground(obelisk, Facet::Felucca, pos)
        .expect("place obelisk");
    let wisp = w
        .spawn_mirror_spirit(
            "Obelisk Wisp",
            0x003A,
            Facet::Felucca,
            Facet::Malas,
            pos,
            0x0480,
            1000,
        )
        .expect("wisp");
    let shade = w
        .spawn_mirror_spirit(
            "Chain Shade",
            0x001A,
            Facet::Felucca,
            Facet::Malas,
            pos,
            0x0480,
            800,
        )
        .expect("shade");

    w.entangle_entities(obelisk, wisp).expect("entangle 1");
    w.entangle_entities(wisp, shade).expect("entangle 2");
    // Idempotent re-entangle emits nothing.
    let before_dup = w.drain_facts();
    assert!(!before_dup.is_empty());
    w.entangle_entities(obelisk, wisp)
        .expect("idempotent entangle");
    assert!(w.drain_facts().is_empty());

    let c1 = w.propagate_mirror_perturbation(obelisk, 400).expect("p1");
    assert_eq!(c1.affected_spirits, vec![wisp, shade]);
    let f1 = w.drain_facts();
    assert!(!f1.is_empty());

    let c2 = w.propagate_mirror_perturbation(obelisk, 550).expect("p2");
    assert_eq!(c2.ruptured_spirits, vec![wisp]);
    let f2 = w.drain_facts();
    assert!(!f2.is_empty());

    let decayed = w.step_mirror_resonance(150);
    assert_eq!(decayed.len(), 1);
    let f3 = w.drain_facts();
    assert!(!f3.is_empty());

    w.sever_entanglement(wisp, shade).expect("sever");
    let f4 = w.drain_facts();
    assert_eq!(f4.len(), 1);

    // Despawning the physical anchor automatically cleans up EntangledWith on replay too.
    w.despawn(obelisk).expect("despawn");
    let f5 = w.drain_facts();
    assert_eq!(f5.len(), 1);

    let mut all_facts = before_dup;
    all_facts.extend(f1);
    all_facts.extend(f2);
    all_facts.extend(f3);
    all_facts.extend(f4);
    all_facts.extend(f5);

    let replayed = replay(&start, &all_facts);
    assert_eq!(replayed.snapshot(), w.snapshot());
    assert!(replayed.entangled_entities(wisp).expect("wisp").is_empty());
}

#[test]
fn material_chemistry_and_marks_replay_losslessly_and_inherit_props() {
    use uo_ecsr::{MarkKind, MaterialProps, SnapshotComponent as C, StimulusKind};
    let mut w = EcsrWorld::new();
    let start = w.snapshot();
    w.set_fact_recording(true);

    let here = Point3D::new(50, 50, 0);
    let next = Point3D::new(51, 50, 0);

    // Custom material prefab with OnInstantiate Inherit MaterialProps.
    w.define_material_prefab(
        "wax_tablet",
        "wax tablet",
        0x0FF2,
        0x0033,
        2,
        MaterialProps {
            flammability: 800,
            conductivity: 10,
            brittleness: 500,
            buoyancy: 450,
            porosity: 100,
            thermal_resistance: 40,
            max_integrity: 25,
        },
    )
    .expect("define prefab");

    let tablet = w
        .spawn_ground_item("wax_tablet", Facet::Felucca, here, 1, None)
        .expect("spawn tablet");
    let chest = w
        .spawn_ground_item("iron_lockbox", Facet::Felucca, next, 1, None)
        .expect("spawn lockbox");
    let deed = w
        .spawn_item("deed", Some("parchment"), None)
        .expect("spawn deed");
    w.put_in_container(deed, chest).expect("put in lockbox");

    // Verify MaterialProps stays on prefab (shared via IsA) while instance owns MaterialState.
    let owned_tablet = w
        .snapshot()
        .entities
        .into_iter()
        .find(|e| e.serial == tablet)
        .expect("snapped")
        .components;
    assert!(
        !owned_tablet
            .iter()
            .any(|c| matches!(c, C::MaterialProps(_)))
    );
    assert!(
        owned_tablet
            .iter()
            .any(|c| matches!(c, C::MaterialState(_)))
    );

    // Apply oil, thermal, puddle, electric, and step chemistry.
    w.place_terrain_mark(Facet::Felucca, next, MarkKind::Puddle, 800, 1, 30)
        .expect("puddle");
    w.apply_stimulus(Facet::Felucca, here, 1, None, StimulusKind::Thermal, 500, 2)
        .expect("thermal");
    for tick in 3..=10 {
        let listed = w.perishables();
        let before = w.snapshot().entities;
        w.step_chemistry(tick).expect("step");
        let gone = before.iter().filter(|was| !w.contains(was.serial));
        for was in gone {
            assert!(listed.contains(&was.serial), "tick {tick}: {was:?}");
        }
    }
    assert!(!w.contains(tablet), "the tablet burned away");

    let facts = w.drain_facts();
    assert!(!facts.is_empty());

    let replayed = replay(&start, &facts);
    assert_eq!(replayed.snapshot(), w.snapshot());
    assert_eq!(replayed.perishables(), w.perishables());

    let restored = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
    assert_eq!(restored.snapshot(), w.snapshot());
}

/// A chest that burns away on a cursor has no container around it and lies on no tile (#278).
#[test]
fn what_a_chest_held_lies_at_its_holders_feet_when_it_burns_on_a_cursor() {
    let mut w = EcsrWorld::new();
    let at = Point3D::new(50, 50, 7);
    let ann = w
        .spawn_mobile("Ann", None, Facet::Malas, at, None)
        .expect("Ann");
    let chest = w
        .spawn_ground_item("oak_chest", Facet::Malas, at, 1, None)
        .expect("chest");
    let gem = w.spawn_item("gem", None, None).expect("gem");
    w.put_in_container(gem, chest).expect("in the chest");
    w.lift_item(ann, chest).expect("Ann lifts it");
    let burning = uo_ecsr::MaterialState {
        temperature: 400,
        integrity: 1,
        ignited: true,
        ..Default::default()
    };
    w.set_material_state(chest, burning).expect("on fire");
    let start = w.snapshot();
    w.set_fact_recording(true);

    w.step_chemistry(1).expect("step");
    assert!(!w.contains(chest), "it burned away");
    let lies = w.ground_item(gem).expect("the gem is on the ground");
    assert_eq!((lies.facet, lies.pos), (Facet::Malas, at));
    let replayed = replay(&start, &w.drain_facts());
    assert_same_world(&w, &replayed, "replayed");
}

#[test]
fn a_tamed_creature_follows_its_master_and_replays() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let home = Point3D { x: 30, y: 30, z: 0 };
    let ann = w
        .spawn_mobile("Ann", None, Facet::Felucca, home, None)
        .expect("player");
    let bo = w
        .spawn_mobile("Bo", None, Facet::Felucca, home, None)
        .expect("player");
    let horse = w
        .spawn_mobile("a horse", None, Facet::Felucca, home, Some(0x00C8))
        .expect("horse");
    let calm = Creature {
        home,
        range: 5,
        temper: Temper::Calm,
        damage: None,
    };
    assert!(w.tame(horse, ann).is_err(), "only a creature can be tamed");
    w.set_creature(horse, calm).expect("horse is a mobile");
    w.set_combatant(horse, Some(bo)).expect("horse fights Bo");
    w.tame(horse, ann).expect("Ann tames the horse");

    assert_eq!(w.controlled_by(horse), Some(ann));
    assert_eq!(w.pet_order(horse), Some(PetOrder::Follow(ann)));
    assert_eq!(w.combatant(horse), None, "a new pet stops fighting");
    assert_eq!(w.pets(), vec![(horse, ann)]);
    assert_eq!(w.pets_of(ann), vec![horse]);
    assert!(w.pets_of(bo).is_empty());
    assert!(w.tame(horse, bo).is_err(), "a pet keeps its master");
    assert!(
        w.set_pet_order(ann, PetOrder::Stay).is_err(),
        "Ann is no pet"
    );
    assert_eq!(w.set_pet_order(horse, PetOrder::Stay), Ok(true));
    assert_eq!(w.set_pet_order(horse, PetOrder::Stay), Ok(false));

    assert!(
        w.order_pet(bo, horse, PetOrder::Guard).is_err(),
        "a pet takes orders only from its master"
    );
    assert!(w.order_pet(ann, horse, PetOrder::Attack(ann)).is_err());
    w.order_pet(ann, horse, PetOrder::Attack(bo))
        .expect("Ann sends the horse at Bo");
    assert_eq!(w.combatant(horse), Some(bo));
    w.order_pet(ann, horse, PetOrder::Stop)
        .expect("Ann calls it off");
    assert_eq!(w.combatant(horse), None);
    assert_eq!(w.pet_order(horse), Some(PetOrder::Stop));

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
    assert_eq!(replayed.controlled_by(horse), Some(ann));
    assert_eq!(replayed.pet_order(horse), Some(PetOrder::Stop));

    let before_release = w.snapshot();
    assert!(
        w.release_pet_of(bo, horse).is_err(),
        "only Ann can let it go"
    );
    w.release_pet_of(ann, horse)
        .expect("Ann releases the horse");
    assert_eq!(w.controlled_by(horse), None);
    assert_eq!(w.pet_order(horse), None);
    assert!(w.pets().is_empty());
    let replayed = replay(&before_release, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
}

#[test]
fn a_rule_key_is_given_once_and_replays() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let at = Point3D::new(30, 30, 0);
    let goblin = w
        .spawn_mobile("a goblin", None, Facet::Felucca, at, None)
        .expect("spawn");
    let crown = w.spawn_collective("the Crown", "polity").expect("crown");
    assert_eq!(w.rule_key(goblin), None);
    let (species, polity) = (RuleKey::of("goblin"), RuleKey::of("crown"));
    w.set_rule_key(goblin, species.clone()).expect("a key");
    w.set_rule_key(crown, polity.clone()).expect("a key");
    w.set_rule_key(goblin, species.clone()).expect("the same");
    assert_eq!(
        w.set_rule_key(goblin, polity),
        Err(EcsrError::HasRuleKey(goblin)),
        "it never changes"
    );
    let snapshot = w.mobile_snapshot(goblin).expect("a mobile");
    assert_eq!(snapshot.rule_key, Some(species));
    let replayed = replay(&start, &w.drain_facts());
    assert_same_world(&w, &replayed, "keys");
    let restored = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
    assert_same_world(&w, &restored, "restored");
}

#[test]
fn a_named_horse_goes_into_a_stable_and_out_and_all_of_it_replays() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let home = Point3D { x: 30, y: 30, z: 0 };
    let mut spawn = |name: &str| {
        w.spawn_mobile(name, None, Facet::Felucca, home, None)
            .expect("spawn")
    };
    let (ann, keeper, horse) = (spawn("Ann"), spawn("Hugo"), spawn("a horse"));
    let calm = Creature {
        home,
        range: 5,
        temper: Temper::Calm,
        damage: None,
    };
    w.set_creature(horse, calm).expect("a creature");
    w.tame(horse, ann).expect("Ann tames the horse");
    w.rename_pet(ann, horse, "Biscuit").expect("Ann names it");
    w.stable_pet(ann, horse, keeper, 0, &[])
        .expect("Hugo keeps it for nothing");
    let stabled = replay(&start, &w.drain_facts());
    assert_same_world(&w, &stabled, "stabled");
    assert_eq!(stabled.stabled_by(horse), Some(keeper));

    let start = w.snapshot();
    w.claim_pet(ann, horse).expect("Ann takes it back");
    let claimed = replay(&start, &w.drain_facts());
    assert_same_world(&w, &claimed, "claimed");
    assert_eq!(claimed.stabled_by(horse), None);
}

#[test]
fn a_rider_mounts_its_horse_and_gets_off_and_both_replay() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let home = Point3D { x: 30, y: 30, z: 0 };
    let ann = w
        .spawn_mobile("Ann", None, Facet::Felucca, home, None)
        .expect("player");
    let horse = w
        .spawn_mobile("a horse", None, Facet::Felucca, home, Some(0x00C8))
        .expect("horse");
    let dog = w
        .spawn_mobile("a dog", None, Facet::Felucca, home, Some(0x00D9))
        .expect("dog");
    let calm = Creature {
        home,
        range: 5,
        temper: Temper::Calm,
        damage: None,
    };
    for pet in [horse, dog] {
        w.set_creature(pet, calm).expect("a creature");
    }
    assert!(w.mount(ann, horse).is_err(), "only her own pet");
    w.tame(horse, ann).expect("Ann tames the horse");
    w.tame(dog, ann).expect("Ann tames the dog");
    assert!(w.mount(ann, dog).is_err(), "a dog cannot be ridden");

    let item = w.mount(ann, horse).expect("Ann mounts");
    assert_eq!(w.ridden_by(horse), Some(ann));
    assert_eq!(w.mount_of(ann), Some(horse));
    assert_eq!(w.item_graphic(item), Ok(0x3E9F));
    assert!(
        w.equipped_items(ann)
            .expect("Ann")
            .contains(&(item, Layer::Mount))
    );
    assert!(
        !w.mobiles_in_range(Facet::Felucca, home, 2).contains(&horse),
        "a ridden mount leaves the grid"
    );
    assert!(w.mount(ann, horse).is_err(), "one ride at a time");
    assert!(
        w.set_combatant(dog, Some(horse)).is_err(),
        "a ridden mount is never attacked"
    );
    assert!(w.release_pet(horse).is_err(), "a ridden pet is not let go");

    let there = Point3D { x: 33, y: 31, z: 0 };
    w.set_mobile_position(ann, Facet::Felucca, there)
        .expect("Ann rides away");
    assert_eq!(w.dismount(ann), Ok(horse));
    assert_eq!(w.ridden_by(horse), None);
    assert!(!w.contains(item), "the mount item is gone");
    assert_eq!(w.mobile_snapshot(horse).expect("horse").pos, there);
    assert!(
        w.mobiles_in_range(Facet::Felucca, there, 0)
            .contains(&horse)
    );
    assert!(w.dismount(ann).is_err(), "nothing left to get off");

    // A rider who dies falls off first, so the mount is not left in the corpse.
    w.mount(ann, horse).expect("Ann mounts again");
    let corpse = w.kill(ann).expect("Ann dies");
    assert_eq!(w.ridden_by(horse), None);
    assert!(
        w.items_in_container(corpse)
            .expect("corpse")
            .iter()
            .all(|&inside| w.item_graphic(inside) != Ok(0x3E9F))
    );

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
    assert_eq!(replayed.ridden_by(horse), None);
}

#[test]
fn a_guest_leaves_with_all_it_wears_and_its_mount_stays_behind() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let home = Point3D { x: 40, y: 40, z: 0 };
    let guest = w
        .spawn_mobile("Guest", Some("Human"), Facet::Felucca, home, None)
        .expect("guest");
    let pack = w
        .spawn_worn(guest, "Backpack", Layer::Backpack, 0x0E75, 0)
        .expect("backpack");
    let bag = w.spawn_item("Bag", None, None).expect("bag");
    w.put_in_container(bag, pack).expect("in the pack");
    let ring = w.spawn_item("Ring", None, None).expect("ring");
    w.put_in_container(ring, bag).expect("in the bag");
    let horse = w
        .spawn_mobile("a horse", None, Facet::Felucca, home, Some(0x00C8))
        .expect("horse");
    w.set_creature(
        horse,
        Creature {
            home,
            range: 5,
            temper: Temper::Calm,
            damage: None,
        },
    )
    .expect("a creature");
    w.tame(horse, guest).expect("tamed");
    let mount_item = w.mount(guest, horse).expect("mounted");
    let there = Point3D { x: 42, y: 41, z: 0 };
    w.set_mobile_position(guest, Facet::Felucca, there)
        .expect("rides away");

    w.leave_world(guest).expect("leaves");
    for gone in [guest, pack, bag, ring, mount_item] {
        assert!(!w.contains(gone), "{gone} went with the guest");
    }
    assert_eq!(w.ridden_by(horse), None, "the horse is left unridden");
    assert!(
        w.mobiles_in_range(Facet::Felucca, there, 0)
            .contains(&horse),
        "where the guest left it"
    );
    assert!(w.leave_world(guest).is_err(), "gone already");

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
}

#[test]
fn body_scale_narrow_passage_and_physical_verbs_replay_identically() {
    use uo_ecsr::EcsrError;
    use uo_types::{BODY_SCALE_DEFAULT, BODY_SCALE_MAX, BODY_SCALE_MIN};

    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let origin = Point3D::new(100, 100, 0);

    let giant = w
        .spawn_mobile("Giant", Some("Human"), Facet::Felucca, origin, None)
        .expect("giant");
    let goblin = w
        .spawn_mobile("Goblin", Some("Human"), Facet::Felucca, origin, None)
        .expect("goblin");
    let flask = w
        .spawn_ground_item("oil_flask", Facet::Felucca, origin, 1, None)
        .expect("oil flask");
    let chest = w
        .spawn_ground_item("oak_chest", Facet::Felucca, origin, 1, None)
        .expect("oak chest");

    // BodyScale defaults and clamping (50..=250).
    assert_eq!(w.body_scale(giant).pct(), BODY_SCALE_DEFAULT);
    assert_eq!(
        w.set_body_scale(giant, 300).expect("clamp high").pct(),
        BODY_SCALE_MAX
    );
    assert_eq!(
        w.set_body_scale(goblin, 20).expect("clamp low").pct(),
        BODY_SCALE_MIN
    );
    assert_eq!(w.set_body_scale(giant, 180).expect("giant").pct(), 180);
    assert_eq!(w.set_body_scale(goblin, 70).expect("goblin").pct(), 70);
    w.set_stats(
        giant,
        Stats {
            str_val: 100,
            dex_val: 50,
            int_val: 25,
        },
    )
    .expect("giant stats");

    // NarrowPassage is a non-wire entity that blocks only giants (>135).
    let passage_rect = NarrowPassage::rect(102, 100, 103, 100);
    let passage = w
        .mark_narrow_passage(Facet::Felucca, passage_rect)
        .expect("mark narrow passage");
    assert!(w.is_narrow_passage(Facet::Felucca, Point3D::new(102, 100, 0)));
    assert!(
        !w.items_in_range(Facet::Felucca, origin, 5)
            .contains(&passage)
    );
    w.set_mobile_position(giant, Facet::Felucca, Point3D::new(101, 100, 0))
        .expect("stage giant");
    w.move_mobile(giant, Direction::East, false)
        .expect("face east");
    assert!(matches!(
        w.move_mobile(giant, Direction::East, false),
        Err(EcsrError::NarrowPassageBlocked(s)) if s == giant
    ));
    w.set_mobile_position(giant, Facet::Felucca, origin)
        .expect("return giant");

    // Throw brittle oil_flask (shatters via Kinetic stimulus) and sturdy oak_chest.
    let flask_dest = Point3D::new(101, 102, 0);
    let item_throw = w
        .throw_target(giant, flask, flask_dest, 10)
        .expect("throw item");
    assert!(!item_throw.is_mobile);
    assert_eq!(item_throw.to, flask_dest);
    assert!(item_throw.stimulus.entities_affected >= 1);
    assert!(!w.contains(flask), "brittle oil_flask shatters on impact");
    let chest_dest = Point3D::new(100, 102, 0);
    w.throw_target(giant, chest, chest_dest, 10)
        .expect("throw chest");
    assert!(w.contains(chest), "oak_chest survives impact");

    let goblin_dest = Point3D::new(101, 100, 0);
    let mob_throw = w
        .throw_target(giant, goblin, goblin_dest, 11)
        .expect("throw mobile");
    assert!(mob_throw.is_mobile);
    assert_eq!(mob_throw.to, goblin_dest);

    // Shove mobile one tile south, and with an explicit resolved Z dest; reject giant into passage.
    let shove_south = w
        .shove_target(giant, goblin, Direction::South)
        .expect("shove south");
    assert_eq!(shove_south.to, Point3D::new(101, 101, 0));
    let shove_z = w
        .shove_target_to(
            giant,
            goblin,
            Direction::North,
            Some(Point3D::new(101, 100, 5)),
        )
        .expect("shove with resolved Z");
    assert_eq!(shove_z.to, Point3D::new(101, 100, 5));

    // Scrutinize is read-only (emits no facts) and reports identical traits after replay.
    let facts_before_scrutinize = w.drain_facts();
    assert!(!facts_before_scrutinize.is_empty());
    let mob_report = w
        .scrutinize_target(giant, goblin)
        .expect("scrutinize goblin");
    let item_report = w.scrutinize_target(giant, chest).expect("scrutinize chest");
    assert!(w.drain_facts().is_empty(), "scrutinize must not emit facts");
    assert_eq!(mob_report.body_scale, Some(70));
    assert!(item_report.material_summary.is_some());

    // Replay checkpoint WITH narrow passage active matches live snapshot and every query.
    let mid_replay = replay(&start, &facts_before_scrutinize);
    assert_same_world(&w, &mid_replay, "scale/passage/verbs before removal");
    assert_same_world(
        &w,
        &EcsrWorld::from_snapshot(&w.snapshot()).expect("restore"),
        "restored scale/passage/verbs",
    );
    assert_eq!(mid_replay.body_scale(giant).pct(), 180);
    assert_eq!(mid_replay.body_scale(goblin).pct(), 70);
    assert_eq!(mid_replay.narrow_passages(), w.narrow_passages());
    assert_eq!(
        mid_replay
            .scrutinize_target(giant, goblin)
            .expect("replayed scrutinize goblin"),
        mob_report
    );
    assert_eq!(
        mid_replay
            .scrutinize_target(giant, chest)
            .expect("replayed scrutinize chest"),
        item_report
    );

    // A leap moves the leaper and tires it, never a giant into a narrow passage; a taunted
    // creature turns on its taunter.
    let before_leap = w.snapshot();
    let goblin_at = w.mobile_snapshot(goblin).expect("goblin").pos;
    let landing = Point3D::new(goblin_at.x, goblin_at.y + 3, goblin_at.z);
    let rested = w.vitals_of(goblin).expect("vitals").stam;
    w.leap(goblin, landing).expect("leap");
    assert_eq!(w.mobile_snapshot(goblin).expect("goblin").pos, landing);
    let tired = w.vitals_of(goblin).expect("vitals").stam;
    assert_eq!(tired, rested - 3 * uo_ecsr::LEAP_STAMINA);
    assert!(
        w.leap(goblin, landing).is_err(),
        "no leap onto its own tile"
    );
    let giant_at = w.mobile_snapshot(giant).expect("giant").pos;
    let past = Point3D::new(giant_at.x + 3, giant_at.y, giant_at.z);
    assert!(giant_at.way_to(past).contains(&(102, 100)), "the passage");
    let over = w.leap(giant, past);
    assert_eq!(
        over,
        Err(uo_ecsr::EcsrError::NarrowPassageBlocked(giant)),
        "nor over a passage it does not fit"
    );
    let wolf = w
        .spawn_mobile("a wolf", Some("Human"), Facet::Felucca, landing, None)
        .expect("wolf");
    let calm = Creature {
        home: landing,
        range: 0,
        temper: Temper::Calm,
        damage: None,
    };
    w.set_creature(wolf, calm).expect("creature");
    w.taunt(goblin, wolf).expect("taunt");
    assert_eq!(w.combatant(wolf), Some(goblin));
    assert!(w.taunt(goblin, wolf).is_err(), "it is on him already");
    // The giant takes hold of the wolf, and lets it go again.
    let beside = w.mobile_snapshot(wolf).expect("wolf").pos;
    w.set_mobile_position(giant, Facet::Felucca, beside)
        .expect("beside the wolf");
    w.grapple(giant, wolf).expect("grapple");
    assert_eq!(w.holds(), [(wolf, giant)]);
    let held = replay(&before_leap, &w.drain_facts());
    assert_same_world(&w, &held, "after a leap, a taunt and a grapple");
    let before_let_go = w.snapshot();
    w.let_go(giant).expect("let go");
    let freed = replay(&before_let_go, &w.drain_facts());
    assert_same_world(&w, &freed, "after a hold ended");

    // Removing the NarrowPassage replays identically and unblocks movement into that tile.
    let before_remove = w.snapshot();
    w.remove_narrow_passage(passage).expect("remove passage");
    assert!(!w.is_narrow_passage(Facet::Felucca, Point3D::new(102, 100, 0)));
    let after_remove = replay(&before_remove, &w.drain_facts());
    assert_same_world(&w, &after_remove, "after narrow passage removal");
    assert!(after_remove.narrow_passages().is_empty());
}

/// A rift opened with magic stones, closed, its way out, and the next rift, which takes that way
/// out down (RFC-0033 §1, RFC-0043 §6): the walk above rarely gets an explorer that far.
#[test]
fn rifts_open_close_and_leave_a_way_out_in_a_replay() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let (plaza, below) = (Facet::Felucca, Facet::Trammel);
    let at = |x| Point3D::new(x, 100, 0);
    let ann = w.spawn_character(7, 0, "Ann", plaza, at(100)).expect("ann");
    w.enlist_explorer(ann).expect("enlist");
    let pack = w
        .spawn_worn(ann, "Backpack", Layer::Backpack, 0x0E75, 0)
        .expect("pack");
    w.define_magic_stone("MagicStone_9", ("a magic stone", 0x0F10, 0, 0), 9)
        .expect("stones");
    let stones = w
        .spawn_item_in("MagicStone_9", pack, Point3D::new(60, 80, 0), 5, None)
        .expect("a pile");
    let cycle = uo_ecsr::LabyrinthStart {
        cycle_id: 1,
        plaza,
        blue_at: at(101),
        red_at: at(102),
        floor1_seed: 7,
    };
    w.start_labyrinth_cycle(cycle, 10).expect("cycle");
    let blue = w
        .portal_gates()
        .into_iter()
        .find_map(|(gate, portal)| portal.open.then_some(gate))
        .expect("the blue portal");
    w.enter_portal(ann, blue, at(200), 11).expect("go down");
    let mut facts = w.drain_facts();

    let two = [uo_ecsr::UnitsTaken {
        pile: stones,
        amount: 2,
    }];
    let mut checked = |w: &mut EcsrWorld, what: &str| {
        let new = w.drain_facts();
        assert!(!new.is_empty(), "{what} emitted no fact (invariant 3)");
        facts.extend(new);
        assert_same_world(w, &replay(&start, &facts), what);
        assert_same_world(
            w,
            &EcsrWorld::from_snapshot(&w.snapshot()).expect("restore"),
            what,
        );
    };
    let rift = w.open_rift(ann, at(201), 2, &two, 12).expect("a rift");
    checked(&mut w, "a rift opened");
    assert_eq!(w.item_stack(stones).map(|pile| pile.amount), Ok(3));
    w.close_rift(rift).expect("close");
    checked(&mut w, "the rift closed");
    let exit = w
        .open_rift_exit(below, at(300), at(201), 13)
        .expect("a way out");
    checked(&mut w, "its way out opened");
    w.open_rift(ann, at(202), 2, &two, 14).expect("the next");
    checked(&mut w, "the next rift opened");
    assert!(!w.contains(exit), "and the way out went");
}

/// Checks that the latest mutation emitted at least one fact and that both replaying from `start`
/// and restoring from the current snapshot match `w`.
fn check_step(
    w: &mut EcsrWorld,
    start: &uo_ecsr::WorldSnapshot,
    facts: &mut Vec<Fact>,
    what: &str,
) {
    let new = w.drain_facts();
    assert!(!new.is_empty(), "{what} emitted no fact (invariant 3)");
    facts.extend(new);
    assert_same_world(w, &replay(start, facts), what);
    assert_same_world(
        w,
        &EcsrWorld::from_snapshot(&w.snapshot()).expect("restore"),
        what,
    );
}

#[test]
fn structure_atmosphere_replays() {
    let mut w = EcsrWorld::new();
    let building = w
        .raise_structure(Facet::Felucca, Point3D::new(100, 100, 0), 0, &cottage())
        .expect("building");
    let cell = w.structure(building).expect("structure").cells[0].serial;
    let start = w.snapshot();
    w.set_fact_recording(true);
    let mut facts = Vec::new();

    w.inject_cell_atmosphere(cell, 100, 10_000)
        .expect("inject atmosphere");
    check_step(&mut w, &start, &mut facts, "inject_cell_atmosphere");

    w.step_structure_atmosphere().expect("step atmosphere");
    check_step(&mut w, &start, &mut facts, "step_structure_atmosphere");
}

#[test]
fn mobiles_vitals_notoriety_and_equip_replay() {
    use uo_ecsr::Vitals;
    use uo_types::Notoriety;

    let mut w = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let ann = w
        .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
        .expect("ann");
    let sword = w.spawn_item("Sword", None, Some(0x0F5E)).expect("sword");
    let start = w.snapshot();
    w.set_fact_recording(true);
    let mut facts = Vec::new();

    w.set_notoriety(ann, Notoriety::Criminal)
        .expect("set notoriety");
    check_step(&mut w, &start, &mut facts, "set_notoriety");

    let max_vitals = Vitals {
        hits: 100,
        hits_max: 100,
        stam: 80,
        stam_max: 80,
        mana: 50,
        mana_max: 50,
    };
    w.set_vitals(ann, max_vitals).expect("set vitals");
    check_step(&mut w, &start, &mut facts, "set_vitals");

    w.apply_atmosphere_hazard_damage(ann, 10)
        .expect("atmosphere hazard");
    check_step(&mut w, &start, &mut facts, "apply_atmosphere_hazard_damage");

    w.tire(ann, 25).expect("tire");
    check_step(&mut w, &start, &mut facts, "tire");

    w.regenerate(ann, 0, 10, 0).expect("regenerate");
    check_step(&mut w, &start, &mut facts, "regenerate");

    w.equip_item_as(ann, sword, ann, Layer::OneHanded)
        .expect("equip as");
    check_step(&mut w, &start, &mut facts, "equip_item_as");
}

#[test]
fn partial_lift_and_stack_drop_replay() {
    let mut w = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let ann = w
        .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
        .expect("ann");
    w.define_item_type("Gold", &[SnapshotComponent::Body(Body(0x0EED))])
        .expect("define gold");
    let stack = w
        .spawn_ground_item("Gold", Facet::Felucca, at, 10, None)
        .expect("gold stack");
    let other = w
        .spawn_ground_item("Gold", Facet::Felucca, Point3D::new(101, 100, 0), 5, None)
        .expect("other stack");
    let start = w.snapshot();
    w.set_fact_recording(true);
    let mut facts = Vec::new();

    let (_origin, rest) = w.lift_part(ann, stack, Some(4)).expect("lift part");
    assert!(rest.is_some());
    check_step(&mut w, &start, &mut facts, "lift_part");

    w.drop_item_on_stack(ann, stack, other)
        .expect("drop on stack");
    check_step(&mut w, &start, &mut facts, "drop_item_on_stack");
}

/// What a player left on the ground, by every way its time is carried on, and its end.
#[test]
fn litter_replays() {
    let mut w = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let ann = w
        .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
        .expect("ann");
    let pile = w
        .spawn_ground_item("IronLongsword", Facet::Felucca, at, 5, None)
        .expect("a pile");
    let start = w.snapshot();
    w.set_fact_recording(true);
    let mut facts = Vec::new();

    w.leave_as_litter(pile, 10).expect("left");
    check_step(&mut w, &start, &mut facts, "leave_as_litter");
    let (_, rest) = w.lift_part(ann, pile, Some(2)).expect("lifted");
    let rest = rest.expect("three stay");
    check_step(&mut w, &start, &mut facts, "lift_part of litter");
    w.rollback_held_item(ann).expect("back");
    check_step(&mut w, &start, &mut facts, "rollback_held_item of litter");
    assert_eq!(replay(&start, &facts).litter_due(10, 9), [pile, rest]);
    w.decay_litter(pile, 10).expect("its time is up");
    check_step(&mut w, &start, &mut facts, "decay_litter");
    assert_eq!(replay(&start, &facts).litter_due(10, 9), [rest]);
}

#[test]
fn economy_gather_craft_trade_and_vendor_replay() {
    use uo_ecsr::{ItemMade, NewStack, TradeSide, UnitsTaken};

    let mut w = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let ann = w
        .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
        .expect("ann");
    let bob = w
        .spawn_mobile("Bob", Some("Human"), Facet::Felucca, at, None)
        .expect("bob");
    let vendor = w
        .spawn_mobile("Vendor", Some("Human"), Facet::Felucca, at, None)
        .expect("vendor");
    let ann_pack = w
        .spawn_worn(ann, "Ann's Pack", Layer::Backpack, 0x0E75, 0)
        .expect("ann pack");
    let bob_pack = w
        .spawn_worn(bob, "Bob's Pack", Layer::Backpack, 0x0E75, 0)
        .expect("bob pack");
    w.define_item_type("Logs", &[SnapshotComponent::Body(Body(0x1BDD))])
        .expect("logs");
    w.define_item_type("Plank", &[SnapshotComponent::Body(Body(0x1BD7))])
        .expect("plank");
    w.define_item_type("Coin", &[SnapshotComponent::Body(Body(0x0EED))])
        .expect("coin");
    let bob_coins = w
        .spawn_item_in("Coin", bob_pack, Point3D::new(60, 80, 0), 20, None)
        .expect("bob coins");
    let start = w.snapshot();
    w.set_fact_recording(true);
    let mut facts = Vec::new();

    let logs = w
        .gather(ann, "Logs", 6, ann_pack, None, Point3D::new(50, 50, 0))
        .expect("gather");
    check_step(&mut w, &start, &mut facts, "gather");

    let made = ItemMade {
        item_type: "Plank".to_string(),
        amount: 2,
        into: ann_pack,
        joins: None,
        at: Point3D::new(70, 80, 0),
    };
    let planks = w
        .craft(
            ann,
            &[UnitsTaken {
                pile: logs,
                amount: 2,
            }],
            Some(&made),
        )
        .expect("craft")
        .expect("crafted planks");
    check_step(&mut w, &start, &mut facts, "craft");

    w.trade(
        &TradeSide {
            mobile: ann,
            pack: ann_pack,
            gives: vec![planks],
        },
        &TradeSide {
            mobile: bob,
            pack: bob_pack,
            gives: vec![bob_coins],
        },
    )
    .expect("trade");
    check_step(&mut w, &start, &mut facts, "trade");

    w.vendor_exchange(
        ann,
        vendor,
        &[UnitsTaken {
            pile: bob_coins,
            amount: 5,
        }],
        ann_pack,
        &[NewStack {
            item_type: "Plank".to_string(),
            amount: 1,
            at: Point3D::new(80, 80, 0),
        }],
    )
    .expect("vendor exchange");
    check_step(&mut w, &start, &mut facts, "vendor_exchange");
}

#[test]
fn social_minds_mirror_and_documents_replay() {
    use uo_ecsr::{Mind, MirrorPhase, MirrorSpirit};

    let mut w = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let ann = w
        .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
        .expect("ann");
    let bob = w
        .spawn_mobile("Bob", Some("Human"), Facet::Felucca, at, None)
        .expect("bob");
    let guild = w
        .spawn_collective("Merchants", "guild")
        .expect("collective");
    let doc = w
        .issue_document(
            ann,
            None,
            "Bond",
            ClaimRecord {
                subject: bob,
                beneficiary: ann,
                obligation_amount: 10,
                claim_label: "Debt IOU: 10".to_string(),
                revoked: false,
            },
            DocumentPlacement::Ground {
                facet: Facet::Felucca,
                pos: at,
            },
        )
        .expect("issue doc");
    let start = w.snapshot();
    w.set_fact_recording(true);
    let mut facts = Vec::new();

    w.join_collective(ann, guild, CollectiveRole::Member)
        .expect("join collective");
    check_step(&mut w, &start, &mut facts, "join_collective");

    w.set_knows(ann, bob).expect("set knows");
    check_step(&mut w, &start, &mut facts, "set_knows");

    w.set_opinion(ann, bob, 42).expect("set opinion");
    check_step(&mut w, &start, &mut facts, "set_opinion");

    w.set_owes(ann, bob, 15).expect("set owes");
    check_step(&mut w, &start, &mut facts, "set_owes");

    w.set_trades_with(ann, bob).expect("set trades with");
    check_step(&mut w, &start, &mut facts, "set_trades_with");

    let said = Said {
        kind: TaleKind::Assault,
        about: ann,
        against: bob,
    };
    for (teller, hearer, stance) in [(bob, ann, Stance::Swears), (ann, bob, Stance::Denies)] {
        w.tell(teller, &[hearer], said, stance, 9).expect("tell");
        check_step(&mut w, &start, &mut facts, "tell");
    }

    w.set_mind(
        ann,
        Mind {
            tier: MindTier::Notable,
            plan_due_tick: 100,
            last_wake_tick: 5,
            budget_remaining: 3,
            renown: 20,
        },
    )
    .expect("set mind");
    check_step(&mut w, &start, &mut facts, "set_mind");

    w.set_mirror_spirit(
        bob,
        MirrorSpirit {
            resonance: 300,
            phase: MirrorPhase::Resonant,
            material_facet: Facet::Felucca,
            mirror_facet: Facet::Malas,
            phase_hue: 0x0480,
            anchor_strength: 500,
        },
    )
    .expect("set mirror spirit");
    check_step(&mut w, &start, &mut facts, "set_mirror_spirit");

    w.destroy_document(ann, doc).expect("destroy document");
    check_step(&mut w, &start, &mut facts, "destroy_document");
}

#[test]
fn material_props_and_scrub_marks_replay() {
    use uo_ecsr::{MarkKind, MaterialProps};

    let mut w = EcsrWorld::new();
    let here = Point3D::new(50, 50, 0);
    let item = w.spawn_item("Ingot", None, Some(0x1BF2)).expect("item");
    w.place_terrain_mark(Facet::Felucca, here, MarkKind::Scorch, 700, 1, 50)
        .expect("scorch mark");
    let start = w.snapshot();
    w.set_fact_recording(true);
    let mut facts = Vec::new();

    w.set_material_props(
        item,
        MaterialProps {
            flammability: 0,
            conductivity: 850,
            brittleness: 200,
            buoyancy: 60,
            porosity: 20,
            thermal_resistance: 780,
            max_integrity: 350,
        },
    )
    .expect("set material props");
    check_step(&mut w, &start, &mut facts, "set_material_props");

    let scrubbed = w
        .scrub_terrain_marks(Facet::Felucca, here, Some(MarkKind::Scorch))
        .expect("scrub marks");
    assert_eq!(scrubbed, 1);
    check_step(&mut w, &start, &mut facts, "scrub_terrain_marks");
}

#[test]
fn taxes_repairs_fragment_and_essence_removal_replay() {
    use uo_ecsr::{
        EssenceColor, EssenceProps, FragmentStone, MaterialProps, MaterialState, UnitsTaken,
        repair_fee, temple_fee,
    };

    const STEEL: MaterialProps = MaterialProps {
        flammability: 0,
        conductivity: 850,
        brittleness: 200,
        buoyancy: 60,
        porosity: 20,
        thermal_resistance: 780,
        max_integrity: 350,
    };

    let mut w = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let ann = w
        .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
        .expect("ann");
    w.enlist_explorer(ann).expect("enlist");
    let pack = w
        .spawn_worn(ann, "Pack", Layer::Backpack, 0x0E75, 0)
        .expect("pack");
    let crown = w
        .spawn_collective("the Crown of Rafdonia", "polity")
        .expect("crown");
    w.define_magic_stone("MagicStone_9", ("a magic stone", 0x0F10, 0, 0), 9)
        .expect("stones");
    let stones = w
        .spawn_item_in("MagicStone_9", pack, Point3D::new(60, 80, 0), 400, None)
        .expect("stone pile");
    let sword = w.spawn_item("Sword", None, Some(0x0F5E)).expect("sword");
    w.put_in_container(sword, pack).expect("pack sword");
    w.set_material_props(sword, STEEL).expect("steel props");
    w.set_material_state(
        sword,
        MaterialState {
            integrity: 249,
            ..MaterialState::for_props(&STEEL)
        },
    )
    .expect("worn steel state");
    let fragment = w
        .spawn_item("Fragment", None, Some(0x1F19))
        .expect("fragment");
    w.put_in_container(fragment, pack).expect("pack fragment");
    w.set_fragment_stone(
        fragment,
        FragmentStone {
            charges: 3,
            lookback_ticks: 6000,
        },
    )
    .expect("set fragment");
    w.define_essence(
        "Essence_Goblin",
        EssenceProps {
            grade: 9,
            color: EssenceColor::Green,
            is_guardian: false,
            passive_id: 1,
            active_ids: [1, 0, 0, 0],
            soul_cost: 2,
        },
        0x1F19,
        0x0044,
    )
    .expect("define essence");
    let essence = w
        .spawn_essence_drop("Essence_Goblin", Facet::Felucca, at, 6000)
        .expect("essence drop");
    w.absorb_essence(ann, essence, 10).expect("absorb");

    let start = w.snapshot();
    w.set_fact_recording(true);
    let mut facts = Vec::new();

    w.assess_annual_tax(crown, ann, 250).expect("assess tax");
    check_step(&mut w, &start, &mut facts, "assess_annual_tax");

    w.pay_tax(
        ann,
        crown,
        100,
        &[UnitsTaken {
            pile: stones,
            amount: 100,
        }],
    )
    .expect("pay tax");
    check_step(&mut w, &start, &mut facts, "pay_tax");

    let r_fee = repair_fee(350 - 249);
    w.repair_gear(
        ann,
        sword,
        r_fee,
        &[UnitsTaken {
            pile: stones,
            amount: u16::try_from(r_fee).expect("fee fits u16"),
        }],
    )
    .expect("repair gear");
    check_step(&mut w, &start, &mut facts, "repair_gear");

    w.inspect_fragment_stone(ann, fragment, 10, 50)
        .expect("inspect fragment stone");
    check_step(&mut w, &start, &mut facts, "inspect_fragment_stone");

    let t_fee = temple_fee(0);
    w.pay_to_remove_essence(
        ann,
        essence,
        t_fee,
        &[UnitsTaken {
            pile: stones,
            amount: u16::try_from(t_fee).expect("fee fits u16"),
        }],
    )
    .expect("pay to remove essence");
    check_step(&mut w, &start, &mut facts, "pay_to_remove_essence");
}

/// Mutators this file does not call. Only those that take notes of what happened (marks to show or
/// to remove, items fallen at the feet) belong here, because they change no world state; every new
/// mutator joins the walk or gets a test of its own (issue #320).
const NOT_REPLAYED_YET: [&str; 3] = ["take_fallen_at_feet", "take_gone_marks", "take_new_marks"];

/// The public methods of `EcsrWorld` that take it by `&mut`, read from the crate's source.
fn mutators() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut paths = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(path) = paths.pop() {
        if path.is_dir() {
            let entries = std::fs::read_dir(&path).expect("a source directory");
            paths.extend(entries.map(|entry| entry.expect("an entry").path()));
            continue;
        }
        let source = std::fs::read_to_string(&path).expect("a source file");
        let blocks = source.split("\nimpl ").skip(1);
        for block in blocks.filter(|block| block.starts_with("EcsrWorld {")) {
            for method in block.split("\n    pub fn ").skip(1) {
                if let Some((name, arguments)) = method.split_once('(')
                    && arguments.trim_start().starts_with("&mut self")
                {
                    names.insert(name.to_string());
                }
            }
        }
    }
    names
}

#[test]
fn every_mutator_is_replayed_here() {
    let here = include_str!("fact_replay.rs");
    let all = mutators();
    assert!(all.contains("open_rift"), "the source was not read");
    let missing: BTreeSet<&str> = all
        .iter()
        .map(String::as_str)
        .filter(|name| !here.contains(&format!(".{name}(")))
        .collect();
    assert_eq!(
        missing,
        BTreeSet::from(NOT_REPLAYED_YET),
        "left: mutators with no replay here; right: NOT_REPLAYED_YET"
    );
}
