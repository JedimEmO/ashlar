//! Animation for ashlar's people.
//!
//! A [`Rig`] measures one person's skeleton. A [`Motion`] is a take from a motion model,
//! read from the `.npz` archive the model writes, and [`retarget`] plays it on the rig
//! and returns a [`Clip`]: poses at even intervals, for that body.
//!
//! Animation is generated, not written by hand. The model moves the body's large joints;
//! [`stand`] holds what it leaves alone, a resting stance and the curl of the fingers.
//!
//! The crate knows nothing about a renderer. The Bevy adapter plays clips on live bones
//! and the glTF exporter writes them as animations.
//!
//! Legs are solved with two-bone inverse kinematics, so a foot goes where the take put
//! it whatever the length of the leg.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
mod clip;
pub mod feet;
mod gait;
mod loops;
mod motion;
mod npz;
mod pose;
mod retarget;
mod rig;
pub mod stand;

pub use clip::{Clip, ClipSet, FRAMES_PER_SECOND};
pub use feet::{Contacts, FootLock};
pub use gait::Gait;
pub use loops::{LoopWindow, find_loop};
pub use motion::{Frame, JOINTS, Joint, Motion, MotionError};
pub use npz::NpzError;
pub use pose::{LocalPose, Pose};
pub use retarget::{Anchor, Retarget, Take, following, reaches_of, retarget};
pub use rig::{Limb, Rig, Side};
