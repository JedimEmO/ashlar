//! A cooked body: a skeleton and everything of a person that is not worn.

use serde::{Deserialize, Serialize};

use super::{
    CookedBone, CookedClip, CookedDistant, CookedDrawn, CookedError, CookedSocket, check_clips,
    check_distant, check_skeleton,
    container::{
        BinaryTable, ClipManifest, DistantManifest, DrawnManifest, canonical_f32_bits,
        open_container, write_container,
    },
    index,
};

/// The twelve bytes every cooked body starts with (Ashlar container convention).
pub const BODY_MAGIC: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'P', b'B', b'D', b'Y', 0x0D, 0x0A, 0x1A, 0x0A,
];
/// The version of the layout. A file of another version is refused.
///
/// Version 5 moves to the unified Ashlar RON-manifest + `meshopt` binary-table container
/// with strengthened envelope-aware `fit()` hashing and compressed clips.
pub const BODY_VERSION: u32 = 6;
/// The extension a cooked body is written under.
pub const BODY_EXTENSION: &str = "body";

/// A body, ready to spawn and to dress: everything of a person but their head and what
/// they wear.
///
/// Its skin below the neck is cut into pieces by region, each a part whose
/// [`super::Shown`] names the regions in it, so the pieces under a garment are not drawn.
/// The head and the neck are a [`super::CookedHead`] of their own, one for each person on
/// the body. Its clips are retargeted onto its skeleton (or stored in a shared
/// [`super::CookedMotionBank`]), so everybody on one body walks alike.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedBody {
    /// The skeleton, parents before children.
    pub bones: Vec<CookedBone>,
    /// One inverse bind matrix a bone, column-major. Every bone is a joint of the skin,
    /// in the bones' order.
    pub inverse_bindposes: Vec<[f32; 16]>,
    /// Places on the skeleton where a game can attach things.
    pub sockets: Vec<CookedSocket>,
    /// Quantized hash of the body surface envelope & neck-seam ring so bodies with
    /// matching skeletons but different proportions never collide on [`Self::fit`].
    #[serde(default)]
    pub envelope_hash: u64,
    /// The skin below the neck, its maps and its material.
    pub drawn: CookedDrawn,
    /// The clips the body can play, retargeted onto this skeleton (may be empty when
    /// clips are supplied via a shared `.motion` bank).
    pub clips: Vec<CookedClip>,
    /// The skin below the neck as drawn further off, a piece a region. Empty for a body
    /// cooked to be drawn only near.
    pub distant: Vec<CookedDistant>,
}

#[derive(Serialize, Deserialize)]
struct BodyManifest {
    bones: Vec<CookedBone>,
    inverse_bindposes: Vec<[f32; 16]>,
    sockets: Vec<CookedSocket>,
    #[serde(default)]
    envelope_hash: u64,
    drawn: DrawnManifest,
    clips: Vec<ClipManifest>,
    distant: Vec<DistantManifest>,
}

impl CookedBody {
    /// Compute a quantized envelope & neck-seam hash from body surface vertex positions
    /// (1 mm grid, canonicalized `-0.0`), folded into [`Self::envelope_hash`].
    #[must_use]
    pub fn compute_envelope_hash(positions: &[[f32; 3]]) -> u64 {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&(positions.len() as u64).to_le_bytes());
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        // Quantize positions to 1 mm bins and accumulate order-independent moments + slices
        // across 8 height bands so chest/waist/hip/neck proportions distinguish bodies.
        let mut band_r2 = [0.0_f64; 8];
        let mut band_cnt = [0_u64; 8];
        for p in positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        let h_span = (max[1] - min[1]).max(1e-4);
        for p in positions {
            let t = ((p[1] - min[1]) / h_span).clamp(0.0, 0.9999);
            let band = (t * 8.0) as usize;
            let r2 = f64::from(p[0]) * f64::from(p[0]) + f64::from(p[2]) * f64::from(p[2]);
            band_r2[band] += r2;
            band_cnt[band] += 1;
        }
        for axis in 0..3 {
            let qmin = (min[axis] * 1000.0).round() as i32;
            let qmax = (max[axis] * 1000.0).round() as i32;
            hasher.update(&qmin.to_le_bytes());
            hasher.update(&qmax.to_le_bytes());
        }
        for band in 0..8 {
            let mean_r_mm = if band_cnt[band] > 0 {
                ((band_r2[band] / band_cnt[band] as f64).sqrt() * 1000.0).round() as i64
            } else {
                0
            };
            hasher.update(&band_cnt[band].to_le_bytes());
            hasher.update(&mean_r_mm.to_le_bytes());
        }
        let hash = hasher.finalize();
        let mut first = [0u8; 8];
        first.copy_from_slice(&hash.as_bytes()[..8]);
        u64::from_le_bytes(first)
    }

    /// Checks that every index, bone hierarchy, mesh stream, morph target, clip, and image
    /// in the body is well-formed.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`], [`CookedError::Map`], [`CookedError::Name`], or
    /// [`CookedError::Decode`] naming the first inconsistency.
    pub fn check(&self) -> Result<(), CookedError> {
        let bones = self.bones.len();
        check_skeleton(&self.bones)?;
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
        check_clips(&self.clips, bones)?;
        check_distant(&self.distant, bones)?;
        self.drawn.check(bones)
    }

    /// What a garment or head cooked for this body carries to say so: a length-prefixed
    /// BLAKE3 hash of the skeleton, its bind pose, inverse bind matrices, and body surface
    /// envelope ([`Self::envelope_hash`]).
    #[must_use]
    pub fn fit(&self) -> u64 {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&(self.bones.len() as u64).to_le_bytes());
        for bone in &self.bones {
            hasher.update(&(bone.name.len() as u32).to_le_bytes());
            hasher.update(bone.name.as_bytes());
            hasher.update(&bone.parent.map_or(u32::MAX, u32::from).to_le_bytes());
            for &value in bone.translation.iter().chain(&bone.rotation) {
                hasher.update(&canonical_f32_bits(value));
            }
        }
        hasher.update(&(self.inverse_bindposes.len() as u64).to_le_bytes());
        for &value in self.inverse_bindposes.iter().flatten() {
            hasher.update(&canonical_f32_bits(value));
        }
        hasher.update(&self.envelope_hash.to_le_bytes());
        let hash = hasher.finalize();
        let mut first = [0; 8];
        first.copy_from_slice(&hash.as_bytes()[..8]);
        u64::from_le_bytes(first)
    }

    /// Reads a cooked body from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a cooked body of this version, or fail
    /// structural validation.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let (manifest, table): (BodyManifest, _) =
            open_container(bytes, &BODY_MAGIC, BODY_VERSION, "body")?;
        let body = Self {
            bones: manifest.bones,
            inverse_bindposes: manifest.inverse_bindposes,
            sockets: manifest.sockets,
            envelope_hash: manifest.envelope_hash,
            drawn: table.drawn(manifest.drawn, "body")?,
            clips: table.clips(manifest.clips, "body")?,
            distant: table.distant(manifest.distant, "body")?,
        };
        body.check()?;
        Ok(body)
    }

    /// Writes the body as the bytes of its unified Ashlar container file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when the body does not encode, or what [`Self::check`] finds wrong.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        self.check()?;
        let mut table = BinaryTable::default();
        let manifest = BodyManifest {
            bones: self.bones.clone(),
            inverse_bindposes: self.inverse_bindposes.clone(),
            sockets: self.sockets.clone(),
            envelope_hash: self.envelope_hash,
            drawn: table.push_drawn(&self.drawn)?,
            clips: table.push_clips(&self.clips)?,
            distant: table.push_distant(&self.distant)?,
        };
        write_container(&BODY_MAGIC, BODY_VERSION, &manifest, &table)
    }
}
