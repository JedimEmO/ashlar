//! A cooked head: what makes a person on a body others share their own.

use serde::{Deserialize, Serialize};

use super::{CookedDistant, CookedDrawn, CookedError, check_distant, read};

/// The first four bytes of a cooked head.
pub const HEAD_MAGIC: [u8; 4] = *b"APHD";
/// The version of the layout. A file of another version is refused.
///
/// Up to version 1 a head had no pieces for further off. Up to version 2 its teeth and
/// its tongue had no shapes, and stayed shut when the jaw opened.
pub const HEAD_VERSION: u32 = 3;
/// The extension a cooked head is written under.
pub const HEAD_EXTENSION: &str = "head";

/// A person's head and neck, cut to sit on one body.
///
/// It holds the skin of the head and the neck, the eyes, the lashes, the brows, the teeth,
/// the tongue and the beard, and the hair once for each way a garment the person wears
/// clips it, each with its own maps. Its skin carries the face's shapes, and the lower
/// teeth and the tongue carry the ones that move the jaw, under the same names.
///
/// The skin is drawn with the body's maps. A part of the head shown
/// [`super::Shown::Uncovered`] is skin, and its material is the person's colouring: its
/// base colour is laid over the body's maps and its skin values are the person's, on every
/// piece of skin they have, the body's as well as the head's. A head cooked for close-ups
/// names a colour map of its own there, in the person's colouring, which its skin is drawn
/// in over the body's normal and roughness maps; it names no other map.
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

impl CookedHead {
    /// Checks that every index in the head points at something.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`] or [`CookedError::Map`] naming the first that does not.
    pub fn check(&self) -> Result<(), CookedError> {
        check_distant(&self.distant, usize::from(self.bones))?;
        self.drawn.check(usize::from(self.bones))
    }

    /// Reads a cooked head from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a cooked head of this version, or when an
    /// index in it points at nothing.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let head: Self = read(bytes, HEAD_MAGIC, HEAD_VERSION, "head")?;
        head.check()?;
        Ok(head)
    }

    /// Writes the head as the bytes of its file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when the head does not encode or compress.
    #[cfg(feature = "encode")]
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        super::write(self, HEAD_MAGIC, HEAD_VERSION)
    }
}
