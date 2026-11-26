//! A cooked garment: what one slot of a wardrobe puts on one body.

use serde::{Deserialize, Serialize};

use super::{CookedDistant, CookedDrawn, CookedError, check_distant, read};
use crate::{BodyRegionMask, HairClipMode};

/// The first four bytes of a cooked garment.
pub const GARMENT_MAGIC: [u8; 4] = *b"APGM";
/// The version of the layout. A file of another version is refused.
///
/// Up to version 1 a garment had no pieces for further off.
pub const GARMENT_VERSION: u32 = 2;
/// The extension a cooked garment is written under.
pub const GARMENT_EXTENSION: &str = "garment";

/// A garment cut to fit one body, ready to put on anybody of that body.
///
/// It is cut in the company of the rest of the wardrobe it was cooked with: a belt sits
/// on the coat beneath it, trousers stop at the top of the boots, a cloak hangs over what
/// was under it. Worn with that company it is the wardrobe as cooked; worn with another
/// it is the same garment, and may sit a little off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedGarment {
    /// The slot it was cut for, such as `torso`, `legs` or `cloak`.
    pub slot: String,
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

impl CookedGarment {
    /// Checks that every index in the garment points at something.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`] or [`CookedError::Map`] naming the first that does not.
    pub fn check(&self) -> Result<(), CookedError> {
        check_distant(&self.distant, usize::from(self.bones))?;
        self.drawn.check(usize::from(self.bones))
    }

    /// Reads a cooked garment from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a cooked garment of this version, or when
    /// an index in it points at nothing.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let garment: Self = read(bytes, GARMENT_MAGIC, GARMENT_VERSION, "garment")?;
        garment.check()?;
        Ok(garment)
    }

    /// Writes the garment as the bytes of its file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when the garment does not encode or compress.
    #[cfg(feature = "encode")]
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        super::write(self, GARMENT_MAGIC, GARMENT_VERSION)
    }
}
