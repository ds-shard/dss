use super::*;
use SnapshotComponent::{
    Body as BodyComponent, EquipSlot as EquipSlotComponent, Facing as FacingComponent,
    Hue as HueComponent, LiftOrigin as LiftOriginComponent, MirrorSpirit as MirrorSpiritComponent,
    Name as NameComponent, Position as PositionComponent, Stats as StatsComponent,
    Vitals as VitalsComponent, WarMode as WarModeComponent, Weight as WeightComponent,
};
use uo_ecsr::MirrorSpirit;

/// One sample per way a component can be stored, paired with the exact JSON text it must
/// keep producing: the stored format must never drift for an existing database.
///
/// Add a sample for every new variant or enum name.
fn samples() -> Vec<(SnapshotComponent, &'static str)> {
    let mut out = vec![
        (
            NameComponent(Name("Aldric".to_string())),
            r#"{"name":"Aldric"}"#,
        ),
        (
            PositionComponent(Position(Point3D::new(1495, 1629, -128))),
            r#"{"x":1495,"y":1629,"z":-128}"#,
        ),
        (
            FacingComponent(Facing {
                direction: Direction::Left,
                running: true,
            }),
            r#"{"direction":"Left","running":true}"#,
        ),
        (BodyComponent(Body(400)), r#"{"body":400}"#),
        (HueComponent(Hue(1002)), r#"{"hue":1002}"#),
        (
            EquipSlotComponent(EquipSlot(Layer::Bank)),
            r#"{"layer":"Bank"}"#,
        ),
        (WeightComponent(Weight(7)), r#"{"weight":7}"#),
        (
            SnapshotComponent::Murders(Murders { count: 5 }),
            r#"{"count":5}"#,
        ),
        (
            StatsComponent(Stats {
                str_val: 60,
                dex_val: 50,
                int_val: 40,
            }),
            r#"{"str":60,"dex":50,"int":40}"#,
        ),
        (
            VitalsComponent(Vitals {
                hits: 1,
                hits_max: 2,
                stam: 3,
                stam_max: 4,
                mana: 5,
                mana_max: 6,
            }),
            r#"{"hits":1,"hits_max":2,"stam":3,"stam_max":4,"mana":5,"mana_max":6}"#,
        ),
        (
            WarModeComponent(WarMode {
                active: true,
                notoriety: Notoriety::Criminal,
            }),
            r#"{"active":true,"notoriety":"Criminal"}"#,
        ),
        (
            LiftOriginComponent(LiftOrigin::Ground {
                pos: Point3D::new(1, 2, 3),
            }),
            r#"{"Ground":{"pos":{"x":1,"y":2,"z":3}}}"#,
        ),
        (
            LiftOriginComponent(LiftOrigin::Container {
                container: Serial::new(0x4000_0001),
            }),
            r#"{"Container":{"container":"0x40000001"}}"#,
        ),
        (
            LiftOriginComponent(LiftOrigin::Equipped {
                mobile: Serial::new(0x0000_0002),
                layer: Layer::OneHanded,
            }),
            r#"{"Equipped":{"mobile":"0x00000002","layer":"OneHanded"}}"#,
        ),
        (
            MirrorSpiritComponent(MirrorSpirit {
                resonance: 420,
                phase: MirrorPhase::Resonant,
                material_facet: Facet::Felucca,
                mirror_facet: Facet::Malas,
                phase_hue: 1170,
                anchor_strength: 800,
            }),
            r#"{"resonance":420,"phase":"Resonant","material_facet":"Felucca","mirror_facet":"Malas","phase_hue":1170,"anchor_strength":800}"#,
        ),
        (
            SnapshotComponent::MaterialProps(MaterialProps {
                flammability: 900,
                conductivity: 10,
                brittleness: 400,
                buoyancy: 750,
                porosity: 850,
                thermal_resistance: 50,
                max_integrity: 30,
            }),
            r#"{"flammability":900,"conductivity":10,"brittleness":400,"buoyancy":750,"porosity":850,"thermal_resistance":50,"max_integrity":30}"#,
        ),
        (
            SnapshotComponent::MaterialState(MaterialState {
                temperature: 120,
                wetness: 400,
                integrity: 25,
                ignited: true,
                contamination: 150,
            }),
            r#"{"temperature":120,"wetness":400,"integrity":25,"ignited":true,"contamination":150}"#,
        ),
        (
            SnapshotComponent::TerrainMark(TerrainMark {
                mark_kind: MarkKind::Scorch,
                intensity: 600,
                created_tick: 12,
                decay_ticks: 0,
            }),
            r#"{"mark_kind":"Scorch","intensity":600,"created_tick":12,"decay_ticks":0}"#,
        ),
        (
            SnapshotComponent::Collective(Collective {
                kind: "guild".to_string(),
                cohesion: 250,
                wealth: 1500,
                reputation: -50,
                threat: 100,
                morale: 175,
                member_count: 8,
            }),
            r#"{"kind":"guild","cohesion":250,"wealth":1500,"reputation":-50,"threat":100,"morale":175,"member_count":8}"#,
        ),
        (
            SnapshotComponent::Crisis(Crisis {
                stage: CrisisStage::Escalation,
                intensity: 650,
                center: Point3D::new(1500, 1620, 0),
                radius: 24,
            }),
            r#"{"stage":"escalation","intensity":650,"center":{"x":1500,"y":1620,"z":0},"radius":24}"#,
        ),
        (
            SnapshotComponent::Mind(Mind {
                tier: MindTier::Prominent,
                plan_due_tick: 120,
                last_wake_tick: 100,
                budget_remaining: 20,
                renown: 50,
            }),
            r#"{"tier":"prominent","plan_due_tick":120,"last_wake_tick":100,"budget_remaining":20,"renown":50}"#,
        ),
        (
            SnapshotComponent::ChronicleEntry(ChronicleEntry {
                title: "Chronicle of Britain".to_string(),
                body: "The militia rallied.".to_string(),
                recorded_tick: 42,
                source_op_id: 15,
            }),
            r#"{"title":"Chronicle of Britain","body":"The militia rallied.","recorded_tick":42,"source_op_id":15}"#,
        ),
        (
            SnapshotComponent::ClaimRecord(ClaimRecord {
                subject: Serial::new(0x0000_0003),
                beneficiary: Serial::new(0x0000_0001),
                obligation_amount: 500,
                claim_label: "Debt IOU".to_string(),
                revoked: false,
            }),
            r#"{"subject":"0x00000003","beneficiary":"0x00000001","obligation_amount":500,"claim_label":"Debt IOU","revoked":false}"#,
        ),
        (
            SnapshotComponent::AuthoritySeal(AuthoritySeal {
                issuer: Serial::new(0x0000_0001),
                intact: true,
                forged_quality: None,
            }),
            r#"{"issuer":"0x00000001","intact":true}"#,
        ),
        (
            SnapshotComponent::AuthoritySeal(AuthoritySeal {
                issuer: Serial::new(0x0000_0001),
                intact: false,
                forged_quality: Some(650),
            }),
            r#"{"issuer":"0x00000001","intact":false,"forged_quality":650}"#,
        ),
        (
            SnapshotComponent::Hidden(Hidden { stealth_steps: 4 }),
            r#"{"stealth_steps":4}"#,
        ),
        (
            SnapshotComponent::PetOrder(PetOrder::Follow(Serial::new(0x0000_0001))),
            r#"{"order":"follow","target":"0x00000001"}"#,
        ),
        (
            SnapshotComponent::PetOrder(PetOrder::Stay),
            r#"{"order":"stay"}"#,
        ),
    ];
    out.extend(conditions::samples());
    out.extend(explorers::samples());
    out.extend(labyrinth::samples());
    out.extend(essences::samples());
    out.extend(litter::samples());
    out.extend(body_scale::samples());
    out.extend(rule_keys::samples());
    out.extend(structures::samples());
    out.extend(tales::samples());
    out
}

#[test]
fn every_component_variant_keeps_its_pinned_json_shape() {
    let mut variants = std::collections::BTreeSet::new();
    for (component, json) in samples() {
        variants.insert(component.type_name());
        let context = format!("component {} of entity 0x00000001", component.type_name());

        assert_eq!(
            encode_component(&component).expect("encoding cannot fail"),
            json
        );
        assert_eq!(
            decode_component(component.type_name(), json, &context).expect("every key decodes"),
            component
        );
    }
    assert_eq!(
        variants,
        [
            "AuthoritySeal",
            "Body",
            "BodyScale",
            "ChronicleEntry",
            "Collective",
            "Crisis",
            "ClaimRecord",
            "EquipSlot",
            "Facing",
            "Hue",
            "Hunger",
            "Hidden",
            "LiftOrigin",
            "MaterialProps",
            "MaterialState",
            "Mind",
            "MirrorSpirit",
            "Murders",
            "Name",
            "NarrowPassage",
            "Space",
            "Opening",
            "Tale",
            "StructureRoot",
            "BlueprintKey",
            "SpaceCell",
            "BoundarySegment",
            "WallPortal",
            "AirtightDirty",
            "CellAtmosphere",
            "VerticalLink",
            "PetOrder",
            "WildName",
            "RuleKey",
            "Poisoned",
            "MiasmaProtection",
            "Barrier",
            "Door",
            "Position",
            "ExplorerProgress",
            "Downed",
            "Permadead",
            "Epitaph",
            "ExecuteCooldown",
            "InnRest",
            "LabyrinthCycle",
            "PortalGate",
            "FloorRule",
            "CycleEntry",
            "EssenceProps",
            "EssenceDrop",
            "MagicStone",
            "FragmentStone",
            "Litter",
            "Stats",
            "TerrainMark",
            "Vitals",
            "WarMode",
            "Weight",
        ]
        .into_iter()
        .collect(),
        "a component variant was added without a pinned sample"
    );
}

#[test]
fn a_prefab_component_list_keeps_its_pinned_json_shape() {
    let components = vec![
        BodyComponent(Body(0x0F61)),
        WeightComponent(Weight(7)),
        HueComponent(Hue(0)),
        NameComponent(Name("Sword".to_string())),
    ];
    assert_eq!(
        encode_components(&components, "prefab \"Sword\"").expect("encoding cannot fail"),
        r#"[{"type":"Body","data":{"body":3937}},{"type":"Weight","data":{"weight":7}},{"type":"Hue","data":{"hue":0}},{"type":"Name","data":{"name":"Sword"}}]"#
    );
    // Whatever order the list is stored in, it loads back sorted by type name.
    assert_eq!(
        decode_components(
            r#"[{"type":"Weight","data":{"weight":7}},{"type":"Body","data":{"body":3937}}]"#,
            "prefab \"Sword\""
        )
        .expect("valid list"),
        vec![BodyComponent(Body(0x0F61)), WeightComponent(Weight(7)),]
    );
    assert_eq!(
        decode_components("[]", "prefab \"Empty\"").expect("an empty list is valid"),
        Vec::new()
    );
}

#[test]
fn every_enum_variant_has_a_distinct_storage_name() {
    let directions = Direction::ALL;
    let layers = [
        Layer::OneHanded,
        Layer::TwoHanded,
        Layer::Shoes,
        Layer::Pants,
        Layer::Shirt,
        Layer::Helm,
        Layer::Gloves,
        Layer::Ring,
        Layer::Talisman,
        Layer::Neck,
        Layer::Hair,
        Layer::Waist,
        Layer::InnerTorso,
        Layer::Bracelet,
        Layer::FacialHair,
        Layer::MiddleTorso,
        Layer::Earrings,
        Layer::Arms,
        Layer::Cloak,
        Layer::Backpack,
        Layer::OuterTorso,
        Layer::OuterLegs,
        Layer::Mount,
        Layer::Bank,
    ];
    let notorieties = [
        Notoriety::Innocent,
        Notoriety::Ally,
        Notoriety::CanBeAttacked,
        Notoriety::Criminal,
        Notoriety::Enemy,
        Notoriety::Murderer,
        Notoriety::Invulnerable,
    ];

    let names: Vec<&str> = directions
        .iter()
        .map(|value| direction_name(*value))
        .collect();
    let distinct: std::collections::BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(distinct.len(), directions.len(), "direction names collide");
    for value in directions {
        assert_eq!(direction_from_name(direction_name(value)), Some(value));
    }

    let names: Vec<&str> = layers.iter().map(|value| layer_name(*value)).collect();
    let distinct: std::collections::BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(distinct.len(), layers.len(), "layer names collide");
    for value in layers {
        assert_eq!(layer_from_name(layer_name(value)), Some(value));
    }

    let names: Vec<&str> = notorieties
        .iter()
        .map(|value| notoriety_name(*value))
        .collect();
    let distinct: std::collections::BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(distinct.len(), notorieties.len(), "notoriety names collide");
    for value in notorieties {
        assert_eq!(notoriety_from_name(notoriety_name(value)), Some(value));
    }
}

#[test]
fn names_and_component_types_this_build_does_not_know_are_errors() {
    assert_eq!(direction_from_name("north"), None);
    assert_eq!(direction_from_name(""), None);
    assert_eq!(layer_from_name("1"), None);
    assert_eq!(notoriety_from_name("Blue"), None);

    let err = decode_component("Shield", "{}", "component Shield of entity 0x00000001")
        .expect_err("an unknown component type is an error");
    assert_eq!(
        err.to_string(),
        "invalid world snapshot: component Shield of entity 0x00000001: unknown component \
         type \"Shield\""
    );

    let err = decode_component("Name", r#"{"name":"x","extra":1}"#, "ctx")
        .expect_err("an unknown field is an error");
    let message = err.to_string();
    assert!(
        message.starts_with("invalid world snapshot: ctx: malformed JSON (unknown field `extra`"),
        "{message}"
    );

    let err = decode_component("Position", "[1, 2, 3]", "ctx")
        .expect_err("a positional sequence is not a stored component");
    assert_eq!(
        err.to_string(),
        "invalid world snapshot: ctx: malformed JSON (expected an object)"
    );

    let err = parse_serial("0x1_0000_0000", "ctx").expect_err("serials must fit a u32");
    assert!(
        err.to_string()
            .starts_with("invalid world snapshot: ctx: invalid serial"),
        "{err}"
    );
    assert_eq!(
        parse_serial("0x40000001", "ctx").expect("canonical form"),
        Serial::new(0x4000_0001)
    );
    assert_eq!(parse_serial("1", "ctx").expect("no prefix"), Serial::new(1));

    let err = decode_component(
        "MirrorSpirit",
        r#"{"resonance":1001,"phase":"Ruptured","material_facet":"Felucca","mirror_facet":"Malas","phase_hue":38,"anchor_strength":800}"#,
        "ctx",
    )
    .expect_err("resonance above 1000 is rejected");
    assert!(err.to_string().contains("exceeds 1000"), "{err}");

    let err = decode_component(
        "MirrorSpirit",
        r#"{"resonance":420,"phase":"Latent","material_facet":"Felucca","mirror_facet":"Malas","phase_hue":1152,"anchor_strength":800}"#,
        "ctx",
    )
    .expect_err("mismatched phase and resonance is rejected");
    assert!(
        err.to_string().contains("does not match resonance"),
        "{err}"
    );
}
