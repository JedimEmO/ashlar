//! A person standing at rest, and the pieces of that pose other poses borrow.
//!
//! The bind pose holds the arms out with flat, spread hands and the feet apart. Standing
//! at rest, the arms hang clear of the hips, the fingers curl and the feet come in under
//! the hips. A motion model drives the body's large joints and leaves the fingers alone,
//! so a retargeted clip takes its hands from here.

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

/// Curls the fingers of both hands as a resting hand holds them, leaving every other
/// bone as it is. The wrist is not touched.
pub fn curl_fingers(rig: &Rig, pose: &mut Pose) {
    for side in Side::BOTH {
        curl_hand(rig, pose, side);
    }
}

/// Curls the fingers of one hand as a resting hand holds them. The thumb is left as the
/// bind pose holds it.
fn curl_hand(rig: &Rig, pose: &mut Pose, side: Side) {
    let hand = rig.arm(side).end;
    let Some(palm) = palm_normal(rig, hand) else {
        return;
    };
    for bone in 0..rig.len().min(pose.rotations.len()) {
        if !rig.descends(bone, hand) {
            continue;
        }
        if let Some((strength, joint)) = finger_joint(rig, bone) {
            let axis = rig.direction(bone).cross(palm).try_normalize();
            pose.rotations[bone] = axis.map_or(Quat::IDENTITY, |axis| {
                curl(rig, bone, axis, FINGER_CURL[joint] * strength)
            });
        }
    }
}

/// The rotation of `bone` that turns it by `angle` about `axis`, a direction in character
/// space, taken into the bone's own bind frame.
fn curl(rig: &Rig, bone: usize, axis: Vec3, angle: f32) -> Quat {
    let local = (rig.bind_world_rotation(bone).inverse() * axis).normalize_or(Vec3::X);
    Quat::from_axis_angle(local, angle)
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

/// Hangs an arm at the side, clear of the hip, the wrist turned a little and the fingers
/// curled.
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
        pose.rotations[limb.end] = curl(rig, limb.end, axis, 0.10);
    }
    curl_hand(rig, pose, side);
}

/// How strongly a finger curls and which joint this is, from its [`BoneRole`]: the outer
/// fingers curl more than the index, as a resting hand does. Not a thumb.
fn finger_joint(rig: &Rig, bone: usize) -> Option<(f32, usize)> {
    let &BoneRole::Finger {
        finger, phalanx, ..
    } = rig.role(bone)?
    else {
        return None;
    };
    let strength = match finger {
        1 => 0.7,
        2 => 0.9,
        3 => 1.05,
        4 => 1.15,
        _ => return None,
    };
    Some((strength, usize::from(phalanx.min(2))))
}

/// Unit normal pointing out of the palm in the bind pose, from the spread of the knuckles.
fn palm_normal(rig: &Rig, hand: usize) -> Option<Vec3> {
    let knuckle = |finger_idx: u8| {
        (0..rig.len()).find(|&bone| {
            rig.parent(bone) == Some(hand)
                && matches!(
                    rig.role(bone),
                    Some(&BoneRole::Finger {
                        finger,
                        phalanx: 0,
                        ..
                    }) if finger == finger_idx
                )
        })
    };
    let origin = rig.bind(hand);
    let index = rig.bind(knuckle(1)?) - origin;
    let pinky = rig.bind(knuckle(4)?) - origin;
    let normal = index.cross(pinky).try_normalize()?;
    // The bind pose holds the palms facing the ground.
    Some(if normal.y > 0.0 { -normal } else { normal })
}

#[cfg(test)]
mod tests {
    use ashlar_people::{
        BodyRegionMask, CharacterSpec, build_synthetic_pack, cooked::CookedBone, generate_character,
    };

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

    /// The synthetic person, which has no fingers, with five of three joints on each hand,
    /// laid out along the arm as the bind pose holds a flat hand.
    fn rig_with_hands() -> Rig {
        let plain = rig();
        let mut bones: Vec<CookedBone> = (0..plain.len())
            .map(|bone| {
                let from = plain.parent(bone).map_or(Vec3::ZERO, |p| plain.bind(p));
                CookedBone {
                    name: plain.name(bone).to_owned(),
                    parent: plain.parent(bone).map(|p| p as u16),
                    translation: (plain.bind(bone) - from).to_array(),
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    relaxed: [0.0, 0.0, 0.0, 1.0],
                    relaxed_offset: [0.0; 3],
                    role: None,
                    twist: None,
                }
            })
            .collect();
        for side in Side::BOTH {
            let (hand, suffix) = (
                plain.arm(side).end,
                if side == Side::Left { "l" } else { "r" },
            );
            for (finger, across) in [
                ("thumb", 0.04),
                ("index", 0.025),
                ("middle", 0.008),
                ("ring", -0.01),
                ("pinky", -0.025),
            ] {
                let mut parent = hand;
                for joint in 1..=3 {
                    let step = if joint == 1 {
                        Vec3::new(side.sign() * 0.08, 0.0, across)
                    } else {
                        Vec3::new(side.sign() * 0.03, 0.0, 0.0)
                    };
                    bones.push(CookedBone {
                        name: format!("{finger}_0{joint}_{suffix}"),
                        parent: Some(parent as u16),
                        translation: step.to_array(),
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        relaxed: [0.0, 0.0, 0.0, 1.0],
                        relaxed_offset: [0.0; 3],
                        role: None,
                        twist: None,
                    });
                    parent = bones.len() - 1;
                }
            }
        }
        Rig::from_cooked(&bones).expect("rig")
    }

    #[test]
    fn each_knuckle_of_a_finger_curls_by_its_own_joint() {
        let rig = rig_with_hands();
        let mut pose = Pose::bind(&rig);
        curl_fingers(&rig, &mut pose);
        // The middle finger's first knuckle curls as a first knuckle, its second as a
        // second, by the middle finger's strength; the thumb stays as it rests.
        for (name, angle) in [
            ("middle_01_r", FINGER_CURL[0] * 0.9),
            ("middle_02_r", FINGER_CURL[1] * 0.9),
            ("middle_03_r", FINGER_CURL[2] * 0.9),
            ("index_01_l", FINGER_CURL[0] * 0.7),
            ("pinky_02_l", FINGER_CURL[1] * 1.15),
            ("thumb_01_r", 0.0),
            ("thumb_02_l", 0.0),
        ] {
            let bone = rig
                .find(name)
                .unwrap_or_else(|| panic!("{name} is on the rig"));
            let curled = pose.rotations[bone].angle_between(Quat::IDENTITY);
            assert!(
                (curled - angle).abs() < 1e-4,
                "{name} curls {curled}, not {angle}"
            );
        }
    }
}
