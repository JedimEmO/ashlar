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

use crate::retriangulate::{earcut_polygon_2d, signed_area_2d};
use crate::{FaceSource, TriangleMesh};

/// Maximum miter stretch factor on sharp acute corners so hairpin turns stay
/// bounded instead of shooting spikes to infinity.
const MAX_MITER_SCALE: f64 = 2.5;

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

fn initial_normal(tangent: DVec3) -> DVec3 {
    // Anchor local +Y of the profile toward world +Y whenever the spine is not
    // vertical, so horizontal runs (cornices, skirtings, window sills, rails)
    // keep their profile upright without roll.
    let up = if tangent.y.abs() < 0.99 {
        DVec3::Y
    } else {
        DVec3::Z
    };
    // Right-handed frame: local X = right = tangent x up (or normal x binormal = tangent):
    // If local profile [px, py] maps to `origin + right * px + up_ortho * py`,
    // then `right.cross(up_ortho)` points along `+tangent`!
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

    // Double-reflection rotation-minimizing frame transport along segment mid/starts.
    let mut seg_right = Vec::with_capacity(seg_count);
    let mut seg_up = Vec::with_capacity(seg_count);
    let r0 = initial_normal(seg_dirs[0]);
    let u0 = r0.cross(seg_dirs[0]).normalize();
    // Wait: r0 = t0 x Y -> r0 x t0 = (t0 x Y) x t0 = Y - t0*(Y.t0), which points +Y!
    // And r0.cross(u0) = r0 x (r0 x t0) = -t0; u0.cross(r0) = +t0.
    // Let's verify handedness: if point(px, py) = origin + r * px + u * py,
    // around a CCW 2D profile (e.g. (1,0)->(0,1)->(-1,0)->(0,-1)),
    // dP/dt at (1,0) is +u; along +tangent, outward normal is dP/ds x dP/dt = t x u:
    // If r = t x Y and u = r x t (+Y): t x u = t x (r x t) = r! Outward at (+1, 0) is +r!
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

    // If closed, distribute any holistic holonomy twist evenly so the last ring
    // meets ring 0 seamlessly.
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
    // Project along `tangent_ref` onto the miter bisector plane passing through `station.origin`:
    // `(offset + lambda * tangent_ref) . miter_normal == 0`
    let denom = station.tangent_ref.dot(station.miter_normal);
    if denom.abs() > 1e-6 {
        let inv_cos = (1.0 / denom).clamp(-MAX_MITER_SCALE, MAX_MITER_SCALE);
        let lambda = -offset.dot(station.miter_normal) * inv_cos;
        station.origin + offset + station.tangent_ref * lambda
    } else {
        station.origin + offset
    }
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

/// Tessellate a parametric sweep directly into a watertight [`TriangleMesh`]
/// with smooth/creased corner normals (`sharp_angle` degrees) and exact
/// intrinsic `[arc_length_metres, normalized_perimeter]` UVs.
///
/// # Errors
///
/// Returns an error description if the profile or path is degenerate.
pub fn tessellate_sweep(
    profile: &[[f64; 2]],
    path: &[[f64; 3]],
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
    sharp_angle: f64,
) -> Result<TriangleMesh, String> {
    let ring_2d = normalized_ccw_profile(profile)?;
    let (stations, total_len) = build_stations(path, closed)?;
    let p_len = ring_2d.len();

    // Normalized perimeter parameter `t` in `[0, 1]` around the profile,
    // including the closing seam `t = 1.0`.
    let mut perim_cum = Vec::with_capacity(p_len + 1);
    perim_cum.push(0.0);
    let mut perim_total = 0.0;
    for i in 0..p_len {
        let d = ring_2d[(i + 1) % p_len].distance(ring_2d[i]);
        perim_total += d;
        perim_cum.push(perim_total);
    }
    if perim_total <= 1e-12 {
        return Err("sweep profile has zero perimeter".into());
    }
    for v in &mut perim_cum {
        *v /= perim_total;
    }

    let station_count = stations.len();
    let seg_count = station_count - 1;
    let effective_scale_end = if closed { 1.0 } else { scale_end };
    let twist_total_rad = twist_degrees.to_radians();

    // Build welded geometric positions + indices first so `shade_normals` sees
    // exact topological adjacency across rings, profile corners, and end caps!
    let unique_station_count = if closed { seg_count } else { station_count };
    let mut geom_positions = Vec::with_capacity(unique_station_count * p_len);
    for (s_idx, station) in stations.iter().take(unique_station_count).enumerate() {
        let frac = if total_len > 0.0 {
            station.arc_length / total_len
        } else {
            s_idx as f64 / seg_count.max(1) as f64
        };
        let scale = 1.0 + (effective_scale_end - 1.0) * frac;
        let twist = twist_total_rad * frac;
        for &pt in &ring_2d {
            geom_positions.push(place_section_point(station, pt, scale, twist));
        }
    }

    let mut geom_indices: Vec<u32> = Vec::with_capacity(seg_count * p_len * 6 + p_len * 6);
    let mut tri_uvs: Vec<[[f64; 2]; 3]> = Vec::with_capacity(seg_count * p_len * 2 + p_len * 2);

    for s in 0..seg_count {
        let s0_geom = s;
        let s1_geom = if closed { (s + 1) % seg_count } else { s + 1 };
        let arc0 = stations[s].arc_length;
        let arc1 = stations[s + 1].arc_length;
        for j in 0..p_len {
            let j_next = (j + 1) % p_len;
            let v00 = u32::try_from(s0_geom * p_len + j).map_err(|e| e.to_string())?;
            let v01 = u32::try_from(s0_geom * p_len + j_next).map_err(|e| e.to_string())?;
            let v10 = u32::try_from(s1_geom * p_len + j).map_err(|e| e.to_string())?;
            let v11 = u32::try_from(s1_geom * p_len + j_next).map_err(|e| e.to_string())?;
            let t0 = perim_cum[j];
            let t1 = perim_cum[j + 1];

            // Outward winding: with `right = t x up` and `up = right x t`,
            // advancing along `+s` (`v00 -> v10`) crossed with `+j` (`v00 -> v01`)
            // gives `t x up = +right` (outward at j=0 where point = +right)!
            // Let's verify: (p(v10) - p(v00)) is +t; (p(v01) - p(v00)) at (+1, 0) -> (0, +1) is (-right + up).
            // (+t) x (-right + up) = -(t x right) + (t x up) = -(-up) + (+right)?
            // Wait: right = t x Y, up = right x t = (t x Y) x t = +Y!
            // Then t x right = t x (t x Y) = -Y = -up! And t x up = t x Y = +right!
            // So (+t) x (-right + up) = -(-up) + (+right) = +up + right (outward!).
            // Therefore `[v00, v10, v11]` and `[v00, v11, v01]` wind strictly outward!
            geom_indices.extend_from_slice(&[v00, v10, v11, v00, v11, v01]);
            tri_uvs.push([[arc0, t0], [arc1, t0], [arc1, t1]]);
            tri_uvs.push([[arc0, t0], [arc1, t1], [arc0, t1]]);
        }
    }

    if !closed {
        let (_, cap_tris) = earcut_polygon_2d(&ring_2d, &[])
            .ok_or_else(|| "sweep profile could not be triangulated for end caps".to_string())?;
        let mut p_min = DVec2::splat(f64::INFINITY);
        let mut p_max = DVec2::splat(f64::NEG_INFINITY);
        for &p in &ring_2d {
            p_min = p_min.min(p);
            p_max = p_max.max(p);
        }
        let span = (p_max - p_min).max(DVec2::splat(1e-9));
        let cap_uv = |idx: usize, scale: f64| -> [f64; 2] {
            let rel = (ring_2d[idx] - p_min) / span;
            [rel.x * scale, rel.y]
        };

        // `right x up = -tangent`, so CCW `[a, b, c]` in `(right, up)` faces
        // `-tangent` (outward at station 0) and pairs with side half-edge `v01 -> v00`.
        for &[a, b, c] in &cap_tris {
            let va = u32::try_from(a).map_err(|e| e.to_string())?;
            let vb = u32::try_from(b).map_err(|e| e.to_string())?;
            let vc = u32::try_from(c).map_err(|e| e.to_string())?;
            geom_indices.extend_from_slice(&[va, vb, vc]);
            tri_uvs.push([cap_uv(a, 1.0), cap_uv(b, 1.0), cap_uv(c, 1.0)]);
        }

        // End cap at last station faces `+tangent`: reverse CCW `[a, c, b]` to
        // pair with side half-edge `v10 -> v11`.
        let base = (unique_station_count - 1) * p_len;
        for &[a, b, c] in &cap_tris {
            let va = u32::try_from(base + a).map_err(|e| e.to_string())?;
            let vb = u32::try_from(base + b).map_err(|e| e.to_string())?;
            let vc = u32::try_from(base + c).map_err(|e| e.to_string())?;
            geom_indices.extend_from_slice(&[va, vc, vb]);
            tri_uvs.push([
                cap_uv(a, effective_scale_end),
                cap_uv(c, effective_scale_end),
                cap_uv(b, effective_scale_end),
            ]);
        }
    }

    let normals = crate::shade_normals(&geom_positions, &geom_indices, sharp_angle)
        .ok_or_else(|| "sweep generated a degenerate triangle".to_string())?;

    let mut mesh = TriangleMesh::default();
    for (face, tri) in geom_indices.as_chunks::<3>().0.iter().enumerate() {
        let pts = tri.map(|idx| geom_positions[idx as usize]);
        mesh.push_triangle(pts, normals[face], tri_uvs[face], FaceSource::BODY);
    }
    mesh.weld(crate::WELD_TOLERANCE);
    Ok(mesh)
}

/// Decompose a sweep into convex 6-vertex triangular prism point sets so a
/// solid kernel (such as Manifold) can union them via `hull_pts` + `batch_union`
/// for arbitrary CSG boolean operations without requiring direct mesh import.
///
/// # Errors
///
/// Returns an error description if the profile or path is degenerate.
pub fn sweep_prism_hulls(
    profile: &[[f64; 2]],
    path: &[[f64; 3]],
    closed: bool,
    scale_end: f64,
    twist_degrees: f64,
) -> Result<Vec<Vec<[f64; 3]>>, String> {
    let ring_2d = normalized_ccw_profile(profile)?;
    let (_, cap_tris) = earcut_polygon_2d(&ring_2d, &[])
        .ok_or_else(|| "sweep profile could not be triangulated".to_string())?;
    let (stations, total_len) = build_stations(path, closed)?;
    let p_len = ring_2d.len();
    let seg_count = stations.len() - 1;
    let unique_station_count = if closed { seg_count } else { stations.len() };
    let effective_scale_end = if closed { 1.0 } else { scale_end };
    let twist_total_rad = twist_degrees.to_radians();

    let mut rings: Vec<Vec<[f64; 3]>> = Vec::with_capacity(unique_station_count);
    for (s_idx, station) in stations.iter().take(unique_station_count).enumerate() {
        let frac = if total_len > 0.0 {
            station.arc_length / total_len
        } else {
            s_idx as f64 / seg_count.max(1) as f64
        };
        let scale = 1.0 + (effective_scale_end - 1.0) * frac;
        let twist = twist_total_rad * frac;
        let ring: Vec<[f64; 3]> = ring_2d
            .iter()
            .map(|&pt| place_section_point(station, pt, scale, twist).to_array())
            .collect();
        debug_assert_eq!(ring.len(), p_len);
        rings.push(ring);
    }

    let mut hulls = Vec::with_capacity(seg_count * cap_tris.len());
    for s in 0..seg_count {
        let r0 = &rings[s];
        let r1 = &rings[if closed { (s + 1) % seg_count } else { s + 1 }];
        for &[a, b, c] in &cap_tris {
            hulls.push(vec![r0[a], r0[b], r0[c], r1[a], r1[b], r1[c]]);
        }
    }
    Ok(hulls)
}

#[cfg(test)]
#[allow(clippy::float_cmp, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn mitered_frame_sweep_is_watertight_and_carries_arc_length_uvs() {
        let profile = [[0.0, 0.0], [0.1, 0.0], [0.1, 0.05], [0.0, 0.05]];
        let path = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 3.0, 0.0],
            [0.0, 3.0, 0.0],
        ];
        let mut closed_mesh =
            tessellate_sweep(&profile, &path, true, 1.0, 0.0, 45.0).expect("closed sweep");
        closed_mesh.unweld();
        // Check closed manifoldness: every edge appears twice in opposite directions.
        let mut edges = std::collections::BTreeMap::new();
        let key = |p: DVec3| p.to_array().map(|v| if v == 0.0 { 0 } else { v.to_bits() });
        for tri in closed_mesh.positions.as_chunks::<3>().0 {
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
            "closed sweep must be 100% watertight and outward wound"
        );
        // Max U equals perimeter of rectangle path (2 + 3 + 2 + 3 = 10 m).
        let max_u = closed_mesh
            .uvs
            .iter()
            .map(|uv| uv[0])
            .fold(0.0_f64, f64::max);
        assert!((max_u - 10.0).abs() < 1e-9, "max_u = {max_u}");
    }
}
