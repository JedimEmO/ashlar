//! A village's file, as a Bevy asset.

use ashlar_people_life::Village;
use bevy::{
    asset::{AssetLoader, LoadContext, io::Reader},
    prelude::*,
};

/// The extension a village is written under.
pub const VILLAGE_EXTENSION: &str = "village.ron";

/// A village as the content step wrote it: places, ways and residents.
///
/// The game makes an `ashlar_people_bevy::life::Life` from it, which checks it and plans
/// its people's days.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct VillageAsset(pub Village);

/// Reads `.village.ron` files.
#[derive(Default, TypePath)]
pub struct VillageLoader;

impl AssetLoader for VillageLoader {
    type Asset = VillageAsset;
    type Settings = ();
    type Error = VillageLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _context: &mut LoadContext<'_>,
    ) -> Result<VillageAsset, VillageLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        Ok(VillageAsset(ron::de::from_bytes(&bytes)?))
    }

    fn extensions(&self) -> &[&str] {
        &[VILLAGE_EXTENSION]
    }
}

/// Why a village's file did not load.
#[derive(Debug, thiserror::Error)]
pub enum VillageLoadError {
    /// The file could not be read.
    #[error("the village's file did not read: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not a village.
    #[error("the village's file is not a village: {0}")]
    Ron(#[from] ron::error::SpannedError),
}
