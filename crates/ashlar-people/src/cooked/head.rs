//! A cooked head: what makes a person on a body others share their own.

use serde::{Deserialize, Serialize};

use super::{
    CookedDistant, CookedDrawn, CookedError, check_distant,
    container::{BinaryTable, DistantManifest, DrawnManifest, open_container, write_container},
};

/// The twelve bytes every cooked head starts with (Ashlar container convention).
pub const HEAD_MAGIC: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'P', b'H', b'E', b'A', 0x0D, 0x0A, 0x1A, 0x0A,
];
/// The version of the layout. A file of another version is refused.
///
/// Version 4 moves to the unified Ashlar RON-manifest + `meshopt` binary-table container
/// with sparse quantized morph targets.
pub const HEAD_VERSION: u32 = 5;
/// The extension a cooked head is written under.
pub const HEAD_EXTENSION: &str = "head";

/// A person's head and neck, cut to sit on one body.
///
/// It holds the skin of the head and the neck, the eyes, the lashes, the brows, the teeth,
/// the tongue and the beard, and the hair once for each way a garment the person wears
/// clips it, each with its own maps. Its skin carries the face's shapes, and the lower
/// teeth, tongue, brows, and beard carry the ones that follow them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedHead {
    /// The [`super::CookedBody::fit`] of the body it was cut for. It is put on nobody else.
    pub fits: u64,
    /// How many bones that body has.
    pub bones: u16,
    /// The names of the face's shapes, the morph targets of the head's skin, in order.
    pub morph_names: Vec<String>,
    /// The skin of the head and the neck, the face's parts and the hair.
    pub drawn: CookedDrawn,
    /// The head as drawn further off: its skin a piece a region, its face and its hair
    /// cut for each headgear. Empty for a head cooked to be drawn only near.
    pub distant: Vec<CookedDistant>,
}

#[derive(Serialize, Deserialize)]
struct HeadManifest {
    fits: u64,
    bones: u16,
    morph_names: Vec<String>,
    drawn: DrawnManifest,
    distant: Vec<DistantManifest>,
}

impl CookedHead {
    /// Checks that every index, mesh stream, morph target, and image in the head is valid.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`], [`CookedError::Map`], [`CookedError::Name`], or
    /// [`CookedError::Decode`].
    pub fn check(&self) -> Result<(), CookedError> {
        check_distant(&self.distant, usize::from(self.bones))?;
        self.drawn.check(usize::from(self.bones))
    }

    /// Reads a cooked head from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a cooked head of this version, or fail
    /// structural validation.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let (manifest, table): (HeadManifest, _) =
            open_container(bytes, &HEAD_MAGIC, HEAD_VERSION, "head")?;
        let head = Self {
            fits: manifest.fits,
            bones: manifest.bones,
            morph_names: manifest.morph_names,
            drawn: table.drawn(manifest.drawn, "head")?,
            distant: table.distant(manifest.distant, "head")?,
        };
        head.check()?;
        Ok(head)
    }

    /// Writes the head as the bytes of its unified Ashlar container file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when the head does not encode, or what [`Self::check`] finds wrong.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        self.check()?;
        let mut table = BinaryTable::default();
        let manifest = HeadManifest {
            fits: self.fits,
            bones: self.bones,
            morph_names: self.morph_names.clone(),
            drawn: table.push_drawn(&self.drawn)?,
            distant: table.push_distant(&self.distant)?,
        };
        write_container(&HEAD_MAGIC, HEAD_VERSION, &manifest, &table)
    }
}
