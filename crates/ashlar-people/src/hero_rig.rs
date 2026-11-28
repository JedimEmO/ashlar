//! Semantic bone role inference and `HeroRig` synthesis (twist bones, jaw,
//! and left/right eye joints).
//!
//! Any `.bodypack` can declare its own `BoneRole`s and `TwistDriver`s directly
//! in its manifest (e.g. via `pack-gltf`). For legacy `.bodypack` v2 files or
//! packs authored at `GameStandard` complexity, [`infer_bone_role`] maps
//! common naming conventions (MakeHuman/HM08, UE Mannequin, Mixamo, Rigify,
//! VRM, synthetic) onto semantic [`BoneRole`]s, and [`ensure_hero_rig`]
//! upgrades a pack with forearm/upperarm/thigh/calf twist bones, a `jaw`
//! bone, and `eye_l`/`eye_r` bones when `RigProfile::HeroRig` is requested.

use glam::{Quat, Vec3};

use crate::{
    MAX_JOINTS,
    eval::normalize_weights,
    pack::{BodyPack, BoneRole, BoneTemplate, LandmarkRule, TwistDriver},
};

/// Infer a semantic [`BoneRole`] from a bone name across HM08, UE Mannequin,
/// Mixamo, Rigify, VRM, and synthetic naming conventions.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn infer_bone_role(name: &str) -> Option<BoneRole> {
    let raw = name.trim();
    let lower = raw
        .strip_prefix("mixamorig:")
        .or_else(|| raw.strip_prefix("DEF-"))
        .or_else(|| raw.strip_prefix("ORG-"))
        .unwrap_or(raw)
        .to_ascii_lowercase();
    let clean = lower.replace(['.', '-'], "_");

    if clean.contains("twist") {
        return Some(BoneRole::Twist);
    }
    match clean.as_str() {
        "root" | "armature" => return Some(BoneRole::Root),
        "pelvis" | "hips" | "hip" => return Some(BoneRole::Pelvis),
        "spine" | "spine_01" | "spine1" => return Some(BoneRole::Spine(0)),
        "spine_02" | "spine2" => return Some(BoneRole::Spine(1)),
        "spine_03" | "spine3" | "chest" | "upperchest" | "upper_chest" => {
            return Some(BoneRole::Spine(2));
        }
        "neck" | "neck_01" | "neck1" => return Some(BoneRole::Neck(0)),
        "neck_02" | "neck2" => return Some(BoneRole::Neck(1)),
        "head" => return Some(BoneRole::Head),
        "jaw" | "chin" => return Some(BoneRole::Jaw),
        "eye_l" | "lefteye" | "left_eye" | "eye_left" => return Some(BoneRole::EyeLeft),
        "eye_r" | "righteye" | "right_eye" | "eye_right" => return Some(BoneRole::EyeRight),
        "clavicle_l" | "shoulder_l" | "leftshoulder" | "left_shoulder" => {
            return Some(BoneRole::ClavicleLeft);
        }
        "clavicle_r" | "shoulder_r" | "rightshoulder" | "right_shoulder" => {
            return Some(BoneRole::ClavicleRight);
        }
        "upperarm_l" | "upper_arm_l" | "leftarm" | "left_arm" | "leftupperarm" => {
            return Some(BoneRole::UpperArmLeft);
        }
        "upperarm_r" | "upper_arm_r" | "rightarm" | "right_arm" | "rightupperarm" => {
            return Some(BoneRole::UpperArmRight);
        }
        "lowerarm_l" | "forearm_l" | "leftforearm" | "left_forearm" | "leftlowerarm" => {
            return Some(BoneRole::LowerArmLeft);
        }
        "lowerarm_r" | "forearm_r" | "rightforearm" | "right_forearm" | "rightlowerarm" => {
            return Some(BoneRole::LowerArmRight);
        }
        "hand_l" | "lefthand" | "left_hand" => return Some(BoneRole::HandLeft),
        "hand_r" | "righthand" | "right_hand" => return Some(BoneRole::HandRight),
        "thigh_l" | "leftupleg" | "left_upleg" | "leftupperleg" | "upper_leg_l" => {
            return Some(BoneRole::ThighLeft);
        }
        "thigh_r" | "rightupleg" | "right_upleg" | "rightupperleg" | "upper_leg_r" => {
            return Some(BoneRole::ThighRight);
        }
        "calf_l" | "shin_l" | "leftleg" | "left_leg" | "leftlowerleg" | "lower_leg_l" => {
            return Some(BoneRole::CalfLeft);
        }
        "calf_r" | "shin_r" | "rightleg" | "right_leg" | "rightlowerleg" | "lower_leg_r" => {
            return Some(BoneRole::CalfRight);
        }
        "foot_l" | "leftfoot" | "left_foot" => return Some(BoneRole::FootLeft),
        "foot_r" | "rightfoot" | "right_foot" => return Some(BoneRole::FootRight),
        "ball_l" | "toe_l" | "lefttoebase" | "left_toes" | "toes_l" => {
            return Some(BoneRole::ToeLeft);
        }
        "ball_r" | "toe_r" | "righttoebase" | "right_toes" | "toes_r" => {
            return Some(BoneRole::ToeRight);
        }
        _ => {}
    }

    // Fingers: `{thumb,index,middle,ring,pinky}_{01,02,03}_{l,r}` or Mixamo `lefthandindex1`.
    let left = if clean.ends_with("_l") || clean.starts_with("left") {
        Some(true)
    } else if clean.ends_with("_r") || clean.starts_with("right") {
        Some(false)
    } else {
        None
    };
    if let Some(is_left) = left {
        let finger = if clean.contains("thumb") {
            Some(0u8)
        } else if clean.contains("index") {
            Some(1)
        } else if clean.contains("middle") {
            Some(2)
        } else if clean.contains("ring") {
            Some(3)
        } else if clean.contains("pinky") || clean.contains("little") {
            Some(4)
        } else {
            None
        };
        if let Some(finger) = finger {
            let phalanx = if clean.contains("03") || clean.contains('3') || clean.contains("distal")
            {
                2
            } else {
                u8::from(
                    clean.contains("02")
                        || clean.contains('2')
                        || clean.contains("intermediate")
                        || clean.contains("middle"),
                )
            };
            return Some(BoneRole::Finger {
                left: is_left,
                finger,
                phalanx,
            });
        }
        if clean.contains("wing") {
            let seg = trailing_index(&clean).unwrap_or(0);
            return Some(BoneRole::Wing {
                left: is_left,
                segment: seg,
            });
        }
        if clean.contains("ear") {
            let seg = trailing_index(&clean).unwrap_or(0);
            return Some(BoneRole::Ear {
                left: is_left,
                segment: seg,
            });
        }
    }

    if clean.contains("tail") {
        let seg = trailing_index(&clean).unwrap_or(0);
        return Some(BoneRole::Tail(seg));
    }

    None
}

fn trailing_index(name: &str) -> Option<u8> {
    let digits: String = name
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.is_empty() {
        return None;
    }
    let ordered: String = digits.chars().rev().collect();
    ordered.parse::<u8>().ok().map(|n| n.saturating_sub(1))
}

/// Synthesize missing `HeroRig` bones (`upperarm_twist_{l,r}`,
/// `lowerarm_twist_{l,r}`, `thigh_twist_{l,r}`, `calf_twist_{l,r}`, `jaw`,
/// `eye_l`, `eye_r`) on `pack` in place, smoothly splitting limb vertex
/// weights onto the twist bones so forearm/wrist/shoulder/hip roll no longer
/// collapses skin geometry.
///
/// Idempotent: any bone role or name already present in `pack` is kept as-is.
#[allow(clippy::too_many_lines)]
pub fn ensure_hero_rig(pack: &mut BodyPack) {
    if pack.bones.is_empty() {
        return;
    }

    let find_role = |bones: &[BoneTemplate], role: &BoneRole| -> Option<u16> {
        bones
            .iter()
            .position(|b| b.role.as_ref() == Some(role))
            .map(|i| i as u16)
    };
    let has_name = |bones: &[BoneTemplate], name: &str| {
        bones.iter().any(|b| b.name.eq_ignore_ascii_case(name))
    };

    // 1. Add twist bones along major 2-segment limbs and redistribute skin weights
    //    smoothly along each bone's axis.
    let twist_specs: [(&str, BoneRole, BoneRole, f32, bool); 8] = [
        // (name, parent_role, child_role, twist_weight, distal_weighted)
        (
            "upperarm_twist_l",
            BoneRole::UpperArmLeft,
            BoneRole::LowerArmLeft,
            0.5,
            false,
        ),
        (
            "upperarm_twist_r",
            BoneRole::UpperArmRight,
            BoneRole::LowerArmRight,
            0.5,
            false,
        ),
        (
            "lowerarm_twist_l",
            BoneRole::LowerArmLeft,
            BoneRole::HandLeft,
            0.5,
            true,
        ),
        (
            "lowerarm_twist_r",
            BoneRole::LowerArmRight,
            BoneRole::HandRight,
            0.5,
            true,
        ),
        (
            "thigh_twist_l",
            BoneRole::ThighLeft,
            BoneRole::CalfLeft,
            0.5,
            false,
        ),
        (
            "thigh_twist_r",
            BoneRole::ThighRight,
            BoneRole::CalfRight,
            0.5,
            false,
        ),
        (
            "calf_twist_l",
            BoneRole::CalfLeft,
            BoneRole::FootLeft,
            0.5,
            true,
        ),
        (
            "calf_twist_r",
            BoneRole::CalfRight,
            BoneRole::FootRight,
            0.5,
            true,
        ),
    ];

    for (twist_name, parent_role, child_role, weight, distal) in twist_specs {
        if pack.bones.len() >= MAX_JOINTS || has_name(&pack.bones, twist_name) {
            continue;
        }
        let Some(parent_idx) = find_role(&pack.bones, &parent_role) else {
            continue;
        };
        let Some(child_idx) = find_role(&pack.bones, &child_role) else {
            continue;
        };
        let parent_head = pack.bones[parent_idx as usize]
            .head
            .evaluate(&pack.mesh.positions);
        let child_head = pack.bones[child_idx as usize]
            .head
            .evaluate(&pack.mesh.positions);
        let seg = child_head - parent_head;
        let seg_len_sq = seg.length_squared();
        if seg_len_sq < 1e-6 {
            continue;
        }
        let twist_idx = pack.bones.len() as u16;
        let parent_rot = pack.bones[parent_idx as usize].world_bind_rotation;
        // Anchor twist bone halfway along the segment via landmark offset from parent.
        let mut head_rule = pack.bones[parent_idx as usize].head.clone();
        head_rule.offset += seg * 0.5;
        let tail_rule = pack.bones[child_idx as usize].head.clone();
        let source_bone = if distal { child_idx } else { parent_idx };
        pack.bones.push(BoneTemplate {
            name: twist_name.to_owned(),
            parent: Some(parent_idx),
            head: head_rule,
            tail: tail_rule,
            world_bind_rotation: parent_rot,
            role: Some(BoneRole::Twist),
            twist: Some(TwistDriver {
                source_bone,
                weight,
            }),
        });

        // Smoothly transfer a portion of parent_idx weight onto twist_idx along the
        // bone segment (distal: near wrist/ankle; proximal: near shoulder/hip).
        for (vi, pos) in pack.mesh.positions.iter().enumerate() {
            let ji = &mut pack.mesh.joint_indices[vi];
            let jw = &mut pack.mesh.joint_weights[vi];
            let Some(slot) = ji
                .iter()
                .zip(jw.iter())
                .position(|(&j, &w)| j == parent_idx && w > 1e-4)
            else {
                continue;
            };
            let t = ((*pos - parent_head).dot(seg) / seg_len_sq).clamp(0.0, 1.0);
            let share = if distal {
                // Forearm/calf twist ramps from 0 at elbow/knee to 0.75 at wrist/ankle.
                (t * t * (3.0 - 2.0 * t)) * 0.75
            } else {
                // Upper-arm/thigh twist peaks near the proximal shoulder/hip.
                ((1.0 - t).powi(2)) * 0.65
            };
            if share <= 0.02 {
                continue;
            }
            let moved = jw[slot] * share;
            jw[slot] -= moved;
            // Insert into an empty or weakest slot.
            if let Some(empty) = jw.iter().position(|&w| w <= 1e-6) {
                ji[empty] = twist_idx;
                jw[empty] = moved;
            } else if let Some((weakest, _)) = jw
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != slot)
                .min_by(|a, b| a.1.total_cmp(b.1))
                && moved > jw[weakest]
            {
                ji[weakest] = twist_idx;
                jw[weakest] = moved;
            }
            *jw = normalize_weights(*jw);
        }
    }

    // 2. Add `jaw` bone under `head` if missing.
    if pack.bones.len() < MAX_JOINTS
        && find_role(&pack.bones, &BoneRole::Jaw).is_none()
        && let Some(head_idx) = find_role(&pack.bones, &BoneRole::Head)
    {
        let head_rot = pack.bones[head_idx as usize].world_bind_rotation;
        let jaw_offset = Vec3::new(0.0, -0.02, 0.025);
        let mut head_rule = pack.bones[head_idx as usize].head.clone();
        head_rule.offset += jaw_offset;
        let mut tail_rule = head_rule.clone();
        tail_rule.offset += Vec3::new(0.0, -0.045, 0.065);
        pack.bones.push(BoneTemplate {
            name: "jaw".to_owned(),
            parent: Some(head_idx),
            head: head_rule,
            tail: tail_rule,
            world_bind_rotation: head_rot,
            role: Some(BoneRole::Jaw),
            twist: None,
        });
    }

    // 3. Add `eye_l` / `eye_r` bones under `head` from eye anchors (or head offset fallback)
    //    if missing, and re-bind `pack.eyes` templates to those dedicated bones when present.
    if let Some(head_idx) = find_role(&pack.bones, &BoneRole::Head) {
        let head_rot = pack.bones[head_idx as usize].world_bind_rotation;
        let head_landmark = pack.bones[head_idx as usize].head.clone();
        let eye_verts = pack.eyes.clone();
        let mut add_eye = |name: &str,
                           role: BoneRole,
                           verts: Option<&[u32]>,
                           fallback_offset: Vec3|
         -> Option<u16> {
            if let Some(existing) = find_role(&pack.bones, &role) {
                return Some(existing);
            }
            if pack.bones.len() >= MAX_JOINTS {
                return None;
            }
            let idx = pack.bones.len() as u16;
            let head_rule = match verts {
                Some(v) if !v.is_empty() => LandmarkRule {
                    vertices: v.to_vec(),
                    offset: Vec3::ZERO,
                },
                _ => {
                    let mut rule = head_landmark.clone();
                    rule.offset += fallback_offset;
                    rule
                }
            };
            let mut tail_rule = head_rule.clone();
            tail_rule.offset += Vec3::new(0.0, 0.0, 0.02);
            pack.bones.push(BoneTemplate {
                name: name.to_owned(),
                parent: Some(head_idx),
                head: head_rule,
                tail: tail_rule,
                world_bind_rotation: if head_rot.length_squared() > 1e-6 {
                    head_rot
                } else {
                    Quat::IDENTITY
                },
                role: Some(role),
                twist: None,
            });
            Some(idx)
        };
        let left_v = eye_verts.as_ref().map(|e| e[0].vertices.as_slice());
        let right_v = eye_verts.as_ref().map(|e| e[1].vertices.as_slice());
        let eye_l = add_eye(
            "eye_l",
            BoneRole::EyeLeft,
            left_v,
            Vec3::new(0.032, 0.065, 0.085),
        );
        let eye_r = add_eye(
            "eye_r",
            BoneRole::EyeRight,
            right_v,
            Vec3::new(-0.032, 0.065, 0.085),
        );
        if let (Some(l_bone), Some(r_bone), Some(eyes)) = (eye_l, eye_r, pack.eyes.as_mut()) {
            eyes[0].bone = l_bone;
            eyes[1].bone = r_bone;
        }
    }
}
