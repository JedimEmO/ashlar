//! A cooked garment: what one slot of a wardrobe puts on one body.

use serde::{Deserialize, Serialize};

use super::{
    CookedDistant, CookedDrawn, CookedError, check_distant,
    container::{BinaryTable, DistantManifest, DrawnManifest, open_container, write_container},
};
use crate::{BodyRegionMask, HairClipMode};

/// The twelve bytes every cooked garment starts with (Ashlar container convention).
pub const GARMENT_MAGIC: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'P', b'G', b'A', b'R', 0x0D, 0x0A, 0x1A, 0x0A,
];
/// The version of the layout. A file of another version is refused.
///
/// Version 3 moves to the unified Ashlar RON-manifest + `meshopt` binary-table container
/// and carries explicit `layer_order` for inner-to-outer LOD standoff.
pub const GARMENT_VERSION: u32 = 3;
/// The extension a cooked garment is written under.
pub const GARMENT_EXTENSION: &str = "garment";

/// A garment cut to fit one body, ready to put on anybody of that body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedGarment {
    /// The slot it was cut for, such as `torso`, `legs`, `hands`, or `cloak`.
    pub slot: String,
    /// Layer ordering index (0 = innermost, larger = worn over inner layers).
    #[serde(default)]
    pub layer_order: u8,
    /// The [`super::CookedBody::fit`] of the body it was cut for. It is put on nobody else.
    pub fits: u64,
    /// How many bones that body has.
    pub bones: u16,
    /// The regions of the body's skin it hides.
    pub covers: BodyRegionMask,
    /// How it clips the hair under it.
    pub hair: HairClipMode,
    /// Its parts, skinned to the body's skeleton or hung from one of its bones.
    pub drawn: CookedDrawn,
    /// It as drawn further off. Empty for a garment cooked to be drawn only near.
    pub distant: Vec<CookedDistant>,
}

#[derive(Serialize, Deserialize)]
struct GarmentManifest {
    slot: String,
    #[serde(default)]
    layer_order: u8,
    fits: u64,
    bones: u16,
    covers: BodyRegionMask,
    hair: HairClipMode,
    drawn: DrawnManifest,
    distant: Vec<DistantManifest>,
}

impl CookedGarment {
    /// Checks that every index, mesh stream, and image in the garment is valid.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`], [`CookedError::Map`], [`CookedError::Name`], or
    /// [`CookedError::Decode`].
    pub fn check(&self) -> Result<(), CookedError> {
        check_distant(&self.distant, usize::from(self.bones))?;
        self.drawn.check(usize::from(self.bones))
    }

    /// Reads a cooked garment from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a cooked garment of this version, or fail
    /// structural validation.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let (manifest, table): (GarmentManifest, _) =
            open_container(bytes, &GARMENT_MAGIC, GARMENT_VERSION, "garment")?;
        let garment = Self {
            slot: manifest.slot,
            layer_order: manifest.layer_order,
            fits: manifest.fits,
            bones: manifest.bones,
            covers: manifest.covers,
            hair: manifest.hair,
            drawn: table.drawn(manifest.drawn, "garment")?,
            distant: table.distant(manifest.distant, "garment")?,
        };
        garment.check()?;
        Ok(garment)
    }

    /// Writes the garment as the bytes of its unified Ashlar container file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when the garment does not encode, or what [`Self::check`] finds wrong.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        self.check()?;
        let mut table = BinaryTable::default();
        let manifest = GarmentManifest {
            slot: self.slot.clone(),
            layer_order: self.layer_order,
            fits: self.fits,
            bones: self.bones,
            covers: self.covers,
            hair: self.hair,
            drawn: table.push_drawn(&self.drawn)?,
            distant: table.push_distant(&self.distant)?,
        };
        write_container(&GARMENT_MAGIC, GARMENT_VERSION, &manifest, &table)
    }
}
