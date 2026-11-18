//! Spatial solid deformers (`Taper`, `Twist`, `Bend`, `SculptWobble`) evaluated
//! deterministically as orientation-preserving 3D warps.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::{Axis, ValidationError, require};

/// Spatial deformation applied to an evaluated solid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Deformer {
    /// Non-uniform 2D cross-section scale varying linearly along `axis` over `range`.
    ///
    /// Scales the two tangent axes `(u, v) = axis.tangents()` from `scale_start`
    /// at `range[0]` to `scale_end` at `range[1]`.
    Taper {
        /// Primary progression axis.
        axis: Axis,
        /// `[min, max]` interval along `axis` (`min < max`).
        range: [f64; 2],
        /// Positive `[scale_u, scale_v]` at `range[0]`.
        scale_start: [f64; 2],
        /// Positive `[scale_u, scale_v]` at `range[1]`.
        scale_end: [f64; 2],
    },
    /// Axial torsion rotating `(u, v) = axis.tangents()` linearly from `0` to
    /// `angle_degrees` across `range` along `axis`.
    Twist {
        /// Torsion axis.
        axis: Axis,
        /// `[min, max]` interval along `axis` (`min < max`).
        range: [f64; 2],
        /// Total twist angle in degrees at `range[1]`.
        angle_degrees: f64,
    },
    /// Cylindrical arc bend curving `axis` toward `bend_dir` by `angle_degrees`
    /// across `range` (with neutral plane `p[bend_dir] == 0.0`).
    Bend {
        /// Longitudinal axis being bent.
        axis: Axis,
        /// Perpendicular direction toward which positive `angle_degrees` bends.
        bend_dir: Axis,
        /// `[min, max]` interval along `axis` (`min < max`).
        range: [f64; 2],
        /// Bend angle in degrees (`-350.0..=350.0`).
        angle_degrees: f64,
    },
    /// Deterministic smooth 3D band-limited displacement for hand-hewn timber,
    /// dressed medieval stone, forged ironwork, and organic irregularity.
    SculptWobble {
        /// Maximum displacement amplitude in metres (`0.0 < amplitude <= 0.5`).
        amplitude: f64,
        /// Spatial frequency in cycles per metre (`> 0.0`, with
        /// `amplitude * frequency <= 0.22` to preserve positive Jacobian).
        frequency: f64,
        /// Deterministic hash seed.
        seed: u32,
    },
}

impl Deformer {
    /// Validate deformer parameters against invertibility and finiteness invariants.
    ///
    /// # Errors
    ///
    /// Returns a [`ValidationError`] at `path` when any range or factor is invalid.
    pub fn validate(&self, path: &str) -> Result<(), ValidationError> {
        match *self {
            Self::Taper {
                range,
                scale_start,
                scale_end,
                ..
            } => {
                require(
                    range[0].is_finite() && range[1].is_finite() && range[1] > range[0] + 1e-7,
                    &format!("{path}.range"),
                    "taper range requires finite min < max",
                )?;
                require(
                    scale_start.iter().all(|s| s.is_finite() && *s > 1e-4)
                        && scale_end.iter().all(|s| s.is_finite() && *s > 1e-4),
                    path,
                    "taper scale factors must be finite and > 0.0001",
                )
            }
            Self::Twist {
                range,
                angle_degrees,
                ..
            } => {
                require(
                    range[0].is_finite() && range[1].is_finite() && range[1] > range[0] + 1e-7,
                    &format!("{path}.range"),
                    "twist range requires finite min < max",
                )?;
                require(
                    angle_degrees.is_finite() && angle_degrees.abs() <= 3600.0,
                    &format!("{path}.angle_degrees"),
                    "twist angle_degrees must be finite within +-3600 degrees",
                )
            }
            Self::Bend {
                axis,
                bend_dir,
                range,
                angle_degrees,
            } => {
                require(
                    axis != bend_dir,
                    path,
                    "bend_dir must be perpendicular to axis",
                )?;
                require(
                    range[0].is_finite() && range[1].is_finite() && range[1] > range[0] + 1e-7,
                    &format!("{path}.range"),
                    "bend range requires finite min < max",
                )?;
                require(
                    angle_degrees.is_finite() && (-350.0..=350.0).contains(&angle_degrees),
                    &format!("{path}.angle_degrees"),
                    "bend angle_degrees must be finite in -350..=350",
                )
            }
            Self::SculptWobble {
                amplitude,
                frequency,
                ..
            } => {
                require(
                    amplitude.is_finite() && amplitude > 0.0 && amplitude <= 0.5,
                    &format!("{path}.amplitude"),
                    "sculpt wobble amplitude must be finite in (0, 0.5]",
                )?;
                require(
                    frequency.is_finite() && frequency > 0.0 && amplitude * frequency <= 0.22,
                    &format!("{path}.frequency"),
                    "sculpt wobble requires frequency > 0 and amplitude * frequency <= 0.22",
                )
            }
        }
    }

    /// Map one 3D point through this deformer.
    #[must_use]
    pub fn apply_point(&self, point: DVec3) -> DVec3 {
        let mut p = point.to_array();
        match *self {
            Self::Taper {
                axis,
                range,
                scale_start,
                scale_end,
            } => {
                let ax = axis.index();
                let (u, v) = axis.tangents();
                let t = ((p[ax] - range[0]) / (range[1] - range[0])).clamp(0.0, 1.0);
                let su = scale_start[0] + (scale_end[0] - scale_start[0]) * t;
                let sv = scale_start[1] + (scale_end[1] - scale_start[1]) * t;
                p[u.index()] *= su;
                p[v.index()] *= sv;
                DVec3::from_array(p)
            }
            Self::Twist {
                axis,
                range,
                angle_degrees,
            } => {
                let ax = axis.index();
                let (u, v) = axis.tangents();
                let ui = u.index();
                let vi = v.index();
                let t = ((p[ax] - range[0]) / (range[1] - range[0])).clamp(0.0, 1.0);
                let (sin_a, cos_a) = (angle_degrees.to_radians() * t).sin_cos();
                let pu = p[ui];
                let pv = p[vi];
                p[ui] = pu * cos_a - pv * sin_a;
                p[vi] = pu * sin_a + pv * cos_a;
                DVec3::from_array(p)
            }
            Self::Bend {
                axis,
                bend_dir,
                range,
                angle_degrees,
            } => {
                let theta = angle_degrees.to_radians();
                if theta.abs() < 1e-7 {
                    return point;
                }
                let ax = axis.index();
                let bd = bend_dir.index();
                let span = range[1] - range[0];
                let radius = span / theta;
                let s = p[ax] - range[0];
                let r_local = radius - p[bd];
                if s < 0.0 {
                    // Before `range[0]`, tangent is unchanged (`phi = 0`).
                    point
                } else if s <= span {
                    let phi = s / radius;
                    let (sin_p, cos_p) = phi.sin_cos();
                    p[ax] = range[0] + r_local * sin_p;
                    p[bd] = radius - r_local * cos_p;
                    DVec3::from_array(p)
                } else {
                    // Past `range[1]`, continue along the rotated end tangent at `phi = theta`.
                    let extra = s - span;
                    let (sin_t, cos_t) = theta.sin_cos();
                    p[ax] = range[0] + r_local * sin_t + extra * cos_t;
                    p[bd] = radius - r_local * cos_t + extra * sin_t;
                    DVec3::from_array(p)
                }
            }
            Self::SculptWobble {
                amplitude,
                frequency,
                seed,
            } => {
                let q = point * frequency;
                let dx = smooth_value_noise_3d(q, seed);
                let dy =
                    smooth_value_noise_3d(q + DVec3::new(17.3, 31.7, 47.1), seed ^ 0x9E37_79B9);
                let dz =
                    smooth_value_noise_3d(q + DVec3::new(59.9, 13.1, 83.7), seed ^ 0x517C_C1B7);
                point + DVec3::new(dx, dy, dz) * amplitude
            }
        }
    }

    /// Compute a conservative axis-aligned bounding box around `input_bounds`
    /// after applying this deformer.
    #[must_use]
    pub fn transform_bounds(&self, [lo, hi]: [DVec3; 2]) -> [DVec3; 2] {
        let mut min_out = DVec3::splat(f64::INFINITY);
        let mut max_out = DVec3::splat(f64::NEG_INFINITY);
        // Sample a 5x5x5 grid across the input box plus analytical rotational/noise padding.
        for ix in 0..=4 {
            let fx = f64::from(ix) * 0.25;
            let x = lo.x + (hi.x - lo.x) * fx;
            for iy in 0..=4 {
                let fy = f64::from(iy) * 0.25;
                let y = lo.y + (hi.y - lo.y) * fy;
                for iz in 0..=4 {
                    let fz = f64::from(iz) * 0.25;
                    let z = lo.z + (hi.z - lo.z) * fz;
                    let w = self.apply_point(DVec3::new(x, y, z));
                    min_out = min_out.min(w);
                    max_out = max_out.max(w);
                }
            }
        }
        let pad = match *self {
            Self::SculptWobble { amplitude, .. } => amplitude * 1.1,
            Self::Twist { .. } | Self::Bend { .. } => (hi - lo).length() * 0.15,
            Self::Taper { .. } => 0.0,
        };
        [min_out - DVec3::splat(pad), max_out + DVec3::splat(pad)]
    }
}

/// Deterministic C2-quintic 3D value noise in `[-1.0, 1.0]`.
pub(crate) fn smooth_value_noise_3d(pos: DVec3, seed: u32) -> f64 {
    let fl = pos.floor();
    let fr = pos - fl;
    // Quintic smoothstep 6t^5 - 15t^4 + 10t^3
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let wu = fade(fr.x);
    let wv = fade(fr.y);
    let ww = fade(fr.z);

    #[expect(
        clippy::cast_possible_truncation,
        reason = "bounded grid lattice coords"
    )]
    let [ix, iy, iz] = [fl.x as i32, fl.y as i32, fl.z as i32];

    let sample = |dx: i32, dy: i32, dz: i32| -> f64 {
        let mut hash = seed;
        hash ^= (ix.wrapping_add(dx))
            .cast_unsigned()
            .wrapping_mul(0x85EB_CA6B);
        hash = hash.rotate_left(13).wrapping_mul(5);
        hash ^= (iy.wrapping_add(dy))
            .cast_unsigned()
            .wrapping_mul(0xC2B2_AE35);
        hash = hash.rotate_left(15).wrapping_mul(0x27D4_EB2F);
        hash ^= (iz.wrapping_add(dz))
            .cast_unsigned()
            .wrapping_mul(0x1656_67B1);
        hash ^= hash >> 16;
        hash = hash.wrapping_mul(0x85EB_CA6B);
        hash ^= hash >> 13;
        (f64::from(hash) / f64::from(u32::MAX)) * 2.0 - 1.0
    };

    let c000 = sample(0, 0, 0);
    let c100 = sample(1, 0, 0);
    let c010 = sample(0, 1, 0);
    let c110 = sample(1, 1, 0);
    let c001 = sample(0, 0, 1);
    let c101 = sample(1, 0, 1);
    let c011 = sample(0, 1, 1);
    let c111 = sample(1, 1, 1);

    let x00 = c000 + (c100 - c000) * wu;
    let x10 = c010 + (c110 - c010) * wu;
    let x01 = c001 + (c101 - c001) * wu;
    let x11 = c011 + (c111 - c011) * wu;
    let y0 = x00 + (x10 - x00) * wv;
    let y1 = x01 + (x11 - x01) * wv;
    y0 + (y1 - y0) * ww
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn bend_90_degrees_turns_end_of_bar_onto_quarter_circle() {
        let bend = Deformer::Bend {
            axis: Axis::X,
            bend_dir: Axis::Y,
            range: [0.0, std::f64::consts::FRAC_PI_2],
            angle_degrees: 90.0,
        };
        bend.validate("bend").unwrap();
        // With span = pi/2 and theta = pi/2, radius = 1.0:
        // neutral point (pi/2, 0, 0) maps to (1.0, 1.0, 0.0).
        let out = bend.apply_point(DVec3::new(std::f64::consts::FRAC_PI_2, 0.0, 0.0));
        assert!(
            (out - DVec3::new(1.0, 1.0, 0.0)).length() < 1e-9,
            "out = {out}"
        );
    }

    #[test]
    fn sculpt_wobble_refuses_self_inverting_frequency_product() {
        let bad = Deformer::SculptWobble {
            amplitude: 0.2,
            frequency: 2.0,
            seed: 7,
        };
        assert!(bad.validate("wobble").is_err());

        let good = Deformer::SculptWobble {
            amplitude: 0.02,
            frequency: 4.0,
            seed: 7,
        };
        good.validate("wobble").unwrap();
    }
}
