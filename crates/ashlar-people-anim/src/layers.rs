//! Layered pose evaluation: bone masks, velocity-continuous cubic Hermite inertialization,
//! masked upper-body & additive layers, Arm IK targets, and zero-allocation evaluation.

use glam::{Quat, Vec3};

use crate::pose::Pose;
use crate::rig::{Rig, Side};

/// Per-bone blend weights (`0.0..=1.0`) defining which subset of a skeleton a layer affects.
#[derive(Clone, Debug, PartialEq)]
pub struct BoneMask {
    weights: Vec<f32>,
}

impl BoneMask {
    /// Every bone at weight `1.0`.
    #[must_use]
    pub fn full(rig: &Rig) -> Self {
        Self {
            weights: vec![1.0; rig.len()],
        }
    }

    /// Empty mask (every bone at `0.0`).
    #[must_use]
    pub fn empty(rig: &Rig) -> Self {
        Self {
            weights: vec![0.0; rig.len()],
        }
    }

    /// Upper body from lowest spine bone upward (spine, neck, head, jaw, eyes, clavicles,
    /// arms, hands, and all descendants) — ideal for walking while waving, carrying, or talking.
    #[must_use]
    pub fn upper_body(rig: &Rig) -> Self {
        let mut mask = Self::empty(rig);
        let root = rig.spine.first().copied().or(rig.neck).or(rig.head);
        if let Some(root) = root {
            mask.include_subtree(rig, root, 1.0);
        }
        for side in Side::BOTH {
            if let Some(c) = rig.clavicle(side) {
                mask.include_subtree(rig, c, 1.0);
            }
            mask.include_subtree(rig, rig.arm(side).upper, 1.0);
        }
        mask
    }

    /// Lower body: pelvis and both legs (and descendants).
    #[must_use]
    pub fn lower_body(rig: &Rig) -> Self {
        let mut mask = Self::empty(rig);
        mask.set(rig.pelvis, 1.0);
        for side in Side::BOTH {
            mask.include_subtree(rig, rig.leg(side).upper, 1.0);
        }
        mask
    }

    /// Neck, head, jaw, and eyes only.
    #[must_use]
    pub fn head_and_neck(rig: &Rig) -> Self {
        let mut mask = Self::empty(rig);
        if let Some(neck) = rig.neck {
            mask.include_subtree(rig, neck, 1.0);
        } else if let Some(head) = rig.head {
            mask.include_subtree(rig, head, 1.0);
        }
        mask
    }

    /// One arm (clavicle, upperarm, forearm, hand, twist bones, fingers).
    #[must_use]
    pub fn arm(rig: &Rig, side: Side) -> Self {
        let mut mask = Self::empty(rig);
        if let Some(c) = rig.clavicle(side) {
            mask.include_subtree(rig, c, 1.0);
        }
        mask.include_subtree(rig, rig.arm(side).upper, 1.0);
        mask
    }

    /// Sets the weight of one bone.
    pub fn set(&mut self, bone: usize, weight: f32) {
        if let Some(slot) = self.weights.get_mut(bone) {
            *slot = weight.clamp(0.0, 1.0);
        }
    }

    /// Sets `weight` on `root` and every bone descending from `root`.
    pub fn include_subtree(&mut self, rig: &Rig, root: usize, weight: f32) {
        let w = weight.clamp(0.0, 1.0);
        for bone in 0..rig.len().min(self.weights.len()) {
            if bone == root || descends_from(rig, bone, root) {
                self.weights[bone] = w;
            }
        }
    }

    /// Weight for `bone`.
    #[must_use]
    pub fn weight(&self, bone: usize) -> f32 {
        self.weights.get(bone).copied().unwrap_or(0.0)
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

/// Velocity-continuous inertialization state (cubic/quintic Hermite decay to zero offset).
///
/// Unlike crossfading (which requires sampling two clips simultaneously and pops on rapid
/// interruption), inertialization records the pose offset `(prev - target)` and angular/linear
/// velocity at transition time, then decays that offset smoothly to zero over `duration`
/// while only evaluating the single new target clip!
#[derive(Clone, Debug, Default)]
pub struct InertialBlend {
    /// Elapsed time into the active transition.
    elapsed: f32,
    /// Total blend duration in seconds (`0.0` when inactive).
    duration: f32,
    /// Per-bone initial offset axis (unit vector).
    rot_axes: Vec<Vec3>,
    /// Per-bone initial offset angle (radians, `>= 0`).
    rot_angles: Vec<f32>,
    /// Per-bone initial angular velocity along axis (rad/s).
    rot_vels: Vec<f32>,
    /// Initial pelvis translation offset.
    pelvis_offset: Vec3,
    /// Initial pelvis offset velocity.
    pelvis_vel: Vec3,
}

impl InertialBlend {
    /// Starts a new inertialized transition from `prev_pose` (with previous-frame pose
    /// `prev_prev_pose` from `prev_dt` seconds ago) into `target_pose` over `duration` seconds.
    pub fn transition(
        &mut self,
        prev_pose: &Pose,
        prev_prev_pose: Option<&Pose>,
        prev_dt: f32,
        target_pose: &Pose,
        duration: f32,
    ) {
        let n = prev_pose.rotations.len().min(target_pose.rotations.len());
        self.rot_axes.resize(n, Vec3::Y);
        self.rot_angles.resize(n, 0.0);
        self.rot_vels.resize(n, 0.0);
        self.elapsed = 0.0;
        self.duration = duration.max(1e-3);

        let inv_dt = if prev_dt > 1e-4 { 1.0 / prev_dt } else { 0.0 };

        for i in 0..n {
            let diff = shortest_arc(prev_pose.rotations[i] * target_pose.rotations[i].inverse());
            let (axis, angle) = diff.to_axis_angle();
            self.rot_axes[i] = axis;
            self.rot_angles[i] = angle;
            self.rot_vels[i] = if let Some(older) = prev_prev_pose
                && inv_dt > 0.0
                && i < older.rotations.len()
            {
                let prev_diff =
                    shortest_arc(older.rotations[i] * target_pose.rotations[i].inverse());
                let prev_angle = prev_diff.to_axis_angle().1;
                // Only preserve velocity moving toward zero to prevent overshoot.
                ((angle - prev_angle) * inv_dt).min(0.0)
            } else {
                0.0
            };
        }

        self.pelvis_offset = prev_pose.pelvis_offset - target_pose.pelvis_offset;
        self.pelvis_vel = if let Some(older) = prev_prev_pose
            && inv_dt > 0.0
        {
            (prev_pose.pelvis_offset - older.pelvis_offset) * inv_dt
        } else {
            Vec3::ZERO
        };
    }

    /// Whether an inertialized decay is currently active.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.duration > 0.0 && self.elapsed < self.duration
    }

    /// Advances by `dt` seconds and applies the remaining inertialized offset onto `pose` in place.
    pub fn apply(&mut self, pose: &mut Pose, dt: f32) {
        if !self.is_active() {
            return;
        }
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
        let t = self.elapsed;
        let d = self.duration;
        if t >= d {
            self.duration = 0.0;
            return;
        }
        let n = pose.rotations.len().min(self.rot_angles.len());
        for i in 0..n {
            let x = cubic_decay(self.rot_angles[i], self.rot_vels[i], t, d);
            if x.abs() > 1e-5 {
                let delta = Quat::from_axis_angle(self.rot_axes[i], x);
                pose.rotations[i] = (delta * pose.rotations[i]).normalize();
            }
        }
        let px = cubic_decay(self.pelvis_offset.x, self.pelvis_vel.x, t, d);
        let py = cubic_decay(self.pelvis_offset.y, self.pelvis_vel.y, t, d);
        let pz = cubic_decay(self.pelvis_offset.z, self.pelvis_vel.z, t, d);
        pose.pelvis_offset += Vec3::new(px, py, pz);
    }
}

/// Canonical shortest-arc quaternion with `w >= 0`.
#[inline]
fn shortest_arc(q: Quat) -> Quat {
    let q = q.normalize();
    if q.w < 0.0 { -q } else { q }
}

/// Cubic Hermite polynomial satisfying `f(0)=x0`, `f'(0)=v0`, `f(d)=0`, `f'(d)=0`.
#[inline]
fn cubic_decay(x0: f32, v0: f32, t: f32, d: f32) -> f32 {
    let u = (t / d).clamp(0.0, 1.0);
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = (u3 - 2.0 * u2 + u) * d;
    h00 * x0 + h10 * v0
}

/// Blending mode for a [`PoseLayer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerMode {
    /// Overrides bones according to `mask * weight` (e.g. wave or carry over walk).
    Override,
    /// Applies bone rotations additively over the base pose (e.g. breathing, recoil, lean).
    Additive,
}

/// One pose layer applied over the base pose.
#[derive(Clone, Debug)]
pub struct PoseLayer<'a> {
    /// Source pose for this layer.
    pub pose: &'a Pose,
    /// Which bones this layer affects.
    pub mask: &'a BoneMask,
    /// Overall layer strength (`0.0..=1.0`).
    pub weight: f32,
    /// Override vs additive composition.
    pub mode: LayerMode,
}

/// Analytic 2-bone Arm IK reach request for [`PoseStack`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandReach {
    /// Which arm reaches.
    pub side: Side,
    /// Target wrist position in character space.
    pub wrist_target: Vec3,
    /// Optional target hand orientation in character space.
    pub hand_rotation: Option<Quat>,
    /// Elbow bend pole direction in character space.
    pub elbow_pole: Vec3,
    /// Blend weight (`0.0..=1.0`).
    pub weight: f32,
}

/// Zero-allocation layered pose compositor.
///
/// Evaluates:
/// 1. Base pose (`copy_from`),
/// 2. Optional [`InertialBlend`] transition decay,
/// 3. Arbitrary masked override layers (e.g. upper-body carry/wave while walking),
/// 4. Arbitrary additive layers (breathing, aiming pitch, hit reactions),
/// 5. 2-bone analytic [`HandReach`] Arm IK targets,
/// 6. Automatic twist-bone roll distribution (`rig.apply_twist_bones`).
#[derive(Clone, Debug, Default)]
pub struct PoseStack {
    /// Reusable output buffer (zero heap allocations after first frame).
    pub output: Pose,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            rotations: Vec::new(),
            pelvis_offset: Vec3::ZERO,
        }
    }
}

impl PoseStack {
    /// Creates a new pose stack sized for `rig`.
    #[must_use]
    pub fn for_rig(rig: &Rig) -> Self {
        Self {
            output: Pose::bind(rig),
        }
    }

    /// Evaluates the full pose stack into `self.output` without allocating.
    pub fn evaluate(
        &mut self,
        rig: &Rig,
        base: &Pose,
        inertial: Option<(&mut InertialBlend, f32)>,
        layers: &[PoseLayer<'_>],
        reaches: &[HandReach],
    ) -> &mut Pose {
        self.output.copy_from(base);

        if let Some((blend, dt)) = inertial {
            blend.apply(&mut self.output, dt);
        }

        for layer in layers {
            let layer_w = layer.weight.clamp(0.0, 1.0);
            if layer_w <= 1e-5 {
                continue;
            }
            let n = self.output.rotations.len().min(layer.pose.rotations.len());
            for bone in 0..n {
                let w = (layer.mask.weight(bone) * layer_w).clamp(0.0, 1.0);
                if w <= 1e-5 {
                    continue;
                }
                match layer.mode {
                    LayerMode::Override => {
                        self.output.rotations[bone] =
                            self.output.rotations[bone].slerp(layer.pose.rotations[bone], w);
                    }
                    LayerMode::Additive => {
                        let add = Quat::IDENTITY.slerp(layer.pose.rotations[bone], w);
                        self.output.rotations[bone] =
                            (self.output.rotations[bone] * add).normalize();
                    }
                }
            }
            let pelvis_w = (layer.mask.weight(rig.pelvis) * layer_w).clamp(0.0, 1.0);
            if pelvis_w > 1e-5 {
                match layer.mode {
                    LayerMode::Override => {
                        self.output.pelvis_offset = self
                            .output
                            .pelvis_offset
                            .lerp(layer.pose.pelvis_offset, pelvis_w);
                    }
                    LayerMode::Additive => {
                        self.output.pelvis_offset += layer.pose.pelvis_offset * pelvis_w;
                    }
                }
            }
        }

        for reach in reaches {
            self.output.reach_hand(
                rig,
                reach.side,
                reach.wrist_target,
                reach.hand_rotation,
                reach.elbow_pole,
                reach.weight,
            );
        }

        rig.apply_twist_bones(&mut self.output);
        &mut self.output
    }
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
    fn upper_body_layer_overrides_arms_without_disturbing_legs() {
        let rig = rig();
        let mut walk = Pose::bind(&rig);
        let thigh_l = rig.leg(Side::Left).upper;
        let arm_r = rig.arm(Side::Right).upper;
        walk.rotations[thigh_l] = Quat::from_rotation_x(-0.5);

        let mut wave = Pose::bind(&rig);
        wave.rotations[arm_r] = Quat::from_rotation_z(1.2);
        wave.rotations[thigh_l] = Quat::from_rotation_x(0.8);

        let mask = BoneMask::upper_body(&rig);
        let mut stack = PoseStack::for_rig(&rig);
        let out = stack.evaluate(
            &rig,
            &walk,
            None,
            &[PoseLayer {
                pose: &wave,
                mask: &mask,
                weight: 1.0,
                mode: LayerMode::Override,
            }],
            &[],
        );

        assert!(
            out.rotations[thigh_l].angle_between(walk.rotations[thigh_l]) < 1e-4,
            "legs must keep base walk pose"
        );
        assert!(
            out.rotations[arm_r].angle_between(wave.rotations[arm_r]) < 1e-4,
            "right arm must take wave layer"
        );
    }

    #[test]
    fn inertial_blend_starts_at_prev_and_decays_smoothly_to_target() {
        let rig = rig();
        let mut prev = Pose::bind(&rig);
        let mut target = Pose::bind(&rig);
        let head = rig.head.expect("head");
        prev.rotations[head] = Quat::from_rotation_y(1.0);
        target.rotations[head] = Quat::IDENTITY;

        let mut blend = InertialBlend::default();
        blend.transition(&prev, None, 1.0 / 60.0, &target, 0.3);
        assert!(blend.is_active());

        let mut p0 = target.clone();
        blend.apply(&mut p0, 0.0);
        assert!(
            p0.rotations[head].angle_between(prev.rotations[head]) < 1e-4,
            "t=0 matches previous pose"
        );

        let mut p_mid = target.clone();
        blend.apply(&mut p_mid, 0.15);
        let mid_angle = p_mid.rotations[head].angle_between(Quat::IDENTITY);
        assert!(mid_angle > 0.3 && mid_angle < 0.7, "mid angle {mid_angle}");

        let mut p_end = target.clone();
        blend.apply(&mut p_end, 0.2);
        assert!(!blend.is_active());
        assert!(p_end.rotations[head].angle_between(target.rotations[head]) < 1e-4);
    }
}
