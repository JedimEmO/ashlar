//! Shared compressed motion bank (`.motion`) reusable across bodies sharing a skeleton.

use serde::{Deserialize, Serialize};

use super::{
    CookedClip, CookedError, check_clips,
    container::{BinaryTable, ClipManifest, open_container, write_container},
};

/// The twelve bytes every cooked motion bank starts with (Ashlar container convention).
pub const MOTION_MAGIC: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'P', b'M', b'O', b'T', 0x0D, 0x0A, 0x1A, 0x0A,
];
/// The version of the motion bank layout.
pub const MOTION_VERSION: u32 = 2;
/// The file extension a cooked motion bank is written under.
pub const MOTION_EXTENSION: &str = "motion";

/// A shared bank of retargeted animation clips compressed with static-track stripping and
/// smallest-three 48-bit quaternion packing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CookedMotionBank {
    /// Optional skeleton/rig signature (`0` for skeleton-independent / name-matched banks).
    #[serde(default)]
    pub fits: u64,
    /// Bone names in topological order matching clip track indices.
    pub bones: Vec<String>,
    /// Retargeted clips stored in this bank.
    pub clips: Vec<CookedClip>,
}

#[derive(Serialize, Deserialize)]
struct MotionManifest {
    #[serde(default)]
    fits: u64,
    bones: Vec<String>,
    clips: Vec<ClipManifest>,
}

impl CookedMotionBank {
    /// Checks that every clip matches `self.bones` and has valid frame/duration counts.
    ///
    /// # Errors
    ///
    /// [`CookedError::Index`] or [`CookedError::Decode`] naming the first malformed clip.
    pub fn check(&self) -> Result<(), CookedError> {
        check_clips(&self.clips, self.bones.len())
    }

    /// Reads a cooked motion bank from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a valid `.motion` container of this version.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let (manifest, table): (MotionManifest, _) =
            open_container(bytes, &MOTION_MAGIC, MOTION_VERSION, "motion")?;
        let bank = Self {
            fits: manifest.fits,
            bones: manifest.bones,
            clips: table.clips(manifest.clips, "motion")?,
        };
        bank.check()?;
        Ok(bank)
    }

    /// Writes the motion bank as the bytes of its unified Ashlar container file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when encoding fails, or what [`Self::check`] finds wrong.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        self.check()?;
        let mut table = BinaryTable::default();
        let manifest = MotionManifest {
            fits: self.fits,
            bones: self.bones.clone(),
            clips: table.push_clips(&self.clips)?,
        };
        write_container(&MOTION_MAGIC, MOTION_VERSION, &manifest, &table)
    }
}
