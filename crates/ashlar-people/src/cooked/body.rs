//! A cooked body: a skeleton and everything of a person that is not worn.

use serde::{Deserialize, Serialize};

use super::{
    CookedBone, CookedClip, CookedDistant, CookedDrawn, CookedError, CookedSocket, check_distant,
    index, read,
};

/// The first four bytes of a cooked body.
pub const BODY_MAGIC: [u8; 4] = *b"APBD";
/// The version of the layout. A file of another version is refused.
///
/// Up to version 1 a body held its head, its face's shapes and its hair; up to version 2
/// it had no pieces for further off; up to version 3 a clip had no path of its own.
pub const BODY_VERSION: u32 = 4;
/// The extension a cooked body is written under.
pub const BODY_EXTENSION: &str = "body";

/// A body, ready to spawn and to dress: everything of a person but their head and what
/// they wear.
///
/// Its skin below the neck is cut into pieces by region, each a part whose
/// [`super::Shown`] names the regions in it, so the pieces under a garment are not drawn.
/// The head and the neck are a [`super::CookedHead`] of their own, one for each person on
/// the body. Its clips are retargeted onto its skeleton, so everybody on one body walks
/// alike.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedBody {
    /// The skeleton, parents before children.
    pub bones: Vec<CookedBone>,
    /// One inverse bind matrix a bone, column-major. Every bone is a joint of the skin,
    /// in the bones' order.
    pub inverse_bindposes: Vec<[f32; 16]>,
    /// Places on the skeleton where a game can attach things.
    pub sockets: Vec<CookedSocket>,
    /// The skin below the neck, its maps and its material.
    pub drawn: CookedDrawn,
    /// The clips the body can play, retargeted onto this skeleton.
    pub clips: Vec<CookedClip>,
    /// The skin below the neck as drawn further off, a piece a region. Empty for a body
    /// cooked to be drawn only near.
    pub distant: Vec<CookedDistant>,
}

impl CookedBody {
    /// Checks that every index in the body points at something.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`] or [`CookedError::Map`] naming the first that does not.
    pub fn check(&self) -> Result<(), CookedError> {
        let bones = self.bones.len();
        for bone in &self.bones {
            if let Some(parent) = bone.parent {
                index("bone", usize::from(parent), bones)?;
            }
        }
        if self.inverse_bindposes.len() != bones {
            return Err(CookedError::Index {
                what: "inverse bind pose",
                index: self.inverse_bindposes.len(),
                len: bones,
            });
        }
        for socket in &self.sockets {
            index("bone", usize::from(socket.bone), bones)?;
        }
        check_distant(&self.distant, bones)?;
        self.drawn.check(bones)
    }

    /// What a garment cooked for this body carries to say so: a hash of the skeleton
    /// and its bind pose, which is what a garment's skin is bound to.
    #[must_use]
    pub fn fit(&self) -> u64 {
        let mut hasher = blake3::Hasher::new();
        for bone in &self.bones {
            hasher.update(bone.name.as_bytes());
            hasher.update(&bone.parent.map_or(u32::MAX, u32::from).to_le_bytes());
            for value in bone.translation.iter().chain(&bone.rotation) {
                hasher.update(&value.to_bits().to_le_bytes());
            }
        }
        for value in self.inverse_bindposes.iter().flatten() {
            hasher.update(&value.to_bits().to_le_bytes());
        }
        let hash = hasher.finalize();
        let mut first = [0; 8];
        first.copy_from_slice(&hash.as_bytes()[..8]);
        u64::from_le_bytes(first)
    }

    /// Reads a cooked body from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a cooked body of this version, or when an
    /// index in it points at nothing.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let body: Self = read(bytes, BODY_MAGIC, BODY_VERSION, "body")?;
        body.check()?;
        Ok(body)
    }

    /// Writes the body as the bytes of its file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when the body does not encode or compress.
    #[cfg(feature = "encode")]
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        super::write(self, BODY_MAGIC, BODY_VERSION)
    }
}
