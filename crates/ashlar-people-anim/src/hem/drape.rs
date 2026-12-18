//! The long skirt hangs from a single waistband. It has to span both
//! legs even when one foot is a full stride ahead of the other.
//!
//! Each horizontal section has a left and a right front, one back and
//! two side seams. The pose supplies their offsets once per frame.
//! The bake stores the influence of each offset as a linear morph.
use crate::{Pose, Rig, Side};
use glam::Vec3;

const PREFIX: &str = "hemDrape";
const CHANNELS: usize = 8;
// Depth below the hip joints in metres on a body with a 434 mm thigh.
const DEPTHS: [f32; 7] = [-0.051, 0.072, 0.213, 0.348, 0.462, 0.604, 0.815];
const COUNT: usize = CHANNELS * DEPTHS.len();

/// Signed displacements shared by the animation sampler and wardrobe cook.
#[derive(Clone, Copy, Debug)]
pub struct Drape([f32; COUNT]);

#[derive(Clone, Copy, Default)]
struct Leg {
    knee: Vec3,
    foot: Vec3,
}

fn blend(t: f32) -> f32 {
    let x = t.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

impl Leg {
    fn front(self, depth: f32) -> [f32; 2] {
        let knee = self.knee.z.max(0.);
        let lift = self.knee.y.max(0.);
        let roll = (knee / 0.416).min(1.);
        let approach = blend((depth + 0.106) / 0.56);
        let rise = (depth + 0.105).clamp(0., 0.51) / 0.51;
        let shin = blend((depth - 0.34) / 0.39);
        let travel = (knee * (0.93 * approach + 0.059 * roll)).max(self.foot.z * shin * 0.80);
        // The flared cut already has slack in front. A long straight
        // step uses it up and lifts the hem over the leading toe. With
        // the thigh folded to the chest that extra lift is unnecessary.
        let stride = blend((self.foot.z - 0.31) / 0.24) * (1. - blend((lift - 0.33) / 0.095));
        let slack = (0.117 - 0.055 * stride) * blend((depth - 0.02) / 0.59);
        let z = (travel - slack).max(travel * 0.25);
        // When the pelvis pitches forward on the way out of a chair,
        // the knee can rise above the belt in pelvis space. Keep the
        // skirt on top of the thighs even near the root of the fold.
        let deep = (lift - 0.433).max(0.);
        let y = stride * shin * 0.090
            + (lift * 1.17).min(0.63) * rise
            + deep * 0.88 * blend((depth + 0.13) / 0.081) * (1. - rise).powi(2);
        [y, z]
    }
    fn back(self, depth: f32) -> [f32; 2] {
        let knee = (-self.knee.z).max(0.);
        let foot = (-self.foot.z).max(0.);
        let past = blend((depth - 0.02) / 0.46);
        let shin = blend((depth - 0.13) / 0.42);
        let travel = (knee * past).max(foot * shin);
        // The raised heel can be behind the knee even when the knee
        // has only just passed the hip. Leave room for the boot.
        let kick = blend((self.foot.y - 0.21) / 0.22) * blend(foot / 0.126);
        let slack = (0.128 * (1. - kick)) * blend((depth + 0.01) / 0.61);
        let z = (travel - slack).max(travel * 0.18) + 0.049 * kick * shin;
        let y = (self.knee.y.max(0.) * past).max(self.foot.y.max(0.) * shin * 0.39);
        [y, z]
    }
    fn width(self, sign: f32, depth: f32) -> f32 {
        let knee = self.knee.x * sign * blend((depth + 0.01) / 0.46);
        let foot = self.foot.x * sign * blend((depth - 0.23) / 0.51);
        (knee.max(foot) - 0.024).max(0.) * 0.85
    }
}

impl Drape {
    /// Count of possible targets. A shorter skirt only needs the first rows.
    pub const TARGETS: usize = COUNT;

    /// Name shared by the animation and bake.
    #[must_use]
    pub fn name(index: usize) -> String {
        format!("{PREFIX}{index:02}")
    }

    /// Influence on a vertex in hip space at reference scale.
    #[must_use]
    pub fn basis(index: usize, p: Vec3) -> Vec3 {
        let row = index / CHANNELS;
        let h = -p.y;
        let Some(depth) = DEPTHS.get(row).copied() else {
            return Vec3::ZERO;
        };
        let low = if row == 0 { -0.134 } else { DEPTHS[row - 1] };
        let high = DEPTHS.get(row + 1).copied().unwrap_or(1.18);
        let ramp = if h < depth {
            (h - low) / (depth - low)
        } else if row == DEPTHS.len() - 1 {
            1.
        } else {
            (high - h) / (high - depth)
        };
        let left = blend((p.x + 0.154) / 0.308);
        // Spread the motion over the wider hem. A fixed width here
        // stretches the narrow strip at each side seam as the legs part.
        let reach = (0.137 + 0.27 * h.max(0.)).min(0.42);
        let back = reach.min(0.224);
        let front = blend((back + p.z) / (back + reach));
        let channel = match index % CHANNELS {
            0 => Vec3::Y * front * left,
            1 => Vec3::Z * front * left,
            2 => Vec3::Y * front * (1. - left),
            3 => Vec3::Z * front * (1. - left),
            4 => Vec3::Y * (1. - front),
            5 => Vec3::NEG_Z * (1. - front),
            6 => Vec3::X * blend(p.x / 0.235) * front,
            _ => Vec3::NEG_X * blend(-p.x / 0.235) * front,
        };
        channel * ramp.max(0.)
    }

    pub(super) fn of(rig: &Rig, pose: &Pose) -> Self {
        let inv = pose.world(rig, rig.pelvis).inverse();
        let legs = Side::BOTH.map(|side| {
            let chain = rig.leg(side);
            let root = pose.position(rig, chain.upper);
            let bind = rig.bind(chain.upper);
            let scale = 0.434 / bind.distance(rig.bind(chain.lower)).max(0.12);
            let delta =
                |bone| (inv * (pose.position(rig, bone) - root) - (rig.bind(bone) - bind)) * scale;
            Leg {
                knee: delta(chain.lower),
                foot: delta(chain.end),
            }
        });
        Self::around(legs)
    }
    fn around([left, right]: [Leg; 2]) -> Self {
        let mut out = [0.; COUNT];
        for (row, d) in DEPTHS.into_iter().enumerate() {
            let [ly, lz] = left.front(d);
            let [ry, rz] = right.front(d);
            let [lby, lbz] = left.back(d);
            let [rby, rbz] = right.back(d);
            let joined = blend((d + 0.12) / 0.23);
            let seated = blend((left.foot.z.min(right.foot.z) - 0.075) / 0.32);
            // The raised knee takes up slack across the lap. The calf on the
            // other side can still carry the back of the skirt on a long step.
            let by = lby.max(rby) * (0.77 - 0.08 * seated);
            let bz = lbz.max(rbz) - 0.51 * lz.min(rz) * blend((d - 0.27) / 0.49) * seated;
            // Pull the sides of the front panel in as the step uses
            // its fullness. The back must still clear a lifted heel.
            let tighten =
                (lz.max(rz) + bz.max(0.)) * blend((d - 0.07) / 0.53) * 0.095 * (1. - seated);
            out[row * CHANNELS..][..CHANNELS].copy_from_slice(&[
                ly + 0.88 * joined * (ry - ly).max(0.),
                lz + 0.70 * joined * (rz - lz).max(0.),
                ry + 0.88 * joined * (ly - ry).max(0.),
                rz + 0.70 * joined * (lz - rz).max(0.),
                by,
                bz,
                left.width(1., d) - tighten,
                right.width(-1., d) - tighten,
            ]);
        }
        Self(out)
    }
    pub(super) fn weight(&self, name: &str) -> Option<f32> {
        let i = name.strip_prefix(PREFIX)?.parse::<usize>().ok()?;
        self.0.get(i).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn displacement(drape: &Drape, point: Vec3) -> Vec3 {
        (0..COUNT)
            .map(|i| Drape::basis(i, point) * drape.weight(&Drape::name(i)).expect("named target"))
            .sum()
    }

    #[test]
    fn stride_preserves_the_belt_and_joins_the_two_sides_of_the_lap() {
        let rest = Drape::around([Leg::default(); 2]);
        assert_eq!(rest.0, [0.; COUNT]);
        assert_eq!(rest.weight("hemDrape56"), None);
        let bent = Leg {
            knee: Vec3::new(0.05, 0.434, 0.434),
            foot: Vec3::new(0.05, 0.43, 0.46),
        };
        // The flared cut already has slack in front. A long straight
        // step uses it up and lifts the hem over the leading toe. With
        // the thigh folded to the chest that extra lift is unnecessary.
        let stride = Drape::around([bent, Leg::default()]);
        let front = Vec3::new(0.157, -0.462, 0.169);
        let other = Vec3::new(-front.x, front.y, front.z);
        let step = displacement(&stride, front);
        let joined = displacement(&stride, other);
        assert!(step.y > 0.42);
        let straight = Leg {
            knee: bent.knee.with_x(0.),
            foot: bent.foot.with_x(0.),
        };
        let straight_front = displacement(&Drape::around([straight, Leg::default()]), front);
        assert!(step.x > straight_front.x + 0.01);
        // Count the room in the pattern as well as the displacement.
        // Moving the entire front out by the full leg travel balloons
        // the skirt by the amount it already cleared the knee at rest.
        let clearance = front.z + step.z - bent.knee.z;
        assert!(
            (0.026..0.102).contains(&clearance),
            "knee clearance {clearance}"
        );
        assert!(joined.z < step.z && joined.z > step.z * 0.5);
        assert_eq!(
            displacement(&stride, Vec3::new(0.08, 0.135, 0.12)),
            Vec3::ZERO
        );
        let lap = Drape::around([bent, bent]);
        assert!((displacement(&lap, front).y - displacement(&lap, other).y).abs() < 1e-6);
    }
}
