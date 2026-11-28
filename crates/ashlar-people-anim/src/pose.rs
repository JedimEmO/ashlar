//! One pose of a skeleton, and the analytic solvers that build it.

use glam::{Quat, Vec3};

use crate::rig::{Rig, Side};

/// A pose: one rotation per bone relative to its bind pose, and how far the pelvis has
/// moved from where the bind pose holds it.
///
/// Each entry `rotations[bone]` is the local delta applied after the bone's rest rotation
/// (`tf.rotation = rest.rotation * pose.rotations[bone]`). When rest rotations are identity
/// (the MakeHuman/HM08 default), `rotations[bone]` is directly the local rotation.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// Rotation delta of each bone relative to its bind pose in local bone space.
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

    /// Character-space rotation delta of `bone` relative to its bind orientation.
    ///
    /// For any vector `v` attached to `bone` in character bind space, its posed
    /// direction is `pose.world(rig, bone) * v`.
    #[must_use]
    pub fn world(&self, rig: &Rig, bone: usize) -> Quat {
        // Compute full posed world rotation R_posed = prod(local_bind_i * delta_i),
        // then convert to bind-relative character delta: R_posed * R_bind_world^-1.
        let posed = self.world_posed_frame(rig, bone);
        (posed * rig.bind_world_rotation(bone).inverse()).normalize()
    }

    /// Full posed frame orientation of `bone` in character space (`prod(bind_local * delta)`).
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

    /// Sets a bone's character-space delta rotation (`world` maps bind-pose directions
    /// to posed character-space directions). Its ancestors must already be posed.
    pub fn set_world(&mut self, rig: &Rig, bone: usize, world: Quat) {
        // Desired posed world frame = world * bind_world_rot(bone).
        // Parent posed world frame = parent_world_delta * bind_world_rot(parent).
        // Since local = bind_local_rot(bone) * delta = bind_world(parent)^-1 * bind_world(bone) * delta,
        // delta = bind_world(bone)^-1 * parent_world_delta^-1 * world * bind_world(bone).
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

    /// Points a bone along `target` while aligning its bind-pose forward vector (`bend_ref`)
    /// toward `bend_dir` (orthogonal to `target`), preventing unwanted twist pops on IK chains.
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

        // Align the carried reference normal with the desired bend plane normal.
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

    /// Places a foot using analytic 2-bone leg IK.
    ///
    /// `ankle` is where the ankle joint goes and `foot` is the character-space delta
    /// rotation of the foot; `toes` is the same for the ball of the foot. The knee bends
    /// towards `pole` (automatically falling back to pelvis forward when degenerate).
    ///
    /// Targets beyond max reach are smoothly clamped, thigh twist is aligned to the knee
    /// plane, and the calf aims strictly to the clamped ankle so leg lengths never skew.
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

    /// Analytic 2-bone Arm IK: reaches the wrist on `side` toward `wrist_target` in character
    /// space, bending the elbow toward `elbow_pole`, optionally setting `hand_rotation`,
    /// blended smoothly by `weight` (`0..=1`).
    ///
    /// Useful for reaching door handles, tools, consoles, props, and handshakes.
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

    /// Blends towards `other` by `t`, bone by bone, returning a new [`Pose`].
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

/// Solves a 2-bone hinge, returning `(middle_joint, clamped_end)`.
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
    let distance = raw_dist.clamp(shortest, reach);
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
