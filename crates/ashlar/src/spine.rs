//! Semantic, serialisable 3D spine curves (`Spine3D`) for sweeps, lofts,
//! cables, sagging catenary chains, banners, arches, and spiral ironwork.

use std::f64::consts::{PI, TAU};

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::{ValidationError, require};

/// Declarative 3D curve primitive evaluated into polyline stations at mesh/LOD time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[must_use]
pub enum Spine3D {
    /// Explicit 3D polyline stations.
    Polyline {
        /// Ordered 3D points (`>= 2`).
        points: Vec<[f64; 3]>,
    },
    /// Exact physical hyperbolic-cosine hanging catenary between `start` and
    /// `end` whose midpoint dips `sag` metres below the straight chord midpoint.
    Catenary {
        /// First anchor point `[x, y, z]` in metres.
        start: [f64; 3],
        /// Second anchor point `[x, y, z]` in metres.
        end: [f64; 3],
        /// Vertical sag at the horizontal midpoint in metres (`>= 0.0`).
        sag: f64,
        /// Subdivision count (`>= 2`).
        segments: u32,
    },
    /// 3D quadratic Bézier curve from `start` through off-curve `control` to `end`.
    QuadBezier {
        /// Start point.
        start: [f64; 3],
        /// Off-curve control point.
        control: [f64; 3],
        /// End point.
        end: [f64; 3],
        /// Subdivision count (`>= 2`).
        segments: u32,
    },
    /// 3D cubic Bézier curve from `start` to `end` with two control points.
    CubicBezier {
        /// Start point.
        start: [f64; 3],
        /// First control point.
        control1: [f64; 3],
        /// Second control point.
        control2: [f64; 3],
        /// End point.
        end: [f64; 3],
        /// Subdivision count (`>= 2`).
        segments: u32,
    },
    /// 3D circular arc passing exactly through `start`, `mid`, and `end`.
    Arc3Pt {
        /// Start point on the arc.
        start: [f64; 3],
        /// Interior point on the arc (non-collinear with `start` and `end`).
        mid: [f64; 3],
        /// End point on the arc.
        end: [f64; 3],
        /// Subdivision count (`>= 2`).
        segments: u32,
    },
    /// Cylindrical or conical 3D helix around the `+Y` axis from `Y = 0` to `height`.
    Helix {
        /// Starting radius at `Y = 0` (`> 0.0`).
        radius_start: f64,
        /// Ending radius at `Y = height` (`> 0.0`).
        radius_end: f64,
        /// Total axial rise along `+Y` (`> 0.0`).
        height: f64,
        /// Number of revolutions (`!= 0.0`; negative reverses handedness).
        turns: f64,
        /// Subdivision count (`>= 4`).
        segments: u32,
    },
}

impl Spine3D {
    /// Explicit polyline spine.
    pub fn polyline(points: impl IntoIterator<Item = [f64; 3]>) -> Self {
        Self::Polyline {
            points: points.into_iter().collect(),
        }
    }

    /// Physical catenary curve hanging between `start` and `end` with midpoint `sag`.
    pub const fn catenary(start: [f64; 3], end: [f64; 3], sag: f64, segments: u32) -> Self {
        Self::Catenary {
            start,
            end,
            sag,
            segments,
        }
    }

    /// 3D quadratic Bézier spine.
    pub const fn quad_bezier(
        start: [f64; 3],
        control: [f64; 3],
        end: [f64; 3],
        segments: u32,
    ) -> Self {
        Self::QuadBezier {
            start,
            control,
            end,
            segments,
        }
    }

    /// 3D cubic Bézier spine.
    pub const fn cubic_bezier(
        start: [f64; 3],
        control1: [f64; 3],
        control2: [f64; 3],
        end: [f64; 3],
        segments: u32,
    ) -> Self {
        Self::CubicBezier {
            start,
            control1,
            control2,
            end,
            segments,
        }
    }

    /// 3D circular arc passing through three non-collinear points.
    pub const fn arc_3pt(start: [f64; 3], mid: [f64; 3], end: [f64; 3], segments: u32) -> Self {
        Self::Arc3Pt {
            start,
            mid,
            end,
            segments,
        }
    }

    /// Uniform-radius helix around `+Y`.
    pub const fn helix(radius: f64, height: f64, turns: f64, segments: u32) -> Self {
        Self::Helix {
            radius_start: radius,
            radius_end: radius,
            height,
            turns,
            segments,
        }
    }

    /// A polyline through `corners` with every interior corner rounded by a circular arc of
    /// `radius` in `segments` steps, tangent to both legs: a conduit, a bracket, a bail.
    /// Returns [`Spine3D::Polyline`], so it serialises and hashes as any polyline does.
    ///
    /// A corner whose legs run on in one line is left as it is. Where two arcs share a leg
    /// and each takes exactly half of it, they meet in one point.
    ///
    /// ```
    /// use ashlar::Spine3D;
    /// // A bracket: up a wall, then out from it, its elbow rounded at 2 cm.
    /// let bracket = Spine3D::filleted([[0.0, 0.0, 0.0], [0.0, 0.2, 0.0], [0.0, 0.2, 0.15]], 0.02, 6)?;
    /// assert_eq!(bracket.evaluate("bracket")?.len(), 2 + 7);
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// At `spine.filleted`: fewer than two corners, a non-finite point, `radius <= 0`,
    /// `segments == 0`, two corners closer than 1e-9, or an arc that needs more of a leg than
    /// half its length (`spine.filleted[{k}]`, `k` the corner).
    pub fn filleted(
        corners: impl IntoIterator<Item = [f64; 3]>,
        radius: f64,
        segments: u32,
    ) -> Result<Self, ValidationError> {
        const PATH: &str = "spine.filleted";
        let corners: Vec<DVec3> = corners.into_iter().map(DVec3::from_array).collect();
        require(
            corners.len() >= 2,
            PATH,
            "a filleted spine needs at least two corners",
        )?;
        require(
            corners.iter().all(|p| p.is_finite()),
            PATH,
            "a filleted spine's corners must be finite",
        )?;
        require(
            radius.is_finite() && radius > 0.0,
            PATH,
            "a fillet's radius must be finite and positive",
        )?;
        require(segments > 0, PATH, "a fillet needs at least one segment")?;
        require(
            corners
                .windows(2)
                .all(|pair| pair[0].distance(pair[1]) > 1e-9),
            PATH,
            "two corners of a filleted spine coincide",
        )?;
        let mut points: Vec<DVec3> = vec![corners[0]];
        let push = |points: &mut Vec<DVec3>, p: DVec3| {
            if points.last().is_none_or(|last| last.distance(p) > 1e-9) {
                points.push(p);
            }
        };
        for k in 1..corners.len() - 1 {
            let at = corners[k];
            let (back, on) = (corners[k - 1] - at, corners[k + 1] - at);
            let (u, v) = (back.normalize(), on.normalize());
            // The turn between the legs: zero where they run on in one line.
            let turn = PI - u.dot(v).clamp(-1.0, 1.0).acos();
            if turn < 1e-9 {
                push(&mut points, at);
                continue;
            }
            let path = format!("{PATH}[{k}]");
            require(
                turn < PI - 1e-9,
                &path,
                "a filleted spine doubles back on itself at this corner",
            )?;
            // The legs meet at `PI - turn`; the arc touches each `tangent` from the corner.
            let tangent = radius * (turn * 0.5).tan();
            require(
                tangent <= back.length() * 0.5 + 1e-12 && tangent <= on.length() * 0.5 + 1e-12,
                &path,
                &format!(
                    "a fillet of radius {radius} needs {tangent:.6} m of each leg, more than half \
                     of one"
                ),
            )?;
            let centre = at + (u + v).normalize() * (radius / (turn * 0.5).cos());
            let (from, to) = (at + u * tangent - centre, at + v * tangent - centre);
            let sin = turn.sin();
            for step in 0..=segments {
                let t = f64::from(step) / f64::from(segments);
                // Slerp between the two radii: on the circle at every step.
                let p = centre + (from * ((1.0 - t) * turn).sin() + to * (t * turn).sin()) / sin;
                push(&mut points, p);
            }
        }
        push(&mut points, corners[corners.len() - 1]);
        Ok(Self::Polyline {
            points: points.iter().map(DVec3::to_array).collect(),
        })
    }

    /// Return a LOD-scaled copy with curve subdivision counts multiplied by
    /// `segment_scale` (`(0, 1]`).
    pub fn scaled_segments(&self, segment_scale: f64) -> Self {
        if segment_scale >= 1.0 {
            return self.clone();
        }
        let scale = |n: u32, min_n: u32| -> u32 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "bounded positive segment count scaled by <= 1.0"
            )]
            let s = (f64::from(n) * segment_scale.max(0.0)).round() as u32;
            s.max(min_n).min(n)
        };
        match *self {
            Self::Polyline { ref points } => Self::Polyline {
                points: points.clone(),
            },
            Self::Catenary {
                start,
                end,
                sag,
                segments,
            } => Self::Catenary {
                start,
                end,
                sag,
                segments: scale(segments, 3),
            },
            Self::QuadBezier {
                start,
                control,
                end,
                segments,
            } => Self::QuadBezier {
                start,
                control,
                end,
                segments: scale(segments, 3),
            },
            Self::CubicBezier {
                start,
                control1,
                control2,
                end,
                segments,
            } => Self::CubicBezier {
                start,
                control1,
                control2,
                end,
                segments: scale(segments, 3),
            },
            Self::Arc3Pt {
                start,
                mid,
                end,
                segments,
            } => Self::Arc3Pt {
                start,
                mid,
                end,
                segments: scale(segments, 3),
            },
            Self::Helix {
                radius_start,
                radius_end,
                height,
                turns,
                segments,
            } => Self::Helix {
                radius_start,
                radius_end,
                height,
                turns,
                segments: scale(segments, 6),
            },
        }
    }

    /// Validate and sample this 3D spine into ordered `[x, y, z]` stations.
    ///
    /// # Errors
    ///
    /// Returns a [`ValidationError`] naming `path` if coordinates are non-finite,
    /// degenerate, or outside valid segment bounds.
    #[allow(
        clippy::too_many_lines,
        reason = "validates and evaluates every 3D curve variant"
    )]
    pub fn evaluate(&self, path: &str) -> Result<Vec<[f64; 3]>, ValidationError> {
        match self {
            Self::Polyline { points } => {
                require(
                    points.len() >= 2 && points.len() <= 4096,
                    path,
                    "polyline spine requires between 2 and 4096 points",
                )?;
                require(
                    points.iter().flatten().all(|v| v.is_finite()),
                    path,
                    "polyline spine coordinates must be finite",
                )?;
                for pair in points.windows(2) {
                    require(
                        DVec3::from_array(pair[0]).distance(DVec3::from_array(pair[1])) > 1e-9,
                        path,
                        "polyline spine contains a zero-length segment",
                    )?;
                }
                Ok(points.clone())
            }
            Self::Catenary {
                start,
                end,
                sag,
                segments,
            } => evaluate_catenary(*start, *end, *sag, *segments, path),
            Self::QuadBezier {
                start,
                control,
                end,
                segments,
            } => {
                let p0 = check_pt3(*start, path)?;
                let c = check_pt3(*control, path)?;
                let p1 = check_pt3(*end, path)?;
                require(
                    (2..=1024).contains(segments),
                    path,
                    "quad bezier spine requires 2..=1024 segments",
                )?;
                require(
                    p0.distance(p1) > 1e-9 || p0.distance(c) > 1e-9,
                    path,
                    "quad bezier spine is degenerate",
                )?;
                Ok((0..=*segments)
                    .map(|i| {
                        let t = f64::from(i) / f64::from(*segments);
                        let mt = 1.0 - t;
                        (p0 * (mt * mt) + c * (2.0 * mt * t) + p1 * (t * t)).to_array()
                    })
                    .collect())
            }
            Self::CubicBezier {
                start,
                control1,
                control2,
                end,
                segments,
            } => {
                let p0 = check_pt3(*start, path)?;
                let c1 = check_pt3(*control1, path)?;
                let c2 = check_pt3(*control2, path)?;
                let p3 = check_pt3(*end, path)?;
                require(
                    (2..=1024).contains(segments),
                    path,
                    "cubic bezier spine requires 2..=1024 segments",
                )?;
                require(
                    p0.distance(p3) > 1e-9 || p0.distance(c1) > 1e-9,
                    path,
                    "cubic bezier spine is degenerate",
                )?;
                Ok((0..=*segments)
                    .map(|i| {
                        let t = f64::from(i) / f64::from(*segments);
                        let mt = 1.0 - t;
                        (p0 * (mt * mt * mt)
                            + c1 * (3.0 * mt * mt * t)
                            + c2 * (3.0 * mt * t * t)
                            + p3 * (t * t * t))
                            .to_array()
                    })
                    .collect())
            }
            Self::Arc3Pt {
                start,
                mid,
                end,
                segments,
            } => evaluate_arc_3pt(*start, *mid, *end, *segments, path),
            Self::Helix {
                radius_start,
                radius_end,
                height,
                turns,
                segments,
            } => {
                require(
                    radius_start.is_finite()
                        && *radius_start > 0.0
                        && radius_end.is_finite()
                        && *radius_end > 0.0
                        && height.is_finite()
                        && *height > 0.0
                        && turns.is_finite()
                        && turns.abs() > 1e-6,
                    path,
                    "helix requires positive radii, positive height, and non-zero turns",
                )?;
                require(
                    (4..=2048).contains(segments),
                    path,
                    "helix requires between 4 and 2048 segments",
                )?;
                Ok((0..=*segments)
                    .map(|i| {
                        let t = f64::from(i) / f64::from(*segments);
                        let r = *radius_start + (*radius_end - *radius_start) * t;
                        let ang = TAU * *turns * t;
                        [r * ang.cos(), *height * t, r * ang.sin()]
                    })
                    .collect())
            }
        }
    }
}

fn check_pt3(pt: [f64; 3], path: &str) -> Result<DVec3, ValidationError> {
    require(
        pt[0].is_finite() && pt[1].is_finite() && pt[2].is_finite(),
        path,
        "spine coordinates must be finite",
    )?;
    Ok(DVec3::from_array(pt))
}

fn evaluate_catenary(
    start: [f64; 3],
    end: [f64; 3],
    sag: f64,
    segments: u32,
    path: &str,
) -> Result<Vec<[f64; 3]>, ValidationError> {
    let p0 = check_pt3(start, path)?;
    let p1 = check_pt3(end, path)?;
    require(
        sag.is_finite() && sag >= 0.0,
        path,
        "catenary sag must be finite and non-negative",
    )?;
    require(
        (2..=1024).contains(&segments),
        path,
        "catenary requires 2..=1024 segments",
    )?;
    require(
        p0.distance(p1) > 1e-9,
        path,
        "catenary start and end must not coincide",
    )?;

    let horiz = DVec3::new(p1.x - p0.x, 0.0, p1.z - p0.z);
    let span = horiz.length();
    // Purely vertical plumb line or taut zero-sag cable.
    if span <= 1e-6 || sag <= 1e-7 {
        return Ok((0..=segments)
            .map(|i| {
                let t = f64::from(i) / f64::from(segments);
                p0.lerp(p1, t).to_array()
            })
            .collect());
    }

    let dy = p1.y - p0.y;
    let sag_residual = |half_param: f64| -> f64 {
        let sinh_h = half_param.sinh();
        let cosh_h = half_param.cosh();
        let ratio = (dy / span) * (half_param / sinh_h);
        let cosh_umid = (1.0 + ratio * ratio).sqrt();
        (span / (2.0 * half_param)) * cosh_umid * (cosh_h - 1.0) - sag
    };

    // Bracket root `sag_residual(h) = 0` on `(0, +inf)`: strictly increasing.
    let mut lo = 1e-7_f64;
    let mut hi = 1.0_f64;
    while sag_residual(hi) < 0.0 && hi < 500.0 {
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..64 {
        let mid = f64::midpoint(lo, hi);
        if sag_residual(mid) < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let half_param = f64::midpoint(lo, hi);
    let cat_a = span / (2.0 * half_param);
    let sinh_umid = (dy / span) * (half_param / half_param.sinh());
    let u_mid = sinh_umid.asinh();
    let x_m = span * 0.5 - cat_a * u_mid;
    let cat_c = p0.y - cat_a * (-x_m / cat_a).cosh();
    let dir_xz = horiz / span;

    Ok((0..=segments)
        .map(|i| {
            if i == 0 {
                return start;
            }
            if i == segments {
                return end;
            }
            let frac = f64::from(i) / f64::from(segments);
            let along = span * frac;
            let elev = cat_c + cat_a * ((along - x_m) / cat_a).cosh();
            let xz = p0 + dir_xz * along;
            [xz.x, elev, xz.z]
        })
        .collect())
}

fn evaluate_arc_3pt(
    start: [f64; 3],
    mid: [f64; 3],
    end: [f64; 3],
    segments: u32,
    path: &str,
) -> Result<Vec<[f64; 3]>, ValidationError> {
    let a = check_pt3(start, path)?;
    let b = check_pt3(mid, path)?;
    let c = check_pt3(end, path)?;
    require(
        (2..=1024).contains(&segments),
        path,
        "arc_3pt requires 2..=1024 segments",
    )?;
    let ab = b - a;
    let ac = c - a;
    let cross = ab.cross(ac);
    let denom = 2.0 * cross.length_squared();
    require(
        denom > 1e-14,
        path,
        "arc_3pt points must be distinct and non-collinear",
    )?;
    // Exact circumcentre of triangle ABC in 3D:
    let center =
        a + (ac.length_squared() * cross.cross(ab) + ab.length_squared() * ac.cross(cross)) / denom;
    let va = a - center;
    let vb = b - center;
    let vc = c - center;
    let radius = va.length();
    let axis_u = va / radius;
    let plane_n = cross.normalize();
    let axis_v = plane_n.cross(axis_u).normalize();

    let mut ang_b = vb.dot(axis_v).atan2(vb.dot(axis_u));
    let mut ang_c = vc.dot(axis_v).atan2(vc.dot(axis_u));
    if ang_b < 0.0 {
        ang_b += TAU;
    }
    if ang_c < 0.0 {
        ang_c += TAU;
    }
    // Sweep in the direction from A (angle 0) that visits B before C.
    let total_sweep = if ang_b < ang_c { ang_c } else { ang_c - TAU };

    Ok((0..=segments)
        .map(|i| {
            if i == 0 {
                return start;
            }
            if i == segments {
                return end;
            }
            let ang = total_sweep * (f64::from(i) / f64::from(segments));
            (center + axis_u * (radius * ang.cos()) + axis_v * (radius * ang.sin())).to_array()
        })
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn asymmetric_catenary_hits_both_anchors_and_exact_midpoint_sag() {
        let start = [-2.0, 4.0, 1.0];
        let end = [4.0, 2.2, -1.5];
        let sag = 0.85;
        let pts = Spine3D::catenary(start, end, sag, 24)
            .evaluate("catenary")
            .unwrap();
        assert_eq!(pts.len(), 25);
        assert_eq!(pts[0], start);
        assert_eq!(pts[24], end);
        let chord_mid_y = f64::midpoint(start[1], end[1]);
        let actual_sag = chord_mid_y - pts[12][1];
        assert!(
            (actual_sag - sag).abs() < 1e-9,
            "expected sag {sag}, got {actual_sag}"
        );
    }

    #[test]
    fn three_point_arc_passes_through_interior_waypoint_at_constant_radius() {
        let arc = Spine3D::arc_3pt([0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0], 16);
        let pts = arc.evaluate("arc").unwrap();
        assert_eq!(pts.len(), 17);
        let center = DVec3::new(1.0, 0.0, 0.0);
        for p in pts {
            let r = DVec3::from_array(p).distance(center);
            assert!((r - 1.0).abs() < 1e-9, "radius = {r}");
        }
    }
}
