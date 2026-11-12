//! Coplanar polygon extraction, 2D hole-bridged earcut retriangulation,
//! constrained Lawson Delaunay edge flipping, and opposite-face abutment culling.
//!
//! Boolean operations in solid kernels split flat walls and slabs with cutouts
//! into long, narrow fan triangles whose interior angles often fall below a
//! degree. Those slivers degrade GPU quad occupancy, `MikkTSpace` tangent frames,
//! and vertex-baked ambient occlusion.
//!
//! [`retriangulate_coplanar`] groups adjacent coplanar triangles that share one
//! [`FaceSource`], preserves their exact outer and hole boundary half-edges so
//! adjacent faces never see a T-junction or lose manifoldness, drops strictly
//! interior Steiner vertices, retriangulates each planar region with a
//! fat-angle earcut, and flips interior diagonals to maximize minimum triangle
//! angles.
#![allow(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::cast_precision_loss,
    reason = "computational geometry coordinates, triangles and half-edges"
)]

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::{DVec2, DVec3};

use crate::{FaceSource, MergedGroup, TriangleMesh};

/// Minimum signed area for a 2D contour or triangle to count as non-degenerate.
const AREA_EPSILON: f64 = 1e-12;

/// Signed area of a 2D simple polygon (positive when counter-clockwise).
#[must_use]
pub fn signed_area_2d(ring: &[DVec2]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let mut twice_area = 0.0;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        twice_area += a.x * b.y - b.x * a.y;
    }
    twice_area * 0.5
}

fn cross_2d(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn point_in_triangle_2d(p: DVec2, a: DVec2, b: DVec2, c: DVec2) -> bool {
    let c0 = cross_2d(a, b, p);
    let c1 = cross_2d(b, c, p);
    let c2 = cross_2d(c, a, p);
    c0 >= -1e-11 && c1 >= -1e-11 && c2 >= -1e-11
}

/// Whether `point` lies strictly inside `polygon` (even-odd ray cast).
#[must_use]
pub fn point_in_polygon_2d(point: DVec2, polygon: &[DVec2]) -> bool {
    let mut inside = false;
    let n = polygon.len();
    for i in 0..n {
        let a = polygon[i];
        let b = polygon[(i + 1) % n];
        if ((a.y > point.y) != (b.y > point.y))
            && (point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x)
        {
            inside = !inside;
        }
    }
    inside
}

fn min_triangle_angle_2d(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    let ab = (b - a).length();
    let bc = (c - b).length();
    let ca = (a - c).length();
    if ab <= 1e-13 || bc <= 1e-13 || ca <= 1e-13 {
        return 0.0;
    }
    let cos_a = ((ab * ab + ca * ca - bc * bc) / (2.0 * ab * ca)).clamp(-1.0, 1.0);
    let cos_b = ((ab * ab + bc * bc - ca * ca) / (2.0 * ab * bc)).clamp(-1.0, 1.0);
    let cos_c = ((bc * bc + ca * ca - ab * ab) / (2.0 * bc * ca)).clamp(-1.0, 1.0);
    // Larger cosine means smaller angle in [0, pi]; return minimum angle in radians.
    cos_a.max(cos_b).max(cos_c).acos()
}

/// Triangulate a 2D outer contour with optional interior holes into indexed
/// counter-clockwise triangles.
///
/// Returns `(combined_vertices, triangles)` where indices address
/// `combined_vertices`, or `None` if a contour is degenerate or cannot be
/// bridged cleanly.
#[must_use]
pub fn earcut_polygon_2d(
    outer: &[DVec2],
    holes: &[Vec<DVec2>],
) -> Option<(Vec<DVec2>, Vec<[usize; 3]>)> {
    let (_, triangles, vertices) = earcut_indexed_2d(
        outer,
        &(0..outer.len()).collect::<Vec<_>>(),
        holes,
        &holes
            .iter()
            .scan(outer.len(), |offset, h| {
                let start = *offset;
                *offset += h.len();
                Some((start..start + h.len()).collect::<Vec<_>>())
            })
            .collect::<Vec<_>>(),
    )?;
    Some((vertices, triangles))
}

/// Indexed 2D earcut carrying caller payload IDs alongside every vertex so
/// boundary vertex indices survive hole bridging without position matching.
fn earcut_indexed_2d(
    outer_pts: &[DVec2],
    outer_ids: &[usize],
    hole_pts: &[Vec<DVec2>],
    hole_ids: &[Vec<usize>],
) -> Option<(Vec<usize>, Vec<[usize; 3]>, Vec<DVec2>)> {
    if outer_pts.len() < 3 || outer_pts.len() != outer_ids.len() {
        return None;
    }
    let mut poly_pts = outer_pts.to_vec();
    let mut poly_ids = outer_ids.to_vec();
    if signed_area_2d(&poly_pts) < 0.0 {
        poly_pts.reverse();
        poly_ids.reverse();
    }
    if signed_area_2d(&poly_pts) <= AREA_EPSILON {
        return None;
    }

    let mut prepared_holes: Vec<(f64, usize, Vec<DVec2>, Vec<usize>)> =
        Vec::with_capacity(hole_pts.len());
    for (pts, ids) in hole_pts.iter().zip(hole_ids) {
        if pts.len() < 3 || pts.len() != ids.len() {
            return None;
        }
        let mut h_pts = pts.clone();
        let mut h_ids = ids.clone();
        if signed_area_2d(&h_pts) > 0.0 {
            h_pts.reverse();
            h_ids.reverse();
        }
        if -signed_area_2d(&h_pts) <= AREA_EPSILON {
            return None;
        }
        let mut rightmost = 0;
        for i in 1..h_pts.len() {
            if h_pts[i].x > h_pts[rightmost].x
                || ((h_pts[i].x - h_pts[rightmost].x).abs() < 1e-12
                    && h_pts[i].y < h_pts[rightmost].y)
            {
                rightmost = i;
            }
        }
        prepared_holes.push((h_pts[rightmost].x, rightmost, h_pts, h_ids));
    }
    // Bridge rightmost holes first so no later hole blocks an earlier bridge.
    prepared_holes.sort_by(|a, b| b.0.total_cmp(&a.0));

    for (_, rightmost, h_pts, h_ids) in prepared_holes {
        let bridge_target = find_hole_bridge(h_pts[rightmost], &poly_pts)?;
        let mut merged_pts = Vec::with_capacity(poly_pts.len() + h_pts.len() + 2);
        let mut merged_ids = Vec::with_capacity(poly_ids.len() + h_ids.len() + 2);
        merged_pts.extend_from_slice(&poly_pts[..=bridge_target]);
        merged_ids.extend_from_slice(&poly_ids[..=bridge_target]);
        for step in 0..=h_pts.len() {
            let idx = (rightmost + step) % h_pts.len();
            merged_pts.push(h_pts[idx]);
            merged_ids.push(h_ids[idx]);
        }
        merged_pts.push(poly_pts[bridge_target]);
        merged_ids.push(poly_ids[bridge_target]);
        if bridge_target + 1 < poly_pts.len() {
            merged_pts.extend_from_slice(&poly_pts[bridge_target + 1..]);
            merged_ids.extend_from_slice(&poly_ids[bridge_target + 1..]);
        }
        poly_pts = merged_pts;
        poly_ids = merged_ids;
    }

    let mut all_pts =
        Vec::with_capacity(outer_pts.len() + hole_pts.iter().map(Vec::len).sum::<usize>());
    let mut id_to_local: HashMap<usize, usize> = HashMap::new();
    let mut ring: Vec<usize> = Vec::with_capacity(poly_pts.len());
    for (&pt, &id) in poly_pts.iter().zip(&poly_ids) {
        let local = *id_to_local.entry(id).or_insert_with(|| {
            let idx = all_pts.len();
            all_pts.push(pt);
            idx
        });
        ring.push(local);
    }
    let mut local_to_id = vec![0usize; all_pts.len()];
    for (id, local) in id_to_local {
        local_to_id[local] = id;
    }

    let mut triangles = Vec::with_capacity(ring.len().saturating_sub(2));
    let mut guard = ring.len() * ring.len() + 16;
    while ring.len() > 3 {
        if guard == 0 {
            return None;
        }
        guard -= 1;

        // Drop consecutive duplicate vertices produced when a bridge collapses.
        let mut cleaned = false;
        for i in 0..ring.len() {
            if ring[i] == ring[(i + 1) % ring.len()] {
                ring.remove(i);
                cleaned = true;
                break;
            }
        }
        if cleaned {
            continue;
        }
        if ring.len() <= 3 {
            break;
        }

        let n = ring.len();
        let mut best_ear: Option<(usize, f64)> = None;
        for i in 0..n {
            let prev = ring[(i + n - 1) % n];
            let curr = ring[i];
            let next = ring[(i + 1) % n];
            if prev == curr || curr == next || prev == next {
                continue;
            }
            let a = all_pts[prev];
            let b = all_pts[curr];
            let c = all_pts[next];
            let area2 = cross_2d(a, b, c);
            if area2 <= AREA_EPSILON {
                continue;
            }
            let mut contains_other = false;
            for &other in &ring {
                if other == prev || other == curr || other == next {
                    continue;
                }
                let p = all_pts[other];
                if (p - a).length_squared() < 1e-20
                    || (p - b).length_squared() < 1e-20
                    || (p - c).length_squared() < 1e-20
                {
                    continue;
                }
                if point_in_triangle_2d(p, a, b, c) {
                    contains_other = true;
                    break;
                }
            }
            if contains_other {
                continue;
            }
            let score = min_triangle_angle_2d(a, b, c);
            if best_ear.is_none_or(|(_, best)| score > best) {
                best_ear = Some((i, score));
            }
        }

        if let Some((ear_idx, _)) = best_ear {
            let prev = ring[(ear_idx + n - 1) % n];
            let curr = ring[ear_idx];
            let next = ring[(ear_idx + 1) % n];
            triangles.push([prev, curr, next]);
            ring.remove(ear_idx);
        } else {
            return None;
        }
    }

    if ring.len() == 3 && ring[0] != ring[1] && ring[1] != ring[2] && ring[0] != ring[2] {
        let a = all_pts[ring[0]];
        let b = all_pts[ring[1]];
        let c = all_pts[ring[2]];
        if cross_2d(a, b, c) > AREA_EPSILON {
            triangles.push([ring[0], ring[1], ring[2]]);
        }
    }

    if triangles.is_empty() {
        return None;
    }
    lawson_flip_2d(&all_pts, &mut triangles);
    Some((local_to_id, triangles, all_pts))
}

/// David Eberly's horizontal ray-visibility bridge from a hole's rightmost
/// vertex `m` to a visible vertex of `outer`.
fn find_hole_bridge(m: DVec2, outer: &[DVec2]) -> Option<usize> {
    let n = outer.len();
    let mut best_x = f64::INFINITY;
    let mut hit_edge: Option<usize> = None;

    for i in 0..n {
        let p = outer[i];
        let q = outer[(i + 1) % n];
        if (p - m).length_squared() < 1e-20 {
            return Some(i);
        }
        // Horizontal ray +X from `m` intersecting segment `p -> q`.
        if (p.y > m.y) != (q.y > m.y) {
            let x = p.x + (m.y - p.y) * (q.x - p.x) / (q.y - p.y);
            if x >= m.x - 1e-12 && x < best_x {
                // Only enter outer interior: edge must go upward (`q.y > p.y`) for CCW outer.
                if q.y > p.y {
                    best_x = x;
                    hit_edge = Some(i);
                }
            }
        }
    }

    let edge = hit_edge?;
    let p0 = outer[edge];
    let p1 = outer[(edge + 1) % n];
    let candidate = if p0.x >= p1.x { edge } else { (edge + 1) % n };
    let v_pos = outer[candidate];
    let hit_point = DVec2::new(best_x, m.y);
    if (v_pos - hit_point).length_squared() < 1e-20 {
        return Some(candidate);
    }

    // Check reflex vertices inside search triangle (m, hit_point, v_pos);
    // if any exist, pick the one minimizing angle with +X so bridge is clear.
    let (tri_a, tri_b, tri_c) = if cross_2d(m, hit_point, v_pos) > 0.0 {
        (m, hit_point, v_pos)
    } else {
        (m, v_pos, hit_point)
    };
    if cross_2d(tri_a, tri_b, tri_c).abs() <= AREA_EPSILON {
        return Some(candidate);
    }

    let mut best_vertex = candidate;
    let mut best_tan = f64::INFINITY;
    let mut best_dist = f64::INFINITY;
    for i in 0..n {
        let prev = outer[(i + n - 1) % n];
        let curr = outer[i];
        let next = outer[(i + 1) % n];
        // Reflex vertex in CCW outer ring has cross_2d <= 0.
        if cross_2d(prev, curr, next) > 1e-12 {
            continue;
        }
        if curr.x < m.x - 1e-12 || (curr - v_pos).length_squared() < 1e-20 {
            continue;
        }
        if point_in_triangle_2d(curr, tri_a, tri_b, tri_c) {
            let dx = (curr.x - m.x).max(1e-15);
            let tan = (curr.y - m.y).abs() / dx;
            let dist = (curr - m).length_squared();
            if tan < best_tan - 1e-12 || ((tan - best_tan).abs() <= 1e-12 && dist < best_dist) {
                best_tan = tan;
                best_dist = dist;
                best_vertex = i;
            }
        }
    }
    Some(best_vertex)
}

/// Flip interior diagonals of a 2D triangulation whenever doing so strictly
/// increases the minimum interior angle of the two adjacent triangles.
fn lawson_flip_2d(pts: &[DVec2], triangles: &mut [[usize; 3]]) {
    if triangles.len() < 2 {
        return;
    }
    let max_passes = triangles.len().min(16);
    for _ in 0..max_passes {
        let mut edge_map: HashMap<(usize, usize), (usize, usize)> =
            HashMap::with_capacity(triangles.len() * 3);
        for (t_idx, tri) in triangles.iter().enumerate() {
            for e in 0..3 {
                edge_map.insert((tri[e], tri[(e + 1) % 3]), (t_idx, (e + 2) % 3));
            }
        }
        let mut flipped_any = false;
        let mut locked_tris = vec![false; triangles.len()];
        for (&(u, v), &(t1, opp1_slot)) in &edge_map {
            if u >= v {
                continue;
            }
            let Some(&(t2, opp2_slot)) = edge_map.get(&(v, u)) else {
                continue;
            };
            if locked_tris[t1] || locked_tris[t2] {
                continue;
            }
            let c = triangles[t1][opp1_slot];
            let d = triangles[t2][opp2_slot];
            if c == d || edge_map.contains_key(&(c, d)) || edge_map.contains_key(&(d, c)) {
                continue;
            }
            let pa = pts[u];
            let pb = pts[v];
            let pc = pts[c];
            let pd = pts[d];
            // Quad (u, d, v, c) must be strictly convex to flip (u, v) -> (d, c).
            if cross_2d(pc, pd, pb) <= AREA_EPSILON || cross_2d(pd, pc, pa) <= AREA_EPSILON {
                continue;
            }
            let before = min_triangle_angle_2d(pa, pb, pc).min(min_triangle_angle_2d(pb, pa, pd));
            let after = min_triangle_angle_2d(pc, pd, pb).min(min_triangle_angle_2d(pd, pc, pa));
            if after > before + 1e-5 {
                triangles[t1] = [c, d, v];
                triangles[t2] = [d, c, u];
                locked_tris[t1] = true;
                locked_tris[t2] = true;
                flipped_any = true;
            }
        }
        if !flipped_any {
            break;
        }
    }
}

fn tangent_basis(normal: DVec3) -> (DVec3, DVec3) {
    let helper = if normal.y.abs() < 0.9 {
        DVec3::Y
    } else {
        DVec3::X
    };
    let u = helper.cross(normal).normalize();
    let v = normal.cross(u).normalize();
    (u, v)
}

/// Merge adjacent coplanar triangles sharing one source tag `S` into planar
/// polygons, retriangulate them with hole-bridged fat-angle earcut + Lawson
/// Delaunay edge flips, and drop strictly interior Steiner vertices while
/// preserving every boundary half-edge for guaranteed 2-manifold watertightness.
#[must_use]
pub fn retriangulate_coplanar<S: Copy + Eq>(
    positions: &[DVec3],
    indices: &[u32],
    sources: &[S],
) -> (Vec<DVec3>, Vec<u32>, Vec<S>) {
    let tri_count = indices.len() / 3;
    if tri_count < 3 || sources.len() != tri_count {
        return (positions.to_vec(), indices.to_vec(), sources.to_vec());
    }

    let mut normals = Vec::with_capacity(tri_count);
    for tri in indices.as_chunks::<3>().0 {
        let a = positions[tri[0] as usize];
        let b = positions[tri[1] as usize];
        let c = positions[tri[2] as usize];
        let Some(n) = (b - a).cross(c - a).try_normalize() else {
            return (positions.to_vec(), indices.to_vec(), sources.to_vec());
        };
        normals.push(n);
    }

    // Build manifold undirected edge adjacency.
    let mut edge_tris: HashMap<(u32, u32), Vec<usize>> = HashMap::with_capacity(tri_count * 2);
    for (t, tri) in indices.as_chunks::<3>().0.iter().enumerate() {
        for e in 0..3 {
            let u = tri[e];
            let v = tri[(e + 1) % 3];
            edge_tris.entry((u.min(v), u.max(v))).or_default().push(t);
        }
    }

    let mut visited = vec![false; tri_count];
    let mut new_indices = Vec::with_capacity(indices.len());
    let mut new_sources = Vec::with_capacity(sources.len());

    for seed in 0..tri_count {
        if visited[seed] {
            continue;
        }
        visited[seed] = true;
        let seed_normal = normals[seed];
        let seed_source = sources[seed];
        let seed_origin = positions[indices[seed * 3] as usize];
        let mut region = vec![seed];
        let mut queue = vec![seed];

        while let Some(curr) = queue.pop() {
            let tri = &indices[curr * 3..curr * 3 + 3];
            for e in 0..3 {
                let key = (tri[e].min(tri[(e + 1) % 3]), tri[e].max(tri[(e + 1) % 3]));
                let Some(sharing) = edge_tris.get(&key) else {
                    continue;
                };
                if sharing.len() != 2 {
                    continue;
                }
                let next = if sharing[0] == curr {
                    sharing[1]
                } else {
                    sharing[0]
                };
                if visited[next] || sources[next] != seed_source {
                    continue;
                }
                if normals[next].dot(seed_normal) < 1.0 - 1e-11 {
                    continue;
                }
                let next_tri = &indices[next * 3..next * 3 + 3];
                let coplanar = next_tri.iter().all(|&vi| {
                    (positions[vi as usize] - seed_origin)
                        .dot(seed_normal)
                        .abs()
                        < 1e-8
                });
                if coplanar {
                    visited[next] = true;
                    region.push(next);
                    queue.push(next);
                }
            }
        }

        if region.len() < 2 {
            for &t in &region {
                new_indices.extend_from_slice(&indices[t * 3..t * 3 + 3]);
                new_sources.push(seed_source);
            }
            continue;
        }

        let in_region: HashSet<usize> = region.iter().copied().collect();
        if let Some(replaced) = retriangulate_region(
            positions,
            indices,
            &region,
            &in_region,
            &edge_tris,
            seed_normal,
        ) {
            for tri in replaced {
                new_indices.extend_from_slice(&tri);
                new_sources.push(seed_source);
            }
        } else {
            for &t in &region {
                new_indices.extend_from_slice(&indices[t * 3..t * 3 + 3]);
                new_sources.push(seed_source);
            }
        }
    }

    // Compact any dropped strictly-interior Steiner vertices.
    let mut remap = vec![u32::MAX; positions.len()];
    let mut compact_positions = Vec::with_capacity(positions.len());
    for idx in &mut new_indices {
        let slot = &mut remap[*idx as usize];
        if *slot == u32::MAX {
            *slot = u32::try_from(compact_positions.len()).expect("vertex count fits u32");
            compact_positions.push(positions[*idx as usize]);
        }
        *idx = *slot;
    }

    (compact_positions, new_indices, new_sources)
}

fn retriangulate_region(
    positions: &[DVec3],
    indices: &[u32],
    region: &[usize],
    in_region: &HashSet<usize>,
    edge_tris: &HashMap<(u32, u32), Vec<usize>>,
    normal: DVec3,
) -> Option<Vec<[u32; 3]>> {
    let mut half_edges: BTreeMap<(u32, u32), i32> = BTreeMap::new();
    let mut original_area = 0.0;
    let origin = positions[indices[region[0] * 3] as usize];
    for &t in region {
        let tri = [indices[t * 3], indices[t * 3 + 1], indices[t * 3 + 2]];
        let a = positions[tri[0] as usize];
        let b = positions[tri[1] as usize];
        let c = positions[tri[2] as usize];
        original_area += (b - a).cross(c - a).dot(normal) * 0.5;
        for e in 0..3 {
            let u = tri[e];
            let v = tri[(e + 1) % 3];
            if let Some(opp) = half_edges.get_mut(&(v, u))
                && *opp > 0
            {
                *opp -= 1;
                if *opp == 0 {
                    half_edges.remove(&(v, u));
                }
            } else {
                *half_edges.entry((u, v)).or_insert(0) += 1;
            }
        }
    }

    if original_area <= AREA_EPSILON {
        return None;
    }

    // Every boundary vertex must have out-degree 1 and in-degree 1 for simple loops.
    let mut next_of: BTreeMap<u32, u32> = BTreeMap::new();
    let mut in_deg: BTreeMap<u32, u32> = BTreeMap::new();
    for (&(u, v), &count) in &half_edges {
        if count != 1 || next_of.contains_key(&u) {
            return None;
        }
        next_of.insert(u, v);
        *in_deg.entry(v).or_insert(0) += 1;
    }
    if next_of.is_empty() || next_of.keys().any(|u| in_deg.get(u) != Some(&1)) {
        return None;
    }

    let (tangent_u, tangent_v) = tangent_basis(normal);
    let project = |v_idx: u32| -> DVec2 {
        let d = positions[v_idx as usize] - origin;
        DVec2::new(d.dot(tangent_u), d.dot(tangent_v))
    };

    let mut seen_verts: HashSet<u32> = HashSet::new();
    let mut outers: Vec<(Vec<DVec2>, Vec<usize>)> = Vec::new();
    let mut holes: Vec<(Vec<DVec2>, Vec<usize>)> = Vec::new();

    for &start in next_of.keys() {
        if !seen_verts.insert(start) {
            continue;
        }
        let mut ring_ids = vec![start as usize];
        let mut ring_pts = vec![project(start)];
        let mut curr = next_of[&start];
        while curr != start {
            if !seen_verts.insert(curr) {
                return None;
            }
            ring_ids.push(curr as usize);
            ring_pts.push(project(curr));
            curr = *next_of.get(&curr)?;
        }
        if ring_ids.len() < 3 {
            return None;
        }
        let area = signed_area_2d(&ring_pts);
        if area > AREA_EPSILON {
            outers.push((ring_pts, ring_ids));
        } else if area < -AREA_EPSILON {
            holes.push((ring_pts, ring_ids));
        } else {
            return None;
        }
    }

    if outers.is_empty() {
        return None;
    }

    // Assign each hole to the smallest-area outer contour containing hole[0].
    let mut outer_holes: Vec<(Vec<Vec<DVec2>>, Vec<Vec<usize>>)> =
        vec![(Vec::new(), Vec::new()); outers.len()];
    let outer_areas: Vec<f64> = outers.iter().map(|(pts, _)| signed_area_2d(pts)).collect();
    for (h_pts, h_ids) in holes {
        let sample = h_pts[0];
        let mut best_outer: Option<(usize, f64)> = None;
        for (o_idx, (o_pts, _)) in outers.iter().enumerate() {
            if point_in_polygon_2d(sample, o_pts) {
                let area = outer_areas[o_idx];
                if best_outer.is_none_or(|(_, best)| area < best) {
                    best_outer = Some((o_idx, area));
                }
            }
        }
        let (o_idx, _) = best_outer?;
        outer_holes[o_idx].0.push(h_pts);
        outer_holes[o_idx].1.push(h_ids);
    }

    let mut output_tris: Vec<[u32; 3]> = Vec::new();
    let mut output_area = 0.0;
    for ((o_pts, o_ids), (h_pts, h_ids)) in outers.into_iter().zip(outer_holes) {
        let (local_to_mesh, tris, _) = earcut_indexed_2d(&o_pts, &o_ids, &h_pts, &h_ids)?;
        for [a, b, c] in tris {
            let va = u32::try_from(local_to_mesh[a]).ok()?;
            let vb = u32::try_from(local_to_mesh[b]).ok()?;
            let vc = u32::try_from(local_to_mesh[c]).ok()?;
            let pa = positions[va as usize];
            let pb = positions[vb as usize];
            let pc = positions[vc as usize];
            let cross = (pb - pa).cross(pc - pa);
            let tri_n = cross.try_normalize()?;
            if tri_n.dot(normal) < 0.9999 {
                return None;
            }
            output_area += cross.dot(normal) * 0.5;
            output_tris.push([va, vb, vc]);
        }
    }

    if (output_area - original_area).abs() > 1e-6 * original_area.max(1.0) {
        return None;
    }

    // Strict 2-manifold topology verification:
    // 1. Outgoing boundary half-edges of `output_tris` must equal `half_edges` bit-for-bit.
    // 2. Every interior edge `(u, v)` of `output_tris` must pair once with `(v, u)`
    //    and must not collide with any edge belonging to a triangle outside `region`.
    let mut out_half: BTreeMap<(u32, u32), i32> = BTreeMap::new();
    let mut all_out_edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for &[va, vb, vc] in &output_tris {
        if va == vb || vb == vc || vc == va {
            return None;
        }
        for (u, v) in [(va, vb), (vb, vc), (vc, va)] {
            if *all_out_edges.entry((u, v)).or_insert(0) > 0 {
                return None;
            }
            *all_out_edges.entry((u, v)).or_insert(0) += 1;
            if let Some(opp) = out_half.get_mut(&(v, u))
                && *opp > 0
            {
                *opp -= 1;
                if *opp == 0 {
                    out_half.remove(&(v, u));
                }
            } else {
                *out_half.entry((u, v)).or_insert(0) += 1;
            }
        }
    }
    if out_half != half_edges {
        return None;
    }
    for &(u, v) in all_out_edges.keys() {
        if out_half.contains_key(&(u, v)) {
            continue;
        }
        // Interior diagonal: must not exist on any triangle outside `region`.
        let key = (u.min(v), u.max(v));
        if let Some(sharing) = edge_tris.get(&key)
            && sharing.iter().any(|t| !in_region.contains(t))
        {
            return None;
        }
    }

    Some(output_tris)
}

/// Clip convex/simple 2D polygon `subject` against half-plane `(edge_b - edge_a) x (p - edge_a) >= 0`.
fn clip_half_plane_2d(subject: &[DVec2], edge_a: DVec2, edge_b: DVec2) -> Vec<DVec2> {
    if subject.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(subject.len() + 1);
    let mut prev = *subject.last().expect("non-empty");
    let mut prev_dist = cross_2d(edge_a, edge_b, prev);
    for &curr in subject {
        let curr_dist = cross_2d(edge_a, edge_b, curr);
        if curr_dist >= -1e-9 {
            if prev_dist < -1e-9 {
                let t = prev_dist / (prev_dist - curr_dist);
                out.push(prev.lerp(curr, t));
            }
            out.push(curr);
        } else if prev_dist >= -1e-9 {
            let t = prev_dist / (prev_dist - curr_dist);
            out.push(prev.lerp(curr, t));
        }
        prev = curr;
        prev_dist = curr_dist;
    }
    out
}

/// Overlap area of two 2D counter-clockwise triangles.
fn triangle_overlap_area_2d(tri_a: [DVec2; 3], tri_b: [DVec2; 3]) -> f64 {
    let mut poly = tri_a.to_vec();
    if signed_area_2d(&poly) < 0.0 {
        poly.reverse();
    }
    let mut clip = tri_b;
    if signed_area_2d(&clip) < 0.0 {
        clip.swap(1, 2);
    }
    for e in 0..3 {
        poly = clip_half_plane_2d(&poly, clip[e], clip[(e + 1) % 3]);
        if poly.len() < 3 {
            return 0.0;
        }
    }
    signed_area_2d(&poly).max(0.0)
}

/// Cull hidden internal coplanar abutment triangles (`n_a ≈ -n_b` within
/// `distance_tolerance` metres, 100% covered by opposite-facing triangles of
/// another group or batch) across `groups`. Returns the number of culled
/// triangles.
pub fn cull_coplanar_abutments(groups: &mut [MergedGroup], distance_tolerance: f64) -> usize {
    struct Entry {
        group_idx: usize,
        batch_idx: usize,
        face_idx: usize,
        points: [DVec3; 3],
        normal: DVec3,
        area: f64,
        min: DVec3,
        max: DVec3,
    }

    let mut entries = Vec::new();
    for (g_idx, group) in groups.iter().enumerate() {
        for (b_idx, batch) in group.batches.iter().enumerate() {
            for (f_idx, points) in batch.mesh.triangles().enumerate() {
                let cross = (points[1] - points[0]).cross(points[2] - points[0]);
                let len = cross.length();
                if len <= 1e-12 {
                    continue;
                }
                let normal = cross / len;
                let min = points[0].min(points[1]).min(points[2]);
                let max = points[0].max(points[1]).max(points[2]);
                entries.push(Entry {
                    group_idx: g_idx,
                    batch_idx: b_idx,
                    face_idx: f_idx,
                    points,
                    normal,
                    area: len * 0.5,
                    min,
                    max,
                });
            }
        }
    }
    if entries.len() < 2 {
        return 0;
    }

    // Spatial grid bucketed at 2 m cells for O(N) broadphase.
    let cell_size = 2.0_f64;
    let mut buckets: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
    let cell_coord = |v: f64| -> i32 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "bounded building cell coordinates"
        )]
        {
            (v / cell_size).floor() as i32
        }
    };
    for (idx, entry) in entries.iter().enumerate() {
        let lo = (entry.min - DVec3::splat(distance_tolerance))
            .to_array()
            .map(cell_coord);
        let hi = (entry.max + DVec3::splat(distance_tolerance))
            .to_array()
            .map(cell_coord);
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    buckets.entry([x, y, z]).or_default().push(idx);
                }
            }
        }
    }

    let mut drop_flags: HashMap<(usize, usize), Vec<bool>> = HashMap::new();
    let mut culled = 0usize;
    let mut seen_candidates: Vec<usize> = Vec::new();

    for (idx_a, a) in entries.iter().enumerate() {
        seen_candidates.clear();
        let lo = (a.min - DVec3::splat(distance_tolerance))
            .to_array()
            .map(cell_coord);
        let hi = (a.max + DVec3::splat(distance_tolerance))
            .to_array()
            .map(cell_coord);
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if let Some(list) = buckets.get(&[x, y, z]) {
                        seen_candidates.extend_from_slice(list);
                    }
                }
            }
        }
        seen_candidates.sort_unstable();
        seen_candidates.dedup();

        let (tu, tv) = tangent_basis(a.normal);
        let origin = a.points[0];
        let proj = |p: DVec3| DVec2::new((p - origin).dot(tu), (p - origin).dot(tv));
        let tri_a_2d = a.points.map(proj);

        let mut covered_area = 0.0;
        for &idx_b in &seen_candidates {
            if idx_b == idx_a {
                continue;
            }
            let b = &entries[idx_b];
            // Only cull across distinct groups or batches (never inside a single closed shell).
            if (a.group_idx, a.batch_idx) == (b.group_idx, b.batch_idx) {
                continue;
            }
            if a.normal.dot(b.normal) > -0.9995 {
                continue;
            }
            if (a.min.x > b.max.x + distance_tolerance)
                || (a.max.x < b.min.x - distance_tolerance)
                || (a.min.y > b.max.y + distance_tolerance)
                || (a.max.y < b.min.y - distance_tolerance)
                || (a.min.z > b.max.z + distance_tolerance)
                || (a.max.z < b.min.z - distance_tolerance)
            {
                continue;
            }
            if b.points
                .iter()
                .any(|&p| (p - origin).dot(a.normal).abs() > distance_tolerance)
            {
                continue;
            }
            covered_area += triangle_overlap_area_2d(tri_a_2d, b.points.map(proj));
            if covered_area >= a.area * 0.999 {
                break;
            }
        }

        if covered_area >= a.area * 0.999 {
            let flags = drop_flags
                .entry((a.group_idx, a.batch_idx))
                .or_insert_with(|| {
                    vec![
                        false;
                        groups[a.group_idx].batches[a.batch_idx]
                            .mesh
                            .triangle_count()
                    ]
                });
            flags[a.face_idx] = true;
            culled += 1;
        }
    }

    for ((g_idx, b_idx), flags) in drop_flags {
        let old = &groups[g_idx].batches[b_idx].mesh;
        let mut rebuilt = TriangleMesh::default();
        for (face, corners) in old.corners().enumerate() {
            if flags.get(face).copied().unwrap_or(false) {
                continue;
            }
            rebuilt.push_triangle(
                corners.map(|i| old.positions[i]),
                corners.map(|i| old.normals[i]),
                corners.map(|i| old.uvs[i]),
                old.sources.get(face).copied().unwrap_or(FaceSource::BODY),
            );
        }
        rebuilt.weld(crate::WELD_TOLERANCE);
        groups[g_idx].batches[b_idx].mesh = rebuilt;
    }

    culled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earcut_with_rectangular_hole_preserves_exact_area() {
        let outer = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(4.0, 0.0),
            DVec2::new(4.0, 3.0),
            DVec2::new(0.0, 3.0),
        ];
        let hole = vec![
            DVec2::new(1.0, 0.5),
            DVec2::new(3.0, 0.5),
            DVec2::new(3.0, 2.5),
            DVec2::new(1.0, 2.5),
        ];
        let (pts, tris) = earcut_polygon_2d(&outer, &[hole]).expect("valid earcut");
        assert_eq!(tris.len(), 8);
        let area: f64 = tris
            .iter()
            .map(|&[a, b, c]| cross_2d(pts[a], pts[b], pts[c]) * 0.5)
            .sum();
        assert!((area - 8.0).abs() < 1e-12, "area {area} != 8.0");
    }

    #[test]
    fn retriangulate_coplanar_drops_interior_steiner_vertex_and_flips_slivers() {
        // A 4x3 quad with an unnecessary interior Steiner vertex at (0.01, 1.5, 0.0)
        // creating a razor-thin sliver along X=0.
        let positions = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(4.0, 0.0, 0.0),
            DVec3::new(4.0, 3.0, 0.0),
            DVec3::new(0.0, 3.0, 0.0),
            DVec3::new(0.01, 1.5, 0.0),
        ];
        let indices = vec![
            0, 1, 4, // bottom
            1, 2, 4, // right
            2, 3, 4, // top
            3, 0, 4, // razor sliver!
        ];
        let sources = vec![FaceSource::BODY; 4];
        let (out_pos, out_idx, out_src) = retriangulate_coplanar(&positions, &indices, &sources);
        assert_eq!(out_pos.len(), 4, "interior Steiner vertex was removed");
        assert_eq!(out_idx.len(), 6, "4 triangles reduced to 2 clean triangles");
        assert_eq!(out_src.len(), 2);
    }
}
