//! Cloth on the lap follows the two thigh rotations after blending and foot placement.
mod drape;
use crate::{Pose, Rig, Side};
pub use drape::Drape;
use glam::Vec3;

/// The two bends and the extra room between the knees on a long stride.
/// These shapes are owned by the garment, independent of the face and clip.
#[derive(Clone, Copy, Debug, Default)]
pub struct HemLift([f32; 5], Option<Drape>);

impl HemLift {
    /// Reserved morph names in the order the cook builds them.
    pub const NAMES: [&'static str; 5] = [
        "hemLeft45",
        "hemRight45",
        "hemLeft90",
        "hemRight90",
        "hemStride",
    ];

    /// Forward flexion in the frame of the pelvis. The same swing can look
    /// very different in world space while sitting and while leaning forward.
    #[must_use]
    pub fn of(rig: &Rig, pose: &Pose) -> Self {
        if pose.rotations.len() < rig.len() {
            return Self::default();
        }
        let inverse = pose.world(rig, rig.pelvis).inverse();
        let [left, right] = Side::BOTH.map(|side| {
            let thigh = rig.leg(side).upper;
            let down = inverse * pose.world(rig, thigh) * Vec3::NEG_Y;
            down.z.atan2(-down.y).to_degrees().clamp(0., 90.)
        });
        let mut hem = Self::bends(left, right);
        hem.1 = Some(Drape::of(rig, pose));
        hem
    }

    fn bends(left: f32, right: f32) -> Self {
        let weight = |angle: f32, target: f32| (1. - (angle - target).abs() / 45.).max(0.);
        let ramp = |x: f32| {
            let t = x.clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        Self(
            [
                weight(left, 45.),
                weight(right, 45.),
                weight(left, 90.),
                weight(right, 90.),
                ramp((left.max(right) - 23.) / 36.) * ramp((left - right).abs() / 42.),
            ],
            None,
        )
    }

    /// Weight for a named hem shape, leaving all other shapes alone.
    #[must_use]
    pub fn weight(&self, name: &str) -> Option<f32> {
        if name.starts_with("hemDrape") {
            return self.1.as_ref()?.weight(name);
        }
        Self::NAMES
            .iter()
            .position(|&n| n == name)
            .map(|i| self.0[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_knee_lifts_the_hem_but_the_lap_does_not_pull_apart() {
        assert_eq!(HemLift::bends(0., 0.).0, [0.; 5]);
        let sitting = HemLift::bends(90., 90.);
        assert_eq!(sitting.0, [0., 0., 1., 1., 0.]);
        assert_eq!(sitting.weight("eyeBlinkLeft"), None);
        let step = HemLift::bends(67.5, 0.);
        assert_eq!(step.0, [0.5, 0., 0.5, 0., 1.]);
        assert_eq!(HemLift::bends(0., 67.5).0, [0., 0.5, 0., 0.5, 1.]);
    }
}
