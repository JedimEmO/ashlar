//! Semantic bone role inference and `HeroRig` synthesis (twist bones and
//! left/right eye joints).
//!
//! Any `.bodypack` can declare its own `BoneRole`s and `TwistDriver`s directly
//! in its manifest (e.g. via `pack-gltf`). For packs that do not, [`infer_bone_role`]
//! maps common naming conventions (MakeHuman/HM08, UE Mannequin, Mixamo, Rigify,
//! VRM, synthetic) onto semantic [`BoneRole`]s, and [`ensure_hero_rig`]
//! adds forearm, upper-arm, thigh and calf twist bones and `eye_l`/`eye_r`
//! bones when `RigProfile::HeroRig` is requested.

use glam::{Quat, Vec3};

use crate::{
    MAX_JOINTS,
    eval::normalize_weights,
    pack::{BodyPack, BoneRole, BoneTemplate, EyeTemplate, LandmarkRule, PackAbility, TwistDriver},
};

/// Infer a semantic [`BoneRole`] from a bone name across HM08, UE Mannequin,
/// Mixamo, Rigify, VRM, and synthetic naming conventions.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn infer_bone_role(name: &str) -> Option<BoneRole> {
    let raw = strip_rig_prefix(name.trim());
    let clean = raw.to_ascii_lowercase().replace(['.', '-'], "_");
    let tokens = name_tokens(raw);
    let has = |word: &str| tokens.iter().any(|t| t == word);

    // UE `lowerarm_twist_01_l` and HumanIK `LeftForeArmRoll` are both roll helpers.
    if has("twist") || has("roll") {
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

    // Everything below matches whole tokens, so `forearm` is not an ear, `spring` is not a
    // ring finger and `ponytail` is not a tail.
    let side_at = tokens
        .iter()
        .position(|t| matches!(t.as_str(), "l" | "left" | "r" | "right"));
    let left = side_at.map(|i| matches!(tokens[i].as_str(), "l" | "left"));

    // A Blender duplicate suffix after the side (`ear.L.001`) is the next segment of an
    // unnumbered chain; any other number is a 1-based index (`index_01_l`, `LeftHandIndex1`).
    let last = tokens.len().checked_sub(1);
    let blender_suffix = match (side_at, last) {
        (Some(side), Some(last))
            if last == side + 1 && tokens[last].len() == 3 && is_number(&tokens[last]) =>
        {
            tokens[last].parse::<u8>().ok()
        }
        _ => None,
    };
    let index = tokens
        .iter()
        .enumerate()
        .filter(|&(i, t)| is_number(t) && !(blender_suffix.is_some() && Some(i) == last))
        .find_map(|(_, t)| t.parse::<u8>().ok())
        .map(|n| n.saturating_sub(1));
    let segment = index
        .unwrap_or(0)
        .saturating_add(blender_suffix.unwrap_or(0));

    if let Some(is_left) = left {
        // `middle` names the finger, never the phalanx.
        let finger = if has("thumb") {
            Some(0u8)
        } else if has("index") {
            Some(1)
        } else if has("middle") {
            Some(2)
        } else if has("ring") {
            Some(3)
        } else if has("pinky") || has("little") {
            Some(4)
        } else {
            None
        };
        if let Some(finger) = finger {
            let phalanx = if has("proximal") || has("metacarpal") {
                0
            } else if has("intermediate") {
                1
            } else if has("distal") {
                2
            } else {
                index.unwrap_or(0)
            };
            // Mixamo's `LeftHandIndex4` is the fingertip's end bone, not a phalanx.
            if phalanx > 2 {
                return None;
            }
            return Some(BoneRole::Finger {
                left: is_left,
                finger,
                phalanx,
            });
        }
        if has("wing") {
            return Some(BoneRole::Wing {
                left: is_left,
                segment,
            });
        }
        if has("ear") {
            return Some(BoneRole::Ear {
                left: is_left,
                segment,
            });
        }
    }

    if has("tail") {
        return Some(BoneRole::Tail(segment));
    }

    None
}

/// Drops a namespace (`mixamorig:`, `mixamorig1:`) and a Rigify layer prefix (`DEF-`).
fn strip_rig_prefix(name: &str) -> &str {
    let name = name.rsplit_once(':').map_or(name, |(_, rest)| rest);
    ["DEF-", "ORG-", "MCH-", "DEF_", "ORG_", "MCH_"]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name)
}

fn is_number(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit())
}

/// Lower-case words of a bone name, split at separators, at camelCase humps and between
/// letters and digits: `LeftHandIndex1` is `left hand index 1`, `f_middle.01.L` is
/// `f middle 01 l`.
fn name_tokens(name: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            prev = None;
            continue;
        }
        let boundary = prev.is_some_and(|p| {
            (p.is_ascii_lowercase() && c.is_ascii_uppercase())
                || (p.is_ascii_digit() != c.is_ascii_digit())
        });
        if boundary && !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
        current.push(c.to_ascii_lowercase());
        prev = Some(c);
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    // A Mixamo name written in lower case (`lefthandindex1`) has no humps to split at.
    let mut split = Vec::with_capacity(tokens.len());
    for token in tokens {
        let mut rest = token.as_str();
        for word in ["left", "right", "hand"] {
            if let Some(tail) = rest.strip_prefix(word)
                && !tail.is_empty()
            {
                split.push(word.to_owned());
                rest = tail;
            }
        }
        split.push(rest.to_owned());
    }
    split
}

/// Synthesize missing `HeroRig` bones (`upperarm_twist_{l,r}`,
/// `lowerarm_twist_{l,r}`, `thigh_twist_{l,r}`, `calf_twist_{l,r}`, `eye_l`,
/// `eye_r`) on `pack` in place, smoothly splitting limb vertex weights onto the
/// twist bones so forearm, wrist, shoulder and hip roll do not collapse the skin.
///
/// A limb that already has a twist bone (by role, or by the name this would give it)
/// keeps it and gets no second one, and an eye bone already present is kept. No jaw is
/// added: a jaw bone nothing is weighted to would move nothing, and the mouth opens
/// with the `jawOpen` morph.
pub fn ensure_hero_rig(pack: &mut BodyPack) {
    if let Some(rig) = hero_rig(pack) {
        pack.bones = rig.bones;
        pack.mesh.joint_indices = rig.joint_indices;
        pack.mesh.joint_weights = rig.joint_weights;
        pack.eyes = rig.eyes;
    }
}

/// The bones, skin weights and eye bindings [`ensure_hero_rig`] gives a pack, built
/// without touching the pack (its morphs and mesh are not copied).
pub(crate) struct HeroRig {
    pub(crate) bones: Vec<BoneTemplate>,
    pub(crate) joint_indices: Vec<[u16; 4]>,
    pub(crate) joint_weights: Vec<[f32; 4]>,
    pub(crate) eyes: Option<[EyeTemplate; 2]>,
}

/// What [`ensure_hero_rig`] would change on `pack`, or `None` when it has every bone
/// already.
#[allow(clippy::too_many_lines)]
pub(crate) fn hero_rig(pack: &BodyPack) -> Option<HeroRig> {
    if pack.bones.is_empty() {
        return None;
    }
    let positions = &pack.mesh.positions;
    let mut bones = pack.bones.clone();
    let mut joints: Option<(Vec<[u16; 4]>, Vec<[f32; 4]>)> = None;
    let mut eyes = pack.eyes.clone();

    let find_role = |bones: &[BoneTemplate], role: &BoneRole| -> Option<u16> {
        bones
            .iter()
            .position(|b| b.role.as_ref() == Some(role))
            .map(|i| i as u16)
    };

    // 1. Twist bones along the two-segment limbs, taking a share of the limb's skin
    //    weight that ramps along the bone.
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
        if bones.len() >= MAX_JOINTS {
            break;
        }
        let Some(parent_idx) = find_role(&bones, &parent_role) else {
            continue;
        };
        let Some(child_idx) = find_role(&bones, &child_role) else {
            continue;
        };
        // UE's `lowerarm_twist_01_l` and HumanIK's `LeftForeArmRoll` are the twist bone
        // this would add.
        let has_twist = bones.iter().any(|b| {
            b.name.eq_ignore_ascii_case(twist_name)
                || (b.role == Some(BoneRole::Twist) && b.parent == Some(parent_idx))
        });
        if has_twist {
            continue;
        }
        let parent_head = bones[parent_idx as usize].head.evaluate(positions);
        let child_head = bones[child_idx as usize].head.evaluate(positions);
        let seg = child_head - parent_head;
        let seg_len_sq = seg.length_squared();
        if seg_len_sq < 1e-6 {
            continue;
        }
        let twist_idx = bones.len() as u16;
        let parent_rot = bones[parent_idx as usize].world_bind_rotation;
        // The twist bone sits halfway along the segment, as an offset from the parent's head.
        let mut head_rule = bones[parent_idx as usize].head.clone();
        head_rule.offset += seg * 0.5;
        let tail_rule = bones[child_idx as usize].head.clone();
        let source_bone = if distal { child_idx } else { parent_idx };
        bones.push(BoneTemplate {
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

        let (joint_indices, joint_weights) = joints.get_or_insert_with(|| {
            (
                pack.mesh.joint_indices.clone(),
                pack.mesh.joint_weights.clone(),
            )
        });
        for ((pos, ji), jw) in positions
            .iter()
            .zip(joint_indices.iter_mut())
            .zip(joint_weights.iter_mut())
        {
            let t = ((*pos - parent_head).dot(seg) / seg_len_sq).clamp(0.0, 1.0);
            let share = if distal {
                // Forearm and calf twist ramps from 0 at the elbow or knee to 0.75 at the
                // wrist or ankle.
                (t * t * (3.0 - 2.0 * t)) * 0.75
            } else {
                // Upper-arm and thigh twist peaks at the shoulder or hip.
                ((1.0 - t).powi(2)) * 0.65
            };
            move_weight_share(ji, jw, parent_idx, twist_idx, share);
        }
    }

    // 2. Eye bones under the head from the eye anchors (or an offset from the head),
    //    and the eye templates re-bound to them. Only a pack with eyes, or one of the
    //    library's people, has eyes to put them at: an offset from the head is a human's.
    //    The offset is for a figure of 1.75 m, and is taken in proportion to the pack's.
    let figure = pack.figure_height();
    let size = if figure > 1e-4 { figure / 1.75 } else { 1.0 };
    if let Some(head_idx) = find_role(&bones, &BoneRole::Head)
        .filter(|_| pack.eyes.is_some() || pack.has(PackAbility::GeneratedFace))
    {
        let head_rot = bones[head_idx as usize].world_bind_rotation;
        let head_landmark = bones[head_idx as usize].head.clone();
        let eye_verts = pack.eyes.clone();
        let mut add_eye = |name: &str,
                           role: BoneRole,
                           verts: Option<&[u32]>,
                           fallback_offset: Vec3|
         -> Option<u16> {
            if let Some(existing) = find_role(&bones, &role) {
                return Some(existing);
            }
            if bones.len() >= MAX_JOINTS {
                return None;
            }
            let idx = bones.len() as u16;
            let head_rule = match verts {
                Some(v) if !v.is_empty() => LandmarkRule {
                    vertices: v.to_vec(),
                    offset: Vec3::ZERO,
                },
                _ => {
                    let mut rule = head_landmark.clone();
                    rule.offset += fallback_offset * size;
                    rule
                }
            };
            let mut tail_rule = head_rule.clone();
            tail_rule.offset += Vec3::new(0.0, 0.0, 0.02) * size;
            bones.push(BoneTemplate {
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
        if let (Some(l_bone), Some(r_bone), Some(eyes)) = (eye_l, eye_r, eyes.as_mut()) {
            eyes[0].bone = l_bone;
            eyes[1].bone = r_bone;
        }
    }

    let eyes_moved = match (&eyes, &pack.eyes) {
        (Some(new), Some(old)) => new[0].bone != old[0].bone || new[1].bone != old[1].bone,
        _ => false,
    };
    if bones.len() == pack.bones.len() && !eyes_moved {
        return None;
    }
    let (joint_indices, joint_weights) = joints.unwrap_or_else(|| {
        (
            pack.mesh.joint_indices.clone(),
            pack.mesh.joint_weights.clone(),
        )
    });
    Some(HeroRig {
        bones,
        joint_indices,
        joint_weights,
        eyes,
    })
}

/// Moves `share` of the weight a vertex gives bone `from` onto bone `to`. With all four
/// influences taken, `to` replaces the weakest other influence when it would outweigh it,
/// and that influence's weight goes to `from`; otherwise the share stays on `from`. The
/// weights' sum does not change.
fn move_weight_share(ji: &mut [u16; 4], jw: &mut [f32; 4], from: u16, to: u16, share: f32) {
    if share <= 0.02 {
        return;
    }
    let Some(slot) = ji
        .iter()
        .zip(jw.iter())
        .position(|(&j, &w)| j == from && w > 1e-4)
    else {
        return;
    };
    let moved = jw[slot] * share;
    if let Some(empty) = (0..4).find(|&i| i != slot && jw[i] <= 1e-6) {
        jw[slot] -= moved;
        ji[empty] = to;
        jw[empty] = moved;
    } else if let Some(weakest) = (0..4)
        .filter(|&i| i != slot)
        .min_by(|&a, &b| jw[a].total_cmp(&jw[b]))
        && moved > jw[weakest]
    {
        jw[slot] += jw[weakest] - moved;
        ji[weakest] = to;
        jw[weakest] = moved;
    } else {
        return;
    }
    *jw = normalize_weights(*jw);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_synthetic_pack;

    fn finger(left: bool, finger: u8, phalanx: u8) -> BoneRole {
        BoneRole::Finger {
            left,
            finger,
            phalanx,
        }
    }

    #[test]
    fn hm08_and_ue_names_give_each_finger_its_own_phalanges() {
        for (name, role) in [
            ("middle_01_l", Some(finger(true, 2, 0))),
            ("middle_02_l", Some(finger(true, 2, 1))),
            ("middle_03_l", Some(finger(true, 2, 2))),
            ("middle_01_r", Some(finger(false, 2, 0))),
            ("thumb_01_l", Some(finger(true, 0, 0))),
            ("thumb_03_r", Some(finger(false, 0, 2))),
            ("index_02_r", Some(finger(false, 1, 1))),
            ("ring_01_l", Some(finger(true, 3, 0))),
            ("ring_03_l", Some(finger(true, 3, 2))),
            ("pinky_02_r", Some(finger(false, 4, 1))),
            ("lowerarm_twist_01_l", Some(BoneRole::Twist)),
            ("thigh_twist_01_r", Some(BoneRole::Twist)),
            ("upperarm_l", Some(BoneRole::UpperArmLeft)),
            ("lowerarm_r", Some(BoneRole::LowerArmRight)),
            ("ball_l", Some(BoneRole::ToeLeft)),
            ("spine_02", Some(BoneRole::Spine(1))),
        ] {
            assert_eq!(infer_bone_role(name), role, "{name}");
        }
    }

    #[test]
    fn mixamo_names_are_read_by_their_words() {
        for (name, role) in [
            ("mixamorig:LeftHandMiddle1", Some(finger(true, 2, 0))),
            ("mixamorig:LeftHandMiddle2", Some(finger(true, 2, 1))),
            ("mixamorig1:RightHandMiddle3", Some(finger(false, 2, 2))),
            ("mixamorig:LeftHandRing2", Some(finger(true, 3, 1))),
            ("LeftHandThumb1", Some(finger(true, 0, 0))),
            ("lefthandindex1", Some(finger(true, 1, 0))),
            ("mixamorig:LeftHandIndex4", None),
            ("mixamorig:LeftForeArmRoll", Some(BoneRole::Twist)),
            ("mixamorig:LeftForeArm", Some(BoneRole::LowerArmLeft)),
            ("mixamorig:RightUpLeg", Some(BoneRole::ThighRight)),
            ("mixamorig:Hips", Some(BoneRole::Pelvis)),
        ] {
            assert_eq!(infer_bone_role(name), role, "{name}");
        }
    }

    #[test]
    fn rigify_names_are_read_by_their_words() {
        for (name, role) in [
            ("DEF-f_middle.01.L", Some(finger(true, 2, 0))),
            ("DEF-f_middle.02.L", Some(finger(true, 2, 1))),
            ("DEF-thumb.02.R", Some(finger(false, 0, 1))),
            ("DEF-f_pinky.03.R", Some(finger(false, 4, 2))),
            (
                "DEF-ear.L",
                Some(BoneRole::Ear {
                    left: true,
                    segment: 0,
                }),
            ),
            (
                "DEF-ear.L.001",
                Some(BoneRole::Ear {
                    left: true,
                    segment: 1,
                }),
            ),
            ("DEF-forearm.L", Some(BoneRole::LowerArmLeft)),
            ("DEF-upper_arm.R", Some(BoneRole::UpperArmRight)),
            ("ORG-eye.L", Some(BoneRole::EyeLeft)),
        ] {
            assert_eq!(infer_bone_role(name), role, "{name}");
        }
    }

    #[test]
    fn a_word_inside_another_word_is_not_read() {
        for name in [
            "spring_l",
            "earring_l",
            "ponytail_01",
            "ponytail_02",
            "headband",
        ] {
            assert_eq!(infer_bone_role(name), None, "{name}");
        }
        assert_eq!(infer_bone_role("forearm_roll_l"), Some(BoneRole::Twist));
        assert_eq!(infer_bone_role("tail_01"), Some(BoneRole::Tail(0)));
        assert_eq!(infer_bone_role("Tail2"), Some(BoneRole::Tail(1)));
        assert_eq!(
            infer_bone_role("wing_02_r"),
            Some(BoneRole::Wing {
                left: false,
                segment: 1,
            })
        );
    }

    fn twist_bones_on(pack: &BodyPack, parent: u16) -> usize {
        pack.bones
            .iter()
            .filter(|b| b.role == Some(BoneRole::Twist) && b.parent == Some(parent))
            .count()
    }

    #[test]
    fn a_limb_with_a_twist_bone_by_role_gets_no_second_one() {
        let mut pack = build_synthetic_pack();
        let forearm = pack
            .bone_by_role(&BoneRole::LowerArmLeft)
            .expect("a left forearm");
        let mut roll = pack.bones[forearm as usize].clone();
        roll.name = "LeftForeArmRoll".into();
        roll.parent = Some(forearm);
        roll.role = infer_bone_role(&roll.name);
        roll.twist = None;
        pack.bones.push(roll);

        ensure_hero_rig(&mut pack);
        assert_eq!(twist_bones_on(&pack, forearm), 1);
        let other = pack
            .bone_by_role(&BoneRole::LowerArmRight)
            .expect("a right forearm");
        assert_eq!(twist_bones_on(&pack, other), 1);
        assert!(!pack.bones.iter().any(|b| b.name == "lowerarm_twist_l"));

        let bones = pack.bones.len();
        ensure_hero_rig(&mut pack);
        assert_eq!(pack.bones.len(), bones, "a second upgrade adds nothing");
    }

    #[test]
    fn no_jaw_is_added() {
        let mut pack = build_synthetic_pack();
        pack.bones.retain(|b| b.role != Some(BoneRole::Jaw));
        ensure_hero_rig(&mut pack);
        assert!(pack.bone_by_role(&BoneRole::Jaw).is_none());
        assert!(pack.bone_by_role(&BoneRole::EyeLeft).is_some());
        assert!(pack.bone_by_role(&BoneRole::EyeRight).is_some());
    }

    #[test]
    fn a_full_vertex_keeps_its_share_when_the_twist_bone_takes_a_slot() {
        // The weakest other influence gives way: its weight goes to the limb, and the
        // twist bone takes the share.
        let mut ji = [3_u16, 7, 8, 9];
        let mut jw = [0.55_f32, 0.25, 0.15, 0.05];
        move_weight_share(&mut ji, &mut jw, 3, 20, 0.5);
        assert_eq!(ji, [3, 7, 8, 20]);
        let expected = [0.55 - 0.275 + 0.05, 0.25, 0.15, 0.275];
        for (w, e) in jw.iter().zip(expected) {
            assert!((w - e).abs() < 1e-6, "{jw:?}");
        }

        // A share smaller than every other influence stays on the limb.
        let mut ji = [3_u16, 7, 8, 9];
        let mut jw = [0.1_f32, 0.3, 0.3, 0.3];
        move_weight_share(&mut ji, &mut jw, 3, 20, 0.5);
        assert_eq!(ji, [3, 7, 8, 9]);
        assert_eq!(jw, [0.1, 0.3, 0.3, 0.3]);

        // An empty slot takes the share.
        let mut ji = [3_u16, 7, 0, 0];
        let mut jw = [0.8_f32, 0.2, 0.0, 0.0];
        move_weight_share(&mut ji, &mut jw, 3, 20, 0.25);
        assert_eq!(ji, [3, 7, 20, 0]);
        assert!((jw[0] - 0.6).abs() < 1e-6 && (jw[2] - 0.2).abs() < 1e-6);
        assert!((jw.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn eye_bones_go_only_to_a_human_and_at_its_own_size() {
        let find = |pack: &BodyPack, name: &str| pack.bones.iter().position(|b| b.name == name);
        // The library's person, at half the size: the eye's offset from the head is half
        // the full-size one.
        let mut small = build_synthetic_pack();
        for p in &mut small.mesh.positions {
            *p *= 0.5;
        }
        let size = small.figure_height() / 1.75;
        ensure_hero_rig(&mut small);
        let eye = find(&small, "eye_l").expect("an eye");
        let head = small.bone_by_role(&BoneRole::Head).expect("a head") as usize;
        let offset = small.bones[eye].head.offset - small.bones[head].head.offset;
        assert!(
            offset.distance(Vec3::new(0.032, 0.065, 0.085) * size) < 1e-6,
            "{offset} at a size of {size}"
        );
        // A pack that is not one of the library's people has no eyes to put bones at.
        let mut other = build_synthetic_pack();
        other.head_swap = None;
        ensure_hero_rig(&mut other);
        assert!(find(&other, "eye_l").is_none());
        assert!(
            find(&other, "lowerarm_twist_l").is_some(),
            "its limbs still twist"
        );
    }
}
