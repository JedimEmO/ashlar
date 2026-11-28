//! Anatomical and pack-declared body regions and occlusion bitmasks.
//!
//! Every face on a canonical cage carries a pack-declared region index (up to
//! 128 named regions per `.bodypack`, indexed by [`RegionSet`]). Standard
//! humanoid packs also map onto the 24 [`BodyRegion`] constants so existing
//! wardrobe and occlusion helpers stay concise.

use serde::{Deserialize, Serialize};

/// Maximum number of pack-declared regions representable in a [`RegionSet`].
pub const MAX_REGIONS: usize = 128;

/// One named region declared in a `.bodypack` manifest (e.g. `"head"`,
/// `"torso_upper"`, `"tail"`, `"wing_l"`, `"chassis"`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RegionDef {
    /// Pack-unique region name.
    pub name: String,
    /// Optional mapping to a standard humanoid [`BodyRegion`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy: Option<BodyRegion>,
}

impl RegionDef {
    /// The 24 standard humanoid regions in canonical index order `0..24`.
    pub fn standard_humanoid() -> Vec<Self> {
        BodyRegion::ALL
            .into_iter()
            .map(|r| Self {
                name: r.name().to_owned(),
                legacy: Some(r),
            })
            .collect()
    }
}

/// Bitset of up to 128 pack-declared region indices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RegionSet(pub u128);

impl RegionSet {
    /// Empty region set.
    pub const NONE: Self = Self(0);

    /// Single-region set for pack region index `index` (`0..128`).
    #[must_use]
    pub const fn bit(index: u16) -> Self {
        if (index as usize) < MAX_REGIONS {
            Self(1u128 << index)
        } else {
            Self(0)
        }
    }

    /// Combine two sets (bitwise OR).
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Insert a single region index.
    #[must_use]
    pub const fn with(self, index: u16) -> Self {
        Self(self.0 | Self::bit(index).0)
    }

    /// Test whether region `index` is set.
    #[must_use]
    pub const fn contains(self, index: u16) -> bool {
        (self.0 & Self::bit(index).0) != 0
    }

    /// True if no regions are set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Twenty-four canonical anatomical regions covering a standard humanoid body.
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
    /// All 24 standard humanoid regions in index order.
    pub const ALL: [Self; 24] = [
        Self::Scalp,
        Self::Face,
        Self::Ears,
        Self::Neck,
        Self::Chest,
        Self::UpperBack,
        Self::Abdomen,
        Self::LowerBack,
        Self::Pelvis,
        Self::ShoulderL,
        Self::ShoulderR,
        Self::UpperArmL,
        Self::UpperArmR,
        Self::ForearmL,
        Self::ForearmR,
        Self::WristL,
        Self::WristR,
        Self::HandL,
        Self::HandR,
        Self::ThighL,
        Self::ThighR,
        Self::ShinL,
        Self::ShinR,
        Self::Feet,
    ];

    /// Canonical `snake_case` region name used in `.bodypack` v3 manifests.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scalp => "scalp",
            Self::Face => "face",
            Self::Ears => "ears",
            Self::Neck => "neck",
            Self::Chest => "chest",
            Self::UpperBack => "upper_back",
            Self::Abdomen => "abdomen",
            Self::LowerBack => "lower_back",
            Self::Pelvis => "pelvis",
            Self::ShoulderL => "shoulder_l",
            Self::ShoulderR => "shoulder_r",
            Self::UpperArmL => "upper_arm_l",
            Self::UpperArmR => "upper_arm_r",
            Self::ForearmL => "forearm_l",
            Self::ForearmR => "forearm_r",
            Self::WristL => "wrist_l",
            Self::WristR => "wrist_r",
            Self::HandL => "hand_l",
            Self::HandR => "hand_r",
            Self::ThighL => "thigh_l",
            Self::ThighR => "thigh_r",
            Self::ShinL => "shin_l",
            Self::ShinR => "shin_r",
            Self::Feet => "feet",
        }
    }

    /// Look up a standard humanoid [`BodyRegion`] by `snake_case` name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.name() == name)
    }

    /// Convert a raw `u8` tag into a [`BodyRegion`], if valid.
    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(usize::from(v)).copied()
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

    /// Convert to a [`RegionSet`] against a pack's region table.
    #[must_use]
    pub fn to_region_set(self, regions: &[RegionDef]) -> RegionSet {
        let mut set = RegionSet::NONE;
        for (idx, def) in regions.iter().enumerate() {
            if let Some(legacy) = def.legacy
                && self.contains(legacy)
            {
                set = set.with(idx as u16);
            }
        }
        set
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
