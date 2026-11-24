//! A relaxed standing pose derived from the fitted skeleton.
//!
//! The bind pose holds the arms out with flat, spread hands. This module works out the
//! rotations that hang the arms at the sides and curl the fingers, from the bone positions
//! alone, so the pose suits any body the evaluator produces.

use ashlar_people::FittedBone;
use bevy::math::{Quat, Vec3};

/// One bone's share of the relaxed stance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StanceRotation {
    /// Rotation of the bone relative to its parent.
    pub local: Quat,
    /// Rotation its parent has accumulated from the bind pose, in character space.
    pub parent_world: Quat,
}

impl Default for StanceRotation {
    fn default() -> Self {
        Self {
            local: Quat::IDENTITY,
            parent_world: Quat::IDENTITY,
        }
    }
}

impl StanceRotation {
    /// The local rotation with `extra` applied on top, where `extra` is a rotation in
    /// character space such as a swing about the side-to-side axis.
    #[must_use]
    pub fn with_world_rotation(&self, extra: Quat) -> Quat {
        self.parent_world.inverse() * extra * self.parent_world * self.local
    }
}

/// Least and greatest lean of the whole arm out from vertical, as a slope.
const ARM_OUT_RANGE: (f32, f32) = (0.12, 0.32);
/// Sideways gap between the hip joint and the wrist that keeps the hand off the thigh
/// and off a skirt worn over it, in metres.
const HIP_CLEARANCE_M: f32 = 0.16;
/// Share of the arm's lean taken by the upper arm and by the forearm, so the elbow sits
/// a little out from the body.
const LEAN_SHARE: (f32, f32) = (1.15, 0.8);
/// How far the upper arm leans back from vertical, as a slope.
const UPPER_ARM_BACK: f32 = 0.05;
/// How far the forearm leans forward from vertical, as a slope.
const FOREARM_FORWARD: f32 = 0.24;
/// Turn of the forearm about its own length, in radians, bringing the back of the hand forward.
const FOREARM_TURN: f32 = 0.35;
/// Wrist flex in radians.
const WRIST_FLEX: f32 = 0.10;
/// Curl of the three joints of a finger, knuckle first, in radians.
const FINGER_CURL: [f32; 3] = [0.26, 0.40, 0.26];

/// Computes the relaxed stance for every bone, in the order the bones are given.
///
/// Bones must be sorted so a parent comes before its children, as the evaluator returns them.
#[must_use]
pub fn relaxed_stance(bones: &[FittedBone]) -> Vec<StanceRotation> {
    let mut world = vec![Quat::IDENTITY; bones.len()];
    let mut stance = Vec::with_capacity(bones.len());
    for (index, bone) in bones.iter().enumerate() {
        let parent_world = bone
            .parent
            .and_then(|parent| world.get(parent as usize).copied())
            .unwrap_or(Quat::IDENTITY);
        let direction = bone_direction(bones, index);
        let (base, _) = split_side(&bone.name);
        let posed = match base {
            "upperarm" => {
                let side = direction.x.signum();
                let out = arm_lean(bones, index) * LEAN_SHARE.0;
                let target = Vec3::new(side * out, -1.0, -UPPER_ARM_BACK).normalize();
                Quat::from_rotation_arc(direction, target)
            }
            "lowerarm" | "forearm" => {
                let side = direction.x.signum();
                let upper = bone.parent.map_or(index, usize::from);
                let out = arm_lean(bones, upper) * LEAN_SHARE.1;
                let target = Vec3::new(side * out, -1.0, FOREARM_FORWARD).normalize();
                let carried = (parent_world * direction).normalize_or(direction);
                Quat::from_axis_angle(target, side * FOREARM_TURN)
                    * Quat::from_rotation_arc(carried, target)
                    * parent_world
            }
            "hand" => parent_world * curl(bones, index, direction, WRIST_FLEX),
            _ => match finger_joint(base) {
                Some((finger, joint)) => {
                    let angle = FINGER_CURL[joint] * finger;
                    let hand = hand_of(bones, index);
                    parent_world * hand.map_or(Quat::IDENTITY, |h| curl(bones, h, direction, angle))
                }
                None => parent_world,
            },
        };
        world[index] = posed;
        stance.push(StanceRotation {
            local: (parent_world.inverse() * posed).normalize(),
            parent_world,
        });
    }
    stance
}

/// Lean of the arm out from vertical, as a slope, that carries the wrist clear of the hip.
/// `upper` is the upper arm bone.
fn arm_lean(bones: &[FittedBone], upper: usize) -> f32 {
    let shoulder = bones[upper].world_position;
    let child_of = |parent: usize| {
        bones
            .iter()
            .position(|bone| bone.parent.map(usize::from) == Some(parent))
    };
    let Some(elbow) = child_of(upper) else {
        return ARM_OUT_RANGE.0;
    };
    let Some(wrist) = child_of(elbow) else {
        return ARM_OUT_RANGE.0;
    };
    let elbow_at = bones[elbow].world_position;
    let length = shoulder.distance(elbow_at) + elbow_at.distance(bones[wrist].world_position);
    let side = split_side(&bones[upper].name).1;
    let hip = bones
        .iter()
        .find(|bone| {
            let (base, bone_side) = split_side(&bone.name);
            base == "thigh" && bone_side == side
        })
        .map_or(shoulder.x.abs(), |thigh| thigh.world_position.x.abs());
    let reach = hip + HIP_CLEARANCE_M - shoulder.x.abs();
    (reach / length.max(1e-3)).clamp(ARM_OUT_RANGE.0, ARM_OUT_RANGE.1)
}

/// Splits `hand_l` into `("hand", Some('l'))`.
fn split_side(name: &str) -> (&str, Option<char>) {
    match name.rsplit_once('_') {
        Some((base, "l")) => (base, Some('l')),
        Some((base, "r")) => (base, Some('r')),
        _ => (name, None),
    }
}

/// Returns how strongly a finger curls and which joint this is, for a finger bone name
/// such as `ring_02`. The outer fingers curl more than the index, as a resting hand does.
fn finger_joint(base: &str) -> Option<(f32, usize)> {
    let (finger, joint) = base.rsplit_once('_')?;
    let strength = match finger {
        "index" => 0.7,
        "middle" => 0.9,
        "ring" => 1.05,
        "pinky" => 1.15,
        _ => return None,
    };
    let joint = match joint {
        "01" => 0,
        "02" => 1,
        "03" => 2,
        _ => return None,
    };
    Some((strength, joint))
}

/// Unit direction a bone points in the bind pose: towards its first child, or away from
/// its parent when it has none.
fn bone_direction(bones: &[FittedBone], index: usize) -> Vec3 {
    let bone = &bones[index];
    bones
        .iter()
        .find(|child| child.parent.map(usize::from) == Some(index))
        .and_then(|child| (child.world_position - bone.world_position).try_normalize())
        .or_else(|| bone.local_translation.try_normalize())
        .unwrap_or(Vec3::NEG_Y)
}

/// Finds the hand a finger bone belongs to.
fn hand_of(bones: &[FittedBone], mut index: usize) -> Option<usize> {
    while let Some(parent) = bones[index].parent {
        index = usize::from(parent);
        if split_side(&bones[index].name).0 == "hand" {
            return Some(index);
        }
    }
    None
}

/// Rotation that bends a bone pointing along `direction` towards the palm of `hand` by `angle`.
fn curl(bones: &[FittedBone], hand: usize, direction: Vec3, angle: f32) -> Quat {
    let Some(palm) = palm_normal(bones, hand) else {
        return Quat::IDENTITY;
    };
    direction
        .cross(palm)
        .try_normalize()
        .map_or(Quat::IDENTITY, |axis| Quat::from_axis_angle(axis, angle))
}

/// Unit normal pointing out of the palm in the bind pose, from the spread of the knuckles.
fn palm_normal(bones: &[FittedBone], hand: usize) -> Option<Vec3> {
    let origin = bones[hand].world_position;
    let knuckle = |finger: &str| {
        bones.iter().find(|bone| {
            bone.parent.map(usize::from) == Some(hand)
                && split_side(&bone.name).0.strip_suffix("_01") == Some(finger)
        })
    };
    let index = knuckle("index")?.world_position - origin;
    let pinky = knuckle("pinky")?.world_position - origin;
    let normal = index.cross(pinky).try_normalize()?;
    // The bind pose holds the palms facing the ground.
    Some(if normal.y > 0.0 { -normal } else { normal })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::Mat4;

    fn bone(name: &str, parent: Option<u16>, at: Vec3, parent_at: Vec3) -> FittedBone {
        FittedBone {
            name: name.into(),
            parent,
            world_position: at,
            world_tail: at,
            local_translation: at - parent_at,
            local_rotation: Quat::IDENTITY,
            inverse_bind_matrix: Mat4::from_translation(-at),
        }
    }

    /// A left arm held out along +X with the palm down and one finger.
    fn arm() -> Vec<FittedBone> {
        let shoulder = Vec3::new(0.2, 1.4, 0.0);
        let elbow = Vec3::new(0.5, 1.4, 0.0);
        let wrist = Vec3::new(0.75, 1.4, 0.0);
        let index = Vec3::new(0.83, 1.4, 0.03);
        let index_mid = Vec3::new(0.87, 1.4, 0.03);
        let pinky = Vec3::new(0.83, 1.4, -0.03);
        vec![
            bone("upperarm_l", None, shoulder, Vec3::ZERO),
            bone("lowerarm_l", Some(0), elbow, shoulder),
            bone("hand_l", Some(1), wrist, elbow),
            bone("index_01_l", Some(2), index, wrist),
            bone("index_02_l", Some(3), index_mid, index),
            bone("pinky_01_l", Some(2), pinky, wrist),
        ]
    }

    fn world_rotation(stance: &[StanceRotation], index: usize) -> Quat {
        stance[index].parent_world * stance[index].local
    }

    #[test]
    fn arms_hang_at_the_sides() {
        let stance = relaxed_stance(&arm());
        let upper = world_rotation(&stance, 0) * Vec3::X;
        let fore = world_rotation(&stance, 1) * Vec3::X;
        assert!(upper.y < -0.9, "upper arm should point down, got {upper}");
        assert!(upper.x > 0.0, "upper arm should lean away from the body");
        assert!(fore.y < -0.9, "forearm should point down, got {fore}");
        assert!(fore.z > 0.1, "forearm should lean forward, got {fore}");
    }

    #[test]
    fn fingers_curl_towards_the_palm() {
        let bones = arm();
        let stance = relaxed_stance(&bones);
        // In the hand's own frame the palm faces -Y, so a curled finger dips below the knuckles.
        let finger = stance[3].local * Vec3::X;
        assert!(
            finger.y < -0.1,
            "finger should curl towards the palm, got {finger}"
        );
    }

    #[test]
    fn bones_outside_the_arms_keep_the_bind_pose() {
        let bones = vec![bone("spine_01", None, Vec3::Y, Vec3::ZERO)];
        assert_eq!(relaxed_stance(&bones), vec![StanceRotation::default()]);
    }

    #[test]
    fn a_world_rotation_is_applied_in_character_space() {
        let stance = relaxed_stance(&arm());
        let swing = Quat::from_rotation_x(0.4);
        let local = stance[1].with_world_rotation(swing);
        let expected = swing * world_rotation(&stance, 1);
        assert!((stance[1].parent_world * local).angle_between(expected) < 1e-4);
    }
}
