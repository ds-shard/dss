//! The player's guide: what is said, bought, made and worn, and how one stays alive.

use std::collections::BTreeMap;

use uo_data::rafdonia::BuildingKind;
use uo_ecsr::{
    BLUE_CLOSES_TICKS, DESCENT_OPENS_TICKS, DOWNED_TICKS, EXECUTE_COOLDOWN_TICKS,
    FLOOR1_EXPULSION_TICKS, FLOOR2_EXPULSION_TICKS, HUNGER_MAX, KNOCKOUT_CHARGES_DEFAULT,
    POISON_LEVEL_MAX, RED_CLOSES_TICKS, RED_OPENS_TICKS, REPAIR_PER_STONE, repair_fee,
    soul_power_for_level, temple_fee, xp_for_level,
};
use uo_types::Point3D;

use super::{Grid, Page, item, item_name, skill_name, skill_points, time};
use crate::bestiary::window_asked;
use crate::crafting::{CRAFT_DELAY_TICKS, Craft};
use crate::feats::{self, Feat};
use crate::food::{self, Potion};
use crate::harvest::{HARVEST_DELAY_TICKS, Resource, STARTER_TOOLS, tool_of};
use crate::metal_tiers::{MetalTier, material_damage_bonus};
use crate::npcs::{NpcRole, NpcSpawn};
use crate::pets::{self, Spoken};
use crate::physical_verbs::{SpokenVerb, parse_speech};
use crate::recipes::Draught;
use crate::requests::Request;
use crate::routines::Activity;
use crate::sky::TICKS_PER_UO_MINUTE;
use crate::windows::Window;
use crate::words::Word;
use crate::{
    ShardConfig, armor, blacksmithy, combat, essences, exchange, healing, inn_temple, knockout,
    play_rafdonia_plaza, regen, smelting, stables, taxes, townsfolk, vendors, weapons, weight,
};

pub(super) const LEAD: &str = "O que se aprende na praça de Rafdonia, nas lojas e nos ofícios. \
     Estas páginas saem do próprio jogo: quando uma regra muda, elas mudam junto. Quase todo \
     número ainda é provisório.\n\n\
     O que o jogo deixa para descobrir jogando (o que cada essência faz, como as criaturas lutam, \
     onde está o metal raro) fica em [Segredos](../secrets/README.md), que estraga a surpresa.";

/// How many levels, services and recoveries the tables go through before "e assim por diante".
const STEPS: u8 = 6;

pub(super) fn pages() -> Vec<Page> {
    let mut plaza = ShardConfig::default();
    play_rafdonia_plaza(&mut plaza, MIDDLE);
    vec![
        Page {
            file: "words.md",
            title: "O que dizer",
            about: "as palavras que a gente da praça, os seus bichos e o próprio jogo entendem",
            body: words(),
        },
        Page {
            file: "town.md",
            title: "A praça de Rafdonia",
            about: "quem atende, onde fica, o que vende e quanto cobra",
            body: town(&plaza),
        },
        Page {
            file: "city.md",
            title: "A cidade de Rafdonia",
            about: "o que há em cada tipo de prédio dentro das muralhas",
            body: city(),
        },
        Page {
            file: "labyrinth.md",
            title: "O Labirinto",
            about: "quando os portais abrem, como se sobe de nível e o que acontece com quem cai",
            body: labyrinth(),
        },
        Page {
            file: "crafting.md",
            title: "Ofícios",
            about: "colher, fundir, forjar, marcenaria e alquimia, com o que cada receita pede",
            body: crafting(),
        },
        Page {
            file: "gear.md",
            title: "Armas e armaduras",
            about: "o dano, o ritmo e a proteção do que se compra ou se faz",
            body: gear(&plaza.npcs),
        },
        Page {
            file: "survival.md",
            title: "Ficar vivo",
            about: "ataduras, poções, comida, peso e o que volta com o tempo",
            body: survival(),
        },
    ]
}

// --- Words ---------------------------------------------------------------------------------

/// What `word` gets, and from whom.
const fn word_gets(word: Word) -> (&'static str, &'static str) {
    match word {
        Word::Bank => ("banqueiro", "abre o seu cofre"),
        Word::Balance => ("banqueiro", "diz quanto ouro há no cofre"),
        Word::Buy => ("vendedor", "mostra o que vende"),
        Word::Sell => (
            "vendedor",
            "faz uma oferta pelo que você leva, se ele compra",
        ),
        Word::Exchange => ("cambista", "troca as suas pedras mágicas por ouro"),
        Word::Rest => ("estalajadeiro", "dá um quarto, que devolve uma queda"),
        Word::Recover => ("sacerdote", "devolve uma queda, por pedras mágicas"),
        Word::Remove => ("sacerdote", "tira uma essência sua, por pedras mágicas"),
        Word::Tax => ("coletor da Coroa", "diz quanto você deve"),
        Word::Pay => (
            "coletor da Coroa",
            "junto de \"imposto\", paga o que você deve",
        ),
        Word::Repair => ("ferreiro", "conserta uma peça de metal, por pedras mágicas"),
        Word::Stable => ("mestre do estábulo", "guarda um animal seu"),
        Word::Claim => (
            "mestre do estábulo",
            "devolve os seus animais, ou o que você disser",
        ),
        Word::Evidence => ("guarda ou oficial da guilda", "ouve a prova de um crime"),
        Word::Offer => ("monumento do 1º andar", "recebe a sua oferenda"),
        Word::News => ("qualquer morador", "conta um boato"),
        Word::Where => (
            "qualquer morador",
            "com quem você procura (\"onde está o ferreiro?\"), diz onde a pessoa está",
        ),
        Word::Help => (
            "qualquer um com um posto",
            "diz o que faz e que palavras ouve",
        ),
    }
}

const fn window_shows(window: Window) -> &'static str {
    match window {
        Window::Labyrinth => "as horas dos portais e dos andares",
        Window::Progress => "o seu nível, as suas essências e quantas quedas você aguenta",
        Window::Bestiary => "as criaturas que a sua conta já matou",
        Window::Epitaphs => "os exploradores da sua conta que morreram de vez",
        Window::Tales => "os boatos que você ouviu, e de quem",
    }
}

/// What the shard asks for a window with, in the order to show them.
const WINDOWS: [&str; 5] = [
    "[labirinto",
    "[progresso",
    "[bestiario",
    "[epitafios",
    "[boatos",
];

const fn verb_does(verb: SpokenVerb) -> &'static str {
    match verb {
        SpokenVerb::Throw => "arremessa algo, ou alguém",
        SpokenVerb::Shove { .. } => {
            "empurra alguém; com uma direção (\"empurrar norte\"), para aquele lado"
        }
        SpokenVerb::Scrutinize => "examina algo ou alguém",
        SpokenVerb::Leap => "salta para um lugar perto",
        SpokenVerb::Taunt => "provoca uma criatura, que se volta contra você",
        SpokenVerb::Grapple => "agarra alguém",
        SpokenVerb::LetGo => "solta quem você agarrou",
    }
}

/// What a player says to do something with its body, in the order to show them.
const VERBS: [&str; 7] = [
    "arremessar",
    "empurrar",
    "examinar",
    "saltar",
    "provocar",
    "agarrar",
    "soltar",
];

const fn order_does(order: Spoken) -> &'static str {
    match order {
        Spoken::FollowMe => "segue você",
        Spoken::Follow => "segue quem você apontar",
        Spoken::Guard => "protege você",
        Spoken::Attack => "ataca quem você apontar",
        Spoken::Stay => "fica onde está",
        Spoken::Stop => "para o que está fazendo",
        Spoken::Release => "volta a ser selvagem (só chamado pelo nome)",
    }
}

fn quoted(forms: &[&str]) -> String {
    let forms = forms.iter().map(|form| format!("\"{form}\""));
    forms.collect::<Vec<_>>().join(", ")
}

fn words() -> String {
    let mut out = String::from(
        "\nMaiúsculas e acentos não importam, e o inglês também vale. A palavra pode vir no meio \
         de uma frase: \"quero ver o meu banco, por favor\". Quem não lembra da palavra acha o mesmo \
         no menu que abre sobre a pessoa ou o bicho.\n\n\
         Quem cobra diz o preço se você perguntar (\"quanto custa recuperar?\") e só cobra quando \
         a frase é uma ordem (\"recuperar\").\n\n## A quem atende\n\n",
    );
    let mut grid = Grid::new(&["Diga", "A quem", "O que acontece", "Até"]);
    for &word in Word::ALL {
        let (whom, what) = word_gets(word);
        let reach = Request::said(word.forms().first().unwrap_or(&""));
        let reach = reach.first().and_then(Request::reach);
        grid.row([
            quoted(word.forms()),
            whom.to_string(),
            what.to_string(),
            reach.map_or_else(String::new, |tiles| format!("{tiles} tiles")),
        ]);
    }
    out.push_str(&grid.0);

    out.push_str("\n## Ao próprio jogo\n\nSó você vê a pergunta e a resposta.\n\n");
    let mut grid = Grid::new(&["Digite", "Mostra"]);
    for asked in WINDOWS {
        let shows = window_asked(asked).map_or("", window_shows);
        grid.row([format!("`{asked}`"), shows.to_string()]);
    }
    out.push_str(&grid.0);

    out.push_str("\n## Com o próprio corpo\n\nDiga só a palavra e aponte o alvo.\n\n");
    let mut grid = Grid::new(&["Diga", "O que você faz"]);
    for said in VERBS {
        let does = parse_speech(said).map_or("", verb_does);
        grid.row([quoted(&[said]), does.to_string()]);
    }
    out.push_str(&grid.0);

    out.push_str(&format!(
        "\n## Aos seus bichos\n\nChame pelo nome (\"Rex, venha\") ou fale com todos (\"todos \
         venham\"). Eles ouvem a até {} tiles, e você leva no máximo {} de uma vez.\n\n",
        pets::ORDER_RANGE,
        crate::taming::MAX_FOLLOWERS
    ));
    let mut grid = Grid::new(&["Diga", "O que ele faz"]);
    for &(order, forms) in pets::PHRASES {
        grid.row([quoted(forms), order_does(order).to_string()]);
    }
    out.push_str(&grid.0);

    // The numbers are the shard's own reading of the sentence.
    let example = "essência 0";
    if let Some((slot, _)) = essences::parse_essence_speech(example) {
        out.push_str(&format!(
            "\n## Às suas essências\n\nLutando, \"{example}\" usa o poder da essência {slot}, que \
             é a primeira: elas contam do zero, na ordem em que você as absorveu.\n"
        ));
    }
    out
}

// --- The town ------------------------------------------------------------------------------

/// A plaza to lay the town on, far enough from any edge.
const MIDDLE: Point3D = Point3D::new(1_000, 1_000, 0);

const fn role_name(role: NpcRole) -> &'static str {
    match role {
        NpcRole::Banker => "banqueiro",
        NpcRole::Vendor => "vendedor",
        NpcRole::Healer => "curandeiro, que traz fantasmas de volta à vida",
        NpcRole::Innkeeper => "estalajadeiro",
        NpcRole::Priest => "sacerdote",
        NpcRole::TaxCollector => "coletor da Coroa",
        NpcRole::ExchangeBroker => "cambista",
        NpcRole::GuildOfficer => "oficial da guilda, que ouve provas de crimes",
        NpcRole::Blacksmith => "ferreiro",
        NpcRole::Stablemaster => "mestre do estábulo",
    }
}

/// Where `at` lies from the middle of the plaza: "4 tiles ao norte e 2 a oeste".
fn bearing(at: Point3D) -> String {
    let away = |to: u16, from: u16, [less, more]: [&'static str; 2]| {
        let way = if to < from { less } else { more };
        (to != from).then(|| (to.abs_diff(from), way))
    };
    let ways = [
        away(at.y, MIDDLE.y, ["ao norte", "ao sul"]),
        away(at.x, MIDDLE.x, ["a oeste", "a leste"]),
    ];
    let mut ways = ways.into_iter().flatten();
    let Some((tiles, way)) = ways.next() else {
        return "no meio".to_string();
    };
    let more = ways.next();
    let more = more.map_or_else(String::new, |(tiles, way)| format!(" e {tiles} {way}"));
    format!("{tiles} tiles {way}{more}")
}

/// What `activity` is, as the head of its column. `None` for work, which is the rest of the day.
const fn activity_name(activity: Activity) -> Option<&'static str> {
    match activity {
        Activity::Work | Activity::Home => None,
        Activity::Eat => Some("Come na estalagem"),
        Activity::Errand => Some("Vai às lojas"),
        Activity::Cook => Some("Cozinha"),
        Activity::Read => Some("Lê"),
        Activity::Stroll => Some("Toma um ar"),
        Activity::Company => Some("Descansa na estalagem"),
        Activity::Sleep => Some("Dorme"),
    }
}

/// A minute of the world's day as a clock tells it: "14h", "14h30".
fn hour(minute: u16) -> String {
    match minute % 60 {
        0 => format!("{}h", minute / 60),
        past => format!("{}h{past:02}", minute / 60),
    }
}

/// When each of the townsfolk is away from its post.
fn days(shard: &ShardConfig) -> String {
    let mut out = format!(
        "\n## O dia de cada um\n\nFora destas horas, cada um está no posto, e também sempre que um \
         portal do Labirinto está aberto ou para abrir. Mesmo longe do posto ele atende quem o \
         acha, e acorda para isso. As horas são as do mundo: uma delas dura {} de relógio, e cada \
         um se atrasa ou se adianta um pouco.\n\n",
        time(60 * TICKS_PER_UO_MINUTE)
    );
    let mut away: Vec<(Activity, &str)> = Vec::new();
    for shift in shard.routines.iter().flat_map(|routine| &routine.shifts) {
        let known = away.iter().any(|(activity, _)| *activity == shift.activity);
        if !known && let Some(name) = activity_name(shift.activity) {
            away.push((shift.activity, name));
        }
    }
    let head = std::iter::once("Quem").chain(away.iter().map(|&(_, name)| name));
    let mut grid = Grid::new(&head.collect::<Vec<_>>());
    for person in &shard.npcs {
        let mut routines = shard.routines.iter();
        let Some(routine) = routines.find(|it| it.who == person.key.as_str()) else {
            continue;
        };
        let mut cells = vec![person.name.clone()];
        cells.extend(away.iter().map(|&(activity, _)| {
            let shifts = routine.shifts.iter().filter(|it| it.activity == activity);
            let hours = shifts.map(|it| format!("{} às {}", hour(it.from), hour(it.until)));
            hours.collect::<Vec<_>>().join(", ")
        }));
        grid.line(&cells.iter().map(String::as_str).collect::<Vec<_>>());
    }
    out.push_str(&grid.0);
    out
}

fn town(shard: &ShardConfig) -> String {
    let people = &shard.npcs;
    let mut out = String::from(
        "\nO posto de cada um conta do meio da praça, onde os exploradores nascem. O que dizer a cada um \
         está em [O que dizer](words.md).\n\n",
    );
    let mut grid = Grid::new(&["Quem", "O que é", "Posto"]);
    for person in people {
        let role = person.role.map_or("morador", role_name);
        grid.row([person.name.clone(), role.to_string(), bearing(person.home)]);
    }
    out.push_str(&grid.0);
    out.push_str("\nPerto do ferreiro ficam a bigorna e a forja da cidade, livres para usar.\n");
    out.push_str(&days(shard));

    out.push_str(&format!(
        "\n## Lojas\n\nCada loja repõe o estoque a cada {}. Os nomes são os que o jogo mostra \
         hoje.\n",
        time(vendors::RESTOCK_TICKS)
    ));
    for person in people.iter().filter(|person| !person.sells.is_empty()) {
        out.push_str(&format!("\n### {}\n\n", person.name));
        let mut grid = Grid::new(&["Mercadoria", "Preço em ouro", "Estoque"]);
        for ware in &person.sells {
            grid.row([
                item_name(&ware.item_type),
                ware.price.to_string(),
                ware.stock.to_string(),
            ]);
        }
        out.push_str(&grid.0);
    }

    out.push_str(
        "\n## Serviços\n\nQuase tudo o que não é loja se paga em pedras mágicas, que as criaturas \
         do Labirinto deixam.\n\n",
    );
    let mut grid = Grid::new(&["Serviço", "Quem", "Preço"]);
    let fees = (0..u16::from(STEPS) - 2).map(|earlier| temple_fee(earlier).to_string());
    let fees = fees.collect::<Vec<_>>().join(", ");
    let metals = &crate::Content::default_embedded().metals;
    let whole = metals.all().iter().map(|tier| {
        let fee = repair_fee(tier.props.max_integrity);
        format!("{} {fee}", tier.name)
    });
    for (service, whom, price) in [
        (
            "Recuperar uma queda no Templo",
            "sacerdote",
            format!("{fees} pedras: dobra a cada vez"),
        ),
        (
            "Tirar uma essência",
            "sacerdote",
            format!("{fees} pedras: dobra a cada vez, à parte das quedas"),
        ),
        (
            "Recuperar uma queda na estalagem",
            "estalajadeiro",
            format!(
                "de graça: {} por perto, sem se afastar",
                time(inn_temple::INN_REST_TICKS)
            ),
        ),
        (
            "Consertar metal",
            "ferreiro",
            format!(
                "1 pedra a cada {REPAIR_PER_STONE} pontos de desgaste (uma peça quase destruída: \
                 {})",
                whole.collect::<Vec<_>>().join(", ")
            ),
        ),
        (
            "Guardar um animal",
            "mestre do estábulo",
            format!("{} pedras, pelo tempo que for", stables::STABLE_FEE),
        ),
        (
            "Imposto da Coroa",
            "coletor da Coroa",
            format!(
                "{} pedras a cada {} ciclos do Labirinto em que você entrou",
                taxes::ANNUAL_TAX,
                taxes::YEAR_CYCLES
            ),
        ),
    ] {
        grid.row([service.to_string(), whom.to_string(), price]);
    }
    out.push_str(&grid.0);

    out.push_str("\n## Câmbio\n\nO cambista compra pedras mágicas pelo grau.\n\n");
    let mut grid = Grid::new(&["Grau da pedra", "Ouro por pedra"]);
    for grade in (uo_ecsr::GRADE_HIGHEST..=uo_ecsr::GRADE_LOWEST).rev() {
        if let Some(gold) = exchange::gold_for_grade(grade) {
            grid.row([grade.to_string(), gold.to_string()]);
        }
    }
    out.push_str(&grid.0);
    out
}

/// What a building is, as one looks for it.
const fn building_name(kind: BuildingKind) -> &'static str {
    match kind {
        BuildingKind::House => "casa",
        BuildingKind::Manor => "mansão",
        BuildingKind::Temple => "templo",
        BuildingKind::Bank => "banco",
        BuildingKind::Exchange => "casa de câmbio",
        BuildingKind::Guildhall => "sede da guilda dos exploradores",
        BuildingKind::TownHall => "paço da Coroa",
        BuildingKind::Library => "biblioteca",
        BuildingKind::Inn => "estalagem",
        BuildingKind::Stable => "estábulo",
        BuildingKind::Smithy => "ferraria",
        BuildingKind::Barracks => "quartel da guarda",
        BuildingKind::MageTower => "torre dos magos",
        BuildingKind::Lighthouse => "farol",
        BuildingKind::Theatre => "teatro",
        BuildingKind::Baths => "casa de banhos",
        BuildingKind::Warehouse => "armazém",
        BuildingKind::Armorer => "loja de armaduras",
        BuildingKind::Weaponsmith => "loja de armas",
        BuildingKind::Apothecary => "botica",
        BuildingKind::Provisioner => "loja de provisões",
        BuildingKind::Bakery => "padaria",
        BuildingKind::Tavern => "taverna",
        BuildingKind::Tailor => "alfaiataria",
        BuildingKind::Carpenter => "carpintaria",
    }
}

fn city() -> String {
    let content = crate::Content::default_embedded();
    let plaza = &content.plaza;
    let mut out = String::from(
        "\nEm volta da praça há uma cidade. Quem atende nos prédios faz o mesmo que a gente da \
         [praça](town.md) e ouve as mesmas [palavras](words.md). Onde fica cada prédio depende da \
         ilha de cada shard; a placa na porta diz o nome.\n\n",
    );
    let mut grid = Grid::new(&["Prédio", "Quem atende", "O que vende, em ouro"]);
    let mut nobody = Vec::new();
    for kind in BuildingKind::ALL {
        let Some((role, wares)) = townsfolk::served_in(plaza, kind) else {
            continue;
        };
        let Some(role) = role else {
            nobody.push(building_name(kind));
            continue;
        };
        let wares = wares.iter();
        let wares = wares.map(|ware| format!("{} {}", item_name(&ware.item_type), ware.price));
        grid.row([
            building_name(kind).to_string(),
            role_name(role).to_string(),
            wares.collect::<Vec<_>>().join(", "),
        ]);
    }
    out.push_str(&grid.0);
    if !nobody.is_empty() {
        out.push_str(&format!(
            "\nTêm gente, mas ainda não fazem nada por quem joga: {}.\n",
            nobody.join(", ")
        ));
    }
    out
}

// --- The Labyrinth -------------------------------------------------------------------------

fn labyrinth() -> String {
    let mut out = String::from(
        "\nEntra-se pelos portais da praça. Do 1º andar só se sai descendo ou quando ele fecha e \
         devolve todos à praça.\n\n## O relógio de um ciclo\n\nUm ciclo começa quando o portal \
         Azul abre. Quando o 1º andar fecha, começa o seguinte. `[labirinto` diz a hora.\n\n",
    );
    let mut grid = Grid::new(&["Depois do começo", "O que acontece"]);
    let mut hours = vec![
        (0, "o portal Azul abre"),
        (BLUE_CLOSES_TICKS, "o portal Azul fecha"),
        (RED_OPENS_TICKS, "o portal Vermelho abre"),
        (RED_CLOSES_TICKS, "o portal Vermelho fecha"),
        (DESCENT_OPENS_TICKS, "abrem as descidas para o 2º andar"),
        (
            FLOOR1_EXPULSION_TICKS,
            "o 1º andar fecha e devolve todos à praça",
        ),
        (
            FLOOR2_EXPULSION_TICKS,
            "o 2º andar fecha e devolve todos à praça",
        ),
    ];
    hours.sort_by_key(|&(at, _)| at);
    for (at, what) in hours {
        grid.row([time(at), what.to_string()]);
    }
    out.push_str(&grid.0);
    out.push_str("\nAs criaturas nascem com o ciclo. As que morrem só voltam no ciclo seguinte.\n");

    out.push_str(
        "\n## Níveis\n\nCada nível dá lugar para mais uma essência e mais poder da alma, que paga \
         o que se absorve e cada uso de um poder. A regra segue igual nos níveis seguintes.\n\n",
    );
    let mut grid = Grid::new(&["Nível", "Experiência", "Essências", "Poder da alma"]);
    for level in 1..=STEPS {
        grid.row([
            level.to_string(),
            xp_for_level(level).to_string(),
            level.to_string(),
            soul_power_for_level(level).to_string(),
        ]);
    }
    out.push_str(&grid.0);

    out.push_str("\n### O que dá experiência\n\n");
    let mut grid = Grid::new(&["Feito", "Experiência"]);
    let grades = [9, 8, 7].map(|grade| format!("{} no grau {grade}", feats::first_kill_xp(grade)));
    grid.row([
        "a primeira morte de cada espécie, pelo grau dela".to_string(),
        grades.join(", "),
    ]);
    grid.row([
        "voltar do primeiro ciclo".to_string(),
        Feat::FirstReturn.xp().to_string(),
    ]);
    let run = feats::UNFALLEN_CYCLES;
    grid.row([
        format!("cada {run} ciclos seguidos sem cair"),
        Feat::Unfallen(run).xp().to_string(),
    ]);
    for tens in 1..=3 {
        let kills = feats::SLAYER_KILLS.pow(tens);
        grid.row([
            format!("matar {kills} da mesma espécie"),
            Feat::Slayer(kills).xp().to_string(),
        ]);
    }
    out.push_str(&grid.0);
    out.push_str(
        "\nA morte conta inteira para cada um do grupo que feriu a criatura com as próprias mãos.\n",
    );

    out.push_str(&format!(
        "\n## Cair\n\n\
         - Um explorador aguenta {KNOCKOUT_CHARGES_DEFAULT} quedas. A seguinte é a morte de vez, \
         e a conta guarda o que ele descobriu.\n\
         - Quem cai fica desmaiado por {}, ou até alguém enfaixá-lo.\n\
         - Outro jogador pode executar quem está desmaiado: leva {} e gasta mais uma queda. Quem \
         foi executado não pode ser de novo por {}.\n\
         - O sacerdote e o estalajadeiro devolvem quedas: veja [os serviços](town.md).\n",
        time(DOWNED_TICKS),
        time(knockout::EXECUTE_CAST_TICKS),
        time(EXECUTE_COOLDOWN_TICKS)
    ));
    out
}

// --- Crafts --------------------------------------------------------------------------------

const fn craft_name(craft: Craft) -> &'static str {
    match craft {
        Craft::Carpentry => "Marcenaria",
        Craft::Blacksmithy => "Forja",
        Craft::Alchemy => "Alquimia",
    }
}

const fn gathering_name(resource: Resource) -> &'static str {
    match resource {
        Resource::Ore => "minerar",
        Resource::Wood => "cortar lenha",
    }
}

/// The tool a craft's menu opens with, among those a new character may start with.
fn starter_tool(opens: impl Fn(u16) -> bool) -> String {
    let tools = STARTER_TOOLS.iter().filter_map(|&(_, tool)| item(tool));
    let mut tools = tools.filter(|tool| opens(tool.graphic));
    tools.next().map(|tool| tool.name).unwrap_or_default()
}

fn crafting() -> String {
    let mut out = String::from(
        "\nUse a ferramenta com dois cliques. As skills vão de 0 a 100. Em cada receita, abaixo \
         do primeiro número você não pode tentar, e a partir do segundo nunca falha. Os nomes são \
         os que o jogo mostra hoje.\n\n## Colher\n\n",
    );
    let mut grid = Grid::new(&[
        "O que fazer",
        "Ferramenta",
        "Skill",
        "O que dá",
        "Cada lugar tem",
        "Enche de novo em",
    ]);
    for resource in [Resource::Ore, Resource::Wood] {
        let it = resource.definition();
        grid.row([
            gathering_name(resource).to_string(),
            starter_tool(|graphic| tool_of(graphic) == Some(resource)),
            skill_name(it.skill),
            format!("{} {}", it.per_harvest, it.name),
            format!("{} a {}", it.min_total, it.max_total),
            format!("{} a {}", time(it.min_respawn), time(it.max_respawn)),
        ]);
    }
    out.push_str(&grid.0);
    out.push_str(&format!(
        "\nCada tentativa leva {}.\n",
        time(HARVEST_DELAY_TICKS)
    ));

    let metals = &crate::Content::default_embedded().metals;
    let steel = metals.of(MetalTier::Steel);
    out.push_str(&format!(
        "\n## Metais\n\nMinério vira lingote numa forja a até {} tiles, com {}. O aço não se \
         minera: cada lingote dele leva {} de ferro e {} tora, e pede {} da mesma skill.\n\n\
         A forja faz qualquer receita em qualquer metal. O metal soma ao dano da arma, ou à \
         proteção da armadura, e diz quanto desgaste a peça aguenta.\n\n",
        smelting::FORGE_REACH,
        skill_name(smelting::SMELTING),
        metals.steel.iron,
        metals.steel.logs,
        skill_points(i16::try_from(steel.min_skill_tenths).unwrap_or(i16::MAX)),
    ));
    let mut grid = Grid::new(&[
        "Metal",
        "Skill para tentar",
        "Nunca falha",
        "Dano ou proteção",
        "Desgaste que aguenta",
    ]);
    for tier in metals.all() {
        let points = |tenths: u16| skill_points(i16::try_from(tenths).unwrap_or(i16::MAX));
        grid.row([
            tier.name.clone(),
            points(tier.min_skill_tenths),
            points(tier.max_skill_tenths),
            format!("+{}", material_damage_bonus(&tier.props, None)),
            tier.props.max_integrity.to_string(),
        ]);
    }
    out.push_str(&grid.0);

    let content = crate::Content::default_embedded();
    for craft in Craft::ALL {
        let book = content.recipes.of(craft);
        let tool = starter_tool(|graphic| Craft::of_tool(graphic) == Some(craft));
        out.push_str(&format!(
            "\n## {}\n\nSkill: {}. Ferramenta: {tool}. ",
            craft_name(craft),
            skill_name(book.skill)
        ));
        if craft.at_anvil() {
            out.push_str(&format!(
                "Precisa de uma bigorna e de uma forja a até {} tiles. ",
                blacksmithy::ANVIL_REACH
            ));
        }
        out.push_str(&format!(
            "Cada peça leva {}. Com a skill mínima, {}. Uma falha perde metade do material.\n\n",
            time(CRAFT_DELAY_TICKS),
            if craft.half_at_min() {
                "metade das tentativas dá certo"
            } else {
                "nenhuma tentativa dá certo"
            }
        ));
        let mut grid = Grid::new(&["Peça", "Pede", "Skill para tentar", "Nunca falha"]);
        for recipe in book.menu.iter().flat_map(|category| &category.recipes) {
            grid.row([
                recipe.item.name.clone(),
                format!("{} {}", recipe.units, item_name(&recipe.supply.item_type)),
                skill_points(recipe.min),
                skill_points(recipe.max),
            ]);
        }
        out.push_str(&grid.0);
    }

    out.push_str("\n### O que as poções da alquimia fazem\n\n");
    let draughts = content.recipes.of(Craft::Alchemy).menu.iter();
    for recipe in draughts.flat_map(|category| &category.recipes) {
        let does = match recipe.draught {
            Some(Draught::RestoresSoul(amount)) => {
                format!("devolve {amount} de poder da alma")
            }
            Some(Draught::ShieldsFromMiasma(ticks)) => {
                format!("protege do miasma por {}", time(ticks))
            }
            None => continue,
        };
        out.push_str(&format!("- **{}:** {does}.\n", recipe.item.name));
    }
    out
}

// --- Gear ----------------------------------------------------------------------------------

/// Where a piece of gear comes from.
#[derive(Default)]
struct Origin {
    /// Its price in gold in a shop.
    price: Option<u32>,
    /// The craft that makes it, and the least skill, in tenths, that may try.
    made: Option<(Craft, i16)>,
}

/// Every item type the shops sell and the crafts make, with where it comes from.
fn goods(people: &[NpcSpawn]) -> BTreeMap<String, Origin> {
    let mut goods: BTreeMap<String, Origin> = BTreeMap::new();
    for ware in people.iter().flat_map(|person| &person.sells) {
        goods.entry(ware.item_type.clone()).or_default().price = Some(ware.price);
    }
    let content = crate::Content::default_embedded();
    for craft in Craft::ALL {
        let menu = &content.recipes.of(craft).menu;
        let recipes = menu.iter().flat_map(|category| &category.recipes);
        for recipe in recipes {
            let made = Some((craft, recipe.min));
            goods.entry(recipe.item.item_type.clone()).or_default().made = made;
        }
    }
    goods
}

impl Origin {
    fn cells(&self) -> [String; 2] {
        [
            self.price
                .map_or_else(String::new, |gold| format!("{gold} de ouro")),
            self.made.map_or_else(String::new, |(craft, min)| {
                format!("{}, a partir de {}", craft_name(craft), skill_points(min))
            }),
        ]
    }
}

fn gear(people: &[NpcSpawn]) -> String {
    let goods = goods(people);
    let known = goods
        .iter()
        .filter_map(|(item_type, origin)| Some((item(item_type)?, origin)));

    const STAMINA: u16 = 100;
    let mut out = format!(
        "\nSão as peças de ferro. Em outro metal, some o que [Ofícios](crafting.md) diz. Os nomes \
         são os que o jogo mostra hoje.\n\n## Armas\n\nO dano é o da arma, antes de Táticas e \
         Força. O ritmo é com {STAMINA} de fôlego: cansado, você bate mais devagar.\n\n"
    );
    let mut grid = Grid::new(&["Arma", "Skill", "Dano", "Um golpe a cada", "Loja", "Ofício"]);
    let fists = (weapons::FISTS, "mãos nuas".to_string(), &Origin::default());
    let armed = known
        .clone()
        .filter_map(|(item, origin)| Some((weapons::weapon_of(item.graphic)?, item.name, origin)));
    let mut armed: Vec<_> = std::iter::once(fists).chain(armed).collect();
    armed.sort_by(|(a, a_name, _), (b, b_name, _)| {
        (a.skill, a.max_damage, a_name).cmp(&(b.skill, b.max_damage, b_name))
    });
    for (weapon, name, origin) in armed {
        let [price, made] = origin.cells();
        grid.row([
            name,
            skill_name(weapon.skill),
            format!("{} a {}", weapon.min_damage, weapon.max_damage),
            time(combat::swing_ticks(STAMINA, weapon.speed)),
            price,
            made,
        ]);
    }
    out.push_str(&grid.0);

    out.push_str(
        "\n## Armaduras\n\nCada golpe acerta um lugar do corpo, e a peça que o cobre tira do dano \
         entre metade e toda a sua proteção.\n\n",
    );
    let mut grid = Grid::new(&["Peça", "Proteção", "Loja", "Ofício"]);
    let worn =
        known.filter_map(|(it, origin)| Some((armor::rating_of(it.graphic)?, it.name, origin)));
    let mut worn: Vec<_> = worn.collect();
    worn.sort_by(|(a, a_name, _), (b, b_name, _)| (a, a_name).cmp(&(b, b_name)));
    for (rating, name, origin) in worn {
        let [price, made] = origin.cells();
        grid.row([name, rating.to_string(), price, made]);
    }
    out.push_str(&grid.0);
    out.push_str("\nEscudos ainda não param golpe nenhum.\n");
    out
}

// --- Staying alive -------------------------------------------------------------------------

/// The names of the poison levels, the weakest first.
pub(super) const POISONS: [&str; POISON_LEVEL_MAX as usize + 1] =
    ["fraco", "comum", "forte", "mortal", "letal"];

/// What drinking `potion` does. `None` for one nobody drinks to stay alive.
fn potion_does(potion: Potion) -> Option<String> {
    Some(match potion {
        Potion::Heal => {
            let (least, most) = food::HEAL_POTION_HITS;
            let wait = time(food::HEAL_POTION_DELAY_TICKS);
            format!("cura {least} a {most} de vida; espere {wait} até a próxima")
        }
        Potion::Refresh => format!("devolve {}% do fôlego", food::REFRESH_PERCENT),
        Potion::Cure(strength) => {
            let chances = (0..).zip(POISONS).map(|(level, name)| {
                let chance = food::cure_chance(strength, level);
                format!("{name} {chance}%")
            });
            let chances = chances.collect::<Vec<_>>().join(", ");
            format!("cura veneno, conforme a força dele: {chances}")
        }
        Potion::Poison(_) => return None,
    })
}

fn survival() -> String {
    let mut out = String::from("\n## Ataduras\n\n");
    let mut grid = Grid::new(&["Em quem", "Quanto demora"]);
    for (whom, on_self, dex) in [
        ("em você, com Destreza 50", true, 50),
        ("em você, com Destreza 100", true, 100),
        ("em outro, com Destreza 50", false, 50),
        ("em outro, com Destreza 100", false, 100),
    ] {
        let ticks = healing::delay_ticks(on_self, dex);
        grid.row([whom.to_string(), time(ticks)]);
    }
    out.push_str(&grid.0);
    out.push_str(&format!(
        "\n{} decide se dá certo, e ela e {} quanto cura. Em animais e monstros, são {} e {}. Com \
         as duas a partir de {}, a atadura também pode curar veneno. Ela levanta quem desmaiou. \
         Fique a até {} tile do paciente.\n",
        skill_name(healing::HEALING),
        skill_name(healing::ANATOMY),
        skill_name(healing::VETERINARY),
        skill_name(healing::ANIMAL_LORE),
        skill_points(i16::try_from(healing::CURE_SKILL).unwrap_or(i16::MAX)),
        healing::BANDAGE_RANGE
    ));

    out.push_str("\n## Poções\n\nÉ preciso uma mão livre.\n\n");
    let mut grid = Grid::new(&["Poção", "O que faz"]);
    for item_type in [
        "HealPotion",
        "RefreshPotion",
        "CurePotion",
        "GreaterCurePotion",
    ] {
        let Some(bottle) = item(item_type) else {
            continue;
        };
        let potion = food::potion_of(bottle.graphic, item_type);
        if let Some(does) = potion.and_then(potion_does) {
            grid.row([bottle.name, does]);
        }
    }
    out.push_str(&grid.0);
    out.push_str("\nAs da alquimia estão em [Ofícios](crafting.md).\n");

    out.push_str(&format!(
        "\n## Comida\n\nVocê está cheio com {HUNGER_MAX} e perde 1 a cada {} no mundo. Comer \
         também devolve um pouco de fôlego.\n\n",
        time(food::HUNGER_DECAY_TICKS)
    ));
    let mut grid = Grid::new(&["Comida", "Enche"]);
    for item_type in ["Apple", "BreadLoaf", "CookedBird"] {
        if let Some(food) = item(item_type)
            && let Some(fill) = food::food_fill(food.graphic)
        {
            grid.row([food.name, fill.to_string()]);
        }
    }
    out.push_str(&grid.0);

    out.push_str(&format!(
        "\n## O que volta com o tempo\n\n\
         - **Vida:** 1 a cada {}.\n\
         - **Fôlego:** 1 a cada {}.\n\
         - **Mana:** 1 a cada {} ou menos: Inteligência e {} apressam.\n",
        time(regen::HITS_PERIOD),
        time(regen::STAM_PERIOD),
        time(regen::MANA_PERIOD_MAX),
        skill_name(regen::MEDITATION),
    ));

    out.push_str(
        "\n## Peso\n\nPassou do que aguenta, cada passo custa fôlego, e o dobro correndo.\n\n",
    );
    let mut grid = Grid::new(&["Força", "Aguenta, em stones"]);
    for strength in [25, 50, 75, 100] {
        grid.row([
            strength.to_string(),
            weight::weight_max(strength).to_string(),
        ]);
    }
    out.push_str(&grid.0);
    out.push_str(&format!(
        "\nA mochila leva no máximo {} stones, e a de um animal de carga, {}.\n",
        weight::BACKPACK_MAX_WEIGHT,
        crate::packs::PACK_MAX_WEIGHT
    ));
    out
}
