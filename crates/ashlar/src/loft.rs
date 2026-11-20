//! Multi-station 3D lofting (`LoftStation`) across varying 2D cross-sections,
//! orientations, and vertex counts, the ruled surface that sweeps and lofts
//! share, and the intrinsic UV fields that carry their UVs through CSG
//! boolean operations.
#![allow(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "3D station frames, perimeter resampling and topological mesh assembly"
)]

use std::f64::consts::{FRAC_PI_2, TAU};
use std::ops::Range;

use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::profile::{Profile2D, ring_is_simple};
use crate::retriangulate::{earcut_polygon_2d, signed_area_2d};
use crate::{FaceSource, Pose, TriangleMesh, ValidationError, require};

/// Upper bound on the ring size a loft reaches when its stations have
/// different vertex counts and every station takes the corners of all the
/// others.
const MAX_MERGED_RING: usize = 1024;

/// One cross-section station of a [`Shape::Loft`](crate::Shape::Loft).
///
/// In `pose`'s local frame:
/// - `pose.translation` is the station origin,
/// - `pose.rotation * +X` and `pose.rotation * +Y` span the 2D `profile` plane,
/// - `pose.rotation * +Z` points forward toward the next station.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[must_use]
pub struct LoftStation {
    /// 3D rigid frame placing this cross-section.
    pub pose: Pose,
    /// Semantic 2D cross-section at this station (without interior holes).
    pub profile: Profile2D,
}

impl LoftStation {
    /// Station with an explicit 3D `pose` and `profile`.
    pub const fn new(pose: Pose, profile: Profile2D) -> Self {
        Self { pose, profile }
    }

    /// Horizontal station at elevation `Y = y` marching upward along `+Y`
    /// (`profile` `[x, y]` maps to local `[+X, -Z]`).
    pub fn at_y(y: f64, profile: Profile2D) -> Self {
        Self {
            pose: Pose::at([0.0, y, 0.0]).rotated(DQuat::from_rotation_x(-FRAC_PI_2)),
            profile,
        }
    }

    /// Vertical station at `Z = z` marching forward along `+Z` (ideal for boat
    /// hulls, vaulted ribs, horizontal beams, and weapon blades along `+Z`).
    pub fn at_z(z: f64, profile: Profile2D) -> Self {
        Self {
            pose: Pose::at([0.0, 0.0, z]),
            profile,
        }
    }

    /// Build a right-handed station at `origin` whose forward normal points
    /// along `forward` and whose profile `+Y` aligns as closely as possible
    /// with `up_hint`.
    pub fn frame(
        origin: [f64; 3],
        forward: [f64; 3],
        up_hint: [f64; 3],
        profile: Profile2D,
    ) -> Self {
        let fwd = DVec3::from_array(forward)
            .try_normalize()
            .unwrap_or(DVec3::Z);
        let hint = DVec3::from_array(up_hint)
            .try_normalize()
            .unwrap_or(DVec3::Y);
        let fallback = if fwd.y.abs() < 0.99 {
            DVec3::Y
        } else {
            DVec3::X
        };
        let up_ortho = (hint - fwd * hint.dot(fwd))
            .try_normalize()
            .unwrap_or_else(|| (fallback - fwd * fallback.dot(fwd)).normalize());
        // The columns `(right, up, forward)` must form a right-handed frame,
        // which `right = up x forward` gives.
        let right = up_ortho.cross(fwd).normalize();
        let rot = DQuat::from_mat3(&glam::DMat3::from_cols(right, up_ortho, fwd)).normalize();
        Self {
            pose: Pose::at(origin).rotated(rot),
            profile,
        }
    }

    /// Return a LOD-scaled copy with profile curve subdivisions scaled by `segment_scale`.
    pub fn scaled_segments(&self, segment_scale: f64) -> Self {
        Self {
            pose: self.pose,
            profile: self.profile.scaled_segments(segment_scale),
        }
    }
}

/// Validate a sequence of loft stations before meshing.
///
/// Besides the per-station checks this builds the loft's surface, because the
/// faults that matter (a station ring crossing its neighbour's plane, or the
/// section between two stations tangling) are only visible once the rings
/// stand in 3D.
pub(crate) fn validate_loft(
    stations: &[LoftStation],
    closed: bool,
    path: &str,
) -> Result<(), ValidationError> {
    let min_stations = if closed { 3 } else { 2 };
    require(
        stations.len() >= min_stations && stations.len() <= 512,
        path,
        "loft requires between 2 (3 if closed) and 512 stations",
    )?;
    let mut evaluated = Vec::with_capacity(stations.len());
    for (i, st) in stations.iter().enumerate() {
        let st_path = format!("{path}.stations[{i}]");
        st.pose.validate(&format!("{st_path}.pose"))?;
        require(
            st.profile.holes.is_empty() && st.profile.shell_thickness.is_none(),
            &format!("{st_path}.profile"),
            "loft station profiles must be single outer contours without holes",
        )?;
        let eval = st.profile.evaluate(&format!("{st_path}.profile"))?;
        evaluated.push(eval.outer);
    }

    let seg_count = if closed {
        stations.len()
    } else {
        stations.len() - 1
    };
    for i in 0..seg_count {
        let a = &stations[i];
        let b = &stations[(i + 1) % stations.len()];
        let delta = b.pose.translation - a.pose.translation;
        let dist = delta.length();
        require(
            dist > 1e-7,
            path,
            "consecutive loft stations must have distinct origins",
        )?;
        let fwd_a = a.pose.rotation * DVec3::Z;
        let fwd_b = b.pose.rotation * DVec3::Z;
        require(
            delta.dot(fwd_a) > 1e-7 && delta.dot(fwd_b) > 1e-7,
            path,
            "loft station forward (+Z) normals must advance along the station-to-station vector",
        )?;
    }
    loft_surface_from_rings(stations, &evaluated, closed).map_err(|fault| match fault {
        LoftFault::Rings(reason) => ValidationError {
            path: path.into(),
            reason,
        },
        LoftFault::Segment(segment, reason) => ValidationError {
            path: format!("{path}.stations[{}]", (segment + 1) % stations.len()),
            reason,
        },
    })?;
    Ok(())
}

/// Why a loft's surface could not be built: a problem with the rings as a
/// set, or one with the segment that ends at a station.
enum LoftFault {
    Rings(String),
    Segment(usize, String),
}

impl LoftFault {
    fn into_reason(self) -> String {
        match self {
            Self::Rings(reason) => reason,
            Self::Segment(segment, reason) => {
                format!("between stations {segment} and {}: {reason}", segment + 1)
            }
        }
    }
}

/// Align or resample station 2D CCW rings so every station has an identical
/// vertex count `M` with phase-matched starting vertex `0`.
fn harmonize_station_rings(raw_rings: &[Vec<[f64; 2]>]) -> Result<Vec<Vec<DVec2>>, String> {
    let mut ccw_rings: Vec<Vec<DVec2>> = Vec::with_capacity(raw_rings.len());
    for raw in raw_rings {
        if raw.len() < 3 {
            return Err("loft station profile has fewer than 3 vertices".into());
        }
        let mut pts: Vec<DVec2> = raw.iter().copied().map(DVec2::from_array).collect();
        let area = signed_area_2d(&pts);
        if !area.is_finite() || area.abs() <= 1e-12 {
            return Err("loft station profile has zero area".into());
        }
        if area < 0.0 {
            pts.reverse();
        }
        ccw_rings.push(pts);
    }

    let first_len = ccw_rings[0].len();
    let same_count = ccw_rings.iter().all(|r| r.len() == first_len);
    if same_count {
        // Preserve exact authored vertices; cyclically align each ring's index 0
        // only when needed to avoid accidental 180-degree twist, using station
        // predecessor minimizing squared chord sum.
        let mut aligned = Vec::with_capacity(ccw_rings.len());
        aligned.push(ccw_rings[0].clone());
        for ring in &ccw_rings[1..] {
            let prev = aligned.last().expect("previous ring");
            let prev_c = centroid_2d(prev);
            let curr_c = centroid_2d(ring);
            let prev_r = mean_radius_2d(prev, prev_c).max(1e-9);
            let curr_r = mean_radius_2d(ring, curr_c).max(1e-9);
            let mut best_shift = 0;
            let mut best_cost = f64::INFINITY;
            for shift in 0..first_len {
                let cost: f64 = (0..first_len)
                    .map(|j| {
                        let pa = (prev[j] - prev_c) / prev_r;
                        let pb = (ring[(j + shift) % first_len] - curr_c) / curr_r;
                        pa.distance_squared(pb)
                    })
                    .sum();
                if cost < best_cost - 1e-12 {
                    best_cost = cost;
                    best_shift = shift;
                }
            }
            let mut rotated = Vec::with_capacity(first_len);
            for j in 0..first_len {
                rotated.push(ring[(j + best_shift) % first_len]);
            }
            aligned.push(rotated);
        }
        return Ok(aligned);
    }

    // Different vertex counts: every ring takes the corners of every other
    // ring, by perimeter fraction from a common anchor. Each ring then keeps
    // its own vertices exactly, so a square plinth stays square instead of
    // becoming a polygon with its corners cut off.
    let walks: Vec<(Vec<DVec2>, Vec<f64>)> = ccw_rings.iter().map(|r| anchored_walk(r)).collect();
    let mut params: Vec<f64> = walks
        .iter()
        .flat_map(|(_, fractions)| fractions[..fractions.len() - 1].iter().copied())
        .collect();
    params.sort_by(f64::total_cmp);
    params.dedup_by(|later, earlier| *later - *earlier < 1e-6);
    if params.len() > MAX_MERGED_RING {
        return Err(format!(
            "loft stations with different vertex counts combine into {} ring vertices, more than {MAX_MERGED_RING}",
            params.len()
        ));
    }
    Ok(walks
        .iter()
        .map(|(walk, fractions)| sample_walk(walk, fractions, &params))
        .collect())
}

#[expect(clippy::cast_precision_loss, reason = "bounded polygon vertex count")]
fn centroid_2d(ring: &[DVec2]) -> DVec2 {
    let sum: DVec2 = ring.iter().copied().sum();
    sum / (ring.len().max(1) as f64)
}

#[expect(clippy::cast_precision_loss, reason = "bounded polygon vertex count")]
fn mean_radius_2d(ring: &[DVec2], center: DVec2) -> f64 {
    ring.iter().map(|p| p.distance(center)).sum::<f64>() / (ring.len().max(1) as f64)
}

/// Walk a CCW ring once round from a phase anchor, answering the closed walk
/// (first point repeated at the end) and the perimeter fraction at each of
/// its points.
///
/// The anchor is where a ray from the vertex centroid along `+X` leaves the
/// ring. A concave ring can cross that ray more than once, and the outermost
/// crossing is the one taken, because it does not depend on where the ring's
/// vertex list happens to start.
fn anchored_walk(ring: &[DVec2]) -> (Vec<DVec2>, Vec<f64>) {
    let n = ring.len();
    let center = centroid_2d(ring);
    let mut anchor: Option<(usize, f64, f64)> = None;
    for i in 0..n {
        let a = ring[i] - center;
        let b = ring[(i + 1) % n] - center;
        if (a.y <= 0.0 && b.y > 0.0) || (b.y <= 0.0 && a.y > 0.0) {
            let t = -a.y / (b.y - a.y);
            let x = a.x + (b.x - a.x) * t;
            if x > 0.0 && anchor.is_none_or(|(_, _, best)| x > best) {
                anchor = Some((i, t.clamp(0.0, 1.0), x));
            }
        }
    }
    let (mut start_edge, mut start_frac) = anchor.map_or_else(
        || {
            // No crossing at all only happens for a ring that does not wrap
            // its own centroid; start at the vertex nearest the +X direction.
            let mut best = (0, f64::INFINITY);
            for (i, p) in ring.iter().enumerate() {
                let d = *p - center;
                let ang = d.y.atan2(d.x).abs();
                if ang < best.1 {
                    best = (i, ang);
                }
            }
            (best.0, 0.0)
        },
        |(edge, frac, _)| (edge, frac),
    );
    if start_frac >= 1.0 - 1e-9 {
        start_edge = (start_edge + 1) % n;
        start_frac = 0.0;
    }

    let p_start = ring[start_edge].lerp(ring[(start_edge + 1) % n], start_frac);
    let mut walk = Vec::with_capacity(n + 2);
    walk.push(p_start);
    for step in 1..=n {
        if step == n && start_frac <= 1e-9 {
            break;
        }
        walk.push(ring[(start_edge + step) % n]);
    }
    walk.push(p_start);

    let mut fractions = Vec::with_capacity(walk.len());
    fractions.push(0.0);
    let mut total = 0.0;
    for pair in walk.windows(2) {
        total += pair[0].distance(pair[1]);
        fractions.push(total);
    }
    let inv = 1.0 / total.max(1e-12);
    for f in &mut fractions {
        *f *= inv;
    }
    (walk, fractions)
}

/// Sample a closed walk at each perimeter fraction in `params` (ascending,
/// in `[0, 1)`).
fn sample_walk(walk: &[DVec2], fractions: &[f64], params: &[f64]) -> Vec<DVec2> {
    let mut sampled = Vec::with_capacity(params.len());
    let mut seg = 0_usize;
    for &target in params {
        while seg + 2 < fractions.len() && fractions[seg + 1] <= target {
            seg += 1;
        }
        let denom = (fractions[seg + 1] - fractions[seg]).max(1e-15);
        let frac = ((target - fractions[seg]) / denom).clamp(0.0, 1.0);
        sampled.push(walk[seg].lerp(walk[seg + 1], frac));
    }
    sampled
}

/// The shared surface of one loft, built from its stations' evaluated rings.
fn loft_surface_from_rings(
    stations: &[LoftStation],
    raw_rings: &[Vec<[f64; 2]>],
    closed: bool,
) -> Result<RuledSurface, LoftFault> {
    let min_stations = if closed { 3 } else { 2 };
    if stations.len() < min_stations || raw_rings.len() != stations.len() {
        return Err(LoftFault::Rings(format!(
            "loft requires at least {min_stations} stations"
        )));
    }
    let rings_2d = harmonize_station_rings(raw_rings).map_err(LoftFault::Rings)?;
    let p_len = rings_2d[0].len();
    let unique_count = stations.len();
    let seg_count = if closed {
        unique_count
    } else {
        unique_count - 1
    };

    let mut arcs = Vec::with_capacity(seg_count + 1);
    arcs.push(0.0_f64);
    let mut acc_arc = 0.0_f64;
    for s in 0..seg_count {
        let a = stations[s].pose.translation;
        let b = stations[(s + 1) % unique_count].pose.translation;
        acc_arc += a.distance(b);
        arcs.push(acc_arc);
    }
    let planes: Vec<(DVec3, DVec3)> = (0..=seg_count)
        .map(|s| {
            let st = &stations[s % unique_count];
            (st.pose.translation, st.pose.rotation * DVec3::Z)
        })
        .collect();

    // Average normalized perimeter progression `t in [0, 1]` across stations.
    let mut perimeter = vec![0.0_f64; p_len + 1];
    for ring in &rings_2d {
        let fractions = perimeter_fractions(ring).map_err(LoftFault::Rings)?;
        for (sum, f) in perimeter.iter_mut().zip(fractions) {
            *sum += f;
        }
    }
    #[expect(clippy::cast_precision_loss, reason = "bounded loft station count")]
    let inv_rings = 1.0 / (rings_2d.len() as f64);
    for v in &mut perimeter {
        *v *= inv_rings;
    }

    let rings: Vec<Vec<DVec3>> = stations
        .iter()
        .zip(&rings_2d)
        .map(|(st, ring)| {
            ring.iter()
                .map(|p| st.pose.transform_point(DVec3::new(p.x, p.y, 0.0)))
                .collect()
        })
        .collect();

    let caps = if closed {
        None
    } else {
        let last = unique_count - 1;
        let untriangulated = |which: &str| {
            LoftFault::Rings(format!("loft {which} station could not be triangulated"))
        };
        let start = cap_of(&rings_2d[0], 1.0, arcs[0]).ok_or_else(|| untriangulated("start"))?;
        let end =
            cap_of(&rings_2d[last], 1.0, arcs[seg_count]).ok_or_else(|| untriangulated("end"))?;
        Some([start, end])
    };

    let surface = RuledSurface::new(rings, planes, arcs, perimeter, closed, false, caps)
        .map_err(LoftFault::Rings)?;
    if let Some(fault) = surface.find_fault() {
        return Err(match fault {
            SurfaceFault::Fold { segment } => LoftFault::Segment(
                segment,
                "a station ring crosses the plane of its neighbour, so the loft folds through itself"
                    .into(),
            ),
            SurfaceFault::Tangle { segment } => LoftFault::Segment(
                segment,
                "the section halfway between the stations crosses itself (too much rotation between them)"
                    .into(),
            ),
        });
    }
    Ok(surface)
}

fn loft_surface(stations: &[LoftStation], closed: bool) -> Result<RuledSurface, String> {
    let mut raw_rings = Vec::with_capacity(stations.len());
    for (i, st) in stations.iter().enumerate() {
        let eval = st
            .profile
            .evaluate(&format!("loft.stations[{i}].profile"))
            .map_err(|e| e.to_string())?;
        raw_rings.push(eval.outer);
    }
    loft_surface_from_rings(stations, &raw_rings, closed).map_err(LoftFault::into_reason)
}

/// Tessellate a multi-station loft into a welded topological surface `(positions,
/// indices)` AND a shaded [`TriangleMesh`] carrying intrinsic `[station_arc,
/// perimeter_t]` UVs.
///
/// # Errors
///
/// Returns an error description if a station is degenerate or the loft folds
/// or tangles between two stations.
pub fn tessellate_loft(
    stations: &[LoftStation],
    closed: bool,
    sharp_angle: f64,
) -> Result<(Vec<DVec3>, Vec<u32>, TriangleMesh), String> {
    let surface = loft_surface(stations, closed)?;
    let mesh = surface.tessellate(sharp_angle)?;
    let indices = surface.indices();
    Ok((surface.positions, indices, mesh))
}

/// Normalised cumulative perimeter of a closed ring, one entry per vertex
/// plus the closing one, which is exactly `1.0`.
pub(crate) fn perimeter_fractions(ring: &[DVec2]) -> Result<Vec<f64>, String> {
    let n = ring.len();
    let mut cum = Vec::with_capacity(n + 1);
    cum.push(0.0);
    let mut total = 0.0;
    for j in 0..n {
        total += ring[j].distance(ring[(j + 1) % n]);
        cum.push(total);
    }
    if !(total.is_finite() && total > 1e-12) {
        return Err("profile has zero perimeter".into());
    }
    for v in &mut cum {
        *v /= total;
    }
    cum[n] = 1.0;
    Ok(cum)
}

/// One end cap: triangles over the ring's vertex indices, counter-clockwise
/// in the ring's own 2D frame, and the UV of each ring vertex on the cap.
#[derive(Clone, Debug)]
pub(crate) struct Cap {
    triangles: Vec<[usize; 3]>,
    uvs: Vec<[f64; 2]>,
}

/// Triangulate one end cap. Its UVs are metres across the section in U,
/// starting at the arc length `arc` of the station it closes, and the
/// section's height normalised to `[0, 1]` in V, so a trim band maps the cap
/// the way it maps the sides.
pub(crate) fn cap_of(ring_2d: &[DVec2], scale: f64, arc: f64) -> Option<Cap> {
    let (_, triangles) = earcut_polygon_2d(ring_2d, &[])?;
    let mut lo = DVec2::splat(f64::INFINITY);
    let mut hi = DVec2::splat(f64::NEG_INFINITY);
    for &p in ring_2d {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let span_y = (hi.y - lo.y).max(1e-9);
    let uvs = ring_2d
        .iter()
        .map(|p| [arc + (p.x - lo.x) * scale, (p.y - lo.y) / span_y])
        .collect();
    Some(Cap { triangles, uvs })
}

/// A fault that keeps a ruled surface from being a sound solid.
pub(crate) enum SurfaceFault {
    /// A ring crosses the plane of the station before or after it, so the
    /// surface between the two folds back through itself. This is what a
    /// sweep does on the inside of a bend tighter than its profile.
    Fold { segment: usize },
    /// The section halfway along a segment crosses itself.
    Tangle { segment: usize },
}

#[derive(Clone, Copy, Debug)]
struct RuledTriangle {
    corners: [u32; 3],
    uvs: [[f64; 2]; 3],
    normal: DVec3,
    cap: bool,
}

/// The surface of a sweep or a loft before meshing: one ring of 3D points per
/// station, every ring with the same vertex count, joined column by column,
/// plus two end caps when it is open.
///
/// The direct tessellation and the UV field that recovers UVs after a boolean
/// are both built from this one value. That is what keeps a sweep's texture
/// mapping the same whether it is meshed alone, cut, or merged into a
/// building: the field answers the UV of the closest point on these very
/// triangles.
#[derive(Clone, Debug)]
pub(crate) struct RuledSurface {
    /// Rings flattened: ring `r` occupies `r * columns .. (r + 1) * columns`.
    /// A closed surface does not repeat ring 0.
    positions: Vec<DVec3>,
    columns: usize,
    ring_count: usize,
    /// Station plane `(origin, forward normal)` per station, closing one included.
    planes: Vec<(DVec3, DVec3)>,
    /// Arc length in metres at each station, closing one included.
    arcs: Vec<f64>,
    closed: bool,
    triangles: Vec<RuledTriangle>,
    /// Triangles of each segment; the start cap belongs to the first and the
    /// end cap to the last.
    by_segment: Vec<Range<usize>>,
    /// Bounding box `(min, max)` of each segment's triangles.
    bounds: Vec<(DVec3, DVec3)>,
}

/// The point of a ruled surface nearest some point, as [`RuledSurface::lookup`]
/// finds it.
#[derive(Clone, Copy, Debug)]
struct Nearest {
    distance: f64,
    align: f64,
    uv: [f64; 2],
    cap: bool,
    /// Triangles examined to find it.
    visited: usize,
}

impl RuledSurface {
    /// Assemble the surface. `rings_wind_backward` says that a ring, read in
    /// order, turns clockwise seen from ahead (a sweep's do, a loft's do not),
    /// which decides the winding that faces outward.
    pub(crate) fn new(
        rings: Vec<Vec<DVec3>>,
        planes: Vec<(DVec3, DVec3)>,
        arcs: Vec<f64>,
        perimeter: Vec<f64>,
        closed: bool,
        rings_wind_backward: bool,
        caps: Option<[Cap; 2]>,
    ) -> Result<Self, String> {
        let ring_count = rings.len();
        let columns = rings.first().map_or(0, Vec::len);
        let seg_count = if closed {
            ring_count
        } else {
            ring_count.saturating_sub(1)
        };
        if columns < 3
            || seg_count == 0
            || rings.iter().any(|r| r.len() != columns)
            || planes.len() != seg_count + 1
            || arcs.len() != seg_count + 1
            || perimeter.len() != columns + 1
            || caps.is_some() == closed
        {
            return Err("ruled surface has inconsistent rings".into());
        }
        let positions: Vec<DVec3> = rings.into_iter().flatten().collect();
        let index = |ring: usize, column: usize| -> Result<u32, String> {
            u32::try_from(ring * columns + column).map_err(|e| e.to_string())
        };

        let mut triangles = Vec::with_capacity(seg_count * columns * 2 + 2 * columns);
        let mut by_segment = Vec::with_capacity(seg_count);
        let push = |triangles: &mut Vec<RuledTriangle>, corners: [u32; 3], uvs, cap| {
            let [a, b, c] = corners.map(|i| positions[i as usize]);
            let normal = (b - a).cross(c - a).normalize_or_zero();
            triangles.push(RuledTriangle {
                corners,
                uvs,
                normal,
                cap,
            });
        };
        for s in 0..seg_count {
            let start = triangles.len();
            if s == 0
                && let Some([cap, _]) = &caps
            {
                for &[a, b, c] in &cap.triangles {
                    let [a, b, c] = if rings_wind_backward {
                        [a, b, c]
                    } else {
                        [a, c, b]
                    };
                    push(
                        &mut triangles,
                        [index(0, a)?, index(0, b)?, index(0, c)?],
                        [cap.uvs[a], cap.uvs[b], cap.uvs[c]],
                        true,
                    );
                }
            }
            let r0 = s;
            let r1 = (s + 1) % ring_count;
            let (u0, u1) = (arcs[s], arcs[s + 1]);
            for j in 0..columns {
                let jn = (j + 1) % columns;
                let (v00, v01) = (index(r0, j)?, index(r0, jn)?);
                let (v10, v11) = (index(r1, j)?, index(r1, jn)?);
                let (t0, t1) = (perimeter[j], perimeter[j + 1]);
                if rings_wind_backward {
                    push(
                        &mut triangles,
                        [v00, v10, v11],
                        [[u0, t0], [u1, t0], [u1, t1]],
                        false,
                    );
                    push(
                        &mut triangles,
                        [v00, v11, v01],
                        [[u0, t0], [u1, t1], [u0, t1]],
                        false,
                    );
                } else {
                    push(
                        &mut triangles,
                        [v00, v01, v11],
                        [[u0, t0], [u0, t1], [u1, t1]],
                        false,
                    );
                    push(
                        &mut triangles,
                        [v00, v11, v10],
                        [[u0, t0], [u1, t1], [u1, t0]],
                        false,
                    );
                }
            }
            if s + 1 == seg_count
                && let Some([_, cap]) = &caps
            {
                let last = ring_count - 1;
                for &[a, b, c] in &cap.triangles {
                    let [a, b, c] = if rings_wind_backward {
                        [a, c, b]
                    } else {
                        [a, b, c]
                    };
                    push(
                        &mut triangles,
                        [index(last, a)?, index(last, b)?, index(last, c)?],
                        [cap.uvs[a], cap.uvs[b], cap.uvs[c]],
                        true,
                    );
                }
            }
            by_segment.push(start..triangles.len());
        }
        let bounds = by_segment
            .iter()
            .map(|range| {
                triangles[range.clone()]
                    .iter()
                    .flat_map(|t| t.corners)
                    .map(|i| positions[i as usize])
                    .fold(
                        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
                        |(lo, hi), p| (lo.min(p), hi.max(p)),
                    )
            })
            .collect();
        Ok(Self {
            positions,
            columns,
            ring_count,
            planes,
            arcs,
            closed,
            triangles,
            by_segment,
            bounds,
        })
    }

    fn ring(&self, r: usize) -> &[DVec3] {
        &self.positions[r * self.columns..(r + 1) * self.columns]
    }

    /// The first segment whose surface folds or tangles, if any.
    ///
    /// A fold is caught exactly: every ring must lie strictly ahead of the
    /// plane of the station before it and strictly behind the plane of the
    /// station after it. A tangle is caught by slicing each segment halfway
    /// along and requiring that slice to be a simple polygon wound the same
    /// way as the ring. Neither check sees two distant parts of the surface
    /// meeting, such as a helix whose turns overlap.
    pub(crate) fn find_fault(&self) -> Option<SurfaceFault> {
        for s in 0..self.by_segment.len() {
            let (o0, n0) = self.planes[s];
            let (o1, n1) = self.planes[s + 1];
            let r0 = self.ring(s);
            let r1 = self.ring((s + 1) % self.ring_count);
            let scale = o0.distance(o1).max(1e-9);
            let eps = 1e-9 * scale;
            let ahead = r1.iter().all(|p| (*p - o0).dot(n0) > eps);
            let behind = r0.iter().all(|p| (*p - o1).dot(n1) < -eps);
            if !(ahead && behind) {
                return Some(SurfaceFault::Fold { segment: s });
            }
            if !mid_section_is_simple(r0, r1, o1 - o0) {
                return Some(SurfaceFault::Tangle { segment: s });
            }
        }
        None
    }

    /// For each segment and each profile triangle, the six points of that
    /// triangle on the segment's two rings: the convex pieces of a sweep
    /// whose side quads are planar.
    pub(crate) fn convex_pieces(&self, triangles: &[[usize; 3]]) -> Vec<[[f64; 3]; 6]> {
        let mut pieces = Vec::with_capacity(self.by_segment.len() * triangles.len());
        for s in 0..self.by_segment.len() {
            let r0 = self.ring(s);
            let r1 = self.ring((s + 1) % self.ring_count);
            for &[a, b, c] in triangles {
                pieces.push([r0[a], r0[b], r0[c], r1[a], r1[b], r1[c]].map(|p| p.to_array()));
            }
        }
        pieces
    }

    fn indices(&self) -> Vec<u32> {
        self.triangles.iter().flat_map(|t| t.corners).collect()
    }

    /// Mesh the surface with creased normals at `sharp_angle` degrees and the
    /// intrinsic `[arc_length, perimeter]` UVs.
    pub(crate) fn tessellate(&self, sharp_angle: f64) -> Result<TriangleMesh, String> {
        let indices = self.indices();
        let normals = crate::shade_normals(&self.positions, &indices, sharp_angle)
            .ok_or_else(|| "surface has a degenerate triangle".to_string())?;
        let mut mesh = TriangleMesh::default();
        for (tri, normals) in self.triangles.iter().zip(normals) {
            let pts = tri.corners.map(|i| self.positions[i as usize]);
            mesh.push_triangle(pts, normals, tri.uvs, FaceSource::BODY);
        }
        mesh.weld(crate::WELD_TOLERANCE);
        Ok(mesh)
    }

    /// The UV of the point on the surface closest to `point`, preferring,
    /// among triangles about equally close, the one that faces the way
    /// `face_normal` does, so a vertex on the rim of a cap takes the cap's
    /// UV for a cap face and the side's UV for a side face.
    ///
    /// The segments whose station slab holds the point are searched first,
    /// which finds a point on the surface at once. A point off the surface,
    /// such as one a deformer has moved, then searches the other segments
    /// nearest box first and stops once no box can hold a nearer triangle,
    /// so it costs a few segments rather than the whole surface.
    fn lookup(&self, point: DVec3, face_normal: DVec3) -> Nearest {
        const NEAR: f64 = 2e-6;
        let in_slab = |s: usize| {
            let (o0, n0) = self.planes[s];
            let (o1, n1) = self.planes[s + 1];
            (point - o0).dot(n0) >= -1e-5 && (point - o1).dot(n1) <= 1e-5
        };
        let mut best = Nearest {
            distance: f64::INFINITY,
            align: -1.0,
            uv: [0.0, 0.0],
            cap: false,
            visited: 0,
        };
        let scan = |s: usize, best: &mut Nearest| {
            let range = self.by_segment[s].clone();
            best.visited += range.len();
            for tri in &self.triangles[range] {
                let [a, b, c] = tri.corners.map(|i| self.positions[i as usize]);
                let (closest, bary) = closest_on_triangle(point, a, b, c);
                let dist = closest.distance(point);
                let align = tri.normal.dot(face_normal).abs();
                let nearer = dist < best.distance - NEAR;
                let as_near_and_aligned = dist <= best.distance + NEAR && align > best.align;
                if nearer || as_near_and_aligned {
                    best.uv = [
                        tri.uvs[0][0] * bary[0] + tri.uvs[1][0] * bary[1] + tri.uvs[2][0] * bary[2],
                        tri.uvs[0][1] * bary[0] + tri.uvs[1][1] * bary[1] + tri.uvs[2][1] * bary[2],
                    ];
                    best.distance = dist.min(best.distance);
                    best.align = align;
                    best.cap = tri.cap;
                }
            }
        };
        let segments = self.by_segment.len();
        for s in 0..segments {
            if in_slab(s) {
                scan(s, &mut best);
            }
        }
        if best.distance > NEAR {
            let lower: Vec<f64> = self
                .bounds
                .iter()
                .map(|&(lo, hi)| point.distance(point.clamp(lo, hi)))
                .collect();
            let mut order: Vec<usize> = (0..segments).filter(|&s| !in_slab(s)).collect();
            order.sort_by(|&a, &b| lower[a].total_cmp(&lower[b]).then(a.cmp(&b)));
            for s in order {
                if lower[s] > best.distance + NEAR {
                    break;
                }
                scan(s, &mut best);
            }
        }
        best
    }

    /// UVs for one triangle that lies on this surface, in its local frame.
    fn project(&self, local_pts: [DVec3; 3]) -> Option<[[f64; 2]; 3]> {
        let face_normal = (local_pts[1] - local_pts[0])
            .cross(local_pts[2] - local_pts[0])
            .try_normalize()?;
        let looked = local_pts.map(|p| self.lookup(p, face_normal));
        let mut uvs = looked.map(|near| near.uv);
        if looked.iter().all(|near| !near.cap) {
            // A side triangle on the profile's seam reads its far corner at
            // perimeter 0 rather than 1, and on a closed spine's seam at arc 0
            // rather than the full length; bring those corners back beside
            // the others.
            let mut ts = uvs.map(|uv| uv[1]);
            unwrap_unit_seam(&mut ts);
            for (uv, t) in uvs.iter_mut().zip(ts) {
                uv[1] = t;
            }
            if self.closed {
                let total = self.arcs[self.arcs.len() - 1];
                let max_u = uvs.iter().map(|uv| uv[0]).fold(f64::NEG_INFINITY, f64::max);
                for uv in &mut uvs {
                    if max_u - uv[0] > 0.5 * total {
                        uv[0] += total;
                    }
                }
            }
        }
        uvs.iter().flatten().all(|v| v.is_finite()).then_some(uvs)
    }
}

/// Whether the polygon halfway between two rings, seen along `axis`, is
/// simple and wound like the first ring. The halfway polygon takes the
/// midpoint of every column edge and of every quad diagonal, so it is the
/// section the triangulated surface actually has there.
fn mid_section_is_simple(r0: &[DVec3], r1: &[DVec3], axis: DVec3) -> bool {
    let Some(axis) = axis.try_normalize() else {
        return false;
    };
    let e1 = axis.any_orthonormal_vector();
    let e2 = axis.cross(e1);
    let flat = |p: DVec3| DVec2::new(p.dot(e1), p.dot(e2));
    let n = r0.len();
    let mut mid = Vec::with_capacity(2 * n);
    for j in 0..n {
        let jn = (j + 1) % n;
        mid.push(flat((r0[j] + r1[j]) * 0.5));
        mid.push(flat((r0[j] + r1[jn]) * 0.5));
    }
    let ring0: Vec<DVec2> = r0.iter().map(|p| flat(*p)).collect();
    let a_mid = signed_area_2d(&mid);
    let a_ring = signed_area_2d(&ring0);
    a_mid * a_ring > 0.0 && ring_is_simple(&mid)
}

/// Closest point on triangle `abc` to `p` and its barycentric weights
/// (Ericson, Real-Time Collision Detection, 5.1.5).
fn closest_on_triangle(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> (DVec3, [f64; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

/// The intrinsic UVs of a sweep or loft, kept so they can be recovered on the
/// faces that survive a boolean.
///
/// It holds the very surface the solid was built from, and answers for any
/// point the UV of the closest point on that surface. On every surviving
/// face of the primitive those are the UVs the primitive would have had
/// meshed on its own.
#[derive(Clone, Debug)]
pub struct SpineUvField {
    surface: RuledSurface,
}

impl SpineUvField {
    /// Mesh the surface this field was built from, with creased normals at
    /// `sharp_angle` degrees. Meshing a sweep on its own and importing it
    /// into a solid kernel both start here, so the field and the mesh cannot
    /// disagree.
    ///
    /// # Errors
    ///
    /// Returns an error description if a triangle is degenerate.
    pub fn tessellate(&self, sharp_angle: f64) -> Result<TriangleMesh, String> {
        self.surface.tessellate(sharp_angle)
    }
}

/// Intrinsic UV evaluator preserved across CSG booleans (`Union`, `Difference`,
/// `Intersection`, `Array`, `Mirror`) by projecting surviving local-space
/// triangles back onto the originating primitive.
#[derive(Clone, Debug)]
pub enum IntrinsicUvField {
    /// A `Sweep` or `Loft`: arc length in metres along U and the normalised
    /// profile perimeter along V on the sides; on open end caps, metres
    /// across the section along U and its normalised height along V.
    Spine(SpineUvField),
    /// Revolution surface around `+Y` (`Revolve` or bevelled `Cylinder`) with
    /// meridian profile `[radius, y]` and cumulative meridian arc-length `[0, 1]`.
    Revolve {
        /// Meridian vertices `[radius, y]`.
        profile: Vec<DVec2>,
        /// Normalized `[0, 1]` cumulative meridian arc-length per vertex (+ closing edge).
        meridian_t: Vec<f64>,
        /// Total meridian perimeter in metres: the length one unit of V stands for.
        perimeter_metres: f64,
    },
    /// A [`Shape::Grid`](crate::Shape::Grid): rest-space metres on the front
    /// and the back, the border's arc length and the thickness on a rim.
    Grid(crate::grid::GridUvField),
}

impl IntrinsicUvField {
    /// Build a spine UV field from `Sweep` parameters.
    ///
    /// # Errors
    ///
    /// Returns an error description if the sweep is degenerate, turns too
    /// sharply, or folds through itself.
    pub fn from_sweep(
        profile: &[[f64; 2]],
        path: &[[f64; 3]],
        closed: bool,
        scale_end: f64,
        twist_degrees: f64,
    ) -> Result<Self, String> {
        crate::sweep::sweep_surface(profile, path, closed, scale_end, twist_degrees)
            .map(|surface| Self::Spine(SpineUvField { surface }))
    }

    /// Build a spine UV field from `Loft` stations.
    ///
    /// # Errors
    ///
    /// Returns an error description if a station is degenerate or the loft
    /// folds or tangles between two stations.
    pub fn from_loft(stations: &[LoftStation], closed: bool) -> Result<Self, String> {
        loft_surface(stations, closed).map(|surface| Self::Spine(SpineUvField { surface }))
    }

    /// Build a grid UV field from `Grid` parameters.
    ///
    /// # Errors
    ///
    /// Returns an error description if the grid is malformed.
    pub fn from_grid(
        points: &[[f64; 3]],
        columns: usize,
        uvs: &[[f64; 2]],
        back: &crate::geometry::GridBack,
    ) -> Result<Self, String> {
        crate::grid::GridUvField::new(points, columns, uvs, back).map(Self::Grid)
    }

    /// Build a revolution UV field from `[radius, height]` vertices.
    #[must_use]
    pub fn from_revolve(profile: &[[f64; 2]]) -> Option<Self> {
        if profile.len() < 3 {
            return None;
        }
        let pts: Vec<DVec2> = profile.iter().copied().map(DVec2::from_array).collect();
        let mut cum = Vec::with_capacity(pts.len() + 1);
        cum.push(0.0);
        let mut total = 0.0;
        for i in 0..pts.len() {
            total += pts[i].distance(pts[(i + 1) % pts.len()]);
            cum.push(total);
        }
        if total <= 1e-12 {
            return None;
        }
        for v in &mut cum {
            *v /= total;
        }
        Some(Self::Revolve {
            profile: pts,
            meridian_t: cum,
            perimeter_metres: total,
        })
    }

    /// Evaluate `[u, v]` UVs (`u` in metres, `v` in normalized `[0, 1]` perimeter
    /// for `Spine` and `Revolve`) on a triangle in primitive-local space.
    #[must_use]
    pub fn project_local_triangle(&self, local_pts: [DVec3; 3]) -> Option<[[f64; 2]; 3]> {
        match self {
            Self::Spine(field) => field.surface.project(local_pts),
            Self::Grid(field) => field.project(local_pts),
            Self::Revolve {
                profile,
                meridian_t,
                ..
            } => {
                let centroid = (local_pts[0] + local_pts[1] + local_pts[2]) / 3.0;
                let radii = local_pts.map(|p| p.x.hypot(p.z));
                let max_idx = if radii[1] > radii[0] && radii[1] >= radii[2] {
                    1
                } else if radii[2] > radii[0] && radii[2] > radii[1] {
                    2
                } else {
                    0
                };
                let angle_of = |p: DVec3| p.z.atan2(p.x);
                let ref_ang = angle_of(local_pts[max_idx]);
                let mean_r = (radii[0] + radii[1] + radii[2]) / 3.0;
                let mut unwrapped_ang = [ref_ang; 3];
                for k in 0..3 {
                    if radii[k] > 1e-8 {
                        let mut d = angle_of(local_pts[k]) - ref_ang;
                        d -= TAU * (d / TAU).round();
                        unwrapped_ang[k] = ref_ang + d;
                    }
                }

                // Find closest meridian edge to the triangle's `(mean_r, mean_y)` centroid.
                let c_ry = DVec2::new(mean_r, centroid.y);
                let n = profile.len();
                let mut best_edge = 0;
                let mut best_dist = f64::INFINITY;
                for i in 0..n {
                    let pa = profile[i];
                    let pb = profile[(i + 1) % n];
                    let ab = pb - pa;
                    let len_sq = ab.length_squared();
                    let f = if len_sq > 1e-18 {
                        ((c_ry - pa).dot(ab) / len_sq).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let d = c_ry.distance_squared(pa + ab * f);
                    if d < best_dist {
                        best_dist = d;
                        best_edge = i;
                    }
                }
                let pa = profile[best_edge];
                let pb = profile[(best_edge + 1) % n];
                let ab = pb - pa;
                let len_sq = ab.length_squared().max(1e-18);

                let mut out = [[0.0_f64; 2]; 3];
                for k in 0..3 {
                    let ry = DVec2::new(radii[k], local_pts[k].y);
                    let f = ((ry - pa).dot(ab) / len_sq).clamp(0.0, 1.0);
                    let t_norm = meridian_t[best_edge]
                        + (meridian_t[best_edge + 1] - meridian_t[best_edge]) * f;
                    // U is the vertex's own arc round the axis, angle times
                    // its own radius, so every triangle sharing a vertex
                    // gives it the same U; a vertex on the axis has none.
                    out[k] = [-unwrapped_ang[k] * radii[k], t_norm];
                }
                Some(out)
            }
        }
    }
}

/// Bring a triangle's perimeter parameters onto one side of the seam: each
/// corner is moved by whole turns to within half a turn of the first, and
/// then the triangle is shifted by whole turns so its smallest value lies in
/// `[0, 1)`.
fn unwrap_unit_seam(ts: &mut [f64; 3]) {
    let base = ts[0];
    for t in &mut ts[1..] {
        let mut d = *t - base;
        d -= d.round();
        *t = base + d;
    }
    let shift = ts[0].min(ts[1]).min(ts[2]).floor();
    for t in ts {
        *t -= shift;
    }
}

/// Map one triangle's intrinsic `[s, t]` UVs into a horizontal trim band
/// `[s * u_scale, v_min + t * (v_max - v_min)]`.
///
/// `t` is brought into the band per triangle, not per corner: the triangle is
/// shifted by whole turns so its smallest `t` lies in `[0, 1)`, and what then
/// still lies past the top of the band is clamped to it. Wrapping each corner
/// on its own would send one corner of a triangle on the seam to the far edge
/// of the band and smear the whole strip across it.
#[must_use]
pub fn map_trim_band(
    uvs: [[f64; 2]; 3],
    v_min: f64,
    v_max: f64,
    u_scale: f64,
) -> Option<[[f64; 2]; 3]> {
    if !(v_min.is_finite()
        && v_max.is_finite()
        && v_max > v_min
        && u_scale.is_finite()
        && u_scale > 0.0
        && uvs.iter().flatten().all(|v| v.is_finite()))
    {
        return None;
    }
    let shift = uvs[0][1].min(uvs[1][1]).min(uvs[2][1]).floor();
    let mapped = uvs.map(|[s, t]| {
        let t_norm = (t - shift).clamp(0.0, 1.0);
        [s * u_scale, v_min + t_norm * (v_max - v_min)]
    });
    mapped
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(mapped)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::cast_possible_truncation
)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn assert_closed_watertight(mesh: &TriangleMesh) {
        let mut copy = mesh.clone();
        copy.unweld();
        let mut edges = std::collections::BTreeMap::new();
        let key = |p: DVec3| p.to_array().map(|v| (v * 1e9).round() as i64);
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
            "loft mesh must be 100% closed and outward-wound"
        );
    }

    #[test]
    fn mixed_station_loft_from_square_plinth_to_fluted_shaft_to_round_capital_is_watertight() {
        let stations = vec![
            LoftStation::at_y(0.0, Profile2D::centered_rect([0.8, 0.8])),
            LoftStation::at_y(0.35, Profile2D::fluted_circle(0.34, 0.03, 12, 3)),
            LoftStation::at_y(2.4, Profile2D::fluted_circle(0.28, 0.025, 12, 3)),
            LoftStation::at_y(2.7, Profile2D::circle(0.42, 36)),
        ];
        validate_loft(&stations, false, "column").unwrap();
        let (_, _, mesh) = tessellate_loft(&stations, false, 45.0).unwrap();
        assert_closed_watertight(&mesh);
    }

    #[test]
    fn forged_blade_same_vertex_count_loft_preserves_sharp_edges_and_watertightness() {
        let diamond = |w: f64, thick: f64| {
            Profile2D::polygon([[w, 0.0], [0.0, thick], [-w, 0.0], [0.0, -thick]])
        };
        let blade = vec![
            LoftStation::at_y(0.0, diamond(0.045, 0.009)),
            LoftStation::at_y(0.55, diamond(0.036, 0.007)),
            LoftStation::at_y(0.82, diamond(0.018, 0.004)),
            LoftStation::at_y(0.92, diamond(0.002, 0.001)),
        ];
        validate_loft(&blade, false, "blade").unwrap();
        let (_, _, mesh) = tessellate_loft(&blade, false, 45.0).unwrap();
        assert_closed_watertight(&mesh);
    }

    #[test]
    fn a_loft_between_different_vertex_counts_keeps_every_station_corner() {
        let stations = vec![
            LoftStation::at_y(0.0, Profile2D::centered_rect([0.8, 0.8])),
            LoftStation::at_y(1.0, Profile2D::circle(0.42, 36)),
        ];
        let (positions, _, mesh) = tessellate_loft(&stations, false, 45.0).unwrap();
        assert_closed_watertight(&mesh);
        // `at_y` lays profile `[x, y]` on world `[x, 0, -y]`.
        for corner in [[-0.4, -0.4], [0.4, -0.4], [0.4, 0.4], [-0.4, 0.4]] {
            let world = DVec3::new(corner[0], 0.0, -corner[1]);
            assert!(
                positions.iter().any(|p| p.distance(world) < 1e-12),
                "square corner {corner:?} was cut off by resampling"
            );
        }
        // Every circle vertex survives too.
        for k in 0..36 {
            let ang = TAU * f64::from(k) / 36.0;
            let world = DVec3::new(0.42 * ang.cos(), 1.0, -0.42 * ang.sin());
            assert!(
                positions.iter().any(|p| p.distance(world) < 1e-9),
                "circle vertex {k} was moved by resampling"
            );
        }
    }

    #[test]
    fn a_loft_whose_stations_cross_each_others_planes_is_refused_by_station() {
        // The second station is tilted so far that the wide first ring reaches
        // past its plane.
        let stations = vec![
            LoftStation::at_z(0.0, Profile2D::centered_rect([2.0, 0.2])),
            LoftStation::frame(
                [0.0, 0.0, 0.1],
                [0.6, 0.0, 0.8],
                [0.0, 1.0, 0.0],
                Profile2D::centered_rect([2.0, 0.2]),
            ),
        ];
        let err = validate_loft(&stations, false, "loft").unwrap_err();
        assert_eq!(err.path, "loft.stations[1]");
        assert!(err.reason.contains("folds"), "{}", err.reason);
    }

    #[test]
    fn a_loft_that_rotates_half_a_turn_between_two_stations_is_refused_as_tangled() {
        // Ring alignment works on the 2D profiles, so a half turn given by the
        // second station's pose is not undone, and every column of the
        // surface passes through the axis halfway along.
        let rect = Profile2D::centered_rect([0.9, 0.3]);
        let half_turn = Pose::at([0.0, 0.0, 1.0]).rotated(DQuat::from_rotation_z(PI));
        let stations = vec![
            LoftStation::at_z(0.0, rect.clone()),
            LoftStation::new(half_turn, rect),
        ];
        let err = validate_loft(&stations, false, "loft").unwrap_err();
        assert_eq!(err.path, "loft.stations[1]");
        assert!(err.reason.contains("crosses itself"), "{}", err.reason);
    }

    #[test]
    fn a_point_off_the_surface_is_found_in_a_few_segments_not_the_whole_surface() {
        // A deformer moves a solid's points off the surface its UV field was
        // built from; each of them must still find its nearest point without
        // examining every triangle.
        let circle: Vec<[f64; 2]> = (0..24)
            .map(|k| {
                let a = TAU * f64::from(k) / 24.0;
                [0.1 * a.cos(), 0.1 * a.sin()]
            })
            .collect();
        let arc: Vec<[f64; 3]> = (0..=64)
            .map(|k| {
                let a = FRAC_PI_2 * f64::from(k) / 64.0;
                [2.0 * a.cos(), 0.0, 2.0 * a.sin()]
            })
            .collect();
        let surface = crate::sweep::sweep_surface(&circle, &arc, false, 1.0, 0.0).unwrap();
        let total = surface.triangles.len();
        let lifted = |k: f64, radius: f64| {
            let a = FRAC_PI_2 * k / 64.0;
            DVec3::new(radius * a.cos(), 0.02, radius * a.sin())
        };
        for point in [
            lifted(5.5, 2.13),
            lifted(31.5, 1.85),
            lifted(60.2, 2.2),
            DVec3::new(1.0, 0.5, 1.0),
        ] {
            let near = surface.lookup(point, DVec3::Y);
            let exhaustive = surface
                .triangles
                .iter()
                .map(|t| {
                    let [a, b, c] = t.corners.map(|i| surface.positions[i as usize]);
                    closest_on_triangle(point, a, b, c).0.distance(point)
                })
                .fold(f64::INFINITY, f64::min);
            assert!(
                (near.distance - exhaustive).abs() < 1e-12,
                "{point}: found {} but the nearest is {exhaustive}",
                near.distance
            );
            assert!(
                near.visited * 4 < total,
                "{point}: examined {} of {total} triangles",
                near.visited
            );
        }
    }

    #[test]
    fn the_seam_unwrap_keeps_a_triangle_beside_its_first_corner_and_inside_one_turn() {
        let mut ts = [1.0, 0.1, 0.1];
        unwrap_unit_seam(&mut ts);
        assert!(ts[0] == 0.0 && (ts[1] - 0.1).abs() < 1e-12, "{ts:?}");
        let mut ts = [0.9, 0.0, 0.0];
        unwrap_unit_seam(&mut ts);
        assert!(
            (ts[1] - 1.0).abs() < 1e-12 && (ts[2] - 1.0).abs() < 1e-12,
            "{ts:?}"
        );
    }

    #[test]
    fn the_trim_band_keeps_a_seam_triangle_together() {
        let seam = [[0.0, 0.98], [1.0, 1.0 + 1e-12], [1.0, 0.98]];
        let mapped = map_trim_band(seam, 0.25, 0.5, 1.0).unwrap();
        for [_, v] in mapped {
            assert!((0.49..=0.5).contains(&v), "seam corner wrapped to {v}");
        }
    }
}
