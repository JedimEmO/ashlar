//! Parametric 2D cross-section swept along a 3D polyline spine with mitered
//! joints, parallel-transported frames, optional taper and twist, watertight
//! end caps, and arc-length / profile-perimeter intrinsic UVs.
#![allow(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::cast_precision_loss,
    clippy::needless_range_loop,
    reason = "3D frame transport, profile rings and station indices"
)]

use glam::{DMat3, DQuat, DVec2, DVec3};

use crate::TriangleMesh;
use crate::loft::{RuledSurface, SurfaceFault, cap_of, perimeter_fractions};
use crate::retriangulate::{earcut_polygon_2d, signed_area_2d};

/// Largest stretch a mitre may give the profile. A turn sharper than this
/// (about 133 degrees) is refused: the mitred section would shoot out to a
/// spike, and squashing it back instead would quietly change the shape.
const MAX_MITER_SCALE: f64 = 2.5;
/// The turn at which a mitre reaches `MAX_MITER_SCALE`, for the error message.
pub(crate) const MAX_TURN_DEGREES: u32 = 133;

/// Parallel-transported local frame `(tangent, normal, binormal)` and miter
/// plane normal at one spine station, plus cumulative arc length in metres.
struct Station {
    origin: DVec3,
    normal: DVec3,
    binormal: DVec3,
    miter_normal: DVec3,
    tangent_ref: DVec3,
    arc_length: f64,
}

pub(crate) fn initial_normal(tangent: DVec3) -> DVec3 {
    // Anchor local +Y of the profile toward world +Y whenever the spine is not
    // vertical, so horizontal runs (cornices, skirtings, window sills, rails)
    // keep their profile upright without roll.
    let up = if tangent.y.abs() < 0.99 {
        DVec3::Y
    } else {
        DVec3::Z
    };
    // Profile `+X` is `right = tangent x up` and profile `+Y` is
    // `right x tangent`, which leans towards `up`. Then `right x (+Y)` is
    // `-tangent`: a counter-clockwise profile turns clockwise seen from ahead.
    tangent.cross(up).normalize()
}

fn build_stations(path: &[[f64; 3]], closed: bool) -> Result<(Vec<Station>, f64), String> {
    let min_pts = if closed { 3 } else { 2 };
    if path.len() < min_pts {
        return Err(format!("sweep requires at least {min_pts} path points"));
    }
    let pts: Vec<DVec3> = path.iter().copied().map(DVec3::from_array).collect();
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };

    let mut seg_dirs = Vec::with_capacity(seg_count);
    let mut seg_lens = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let delta = pts[(i + 1) % pts.len()] - pts[i];
        let len = delta.length();
        if !len.is_finite() || len <= 1e-9 {
            return Err("sweep path contains a zero-length segment".into());
        }
        seg_dirs.push(delta / len);
        seg_lens.push(len);
    }

    // Rotation-minimising frames, one per segment: each segment's frame is
    // the previous one turned about `t_prev x t_curr` by the angle between
    // the two segments (discrete parallel transport).
    let mut seg_right = Vec::with_capacity(seg_count);
    let mut seg_up = Vec::with_capacity(seg_count);
    let r0 = initial_normal(seg_dirs[0]);
    let u0 = r0.cross(seg_dirs[0]).normalize();
    seg_right.push(r0);
    seg_up.push(u0);

    for i in 1..seg_count {
        let t_prev = seg_dirs[i - 1];
        let t_curr = seg_dirs[i];
        let mut r = seg_right[i - 1];
        let dot = t_prev.dot(t_curr).clamp(-1.0, 1.0);
        if dot < -0.999_999 {
            return Err("sweep path reverses 180 degrees at a vertex".into());
        }
        if dot < 0.999_999_999 {
            let axis = t_prev.cross(t_curr);
            if let Some(axis) = axis.try_normalize() {
                let rot = DQuat::from_axis_angle(axis, dot.acos());
                r = (rot * r).normalize();
            }
        }
        // Re-orthogonalize against drift.
        r = (r - t_curr * r.dot(t_curr)).normalize();
        let u = r.cross(t_curr).normalize();
        seg_right.push(r);
        seg_up.push(u);
    }

    let total_length: f64 = seg_lens.iter().sum();
    if let Some(corner) = corner_past_mitre_limit(&pts, closed) {
        return Err(format!(
            "sweep path turns more than about {MAX_TURN_DEGREES} degrees at point {corner}, \
             where the mitred profile would stretch more than {MAX_MITER_SCALE} times"
        ));
    }

    // A closed path that is not planar brings the transported frame back
    // rotated about the first tangent (its holonomy). That rotation is spread
    // along the arc length so the last segment's frame meets the first one's
    // instead of turning the whole difference in the final segment.
    if closed {
        let t_last = seg_dirs[seg_count - 1];
        let t_first = seg_dirs[0];
        let mut r_end = seg_right[seg_count - 1];
        let dot = t_last.dot(t_first).clamp(-1.0, 1.0);
        if dot < -0.999_999 {
            return Err("closed sweep reverses 180 degrees at closure".into());
        }
        if dot < 0.999_999_999
            && let Some(axis) = t_last.cross(t_first).try_normalize()
        {
            r_end = (DQuat::from_axis_angle(axis, dot.acos()) * r_end).normalize();
        }
        r_end = (r_end - t_first * r_end.dot(t_first)).normalize();
        let sin_err = r_end.cross(seg_right[0]).dot(t_first);
        let cos_err = r_end.dot(seg_right[0]).clamp(-1.0, 1.0);
        let holonomy = sin_err.atan2(cos_err);
        if holonomy.abs() > 1e-9 {
            let mut acc = 0.0;
            for i in 0..seg_count {
                let angle = holonomy * (acc / total_length);
                let rot = DMat3::from_axis_angle(seg_dirs[i], angle);
                seg_right[i] = (rot * seg_right[i]).normalize();
                seg_up[i] = (rot * seg_up[i]).normalize();
                acc += seg_lens[i];
            }
        }
    }

    let station_count = if closed { pts.len() + 1 } else { pts.len() };
    let mut stations = Vec::with_capacity(station_count);
    let mut arc = 0.0;

    for i in 0..station_count {
        let pt_idx = i % pts.len();
        let (t_ref, r_ref, u_ref, miter_n) = if !closed && i == 0 {
            (seg_dirs[0], seg_right[0], seg_up[0], seg_dirs[0])
        } else if !closed && i == pts.len() - 1 {
            let last = seg_count - 1;
            (
                seg_dirs[last],
                seg_right[last],
                seg_up[last],
                seg_dirs[last],
            )
        } else {
            let prev_seg = if i == 0 {
                seg_count - 1
            } else {
                (i - 1) % seg_count
            };
            let next_seg = i % seg_count;
            let bisector = (seg_dirs[prev_seg] + seg_dirs[next_seg])
                .try_normalize()
                .unwrap_or(seg_dirs[next_seg]);
            (
                seg_dirs[next_seg],
                seg_right[next_seg],
                seg_up[next_seg],
                bisector,
            )
        };
        stations.push(Station {
            origin: pts[pt_idx],
            normal: r_ref,
            binormal: u_ref,
            miter_normal: miter_n,
            tangent_ref: t_ref,
            arc_length: arc,
        });
        if i < seg_count {
            arc += seg_lens[i];
        }
    }

    Ok((stations, total_length))
}

/// Place one 2D profile vertex `[px, py]` onto `station`'s miter plane with
/// scale and twist applied.
fn place_section_point(station: &Station, point_2d: DVec2, scale: f64, twist_rad: f64) -> DVec3 {
    let (sin_t, cos_t) = twist_rad.sin_cos();
    let rotated = DVec2::new(
        point_2d.x * cos_t - point_2d.y * sin_t,
        point_2d.x * sin_t + point_2d.y * cos_t,
    ) * scale;
    let offset = station.normal * rotated.x + station.binormal * rotated.y;
    // Slide along `tangent_ref` onto the miter plane through `station.origin`:
    // `(offset + lambda * tangent_ref) . miter_normal == 0`. `build_stations`
    // refuses turns sharp enough for this to stretch past `MAX_MITER_SCALE`.
    let denom = station.tangent_ref.dot(station.miter_normal);
    let lambda = -offset.dot(station.miter_normal) / denom;
    station.origin + offset + station.tangent_ref * lambda
}

fn normalized_ccw_profile(profile: &[[f64; 2]]) -> Result<Vec<DVec2>, String> {
    if profile.len() < 3 {
        return Err("sweep profile requires at least 3 vertices".into());
    }
    let mut ring: Vec<DVec2> = profile.iter().copied().map(DVec2::from_array).collect();
    let area = signed_area_2d(&ring);
    if !area.is_finite() || area.abs() <= 1e-12 {
        return Err("sweep profile has zero area".into());
    }
    if area < 0.0 {
        ring.reverse();
    }
    Ok(ring)
}

/// Whether `twist_degrees` is a whole number of turns, the only twist a
/// closed sweep can carry: its last ring meets its first untwisted.
pub(crate) fn is_whole_turns(twist_degrees: f64) -> bool {
    let turns = twist_degrees / 360.0;
    (turns - turns.round()).abs() < 1e-9
}

/// Build the surface of a sweep: one profile ring per path point, placed on
/// that point's mitre plane with the taper and twist reached there.
///
/// # Errors
///
/// Returns an error description if the profile or path is degenerate, the
/// path turns too sharply to mitre, a closed sweep asks for a taper or a
/// twist it cannot close, or the surface folds or tangles.
pub(crate) fn sweep_surface(
    profile: &[[f64; 2]],
    path: &[[f64; 3]],
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
) -> Result<RuledSurface, String> {
    let surface = ruled_sweep(profile, path, closed, scale_end, twist_degrees)?;
    // The tangle check runs on every sweep, twisted or not: a closed path
    // that is not planar spreads its holonomy as a roll along the sweep, and
    // that roll tangles a flat profile just as an authored twist does.
    match surface.find_fault() {
        None => Ok(surface),
        Some(SurfaceFault::Fold { segment }) => Err(format!(
            "sweep folds through itself between path points {segment} and {}: \
             the profile reaches further from the path than the bend there allows",
            (segment + 1) % path.len()
        )),
        Some(SurfaceFault::Tangle { segment }) => Err(format!(
            "sweep tangles between path points {segment} and {}: \
             it twists too far between them; add path points",
            (segment + 1) % path.len()
        )),
    }
}

/// The rings, planes and caps of a sweep, not yet checked for folds.
fn ruled_sweep(
    profile: &[[f64; 2]],
    path: &[[f64; 3]],
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
) -> Result<RuledSurface, String> {
    if closed && (scale_end - 1.0).abs() > 1e-12 {
        return Err("a closed sweep cannot taper: its last ring meets its first".into());
    }
    if closed && !is_whole_turns(twist_degrees) {
        return Err(
            "a closed sweep can only twist by whole turns: its last ring meets its first".into(),
        );
    }
    let ring_2d = normalized_ccw_profile(profile)?;
    let (stations, total_len) = build_stations(path, closed)?;
    let perimeter = perimeter_fractions(&ring_2d).map_err(|e| format!("sweep {e}"))?;
    let rings = section_rings(
        &ring_2d,
        &stations,
        total_len,
        closed,
        scale_end,
        twist_degrees,
    );
    let planes = stations
        .iter()
        .map(|st| (st.origin, st.miter_normal))
        .collect();
    let arcs = stations.iter().map(|st| st.arc_length).collect();
    let caps = if closed {
        None
    } else {
        let start = cap_of(&ring_2d, 1.0, 0.0);
        let end = cap_of(&ring_2d, scale_end, total_len);
        let (Some(start), Some(end)) = (start, end) else {
            return Err("sweep profile could not be triangulated for end caps".into());
        };
        Some([start, end])
    };

    RuledSurface::new(rings, planes, arcs, perimeter, closed, true, caps)
}

/// One ring of placed profile points per distinct station: every vertex the
/// sweep's surface has, sides and caps alike.
fn section_rings(
    ring_2d: &[DVec2],
    stations: &[Station],
    total_len: f64,
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
) -> Vec<Vec<DVec3>> {
    let twist_total_rad = twist_degrees.to_radians();
    let unique_station_count = if closed {
        stations.len() - 1
    } else {
        stations.len()
    };
    stations
        .iter()
        .take(unique_station_count)
        .map(|station| {
            let frac = station.arc_length / total_len;
            let scale = 1.0 + (scale_end - 1.0) * frac;
            let twist = twist_total_rad * frac;
            ring_2d
                .iter()
                .map(|&pt| place_section_point(station, pt, scale, twist))
                .collect()
        })
        .collect()
}

/// Every vertex a sweep's surface is made of, mitred corners included: the
/// box around them is the box around the solid, because each side face is a
/// quad between two rings and each cap lies in its ring.
///
/// # Errors
///
/// Returns an error description if the profile or path is degenerate or the
/// path turns too sharply to mitre.
pub(crate) fn sweep_vertices(
    profile: &[[f64; 2]],
    path: &[[f64; 3]],
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
) -> Result<Vec<DVec3>, String> {
    let ring_2d = normalized_ccw_profile(profile)?;
    let (stations, total_len) = build_stations(path, closed)?;
    Ok(section_rings(
        &ring_2d,
        &stations,
        total_len,
        closed,
        scale_end,
        twist_degrees,
    )
    .into_iter()
    .flatten()
    .collect())
}

/// The cutter a cap bevel sweeps round one closed outline ring, in the form
/// the solid kernel should build it from.
#[derive(Clone, Debug)]
pub enum CapBevelCutter {
    /// The swept surface, a sound closed solid as it stands.
    Surface(TriangleMesh),
    /// Convex pieces, six points each, whose union is the swept solid. Used
    /// when the surface folds through itself.
    Pieces(Vec<[[f64; 3]; 6]>),
}

/// Build the cutter a cap bevel sweeps round one closed outline ring.
///
/// A bevel whose inset reaches past the radius of a rounded corner folds its
/// cutter through itself on the inside of that corner. An authored sweep that
/// does so is refused, because its surface is not a solid, but the cutter's
/// solid is still well defined. The outline lies in one plane, so the sweep
/// carries no roll, every side quad is planar, and the piece over one
/// triangle of the profile between two neighbouring rings is the convex hull
/// of those six points. The kernel unions the hulls, overlaps and all, which
/// a single surface folding through itself cannot give it, so a folding
/// cutter is handed over as pieces. A sound one stays one surface, which is
/// the same solid in fewer triangles.
///
/// # Errors
///
/// Returns an error description if the profile or outline is degenerate or
/// the outline turns too sharply to mitre, which validation refuses first.
pub fn cap_bevel_cutter(
    profile: &[[f64; 2]],
    outline: &[[f64; 3]],
    sharp_angle: f64,
) -> Result<CapBevelCutter, String> {
    let surface = ruled_sweep(profile, outline, true, 1.0, 0.0)?;
    if surface.find_fault().is_none() {
        return surface.tessellate(sharp_angle).map(CapBevelCutter::Surface);
    }
    let ring_2d = normalized_ccw_profile(profile)?;
    let (_, triangles) = earcut_polygon_2d(&ring_2d, &[])
        .ok_or_else(|| "cap bevel profile could not be triangulated".to_string())?;
    Ok(CapBevelCutter::Pieces(surface.convex_pieces(&triangles)))
}

/// The first point of `points` where the path turns too sharply to mitre,
/// that is where the mitred section would stretch more than
/// `MAX_MITER_SCALE` times. A closed path also turns at its first point.
pub(crate) fn corner_past_mitre_limit(points: &[DVec3], closed: bool) -> Option<usize> {
    let n = points.len();
    let corners = if closed { 0..n } else { 1..n.saturating_sub(1) };
    corners.into_iter().find(|&i| {
        let prev = (points[i] - points[(i + n - 1) % n]).try_normalize();
        let next = (points[(i + 1) % n] - points[i]).try_normalize();
        let (Some(prev), Some(next)) = (prev, next) else {
            return false;
        };
        let bisector = (prev + next).try_normalize().unwrap_or(next);
        next.dot(bisector) * MAX_MITER_SCALE < 1.0
    })
}

/// Tessellate a parametric sweep directly into a watertight [`TriangleMesh`]
/// with smooth/creased corner normals (`sharp_angle` degrees) and
/// intrinsic UVs: arc length in metres along U and the normalised profile
/// perimeter along V on the sides; metres across the section along U and its
/// normalised height along V on the end caps.
///
/// # Errors
///
/// Returns an error description if the profile or path is degenerate, the
/// path turns too sharply, or the sweep folds or tangles.
pub fn tessellate_sweep(
    profile: &[[f64; 2]],
    path: &[[f64; 3]],
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
    sharp_angle: f64,
) -> Result<TriangleMesh, String> {
    sweep_surface(profile, path, closed, scale_end, twist_degrees)?.tessellate(sharp_angle)
}

#[cfg(test)]
#[allow(clippy::float_cmp, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn assert_watertight(mesh: &TriangleMesh) {
        let mut copy = mesh.clone();
        copy.unweld();
        let mut edges = std::collections::BTreeMap::new();
        let key = |p: DVec3| p.to_array().map(|v| if v == 0.0 { 0 } else { v.to_bits() });
        for tri in copy.positions.as_chunks::<3>().0 {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let ka = key(tri[a]);
                let kb = key(tri[b]);
                let entry = edges.entry((ka.min(kb), ka.max(kb))).or_insert((0, 0));
                entry.0 += 1;
                entry.1 += if ka < kb { 1 } else { -1 };
            }
        }
        assert!(
            edges.values().all(|&e| e == (2, 0)),
            "sweep must be 100% watertight and outward wound"
        );
    }

    /// `Geometry::sweep_section` lays its outline into the frame a straight
    /// spine's profile is swept in. Were that frame to turn, a member's
    /// section would turn with it and leave the box it was drawn in.
    #[test]
    fn a_swept_section_fills_the_box_it_was_drawn_in() {
        let centre = DVec3::new(1.0, 2.0, 3.0);
        for (a, b, run) in [
            (DVec3::X, DVec3::Z, DVec3::Y * 2.0),
            (DVec3::Z, DVec3::Y, DVec3::X * 3.0),
            (DVec3::X, DVec3::Y, DVec3::NEG_Z * 1.5),
            (DVec3::Y, DVec3::X, DVec3::Z * 0.5),
        ] {
            let [ha, hb] = [0.1, 0.05];
            let section = [[-ha, -hb], [ha, -hb], [ha, hb], [-ha, hb]]
                .map(|[s, t]| (centre + a * s + b * t).to_array());
            let solid = crate::Geometry::sweep_section(section, run.to_array());
            solid.check().unwrap();
            let [lo, hi] = solid.bounds().unwrap();
            let half = a.abs() * ha + b.abs() * hb;
            let want = [
                centre.min(centre + run) - half,
                centre.max(centre + run) + half,
            ];
            assert!(
                lo.abs_diff_eq(want[0], 1e-9) && hi.abs_diff_eq(want[1], 1e-9),
                "a section across {a} and {b} swept along {run} fills {lo} to {hi}, not {want:?}"
            );
        }
    }

    #[test]
    fn mitered_frame_sweep_is_watertight_and_carries_arc_length_uvs() {
        let profile = [[0.0, 0.0], [0.1, 0.0], [0.1, 0.05], [0.0, 0.05]];
        let path = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 3.0, 0.0],
            [0.0, 3.0, 0.0],
        ];
        let closed_mesh =
            tessellate_sweep(&profile, &path, true, 1.0, 0.0, 45.0).expect("closed sweep");
        assert_watertight(&closed_mesh);
        // Max U equals perimeter of rectangle path (2 + 3 + 2 + 3 = 10 m).
        let max_u = closed_mesh
            .uvs
            .iter()
            .map(|uv| uv[0])
            .fold(0.0_f64, f64::max);
        assert!((max_u - 10.0).abs() < 1e-9, "max_u = {max_u}");
    }

    #[test]
    fn a_non_planar_closed_sweep_spreads_its_holonomy_evenly() {
        // A closed path that is not planar: the transported frame comes back
        // rotated, and the correction must spread that rotation evenly.
        let path = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.5, 1.0],
            [1.0, 0.0, 2.0],
            [0.0, 0.0, 2.0],
        ];
        let (stations, total) = build_stations(&path, true).unwrap();
        let seg_count = path.len();
        // The roll each segment adds on top of plain transport.
        let mut rolls = Vec::new();
        for s in 0..seg_count {
            let here = &stations[s];
            let next = &stations[s + 1];
            let t0 = here.tangent_ref;
            let t1 = next.tangent_ref;
            let mut transported = here.normal;
            if let Some(axis) = t0.cross(t1).try_normalize() {
                transported =
                    DQuat::from_axis_angle(axis, t0.dot(t1).clamp(-1.0, 1.0).acos()) * transported;
            }
            let sin = transported.cross(next.normal).dot(t1);
            let cos = transported.dot(next.normal);
            rolls.push(sin.atan2(cos));
        }
        let holonomy: f64 = rolls.iter().sum();
        assert!(holonomy.abs() > 0.1, "the test path must have holonomy");
        let even = holonomy / total;
        for (s, roll) in rolls.iter().enumerate() {
            let length = stations[s + 1].arc_length - stations[s].arc_length;
            assert!(
                (roll - even * length).abs() < 1e-9,
                "segment {s} rolls {roll}, expected {}",
                even * length
            );
        }
        let mesh = tessellate_sweep(
            &[[-0.05, -0.05], [0.05, -0.05], [0.05, 0.05], [-0.05, 0.05]],
            &path,
            true,
            1.0,
            0.0,
            45.0,
        )
        .unwrap();
        assert_watertight(&mesh);
    }

    /// Whether segment `p`-`q` passes through the interior of triangle `tri`.
    fn segment_hits_triangle(p: DVec3, q: DVec3, tri: [DVec3; 3]) -> bool {
        let [a, b, c] = tri;
        let dir = q - p;
        let (e1, e2) = (b - a, c - a);
        let h = dir.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-14 {
            return false;
        }
        let rel = p - a;
        let u = rel.dot(h) / det;
        let qv = rel.cross(e1);
        let v = dir.dot(qv) / det;
        let t = e2.dot(qv) / det;
        let inside = 1e-9;
        u > inside && v > inside && u + v < 1.0 - inside && t > inside && t < 1.0 - inside
    }

    /// Whether two triangles of `mesh` that share no corner cross each other.
    fn crosses_itself(mesh: &TriangleMesh) -> bool {
        let tris: Vec<[DVec3; 3]> = mesh
            .corners()
            .map(|t| t.map(|i| mesh.positions[i]))
            .collect();
        let shares = |a: &[DVec3; 3], b: &[DVec3; 3]| {
            a.iter().any(|p| b.iter().any(|q| p.distance(*q) < 1e-12))
        };
        tris.iter().enumerate().any(|(i, a)| {
            tris[i + 1..].iter().any(|b| {
                !shares(a, b)
                    && (0..3).any(|k| {
                        segment_hits_triangle(a[k], a[(k + 1) % 3], *b)
                            || segment_hits_triangle(b[k], b[(k + 1) % 3], *a)
                    })
            })
        })
    }

    #[test]
    fn a_closed_sweep_whose_holonomy_roll_tangles_a_ribbon_is_refused() {
        // With no authored twist, the holonomy of this non-planar loop still
        // rolls the profile along it, and a flat ribbon rolled that far
        // between two points passes through itself.
        let path = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.5, 1.0],
            [1.0, 0.0, 2.0],
            [0.0, 0.0, 2.0],
        ];
        let ribbon = [[-0.3, -0.02], [0.3, -0.02], [0.3, 0.02], [-0.3, 0.02]];
        let unchecked = ruled_sweep(&ribbon, &path, true, 1.0, 0.0).unwrap();
        assert!(
            crosses_itself(&unchecked.tessellate(45.0).unwrap()),
            "the test ribbon must really pass through itself"
        );
        let err = tessellate_sweep(&ribbon, &path, true, 1.0, 0.0, 45.0).unwrap_err();
        assert!(err.contains("tangles"), "{err}");

        // A profile thick enough to take the roll is sound and accepted.
        let bar = [[-0.3, -0.05], [0.3, -0.05], [0.3, 0.05], [-0.3, 0.05]];
        let mesh = tessellate_sweep(&bar, &path, true, 1.0, 0.0, 45.0).unwrap();
        assert!(!crosses_itself(&mesh));
        assert_watertight(&mesh);
    }

    #[test]
    fn a_sweep_round_a_bend_tighter_than_its_profile_is_refused() {
        // A circle of radius 0.2 round a corner sampled every 15 degrees on a
        // centre-line radius of 0.15: the inside of the bend folds.
        let circle: Vec<[f64; 2]> = (0..12)
            .map(|k| {
                let a = std::f64::consts::TAU * f64::from(k) / 12.0;
                [0.2 * a.cos(), 0.2 * a.sin()]
            })
            .collect();
        let bend: Vec<[f64; 3]> = (0..=6)
            .map(|k| {
                let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / 6.0;
                [0.15 * a.cos(), 0.0, 0.15 * a.sin()]
            })
            .collect();
        let err = tessellate_sweep(&circle, &bend, false, 1.0, 0.0, 45.0).unwrap_err();
        assert!(err.contains("folds through itself"), "{err}");

        // The same profile round a bend of radius 0.4 is sound.
        let wide: Vec<[f64; 3]> = bend.iter().map(|p| p.map(|v| v / 0.15 * 0.4)).collect();
        assert_watertight(&tessellate_sweep(&circle, &wide, false, 1.0, 0.0, 45.0).unwrap());
    }

    #[test]
    fn a_hairpin_turn_is_refused_instead_of_squashing_the_profile() {
        let profile = [[-0.05, -0.05], [0.05, -0.05], [0.05, 0.05], [-0.05, 0.05]];
        let path = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 0.3]];
        let err = tessellate_sweep(&profile, &path, false, 1.0, 0.0, 45.0).unwrap_err();
        assert!(err.contains("turns more than"), "{err}");
    }

    #[test]
    fn a_closed_sweep_refuses_a_twist_it_cannot_close_and_any_taper() {
        let profile = [[-0.05, -0.05], [0.05, -0.05], [0.05, 0.05], [-0.05, 0.05]];
        let path = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 1.0],
            [2.0, 0.0, 2.0],
            [1.0, 0.0, 2.0],
            [0.0, 0.0, 2.0],
            [0.0, 0.0, 1.0],
        ];
        assert!(tessellate_sweep(&profile, &path, true, 1.0, 45.0, 45.0).is_err());
        assert!(tessellate_sweep(&profile, &path, true, 0.5, 0.0, 45.0).is_err());
        // A whole turn closes, given enough path points that no segment
        // twists the square by a quarter turn, where its diagonals meet.
        let full_turn = tessellate_sweep(&profile, &path, true, 1.0, 360.0, 45.0).unwrap();
        assert_watertight(&full_turn);
    }

    #[test]
    fn a_twist_of_half_a_turn_in_one_segment_is_refused_as_tangled() {
        let profile = [[-0.3, -0.1], [0.3, -0.1], [0.3, 0.1], [-0.3, 0.1]];
        let path = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let err = tessellate_sweep(&profile, &path, false, 1.0, 180.0, 45.0).unwrap_err();
        assert!(err.contains("tangles"), "{err}");
        let gentle = [
            [0.0, 0.0, 0.0],
            [0.0, 0.5, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.5, 0.0],
        ];
        assert_watertight(&tessellate_sweep(&profile, &gentle, false, 1.0, 60.0, 45.0).unwrap());
    }
}
