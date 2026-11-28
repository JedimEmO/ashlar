//! Animation for ashlar's people.
//!
//! - [`Rig`] measures one person's skeleton using semantic [`BoneRole`](ashlar_people::BoneRole)
//!   lookup, non-identity bind rotations, automatic twist-bone distribution, and eye/jaw joints.
//! - [`Motion`] reads SMPL/ARDY `.npz` takes (including auxiliary foot contacts, smoothed root,
//!   and heading tracks); [`from_bvh`] and [`from_gltf`] import `.bvh` and `.glb` animations
//!   into the format-agnostic [`GenericMotionClip`] IR.
//! - [`MotionBank`] compresses clips with static-track stripping and 48-bit smallest-three
//!   quaternion packing, shareable via `Arc` with zero per-frame allocations.
//! - [`PoseStack`], [`BoneMask`], and [`InertialBlend`] compose masked upper-body layers,
//!   additive layers, cubic Hermite inertialized transitions, and 2-bone analytic Arm IK.
//! - [`FootLock`] pins planted feet to flat or uneven/sloped/stepped terrain without skating,
//!   re-lock jitter, or twist pops.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
mod bank;
mod clip;
pub mod feet;
mod gait;
mod importers;
mod layers;
mod loops;
mod motion;
mod npz;
mod pose;
mod retarget;
mod rig;
pub mod stand;

pub use bank::{CompressedClip, MotionBank};
pub use clip::{Clip, ClipSet, FRAMES_PER_SECOND, travelled};
pub use feet::{Contacts, FootLock};
pub use gait::Gait;
pub use importers::{GenericMotionClip, ImportError, from_bvh, from_gltf, retarget_generic};
pub use layers::{BoneMask, HandReach, InertialBlend, LayerMode, PoseLayer, PoseStack};
pub use loops::{LoopWindow, find_loop};
pub use motion::{Frame, JOINTS, Joint, Motion, MotionError};
pub use npz::NpzError;
pub use pose::{LocalPose, Pose};
pub use retarget::{Anchor, Retarget, Take, following, reaches_of, retarget};
pub use rig::{EyeLidFollow, Limb, Rig, Side, TwistLink, swing_twist};
