//! Buckets of water (#640): filled where there is water, and thrown on what burns.
//!
//! Double-clicking an empty bucket the player carries asks for a target (`0x6C`, ground allowed).
//! Picking water within [`FILL_REACH`] tiles fills it. What water is goes by the tile and by no list
//! of places: land or a static that the client's own tile data calls wet (rivers, canals, the sea,
//! troughs), or a piece of a fountain, which that data does not. It never runs dry.
//!
//! Double-clicking a full one asks where to throw it: a tile, a thing or somebody within
//! [`THROW_REACH`] tiles and in sight. The water is an `ApplyStimulus` of `Moisture` over
//! [`SPLASH`] tiles around, so what gets wet, goes out or conducts is for the rules of matter
//! (RFC-0009), and nothing here knows of fire.
//!
//! Either way the bucket is swapped for the other kind where it lies, by one logged
//! `EconomyCmd::Craft`.

use uo_ecsr::{GameCommand, ItemMade, ItemRoot, MobileSnapshot, StimulusKind, UnitsTaken};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::{Point3D, Serial};

use crate::harvest::Tile;
use crate::items::ItemType;
use crate::packets_out::can_see;
use crate::physical_verbs::tile_in_sight;
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};

/// Item type of an empty bucket.
pub(crate) const EMPTY: &str = "Bucket";
/// Item type of a full one.
pub(crate) const FULL: &str = "WaterBucket";
const EMPTY_GRAPHIC: u16 = 0x14E0;
const FULL_GRAPHIC: u16 = 0x0FFA;

/// How far, in tiles, the water may be from who fills a bucket: a bank may be a step wide.
const FILL_REACH: u16 = 2;
/// How far water is thrown: from where the heat of the fire does not reach (RFC-0067 §7).
const THROW_REACH: u16 = 3;
/// How far up or down water may be to be drawn, or a place to be thrown at: a storey.
const HEIGHT_REACH: u8 = uo_data::rafdonia::STOREY.unsigned_abs();
/// How many tiles around the one it is thrown on get wet, half as much.
const SPLASH: u16 = 1;
/// How wet a bucket makes the tile it is thrown on: as wet as a thing gets.
const WATER: u16 = 1_000;

/// The client's `pouring` and `splash02`.
const FILL_SOUND: u16 = 0x4E;
const SPLASH_SOUND: u16 = 0x26;

const ASK_WATER: &str = "Onde você quer encher o balde?";
const ASK_THROW: &str = "Onde você quer jogar a água?";
const NOT_CARRIED: &str = "O balde precisa estar com você.";
const NO_WATER: &str = "Não há água aí.";
const TOO_FAR: &str = "Isso está longe demais.";
const OUT_OF_SIGHT: &str = "Há algo no caminho.";
const FILLED: &str = "Você enche o balde.";
const THROWN: &str = "Você joga a água do balde.";

/// Whether an item of `graphic` is a bucket, and if so whether it is full.
pub(crate) const fn bucket_of(graphic: u16) -> Option<bool> {
    match graphic {
        EMPTY_GRAPHIC => Some(false),
        FULL_GRAPHIC => Some(true),
        _ => None,
    }
}

/// Whether the static `graphic` is a piece of a fountain, in stone or in sandstone.
const fn is_fountain(graphic: u16) -> bool {
    matches!(graphic, 0x1731..=0x1741 | 0x19C3..=0x19D3)
}

/// The built-in item types: the bucket and the bucket of water, which weigh what the client's tile
/// data says.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    let (name, graphic, weight) = match item_type {
        EMPTY => ("bucket", EMPTY_GRAPHIC, 3),
        FULL => ("bucket of water", FULL_GRAPHIC, 5),
        _ => return None,
    };
    Some(ItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight,
    })
}

impl ShardState {
    /// Double-click on a bucket the player carries: asks for water, or where to throw it.
    pub(crate) async fn use_bucket(&mut self, session: SessionId, own: Serial, bucket: Serial) {
        let Some(full) = self.carried_bucket(own, bucket) else {
            self.tell(session, NOT_CARRIED).await;
            return;
        };
        self.tell(session, if full { ASK_THROW } else { ASK_WATER })
            .await;
        let purpose = Purpose::Bucket { bucket };
        self.ask_target(session, purpose, TargetFlags::Neutral, true)
            .await;
    }

    /// Whether `bucket` is full, if it is one that `own` has in its pack.
    fn carried_bucket(&self, own: Serial, bucket: Serial) -> Option<bool> {
        let there = self.world.contained_item(bucket).ok()?;
        bucket_of(there.graphic).filter(|_| self.carries(own, bucket))
    }

    /// The player picked where to fill `bucket`, or where to throw what is in it.
    pub(crate) async fn bucket_target(
        &mut self,
        session: SessionId,
        bucket: Serial,
        picked: Picked,
    ) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        if self.world.dead(own).is_some() {
            return;
        }
        let Some(full) = self.carried_bucket(own, bucket) else {
            self.tell(session, NOT_CARRIED).await;
            return;
        };
        let place = self.place_picked(&me, picked);
        let place = place.filter(|&(_, tile)| full || tile.is_some_and(|it| self.is_water(it)));
        let Some((at, _)) = place else {
            let why = if full { OUT_OF_SIGHT } else { NO_WATER };
            self.tell(session, why).await;
            return;
        };
        let reach = if full { THROW_REACH } else { FILL_REACH };
        if me.pos.chebyshev_distance(at) > reach || me.pos.z.abs_diff(at.z) > HEIGHT_REACH {
            self.tell(session, TOO_FAR).await;
            return;
        }
        if tile_in_sight(&self.world, self.config.terrain.as_deref(), &me, at).is_err() {
            self.tell(session, OUT_OF_SIGHT).await;
            return;
        }
        if !self.swap_bucket(session, own, bucket, !full).await {
            return;
        }
        self.reveal(own).await;
        if full {
            // Refused only off the map, where nobody can pick a tile.
            let _ = self.apply_command(GameCommand::ApplyStimulus {
                facet: me.facet,
                at,
                radius: SPLASH,
                target: None,
                kind: StimulusKind::Moisture,
                intensity: WATER,
                tick: self.tick,
            });
        }
        self.play_sound(&me, if full { SPLASH_SOUND } else { FILL_SOUND })
            .await;
        self.tell(session, if full { THROWN } else { FILLED }).await;
    }

    /// Where the player `me` picked, and what tile it is: none for somebody, or for land without the
    /// client's data. `None` for what is not there, or is out of the player's sight or facet.
    fn place_picked(&self, me: &MobileSnapshot, picked: Picked) -> Option<(Point3D, Option<Tile>)> {
        match picked {
            Picked::Object(serial) if serial.is_mobile() => {
                let it = self.world.mobile_snapshot(serial).ok()?;
                (it.facet == me.facet && can_see(&self.world, me.serial, &it))
                    .then_some((it.pos, None))
            }
            Picked::Object(item) => {
                let ItemRoot::Ground { facet, pos, .. } = self.world.item_root(item).ok()? else {
                    return None;
                };
                let graphic = self.world.item_graphic(item).ok()?;
                (facet == me.facet).then_some((pos, Some(Tile::Static(graphic))))
            }
            Picked::Ground { pos, graphic } => {
                let Some(data) = self.config.terrain.as_deref() else {
                    let tile = (graphic != 0).then_some(Tile::Static(graphic));
                    return Some((Point3D::new(pos.x, pos.y, me.pos.z), tile));
                };
                if graphic == 0 {
                    let land = data.land(me.facet, pos.x, pos.y).ok()?;
                    let at = Point3D::new(pos.x, pos.y, land.z);
                    return Some((at, Some(Tile::Land(land.id))));
                }
                let there = data.statics(me.facet, pos.x, pos.y).ok()?;
                let height = data.tiledata().static_tile(graphic)?.height;
                // From 7.0.9 a client tells of the top of what one stands on, and of the foot of
                // anything else.
                let stands = |foot: i8| {
                    let foot = i16::from(foot);
                    (foot..=foot + i16::from(height)).contains(&i16::from(pos.z))
                };
                there
                    .iter()
                    .any(|it| it.id == graphic && stands(it.z))
                    .then_some((pos, Some(Tile::Static(graphic))))
            }
        }
    }

    /// Whether there is water to draw in `tile`.
    fn is_water(&self, tile: Tile) -> bool {
        let tiles = self.config.terrain.as_deref().map(|data| data.tiledata());
        match tile {
            Tile::Land(id) => tiles
                .and_then(|it| it.land(id))
                .is_some_and(|it| it.flags.wet()),
            Tile::Static(graphic) => {
                is_fountain(graphic)
                    || tiles
                        .and_then(|it| it.static_tile(graphic))
                        .is_some_and(|it| it.flags.wet())
            }
        }
    }

    /// Puts a full bucket, or an empty one, where `own` carries `bucket`, which is gone. Returns
    /// whether it was done.
    async fn swap_bucket(
        &mut self,
        session: SessionId,
        own: Serial,
        bucket: Serial,
        full: bool,
    ) -> bool {
        let item_type = if full { FULL } else { EMPTY };
        let Ok(was) = self.world.contained_item(bucket) else {
            return false;
        };
        if !self.ensure_builtin_type(item_type) {
            return false;
        }
        let used = UnitsTaken {
            pile: bucket,
            amount: 1,
        };
        let made = ItemMade {
            item_type: item_type.to_string(),
            amount: 1,
            into: was.container,
            joins: None,
            at: was.pos.unwrap_or(Point3D::new(44, 65, 0)),
        };
        self.craft_in_place(session, own, vec![used], Some(made))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_goes_by_its_graphic_and_each_kind_has_its_own() {
        for (item_type, full) in [(EMPTY, false), (FULL, true)] {
            let graphic = builtin_type(item_type).map(|it| it.graphic);
            assert_eq!(graphic.and_then(bucket_of), Some(full), "{item_type}");
        }
        assert_eq!(bucket_of(0x0E7B), None);
    }
}
