//! The `[[npcs]]` table of a TOML file (RFC-0026): one person at a post, as the shard's
//! configuration (`uo-server.example.toml`) and the plaza's file (`data/rafdonia/plaza.toml`,
//! [`crate::plaza_file`]) both write it, and what makes it an [`NpcSpawn`]. One parser, so the two
//! read every field the same way.

use serde::Deserialize;
use uo_ecsr::{WornLook, is_valid_prefab_name};
use uo_types::{Facet, Layer, Point3D};

use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::rule_keys;
use crate::vendors::{MAX_WARES, Purchase, Ware};

/// One `[[npcs]]` table: a person the shard keeps at its post (RFC-0026).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcFile {
    /// What the shard knows whoever keeps the post by (RFC-0053).
    pub(crate) key: Option<String>,
    pub(crate) name: String,
    /// Shown after the name; defaults to the role's (`"the banker"`).
    pub(crate) title: Option<String>,
    /// `"banker"`, `"vendor"`, or none for a townsperson who only stands around.
    pub(crate) role: Option<String>,
    /// `0x0190` a man (the default), `0x0191` a woman.
    #[serde(default = "man")]
    pub(crate) body: u16,
    /// Skin hue (default `0x83EA`, a light skin).
    #[serde(default = "light_skin")]
    pub(crate) hue: u16,
    /// Map id (`0` Felucca to `5` Ter Mur).
    #[serde(default)]
    pub(crate) facet: u8,
    pub(crate) x: u16,
    pub(crate) y: u16,
    /// Used as is on a flat world; with terrain it is snapped to the tile.
    #[serde(default)]
    pub(crate) z: i8,
    /// How far from its post it wanders, in tiles (default `2`).
    #[serde(default = "two")]
    pub(crate) range: u8,
    /// What it wears; without it, hair, a shirt, pants or a skirt and shoes.
    pub(crate) outfit: Option<Vec<WornFile>>,
    /// What a vendor sells: `[[npcs.sells]]`.
    #[serde(default)]
    pub(crate) sells: Vec<WareFile>,
    /// What a vendor buys from players: `[[npcs.buys]]`.
    #[serde(default)]
    pub(crate) buys: Vec<PurchaseFile>,
}

/// One item type a vendor buys: `{ item_type = "Torch", price = 4 }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PurchaseFile {
    /// An `[[item_types]]` name.
    pub(crate) item_type: String,
    /// Gold for one unit (at least 1).
    pub(crate) price: u16,
}

/// One ware of a vendor: `{ item_type = "Torch", price = 8, stock = 20 }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WareFile {
    /// An `[[item_types]]` name.
    pub(crate) item_type: String,
    /// Gold for one unit.
    pub(crate) price: u32,
    /// Units after a restock (default `20`).
    #[serde(default = "twenty")]
    pub(crate) stock: u16,
}

const fn twenty() -> u16 {
    20
}

/// One item of an `[[npcs]]` outfit: `{ layer = 5, graphic = 0x1F03, hue = 0 }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WornFile {
    /// Wire layer (`0x05` shirt, `0x04` pants, `0x16` robe...).
    pub(crate) layer: u8,
    pub(crate) graphic: u16,
    #[serde(default)]
    pub(crate) hue: u16,
}

const fn man() -> u16 {
    0x0190
}

const fn light_skin() -> u16 {
    0x83EA
}

const fn two() -> u8 {
    2
}

impl NpcFile {
    /// The person this table describes, or why it is nobody.
    ///
    /// # Errors
    /// No key, or one that is none, a facet, role or layer it does not know, a post off its map,
    /// or wares that make no sense.
    pub fn into_spawn(self) -> Result<NpcSpawn, String> {
        let key = rule_keys::required("npcs", &self.name, self.key.as_deref())?;
        let facet = Facet::from_id(self.facet)
            .ok_or_else(|| format!("npcs {:?}: unknown facet {}", self.name, self.facet))?;
        let (width, height) = facet.dimensions();
        if self.x >= width || self.y >= height {
            return Err(format!(
                "npcs {:?}: post ({}, {}) is off the {facet:?} map",
                self.name, self.x, self.y
            ));
        }
        let role = self
            .role
            .as_deref()
            .map(|name| {
                NpcRole::parse(name).ok_or_else(|| {
                    let known: Vec<_> = NpcRole::ALL.iter().map(|role| role.as_str()).collect();
                    let known = known.join(", ");
                    format!("npcs {:?}: unknown role {name:?} ({known})", self.name)
                })
            })
            .transpose()?;
        let outfit = match self.outfit {
            None => default_outfit(self.body),
            Some(worn) => worn
                .into_iter()
                .map(|w| {
                    Layer::from_wire(w.layer)
                        .filter(|layer| {
                            !matches!(
                                layer,
                                Layer::ShopBuy | Layer::ShopResale | Layer::ShopSell | Layer::Bank
                            )
                        })
                        .map(|layer| WornLook {
                            layer,
                            graphic: w.graphic,
                            hue: w.hue,
                        })
                        .ok_or_else(|| format!("npcs {:?}: unknown layer {}", self.name, w.layer))
                })
                .collect::<Result<_, _>>()?,
        };
        if role == Some(NpcRole::Vendor) && self.sells.is_empty() && self.buys.is_empty() {
            return Err(format!(
                "npcs {:?}: a vendor neither sells nor buys",
                self.name
            ));
        }
        if role != Some(NpcRole::Vendor) && !(self.sells.is_empty() && self.buys.is_empty()) {
            return Err(format!("npcs {:?}: only a vendor sells or buys", self.name));
        }
        if self.sells.len() > MAX_WARES || self.buys.len() > MAX_WARES {
            return Err(format!(
                "npcs {:?}: sells {} wares and buys {}, at most {MAX_WARES} each",
                self.name,
                self.sells.len(),
                self.buys.len()
            ));
        }
        let buys = self
            .buys
            .into_iter()
            .map(|purchase| {
                if !is_valid_prefab_name(&purchase.item_type) {
                    return Err(format!(
                        "npcs {:?}: bad item type {:?}",
                        self.name, purchase.item_type
                    ));
                }
                if purchase.price == 0 {
                    return Err(format!(
                        "npcs {:?}: buys {} for nothing",
                        self.name, purchase.item_type
                    ));
                }
                Ok(Purchase {
                    item_type: purchase.item_type,
                    price: purchase.price,
                })
            })
            .collect::<Result<_, _>>()?;
        let sells = self
            .sells
            .into_iter()
            .map(|ware| {
                if !is_valid_prefab_name(&ware.item_type) {
                    return Err(format!(
                        "npcs {:?}: bad item type {:?}",
                        self.name, ware.item_type
                    ));
                }
                if ware.stock == 0 {
                    return Err(format!(
                        "npcs {:?}: {} has no stock",
                        self.name, ware.item_type
                    ));
                }
                Ok(Ware {
                    item_type: ware.item_type,
                    price: ware.price,
                    stock: ware.stock,
                })
            })
            .collect::<Result<_, _>>()?;
        let title = self.title.or_else(|| role.map(|r| r.title().to_string()));
        let name = match title {
            Some(title) if !title.is_empty() => format!("{} {title}", self.name),
            _ => self.name,
        };
        Ok(NpcSpawn {
            name,
            key,
            role,
            body: self.body,
            hue: self.hue,
            facet,
            home: Point3D::new(self.x, self.y, self.z),
            range: self.range,
            outfit,
            sells,
            buys,
        })
    }
}
