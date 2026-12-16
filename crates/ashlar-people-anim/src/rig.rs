//! A skeleton measured for animation: its bones found by role, its bind rotations, the
//! twist bones that share a limb's roll, and the eyes.

use ashlar_people::{BoneRole, FittedSkeleton, TwistDriver, cooked::CookedBone, infer_bone_role};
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

/// What a skeleton says of its bones by index: names, parents, and the roles and twist
/// drivers its pack declares.
struct Bones {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    roles: Vec<Option<BoneRole>>,
    twists: Vec<Option<TwistDriver>>,
}

/// A twist bone and the roll it takes a share of.
///
/// A twist bone on a forearm or a calf takes half the roll of the hand or the foot below
/// it, so the skin between elbow and wrist turns along the bone instead of wringing at
/// the wrist. One on an upper arm or a thigh takes back half the roll of that bone, so the
/// shoulder or the hip does not turn with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwistLink {
    /// The twist bone.
    pub bone: usize,
    /// The limb bone it hangs from, along whose length it rolls.
    pub parent: usize,
    /// The bone whose roll it takes: the hand or foot below a forearm or calf, or the upper
    /// arm or thigh itself.
    pub source: usize,
    /// The share of that roll it takes: `0.5` below, `-0.5` at the shoulder or hip.
    pub weight: f32,
}

/// How far the eyelids follow the eyes, from [`Rig::apply_eye_gaze`], as weights for the
/// lid morphs.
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
/// the ground at `y = 0`. Bones are found by the [`BoneRole`]s their pack declares, or on
/// a skeleton that declares none by the roles their names give, so the naming of
/// `MakeHuman`, the UE Mannequin, Mixamo, Rigify and VRM all serve, and a bone may rest
/// with any rotation. A twist bone with a [`TwistDriver`] takes the roll it says.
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
    /// Measures a skeleton, or returns `None` when it lacks a pelvis, an arm or a leg, or
    /// a bone of an arm or a leg is next to nothing beside the other bone of that limb.
    #[must_use]
    pub fn new(skeleton: &FittedSkeleton) -> Option<Self> {
        let mut world_rots: Vec<Quat> = Vec::with_capacity(skeleton.bones.len());
        for bone in &skeleton.bones {
            let parent_rot = bone
                .parent
                .and_then(|p| world_rots.get(usize::from(p)).copied())
                .unwrap_or(Quat::IDENTITY);
            world_rots.push((parent_rot * bone.local_rotation).normalize());
        }
        Self::from_parts(
            Bones {
                names: skeleton.bones.iter().map(|b| b.name.clone()).collect(),
                parents: skeleton
                    .bones
                    .iter()
                    .map(|b| b.parent.map(usize::from))
                    .collect(),
                roles: skeleton.bones.iter().map(|b| b.role.clone()).collect(),
                twists: skeleton.bones.iter().map(|b| b.twist).collect(),
            },
            skeleton.bones.iter().map(|b| b.world_position).collect(),
            world_rots,
            skeleton.bones.iter().map(|b| b.local_rotation).collect(),
        )
    }

    /// Measures a cooked skeleton, its bones parents before children, or returns `None`
    /// when it lacks a pelvis, an arm or a leg, a bone of a limb is next to nothing, or a
    /// bone's parent comes after it.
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
            Bones {
                names: bones.iter().map(|b| b.name.clone()).collect(),
                parents: bones.iter().map(|b| b.parent.map(usize::from)).collect(),
                roles: bones.iter().map(|b| b.role.clone()).collect(),
                twists: bones.iter().map(|b| b.twist).collect(),
            },
            bind,
            world_rots,
            local_rots,
        )
    }

    #[allow(clippy::too_many_lines)]
    fn from_parts(
        bones: Bones,
        bind: Vec<Vec3>,
        bind_world_rotations: Vec<Quat>,
        bind_local_rotations: Vec<Quat>,
    ) -> Option<Self> {
        let Bones {
            names,
            parents,
            roles,
            twists,
        } = bones;
        // The roles the pack declares; a skeleton that declares none is read by its names.
        let roles: Vec<Option<BoneRole>> = if roles.iter().any(Option::is_some) {
            roles
        } else {
            names.iter().map(|n| infer_bone_role(n)).collect()
        };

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
        // The leg and arm solvers need two bones of some length each: a limb whose shorter
        // bone is under 2 % of the longer one, or under a tenth of a millimetre, cannot bend.
        let length = |a: usize, b: usize| bind[a].distance(bind[b]);
        for limb in arms.iter().chain(&legs) {
            let (upper, lower) = (length(limb.upper, limb.lower), length(limb.lower, limb.end));
            if upper.min(lower) < (0.02 * upper.max(lower)).max(1e-4) {
                return None;
            }
        }

        // A twist bone takes the share of a roll its pack's driver says. One with no driver,
        // on a forearm or a calf, takes half the roll of the hand or foot below it; on an
        // upper arm or a thigh it takes back half that bone's own.
        let mut twist_links = Vec::new();
        for (bone, role) in roles.iter().enumerate() {
            let Some(parent) = parents[bone] else {
                continue;
            };
            if let Some(driver) = twists[bone]
                && usize::from(driver.source_bone) < names.len()
            {
                let source = usize::from(driver.source_bone);
                // A source the twist bone hangs from carries it round: it turns back by
                // the rest of the roll.
                let weight = if source == parent {
                    driver.weight - 1.0
                } else {
                    driver.weight
                };
                twist_links.push(TwistLink {
                    bone,
                    parent,
                    source,
                    weight,
                });
                continue;
            }
            if *role != Some(BoneRole::Twist) {
                continue;
            }
            let found = arms.iter().chain(&legs).find_map(|limb| {
                if parent == limb.lower {
                    Some((limb.end, 0.5))
                } else if parent == limb.upper {
                    Some((limb.upper, -0.5))
                } else {
                    None
                }
            });
            if let Some((source, weight)) = found {
                twist_links.push(TwistLink {
                    bone,
                    parent,
                    source,
                    weight,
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

    /// The turn that takes a move of the pelvis in character space into the frame its
    /// parent rests in, which is the frame an engine moves the bone in. Nothing on a
    /// skeleton whose root rests unturned, as the library's own do; a skeleton made with
    /// another axis up has a root that rests turned.
    #[must_use]
    pub fn pelvis_frame(&self) -> Quat {
        self.parent(self.pelvis).map_or(Quat::IDENTITY, |parent| {
            self.bind_world_rotation(parent).inverse()
        })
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

    /// Whether `bone` hangs, through any number of bones, from `ancestor`.
    #[must_use]
    pub(crate) fn descends(&self, mut bone: usize, ancestor: usize) -> bool {
        while let Some(parent) = self.parents[bone] {
            if parent == ancestor {
                return true;
            }
            bone = parent;
        }
        false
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

    /// Turns each twist bone by its share of its source's roll about the limb's length, as
    /// its [`TwistLink`] says. The roll is the twist part of the source's own rotation,
    /// split from the swing.
    pub fn apply_twist_bones(&self, pose: &mut Pose) {
        for link in &self.twist_links {
            if link.bone >= pose.rotations.len() || link.source >= pose.rotations.len() {
                continue;
            }
            // The limb's length in the bind pose, in character space, then in the frame of
            // each bone whose rotation is read or written: a rotation in `pose` is in its
            // bone's own bind frame.
            let along = self.direction(link.parent);
            let in_frame = |bone: usize| {
                (self.bind_world_rotations[bone].inverse() * along).normalize_or(Vec3::Y)
            };
            let source_axis = in_frame(link.source);
            let (_, twist) = swing_twist(pose.rotations[link.source], source_axis);
            let angle = twist_angle(twist, source_axis);
            pose.rotations[link.bone] =
                Quat::from_axis_angle(in_frame(link.bone), angle * link.weight).normalize();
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
            // Converging, the left eye turns right (-yaw) and the right eye left (+yaw).
            let eye_yaw = (yaw - side.sign() * verg).clamp(-max_yaw, max_yaw);
            let turn = Quat::from_rotation_y(eye_yaw) * Quat::from_rotation_x(pitch);
            // The turn from the head, in character space, taken into the eye's own bind
            // frame, as `Pose::set_world` takes a turn.
            let bind = self.bind_world_rotations[eye_bone];
            pose.rotations[eye_bone] = (bind.inverse() * turn * bind).normalize();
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
        BodyRegionMask, CharacterSpec, build_synthetic_pack, cooked::CookedBone, ensure_hero_rig,
        generate_character,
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

    /// The hero-rigged synthetic person's skeleton as cooked bones, each bone resting with
    /// the rotation `rest` gives it in character space.
    fn cooked(rest: impl Fn(usize) -> Quat) -> Vec<CookedBone> {
        let mut pack = build_synthetic_pack();
        ensure_hero_rig(&mut pack);
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("hero character");
        let bones = &person.skeleton.bones;
        bones
            .iter()
            .enumerate()
            .map(|(index, bone)| {
                let (from, turned) = bone.parent.map_or((Vec3::ZERO, Quat::IDENTITY), |p| {
                    (bones[usize::from(p)].world_position, rest(usize::from(p)))
                });
                CookedBone {
                    name: bone.name.clone(),
                    parent: bone.parent,
                    translation: (turned.inverse() * (bone.world_position - from)).to_array(),
                    rotation: (turned.inverse() * rest(index)).normalize().to_array(),
                    relaxed: [0.0, 0.0, 0.0, 1.0],
                    relaxed_offset: [0.0; 3],
                    role: None,
                    twist: None,
                }
            })
            .collect()
    }

    /// The angle between two rotations, radians, without the loss `acos` has near nought.
    fn apart(a: Quat, b: Quat) -> f32 {
        let d = a.inverse() * b;
        2.0 * Vec3::new(d.x, d.y, d.z).length().atan2(d.w.abs())
    }

    #[test]
    fn twist_bones_and_eyes_turn_alike_whatever_the_bones_rest_with() {
        let plain = Rig::from_cooked(&cooked(|_| Quat::IDENTITY)).expect("rig");
        let turned = Rig::from_cooked(&cooked(|bone| {
            let b = bone as f32;
            Quat::from_euler(
                glam::EulerRot::YXZ,
                0.7 + b * 0.31,
                -0.4 + b * 0.17,
                1.1 - b * 0.23,
            )
        }))
        .expect("rig");
        let posed = |rig: &Rig| {
            let mut pose = Pose::bind(rig);
            for side in Side::BOTH {
                for limb in [rig.arm(side), rig.leg(side)] {
                    // The upper bone rolls about its length, and the hand or foot rolls
                    // about the forearm's or calf's and swings a little.
                    let roll = Quat::from_axis_angle(rig.direction(limb.upper), -0.6);
                    let turn = Quat::from_axis_angle(rig.direction(limb.lower), 0.9)
                        * Quat::from_rotation_x(0.3);
                    pose.set_world(rig, limb.upper, roll);
                    pose.set_world(rig, limb.lower, roll);
                    pose.set_world(rig, limb.end, roll * turn);
                }
            }
            rig.apply_twist_bones(&mut pose);
            let follow = rig.apply_eye_gaze(&mut pose, 0.25, 0.2, 0.05);
            (pose, follow)
        };
        let (a, follow_a) = posed(&plain);
        let (b, follow_b) = posed(&turned);
        assert_eq!(follow_a, follow_b);
        let mut checked = 0;
        for link in plain.twist_links() {
            let (wa, wb) = (a.world(&plain, link.bone), b.world(&turned, link.bone));
            assert!(
                apart(wa, wb) < 2e-4,
                "{}: {wa:?} against {wb:?}",
                plain.name(link.bone)
            );
            assert!(apart(wa, a.world(&plain, link.parent)) > 0.05, "it rolls");
            checked += 1;
        }
        assert!(checked >= 4);
        for side in Side::BOTH {
            let eye = plain.eye(side).expect("an eye");
            let (wa, wb) = (a.world(&plain, eye), b.world(&turned, eye));
            assert!(apart(wa, wb) < 2e-4, "{side:?} eye: {wa:?} against {wb:?}");
        }
    }

    #[test]
    fn a_limb_with_a_bone_of_next_to_no_length_is_refused() {
        let mut bones = cooked(|_| Quat::IDENTITY);
        let rig = Rig::from_cooked(&bones).expect("rig");
        let calf = rig.leg(Side::Left).lower;
        let foot = rig.leg(Side::Left).end;
        // The foot moved onto the knee: the calf has no length.
        bones[foot].translation = [0.0; 3];
        for (child, bone) in bones.iter_mut().enumerate() {
            if bone.parent == Some(foot as u16) {
                bone.translation = (rig.bind(child) - rig.bind(calf)).to_array();
            }
        }
        assert!(Rig::from_cooked(&bones).is_none());
    }

    #[test]
    fn a_skeleton_that_declares_its_roles_is_read_by_them_and_keeps_its_twist_drivers() {
        // The synthetic skeleton with every bone renamed to say nothing, its roles declared.
        let mut bones = cooked(|_| Quat::IDENTITY);
        bones.retain(|bone| infer_bone_role(&bone.name) != Some(BoneRole::Twist));
        let declared: Vec<CookedBone> = bones
            .iter()
            .enumerate()
            .map(|(index, bone)| CookedBone {
                name: format!("bone_{index}"),
                role: infer_bone_role(&bone.name),
                twist: None,
                ..bone.clone()
            })
            .collect();
        let unnamed: Vec<CookedBone> = declared
            .iter()
            .map(|bone| CookedBone {
                role: None,
                ..bone.clone()
            })
            .collect();
        assert!(
            Rig::from_cooked(&unnamed).is_none(),
            "the names say nothing"
        );
        let rig = Rig::from_cooked(&declared).expect("read by its roles");
        // A twist bone on the left forearm, its driver taking 0.3 of the hand's roll, and
        // one on the upper arm taking 0.4 of the upper arm's own, which carries it round.
        let (forearm, hand, upper) = (
            rig.arm(Side::Left).lower,
            rig.arm(Side::Left).end,
            rig.arm(Side::Left).upper,
        );
        let mut more = declared.clone();
        for (parent, source, weight) in [(forearm, hand, 0.3), (upper, upper, 0.4)] {
            more.push(CookedBone {
                name: format!("helper_{parent}"),
                parent: Some(parent as u16),
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                relaxed: [0.0, 0.0, 0.0, 1.0],
                relaxed_offset: [0.0; 3],
                role: Some(BoneRole::Custom("helper".into())),
                twist: Some(TwistDriver {
                    source_bone: source as u16,
                    weight,
                }),
            });
        }
        let rig = Rig::from_cooked(&more).expect("a rig");
        let link = |parent: usize| {
            *rig.twist_links()
                .iter()
                .find(|link| link.parent == parent)
                .expect("a link")
        };
        assert_eq!(link(forearm).source, hand);
        assert!((link(forearm).weight - 0.3).abs() < 1e-6);
        assert_eq!(link(upper).source, upper);
        assert!((link(upper).weight + 0.6).abs() < 1e-6);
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
