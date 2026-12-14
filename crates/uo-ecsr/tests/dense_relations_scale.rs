//! RFC-0018 Phase 0 Scale & Assemblage Experiment:
//! 1,100 mobiles/players + 25 nested collectives + 3 crises with 30 seeded dense social
//! relations each (~33,000+ `DontFragment` pairs).
//!
//! Verifies bounded Flecs archetype table count (`< 600` vs 32k+ fragmenting), query speed,
//! deterministic collective aggregate recomputation, `WorldSnapshot` round-trip, and `Fact`
//! replay parity.
#![allow(clippy::expect_used)]

use std::collections::BTreeSet;
use std::time::Instant;

use uo_ecsr::{CollectiveRole, CrisisStage, EcsrWorld, RelationKind, SocialRelation};
use uo_types::{Facet, Point3D, Serial};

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
}

#[test]
fn rfc0018_phase0_dense_social_relations_scale_experiment() {
    let mut world = EcsrWorld::new();
    let mut rng = Lcg(0x0018_2026);

    // 1. Spawn 100 players + 1,000 mobiles + 25 nested collectives + 3 crises.
    let mut actors: Vec<Serial> = Vec::with_capacity(1100);
    for idx in 0..100u8 {
        let pos = Point3D::new(1400 + u16::from(idx), 1600 + u16::from(idx % 20), 0);
        let player = world
            .spawn_character(
                u64::from(idx) + 1,
                0,
                format!("Player_{idx}"),
                Facet::Felucca,
                pos,
            )
            .expect("spawn player");
        world.set_character_online(player, true).expect("login");
        actors.push(player);
    }
    for idx in 0..1000u16 {
        let pos = Point3D::new(1000 + (idx % 500), 1000 + (idx / 500) * 50, 0);
        let mob = world
            .spawn_mobile(
                format!("Mob_{idx}"),
                Some("Human"),
                Facet::Felucca,
                pos,
                None,
            )
            .expect("spawn mobile");
        actors.push(mob);
    }

    let mut collectives: Vec<Serial> = Vec::with_capacity(25);
    for idx in 0..25 {
        let kind = match idx % 4 {
            0 => "guild",
            1 => "village",
            2 => "market",
            _ => "polity",
        };
        let c = world
            .spawn_collective(format!("Collective_{idx}"), kind)
            .expect("spawn collective");
        collectives.push(c);
    }
    // Nest collectives: guilds/villages/markets belong to top-level polities (`idx % 4 == 3`).
    for idx in 0..24 {
        if idx % 4 != 3 {
            let parent = collectives[(idx / 4) * 4 + 3];
            let role = if idx % 4 == 0 {
                CollectiveRole::Agent
            } else {
                CollectiveRole::Member
            };
            world
                .join_collective(collectives[idx], parent, role)
                .expect("nest collective");
        }
    }

    let mut crises: Vec<Serial> = Vec::with_capacity(3);
    for (idx, stage) in [
        CrisisStage::Seed,
        CrisisStage::Escalation,
        CrisisStage::Peak,
    ]
    .into_iter()
    .enumerate()
    {
        let crisis = world
            .spawn_crisis(
                format!("Crisis_{idx}"),
                Some(Facet::Felucca),
                Point3D::new(1500 + u16::try_from(idx).unwrap_or(0) * 40, 1620, 0),
                32,
                250 + u16::try_from(idx).unwrap_or(0) * 300,
                stage,
            )
            .expect("spawn crisis");
        crises.push(crisis);
    }

    let tables_before = world.flecs_table_count();
    let baseline_snapshot = world.snapshot();
    world.set_fact_recording(true);

    // 2. Insert 30 deterministic seeded social relations per actor (~33,000+ dense pairs).
    let insert_start = Instant::now();
    let mut inserted_pairs: usize = 0;
    for (actor_idx, &actor) in actors.iter().enumerate() {
        // Assign primary collective membership.
        let primary_collective = collectives[actor_idx % collectives.len()];
        let role = match actor_idx % 10 {
            0 => CollectiveRole::Founder,
            1..=2 => CollectiveRole::Officer,
            3 => CollectiveRole::Agent,
            _ => CollectiveRole::Member,
        };
        world
            .join_collective(actor, primary_collective, role)
            .expect("join collective");
        inserted_pairs += 1;

        // 29 additional distinct targets across actors (`Knows` + `Opinion` / `Owes` /
        // `TradesWith`).
        let mut seen_targets = BTreeSet::new();
        seen_targets.insert(actor);
        let mut offset = 1usize;
        while seen_targets.len() < 30 {
            let step_idx = (actor_idx + offset + rng.below(actors.len() - 1)) % actors.len();
            offset += 1;
            let target = actors[step_idx];
            if !seen_targets.insert(target) {
                continue;
            }
            let added_targets = seen_targets.len() - 2;
            world.set_knows(actor, target).expect("knows");
            inserted_pairs += 1;
            let score =
                i16::try_from((actor_idx * 37 + added_targets * 91) % 2001).unwrap_or(0) - 1000;
            world.set_opinion(actor, target, score).expect("opinion");
            inserted_pairs += 1;
            if added_targets % 5 == 0 {
                let debt = u32::try_from(10 + (actor_idx + added_targets) * 5).unwrap_or(10);
                world.set_owes(actor, target, debt).expect("owes");
                inserted_pairs += 1;
            }
            if added_targets % 7 == 0 {
                world.set_trades_with(actor, target).expect("trades");
                inserted_pairs += 1;
            }
        }
    }
    // Link crisis agents and collective debts.
    for (idx, &crisis) in crises.iter().enumerate() {
        let agent_collective = collectives[idx];
        world
            .join_collective(agent_collective, crisis, CollectiveRole::Agent)
            .expect("crisis agent");
        world
            .set_owes(
                agent_collective,
                collectives[(idx + 5) % collectives.len()],
                500,
            )
            .expect("collective debt");
        inserted_pairs += 2;
    }
    let insert_ms = insert_start.elapsed().as_secs_f64() * 1000.0;
    let tables_after = world.flecs_table_count();

    assert!(
        tables_after < 600,
        "Flecs archetype table count exploded: before={tables_before}, after={tables_after}"
    );
    assert!(
        inserted_pairs >= 33_000,
        "expected >= 33,000 social relation pairs, got {inserted_pairs}"
    );

    // 3. Run 200 "who knows X" and 200 "whom does X know" queries.
    let who_start = Instant::now();
    let mut total_incoming = 0usize;
    for i in 0..200 {
        let target = actors[(i * 5) % actors.len()];
        total_incoming += world.who_knows(target).expect("who_knows").len();
    }
    let who_ms = who_start.elapsed().as_secs_f64() * 1000.0;

    let whom_start = Instant::now();
    let mut total_outgoing = 0usize;
    for i in 0..200 {
        let subject = actors[(i * 5) % actors.len()];
        let known = world.known_by(subject).expect("known_by");
        assert!(!known.is_empty());
        total_outgoing += known.len();
    }
    let whom_ms = whom_start.elapsed().as_secs_f64() * 1000.0;
    assert!(total_incoming > 0 && total_outgoing > 0);

    // 4. Deterministic collective aggregate recomputation across all 25 collectives.
    let agg_start = Instant::now();
    let mut total_members = 0u32;
    for &collective in &collectives {
        let agg = world
            .recompute_collective_aggregates(collective)
            .expect("recompute");
        total_members += agg.member_count;
    }
    let agg_ms = agg_start.elapsed().as_secs_f64() * 1000.0;
    assert!(total_members >= 1100);

    // 5. Full WorldSnapshot round-trip & Fact replay verification.
    let facts = world.drain_facts();
    let live_snapshot = world.snapshot();
    let relation_count = live_snapshot
        .relations
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                RelationKind::Knows
                    | RelationKind::Opinion
                    | RelationKind::Owes
                    | RelationKind::TradesWith
                    | RelationKind::CollectiveMember
            )
        })
        .count();
    assert!(
        relation_count >= 33_000,
        "snapshot relations={relation_count}"
    );

    let restored = EcsrWorld::from_snapshot(&live_snapshot).expect("restore snapshot");
    assert_eq!(restored.snapshot(), live_snapshot);

    let mut replayed = EcsrWorld::from_snapshot(&baseline_snapshot).expect("baseline");
    for fact in &facts {
        replayed.apply_fact(fact).expect("apply fact");
    }
    assert_eq!(replayed.snapshot(), live_snapshot);

    // Also exercise SocialRelation dispatch via set_social_relation.
    let mut probe = EcsrWorld::from_snapshot(&live_snapshot).expect("probe");
    probe
        .set_social_relation(actors[0], actors[1], SocialRelation::Opinion(777))
        .expect("set_social_relation");
    assert_eq!(
        probe.opinion_of(actors[0], actors[1]).expect("op"),
        Some(777)
    );

    println!(
        "RFC-0018 Phase 0 Scale Experiment: entities={}, collectives={}, crises={}, \
         social_pairs={}, snapshot_social_relations={}, tables_before={}, tables_after={}, \
         insert_ms={:.2}, who_knows_200_ms={:.2} (hits={}), known_by_200_ms={:.2} (hits={}), \
         recompute_25_collectives_ms={:.2} (member_links={}), facts_replayed={}",
        live_snapshot.entities.len(),
        collectives.len(),
        crises.len(),
        inserted_pairs,
        relation_count,
        tables_before,
        tables_after,
        insert_ms,
        who_ms,
        total_incoming,
        whom_ms,
        total_outgoing,
        agg_ms,
        total_members,
        facts.len(),
    );
}
