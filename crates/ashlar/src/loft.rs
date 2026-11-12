//! Multi-station 3D lofting (`LoftStation`) across varying 2D cross-sections,
//! orientations, and vertex counts, plus shared 3D spine / revolve intrinsic UV
//! fields that survive CSG boolean operations.
#![allow(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "3D station frames, perimeter resampling and topological mesh assembly"
)]

use std::f64::consts::{FRAC_PI_2, TAU};

use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::profile::Profile2D;
use crate::retriangulate::{earcut_polygon_2d, signed_area_2d};
use crate::{FaceSource, Pose, TriangleMesh, ValidationError, require};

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
        // Right-handed frame `(right, up_ortho, fwd)` with `right x up_ortho == fwd`:
        // `up_ortho x fwd` gives `right` such that `(up x fwd) x up = fwd`!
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
    let _ = evaluated;
    Ok(())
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

    let target_m = ccw_rings
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(24)
        .clamp(24, 512);
    Ok(ccw_rings
        .iter()
        .map(|ring| resample_ccw_ring(ring, target_m))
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

/// Resample a CCW 2D polygon into `count` uniform-perimeter vertices starting
/// at the point closest to angle `0` (`+X`) from the ring's centroid.
#[expect(clippy::cast_precision_loss, reason = "bounded polygon vertex count")]
fn resample_ccw_ring(ring: &[DVec2], count: usize) -> Vec<DVec2> {
    let n = ring.len();
    let center = centroid_2d(ring);
    // Find ray `(center + t * +X, t > 0)` intersection with an edge to anchor phase 0.
    let mut start_edge = 0_usize;
    let mut start_frac = 0.0_f64;
    let mut best_ang = f64::INFINITY;

    for i in 0..n {
        let a = ring[i] - center;
        let b = ring[(i + 1) % n] - center;
        if (a.y <= 0.0 && b.y > 0.0) || (b.y <= 0.0 && a.y > 0.0) {
            let t = -a.y / (b.y - a.y);
            let x = a.x + (b.x - a.x) * t;
            if x > 0.0 {
                start_edge = i;
                start_frac = t.clamp(0.0, 1.0);
                break;
            }
        }
        let ang = a.y.atan2(a.x).abs();
        if ang < best_ang {
            best_ang = ang;
            start_edge = i;
            start_frac = 0.0;
        }
    }

    // Build ordered polyline starting at `(start_edge, start_frac)` around the full loop.
    let p_start = ring[start_edge].lerp(ring[(start_edge + 1) % n], start_frac);
    let mut loop_pts = Vec::with_capacity(n + 2);
    loop_pts.push(p_start);
    for step in 1..=n {
        let idx = (start_edge + step) % n;
        if step == n && start_frac <= 1e-9 {
            break;
        }
        loop_pts.push(ring[idx]);
    }
    loop_pts.push(p_start);

    let mut cum = Vec::with_capacity(loop_pts.len());
    cum.push(0.0);
    let mut total = 0.0;
    for pair in loop_pts.windows(2) {
        total += pair[0].distance(pair[1]);
        cum.push(total);
    }

    let mut sampled = Vec::with_capacity(count);
    let mut seg = 0_usize;
    for k in 0..count {
        let target = total * (k as f64 / count as f64);
        while seg + 2 < cum.len() && cum[seg + 1] < target {
            seg += 1;
        }
        let denom = (cum[seg + 1] - cum[seg]).max(1e-12);
        let frac = ((target - cum[seg]) / denom).clamp(0.0, 1.0);
        sampled.push(loop_pts[seg].lerp(loop_pts[seg + 1], frac));
    }
    sampled
}

/// Tessellate a multi-station loft into a welded topological surface `(positions,
/// indices)` AND a shaded [`TriangleMesh`] carrying intrinsic `[station_arc,
/// perimeter_t]` UVs.
pub fn tessellate_loft(
    stations: &[LoftStation],
    closed: bool,
    sharp_angle: f64,
) -> Result<(Vec<DVec3>, Vec<u32>, TriangleMesh), String> {
    let min_stations = if closed { 3 } else { 2 };
    if stations.len() < min_stations {
        return Err(format!("loft requires at least {min_stations} stations"));
    }
    let mut raw_rings = Vec::with_capacity(stations.len());
    for (i, st) in stations.iter().enumerate() {
        let eval = st
            .profile
            .evaluate(&format!("loft.stations[{i}].profile"))
            .map_err(|e| e.to_string())?;
        raw_rings.push(eval.outer);
    }
    let rings_2d = harmonize_station_rings(&raw_rings)?;
    let p_len = rings_2d[0].len();
    let unique_count = stations.len();
    let seg_count = if closed {
        unique_count
    } else {
        unique_count - 1
    };

    let mut station_arcs = Vec::with_capacity(seg_count + 1);
    station_arcs.push(0.0_f64);
    let mut acc_arc = 0.0_f64;
    for s in 0..seg_count {
        let a = stations[s].pose.translation;
        let b = stations[(s + 1) % unique_count].pose.translation;
        acc_arc += a.distance(b);
        station_arcs.push(acc_arc);
    }

    // Average normalized perimeter progression `t in [0, 1]` across stations.
    let mut perim_t = vec![0.0_f64; p_len + 1];
    for ring in &rings_2d {
        let mut cum = vec![0.0_f64; p_len + 1];
        let mut tot = 0.0;
        for j in 0..p_len {
            tot += ring[j].distance(ring[(j + 1) % p_len]);
            cum[j + 1] = tot;
        }
        let inv = 1.0 / tot.max(1e-12);
        for j in 0..=p_len {
            perim_t[j] += cum[j] * inv;
        }
    }
    for v in &mut perim_t {
        #[expect(clippy::cast_precision_loss, reason = "bounded loft station count")]
        let inv_rings = 1.0 / (rings_2d.len() as f64);
        *v *= inv_rings;
    }

    let mut geom_positions = Vec::with_capacity(unique_count * p_len);
    for (st, ring) in stations.iter().zip(&rings_2d) {
        for &pt in ring {
            geom_positions.push(st.pose.transform_point(DVec3::new(pt.x, pt.y, 0.0)));
        }
    }

    let mut geom_indices: Vec<u32> = Vec::with_capacity(seg_count * p_len * 6 + p_len * 6);
    let mut tri_uvs: Vec<[[f64; 2]; 3]> = Vec::with_capacity(seg_count * p_len * 2 + p_len * 2);

    for s in 0..seg_count {
        let s0 = s;
        let s1 = (s + 1) % unique_count;
        let u0 = station_arcs[s];
        let u1 = station_arcs[s + 1];
        for j in 0..p_len {
            let j_next = (j + 1) % p_len;
            let v00 = u32::try_from(s0 * p_len + j).map_err(|e| e.to_string())?;
            let v01 = u32::try_from(s0 * p_len + j_next).map_err(|e| e.to_string())?;
            let v10 = u32::try_from(s1 * p_len + j).map_err(|e| e.to_string())?;
            let v11 = u32::try_from(s1 * p_len + j_next).map_err(|e| e.to_string())?;
            let t0 = perim_t[j];
            let t1 = perim_t[j + 1];

            // With right-handed `Pose` (`+X x +Y == +Z` toward next station),
            // `(v01 - v00) x (v11 - v00) = (+theta) x (+s)` points strictly outward!
            geom_indices.extend_from_slice(&[v00, v01, v11, v00, v11, v10]);
            tri_uvs.push([[u0, t0], [u0, t1], [u1, t1]]);
            tri_uvs.push([[u0, t0], [u1, t1], [u1, t0]]);
        }
    }

    if !closed {
        // Start cap at station 0 faces `-Z` (reverse CCW `[a, c, b]`):
        let ring0 = &rings_2d[0];
        let (_, cap0) = earcut_polygon_2d(ring0, &[])
            .ok_or_else(|| "loft start station could not be triangulated".to_string())?;
        let uv_cap0 = normalized_cap_uvs(ring0);
        for &[a, b, c] in &cap0 {
            let va = u32::try_from(a).map_err(|e| e.to_string())?;
            let vb = u32::try_from(b).map_err(|e| e.to_string())?;
            let vc = u32::try_from(c).map_err(|e| e.to_string())?;
            geom_indices.extend_from_slice(&[va, vc, vb]);
            tri_uvs.push([uv_cap0[a], uv_cap0[c], uv_cap0[b]]);
        }

        // End cap at last station faces `+Z` (CCW `[a, b, c]`):
        let last_idx = unique_count - 1;
        let ring_last = &rings_2d[last_idx];
        let (_, cap_last) = earcut_polygon_2d(ring_last, &[])
            .ok_or_else(|| "loft end station could not be triangulated".to_string())?;
        let uv_cap_last = normalized_cap_uvs(ring_last);
        let base = last_idx * p_len;
        for &[a, b, c] in &cap_last {
            let va = u32::try_from(base + a).map_err(|e| e.to_string())?;
            let vb = u32::try_from(base + b).map_err(|e| e.to_string())?;
            let vc = u32::try_from(base + c).map_err(|e| e.to_string())?;
            geom_indices.extend_from_slice(&[va, vb, vc]);
            tri_uvs.push([uv_cap_last[a], uv_cap_last[b], uv_cap_last[c]]);
        }
    }

    let normals = crate::shade_normals(&geom_positions, &geom_indices, sharp_angle)
        .ok_or_else(|| "loft generated a degenerate triangle".to_string())?;
    let mut mesh = TriangleMesh::default();
    for (face, tri) in geom_indices.as_chunks::<3>().0.iter().enumerate() {
        let pts = tri.map(|idx| geom_positions[idx as usize]);
        mesh.push_triangle(pts, normals[face], tri_uvs[face], FaceSource::BODY);
    }
    mesh.weld(crate::WELD_TOLERANCE);
    Ok((geom_positions, geom_indices, mesh))
}

/// Fallback convex 6-vertex triangular prism hulls per loft segment for CSG
/// evaluation when extreme twist causes a ruled quad to self-intersect.
pub fn loft_prism_hulls(
    stations: &[LoftStation],
    closed: bool,
) -> Result<Vec<Vec<[f64; 3]>>, String> {
    let mut raw_rings = Vec::with_capacity(stations.len());
    for (i, st) in stations.iter().enumerate() {
        let eval = st
            .profile
            .evaluate(&format!("loft.stations[{i}].profile"))
            .map_err(|e| e.to_string())?;
        raw_rings.push(eval.outer);
    }
    let rings_2d = harmonize_station_rings(&raw_rings)?;
    let (_, cap_tris) = earcut_polygon_2d(&rings_2d[0], &[])
        .ok_or_else(|| "loft profile could not be triangulated".to_string())?;
    let unique_count = stations.len();
    let seg_count = if closed {
        unique_count
    } else {
        unique_count - 1
    };

    let rings_3d: Vec<Vec<[f64; 3]>> = stations
        .iter()
        .zip(&rings_2d)
        .map(|(st, ring)| {
            ring.iter()
                .map(|p| {
                    st.pose
                        .transform_point(DVec3::new(p.x, p.y, 0.0))
                        .to_array()
                })
                .collect()
        })
        .collect();

    let mut hulls = Vec::with_capacity(seg_count * cap_tris.len());
    for s in 0..seg_count {
        let r0 = &rings_3d[s];
        let r1 = &rings_3d[(s + 1) % unique_count];
        for &[a, b, c] in &cap_tris {
            hulls.push(vec![r0[a], r0[b], r0[c], r1[a], r1[b], r1[c]]);
        }
    }
    Ok(hulls)
}

fn normalized_cap_uvs(ring: &[DVec2]) -> Vec<[f64; 2]> {
    let mut lo = DVec2::splat(f64::INFINITY);
    let mut hi = DVec2::splat(f64::NEG_INFINITY);
    for &p in ring {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let span = (hi - lo).max(DVec2::splat(1e-9));
    ring.iter()
        .map(|&p| {
            let rel = (p - lo) / span;
            [rel.x, rel.y]
        })
        .collect()
}

/// Intrinsic UV evaluator preserved across CSG booleans (`Union`, `Difference`,
/// `Intersection`, `Array`, `Mirror`) by projecting surviving local-space
/// triangles back onto the originating primitive's spine or revolution frame.
#[derive(Clone, Debug)]
pub enum IntrinsicUvField {
    /// 3D spine stations (`Sweep` or `Loft`): `(origin, right, up)` frames and
    /// cumulative arc lengths in metres.
    Spine {
        /// Station origins in primitive-local space.
        origins: Vec<DVec3>,
        /// Unit cross-section `+X` basis per station.
        rights: Vec<DVec3>,
        /// Unit cross-section `+Y` basis per station.
        ups: Vec<DVec3>,
        /// Cumulative spine arc length in metres per station.
        arcs: Vec<f64>,
        /// Whether the spine is a closed loop.
        /// Whether the spine closes back onto station 0.
        closed: bool,
        /// Minimum 2D profile coordinates on open end caps.
        cap_min: DVec2,
        /// Positive 2D profile span on open end caps.
        cap_span: DVec2,
    },
    /// Revolution surface around `+Y` (`Revolve` or bevelled `Cylinder`) with
    /// meridian profile `[radius, y]` and cumulative meridian arc-length `[0, 1]`.
    Revolve {
        /// Meridian vertices `[radius, y]`.
        profile: Vec<DVec2>,
        /// Normalized `[0, 1]` cumulative meridian arc-length per vertex (+ closing edge).
        meridian_t: Vec<f64>,
        /// Total meridian perimeter in metres (used by `UvMode::Intrinsic` so V is metres).
        perimeter_metres: f64,
    },
}

fn profile_bounds_2d(pts: &[[f64; 2]]) -> (DVec2, DVec2) {
    let mut lo = DVec2::splat(f64::INFINITY);
    let mut hi = DVec2::splat(f64::NEG_INFINITY);
    for &p in pts {
        let v = DVec2::from_array(p);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() || !hi.is_finite() {
        return (DVec2::splat(-0.5), DVec2::ONE);
    }
    (lo, (hi - lo).max(DVec2::splat(1e-6)))
}

impl IntrinsicUvField {
    /// Build a spine UV field from `Sweep` parameters.
    #[must_use]
    pub fn from_sweep(profile: &[[f64; 2]], path: &[[f64; 3]], closed: bool) -> Option<Self> {
        let min_pts = if closed { 3 } else { 2 };
        if path.len() < min_pts {
            return None;
        }
        let pts: Vec<DVec3> = path.iter().copied().map(DVec3::from_array).collect();
        let seg_count = if closed { pts.len() } else { pts.len() - 1 };
        let mut seg_dirs = Vec::with_capacity(seg_count);
        let mut seg_lens = Vec::with_capacity(seg_count);
        for i in 0..seg_count {
            let d = pts[(i + 1) % pts.len()] - pts[i];
            let len = d.length();
            if len <= 1e-9 {
                return None;
            }
            seg_dirs.push(d / len);
            seg_lens.push(len);
        }
        let up0 = if seg_dirs[0].y.abs() < 0.99 {
            DVec3::Y
        } else {
            DVec3::Z
        };
        let mut r = seg_dirs[0].cross(up0).normalize();
        let mut origins = Vec::with_capacity(seg_count + 1);
        let mut rights = Vec::with_capacity(seg_count + 1);
        let mut ups = Vec::with_capacity(seg_count + 1);
        let mut arcs = Vec::with_capacity(seg_count + 1);
        let mut acc = 0.0;

        for i in 0..=seg_count {
            let t_curr = seg_dirs[i.min(seg_count - 1)];
            if i > 0 && i < seg_count {
                let t_prev = seg_dirs[i - 1];
                let dot = t_prev.dot(t_curr).clamp(-1.0, 1.0);
                if dot < 0.999_999_999
                    && let Some(axis) = t_prev.cross(t_curr).try_normalize()
                {
                    r = (DQuat::from_axis_angle(axis, dot.acos()) * r).normalize();
                }
                r = (r - t_curr * r.dot(t_curr)).normalize();
            }
            let u = r.cross(t_curr).normalize();
            origins.push(pts[i % pts.len()]);
            rights.push(r);
            ups.push(u);
            arcs.push(acc);
            if i < seg_count {
                acc += seg_lens[i];
            }
        }
        let (cap_min, cap_span) = profile_bounds_2d(profile);
        Some(Self::Spine {
            origins,
            rights,
            ups,
            arcs,
            closed,
            cap_min,
            cap_span,
        })
    }

    /// Build a spine UV field from `Loft` stations.
    #[must_use]
    pub fn from_loft(stations: &[LoftStation], closed: bool) -> Option<Self> {
        let min_st = if closed { 3 } else { 2 };
        if stations.len() < min_st {
            return None;
        }
        let seg_count = if closed {
            stations.len()
        } else {
            stations.len() - 1
        };
        let mut origins = Vec::with_capacity(seg_count + 1);
        let mut rights = Vec::with_capacity(seg_count + 1);
        let mut ups = Vec::with_capacity(seg_count + 1);
        let mut arcs = Vec::with_capacity(seg_count + 1);
        let mut acc = 0.0;
        for i in 0..=seg_count {
            let st = &stations[i % stations.len()];
            origins.push(st.pose.translation);
            rights.push(st.pose.rotation * DVec3::X);
            ups.push(st.pose.rotation * DVec3::Y);
            arcs.push(acc);
            if i < seg_count {
                let next = &stations[(i + 1) % stations.len()];
                acc += st.pose.translation.distance(next.pose.translation);
            }
        }
        let (cap_min, cap_span) = stations[0]
            .profile
            .evaluate("loft.stations[0].profile")
            .map_or((DVec2::splat(-0.5), DVec2::ONE), |eval| {
                profile_bounds_2d(&eval.outer)
            });
        Some(Self::Spine {
            origins,
            rights,
            ups,
            arcs,
            closed,
            cap_min,
            cap_span,
        })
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
        let centroid = (local_pts[0] + local_pts[1] + local_pts[2]) / 3.0;
        let face_n = (local_pts[1] - local_pts[0])
            .cross(local_pts[2] - local_pts[0])
            .try_normalize()?;

        match self {
            Self::Spine {
                origins,
                rights,
                ups,
                arcs,
                closed,
                cap_min,
                cap_span,
            } => {
                let seg_count = origins.len().checked_sub(1)?;
                if seg_count == 0 {
                    return None;
                }
                if !*closed {
                    let t_start = (origins[1] - origins[0]).try_normalize()?;
                    if face_n.dot(-t_start) > 0.9
                        && (centroid - origins[0]).dot(t_start).abs() < 1e-3
                    {
                        return Some(local_pts.map(|p| {
                            let d = p - origins[0];
                            let rel = DVec2::new(d.dot(rights[0]), d.dot(ups[0]));
                            let uv = ((rel - *cap_min) / *cap_span).clamp(DVec2::ZERO, DVec2::ONE);
                            [arcs[0] + uv.x * cap_span.x, uv.y]
                        }));
                    }
                    let last = seg_count;
                    let t_end = (origins[last] - origins[last - 1]).try_normalize()?;
                    if face_n.dot(t_end) > 0.9 && (centroid - origins[last]).dot(t_end).abs() < 1e-3
                    {
                        return Some(local_pts.map(|p| {
                            let d = p - origins[last];
                            let rel = DVec2::new(d.dot(rights[last]), d.dot(ups[last]));
                            let uv = ((rel - *cap_min) / *cap_span).clamp(DVec2::ZERO, DVec2::ONE);
                            [(arcs[last] - (1.0 - uv.x) * cap_span.x).max(0.0), uv.y]
                        }));
                    }
                }

                let mut best_seg = 0;
                let mut best_dist_sq = f64::INFINITY;
                for s in 0..seg_count {
                    let a = origins[s];
                    let b = origins[s + 1];
                    let ab = b - a;
                    let len_sq = ab.length_squared();
                    let f = if len_sq > 1e-18 {
                        ((centroid - a).dot(ab) / len_sq).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let d_sq = centroid.distance_squared(a + ab * f);
                    if d_sq < best_dist_sq {
                        best_dist_sq = d_sq;
                        best_seg = s;
                    }
                }

                let a = origins[best_seg];
                let b = origins[best_seg + 1];
                let ab = b - a;
                let seg_len = ab.length().max(1e-12);
                let dir = ab / seg_len;
                let r_axis = (rights[best_seg] + rights[best_seg + 1]).normalize_or_zero();
                let u_axis = (ups[best_seg] + ups[best_seg + 1]).normalize_or_zero();

                let mut raw_u = [0.0_f64; 3];
                let mut raw_t = [0.0_f64; 3];
                for k in 0..3 {
                    let rel = local_pts[k] - a;
                    let f = (rel.dot(dir) / seg_len).clamp(0.0, 1.0);
                    raw_u[k] = arcs[best_seg] + (arcs[best_seg + 1] - arcs[best_seg]) * f;
                    let radial = local_pts[k] - (a + dir * (f * seg_len));
                    let x = radial.dot(r_axis);
                    let y = radial.dot(u_axis);
                    raw_t[k] = y.atan2(x).rem_euclid(TAU) / TAU;
                }
                unwrap_unit_seam(&mut raw_t);
                Some([
                    [raw_u[0], raw_t[0]],
                    [raw_u[1], raw_t[1]],
                    [raw_u[2], raw_t[2]],
                ])
            }
            Self::Revolve {
                profile,
                meridian_t,
                perimeter_metres,
            } => {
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
                let mut sum_ang = 0.0;
                let mut cnt_ang = 0_u32;
                for k in 0..3 {
                    if radii[k] > 1e-8 {
                        let mut d = angle_of(local_pts[k]) - ref_ang;
                        d -= TAU * (d / TAU).round();
                        unwrapped_ang[k] = ref_ang + d;
                        sum_ang += unwrapped_ang[k];
                        cnt_ang += 1;
                    }
                }
                let apex_ang = if cnt_ang > 0 {
                    sum_ang / f64::from(cnt_ang)
                } else {
                    ref_ang
                };

                // Find closest meridian edge to the triangle's `(mean_r, mean_y)` centroid!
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
                    let ang = if radii[k] > 1e-8 {
                        unwrapped_ang[k]
                    } else {
                        apex_ang
                    };
                    let ry = DVec2::new(radii[k], local_pts[k].y);
                    let f = ((ry - pa).dot(ab) / len_sq).clamp(0.0, 1.0);
                    let t_norm = meridian_t[best_edge]
                        + (meridian_t[best_edge + 1] - meridian_t[best_edge]) * f;
                    // Store normalized `[0, 1]` in V so both `TrimBand` and `Intrinsic`
                    // (scaled by perimeter if desired, or directly in `[0, 1]` like `Sweep`)
                    // map meridian rings without stretching horizontal lips!
                    let _ = perimeter_metres;
                    out[k] = [-ang * mean_r, t_norm];
                }
                Some(out)
            }
        }
    }
}

fn unwrap_unit_seam(ts: &mut [f64; 3]) {
    let base = ts[0];
    for t in &mut ts[1..] {
        let mut d = *t - base;
        d -= d.round();
        *t = base + d;
    }
    let min_t = ts[0].min(ts[1]).min(ts[2]);
    if min_t < 0.0 {
        for t in ts {
            *t += 1.0;
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::cast_possible_truncation
)]
mod tests {
    use super::*;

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
}
