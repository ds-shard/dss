//! What the game leaves to find out: essences, creatures and metal. For who makes the game.
//!
//! What an essence gives and what its power does are not read from its rules but measured: in a
//! world of its own, an explorer absorbs each essence of the catalog and casts it.

use std::collections::BTreeMap;

use uo_ecsr::{
    ESSENCE_CAST_COOLDOWN_TICKS, ESSENCE_CAST_RANGE, ESSENCE_CAST_TAMING_GAIN, ESSENCE_TAMING_MAX,
    EcsrError, EcsrWorld, EssenceCastOutcome, EssencePassiveBonus, Vitals, essence_drift_chance,
    essence_will_drift, xp_for_level,
};
use uo_types::{Facet, Point3D, Serial};

use super::guide::POISONS;
use super::{Grid, Page, color_name, hundreds, item_name, skill_name, skill_points, time};
use crate::catalog::{Catalog, CatalogCreature, EssenceKind, Place, Role, SOURCE};
use crate::creature_casts::{self, When};
use crate::essences::ESSENCE_CAST_WINDUP_TICKS;
use crate::floor1::{self, drop_chance};
use crate::harvest::Resource;
use crate::metal_tiers::{MetalTier, tier_for_ore};
use crate::{fight_numbers, lodes, poison, rift, taming};

pub(super) const LEAD: &str = "**Estraga a surpresa.** Aqui está o que o jogo deixa para \
     descobrir jogando. É para quem faz o jogo; quem joga fica melhor com o \
     [Guia](../guide/README.md).\n\n\
     A vida, o dano, o saque e a arte de cada criatura estão no \
     [catálogo](../../design/catalogs/labyrinth_floors_1_2.md), e não se repetem aqui. Quase todo \
     número ainda é provisório.";

pub(super) fn pages() -> Result<Vec<Page>, String> {
    let names = Names::of_the_catalog()?;
    Ok(vec![
        Page {
            file: "essences.md",
            title: "Essências",
            about: "a chance de cair, o que cada uma dá e o que o poder dela faz",
            body: essences(&names)?,
        },
        Page {
            file: "creatures.md",
            title: "Como as criaturas lutam",
            about: "os poderes, o veneno, os ecos, a Cidadela e os bichos que se domam",
            body: creatures(&names)?,
        },
        Page {
            file: "metals.md",
            title: "Onde está o metal",
            about: "de onde sai cada minério e quanto há dele",
            body: metals(&names),
        },
    ])
}

/// The Portuguese names of the catalog, which the shard reads past.
struct Names(BTreeMap<String, String>);

impl Names {
    fn of_the_catalog() -> Result<Self, String> {
        let file: toml::Table = toml::from_str(SOURCE).map_err(|why| why.to_string())?;
        let mut names = BTreeMap::new();
        for (kind, known_by) in [("creatures", "key"), ("essences", "id")] {
            let entries = file.get(kind).and_then(toml::Value::as_array);
            for entry in entries.into_iter().flatten() {
                let text = |field| entry.get(field).and_then(toml::Value::as_str);
                if let (Some(known), Some(name)) = (text(known_by), text("pt")) {
                    names.insert(known.to_string(), name.to_string());
                }
            }
        }
        Ok(Self(names))
    }

    /// The name of the creature that has `role` in `catalog`, empty if none does.
    fn of_role<'a>(&'a self, catalog: &'a Catalog, role: Role) -> &'a str {
        let creature = catalog.of_role(role);
        creature.map_or("", |creature| self.of(creature.key()))
    }

    /// The name of what the catalog knows by `key`, or the key if it has none.
    fn of<'a>(&'a self, key: &'a str) -> &'a str {
        self.0.get(key).map_or(key, String::as_str)
    }
}

/// `basis_points`, hundredths of a percent, as a share: "1,5%".
fn share(basis_points: u32) -> String {
    format!("{}%", hundreds(u64::from(basis_points)))
}

// --- Essences ------------------------------------------------------------------------------

/// Hits, stamina and mana enough for whatever a trial does to somebody, and room to be healed.
const TOUGH: Vitals = Vitals {
    hits: 1_000,
    hits_max: 2_000,
    stam: 1_000,
    stam_max: 2_000,
    mana: 1_000,
    mana_max: 2_000,
};

/// What one essence did in its trial.
struct Trial {
    /// What it gives its holder, before any taming and once fully tamed.
    gives: [EssencePassiveBonus; 2],
    /// What each of its powers did, in the order of their slots, with the stamina it gave back.
    powers: Vec<(EssenceCastOutcome, u16)>,
}

/// An explorer absorbs `kind`, casts each of its powers once at a tough target, as it is meant to
/// go, and tames it.
fn try_out(kind: &EssenceKind) -> Result<Trial, EcsrError> {
    const AT: Point3D = Point3D::new(100, 100, 0);
    let mut world = EcsrWorld::new();
    world.define_essence(&kind.id, kind.props, kind.graphic, kind.hue)?;
    let explorer = world.spawn_mobile("explorer", Some("Human"), Facet::Felucca, AT, None)?;
    let target = world.spawn_mobile("target", None, Facet::Felucca, AT, None)?;
    if !world.is_explorer(explorer) {
        world.enlist_explorer(explorer)?;
    }
    // A level at which nothing in the catalog is too dear for the soul.
    world.award_xp(explorer, xp_for_level(20))?;
    let essence = world.spawn_essence_drop(&kind.id, Facet::Felucca, AT, u64::MAX)?;
    world.absorb_essence(explorer, essence, 0)?;
    let untamed = world.essence_passive_bonus(explorer);

    let mut powers = Vec::new();
    for slot in (0..4).filter(|&slot| kind.props.active_ids[usize::from(slot)] != 0) {
        for mobile in [explorer, target] {
            world.set_vitals(mobile, TOUGH)?;
            world.cure(mobile)?;
        }
        let whom = if uo_ecsr::essence_active_is_utility(kind.props.color, slot) {
            world.poison(explorer, 0)?;
            explorer
        } else {
            target
        };
        let done = world.cast_essence_active(
            explorer,
            essence,
            slot,
            Some(whom),
            0,
            steady_tick(explorer, essence),
        )?;
        let stamina = world.vitals_of(explorer)?.stam.saturating_sub(TOUGH.stam);
        powers.push((done, stamina));
    }
    world.advance_essence_taming(explorer, essence, ESSENCE_TAMING_MAX)?;
    let tamed = world.essence_passive_bonus(explorer);
    Ok(Trial {
        gives: [untamed, tamed],
        powers,
    })
}

/// The first tick on which `essence`, untamed, obeys `explorer`.
fn steady_tick(explorer: Serial, essence: Serial) -> u64 {
    let mut ticks = 0..;
    ticks
        .find(|&tick| !essence_will_drift(explorer, essence, 0, tick))
        .unwrap_or_default()
}

/// `parts` as a sentence lists them: "a, b e c".
fn listed(mut parts: Vec<String>) -> String {
    match parts.pop() {
        None => String::new(),
        Some(last) if parts.is_empty() => last,
        Some(last) => format!("{} e {last}", parts.join(", ")),
    }
}

/// What `bonus` adds to a fight.
fn bonus_said(bonus: EssencePassiveBonus) -> String {
    let EssencePassiveBonus {
        damage_min,
        damage_max,
        armor,
        hit_bonus,
    } = bonus;
    let mut parts = Vec::new();
    if damage_min == damage_max && damage_max > 0 {
        parts.push(format!("+{damage_max} no dano"));
    } else {
        if damage_min > 0 {
            parts.push(format!("+{damage_min} no dano mínimo"));
        }
        if damage_max > 0 {
            parts.push(format!("+{damage_max} no dano máximo"));
        }
    }
    if armor > 0 {
        parts.push(format!("+{armor} de armadura"));
    }
    if hit_bonus > 0 {
        parts.push(format!("+{}% de acerto", hundreds(hit_bonus)));
    }
    listed(parts)
}

/// What a power did, and what of it was for the one who cast it.
fn power_said(done: &EssenceCastOutcome, stamina: u16) -> String {
    let mut parts = Vec::new();
    if done.damage > 0 {
        parts.push(format!("{} de dano", done.damage));
    }
    if done.poisoned {
        parts.push(format!("veneno {}", POISONS[0]));
    }
    if done.healed > 0 {
        let to = if done.damage > 0 {
            " para quem usa"
        } else {
            ""
        };
        parts.push(format!("{} de vida{to}", done.healed));
    }
    if stamina > 0 {
        parts.push(format!("{stamina} de fôlego"));
    }
    if done.cured {
        parts.push("cura veneno".to_string());
    }
    listed(parts)
}

/// Who leaves `essence`.
fn left_by<'a>(content: &'a crate::Content, essence: &EssenceKind) -> Option<&'a CatalogCreature> {
    let mut creatures = content.catalog.creatures.iter();
    creatures.find(|creature| creature.essence.as_deref() == Some(essence.id.as_str()))
}

fn essences(names: &Names) -> Result<String, String> {
    let content = crate::Content::default_embedded();
    let drop = &content.metals.essence_drop;
    let mut out = format!(
        "\n## A chance de cair\n\nCada morte dá uma chance, que cresce com quantas daquela espécie \
         você já matou. Num grupo, vale a conta de quem matou mais. A essência fica {} no chão.\n\n",
        time(drop.fade_ticks)
    );
    let mut grid = Grid::new(&["Já matou", "Chance na próxima"]);
    let cap = drop_chance(drop, u32::MAX);
    let mut kills = 0;
    loop {
        let chance = drop_chance(drop, kills);
        let more = if chance == cap { " ou mais" } else { "" };
        grid.row([format!("{kills}{more}"), share(chance)]);
        if chance == cap {
            break;
        }
        kills += drop.doubles_after;
    }
    out.push_str(&grid.0);
    out.push_str(&format!(
        "\nA do {} não tem sorteio: cai sempre.\n",
        plain(names.of_role(&content.catalog, Role::RiftGuardian))
    ));

    out.push_str(
        "\n## O que cada uma dá\n\nVale enquanto a essência está com você, e as de várias somam.\n\n",
    );
    let mut given = Grid::new(&[
        "Essência",
        "Cor",
        "Grau",
        "Alma para absorver",
        "Dá sempre",
        "Corpo",
    ]);
    let mut powers = Grid::new(&["Essência", "O poder faz", "Alma por uso"]);
    let mut mastery = None;
    for kind in &content.catalog.essences {
        let trial = try_out(kind).map_err(|why| format!("{}: {why}", kind.id))?;
        let creature = left_by(&content, kind).map_or(kind.id.as_str(), CatalogCreature::key);
        let whose = names.of(creature).to_string();
        let [untamed, tamed] = trial.gives;
        given.row([
            whose.clone(),
            color_name(kind.props.color).to_string(),
            kind.props.grade.to_string(),
            kind.props.soul_cost.to_string(),
            bonus_said(untamed),
            if kind.size == 0 {
                String::new()
            } else {
                format!("{:+}%", kind.size)
            },
        ]);
        for (done, stamina) in &trial.powers {
            powers.row([
                whose.clone(),
                power_said(done, *stamina),
                done.soul_spent.to_string(),
            ]);
        }
        mastery.get_or_insert(EssencePassiveBonus {
            damage_min: tamed.damage_min - untamed.damage_min,
            damage_max: tamed.damage_max - untamed.damage_max,
            armor: tamed.armor - untamed.armor,
            hit_bonus: tamed.hit_bonus - untamed.hit_bonus,
        });
    }
    out.push_str(&given.0);
    out.push_str(&format!(
        "\n## O que o poder faz\n\nLeva {} para sair, alcança {ESSENCE_CAST_RANGE} tiles e só pode \
         ser usado de novo {} depois. O que cura pode ir para você ou para outro.\n\n",
        time(ESSENCE_CAST_WINDUP_TICKS),
        time(ESSENCE_CAST_COOLDOWN_TICKS)
    ));
    out.push_str(&powers.0);

    let odds = |tamed: u16| share(u32::from(essence_drift_chance(tamed)) * 10);
    out.push_str(&format!(
        "\n## Domar a essência\n\n\
         - Uma essência nova escapa ao controle em {} dos usos: faz metade do efeito e fere quem a \
         usou. No meio do caminho são {}; domada, nunca.\n\
         - Cada uso doma um pouco: são {} usos até o fim.\n\
         - Domada por inteiro, ela ainda dá {}.\n",
        odds(0),
        odds(ESSENCE_TAMING_MAX / 2),
        ESSENCE_TAMING_MAX.div_ceil(ESSENCE_CAST_TAMING_GAIN),
        bonus_said(mastery.unwrap_or_default())
    ));
    Ok(out)
}

/// A name without the article and the title it may carry: "Dullahan", from "o Dullahan (guardião
/// do 2º andar)".
fn plain(name: &str) -> &str {
    let name = name.split_once(" (").map_or(name, |(name, _)| name);
    name.strip_prefix("o ").unwrap_or(name)
}

// --- Creatures -----------------------------------------------------------------------------

fn when_said(when: When) -> String {
    match when {
        When::Always => "sempre que pode".to_string(),
        When::FoeNotPoisoned => "enquanto o alvo não tem veneno".to_string(),
        When::HurtBelow(percent) => format!("com menos de {percent}% da vida"),
    }
}

fn creatures(names: &Names) -> Result<String, String> {
    let mut out = String::from(
        "\n## O poder da própria essência\n\nNo 1º andar, algumas espécies usam em luta o poder da \
         essência que deixam. A criatura para e brilha enquanto prepara; sair da vista ou do \
         alcance dela desfaz o golpe.\n\n",
    );
    let mut grid = Grid::new(&[
        "Criatura",
        "Golpe",
        "Quando",
        "Prepara",
        "De novo em",
        "Feri-la interrompe",
    ]);
    let content = crate::Content::default_embedded();
    let first = content.catalog.creatures.iter().filter(|c| c.floor == 1);
    for creature in first {
        let essence = creature.essence.as_deref();
        let Some(kind) = essence.and_then(|id| content.catalog.essence(id)) else {
            continue;
        };
        let Some(power) = creature_casts::of_kind(kind) else {
            continue;
        };
        let trial = try_out(kind).map_err(|why| format!("{}: {why}", kind.id))?;
        let does = trial.powers.first();
        grid.row([
            names.of(creature.key()).to_string(),
            does.map_or_else(String::new, |(done, stamina)| power_said(done, *stamina)),
            when_said(power.when),
            time(power.windup),
            time(power.recharge),
            if power.steady { "não" } else { "sim" }.to_string(),
        ]);
    }
    out.push_str(&grid.0);
    out.push_str(&format!(
        "\nNo máximo {} preparam um golpe contra a mesma pessoa ao mesmo tempo.\n",
        fight_numbers::CASTERS_AT_ONCE
    ));

    out.push_str(&format!(
        "\n## Em luta\n\n\
         - **Pedem ajuda:** ferida, a criatura chama até {} da sua espécie a até {} tiles.\n\
         - **Cercam:** passando de {} contra a mesma pessoa, as outras preferem outro alvo.\n\
         - **Fogem:** com menos de {}% da vida, e contra alguém mais perigoso, correm por {} em \
         {}% das vezes.\n\
         - **Provocadas:** ficam em quem as provocou por {}.\n\
         - **Voltam:** longe demais de casa e {} sem se ferir, desistem.\n\n\
         Todos estes números, e os outros da luta, estão em \
         [`fight_numbers.rs`](../code/uo-world.md).\n",
        fight_numbers::CALL_MOST,
        fight_numbers::CALL_RANGE,
        fight_numbers::CROWD,
        fight_numbers::ROUT_PERCENT,
        time(fight_numbers::ROUT_TICKS),
        fight_numbers::ROUT_ODDS,
        time(fight_numbers::TAUNT_HOLD),
        time(fight_numbers::LEASH_CALM),
    ));

    out.push_str(
        "\n## Veneno\n\nMetade dos golpes que acertam envenena, quando a criatura tem veneno:\n\n",
    );
    let content = crate::Content::default_embedded();
    for creature in &content.catalog.creatures {
        let rule = creature.spawn_at(Facet::Felucca, Point3D::new(0, 0, 0));
        let level = rule.poison.map(usize::from);
        if let Some(level) = level.and_then(|level| POISONS.get(level)) {
            out.push_str(&format!("- {}: {level}\n", names.of(creature.key())));
        }
    }
    out.push('\n');
    let mut grid = Grid::new(&["Veneno", "Cada pulso tira", "Um pulso a cada", "Pulsos"]);
    for (name, strength) in POISONS.iter().zip(poison::STRENGTHS) {
        grid.row([
            (*name).to_string(),
            format!(
                "{}% da vida que resta, de {} a {}",
                hundreds(u64::from(strength.scalar) / 10),
                strength.min,
                strength.max
            ),
            time(strength.interval),
            strength.count.to_string(),
        ]);
    }
    out.push_str(&grid.0);
    out.push_str(&format!(
        "\nO primeiro pulso vem {} depois.\n",
        time(poison::DELAY)
    ));

    out.push_str(&format!(
        "\n## Ecos dos mortos\n\nOnde um explorador morreu de vez no 1º andar, o ciclo seguinte traz \
         {} criaturas da espécie {} por morte, até {} na mesma câmara.\n",
        floor1::ECHO_PER_DEATH,
        names.of_role(&content.catalog, Role::Echo),
        floor1::ECHO_MOST
    ));

    let content = crate::Content::default_embedded();
    let citadel = content.catalog.creatures_of(1, Place::Citadel);
    let citadel = citadel.map(|c| format!("{} ({})", plain(names.of(c.key())), c.count()));
    out.push_str(&format!(
        "\n## A Cidadela Sangrenta\n\nAbre com uma oferenda de {} pedras mágicas no monumento do 1º andar. Lá \
         dentro: {}. Quando o {} cai, a fenda se fecha e abre a saída.\n",
        rift::OFFERING,
        listed(citadel.collect()),
        plain(names.of_role(&content.catalog, Role::RiftGuardian))
    ));

    out.push_str(&format!(
        "\n## Bichos do anel selvagem\n\nPastam em volta de Rafdonia. A skill é {}: abaixo do \
         primeiro número não há chance, e a partir do segundo nunca falha.\n\n",
        skill_name(taming::ANIMAL_TAMING)
    ));
    let mut grid = Grid::new(&[
        "Bicho",
        "Quantos",
        "Vida",
        "Dano",
        "Skill para tentar",
        "Nunca falha",
    ]);
    for herd in &content.plaza.herds {
        let herd = &herd.rule;
        let stats = herd.stats.as_ref().ok_or("a herd with no stats")?;
        let (least, sure) = taming::min_skill(herd.body).map_or_else(Default::default, |min| {
            (tenths(min - 250), tenths(min + 250))
        });
        let (weak, strong) = (stats.damage.min, stats.damage.max);
        grid.row([
            animal(herd.key.as_str()).to_string(),
            herd.count.to_string(),
            stats.hits.to_string(),
            format!("{weak} a {strong}"),
            least,
            sure,
        ]);
    }
    out.push_str(&grid.0);
    Ok(out)
}

fn tenths(value: i32) -> String {
    skill_points(i16::try_from(value).unwrap_or(i16::MAX))
}

/// What a herd's animal is called in Portuguese, or its key while it has no name here.
fn animal(key: &str) -> &str {
    match key {
        "horse" => "cavalo",
        "llama" => "lhama",
        "forest_ostard" => "ostard da floresta",
        "pack_horse" => "cavalo de carga",
        "pack_llama" => "lhama de carga",
        other => other,
    }
}

// --- Metals --------------------------------------------------------------------------------

fn is_ore(item_type: &str) -> bool {
    item_type == Resource::Ore.definition().item_type || tier_for_ore(item_type).is_some()
}

fn metals(names: &Names) -> String {
    let mut out = String::from(
        "\n## Ferro\n\nSai das pedras do anel selvagem, em volta de Rafdonia, e do saque (abaixo). O \
         aço é liga: veja [Ofícios](../guide/crafting.md).\n",
    );
    let content = crate::Content::default_embedded();
    let (metals, rock) = (&content.metals, &content.metals.floor1);
    let every = rock.veins;
    out.push_str(&format!(
        "\n## Os veios do 1º andar\n\nCada ciclo põe {every} veios, um por câmara sorteada, que não \
         enchem de novo.\n\n"
    ));
    let mut laid: BTreeMap<&str, (u16, MetalTier)> = BTreeMap::new();
    for tier in (0..u64::from(every)).filter_map(|nth| lodes::metal_of(rock, nth)) {
        let name = metals.of(tier).name.as_str();
        laid.entry(name).or_insert((0, tier)).0 += 1;
    }
    let mut grid = Grid::new(&[
        "Metal",
        "Veios por ciclo",
        "Minério em cada",
        "Skill para tirar",
    ]);
    for (name, (veins, tier)) in laid {
        let [least, most] = lodes::ore_in(rock, tier).unwrap_or_default();
        grid.row([
            name.to_string(),
            veins.to_string(),
            format!("{least} a {most}"),
            tenths(i32::from(metals.of(tier).min_skill_tenths)),
        ]);
    }
    out.push_str(&grid.0);

    out.push_str("\n## Minério no saque\n\n");
    let mut grid = Grid::new(&["Criatura", "Minério", "Chance", "Quanto"]);
    for creature in &content.catalog.creatures {
        for loot in creature.loot() {
            if !is_ore(&loot.item_type) {
                continue;
            }
            grid.row([
                names.of(creature.key()).to_string(),
                item_name(&loot.item_type),
                format!("{}%", loot.chance),
                format!("{} a {}", loot.min, loot.max),
            ]);
        }
    }
    out.push_str(&grid.0);
    out
}
