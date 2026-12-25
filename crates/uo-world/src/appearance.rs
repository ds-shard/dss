//! What a new character looks like (RFC-0013).
//!
//! The creation screen sends a body, hues, hair, stats and clothes colors, and the shard settles
//! each one against its rules here: a choice the shard does not allow is clipped or dropped, so
//! a tampered client can still only make a character the real screen could have made. The
//! result goes into the logged [`GameCommand::CreateCharacter`](uo_ecsr::GameCommand), so a
//! replay builds the same character.

use uo_ecsr::{CharacterLook, Stats, WornLook};
use uo_protocol::{CharacterCreation, LoginPopup};
use uo_types::{Layer, SKILL_COUNT, skill_ids};

use crate::containers::BACKPACK;

/// Shortest character name.
pub(crate) const MIN_NAME_LEN: usize = 2;
/// Longest character name.
pub(crate) const MAX_NAME_LEN: usize = 16;
/// Most words in a character name.
const MAX_NAME_WORDS: usize = 3;

/// Shirt graphic every human and elf starts in.
const SHIRT: u16 = 0x1517;
/// Long pants for men.
const LONG_PANTS: u16 = 0x1539;
/// Skirt for women.
const SKIRT: u16 = 0x1516;

/// The weapon a new character starts with for each fighting skill, in the order that breaks a
/// tie: one-handed swords get a katana, maces a club, daggers a kryss (ModernUO's starting
/// weapons, RFC-0023 §7, for the screen's Swordsmanship, Mace Fighting and Fencing, RFC-0046).
const STARTER_WEAPONS: [(u16, u16); 3] = [
    (skill_ids::ESPADAS_1M, 0x13FF),
    (skill_ids::MACAS, 0x13B4),
    (skill_ids::ADAGAS, 0x1401),
];

/// The races the creation screen offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Race {
    Human,
    Elf,
    Gargoyle,
}

/// The size a body of each race has, as a percentage (RFC-0041 §1). A body of no race is of
/// the default size.
pub(crate) const fn racial_size(body: u16) -> u16 {
    match body {
        0x025D | 0x025E => 95,
        0x029A | 0x029B => 120,
        _ => uo_types::BODY_SCALE_DEFAULT,
    }
}

/// Settles a creation request into a look the shard allows.
pub(crate) fn settle_look(request: &CharacterCreation) -> CharacterLook {
    let (race, female) = race_and_sex(request.gender_race);
    let body = match (race, female) {
        (Race::Human, false) => 0x0190,
        (Race::Human, true) => 0x0191,
        (Race::Elf, false) => 0x025D,
        (Race::Elf, true) => 0x025E,
        (Race::Gargoyle, false) => 0x029A,
        (Race::Gargoyle, true) => 0x029B,
    };
    let hue = skin_hue(race, request.skin_hue) | 0x8000;

    let mut worn = Vec::new();
    if allows_hair(race, female, request.hair_graphic) && request.hair_graphic != 0 {
        worn.push(WornLook {
            layer: Layer::Hair,
            graphic: request.hair_graphic,
            hue: hair_hue(race, request.hair_hue),
        });
    }
    if allows_beard(race, female, request.beard_graphic) && request.beard_graphic != 0 {
        worn.push(WornLook {
            layer: Layer::FacialHair,
            graphic: request.beard_graphic,
            hue: hair_hue(race, request.beard_hue),
        });
    }
    let skills = settle_skills(request);
    if race != Race::Gargoyle {
        worn.push(WornLook {
            layer: Layer::Shirt,
            graphic: SHIRT,
            hue: dyed_hue(request.shirt_hue),
        });
        worn.push(if female {
            WornLook {
                layer: Layer::OuterLegs,
                graphic: SKIRT,
                hue: dyed_hue(request.pants_hue),
            }
        } else {
            WornLook {
                layer: Layer::Pants,
                graphic: LONG_PANTS,
                hue: dyed_hue(request.pants_hue),
            }
        });
        if let Some(graphic) = starter_weapon(&skills) {
            worn.push(WornLook {
                layer: Layer::OneHanded,
                graphic,
                hue: 0,
            });
        }
    }
    // Every race starts with a backpack, the container its belongings go in.
    worn.push(WornLook {
        layer: Layer::Backpack,
        graphic: BACKPACK,
        hue: 0,
    });

    CharacterLook {
        body,
        hue,
        stats: settle_stats(request),
        worn,
        skills,
    }
}

/// The weapon for the fighting skill a new character starts highest in, if it starts with any
/// of Swordsmanship, Mace Fighting or Fencing. Gargoyles wait for their own weapons.
fn starter_weapon(skills: &[(u16, u16)]) -> Option<u16> {
    let mut best: Option<(u16, u16)> = None;
    for &(skill, graphic) in &STARTER_WEAPONS {
        let Some(&(_, base)) = skills.iter().find(|&&(id, _)| id == skill) else {
            continue;
        };
        if best.is_none_or(|(highest, _)| base > highest) {
            best = Some((base, graphic));
        }
    }
    best.map(|(_, graphic)| graphic)
}

/// Highest value one starting skill may take on the creation screen.
const MAX_STARTING_SKILL: u8 = 50;

/// The starting skills asked for, as `(skill id, base in tenths)` without the zero ones, when
/// they are ones the screen could have sent: each at most 50, no skill twice, adding up to 100
/// (three-skill screens) or 120 (four-skill screens), as ModernUO checks them. Otherwise none
/// (RFC-0015). The screen names the classic skills, so each becomes the catalog skill it stands
/// for, and one the catalog has no stand-in for is left out (RFC-0046).
fn settle_skills(request: &CharacterCreation) -> Vec<(u16, u16)> {
    let chosen: Vec<(u8, u8)> = request
        .skills
        .iter()
        .copied()
        .filter(|&(_, value)| value > 0)
        .collect();
    let in_range = chosen
        .iter()
        .all(|&(skill, value)| usize::from(skill) < SKILL_COUNT && value <= MAX_STARTING_SKILL);
    let mut ids: Vec<u8> = chosen.iter().map(|&(skill, _)| skill).collect();
    ids.sort_unstable();
    let distinct = ids.windows(2).all(|pair| pair[0] != pair[1]);
    let total: u16 = chosen.iter().map(|&(_, value)| u16::from(value)).sum();
    if !(in_range && distinct && (total == 100 || total == 120)) {
        return Vec::new();
    }
    chosen
        .into_iter()
        .filter_map(|(skill, value)| {
            skill_ids::from_legacy(skill).map(|id| (id, u16::from(value) * 10))
        })
        .collect()
}

/// Reads the race and sex the screen packs into one byte. The clients the shard serves (from
/// `7.0.18.0`, RFC-0036) count humans as `0..4` and the other races in pairs after them.
fn race_and_sex(gender_race: u8) -> (Race, bool) {
    let female = gender_race % 2 == 1;
    let index = if gender_race < 4 {
        0
    } else {
        gender_race / 2 - 1
    };
    let race = match index {
        1 => Race::Elf,
        2 => Race::Gargoyle,
        _ => Race::Human,
    };
    (race, female)
}

/// The stats asked for when they add up to what the screen hands out, otherwise 10 each.
fn settle_stats(request: &CharacterCreation) -> Stats {
    let stats = [request.strength, request.dexterity, request.intelligence];
    // The screen hands out 90 points with four skills and 80 with three.
    let total = if request.skills.len() >= 4 { 90 } else { 80 };
    let fair = stats.iter().all(|s| (10..=60).contains(s))
        && stats.iter().map(|&s| u16::from(s)).sum::<u16>() == total;
    if fair {
        Stats {
            str_val: request.strength.into(),
            dex_val: request.dexterity.into(),
            int_val: request.intelligence.into(),
        }
    } else {
        Stats {
            str_val: 10,
            dex_val: 10,
            int_val: 10,
        }
    }
}

const ELF_SKIN_HUES: [u16; 32] = [
    0x0BF, 0x24D, 0x24E, 0x24F, 0x353, 0x361, 0x367, 0x374, 0x375, 0x376, 0x381, 0x382, 0x383,
    0x384, 0x385, 0x389, 0x3DE, 0x3E5, 0x3E6, 0x3E8, 0x3E9, 0x430, 0x4A7, 0x4DE, 0x51D, 0x53F,
    0x579, 0x76B, 0x76C, 0x76D, 0x835, 0x903,
];

const ELF_HAIR_HUES: [u16; 51] = [
    0x034, 0x035, 0x036, 0x037, 0x038, 0x039, 0x058, 0x08E, 0x08F, 0x090, 0x091, 0x092, 0x101,
    0x159, 0x15A, 0x15B, 0x15C, 0x15D, 0x15E, 0x128, 0x12F, 0x1BD, 0x1E4, 0x1F3, 0x207, 0x211,
    0x239, 0x251, 0x26C, 0x2C3, 0x2C9, 0x31D, 0x31E, 0x31F, 0x320, 0x321, 0x322, 0x323, 0x324,
    0x325, 0x326, 0x369, 0x386, 0x387, 0x388, 0x389, 0x38A, 0x59D, 0x6B8, 0x725, 0x853,
];

const GARGOYLE_HORN_HUES: [u16; 15] = [
    0x709, 0x70B, 0x70D, 0x70F, 0x711, 0x763, 0x765, 0x768, 0x76B, 0x6F3, 0x6F1, 0x6EF, 0x6E4,
    0x6E2, 0x6E0,
];

/// `hue` when it is in `allowed`, otherwise the first allowed hue.
fn pick(allowed: &[u16], hue: u16) -> u16 {
    if allowed.contains(&hue) {
        hue
    } else {
        allowed[0]
    }
}

fn skin_hue(race: Race, requested: u16) -> u16 {
    let hue = requested & 0x3FFF;
    match race {
        Race::Human => hue.clamp(1002, 1058),
        Race::Elf => pick(&ELF_SKIN_HUES, hue),
        Race::Gargoyle => hue.clamp(1755, 1779),
    }
}

fn hair_hue(race: Race, requested: u16) -> u16 {
    let hue = requested & 0x3FFF;
    match race {
        Race::Human => hue.clamp(1102, 1149),
        Race::Elf => pick(&ELF_HAIR_HUES, hue),
        Race::Gargoyle => pick(&GARGOYLE_HORN_HUES, hue),
    }
}

/// A dye hue for clothes.
fn dyed_hue(requested: u16) -> u16 {
    (requested & 0x3FFF).clamp(2, 1001)
}

/// Whether `graphic` is hair (or horns) the race and sex may start with; `0` is bald.
fn allows_hair(race: Race, female: bool, graphic: u16) -> bool {
    if graphic == 0 {
        return true;
    }
    match race {
        Race::Human => {
            let banned = if female { 0x2048 } else { 0x2046 };
            graphic != banned && matches!(graphic, 0x203B..=0x203D | 0x2044..=0x204A)
        }
        Race::Elf => {
            let banned: [u16; 2] = if female {
                [0x2FCD, 0x2FBF]
            } else {
                [0x2FCC, 0x2FD0]
            };
            !banned.contains(&graphic) && matches!(graphic, 0x2FBF..=0x2FC2 | 0x2FCC..=0x2FD1)
        }
        Race::Gargoyle => {
            if female {
                matches!(
                    graphic,
                    0x4261 | 0x4262 | 0x4273..=0x4275 | 0x42B0 | 0x42B1 | 0x42AA | 0x42AB
                )
            } else {
                matches!(graphic, 0x4258..=0x425F)
            }
        }
    }
}

/// Whether `graphic` is a beard (or facial horns) the race and sex may start with; `0` is none.
fn allows_beard(race: Race, female: bool, graphic: u16) -> bool {
    if graphic == 0 {
        return true;
    }
    if female {
        return false;
    }
    match race {
        Race::Human => matches!(graphic, 0x203E..=0x2041 | 0x204B..=0x204D),
        Race::Elf => false,
        Race::Gargoyle => matches!(graphic, 0x42AD..=0x42B0),
    }
}

/// The name as the shard keeps it: trimmed, with single spaces between words.
pub(crate) fn tidy_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Why a tidied name cannot be used, as the popup the client shows; `None` when it can.
pub(crate) fn name_refusal(name: &str) -> Option<LoginPopup> {
    let fits = (MIN_NAME_LEN..=MAX_NAME_LEN).contains(&name.len())
        && name.split(' ').count() <= MAX_NAME_WORDS
        && name.chars().all(|c| c.is_ascii_alphabetic() || c == ' ');
    (!fits).then_some(LoginPopup::NameInvalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> CharacterCreation {
        CharacterCreation {
            name: "Ann".to_string(),
            strength: 60,
            dexterity: 20,
            intelligence: 10,
            skills: vec![(1, 50), (2, 50), (3, 0), (4, 0)],
            gender_race: 3,
            skin_hue: 1010,
            hair_graphic: 0x203C,
            hair_hue: 1110,
            beard_graphic: 0x203E,
            beard_hue: 1110,
            shirt_hue: 0x0021,
            pants_hue: 0x0022,
            ..CharacterCreation::default()
        }
    }

    #[test]
    fn a_fighter_starts_with_the_weapon_of_its_best_fighting_skill() {
        let weapon = |skills: Vec<(u8, u8)>| {
            let look = settle_look(&CharacterCreation {
                skills,
                ..request()
            });
            look.worn
                .iter()
                .find(|w| w.layer == Layer::OneHanded)
                .map(|w| w.graphic)
        };
        assert_eq!(weapon(vec![(40, 50), (1, 50)]), Some(0x13FF), "katana");
        assert_eq!(
            weapon(vec![(41, 30), (42, 40), (1, 30)]),
            Some(0x1401),
            "kryss"
        );
        assert_eq!(
            weapon(vec![(41, 50), (40, 50)]),
            Some(0x13FF),
            "a tie goes to swords"
        );
        assert_eq!(weapon(vec![(41, 50), (1, 50)]), Some(0x13B4), "club");
        assert_eq!(weapon(vec![(1, 50), (2, 50)]), None, "no fighting skill");
        assert_eq!(
            weapon(vec![(40, 50), (40, 50)]),
            None,
            "a refused skill list"
        );
    }

    #[test]
    fn each_starter_weapon_fights_with_its_skill() {
        for (skill, graphic) in STARTER_WEAPONS {
            assert_eq!(
                crate::weapons::weapon_of(graphic).map(|w| w.skill),
                Some(skill),
                "{graphic:#06X}"
            );
        }
    }

    #[test]
    fn a_woman_keeps_her_choices_but_never_a_beard() {
        let look = settle_look(&request());
        assert_eq!(look.body, 0x0191);
        assert_eq!(look.hue, 1010 | 0x8000);
        assert_eq!(
            look.stats,
            Stats {
                str_val: 60,
                dex_val: 20,
                int_val: 10
            }
        );
        assert_eq!(
            look.worn,
            [
                WornLook {
                    layer: Layer::Hair,
                    graphic: 0x203C,
                    hue: 1110
                },
                WornLook {
                    layer: Layer::Shirt,
                    graphic: SHIRT,
                    hue: 0x21
                },
                WornLook {
                    layer: Layer::OuterLegs,
                    graphic: SKIRT,
                    hue: 0x22
                },
                WornLook {
                    layer: Layer::Backpack,
                    graphic: BACKPACK,
                    hue: 0
                },
            ]
        );
    }

    #[test]
    fn out_of_range_choices_are_clipped_or_dropped() {
        let mut asked = request();
        asked.gender_race = 2; // a man
        asked.skin_hue = 5;
        asked.hair_graphic = 0x2046; // receding hair is for women only
        asked.beard_hue = 0x4000 | 2000;
        asked.pants_hue = 0;
        asked.strength = 61;
        let look = settle_look(&asked);
        assert_eq!(look.body, 0x0190);
        assert_eq!(look.hue, 1002 | 0x8000);
        assert_eq!(look.stats.str_val, 10, "an unfair spread gets 10 each");
        assert_eq!(
            look.worn,
            [
                WornLook {
                    layer: Layer::FacialHair,
                    graphic: 0x203E,
                    hue: 1149
                },
                WornLook {
                    layer: Layer::Shirt,
                    graphic: SHIRT,
                    hue: 0x21
                },
                WornLook {
                    layer: Layer::Pants,
                    graphic: LONG_PANTS,
                    hue: 2
                },
                WornLook {
                    layer: Layer::Backpack,
                    graphic: BACKPACK,
                    hue: 0
                },
            ]
        );
    }

    #[test]
    fn starting_skills_are_kept_only_when_the_screen_could_send_them() {
        let skills = |skills: Vec<(u8, u8)>| {
            settle_skills(&CharacterCreation {
                skills,
                ..request()
            })
        };
        let (anatomy, lore) = (skill_ids::DIAGNOSTICO_MEDICO, skill_ids::BESTIARIO_FERAS);
        assert_eq!(
            skills(vec![(1, 50), (2, 50), (3, 0), (4, 0)]),
            [(anatomy, 500), (lore, 500)]
        );
        // Magery (25) has no catalog skill yet, so it is left out.
        assert_eq!(
            skills(vec![(0, 50), (25, 30), (43, 40)]),
            [
                (skill_ids::ALQUIMIA_AGUA_MAGICA, 500),
                (skill_ids::BRIGA, 400)
            ]
        );
        // Neither has Item Identification (3) nor Arms Lore (4).
        assert_eq!(
            skills(vec![(1, 50), (2, 30), (3, 30), (4, 10)]),
            [(anatomy, 500), (lore, 300)]
        );
        // A skill past 50, the same skill twice, an unknown skill or a wrong total gives none.
        assert!(skills(vec![(1, 60), (2, 40), (3, 0), (4, 0)]).is_empty());
        assert!(skills(vec![(1, 50), (1, 50), (3, 0), (4, 0)]).is_empty());
        assert!(skills(vec![(58, 50), (2, 50), (3, 0), (4, 0)]).is_empty());
        assert!(skills(vec![(1, 50), (2, 40), (3, 0), (4, 0)]).is_empty());
        assert!(skills(Vec::new()).is_empty());
        // A zero skill may repeat another's id, as the screen leaves unused slots at zero.
        assert_eq!(
            skills(vec![(1, 50), (2, 50), (1, 0)]),
            [(anatomy, 500), (lore, 500)]
        );
    }

    #[test]
    fn humans_take_0_to_3_and_the_other_races_follow_in_pairs() {
        let mut asked = request();
        asked.gender_race = 4; // male elf
        assert_eq!(settle_look(&asked).body, 0x025D);
        asked.gender_race = 7; // female gargoyle, with no clothes
        let gargoyle = settle_look(&asked);
        assert_eq!(gargoyle.body, 0x029B);
        assert_eq!(
            gargoyle.worn,
            [WornLook {
                layer: Layer::Backpack,
                graphic: BACKPACK,
                hue: 0
            }],
            "human hair is not a horn, and gargoyles wear no human clothes"
        );
    }

    #[test]
    fn names_are_tidied_and_checked() {
        assert_eq!(tidy_name("  Ann   the  Bold "), "Ann the Bold");
        assert_eq!(name_refusal("Ann the Bold"), None);
        for bad in ["A", "Seventeen Letters", "Ann1", "Ann of the Hill", "Zoë"] {
            assert_eq!(name_refusal(bad), Some(LoginPopup::NameInvalid), "{bad}");
        }
    }
}
