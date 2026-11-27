//! A skeleton measured for animation.

use ashlar_people::{FittedSkeleton, cooked::CookedBone};
use glam::{Quat, Vec3};

/// Left or right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The character's left, `+X`.
    Left,
    /// The character's right, `-X`.
    Right,
}

impl Side {
    /// Both sides, left first.
    pub const BOTH: [Self; 2] = [Self::Left, Self::Right];

    /// `+1` on the left and `-1` on the right.
    #[must_use]
    pub const fn sign(self) -> f32 {
        match self {
            Self::Left => 1.0,
            Self::Right => -1.0,
        }
    }

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }

    const fn suffix(self) -> &'static str {
        match self {
            Self::Left => "_l",
            Self::Right => "_r",
        }
    }
}

/// A three-joint limb: hip, knee and ankle, or shoulder, elbow and wrist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb {
    /// Bone at the root of the limb: thigh or upper arm.
    pub upper: usize,
    /// Bone below the hinge: calf or forearm.
    pub lower: usize,
    /// Bone at the end: foot or hand.
    pub end: usize,
    /// First bone past the end, the ball of the foot, when the skeleton has one.
    pub tip: Option<usize>,
}

/// A fitted skeleton with the bones an animation needs looked up once.
///
/// Positions are in character space in the bind pose: metres, `+Y` up, `+Z` forward,
/// the ground at `y = 0`.
#[derive(Clone, Debug)]
pub struct Rig {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    bind: Vec<Vec3>,
    /// Hip bone, the root of the body's motion.
    pub pelvis: usize,
    /// Spine bones from the lowest up.
    pub spine: Vec<usize>,
    /// Neck bone.
    pub neck: Option<usize>,
    /// Head bone.
    pub head: Option<usize>,
    clavicles: [Option<usize>; 2],
    arms: [Limb; 2],
    legs: [Limb; 2],
}

impl Rig {
    /// Measures a skeleton, or returns `None` when it lacks a pelvis, an arm or a leg.
    #[must_use]
    pub fn new(skeleton: &FittedSkeleton) -> Option<Self> {
        Self::from_parts(
            skeleton.bones.iter().map(|b| b.name.clone()).collect(),
            skeleton
                .bones
                .iter()
                .map(|b| b.parent.map(usize::from))
                .collect(),
            skeleton.bones.iter().map(|b| b.world_position).collect(),
        )
    }

    /// Measures a cooked skeleton, its bones parents before children, or returns `None`
    /// when it lacks a pelvis, an arm or a leg, or a bone's parent comes after it.
    #[must_use]
    pub fn from_cooked(bones: &[CookedBone]) -> Option<Self> {
        let mut placed: Vec<(Vec3, Quat)> = Vec::with_capacity(bones.len());
        for (index, bone) in bones.iter().enumerate() {
            let (at, turned) = match bone.parent.map(usize::from) {
                Some(parent) if parent < index => placed[parent],
                Some(_) => return None,
                None => (Vec3::ZERO, Quat::IDENTITY),
            };
            placed.push((
                at + turned * Vec3::from_array(bone.translation),
                turned * Quat::from_array(bone.rotation),
            ));
        }
        Self::from_parts(
            bones.iter().map(|b| b.name.clone()).collect(),
            bones.iter().map(|b| b.parent.map(usize::from)).collect(),
            placed.into_iter().map(|(at, _)| at).collect(),
        )
    }

    fn from_parts(
        names: Vec<String>,
        parents: Vec<Option<usize>>,
        bind: Vec<Vec3>,
    ) -> Option<Self> {
        let find = |options: &[&str]| names.iter().position(|n| options.contains(&n.as_str()));
        let sided = |bases: &[&str], side: Side| {
            names.iter().position(|n| {
                bases
                    .iter()
                    .any(|base| n.strip_suffix(side.suffix()) == Some(base))
            })
        };
        let limb = |upper: &[&str], lower: &[&str], end: &[&str], tip: &[&str], side: Side| {
            Some(Limb {
                upper: sided(upper, side)?,
                lower: sided(lower, side)?,
                end: sided(end, side)?,
                tip: sided(tip, side),
            })
        };
        let arm = |side| {
            limb(
                &["upperarm"],
                &["lowerarm", "forearm"],
                &["hand"],
                &[],
                side,
            )
        };
        let leg = |side| limb(&["thigh"], &["calf", "shin"], &["foot"], &["ball"], side);
        Some(Self {
            pelvis: find(&["pelvis", "hips"])?,
            spine: ["spine_01", "spine_02", "spine_03", "chest"]
                .iter()
                .filter_map(|name| find(&[name]))
                .collect(),
            neck: find(&["neck_01", "neck"]),
            head: find(&["head"]),
            clavicles: [
                sided(&["clavicle"], Side::Left),
                sided(&["clavicle"], Side::Right),
            ],
            arms: [arm(Side::Left)?, arm(Side::Right)?],
            legs: [leg(Side::Left)?, leg(Side::Right)?],
            parents,
            bind,
            names,
        })
    }

    /// Number of bones.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bind.len()
    }

    /// Whether the skeleton has no bones.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bind.is_empty()
    }

    /// Name of a bone.
    #[must_use]
    pub fn name(&self, bone: usize) -> &str {
        &self.names[bone]
    }

    /// Parent of a bone. A parent always comes before its children.
    #[must_use]
    pub fn parent(&self, bone: usize) -> Option<usize> {
        self.parents[bone]
    }

    /// Bind position of a bone's joint.
    #[must_use]
    pub fn bind(&self, bone: usize) -> Vec3 {
        self.bind[bone]
    }

    /// First child of a bone.
    #[must_use]
    pub fn child(&self, bone: usize) -> Option<usize> {
        self.parents.iter().position(|&p| p == Some(bone))
    }

    /// Index of a bone by name.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// The arm on one side.
    #[must_use]
    pub fn arm(&self, side: Side) -> Limb {
        self.arms[side.index()]
    }

    /// The leg on one side.
    #[must_use]
    pub fn leg(&self, side: Side) -> Limb {
        self.legs[side.index()]
    }

    /// The collar bone on one side.
    #[must_use]
    pub fn clavicle(&self, side: Side) -> Option<usize> {
        self.clavicles[side.index()]
    }

    /// Unit direction a bone points in the bind pose: towards its first child, or away
    /// from its parent when it has none.
    #[must_use]
    pub fn direction(&self, bone: usize) -> Vec3 {
        self.child(bone)
            .and_then(|child| (self.bind[child] - self.bind[bone]).try_normalize())
            .or_else(|| {
                self.parents[bone]
                    .and_then(|parent| (self.bind[bone] - self.bind[parent]).try_normalize())
            })
            .unwrap_or(Vec3::NEG_Y)
    }

    /// Length of the thigh and of the calf, taken from the left leg.
    #[must_use]
    pub fn leg_lengths(&self) -> (f32, f32) {
        let leg = self.leg(Side::Left);
        (
            self.bind[leg.upper].distance(self.bind[leg.lower]),
            self.bind[leg.lower].distance(self.bind[leg.end]),
        )
    }

    /// Height of the hip joints above the ground.
    #[must_use]
    pub fn hip_height(&self) -> f32 {
        self.bind[self.leg(Side::Left).upper].y
    }

    /// Height of the ankle joint above the ground when the foot is flat.
    #[must_use]
    pub fn ankle_height(&self) -> f32 {
        self.bind[self.leg(Side::Left).end].y
    }

    /// Stature relative to a 1.75 m adult, from the hip height.
    #[must_use]
    pub fn scale(&self) -> f32 {
        (self.hip_height() / 0.93).clamp(0.4, 1.6)
    }
}
