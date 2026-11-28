//! One pose of a skeleton, and the solvers that build it.

use glam::{Quat, Vec3};

use crate::rig::{Rig, Side};

/// A pose: one rotation per bone relative to its bind pose, and how far the pelvis has
/// moved from where the bind pose holds it.
///
/// A rotation here turns a bone after its rest rotation, in the bone's own frame: an
/// engine applies `rest.rotation * pose.rotations[bone]`. Where bones rest with identity
/// rotations, as the `MakeHuman` skeleton does, that is the whole local rotation. The pelvis
/// offset is in the frame of the pelvis's parent, which never rotates, so it is in
/// character space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// Rotation of each bone from its rest, in its own frame.
    pub rotations: Vec<Quat>,
    /// Translation of the pelvis away from its bind position, in character space.
    pub pelvis_offset: Vec3,
}

/// Alias kept for readers who think of this as the engine-facing half of a pose.
pub type LocalPose = Pose;

impl Pose {
    /// The bind pose.
    #[must_use]
    pub fn bind(rig: &Rig) -> Self {
        Self {
            rotations: vec![Quat::IDENTITY; rig.len()],
            pelvis_offset: Vec3::ZERO,
        }
    }

    /// Copy `other` into `self` without reallocating when bone counts match.
    pub fn copy_from(&mut self, other: &Self) {
        self.rotations.clear();
        self.rotations.extend_from_slice(&other.rotations);
        self.pelvis_offset = other.pelvis_offset;
    }

    /// How far a bone has turned from its bind pose, in character space: a direction `v`
    /// on the bone in the bind pose points along `pose.world(rig, bone) * v` in this pose.
    #[must_use]
    pub fn world(&self, rig: &Rig, bone: usize) -> Quat {
        // The bone's posed frame is every rest rotation and turn from the root down to it;
        // taking its bind frame off leaves the turn.
        let posed = self.world_posed_frame(rig, bone);
        (posed * rig.bind_world_rotation(bone).inverse()).normalize()
    }

    /// The posed frame of `bone` in character space: each rest rotation and turn from the
    /// root down to it.
    fn world_posed_frame(&self, rig: &Rig, bone: usize) -> Quat {
        let local = rig.bind_local_rotation(bone) * self.rotations[bone];
        match rig.parent(bone) {
            Some(parent) => self.world_posed_frame(rig, parent) * local,
            None => local,
        }
    }

    /// Position of a bone's joint in character space.
    #[must_use]
    pub fn position(&self, rig: &Rig, bone: usize) -> Vec3 {
        let shift = if bone == rig.pelvis {
            self.pelvis_offset
        } else {
            Vec3::ZERO
        };
        match rig.parent(bone) {
            Some(parent) => {
                self.position(rig, parent)
                    + self.world(rig, parent) * (rig.bind(bone) - rig.bind(parent))
                    + shift
            }
            None => rig.bind(bone) + shift,
        }
    }

    /// Sets how far a bone has turned from its bind pose in character space, as
    /// [`Pose::world`] gives it. Its ancestors must already be posed.
    pub fn set_world(&mut self, rig: &Rig, bone: usize, world: Quat) {
        // The turn relative to the parent's, in character space, is taken into the bone's
        // own bind frame: `rotation = bind⁻¹ · parent⁻¹ · world · bind`.
        let parent_delta = rig
            .parent(bone)
            .map_or(Quat::IDENTITY, |parent| self.world(rig, parent));
        let char_local = parent_delta.inverse() * world;
        let bind_w = rig.bind_world_rotation(bone);
        self.rotations[bone] = (bind_w.inverse() * char_local * bind_w).normalize();
    }

    /// Points a bone along `target` in character space, carrying over the twist of its
    /// parent, then turns it by `twist` radians about its own length.
    pub fn aim(&mut self, rig: &Rig, bone: usize, target: Vec3, twist: f32) {
        let parent = rig
            .parent(bone)
            .map_or(Quat::IDENTITY, |parent| self.world(rig, parent));
        let carried = (parent * rig.direction(bone)).normalize_or(Vec3::NEG_Y);
        let target = target.normalize_or(carried);
        let world = Quat::from_axis_angle(target, twist)
            * Quat::from_rotation_arc(carried, target)
            * parent;
        self.set_world(rig, bone, world);
    }

    /// Points a bone along `target`, then turns it about its length so that `bend_ref`, a
    /// direction on the bone in the bind pose, faces `bend_dir`: the bone of a limb solved
    /// afresh each frame keeps its twist instead of taking whatever the shortest turn gives.
    fn aim_with_pole(
        &mut self,
        rig: &Rig,
        bone: usize,
        target: Vec3,
        bend_ref: Vec3,
        bend_dir: Vec3,
    ) {
        let parent = rig
            .parent(bone)
            .map_or(Quat::IDENTITY, |parent| self.world(rig, parent));
        let dir0 = rig.direction(bone);
        let carried = (parent * dir0).normalize_or(Vec3::NEG_Y);
        let target = target.normalize_or(carried);
        let base_world = Quat::from_rotation_arc(carried, target) * parent;

        // The turn about the bone that brings its reference round to the bend.
        let ref_perp = (base_world * bend_ref).reject_from_normalized(target);
        let want_perp = bend_dir.reject_from_normalized(target);
        let twist = if ref_perp.length_squared() > 1e-6 && want_perp.length_squared() > 1e-6 {
            let a = ref_perp.normalize();
            let b = want_perp.normalize();
            let sin = a.cross(b).dot(target);
            let cos = a.dot(b).clamp(-1.0, 1.0);
            sin.atan2(cos)
        } else {
            0.0
        };
        let world = Quat::from_axis_angle(target, twist) * base_world;
        self.set_world(rig, bone, world);
    }

    /// Places a foot. `ankle` is where the ankle joint goes and `foot` is the rotation of
    /// the foot from flat on the ground, both in character space. `toes` is the same for
    /// the front of the foot. The knee bends towards `pole`, or the way the pelvis faces
    /// when `pole` lies along the leg.
    ///
    /// A target beyond the leg's reach is pulled in until the leg is almost straight. The
    /// thigh is turned so the knee points the way it bends.
    pub fn place_foot(
        &mut self,
        rig: &Rig,
        side: Side,
        ankle: Vec3,
        foot: Quat,
        toes: Quat,
        pole: Vec3,
    ) {
        let leg = rig.leg(side);
        let hip = self.position(rig, leg.upper);
        let thigh = rig.bind(leg.upper).distance(rig.bind(leg.lower));
        let calf = rig.bind(leg.lower).distance(rig.bind(leg.end));
        let pelvis_fwd = (self.world(rig, rig.pelvis) * Vec3::Z).normalize_or(Vec3::Z);
        let (knee, clamped_ankle) = hinge_clamped(hip, ankle, thigh, calf, pole, pelvis_fwd);
        let upper_dir = (knee - hip).normalize_or(Vec3::NEG_Y);
        let bend_dir = (knee - (hip + clamped_ankle) * 0.5)
            .try_normalize()
            .unwrap_or(pelvis_fwd);
        self.aim_with_pole(rig, leg.upper, upper_dir, Vec3::Z, bend_dir);
        let reached_knee = hip + upper_dir * thigh;
        let lower_dir = (clamped_ankle - reached_knee).normalize_or(Vec3::NEG_Y);
        self.aim_with_pole(rig, leg.lower, lower_dir, Vec3::Z, bend_dir);
        self.set_world(rig, leg.end, foot);
        if let Some(tip) = leg.tip {
            self.set_world(rig, tip, toes);
        }
    }

    /// Reaches the wrist on `side` towards `wrist_target` in character space, the elbow
    /// bending towards `elbow_pole`, and turns the hand to `hand_rotation` when it is
    /// given, by `weight` from the pose as it was (0) to the reach (1). A target beyond the
    /// arm's reach is pulled in until the arm is almost straight.
    pub fn reach_hand(
        &mut self,
        rig: &Rig,
        side: Side,
        wrist_target: Vec3,
        hand_rotation: Option<Quat>,
        elbow_pole: Vec3,
        weight: f32,
    ) {
        let w = weight.clamp(0.0, 1.0);
        if w <= 1e-5 {
            return;
        }
        let arm = rig.arm(side);
        let prev_upper = self.rotations[arm.upper];
        let prev_lower = self.rotations[arm.lower];
        let prev_end = self.rotations[arm.end];

        let shoulder = self.position(rig, arm.upper);
        let (upper_len, lower_len) = rig.arm_lengths(side);
        let fallback_pole = (self.world(rig, rig.pelvis)
            * Vec3::new(side.sign() * 0.4, -0.3, -1.0))
        .normalize_or(Vec3::NEG_Z);
        let (elbow, clamped_wrist) = hinge_clamped(
            shoulder,
            wrist_target,
            upper_len,
            lower_len,
            elbow_pole,
            fallback_pole,
        );
        let upper_dir = (elbow - shoulder).normalize_or(Vec3::NEG_Y);
        let bend_dir = (elbow - (shoulder + clamped_wrist) * 0.5)
            .try_normalize()
            .unwrap_or(fallback_pole);
        let lower_dir =
            (clamped_wrist - (shoulder + upper_dir * upper_len)).normalize_or(Vec3::NEG_Y);

        self.aim_with_pole(rig, arm.upper, upper_dir, Vec3::NEG_Z, bend_dir);
        self.aim_with_pole(rig, arm.lower, lower_dir, Vec3::NEG_Z, bend_dir);
        if let Some(hand_rot) = hand_rotation {
            self.set_world(rig, arm.end, hand_rot);
        }

        if w < 1.0 - 1e-5 {
            self.rotations[arm.upper] = prev_upper.slerp(self.rotations[arm.upper], w);
            self.rotations[arm.lower] = prev_lower.slerp(self.rotations[arm.lower], w);
            self.rotations[arm.end] = prev_end.slerp(self.rotations[arm.end], w);
        }
    }

    /// Blends towards `other` by `t`, bone by bone.
    #[must_use]
    pub fn blend(&self, other: &Self, t: f32) -> Self {
        let mut out = Self {
            rotations: Vec::with_capacity(self.rotations.len()),
            pelvis_offset: Vec3::ZERO,
        };
        self.blend_into(other, t, &mut out);
        out
    }

    /// Blends towards `other` by `t` into `out` without allocating when `out` has capacity.
    pub fn blend_into(&self, other: &Self, t: f32, out: &mut Self) {
        let n = self.rotations.len().min(other.rotations.len());
        out.rotations.resize(n, Quat::IDENTITY);
        for i in 0..n {
            out.rotations[i] = self.rotations[i].slerp(other.rotations[i], t);
        }
        out.pelvis_offset = self.pelvis_offset.lerp(other.pelvis_offset, t);
    }
}

/// How straight a limb may be drawn, as a share of its full length. A little short of one
/// keeps the hinge from snapping straight and back.
const MAX_REACH: f32 = 0.995;

/// Where the middle joint of a two-bone limb goes, given its root, its end and the lengths
/// of its two bones, and where the end goes once pulled within reach. The joint bends
/// towards `pole`, or `fallback_pole` when `pole` lies along the limb.
fn hinge_clamped(
    root: Vec3,
    end: Vec3,
    upper: f32,
    lower: f32,
    pole: Vec3,
    fallback_pole: Vec3,
) -> (Vec3, Vec3) {
    let reach = (upper + lower) * MAX_REACH;
    let shortest = (upper - lower).abs() + 1e-4;
    let span = end - root;
    let raw_dist = span.length();
    // `max` then `min`, not `clamp`: a limb with one bone next to nothing has `shortest`
    // past `reach`, which `Rig::new` refuses and which must still not panic here.
    let distance = raw_dist.max(shortest).min(reach).max(1e-6);
    let along = span.normalize_or(Vec3::NEG_Y);
    let clamped_end = root + along * distance;
    let to_joint = (upper * upper - lower * lower + distance * distance) / (2.0 * distance);
    let out = (upper * upper - to_joint * to_joint).max(0.0).sqrt();
    let bend = pole
        .reject_from_normalized(along)
        .try_normalize()
        .or_else(|| fallback_pole.reject_from_normalized(along).try_normalize())
        .or_else(|| along.any_orthonormal_vector().try_normalize())
        .unwrap_or(Vec3::Z);
    (root + along * to_joint + bend * out, clamped_end)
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
    fn the_hinge_keeps_both_bone_lengths() {
        let root = Vec3::new(0.1, 0.9, 0.0);
        let end = Vec3::new(0.1, 0.2, 0.25);
        let (joint, clamped) = hinge_clamped(root, end, 0.42, 0.40, Vec3::Z, Vec3::Z);
        assert!((joint.distance(root) - 0.42).abs() < 1e-4);
        assert!((joint.distance(clamped) - 0.40).abs() < 1e-4);
        assert!(joint.z > 0.1, "the knee should bend forward, got {joint}");
    }

    #[test]
    fn a_target_out_of_reach_leaves_the_limb_almost_straight() {
        let root = Vec3::new(0.0, 1.0, 0.0);
        let (joint, clamped) =
            hinge_clamped(root, Vec3::new(0.0, -1.0, 0.0), 0.4, 0.4, Vec3::Z, Vec3::Z);
        assert!((joint.distance(root) - 0.4).abs() < 1e-4);
        assert!((joint.distance(clamped) - 0.4).abs() < 1e-4);
        assert!(joint.z > 0.0 && joint.z < 0.1);
    }

    #[test]
    fn arm_ik_reaches_target_within_millimetre_accuracy() {
        let rig = rig();
        let mut pose = Pose::bind(&rig);
        let shoulder = pose.position(&rig, rig.arm(Side::Right).upper);
        let target = shoulder + Vec3::new(-0.08, -0.25, 0.32);
        pose.reach_hand(
            &rig,
            Side::Right,
            target,
            None,
            Vec3::new(-0.3, -0.4, -1.0),
            1.0,
        );
        let reached = pose.position(&rig, rig.arm(Side::Right).end);
        assert!(
            reached.distance(target) < 0.003,
            "wrist should reach {target}, got {reached}"
        );
    }
}
