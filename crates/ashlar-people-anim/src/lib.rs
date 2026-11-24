//! Animation clips for ashlar's people skeletons.
//!
//! Every clip is generated for one fitted skeleton, so limb lengths, stance width and
//! stride suit that body. A [`Rig`] measures the skeleton, a [`Gait`] describes how one
//! person moves, and [`ClipKind::build`] samples a looping [`Clip`] of bone rotations.
//!
//! The crate knows nothing about a renderer. The Bevy adapter plays clips on live bones
//! and the glTF exporter writes them as animations.
//!
//! Legs are solved with two-bone inverse kinematics against a foot path, so a foot that
//! is on the ground stays where it was put down while the body travels over it.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
mod clip;
mod gait;
mod pose;
mod rig;

pub use clip::{Clip, ClipKind, ClipSet};
pub use gait::Gait;
pub use pose::{LocalPose, Pose};
pub use rig::{Limb, Rig, Side};
