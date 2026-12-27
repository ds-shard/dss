//! The wake queue, the digest and the providers, without a shard around them.

use super::*;

#[test]
fn wake_queue_coalesces_multiple_signals_per_mind() {
    let mut world = EcsrWorld::new();
    let npc = world
        .spawn_mobile(
            "Captain",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1500, 1629, 10),
            None,
        )
        .expect("npc");
    world
        .assign_mind(npc, MindTier::Notable, 5, 100)
        .expect("mind");

    let mut sched = MindScheduler::new();
    for t in 1..=10u64 {
        let mover = Serial::new(u32::try_from(t + 10).unwrap_or(11));
        sched.enqueue_wake(npc, WakeReason::NearbyMove, mover, t);
    }
    assert_eq!(sched.queue_len(), 1, "multiple wakes coalesce into 1 entry");
    assert_eq!(sched.metrics.raw_wake_signals, 10);
    assert_eq!(sched.metrics.max_queue_depth, 1);

    let entry = sched.queue.get(&npc).expect("entry");
    assert_eq!(entry.counts[WakeReason::NearbyMove as usize], 10);
    assert_eq!(entry.subjects.len(), MAX_WAKE_SUBJECTS);
    assert_eq!(entry.newest_tick, 10);
}

#[test]
fn calibrated_provider_degrades_gracefully_to_rules_on_budget_exhaustion() {
    let mut world = EcsrWorld::new();
    let hero = world
        .spawn_mobile(
            "Aldric",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1495, 1629, 10),
            None,
        )
        .expect("hero");
    let ally = world
        .spawn_mobile(
            "Brenna",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1496, 1629, 10),
            None,
        )
        .expect("ally");
    world
        .assign_mind(hero, MindTier::Prominent, 2, 10)
        .expect("mind");

    let wake = WakeEntry::new(WakeReason::CadenceDue, hero, 10);
    let recent = VecDeque::new();
    let digest = ObservationDigest::from_world(&world, hero, &wake, &recent, 10, ([true; 8], 18))
        .expect("digest");
    assert_eq!(digest.nearby_mobiles[0].serial, ally);

    let cfg = MindBudgetConfig {
        per_mind_cap: 2,
        ..Default::default()
    };
    let mut provider = CalibratedChoiceProvider::new(0x18, cfg);

    let d1 = provider.decide(&digest).expect("d1");
    let d2 = provider.decide(&digest).expect("d2");
    let d3 = provider.decide(&digest).expect("d3");

    assert_eq!(d1.cause.provider, "jev-sim");
    assert_eq!(d2.cause.provider, "jev-sim");
    assert_eq!(d3.cause.provider, "rules");
    assert_eq!(provider.metrics.calibrated_calls, 2);
    assert_eq!(provider.metrics.degraded_to_rules, 1);
    assert_eq!(provider.metrics.exhausted_mind, 1);
}

#[test]
fn cross_assemblage_wakes_and_digest_hash_sensitivity() {
    let mut world = EcsrWorld::new();
    world.set_fact_recording(true);
    let pos = Point3D::new(1495, 1629, 10);

    let guildmaster = world
        .spawn_mobile("Guildmaster", Some("Human"), Facet::Felucca, pos, None)
        .expect("gm");
    let bailiff = world
        .spawn_mobile("Bailiff", Some("Human"), Facet::Felucca, pos, None)
        .expect("bailiff");
    let inert_guard = world
        .spawn_mobile("Guard", Some("Human"), Facet::Felucca, pos, None)
        .expect("guard");
    world
        .assign_mind(guildmaster, MindTier::Prominent, 10, 100)
        .expect("gm mind");
    world
        .assign_mind(bailiff, MindTier::Notable, 10, 100)
        .expect("bailiff mind");
    world
        .assign_mind(inert_guard, MindTier::Inert, 0, u64::MAX)
        .expect("inert mind");

    let charter = world
        .issue_document(
            guildmaster,
            Some("charter"),
            "Guild Charter",
            uo_ecsr::ClaimRecord {
                subject: guildmaster,
                beneficiary: guildmaster,
                obligation_amount: 1000,
                claim_label: "Guild Charter".to_string(),
                revoked: false,
            },
            uo_ecsr::DocumentPlacement::Ground {
                facet: Facet::Felucca,
                pos,
            },
        )
        .expect("charter");
    world.seal_document(guildmaster, charter).expect("seal");

    let wraith = world
        .spawn_mirror_spirit(
            "Charter Echo",
            0x001A,
            Facet::Felucca,
            Facet::Malas,
            pos,
            MirrorPhase::Latent.spectral_hue(),
            1000,
        )
        .expect("spirit");
    world.entangle_entities(charter, wraith).expect("entangle");

    let mut sched = MindScheduler::new();
    let init_facts = world.drain_facts();
    sched.observe_facts(&init_facts, 1, &world);
    // Clear any initial queue entries.
    let mut rules = RulesProvider;
    let _ = sched.dispatch_due(&world, 1, &mut rules, 16, &|_| ([true; 8], 18));

    let baseline_entry = WakeEntry::new(WakeReason::CadenceDue, guildmaster, 2);
    let baseline_digest = ObservationDigest::from_world(
        &world,
        guildmaster,
        &baseline_entry,
        &sched.recent_facts,
        2,
        ([true; 8], 18),
    )
    .expect("baseline digest");
    assert_eq!(baseline_digest.nearby_intact_claims, 1);
    assert_eq!(baseline_digest.mirror_echo.entangled_spirit_count, 1);
    assert_eq!(baseline_digest.mirror_echo.max_resonance, 0);

    // 1. Seal break + Ash mark + Mirror rupture must wake guildmaster & bailiff, never inert_guard.
    world.break_seal(bailiff, charter).expect("break seal");
    world
        .place_terrain_mark(Facet::Felucca, pos, MarkKind::Ash, 700, 3, 0)
        .expect("ash");
    world
        .propagate_mirror_perturbation(charter, 950)
        .expect("rupture");
    let facts = world.drain_facts();
    sched.observe_facts(&facts, 3, &world);

    assert!(sched.queue.contains_key(&guildmaster));
    assert!(sched.queue.contains_key(&bailiff));
    assert!(!sched.queue.contains_key(&inert_guard));

    let post_entry = sched.queue.get(&guildmaster).expect("gm wake");
    assert!(post_entry.counts[WakeReason::ClaimAlert as usize] >= 1);
    assert!(post_entry.counts[WakeReason::ForensicHazard as usize] >= 1);
    assert!(post_entry.counts[WakeReason::MirrorShift as usize] >= 1);

    let post_digest = ObservationDigest::from_world(
        &world,
        guildmaster,
        post_entry,
        &sched.recent_facts,
        3,
        ([true; 8], 18),
    )
    .expect("post digest");
    assert_eq!(post_digest.nearby_intact_claims, 0);
    assert_eq!(post_digest.local_forensic_marks.ash, 1);
    assert_eq!(post_digest.mirror_echo.max_phase, MirrorPhase::Ruptured);
    assert_eq!(post_digest.mirror_echo.ruptured_count, 1);
    assert_ne!(post_digest.digest_hash, baseline_digest.digest_hash);

    let cmds = sched.dispatch_due(&world, 3, &mut rules, 16, &|_| ([true; 8], 18));
    assert_eq!(cmds.len(), 2);

    // 2. Claim destruction (Despawn) also wakes concerned minds.
    world.destroy_document(bailiff, charter).expect("destroy");
    let destroy_facts = world.drain_facts();
    sched.observe_facts(&destroy_facts, 4, &world);
    assert!(sched.queue.contains_key(&guildmaster));
}

/// RFC-0041 §2: what one does not make out never reaches its digest.
#[test]
fn a_mind_is_told_of_a_shape_where_it_is_and_no_more() {
    let mut world = EcsrWorld::new();
    let mut spawn = |name, x| {
        let at = Point3D::new(x, 1629, 10);
        let spawned = world.spawn_mobile(name, Some("Human"), Facet::Felucca, at, None);
        spawned.expect(name)
    };
    let (me, near, far) = (spawn("Me", 1495), spawn("Near", 1503), spawn("Far", 1504));
    for mind in [me, near, far] {
        let assigned = world.assign_mind(mind, MindTier::Prominent, 2, 10);
        assigned.expect("mind");
    }
    let wake = WakeEntry::new(WakeReason::CadenceDue, me, 10);
    let body = ([true; 8], 8);
    let digest = ObservationDigest::from_world(&world, me, &wake, &VecDeque::new(), 10, body);
    let told: Vec<_> = digest
        .expect("digest")
        .nearby_mobiles
        .into_iter()
        .map(|seen| (seen.serial, seen.name, seen.prominent, seen.minded))
        .collect();
    let shape = crate::senses::SHAPE_NAME.to_string();
    let expected = [
        (near, "Near".to_string(), true, true),
        (far, shape, false, false),
    ];
    assert_eq!(told, expected);
}
