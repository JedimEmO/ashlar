//! A person standing at rest, and the pieces of that pose other poses borrow.
//!
//! The bind pose holds the arms out with flat, spread hands and the feet apart. Standing
//! at rest, the arms hang clear of the hips, the fingers curl and the feet come in under
//! the hips. A motion model drives the body's large joints and leaves the fingers alone,
//! so a retargeted clip takes its hands from here.

use glam::{Quat, Vec3};

use crate::gait::Gait;
use crate::pose::Pose;
use crate::rig::{Rig, Side};

/// The pose of a person standing at rest.
#[must_use]
pub fn relaxed(rig: &Rig, gait: &Gait) -> Pose {
    let mut pose = Pose::bind(rig);
    let (thigh, calf) = rig.leg_lengths();
    let hip = rig.bind(rig.leg(Side::Left).upper);
    let across = (0.5 * stance_width(rig, gait) - hip.x).abs();
    // Feet under the hips shorten the drop to the ground, so the pelvis comes down to
    // leave the knees a little bent.
    let settled = ((thigh + calf) * 0.985).powi(2) - across * across;
    pose.pelvis_offset.y = (rig.ankle_height() + settled.max(0.0).sqrt() - hip.y).min(0.0);
    pose.rotations[rig.pelvis] = Quat::from_rotation_x(0.2 * gait.stoop);
    spine(rig, &mut pose, 0.0, 0.0, gait.stoop);
    head(rig, &mut pose, 0.0, 0.4 * gait.stoop);
    for side in Side::BOTH {
        let (ankle, foot, toes) = foot_on_path(rig, gait, side, Step::default());
        let knee_toward = Quat::from_rotation_y(side.sign() * gait.toe_out) * Vec3::Z;
        pose.place_foot(rig, side, ankle, foot, toes, knee_toward);
        hang_arm(rig, &mut pose, side, Arm::default());
    }
    pose
}

/// Curls the fingers of both hands as a resting hand holds them, leaving every other
/// bone as it is. The wrist is not touched.
pub fn curl_fingers(rig: &Rig, pose: &mut Pose) {
    for side in Side::BOTH {
        let hand = rig.arm(side).end;
        let Some(palm) = palm_normal(rig, hand) else {
            continue;
        };
        for (bone, rotation) in pose.rotations.iter_mut().enumerate() {
            if !descends_from(rig, bone, hand) {
                continue;
            }
            if let Some((strength, joint)) = finger_joint(rig.name(bone)) {
                let axis = rig.direction(bone).cross(palm).try_normalize();
                *rotation = axis.map_or(Quat::IDENTITY, |axis| {
                    Quat::from_axis_angle(axis, FINGER_CURL[joint] * strength)
                });
            }
        }
    }
}

/// A foot's place along its path.
#[derive(Clone, Copy, Debug, Default)]
struct Step {
    /// Distance of the foot ahead of where it stands at rest.
    forward: f32,
    /// Height of the foot above the ground.
    lift: f32,
    /// Pitch of the foot in radians: negative with the toes up, positive with the heel up.
    pitch: f32,
    /// Pitch of the front of the foot, which stays flat while the heel rises off it.
    toes: f32,
}

/// Distance between the two feet.
fn stance_width(rig: &Rig, gait: &Gait) -> f32 {
    let left = rig.bind(rig.leg(Side::Left).upper).x;
    let right = rig.bind(rig.leg(Side::Right).upper).x;
    (left - right).abs() * gait.stance_width
}

/// Turns a step into an ankle position and the rotations of the foot and its toes. The foot
/// rocks over its heel while the toes are up and over its ball while the heel is up.
fn foot_on_path(rig: &Rig, gait: &Gait, side: Side, step: Step) -> (Vec3, Quat, Quat) {
    let leg = rig.leg(side);
    let scale = rig.scale();
    let ankle_height = rig.ankle_height();
    let outward = Quat::from_rotation_y(side.sign() * gait.toe_out);
    let turned = outward * Quat::from_rotation_x(step.pitch);

    let heel = Vec3::new(0.0, -ankle_height, -0.045 * scale);
    let ball = leg
        .tip
        .map_or(Vec3::new(0.0, -ankle_height, 0.12 * scale), |tip| {
            let to_ball = rig.bind(tip) - rig.bind(leg.end);
            Vec3::new(0.0, -ankle_height, to_ball.z.max(0.06 * scale))
        });
    let pivot = if step.pitch >= 0.0 { ball } else { heel };
    let flat = Vec3::new(
        side.sign() * 0.5 * stance_width(rig, gait),
        ankle_height,
        rig.bind(leg.end).z + step.forward,
    );
    let ankle = flat + outward * pivot - turned * pivot + Vec3::Y * step.lift;
    (ankle, turned, outward * Quat::from_rotation_x(step.toes))
}

/// Turns, tilts and bends the spine by the given totals, shared between its bones.
fn spine(rig: &Rig, pose: &mut Pose, yaw: f32, roll: f32, pitch: f32) {
    let share = 1.0 / rig.spine.len().max(1) as f32;
    for &bone in &rig.spine {
        pose.rotations[bone] = Quat::from_rotation_y(yaw * share)
            * Quat::from_rotation_z(roll * share)
            * Quat::from_rotation_x(pitch * share);
    }
}

/// Holds the head steady in character space whatever the trunk does, looking `yaw` to the
/// side and `pitch` down. The neck takes half the difference.
fn head(rig: &Rig, pose: &mut Pose, yaw: f32, pitch: f32) {
    let Some(head) = rig.head else {
        return;
    };
    let level = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch);
    if let Some(neck) = rig.neck {
        let chest = rig
            .parent(neck)
            .map_or(Quat::IDENTITY, |parent| pose.world(rig, parent));
        pose.set_world(rig, neck, chest.slerp(level, 0.5));
    }
    pose.set_world(rig, head, level);
}

/// How one arm is held.
#[derive(Clone, Copy, Debug, Default)]
struct Arm {
    /// Swing of the whole arm forward from hanging, in radians.
    swing: f32,
    /// Bend of the elbow beyond the slight bend of a hanging arm, in radians.
    flex: f32,
    /// Swing of the forearm across the body, in radians, for a gesture.
    across: f32,
    /// Turn of the forearm that brings the palm up, in radians.
    palm_up: f32,
    /// Extra curl of the fingers, where 0 is a relaxed hand and 1 a loose fist.
    grip: f32,
}

/// Least and greatest lean of a hanging arm out from vertical, as a slope.
const ARM_OUT_RANGE: (f32, f32) = (0.12, 0.32);
/// Sideways gap between the hip joint and the wrist that keeps the hand off the thigh
/// and off a skirt worn over it, in metres.
const HIP_CLEARANCE_M: f32 = 0.16;
/// Share of the arm's lean taken by the upper arm and by the forearm.
const LEAN_SHARE: (f32, f32) = (1.15, 0.8);
/// Turn of the forearm about its own length that brings the back of the hand forward.
const FOREARM_TURN: f32 = 0.35;
/// Curl of the three joints of a finger, knuckle first, in radians.
const FINGER_CURL: [f32; 3] = [0.26, 0.40, 0.26];

/// Hangs an arm at the side, clear of the hip, then swings and bends it.
fn hang_arm(rig: &Rig, pose: &mut Pose, side: Side, arm: Arm) {
    let limb = rig.arm(side);
    let sign = side.sign();
    let shoulder = rig.bind(limb.upper);
    let length =
        shoulder.distance(rig.bind(limb.lower)) + rig.bind(limb.lower).distance(rig.bind(limb.end));
    let hip = rig.bind(rig.leg(side).upper).x.abs();
    let lean = ((hip + HIP_CLEARANCE_M * rig.scale() - shoulder.x.abs()) / length.max(1e-3))
        .clamp(ARM_OUT_RANGE.0, ARM_OUT_RANGE.1);

    let upper =
        Quat::from_rotation_x(-arm.swing) * Vec3::new(sign * lean * LEAN_SHARE.0, -1.0, -0.05);
    pose.aim(rig, limb.upper, upper, 0.0);
    let fore = Quat::from_rotation_y(-sign * arm.across)
        * Quat::from_rotation_x(-(arm.swing + arm.flex))
        * Vec3::new(sign * lean * LEAN_SHARE.1, -1.0, 0.24);
    pose.aim(rig, limb.lower, fore, sign * (FOREARM_TURN - arm.palm_up));

    let Some(palm) = palm_normal(rig, limb.end) else {
        return;
    };
    let curl = |bone: usize, angle: f32| {
        rig.direction(bone)
            .cross(palm)
            .try_normalize()
            .map_or(Quat::IDENTITY, |axis| Quat::from_axis_angle(axis, angle))
    };
    pose.rotations[limb.end] = curl(limb.end, 0.10);
    for (bone, rotation) in pose.rotations.iter_mut().enumerate() {
        if !descends_from(rig, bone, limb.end) {
            continue;
        }
        if let Some((strength, joint)) = finger_joint(rig.name(bone)) {
            *rotation = curl(bone, FINGER_CURL[joint] * (strength + 1.6 * arm.grip));
        }
    }
}

fn descends_from(rig: &Rig, mut bone: usize, ancestor: usize) -> bool {
    while let Some(parent) = rig.parent(bone) {
        if parent == ancestor {
            return true;
        }
        bone = parent;
    }
    false
}

/// How strongly a finger curls and which joint this is, for a bone such as `ring_02_l`.
/// The outer fingers curl more than the index, as a resting hand does.
fn finger_joint(name: &str) -> Option<(f32, usize)> {
    let base = name
        .strip_suffix("_l")
        .or_else(|| name.strip_suffix("_r"))?;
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

/// Unit normal pointing out of the palm in the bind pose, from the spread of the knuckles.
fn palm_normal(rig: &Rig, hand: usize) -> Option<Vec3> {
    let knuckle = |finger: &str| {
        (0..rig.len()).find(|&bone| {
            rig.parent(bone) == Some(hand)
                && rig
                    .name(bone)
                    .strip_suffix("_l")
                    .or_else(|| rig.name(bone).strip_suffix("_r"))
                    .and_then(|base| base.strip_suffix("_01"))
                    == Some(finger)
        })
    };
    let origin = rig.bind(hand);
    let index = rig.bind(knuckle("index")?) - origin;
    let pinky = rig.bind(knuckle("pinky")?) - origin;
    let normal = index.cross(pinky).try_normalize()?;
    // The bind pose holds the palms facing the ground.
    Some(if normal.y > 0.0 { -normal } else { normal })
}

#[cfg(test)]
mod tests {
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    use super::*;

    fn rig() -> Rig {
        let pack = build_synthetic_pack();
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character");
        Rig::new(&person.skeleton).expect("rig")
    }

    #[test]
    fn a_person_at_rest_stands_on_the_ground_with_arms_down() {
        let rig = rig();
        let pose = relaxed(&rig, &Gait::default());
        for side in Side::BOTH {
            let ankle = pose.position(&rig, rig.leg(side).end);
            assert!(
                (ankle.y - rig.ankle_height()).abs() < 0.004,
                "ankle at {}",
                ankle.y
            );
            let arm = rig.arm(side);
            let shoulder = pose.position(&rig, arm.upper);
            let wrist = pose.position(&rig, arm.end);
            assert!(
                wrist.y < shoulder.y - 0.3,
                "the wrist should hang below the shoulder"
            );
        }
    }

    #[test]
    fn curling_the_fingers_leaves_the_arms_alone() {
        let rig = rig();
        let mut pose = Pose::bind(&rig);
        curl_fingers(&rig, &mut pose);
        for side in Side::BOTH {
            let arm = rig.arm(side);
            for bone in [arm.upper, arm.lower, arm.end] {
                assert_eq!(pose.rotations[bone], Quat::IDENTITY);
            }
        }
    }
}
