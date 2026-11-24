//! One pose of a skeleton, and the solvers that build it.

use glam::{Quat, Vec3};

use crate::rig::{Rig, Side};

/// A pose: one rotation per bone relative to its parent, and how far the pelvis has moved
/// from where the bind pose holds it.
///
/// Bones rest with identity rotations, so a rotation here is the whole local rotation an
/// engine applies. The pelvis offset is in the frame of the pelvis's parent, which never
/// rotates, so it is in character space.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// Rotation of each bone relative to its parent.
    pub rotations: Vec<Quat>,
    /// Translation of the pelvis away from its bind position.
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

    /// Rotation of a bone in character space: every rotation from the root down to it.
    #[must_use]
    pub fn world(&self, rig: &Rig, bone: usize) -> Quat {
        match rig.parent(bone) {
            Some(parent) => self.world(rig, parent) * self.rotations[bone],
            None => self.rotations[bone],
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

    /// Sets a bone's rotation in character space. Its ancestors must already be posed.
    pub fn set_world(&mut self, rig: &Rig, bone: usize, world: Quat) {
        let parent = rig
            .parent(bone)
            .map_or(Quat::IDENTITY, |parent| self.world(rig, parent));
        self.rotations[bone] = (parent.inverse() * world).normalize();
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

    /// Places a foot. `ankle` is where the ankle joint goes and `foot` is the rotation of
    /// the foot from flat on the ground, both in character space. `toes` is the same for
    /// the front of the foot. The knee bends towards `pole`.
    ///
    /// A target beyond the leg's reach is pulled in until the leg is almost straight.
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
        let knee = hinge(hip, ankle, thigh, calf, pole);
        self.aim(rig, leg.upper, knee - hip, 0.0);
        let reached = hip + (knee - hip).normalize_or(Vec3::NEG_Y) * thigh;
        self.aim(rig, leg.lower, ankle - reached, 0.0);
        self.set_world(rig, leg.end, foot);
        if let Some(tip) = leg.tip {
            self.set_world(rig, tip, toes);
        }
    }

    /// Blends towards `other` by `t`, bone by bone.
    #[must_use]
    pub fn blend(&self, other: &Self, t: f32) -> Self {
        Self {
            rotations: self
                .rotations
                .iter()
                .zip(&other.rotations)
                .map(|(a, b)| a.slerp(*b, t))
                .collect(),
            pelvis_offset: self.pelvis_offset.lerp(other.pelvis_offset, t),
        }
    }
}

/// How straight a limb may be drawn, as a share of its full length. A little short of one
/// keeps the hinge from snapping straight and back.
const MAX_REACH: f32 = 0.995;

/// Where the middle joint of a two-bone limb goes, given its root, its end and the lengths
/// of its two bones. The joint bends towards `pole`.
fn hinge(root: Vec3, end: Vec3, upper: f32, lower: f32, pole: Vec3) -> Vec3 {
    let reach = (upper + lower) * MAX_REACH;
    let shortest = (upper - lower).abs() + 1e-4;
    let span = end - root;
    let distance = span.length().clamp(shortest, reach);
    let along = span.normalize_or(Vec3::NEG_Y);
    let to_joint = (upper * upper - lower * lower + distance * distance) / (2.0 * distance);
    let out = (upper * upper - to_joint * to_joint).max(0.0).sqrt();
    let bend = pole.reject_from_normalized(along).normalize_or(Vec3::Z);
    root + along * to_joint + bend * out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hinge_keeps_both_bone_lengths() {
        let root = Vec3::new(0.1, 0.9, 0.0);
        let end = Vec3::new(0.1, 0.2, 0.25);
        let joint = hinge(root, end, 0.42, 0.40, Vec3::Z);
        assert!((joint.distance(root) - 0.42).abs() < 1e-4);
        assert!((joint.distance(end) - 0.40).abs() < 1e-4);
        assert!(joint.z > 0.1, "the knee should bend forward, got {joint}");
    }

    #[test]
    fn a_target_out_of_reach_leaves_the_limb_almost_straight() {
        let root = Vec3::new(0.0, 1.0, 0.0);
        let joint = hinge(root, Vec3::new(0.0, -1.0, 0.0), 0.4, 0.4, Vec3::Z);
        assert!((joint.distance(root) - 0.4).abs() < 1e-4);
        assert!(joint.z > 0.0 && joint.z < 0.1);
    }
}
