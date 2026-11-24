//! How one person moves.

use serde::{Deserialize, Serialize};

/// The manner of one person's movement. Every clip built for them reads it, so their
/// walk, run and stance belong together.
///
/// Speeds and lengths are for a 1.75 m adult and scale with the skeleton.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gait {
    /// Walking speed in metres a second.
    pub walk_speed: f32,
    /// Running speed in metres a second.
    pub run_speed: f32,
    /// Length of a stride relative to the usual one for this leg length.
    pub stride: f32,
    /// How far the arms swing, where 1 is an easy walk.
    pub arm_swing: f32,
    /// How far the hips move from side to side and turn, where 1 is usual.
    pub sway: f32,
    /// How much the body rises and falls with each step, where 1 is usual.
    pub bounce: f32,
    /// Forward curve of the back in radians, for age or a heavy load.
    pub stoop: f32,
    /// Outward turn of each foot in radians.
    pub toe_out: f32,
    /// Distance between the feet relative to the distance between the hip joints.
    pub stance_width: f32,
    /// Offsets the slow movements of a standing body so two people do not sway together.
    pub seed: u32,
}

impl Default for Gait {
    fn default() -> Self {
        Self {
            walk_speed: 1.3,
            run_speed: 3.4,
            stride: 1.0,
            arm_swing: 1.0,
            sway: 1.0,
            bounce: 1.0,
            stoop: 0.0,
            toe_out: 0.12,
            stance_width: 0.95,
            seed: 0,
        }
    }
}

impl Gait {
    /// A phase in radians for the `channel`-th slow movement, fixed by the seed.
    #[must_use]
    pub fn phase(&self, channel: u32) -> f32 {
        let mut h = self
            .seed
            .wrapping_mul(0x9e37_79b9)
            .wrapping_add(channel.wrapping_mul(0x85eb_ca6b));
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        (h & 0xffff) as f32 / 65_535.0 * std::f32::consts::TAU
    }
}
