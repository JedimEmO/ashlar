//! A skeleton measured for animation, with semantic role lookup, non-identity bind
//! rotation support, twist-bone distribution, and eye/jaw articulation.

use ashlar_people::{BoneRole, FittedSkeleton, cooked::CookedBone, infer_bone_role};
use glam::{Quat, Vec3};

use crate::pose::Pose;

/// Left or right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
}

/// A three-joint limb: hip, knee and ankle, or shoulder, elbow and wrist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// One twist bone driven automatically from a parent or child joint's roll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwistLink {
    /// Twist bone index.
    pub bone: usize,
    /// Parent limb bone index (whose frame this twist bone lives under).
    pub parent: usize,
    /// Source bone whose twist is read (`parent` for proximal, child joint for distal).
    pub source: usize,
    /// Fraction of source twist applied (typically `0.5` distal or `-0.5` counter-twist proximal).
    pub weight: f32,
    /// True for distal twist (forearm→hand, calf→foot), false for proximal (upperarm, thigh).
    pub distal: bool,
}

/// Eyelid morph target follow weights produced by [`Rig::apply_eye_gaze`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EyeLidFollow {
    /// Upper-lid lift (`eyeLookUpLeft` / `eyeLookUpRight`), `0..=1`.
    pub look_up: f32,
    /// Upper-lid droop (`eyeLookDownLeft` / `eyeLookDownRight`), `0..=1`.
    pub look_down: f32,
    /// Subtle downward-gaze lid closure contribution for `eyeBlinkLeft` / `eyeBlinkRight`.
    pub blink_follow: f32,
}

/// A fitted skeleton with the bones an animation needs looked up once.
///
/// Positions are in character space in the bind pose: metres, `+Y` up, `+Z` forward,
/// the ground at `y = 0`. Supports arbitrary non-identity bind rotations (`world_bind_rotation`)
/// as well as semantic [`BoneRole`] matching across HM08, UE Mannequin, Mixamo, Rigify, and VRM.
#[derive(Clone, Debug)]
pub struct Rig {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    roles: Vec<Option<BoneRole>>,
    bind: Vec<Vec3>,
    bind_world_rotations: Vec<Quat>,
    bind_local_rotations: Vec<Quat>,
    /// Hip bone, the root of the body's motion.
    pub pelvis: usize,
    /// Spine bones from the lowest up.
    pub spine: Vec<usize>,
    /// Neck bone.
    pub neck: Option<usize>,
    /// Head bone.
    pub head: Option<usize>,
    /// Jaw bone, when the rig provides one (`HeroRig` or custom pack).
    pub jaw: Option<usize>,
    /// Left and right eye bones, when the rig provides them.
    eyes: [Option<usize>; 2],
    clavicles: [Option<usize>; 2],
    arms: [Limb; 2],
    legs: [Limb; 2],
    /// Twist bones discovered on the skeleton for automatic roll distribution.
    twist_links: Vec<TwistLink>,
}

impl Rig {
    /// Measures a skeleton, or returns `None` when it lacks a pelvis, an arm or a leg.
    #[must_use]
    pub fn new(skeleton: &FittedSkeleton) -> Option<Self> {
        let count = skeleton.bones.len();
        let mut world_rots = Vec::with_capacity(count);
        for (i, b) in skeleton.bones.iter().enumerate() {
            let parent_rot = b
                .parent
                .and_then(|p| world_rots.get(usize::from(p)).copied())
                .unwrap_or(Quat::IDENTITY);
            let local = b.local_rotation;
            world_rots.push((parent_rot * local).normalize());
            let _ = i;
        }
        Self::from_parts(
            skeleton.bones.iter().map(|b| b.name.clone()).collect(),
            skeleton
                .bones
                .iter()
                .map(|b| b.parent.map(usize::from))
                .collect(),
            skeleton.bones.iter().map(|b| b.world_position).collect(),
            world_rots,
            skeleton.bones.iter().map(|b| b.local_rotation).collect(),
        )
    }

    /// Measures a cooked skeleton, its bones parents before children, or returns `None`
    /// when it lacks a pelvis, an arm or a leg, or a bone's parent comes after it.
    #[must_use]
    pub fn from_cooked(bones: &[CookedBone]) -> Option<Self> {
        let mut placed: Vec<(Vec3, Quat)> = Vec::with_capacity(bones.len());
        let mut local_rots = Vec::with_capacity(bones.len());
        for (index, bone) in bones.iter().enumerate() {
            let (at, turned) = match bone.parent.map(usize::from) {
                Some(parent) if parent < index => placed[parent],
                Some(_) => return None,
                None => (Vec3::ZERO, Quat::IDENTITY),
            };
            let local = Quat::from_array(bone.rotation).normalize();
            local_rots.push(local);
            placed.push((
                at + turned * Vec3::from_array(bone.translation),
                (turned * local).normalize(),
            ));
        }
        let bind = placed.iter().map(|(at, _)| *at).collect();
        let world_rots = placed.into_iter().map(|(_, rot)| rot).collect();
        Self::from_parts(
            bones.iter().map(|b| b.name.clone()).collect(),
            bones.iter().map(|b| b.parent.map(usize::from)).collect(),
            bind,
            world_rots,
            local_rots,
        )
    }

    #[allow(clippy::too_many_lines)]
    fn from_parts(
        names: Vec<String>,
        parents: Vec<Option<usize>>,
        bind: Vec<Vec3>,
        bind_world_rotations: Vec<Quat>,
        bind_local_rotations: Vec<Quat>,
    ) -> Option<Self> {
        let roles: Vec<Option<BoneRole>> = names.iter().map(|n| infer_bone_role(n)).collect();

        let by_role = |target: BoneRole| roles.iter().position(|r| r.as_ref() == Some(&target));
        let find_name = |options: &[&str]| names.iter().position(|n| options.contains(&n.as_str()));

        let pelvis = by_role(BoneRole::Pelvis).or_else(|| find_name(&["pelvis", "hips"]))?;

        // Collect spine bones in ascending semantic order (Spine(0), Spine(1), Spine(2), ...).
        let mut spine_pairs: Vec<(u8, usize)> = roles
            .iter()
            .enumerate()
            .filter_map(|(idx, r)| match r {
                Some(BoneRole::Spine(level)) => Some((*level, idx)),
                _ => None,
            })
            .collect();
        spine_pairs.sort_by_key(|&(level, idx)| (level, idx));
        let spine: Vec<usize> = spine_pairs.into_iter().map(|(_, idx)| idx).collect();

        let neck = by_role(BoneRole::Neck(0)).or_else(|| find_name(&["neck_01", "neck"]));
        let head = by_role(BoneRole::Head).or_else(|| find_name(&["head"]));
        let jaw = by_role(BoneRole::Jaw).or_else(|| find_name(&["jaw"]));
        let eyes = [by_role(BoneRole::EyeLeft), by_role(BoneRole::EyeRight)];
        let clavicles = [
            by_role(BoneRole::ClavicleLeft),
            by_role(BoneRole::ClavicleRight),
        ];

        let arm = |side: Side| -> Option<Limb> {
            let (u, l, e) = match side {
                Side::Left => (
                    BoneRole::UpperArmLeft,
                    BoneRole::LowerArmLeft,
                    BoneRole::HandLeft,
                ),
                Side::Right => (
                    BoneRole::UpperArmRight,
                    BoneRole::LowerArmRight,
                    BoneRole::HandRight,
                ),
            };
            Some(Limb {
                upper: by_role(u)?,
                lower: by_role(l)?,
                end: by_role(e)?,
                tip: None,
            })
        };
        let leg = |side: Side| -> Option<Limb> {
            let (u, l, e, t) = match side {
                Side::Left => (
                    BoneRole::ThighLeft,
                    BoneRole::CalfLeft,
                    BoneRole::FootLeft,
                    BoneRole::ToeLeft,
                ),
                Side::Right => (
                    BoneRole::ThighRight,
                    BoneRole::CalfRight,
                    BoneRole::FootRight,
                    BoneRole::ToeRight,
                ),
            };
            Some(Limb {
                upper: by_role(u)?,
                lower: by_role(l)?,
                end: by_role(e)?,
                tip: by_role(t),
            })
        };

        let arms = [arm(Side::Left)?, arm(Side::Right)?];
        let legs = [leg(Side::Left)?, leg(Side::Right)?];

        // Discover twist bones automatically from parent relationships & BoneRole::Twist.
        let mut twist_links = Vec::new();
        for (idx, role) in roles.iter().enumerate() {
            if *role != Some(BoneRole::Twist) {
                continue;
            }
            let Some(parent) = parents[idx] else {
                continue;
            };
            let lower_name = names[idx].to_ascii_lowercase();
            // Distal twist bones sit on forearm/calf and track hand/foot roll (+0.5).
            // Proximal twist bones sit on upperarm/thigh and counter-rotate (-0.5) near shoulder/hip.
            let mut matched = None;
            for limb in arms.iter().chain(legs.iter()) {
                if parent == limb.lower {
                    matched = Some((limb.end, 0.5_f32, true));
                    break;
                }
                if parent == limb.upper {
                    matched = Some((limb.upper, -0.5_f32, false));
                    break;
                }
            }
            if let Some((source, weight, distal)) = matched {
                let _ = lower_name;
                twist_links.push(TwistLink {
                    bone: idx,
                    parent,
                    source,
                    weight,
                    distal,
                });
            }
        }

        Some(Self {
            names,
            parents,
            roles,
            bind,
            bind_world_rotations,
            bind_local_rotations,
            pelvis,
            spine,
            neck,
            head,
            jaw,
            eyes,
            clavicles,
            arms,
            legs,
            twist_links,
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

    /// Inferred semantic role of a bone, if known.
    #[must_use]
    pub fn role(&self, bone: usize) -> Option<&BoneRole> {
        self.roles[bone].as_ref()
    }

    /// Parent of a bone. A parent always comes before its children.
    #[must_use]
    pub fn parent(&self, bone: usize) -> Option<usize> {
        self.parents[bone]
    }

    /// Bind position of a bone's joint in character space.
    #[must_use]
    pub fn bind(&self, bone: usize) -> Vec3 {
        self.bind[bone]
    }

    /// Bind rotation of a bone in character space.
    #[must_use]
    pub fn bind_world_rotation(&self, bone: usize) -> Quat {
        self.bind_world_rotations[bone]
    }

    /// Bind rotation of a bone relative to its parent.
    #[must_use]
    pub fn bind_local_rotation(&self, bone: usize) -> Quat {
        self.bind_local_rotations[bone]
    }

    /// First non-twist child of a bone (falling back to any first child).
    #[must_use]
    pub fn child(&self, bone: usize) -> Option<usize> {
        self.parents
            .iter()
            .enumerate()
            .find(|&(idx, &p)| p == Some(bone) && self.roles[idx] != Some(BoneRole::Twist))
            .map(|(idx, _)| idx)
            .or_else(|| self.parents.iter().position(|&p| p == Some(bone)))
    }

    /// Index of a bone by name.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// Index of the first bone carrying semantic `role`.
    #[must_use]
    pub fn find_role(&self, role: &BoneRole) -> Option<usize> {
        self.roles.iter().position(|r| r.as_ref() == Some(role))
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

    /// The eye bone on one side, if the skeleton provides dedicated eye joints.
    #[must_use]
    pub fn eye(&self, side: Side) -> Option<usize> {
        self.eyes[side.index()]
    }

    /// Discovered twist-bone driver links.
    #[must_use]
    pub fn twist_links(&self) -> &[TwistLink] {
        &self.twist_links
    }

    /// Unit direction a bone points in the bind pose: towards its first structural child,
    /// or away from its parent when it has none.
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

    /// Length of the upper arm and forearm on `side`.
    #[must_use]
    pub fn arm_lengths(&self, side: Side) -> (f32, f32) {
        let arm = self.arm(side);
        (
            self.bind[arm.upper].distance(self.bind[arm.lower]),
            self.bind[arm.lower].distance(self.bind[arm.end]),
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

    /// Propagate fractional roll from upper/lower limb joints onto `*_twist` bones
    /// using exact swing-twist decomposition around each limb's bind axis.
    ///
    /// Eliminates candy-wrapper collapse at the wrist, shoulder, hip, and ankle whenever
    /// a `HeroRig` or custom twist-enabled pack is animated.
    pub fn apply_twist_bones(&self, pose: &mut Pose) {
        for link in &self.twist_links {
            if link.bone >= pose.rotations.len() || link.source >= pose.rotations.len() {
                continue;
            }
            // Local bone axis expressed in the parent bone's bind frame.
            let axis_char = self.direction(link.parent);
            let axis_local = (self.bind_world_rotations[link.parent].inverse() * axis_char)
                .normalize_or(Vec3::Y);
            let source_local = pose.rotations[link.source];
            let (_, twist) = swing_twist(source_local, axis_local);
            let angle = twist_angle(twist, axis_local);
            pose.rotations[link.bone] =
                Quat::from_axis_angle(axis_local, angle * link.weight).normalize();
        }
    }

    /// Drive `eye_l` and `eye_r` bones toward `(yaw, pitch)` radians relative to the head
    /// (positive `yaw` = look left `+X`, positive `pitch` = look down `-Y`) with inward
    /// `vergence` radians for near targets, and return coupled eyelid follow weights.
    #[must_use]
    pub fn apply_eye_gaze(
        &self,
        pose: &mut Pose,
        yaw: f32,
        pitch: f32,
        vergence: f32,
    ) -> EyeLidFollow {
        // Physiological saccade range: ±35° horizontal, ±25° vertical.
        let max_yaw = 35.0_f32.to_radians();
        let max_pitch = 25.0_f32.to_radians();
        let yaw = yaw.clamp(-max_yaw, max_yaw);
        let pitch = pitch.clamp(-max_pitch, max_pitch);
        let verg = vergence.clamp(0.0, 12.0_f32.to_radians());

        for side in Side::BOTH {
            let Some(eye_bone) = self.eye(side) else {
                continue;
            };
            if eye_bone >= pose.rotations.len() {
                continue;
            }
            // Convergence turns left eye right (-yaw) and right eye left (+yaw).
            let eye_yaw = (yaw - side.sign() * verg).clamp(-max_yaw, max_yaw);
            let delta = Quat::from_rotation_y(eye_yaw) * Quat::from_rotation_x(pitch);
            // Express the character-frame head-relative rotation in the eye bone's bind frame.
            let head_rot = self
                .parent(eye_bone)
                .map_or(Quat::IDENTITY, |p| self.bind_world_rotations[p]);
            let local_delta = head_rot.inverse() * delta * head_rot;
            pose.rotations[eye_bone] = local_delta.normalize();
        }

        let up = (-pitch / max_pitch).clamp(0.0, 1.0);
        let down = (pitch / max_pitch).clamp(0.0, 1.0);
        EyeLidFollow {
            look_up: up * 0.85,
            look_down: down * 0.90,
            blink_follow: down * 0.28,
        }
    }
}

/// Exact swing-twist decomposition of `q` about unit `axis`: `q = swing * twist`.
#[must_use]
pub fn swing_twist(q: Quat, axis: Vec3) -> (Quat, Quat) {
    let q = q.normalize();
    let v = Vec3::new(q.x, q.y, q.z);
    let proj = axis * v.dot(axis);
    let twist = Quat::from_xyzw(proj.x, proj.y, proj.z, q.w);
    let twist = if twist.length_squared() > 1e-10 {
        twist.normalize()
    } else {
        Quat::IDENTITY
    };
    let swing = (q * twist.inverse()).normalize();
    (swing, twist)
}

/// Signed angle in `[-pi, pi]` of a pure twist quaternion around unit `axis`.
#[must_use]
fn twist_angle(twist: Quat, axis: Vec3) -> f32 {
    let t = if twist.w < 0.0 { -twist } else { twist };
    let sin_half = Vec3::new(t.x, t.y, t.z).dot(axis);
    2.0 * sin_half.atan2(t.w)
}

#[cfg(test)]
mod tests {
    use ashlar_people::{
        BodyRegionMask, CharacterSpec, build_synthetic_pack, ensure_hero_rig, generate_character,
    };

    use super::*;

    #[test]
    fn hero_rig_discovers_twist_jaw_and_eye_bones_and_distributes_twist() {
        let mut pack = build_synthetic_pack();
        ensure_hero_rig(&mut pack);
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("hero character");
        let rig = Rig::new(&person.skeleton).expect("rig");
        assert!(rig.jaw.is_some(), "jaw bone discovered");
        assert!(rig.eye(Side::Left).is_some() && rig.eye(Side::Right).is_some());
        assert!(
            rig.twist_links().len() >= 4,
            "discovered twist links: {}",
            rig.twist_links().len()
        );

        let mut pose = Pose::bind(&rig);
        let hand_l = rig.arm(Side::Left).end;
        let forearm_l = rig.arm(Side::Left).lower;
        let axis = rig.direction(forearm_l);
        // Twist hand 90 degrees about forearm axis.
        pose.rotations[hand_l] = Quat::from_axis_angle(axis, std::f32::consts::FRAC_PI_2);
        rig.apply_twist_bones(&mut pose);
        let twist_link = rig
            .twist_links()
            .iter()
            .find(|l| l.parent == forearm_l)
            .expect("lowerarm_twist_l");
        let applied_angle = twist_angle(pose.rotations[twist_link.bone], axis);
        assert!(
            (applied_angle - std::f32::consts::FRAC_PI_4).abs() < 0.05,
            "expected ~45deg twist on forearm twist bone, got {} deg",
            applied_angle.to_degrees()
        );

        let follow = rig.apply_eye_gaze(&mut pose, 0.25, 0.2, 0.05);
        assert!(follow.look_down > 0.3 && follow.blink_follow > 0.05);
    }

    #[test]
    fn swing_twist_reconstructs_arbitrary_rotation() {
        let axis = Vec3::new(0.2, 0.9, -0.3).normalize();
        let q = (Quat::from_rotation_x(0.7) * Quat::from_rotation_z(-0.4)).normalize();
        let (swing, twist) = swing_twist(q, axis);
        let recomposed = (swing * twist).normalize();
        assert!(q.dot(recomposed).abs() > 0.9999);
    }
}
