//! Canonical anatomical body regions and occlusion bitmasks.
//!
//! Every face on the canonical humanoid cage carries a [`BodyRegion`].
//! Garments and armour declare a [`BodyRegionMask`] of occluded regions so
//! hidden skin triangles are culled before meshing and export, eliminating
//! interpenetration and saving vertex work.

use serde::{Deserialize, Serialize};

/// Twenty-four canonical anatomical regions covering the human body.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BodyRegion {
    /// Cranial scalp (under hair / helmets).
    Scalp = 0,
    /// Facial skin.
    Face = 1,
    /// Left and right ears.
    Ears = 2,
    /// Neck cylinder.
    Neck = 3,
    /// Anterior upper torso / chest.
    Chest = 4,
    /// Posterior upper torso / upper back.
    UpperBack = 5,
    /// Anterior mid-torso / abdomen.
    Abdomen = 6,
    /// Posterior mid-torso / lower back.
    LowerBack = 7,
    /// Pelvis / hips / glutes.
    Pelvis = 8,
    /// Left shoulder / deltoid cap.
    ShoulderL = 9,
    /// Right shoulder / deltoid cap.
    ShoulderR = 10,
    /// Left upper arm.
    UpperArmL = 11,
    /// Right upper arm.
    UpperArmR = 12,
    /// Left forearm.
    ForearmL = 13,
    /// Right forearm.
    ForearmR = 14,
    /// Left wrist.
    WristL = 15,
    /// Right wrist.
    WristR = 16,
    /// Left hand and fingers.
    HandL = 17,
    /// Right hand and fingers.
    HandR = 18,
    /// Left thigh.
    ThighL = 19,
    /// Right thigh.
    ThighR = 20,
    /// Left knee and shin.
    ShinL = 21,
    /// Right knee and shin.
    ShinR = 22,
    /// Left and right feet / ankles.
    Feet = 23,
}

impl BodyRegion {
    /// Convert a raw `u8` tag into a [`BodyRegion`], if valid.
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Scalp),
            1 => Some(Self::Face),
            2 => Some(Self::Ears),
            3 => Some(Self::Neck),
            4 => Some(Self::Chest),
            5 => Some(Self::UpperBack),
            6 => Some(Self::Abdomen),
            7 => Some(Self::LowerBack),
            8 => Some(Self::Pelvis),
            9 => Some(Self::ShoulderL),
            10 => Some(Self::ShoulderR),
            11 => Some(Self::UpperArmL),
            12 => Some(Self::UpperArmR),
            13 => Some(Self::ForearmL),
            14 => Some(Self::ForearmR),
            15 => Some(Self::WristL),
            16 => Some(Self::WristR),
            17 => Some(Self::HandL),
            18 => Some(Self::HandR),
            19 => Some(Self::ThighL),
            20 => Some(Self::ThighR),
            21 => Some(Self::ShinL),
            22 => Some(Self::ShinR),
            23 => Some(Self::Feet),
            _ => None,
        }
    }

    /// Single-bit mask corresponding to this region.
    pub const fn bit(self) -> BodyRegionMask {
        BodyRegionMask(1u32 << (self as u8))
    }
}

/// Bitmask of [`BodyRegion`] flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BodyRegionMask(pub u32);

impl BodyRegionMask {
    /// Empty mask (no regions hidden).
    pub const NONE: Self = Self(0);
    /// Upper torso (chest, upper back, abdomen, lower back).
    pub const TORSO: Self = Self(
        BodyRegion::Chest.bit().0
            | BodyRegion::UpperBack.bit().0
            | BodyRegion::Abdomen.bit().0
            | BodyRegion::LowerBack.bit().0,
    );
    /// Upper arms and shoulders.
    pub const UPPER_ARMS: Self = Self(
        BodyRegion::ShoulderL.bit().0
            | BodyRegion::ShoulderR.bit().0
            | BodyRegion::UpperArmL.bit().0
            | BodyRegion::UpperArmR.bit().0,
    );
    /// Pelvis and thighs (typical trousers coverage).
    pub const UPPER_LEGS: Self =
        Self(BodyRegion::Pelvis.bit().0 | BodyRegion::ThighL.bit().0 | BodyRegion::ThighR.bit().0);
    /// Lower legs (shins).
    pub const LOWER_LEGS: Self = Self(BodyRegion::ShinL.bit().0 | BodyRegion::ShinR.bit().0);
    /// The head and the neck: the scalp, the face, the ears and the neck, which is a
    /// person's own on a body others share.
    pub const HEAD_AND_NECK: Self = Self(
        BodyRegion::Scalp.bit().0
            | BodyRegion::Face.bit().0
            | BodyRegion::Ears.bit().0
            | BodyRegion::Neck.bit().0,
    );

    /// Combine two masks (bitwise OR).
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Add a single region to this mask.
    #[must_use]
    pub const fn with(self, region: BodyRegion) -> Self {
        Self(self.0 | region.bit().0)
    }

    /// Test whether `region` is present in this mask.
    pub const fn contains(self, region: BodyRegion) -> bool {
        (self.0 & region.bit().0) != 0
    }

    /// True if no bits are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// How headgear / helmets interact with hair geometry.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum HairClipMode {
    /// Full hair rendered normally.
    #[default]
    Full,
    /// Hair volume above the crown band is compressed inside hats/helms.
    CrownCompressed,
    /// Preserve the lengths below a fitted brim and tuck the roots into its opening.
    UnderBrim,
    /// Hair tucked tightly under a hood or coif.
    TuckedUnderHood,
    /// Hair completely suppressed (e.g. full closed helm).
    Hidden,
}

impl HairClipMode {
    /// Return the more restrictive of two clip modes.
    #[must_use]
    pub fn combine(self, other: Self) -> Self {
        self.max(other)
    }
}
