//! A person standing at rest, and the resting hand/grip poses clips borrow.
//!
//! The bind pose holds the arms out with flat, spread hands and the feet apart. Standing
//! at rest, the arms hang clear of the hips, the fingers and thumb curl naturally, and the
//! feet come in under the hips.

use ashlar_people::BoneRole;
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
        let (ankle, foot, toes) = flat_foot(rig, gait, side);
        let knee_toward = Quat::from_rotation_y(side.sign() * gait.toe_out) * Vec3::Z;
        pose.place_foot(rig, side, ankle, foot, toes, knee_toward);
        hang_arm(rig, &mut pose, side);
    }
    rig.apply_twist_bones(&mut pose);
    pose
}

/// Curls the fingers and thumbs of both hands as a resting hand holds them, leaving every
/// other bone as it is. The wrist is not touched.
pub fn curl_fingers(rig: &Rig, pose: &mut Pose) {
    for side in Side::BOTH {
        apply_hand_grip(rig, pose, side, 0.0);
    }
}

/// Sets the finger and thumb curl on one hand: `grip = 0.0` is a relaxed resting hand,
/// `grip = 1.0` is a closed grip around a tool handle or prop.
pub fn apply_hand_grip(rig: &Rig, pose: &mut Pose, side: Side, grip: f32) {
    let grip = grip.clamp(0.0, 1.0);
    let hand = rig.arm(side).end;
    let Some(palm) = palm_normal(rig, hand) else {
        return;
    };
    for bone in 0..rig.len() {
        if bone >= pose.rotations.len() || !descends_from(rig, bone, hand) {
            continue;
        }
        if let Some((strength, joint, is_thumb)) = finger_joint(rig, bone) {
            let bind_dir = rig.direction(bone);
            let axis = if is_thumb {
                // Thumb opposes across the palm rather than folding straight into the palm plane.
                let across = Vec3::new(-side.sign(), -0.5, 0.3).normalize();
                bind_dir.cross(across).try_normalize()
            } else {
                bind_dir.cross(palm).try_normalize()
            };
            let base = if is_thumb {
                THUMB_CURL[joint]
            } else {
                FINGER_CURL[joint]
            };
            let angle = base * (strength + 1.55 * grip);
            pose.rotations[bone] = axis.map_or(Quat::IDENTITY, |axis| {
                let bind_w = rig.bind_world_rotation(bone);
                let local_axis = (bind_w.inverse() * axis).normalize_or(Vec3::X);
                Quat::from_axis_angle(local_axis, angle)
            });
        }
    }
}

/// Distance between the two feet.
fn stance_width(rig: &Rig, gait: &Gait) -> f32 {
    let left = rig.bind(rig.leg(Side::Left).upper).x;
    let right = rig.bind(rig.leg(Side::Right).upper).x;
    (left - right).abs() * gait.stance_width
}

/// Flat resting foot target for `side`.
fn flat_foot(rig: &Rig, gait: &Gait, side: Side) -> (Vec3, Quat, Quat) {
    let leg = rig.leg(side);
    let outward = Quat::from_rotation_y(side.sign() * gait.toe_out);
    let ankle = Vec3::new(
        side.sign() * 0.5 * stance_width(rig, gait),
        rig.ankle_height(),
        rig.bind(leg.end).z,
    );
    (ankle, outward, outward)
}

/// Turns, tilts and bends the spine by the given totals, shared between its bones.
fn spine(rig: &Rig, pose: &mut Pose, yaw: f32, roll: f32, pitch: f32) {
    let share = 1.0 / rig.spine.len().max(1) as f32;
    for &bone in &rig.spine {
        let delta = Quat::from_rotation_y(yaw * share)
            * Quat::from_rotation_z(roll * share)
            * Quat::from_rotation_x(pitch * share);
        let bind_w = rig.bind_world_rotation(bone);
        pose.rotations[bone] = (bind_w.inverse() * delta * bind_w).normalize();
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
/// Curl of the three joints of the thumb, base first, in radians.
const THUMB_CURL: [f32; 3] = [0.14, 0.20, 0.16];

/// Hangs an arm naturally at the side, clear of the hip, with relaxed wrist and fingers.
fn hang_arm(rig: &Rig, pose: &mut Pose, side: Side) {
    let limb = rig.arm(side);
    let sign = side.sign();
    let shoulder = rig.bind(limb.upper);
    let length =
        shoulder.distance(rig.bind(limb.lower)) + rig.bind(limb.lower).distance(rig.bind(limb.end));
    let hip = rig.bind(rig.leg(side).upper).x.abs();
    let lean = ((hip + HIP_CLEARANCE_M * rig.scale() - shoulder.x.abs()) / length.max(1e-3))
        .clamp(ARM_OUT_RANGE.0, ARM_OUT_RANGE.1);

    let upper = Vec3::new(sign * lean * LEAN_SHARE.0, -1.0, -0.05);
    pose.aim(rig, limb.upper, upper, 0.0);
    let fore = Vec3::new(sign * lean * LEAN_SHARE.1, -1.0, 0.24);
    pose.aim(rig, limb.lower, fore, sign * FOREARM_TURN);

    if let Some(palm) = palm_normal(rig, limb.end)
        && let Some(axis) = rig.direction(limb.end).cross(palm).try_normalize()
    {
        let bind_w = rig.bind_world_rotation(limb.end);
        let local_axis = (bind_w.inverse() * axis).normalize_or(Vec3::X);
        pose.rotations[limb.end] = Quat::from_axis_angle(local_axis, 0.10);
    }
    apply_hand_grip(rig, pose, side, 0.0);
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

/// Strength, phalanx index (`0..=2`), and whether this bone is a thumb joint.
fn finger_joint(rig: &Rig, bone: usize) -> Option<(f32, usize, bool)> {
    if let Some(&BoneRole::Finger {
        finger, phalanx, ..
    }) = rig.role(bone)
    {
        let joint = usize::from(phalanx.min(2));
        return match finger {
            0 => Some((0.8, joint, true)),
            1 => Some((0.7, joint, false)),
            2 => Some((0.9, joint, false)),
            3 => Some((1.05, joint, false)),
            4 => Some((1.15, joint, false)),
            _ => None,
        };
    }
    let name = rig.name(bone);
    let base = name
        .strip_suffix("_l")
        .or_else(|| name.strip_suffix("_r"))?;
    let (finger, joint) = base.rsplit_once('_')?;
    let (strength, is_thumb) = match finger {
        "thumb" => (0.8, true),
        "index" => (0.7, false),
        "middle" => (0.9, false),
        "ring" => (1.05, false),
        "pinky" => (1.15, false),
        _ => return None,
    };
    let joint = match joint {
        "01" => 0,
        "02" => 1,
        "03" => 2,
        _ => return None,
    };
    Some((strength, joint, is_thumb))
}

/// Unit normal pointing out of the palm in the bind pose, from the spread of the knuckles.
fn palm_normal(rig: &Rig, hand: usize) -> Option<Vec3> {
    let knuckle = |finger_idx: u8, fallback: &str| {
        (0..rig.len()).find(|&bone| {
            rig.parent(bone) == Some(hand)
                && (matches!(
                    rig.role(bone),
                    Some(&BoneRole::Finger {
                        finger,
                        phalanx: 0,
                        ..
                    }) if finger == finger_idx
                ) || rig
                    .name(bone)
                    .strip_suffix("_l")
                    .or_else(|| rig.name(bone).strip_suffix("_r"))
                    .and_then(|base| base.strip_suffix("_01"))
                    == Some(fallback))
        })
    };
    let origin = rig.bind(hand);
    let index = rig.bind(knuckle(1, "index")?) - origin;
    let pinky = rig.bind(knuckle(4, "pinky")?) - origin;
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

    #[test]
    fn gripping_curls_fingers_stronger_than_resting() {
        let rig = rig();
        let mut rest = Pose::bind(&rig);
        let mut fist = Pose::bind(&rig);
        apply_hand_grip(&rig, &mut rest, Side::Right, 0.0);
        apply_hand_grip(&rig, &mut fist, Side::Right, 1.0);
        if let Some(idx) = rig.find("index_02_r") {
            let rest_angle = rest.rotations[idx].to_axis_angle().1;
            let fist_angle = fist.rotations[idx].to_axis_angle().1;
            assert!(
                fist_angle > rest_angle * 1.8,
                "fist ({fist_angle:.2}) should curl much further than rest ({rest_angle:.2})"
            );
        }
    }
}
