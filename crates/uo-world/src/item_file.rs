//! The `[[item_types]]` table of a TOML file (RFC-0021), as the shard's configuration
//! (`uo-server.example.toml`) and the plaza's file (`data/rafdonia/plaza.toml`,
//! [`crate::plaza_file`]) both write it, and what makes it an [`ItemType`].

use serde::Deserialize;
use uo_ecsr::{EcsrWorld, is_valid_prefab_name};

use crate::items::{ItemType, is_shards_own_type};
use crate::metals::Metals;
use crate::recipes::Recipes;

/// One `[[item_types]]` table: what every item of a type shares (RFC-0021).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemTypeFile {
    /// Type name placements use: ASCII letters, digits or `_`, starting with a letter.
    #[serde(rename = "type")]
    pub(crate) item_type: String,
    pub(crate) name: String,
    pub(crate) graphic: u16,
    #[serde(default)]
    pub(crate) hue: u16,
    #[serde(default)]
    pub(crate) weight: u16,
}

impl ItemTypeFile {
    /// The item type this table describes, or why it is none.
    ///
    /// # Errors
    /// Its name is no type's, or one the shard defines itself.
    pub fn into_type(self) -> Result<ItemType, String> {
        let content = crate::Content::default_embedded();
        self.into_type_beside(&content.recipes, &content.metals)
    }

    /// [`Self::into_type`], where a smith forges what `recipes` say of `metals`: for a file of the content,
    /// which is read before there is any content to ask.
    pub(crate) fn into_type_beside(
        self,
        recipes: &Recipes,
        metals: &Metals,
    ) -> Result<ItemType, String> {
        if !is_valid_prefab_name(&self.item_type) {
            return Err(format!(
                "item_types {:?}: a type is 1 to 64 ASCII letters, digits or _, starting with a letter",
                self.item_type
            ));
        }
        if is_shards_own_type(&EcsrWorld::new(), recipes, metals, &self.item_type) {
            return Err(format!(
                "item_types {:?}: the shard defines this type itself, with what no table can \
                 give",
                self.item_type
            ));
        }
        Ok(ItemType {
            item_type: self.item_type,
            name: self.name,
            graphic: self.graphic,
            hue: self.hue,
            weight: self.weight,
        })
    }
}
