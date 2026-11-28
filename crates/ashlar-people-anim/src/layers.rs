//! An inertialised change from one pose to another.

use glam::{Quat, Vec3};

use crate::pose::Pose;

/// An inertialised change of pose.
///
/// A crossfade samples both poses for the length of the fade, and a fade begun from the
/// middle of another jumps. Inertialisation takes the difference between the pose that
/// was drawn and the new one, with how fast it was changing, and lets it die away over
/// the blend while only the new pose is sampled. Each bone's difference is a rotation
/// vector and the pelvis's an offset; each of their three components decays on its own by
/// the quintic of Bollo's inertialisation (GDC 2018): it starts at the difference and its
/// rate, comes to rest at nought, and never passes it. A rate that would carry a
/// component past nought sooner than the blend ends shortens that component's decay
/// instead, and a rate away from nought is dropped.
#[derive(Clone, Debug, Default)]
pub struct InertialBlend {
    /// Seconds into the change.
    elapsed: f32,
    /// Length of the change in seconds, `0.0` when there is none.
    duration: f32,
    /// Each bone's three decays, for the components of its rotation vector.
    bones: Vec<[Decay; 3]>,
    /// The pelvis offset's three decays.
    pelvis: [Decay; 3],
}

/// One component of a difference dying away: a quintic from `x0` at rate `v0` and
/// acceleration `a0` to rest at nought at `t1`, and nought after.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Decay {
    x0: f32,
    v0: f32,
    a0: f32,
    t1: f32,
    a: f32,
    b: f32,
    c: f32,
}

impl Decay {
    fn new(x0: f32, v0: f32, duration: f32) -> Self {
        if x0.abs() < 1e-7 || duration <= 0.0 {
            return Self::default();
        }
        // A rate away from nought is dropped; one towards it that would cross nought
        // before the end shortens the decay to where the quintic just reaches it.
        let v0 = if v0 * x0 > 0.0 { 0.0 } else { v0 };
        let t1 = if v0.abs() > 1e-7 {
            duration.min(-5.0 * x0 / v0)
        } else {
            duration
        }
        .max(1e-4);
        let t2 = t1 * t1;
        // The acceleration that, with the rate, keeps the quintic on its side of nought.
        let a0 = {
            let raw = (-8.0 * v0 * t1 - 20.0 * x0) / t2;
            if x0 > 0.0 { raw.max(0.0) } else { raw.min(0.0) }
        };
        let (t3, t4, t5) = (t2 * t1, t2 * t2, t2 * t2 * t1);
        Self {
            x0,
            v0,
            a0,
            t1,
            a: -(a0 * t2 + 6.0 * v0 * t1 + 12.0 * x0) / (2.0 * t5),
            b: (3.0 * a0 * t2 + 16.0 * v0 * t1 + 30.0 * x0) / (2.0 * t4),
            c: -(3.0 * a0 * t2 + 12.0 * v0 * t1 + 20.0 * x0) / (2.0 * t3),
        }
    }

    fn at(&self, t: f32) -> f32 {
        if t >= self.t1 {
            return 0.0;
        }
        let t = t.max(0.0);
        ((((self.a * t + self.b) * t + self.c) * t + 0.5 * self.a0) * t + self.v0) * t + self.x0
    }
}

impl InertialBlend {
    /// Starts a change into `target_pose` over `duration` seconds from `prev_pose`, the
    /// pose last drawn, with `prev_prev_pose`, the one drawn `prev_dt` seconds before it,
    /// for how fast it was moving.
    pub fn transition(
        &mut self,
        prev_pose: &Pose,
        prev_prev_pose: Option<&Pose>,
        prev_dt: f32,
        target_pose: &Pose,
        duration: f32,
    ) {
        let n = prev_pose.rotations.len().min(target_pose.rotations.len());
        self.elapsed = 0.0;
        self.duration = duration.max(1e-3);
        let inv_dt = if prev_dt > 1e-4 { 1.0 / prev_dt } else { 0.0 };
        let older = prev_prev_pose.filter(|_| inv_dt > 0.0);

        // The difference a bone has from the target, as a rotation vector, and how fast it
        // was changing, both per axis.
        let offset = |from: Quat, to: Quat| shortest_arc(from * to.inverse()).to_scaled_axis();
        self.bones.clear();
        self.bones.extend((0..n).map(|i| {
            let target = target_pose.rotations[i];
            let x0 = offset(prev_pose.rotations[i], target);
            let v0 = older
                .and_then(|older| older.rotations.get(i))
                .map_or(Vec3::ZERO, |&was| (x0 - offset(was, target)) * inv_dt);
            [0, 1, 2].map(|axis| Decay::new(x0[axis], v0[axis], self.duration))
        }));

        let x0 = prev_pose.pelvis_offset - target_pose.pelvis_offset;
        let v0 = older.map_or(Vec3::ZERO, |older| {
            (x0 - (older.pelvis_offset - target_pose.pelvis_offset)) * inv_dt
        });
        self.pelvis = [0, 1, 2].map(|axis| Decay::new(x0[axis], v0[axis], self.duration));
    }

    /// Whether a change is under way.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.duration > 0.0 && self.elapsed < self.duration
    }

    /// Advances by `dt` seconds and adds what is left of the difference onto `pose`.
    pub fn apply(&mut self, pose: &mut Pose, dt: f32) {
        if !self.is_active() {
            return;
        }
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
        let t = self.elapsed;
        if t >= self.duration {
            self.duration = 0.0;
            return;
        }
        for (rotation, decays) in pose.rotations.iter_mut().zip(&self.bones) {
            let left = Vec3::new(decays[0].at(t), decays[1].at(t), decays[2].at(t));
            if left.length_squared() > 1e-12 {
                *rotation = (Quat::from_scaled_axis(left) * *rotation).normalize();
            }
        }
        let [x, y, z] = &self.pelvis;
        pose.pelvis_offset += Vec3::new(x.at(t), y.at(t), z.at(t));
    }
}

/// Canonical shortest-arc quaternion with `w >= 0`.
#[inline]
fn shortest_arc(q: Quat) -> Quat {
    let q = q.normalize();
    if q.w < 0.0 { -q } else { q }
}

#[cfg(test)]
mod tests {
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    use super::*;
    use crate::rig::Rig;

    fn rig() -> Rig {
        let pack = build_synthetic_pack();
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character");
        Rig::new(&person.skeleton).expect("rig")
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

    /// The head's turn from the target about `Y` while a change from `x0` rad moving at
    /// `v0` rad/s plays out over `d` seconds, sampled each millisecond.
    fn decay_of(x0: f32, v0: f32, d: f32) -> Vec<f32> {
        let rig = rig();
        let head = rig.head.expect("head");
        let target = Pose::bind(&rig);
        let dt = 1.0 / 60.0;
        let mut prev = target.clone();
        prev.rotations[head] = Quat::from_rotation_y(x0);
        let mut older = target.clone();
        older.rotations[head] = Quat::from_rotation_y(x0 - v0 * dt);
        let mut blend = InertialBlend::default();
        blend.transition(&prev, Some(&older), dt, &target, d);
        let mut out = Vec::new();
        while blend.is_active() {
            let mut pose = target.clone();
            blend.apply(&mut pose, 0.001);
            out.push(pose.rotations[head].to_scaled_axis().y);
        }
        out
    }

    #[test]
    fn a_change_moving_fast_towards_its_target_does_not_pass_it() {
        // At 3 rad/s a cubic over 0.3 s would swing 0.06 rad past the target mid-blend.
        let path = decay_of(0.1, -3.0, 0.3);
        let worst = path.iter().copied().fold(f32::MAX, f32::min);
        assert!(worst > -1e-5, "the head swings {worst} rad past the target");
        assert!(
            path[0] < 0.1 && path[0] > 0.09,
            "it leaves at its own pace: {}",
            path[0]
        );
        // The mirror image does not pass it either.
        let path = decay_of(-0.1, 3.0, 0.3);
        assert!(path.iter().all(|&x| x < 1e-5));
    }

    #[test]
    fn a_change_moving_away_from_its_target_comes_back_without_passing_it() {
        let path = decay_of(0.2, 2.0, 0.3);
        assert!(path.iter().all(|&x| (-1e-5..=0.2 + 1e-5).contains(&x)));
        assert!(
            path.windows(2).all(|w| w[1] <= w[0] + 1e-6),
            "it only falls"
        );
    }

    #[test]
    fn the_pelvis_settles_without_passing_its_target() {
        let rig = rig();
        let target = Pose::bind(&rig);
        let mut prev = target.clone();
        prev.pelvis_offset = Vec3::new(0.05, -0.02, 0.0);
        let mut older = target.clone();
        older.pelvis_offset = Vec3::new(0.1, -0.05, 0.0);
        let mut blend = InertialBlend::default();
        blend.transition(&prev, Some(&older), 1.0 / 60.0, &target, 0.3);
        while blend.is_active() {
            let mut pose = target.clone();
            blend.apply(&mut pose, 0.001);
            let at = pose.pelvis_offset;
            assert!(
                at.x > -1e-6 && at.y < 1e-6,
                "the pelvis passes its target: {at}"
            );
        }
    }
}
