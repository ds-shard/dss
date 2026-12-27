//! What the people of the city know of its plan (RFC-0040 §4): which room somebody stands in,
//! where the nearest bakery is, and whose bedroom a stranger just walked into.
//!
//! All of it is read off the plan the city was built from (`uo_data::rafdonia`), by rules alone.
//! Nothing here is saved, and no model is asked.

use std::collections::BTreeMap;

use uo_data::rafdonia::{Building, BuildingKind, RoomUse, STOREY};
use uo_types::{Facet, Point3D, Serial};

use crate::npcs;
use crate::routines::way;
use crate::state::ShardState;
use crate::words::{plain, says_one_of};

/// The facet the city stands on.
const CITY: Facet = Facet::Felucca;
/// Ticks between two looks at who stands where it should not: a second.
const LOOK_TICKS: u64 = 20;
/// How near somebody notices who comes into a private room of theirs, in tiles.
const NOTICES: u16 = 10;
/// Ticks a stranger is given to leave before it is told again.
const PATIENCE: u64 = 300;

/// A room of the city.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InRoom<'a> {
    pub(crate) building: &'a Building,
    storey: u8,
    room: u8,
    usage: RoomUse,
}

impl InRoom<'_> {
    /// What one says of who is in it.
    const fn inside(&self) -> &'static str {
        match self.usage {
            RoomUse::Hall if self.building.kind.is_home() => "na sala",
            RoomUse::Hall => "no salão",
            RoomUse::Shop => "na loja",
            RoomUse::Bedroom => "no quarto",
            RoomUse::Kitchen => "na cozinha",
            RoomUse::Study => "no escritório",
            RoomUse::Store => "no depósito",
            RoomUse::Workroom => "na oficina",
            RoomUse::ChangingRoom => "no vestiário",
        }
    }

    /// Where in the building it is, as one says it.
    pub(crate) fn told(&self) -> String {
        let room = self.inside();
        match self.storey {
            0 => room.to_string(),
            _ => format!("{room}, lá em cima"),
        }
    }

    /// Whether only who lives or works there goes in. An inn lets its rooms.
    fn is_private(&self) -> bool {
        self.usage.is_private()
            && !matches!(self.building.kind, BuildingKind::Inn | BuildingKind::Baths)
    }
}

/// A stranger in a private room, since it was told to leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Intrusion {
    /// The door of the building, and the storey and the number of the room.
    place: ((u16, u16), u8, u8),
    /// When it is told again; `None` once it was told twice.
    again: Option<u64>,
}

/// Every stranger who was told to leave a room it still is in.
pub(crate) type Intrusions = BTreeMap<Serial, Intrusion>;

/// What one asks for a building of `kind` by, without accents, and what it is called with its
/// article. `None` for a home, which is asked for by its owner.
const fn called(kind: BuildingKind) -> Option<(&'static [&'static str], &'static str)> {
    use BuildingKind as Kind;
    Some(match kind {
        Kind::House | Kind::Manor => return None,
        Kind::Temple => (&["templo", "capela", "igreja", "temple"], "O templo"),
        Kind::Bank => (&["banco", "bank"], "O banco"),
        Kind::Exchange => (&["cambio", "exchange"], "A casa de câmbio"),
        Kind::Guildhall => (&["guilda", "guild"], "A guilda"),
        Kind::TownHall => (&["paco", "prefeitura", "palacio"], "O paço"),
        Kind::Library => (&["biblioteca", "library"], "A biblioteca"),
        Kind::Inn => (
            &["estalagem", "pousada", "hospedaria", "inn"],
            "A estalagem",
        ),
        Kind::Stable => (&["cocheira", "estabulo", "stable"], "A cocheira"),
        Kind::Smithy => (&["forja", "ferraria", "smithy", "forge"], "A forja"),
        Kind::Barracks => (&["quartel", "forte", "barracks"], "O quartel"),
        Kind::MageTower => (&["torre", "tower"], "A torre dos magos"),
        Kind::Lighthouse => (&["farol", "lighthouse"], "O farol"),
        Kind::Theatre => (&["teatro", "theatre"], "O teatro"),
        Kind::Baths => (&["termas", "banhos", "banho", "baths"], "A casa de banhos"),
        Kind::Warehouse => (&["armazem", "trapiche", "warehouse"], "O armazém"),
        Kind::Armorer => (&["armaduras", "armadura", "armor"], "A loja de armaduras"),
        Kind::Weaponsmith => (&["armas", "arma", "weapons"], "A loja de armas"),
        Kind::Apothecary => (&["botica", "farmacia", "pocoes", "apothecary"], "A botica"),
        Kind::Provisioner => (
            &["mantimentos", "provisoes", "mercearia"],
            "A loja de mantimentos",
        ),
        Kind::Bakery => (&["padaria", "pao", "bakery"], "A padaria"),
        Kind::Tavern => (&["taverna", "taberna", "bar", "tavern"], "A taverna"),
        Kind::Tailor => (
            &["alfaiataria", "roupas", "roupa", "tailor"],
            "A alfaiataria",
        ),
        Kind::Carpenter => (&["marcenaria", "carpintaria", "carpenter"], "A marcenaria"),
    })
}

/// How far it is, as one says it: by the ten paces.
fn paces(from: Point3D, to: Point3D) -> String {
    match (from.chebyshev_distance(to) + 5) / 10 * 10 {
        0 => "a poucos passos".to_string(),
        far => format!("a uns {far} passos"),
    }
}

/// The tile before the door of `building`.
const fn door(building: &Building) -> Point3D {
    Point3D::new(building.door.0, building.door.1, 0)
}

/// Where `building`, that goes by `what`, is from `from`, as one says it.
fn tell(what: &str, building: &Building, from: Point3D) -> String {
    if is_within(building, from) {
        return format!("{what} é aqui mesmo.");
    }
    let to = door(building);
    format!("{what} fica {}, {}.", way(from, to), paces(from, to))
}

/// Whether `at` lies within the walls of `building`.
fn is_within(building: &Building, at: Point3D) -> bool {
    let (west, north, east, south) = building.bounds;
    (west..=east).contains(&at.x) && (north..=south).contains(&at.y)
}

impl ShardState {
    /// The room of the city that `at` is in.
    pub(crate) fn room_of(&self, facet: Facet, at: Point3D) -> Option<InRoom<'_>> {
        let island = self.config.rafdonia.as_deref().filter(|_| facet == CITY)?;
        let mut buildings = island.buildings().iter();
        let building = buildings.find(|it| is_within(it, at))?;
        // Half way up the stairs is still below.
        let storey = u8::try_from(at.z.div_euclid(STOREY)).ok()?;
        let plan = building.storeys().nth(usize::from(storey))?;
        let room = plan.room_at(at.x, at.y)?;
        let usage = plan.rooms.iter().find(|it| it.id == room)?.usage;
        Some(InRoom {
            building,
            storey,
            room,
            usage,
        })
    }

    /// What somebody who knows the city answers, at `from`, when `text` asks for one building of
    /// it: by its own name, or by the full name of whose home it is. `None` when it asks for none.
    pub(crate) fn way_to_named(&self, from: (Facet, Point3D), text: &str) -> Option<String> {
        let asked = plain(text);
        let named = |it: &Building| {
            let name = it.name.as_deref();
            name.is_some_and(|name| asked.contains(&plain(name)))
        };
        if let Some(it) = self.nearest(from, named) {
            return Some(tell(it.name.as_deref()?, it, from.1));
        }
        let theirs = |it: &Building| {
            let mut names = it.owner.name.split_whitespace();
            it.kind.is_home() && names.all(|name| says_one_of(text, &[&plain(name)]))
        };
        let it = self.nearest(from, theirs)?;
        Some(tell(&format!("A casa de {}", it.owner.name), it, from.1))
    }

    /// The same, when `text` asks for a kind of building: the nearest.
    pub(crate) fn way_to_a(&self, from: (Facet, Point3D), text: &str) -> Option<String> {
        let asked =
            |it: &Building| called(it.kind).is_some_and(|(forms, _)| says_one_of(text, forms));
        let it = self.nearest(from, asked)?;
        let (_, what) = called(it.kind)?;
        let what = format!("{what} mais perto, {},", it.name.as_deref()?);
        Some(tell(&what, it, from.1))
    }

    /// The building with the nearest door of those that are `asked` for.
    fn nearest(
        &self,
        (facet, from): (Facet, Point3D),
        asked: impl Fn(&Building) -> bool,
    ) -> Option<&Building> {
        let island = self.config.rafdonia.as_deref().filter(|_| facet == CITY)?;
        let those = island.buildings().iter().filter(|it| asked(it));
        those.min_by_key(|it| door(it).chebyshev_distance(from))
    }

    /// Whoever is at home, awake and near says so to a player who comes into a private room of
    /// theirs, and once more if it stays.
    pub(crate) async fn run_intrusions(&mut self) {
        if !self.tick.is_multiple_of(LOOK_TICKS) || self.config.rafdonia.is_none() {
            return;
        }
        let players: Vec<Serial> = self.serial_to_session.keys().copied().collect();
        self.intrusions.retain(|who, _| players.contains(who));
        for player in players {
            let Some((facet, at)) = self.world.entity_placement(player) else {
                continue;
            };
            let room = self.room_of(facet, at).filter(InRoom::is_private);
            let place = room.map(|it| (it.building.door, it.storey, it.room));
            let owner = room.and_then(|it| self.owner_near(it.building, (facet, at)));
            let told = self.intrusions.get(&player).copied();
            let told = told.filter(|it| Some(it.place) == place);
            let (Some(place), Some(owner), Some(room)) = (place, owner, room) else {
                if told.is_none() {
                    self.intrusions.remove(&player);
                }
                continue;
            };
            let line = match told {
                None => format!("O que faz {}? Aqui só entra quem é de casa.", room.inside()),
                Some(Intrusion {
                    again: Some(at), ..
                }) if at <= self.tick => "Já pedi: saia daqui!".to_string(),
                Some(_) => continue,
            };
            let again = told.is_none().then_some(self.tick + PATIENCE);
            self.intrusions.insert(player, Intrusion { place, again });
            self.say_aloud(owner, &line).await;
        }
    }

    /// Whoever keeps `building` or lives there, if it is in it, awake and near enough to `at` to
    /// notice somebody there.
    fn owner_near(&self, building: &Building, (facet, at): (Facet, Point3D)) -> Option<Serial> {
        let near = self.world.mobiles_in_range(facet, at, NOTICES).into_iter();
        near.filter(|&other| self.is_awake_somebody(other))
            .find(|&other| {
                let theirs = npcs::rule_of(&self.world, &self.config.npcs, other)
                    .is_some_and(|rule| is_within(building, rule.home));
                let me = self.world.mobile_snapshot(other);
                theirs && me.is_ok_and(|me| is_within(building, me.pos))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No two kinds of buildings answer to one word, and every word is as it is compared.
    #[test]
    fn a_word_asks_for_one_kind_of_building() {
        let mut taken = BTreeMap::new();
        for &kind in &BuildingKind::ALL {
            assert_eq!(called(kind).is_none(), kind.is_home());
            for &form in called(kind).map_or(&[][..], |(forms, _)| forms) {
                assert_eq!(plain(form), form);
                assert_eq!(taken.insert(form, kind), None, "{form}");
            }
        }
    }

    #[test]
    fn distances_are_told_by_the_ten() {
        let from = Point3D::new(100, 100, 0);
        let told = [3, 12, 86].map(|far| paces(from, Point3D::new(100 + far, 100, 0)));
        assert_eq!(
            told,
            ["a poucos passos", "a uns 10 passos", "a uns 90 passos"]
        );
    }
}
