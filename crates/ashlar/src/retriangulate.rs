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

use crate::{FaceSource, MergedGroup, TriangleMesh, VertexData};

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

    let mut triangles = EarRing::new(&ring, &all_pts).clip()?;
    if triangles.is_empty() {
        return None;
    }
    lawson_flip_2d(&all_pts, &mut triangles);
    Some((local_to_id, triangles, all_pts))
}

/// A bridged ring being clipped one ear at a time, fattest ear first.
///
/// Choosing the fattest ear means every candidate's status must be known
/// before each clip. Re-testing every candidate against every vertex made a
/// ring of `n` vertices cost `O(n^3)`, which a 2048-segment circle cap turned
/// into most of a minute. The status is cached instead and only what a clip
/// can change is re-tested:
///
/// - Only a reflex (or straight) vertex can lie inside the triangle of a
///   convex one without some reflex vertex lying there too, so containment
///   is tested against the reflex vertices alone.
/// - Clipping an ear changes the triangles of its two neighbours only, and
///   only makes their interior angles smaller, so a reflex vertex can turn
///   convex but never the reverse.
/// - A vertex that was not an ear stays one that is not until the reflex
///   vertex blocking it turns convex or is removed, so each records its
///   blocker and is re-tested when that happens.
///
/// A convex ring therefore costs `O(n^2)`: `n` clips, each a linear scan for
/// the fattest cached ear. Re-tests triggered by a blocker turning convex add
/// `O(r)` each for `r` reflex vertices, which stays small for the outlines
/// this crate meshes. Vertices are visited in ring order and ties keep the
/// first, so the result is the one the uncached clipper gave.
struct EarRing<'a> {
    ids: &'a [usize],
    pts: &'a [DVec2],
    prev: Vec<usize>,
    next: Vec<usize>,
    alive: Vec<bool>,
    remaining: usize,
    convex: Vec<bool>,
    /// Minimum angle of the ear at each slot, `None` when it is not an ear.
    score: Vec<Option<f64>>,
    /// The reflex slot found inside a slot's triangle when it was last tested.
    blocker: Vec<Option<usize>>,
    /// Slots that recorded each slot as their blocker; may hold stale entries.
    blocked_by: Vec<Vec<usize>>,
    /// Every slot that has been reflex; filtered by `alive` and `convex` on use.
    reflex: Vec<usize>,
    listed: Vec<bool>,
}

impl<'a> EarRing<'a> {
    fn new(ids: &'a [usize], pts: &'a [DVec2]) -> Self {
        let n = ids.len();
        Self {
            ids,
            pts,
            prev: (0..n).map(|i| (i + n - 1) % n).collect(),
            next: (0..n).map(|i| (i + 1) % n).collect(),
            alive: vec![true; n],
            remaining: n,
            convex: vec![false; n],
            score: vec![None; n],
            blocker: vec![None; n],
            blocked_by: vec![Vec::new(); n],
            reflex: Vec::new(),
            listed: vec![false; n],
        }
    }

    fn pos(&self, slot: usize) -> DVec2 {
        self.pts[self.ids[slot]]
    }

    fn alive_slots(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.ids.len()).filter(|&s| self.alive[s])
    }

    /// Clip the ring to triangles of payload ids, or `None` when no ear can
    /// be found or the ring does not close.
    fn clip(mut self) -> Option<Vec<[usize; 3]>> {
        // Drop consecutive duplicates a collapsed bridge leaves behind.
        while self.remaining > 3 {
            let Some(dup) = self
                .alive_slots()
                .find(|&s| self.ids[s] == self.ids[self.next[s]])
            else {
                break;
            };
            self.unlink(dup);
        }
        self.reevaluate_all();

        let mut triangles = Vec::with_capacity(self.remaining.saturating_sub(2));
        let mut rescanned = false;
        while self.remaining > 3 {
            let mut best: Option<(usize, f64)> = None;
            for slot in self.alive_slots() {
                if let Some(score) = self.score[slot]
                    && best.is_none_or(|(_, b)| score > b)
                {
                    best = Some((slot, score));
                }
            }
            let Some((ear, _)) = best else {
                // The cache is exact by the argument on the type; a full
                // re-test before giving up costs nothing on success.
                if rescanned {
                    return None;
                }
                rescanned = true;
                self.reevaluate_all();
                continue;
            };
            rescanned = false;
            triangles.push([
                self.ids[self.prev[ear]],
                self.ids[ear],
                self.ids[self.next[ear]],
            ]);
            let (mut left, right) = self.unlink(ear);
            while self.remaining > 3 && self.ids[left] == self.ids[right] {
                left = self.unlink(left).0;
            }
            let lost_convexity = self.refresh(left) | self.refresh(right);
            if lost_convexity {
                self.reevaluate_all();
            }
        }

        let last: Vec<usize> = self.alive_slots().map(|s| self.ids[s]).collect();
        if let [a, b, c] = last[..]
            && a != b
            && b != c
            && a != c
            && cross_2d(self.pts[a], self.pts[b], self.pts[c]) > AREA_EPSILON
        {
            triangles.push([a, b, c]);
        }
        Some(triangles)
    }

    /// Remove `slot` from the ring, re-testing whatever it blocked, and
    /// return its former neighbours.
    fn unlink(&mut self, slot: usize) -> (usize, usize) {
        let (p, n) = (self.prev[slot], self.next[slot]);
        self.next[p] = n;
        self.prev[n] = p;
        self.alive[slot] = false;
        self.remaining -= 1;
        self.release(slot);
        (p, n)
    }

    /// Recompute convexity and ear status of `slot` after a neighbour
    /// changed. Returns whether a convex vertex became reflex, which the
    /// cache does not track incrementally.
    fn refresh(&mut self, slot: usize) -> bool {
        let was_convex = self.convex[slot];
        self.update_convexity(slot);
        self.evaluate(slot);
        if !was_convex && self.convex[slot] {
            self.release(slot);
        }
        was_convex && !self.convex[slot]
    }

    /// Re-test the slots `slot` was blocking, now that it no longer blocks.
    fn release(&mut self, slot: usize) {
        for blocked in std::mem::take(&mut self.blocked_by[slot]) {
            if self.alive[blocked] && self.blocker[blocked] == Some(slot) {
                self.evaluate(blocked);
            }
        }
    }

    fn reevaluate_all(&mut self) {
        let slots: Vec<usize> = self.alive_slots().collect();
        for &slot in &slots {
            self.update_convexity(slot);
        }
        for blocked in &mut self.blocked_by {
            blocked.clear();
        }
        for slot in slots {
            self.evaluate(slot);
        }
    }

    fn update_convexity(&mut self, slot: usize) {
        let (p, n) = (self.prev[slot], self.next[slot]);
        let distinct = self.ids[p] != self.ids[slot]
            && self.ids[slot] != self.ids[n]
            && self.ids[p] != self.ids[n];
        self.convex[slot] =
            distinct && cross_2d(self.pos(p), self.pos(slot), self.pos(n)) > AREA_EPSILON;
        if !self.convex[slot] && !self.listed[slot] {
            self.listed[slot] = true;
            self.reflex.push(slot);
        }
    }

    fn evaluate(&mut self, slot: usize) {
        self.score[slot] = None;
        self.blocker[slot] = None;
        if !self.convex[slot] {
            return;
        }
        let (p, n) = (self.prev[slot], self.next[slot]);
        let (id_a, id_b, id_c) = (self.ids[p], self.ids[slot], self.ids[n]);
        let (a, b, c) = (self.pos(p), self.pos(slot), self.pos(n));
        let blocker = self.reflex.iter().copied().find(|&other| {
            if !self.alive[other] || self.convex[other] {
                return false;
            }
            let id = self.ids[other];
            if id == id_a || id == id_b || id == id_c {
                return false;
            }
            let q = self.pts[id];
            if (q - a).length_squared() < 1e-20
                || (q - b).length_squared() < 1e-20
                || (q - c).length_squared() < 1e-20
            {
                return false;
            }
            point_in_triangle_2d(q, a, b, c)
        });
        if let Some(other) = blocker {
            self.blocker[slot] = Some(other);
            self.blocked_by[other].push(slot);
        } else {
            self.score[slot] = Some(min_triangle_angle_2d(a, b, c));
        }
    }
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
///
/// A flip locks both of its triangles for the rest of the pass and the
/// passes are capped, so a triangulation that has not converged when the cap
/// is reached depends on the order the edges were tried in. The edges are
/// walked in sorted order, so that order, and the cooked mesh, is the same
/// on every run.
fn lawson_flip_2d(pts: &[DVec2], triangles: &mut [[usize; 3]]) {
    if triangles.len() < 2 {
        return;
    }
    let max_passes = triangles.len().min(16);
    for _ in 0..max_passes {
        let mut edge_map: BTreeMap<(usize, usize), (usize, usize)> = BTreeMap::new();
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

/// Most convex pieces the uncovered part of one triangle is tracked in before
/// [`cull_coplanar_abutments`] gives up and keeps the triangle.
const MAX_UNCOVERED_PIECES: usize = 256;

/// The parts of convex counter-clockwise `subject` outside counter-clockwise
/// triangle `cutter`, as disjoint convex polygons: for each cutter edge in
/// turn, what lies outside it is kept and the rest is carried on.
fn subtract_triangle_2d(subject: &[DVec2], cutter: [DVec2; 3], out: &mut Vec<Vec<DVec2>>) {
    let mut rest = subject.to_vec();
    for e in 0..3 {
        let (a, b) = (cutter[e], cutter[(e + 1) % 3]);
        let outside = clip_half_plane_2d(&rest, b, a);
        if outside.len() >= 3 && signed_area_2d(&outside) > AREA_EPSILON {
            out.push(outside);
        }
        rest = clip_half_plane_2d(&rest, a, b);
        if rest.len() < 3 || signed_area_2d(&rest) <= AREA_EPSILON {
            return;
        }
    }
}

/// Keep the faces of `mesh` whose flag in `drop` is false, with every vertex
/// stream of the vertices they still use.
fn without_faces(mesh: &TriangleMesh, drop: &[bool]) -> TriangleMesh {
    let mut remap = vec![u32::MAX; mesh.positions.len()];
    let mut kept_vertices: Vec<usize> = Vec::new();
    let mut indices = Vec::with_capacity(mesh.indices.len());
    let mut sources = Vec::with_capacity(mesh.sources.len());
    for (face, corners) in mesh.corners().enumerate() {
        if drop.get(face).copied().unwrap_or(false) {
            continue;
        }
        for corner in corners {
            if remap[corner] == u32::MAX {
                remap[corner] = u32::try_from(kept_vertices.len()).expect("vertex count fits u32");
                kept_vertices.push(corner);
            }
            indices.push(remap[corner]);
        }
        sources.push(mesh.sources.get(face).copied().unwrap_or(FaceSource::BODY));
    }
    let pick = |values: &[_]| kept_vertices.iter().map(|&i| values[i]).collect::<Vec<_>>();
    let attributes = mesh
        .attributes
        .iter()
        .map(|(name, data)| {
            let data = match data {
                VertexData::F32(v) => {
                    VertexData::F32(kept_vertices.iter().map(|&i| v[i]).collect())
                }
                VertexData::F32x2(v) => {
                    VertexData::F32x2(kept_vertices.iter().map(|&i| v[i]).collect())
                }
                VertexData::F32x3(v) => {
                    VertexData::F32x3(kept_vertices.iter().map(|&i| v[i]).collect())
                }
                VertexData::F32x4(v) => {
                    VertexData::F32x4(kept_vertices.iter().map(|&i| v[i]).collect())
                }
                VertexData::U32(v) => {
                    VertexData::U32(kept_vertices.iter().map(|&i| v[i]).collect())
                }
            };
            (name.clone(), data)
        })
        .collect();
    TriangleMesh {
        positions: pick(&mesh.positions),
        normals: pick(&mesh.normals),
        uvs: kept_vertices.iter().map(|&i| mesh.uvs[i]).collect(),
        indices,
        sources,
        colors: mesh
            .colors
            .as_ref()
            .map(|colors| kept_vertices.iter().map(|&i| colors[i]).collect()),
        attributes,
    }
}

/// Cull hidden internal coplanar abutment triangles (`n_a ≈ -n_b` within
/// `distance_tolerance` metres, 100% covered by opposite-facing triangles of
/// another group or batch) across `groups`. Returns the number of culled
/// triangles.
///
/// Cover is the union of the opposing triangles, not the sum of their
/// overlaps: two batches that overlap each other over one half of a face
/// leave the other half exposed. A batch that loses faces keeps its vertex
/// colours and attributes, and its winding and welding are untouched.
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

    let mut drop_flags: BTreeMap<(usize, usize), Vec<bool>> = BTreeMap::new();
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
        let mut tri_a_2d = a.points.map(proj).to_vec();
        if signed_area_2d(&tri_a_2d) < 0.0 {
            tri_a_2d.reverse();
        }
        let exposed_limit = a.area * 0.001;
        let mut uncovered = vec![tri_a_2d];
        let mut covered = false;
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
            let mut cutter = b.points.map(proj);
            if signed_area_2d(&cutter) < 0.0 {
                cutter.swap(1, 2);
            }
            let mut remaining = Vec::with_capacity(uncovered.len());
            for piece in &uncovered {
                subtract_triangle_2d(piece, cutter, &mut remaining);
            }
            uncovered = remaining;
            let exposed: f64 = uncovered.iter().map(|piece| signed_area_2d(piece)).sum();
            if exposed <= exposed_limit {
                covered = true;
                break;
            }
            if uncovered.len() > MAX_UNCOVERED_PIECES {
                break;
            }
        }

        if covered {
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
        let mesh = &mut groups[g_idx].batches[b_idx].mesh;
        *mesh = without_faces(mesh, &flags);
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

    /// A long, thin convex outline fanned from one vertex: far more sliver
    /// flips than the pass cap allows, so the result depends on the order the
    /// flips are tried in.
    fn sliver_fan() -> (Vec<DVec2>, Vec<[usize; 3]>) {
        let n = 160;
        let pts: Vec<DVec2> = (0..n)
            .map(|i| {
                let angle = std::f64::consts::TAU * f64::from(i) / f64::from(n);
                let wobble = 1.0 + 0.03 * (f64::from(i) * 1.7).sin();
                DVec2::new(12.0 * angle.cos() * wobble, 0.8 * angle.sin() * wobble)
            })
            .collect();
        let tris = (1..pts.len() - 1).map(|i| [0, i, i + 1]).collect();
        (pts, tris)
    }

    #[test]
    fn lawson_flips_give_the_same_triangulation_every_time() {
        let (pts, tris) = sliver_fan();
        let mut first = tris.clone();
        lawson_flip_2d(&pts, &mut first);
        assert_ne!(first, tris, "the fan has slivers to flip");
        for _ in 0..24 {
            let mut again = tris.clone();
            lawson_flip_2d(&pts, &mut again);
            assert_eq!(again, first, "flip order must not depend on hashing");
        }
    }

    fn triangulated_area(pts: &[DVec2], tris: &[[usize; 3]]) -> f64 {
        tris.iter()
            .map(|&[a, b, c]| {
                let area = cross_2d(pts[a], pts[b], pts[c]) * 0.5;
                assert!(area > 0.0, "every triangle is counter-clockwise");
                area
            })
            .sum()
    }

    #[test]
    fn earcut_handles_the_largest_circle_a_profile_allows() {
        // `Profile2D::circle` accepts 2048 segments; a cap of that circle must
        // triangulate in well under a second rather than the minutes a cubic
        // clipper takes.
        let n = 2048;
        let ring: Vec<DVec2> = (0..n)
            .map(|i| {
                let angle = std::f64::consts::TAU * f64::from(i) / f64::from(n);
                DVec2::new(angle.cos(), angle.sin())
            })
            .collect();
        let (pts, tris) = earcut_polygon_2d(&ring, &[]).expect("circle triangulates");
        assert_eq!(tris.len(), ring.len() - 2);
        let expected = signed_area_2d(&ring);
        let area = triangulated_area(&pts, &tris);
        assert!(
            (area - expected).abs() < 1e-9 * expected,
            "{area} != {expected}"
        );
    }

    #[test]
    fn earcut_triangulates_a_many_pointed_star_with_holes() {
        // Half the outline is reflex, so ear tests must still see every
        // vertex that can block an ear.
        let points = 96;
        let outer: Vec<DVec2> = (0..points * 2)
            .map(|i| {
                let angle = std::f64::consts::PI * f64::from(i) / f64::from(points);
                let radius = if i % 2 == 0 { 10.0 } else { 7.0 };
                DVec2::new(radius * angle.cos(), radius * angle.sin())
            })
            .collect();
        let square = |cx: f64, cy: f64| {
            vec![
                DVec2::new(cx - 0.5, cy - 0.5),
                DVec2::new(cx + 0.5, cy - 0.5),
                DVec2::new(cx + 0.5, cy + 0.5),
                DVec2::new(cx - 0.5, cy + 0.5),
            ]
        };
        let holes = vec![square(-2.0, 0.0), square(2.0, 1.0)];
        let (pts, tris) = earcut_polygon_2d(&outer, &holes).expect("star triangulates");
        let hole_vertices: usize = holes.iter().map(Vec::len).sum();
        assert_eq!(
            tris.len(),
            outer.len() + hole_vertices + 2 * holes.len() - 2
        );
        let expected = signed_area_2d(&outer) - 2.0;
        let area = triangulated_area(&pts, &tris);
        assert!(
            (area - expected).abs() < 1e-9 * expected,
            "{area} != {expected}"
        );
    }

    fn face_mesh(triangles: &[[DVec3; 3]], with_vertex_data: bool) -> TriangleMesh {
        let mut mesh = TriangleMesh::default();
        for tri in triangles {
            let normal = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize();
            mesh.push_triangle(*tri, [normal; 3], [[0.0, 0.0]; 3], FaceSource::BODY);
        }
        if with_vertex_data {
            let count = mesh.positions.len();
            mesh.colors = Some((0..count).map(|i| [i as f32, 0.5, 0.25, 1.0]).collect());
            mesh.attributes.insert(
                "weight".into(),
                crate::VertexData::F32((0..count).map(|i| i as f32).collect()),
            );
        }
        mesh
    }

    fn group(id: &str, mesh: TriangleMesh) -> MergedGroup {
        MergedGroup {
            id: id.into(),
            storey: None,
            operands: Vec::new(),
            batches: vec![crate::GroupBatch {
                binding: crate::Binding::new("m"),
                side: crate::Side::Exterior,
                zone: crate::ZoneId::Exterior,
                mesh,
            }],
            bounds: None,
        }
    }

    fn p(x: f64, y: f64) -> DVec3 {
        DVec3::new(x, y, 0.0)
    }

    #[test]
    fn a_face_half_covered_twice_is_not_culled() {
        // Two other groups put the same downward triangle over the left half
        // of an upward one. Their overlaps add up to the whole face, but half
        // of it is still in the open.
        let up = [p(0.0, 0.0), p(1.0, 0.0), p(0.0, 1.0)];
        let half_down = [p(0.0, 0.0), p(0.0, 1.0), p(0.5, 0.0)];
        let mut groups = vec![
            group("a", face_mesh(&[up], false)),
            group("b", face_mesh(&[half_down], false)),
            group("c", face_mesh(&[half_down], false)),
        ];
        cull_coplanar_abutments(&mut groups, 5e-4);
        assert_eq!(groups[0].batches[0].mesh.triangle_count(), 1);
    }

    #[test]
    fn a_face_tiled_by_two_opposing_faces_is_culled_and_keeps_vertex_data() {
        let up = [p(0.0, 0.0), p(1.0, 0.0), p(0.0, 1.0)];
        let elsewhere = [
            DVec3::new(5.0, 0.0, 3.0),
            DVec3::new(6.0, 0.0, 3.0),
            DVec3::new(5.0, 1.0, 3.0),
        ];
        let left_down = [p(0.0, 0.0), p(0.0, 1.0), p(0.5, 0.0)];
        let right_down = [p(0.5, 0.0), p(0.0, 1.0), p(1.0, 0.0)];
        let mut groups = vec![
            group("a", face_mesh(&[up, elsewhere], true)),
            group("b", face_mesh(&[left_down, right_down], false)),
        ];
        let culled = cull_coplanar_abutments(&mut groups, 5e-4);
        // The upward face, and both downward halves, which it covers.
        assert_eq!(culled, 3);
        let kept = &groups[0].batches[0].mesh;
        assert_eq!(kept.triangle_count(), 1);
        assert!(
            kept.is_consistent(),
            "colours and attributes follow the kept vertices"
        );
        let colors = kept.colors.as_ref().expect("colours survive the cull");
        assert_eq!(colors.len(), kept.positions.len());
        let crate::VertexData::F32(weights) = &kept.attributes["weight"] else {
            panic!("attribute kind is kept");
        };
        // The kept triangle was the second pushed, so its vertices were 3..6.
        assert_eq!(weights, &vec![3.0, 4.0, 5.0]);
        assert!((colors[0][0] - 3.0).abs() < f32::EPSILON);
        assert_eq!(groups[1].batches[0].mesh.triangle_count(), 0);
    }
}
