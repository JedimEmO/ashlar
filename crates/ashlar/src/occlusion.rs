//! Offline SAH BVH Dual-AO (`local_ao` + `sky_visibility`), topological
//! signed curvature and packed surface-flag baker for cooked `.ashlar` v2 meshes.
//!
//! Every vertex of a cooked mesh receives 4 bytes `[local_ao, sky_visibility,
//! signed_curvature, flags]` (`ATTRIBUTE_ASHLAR_SURFACE`, `Unorm8x4`):
//!
//! - `local_ao` (`0..=255`): short-range (`1.85 m`) distance-attenuated cosine
//!   hemisphere ambient occlusion for architectural crevices, eaves and trim.
//! - `sky_visibility` (`0..=255`): infinite-range upper-hemisphere escape
//!   visibility (`~255` outdoors, smooth window falloff, `0` deep indoors) used
//!   at runtime to eliminate outdoor sky IBL light-leaking inside rooms.
//! - `signed_curvature` (`0..=255`, `128` = flat, `> 128` = convex ridge/bevel,
//!   `< 128` = concave valley): 1-ring dihedral curvature for smart edge wear
//!   and cavity grime.
//! - `flags` (`u8`): bit 0 = `is_cut`, bit 1 = `tangent.w < 0.0`, bits 2..7 =
//!   6-bit `wind_weight` (`0..=63`).
#![allow(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::needless_range_loop,
    reason = "SAH BVH construction, ray-triangle intersection and topological curvature"
)]

use std::collections::HashMap;

use glam::{DVec3, Vec3};

use crate::{Pose, TriangleMesh};

/// Short-range local ambient occlusion radius in metres.
const LOCAL_AO_RADIUS: f32 = 1.85;

/// Infinite sky escape ray reach in metres.
const SKY_RAY_MAX: f32 = 10_000.0;

/// Ray origin normal offset in metres (`6 mm`) to avoid self-intersection on
/// merged corners and thin moldings.
const RAY_BIAS: f32 = 0.006;

/// Number of deterministic Fibonacci hemisphere rays per unique `(pos, normal)`.
const HEMISPHERE_RAYS: usize = 40;

/// Maximum triangles stored in a leaf BVH node before SAH splitting stops.
const MAX_LEAF_TRIS: usize = 4;

/// Number of SAH spatial bins evaluated per axis.
const SAH_BINS: usize = 8;

#[derive(Clone, Copy)]
struct Tri {
    v0: Vec3,
    e1: Vec3,
    e2: Vec3,
    centroid: Vec3,
    min: Vec3,
    max: Vec3,
}

#[derive(Clone, Copy)]
struct BvhNode {
    min: Vec3,
    /// If `count > 0`, `left_or_first` is the starting index in `tris`;
    /// if `count == 0`, `left_or_first` is the left child node index and
    /// `left_or_first + 1` is the right child? No: store `right_child` when internal!
    left_or_first: u32,
    max: Vec3,
    /// High bit (`0x8000_0000`) marks an internal node whose low 31 bits hold
    /// `right_child` (`left_child = left_or_first`); otherwise leaf `count`.
    right_or_count: u32,
}

const INTERNAL_FLAG: u32 = 0x8000_0000;

/// Flat Surface-Area-Heuristic Bounding Volume Hierarchy over world-space
/// occluder triangles.
pub struct OccluderBvh {
    tris: Vec<Tri>,
    nodes: Vec<BvhNode>,
}

impl OccluderBvh {
    /// Build a flat SAH BVH from world-space triangle triples. Degenerate
    /// sliver triangles are discarded automatically.
    #[must_use]
    pub fn build(raw_triangles: &[[Vec3; 3]]) -> Self {
        let mut tris = Vec::with_capacity(raw_triangles.len());
        for &[a, b, c] in raw_triangles {
            let e1 = b - a;
            let e2 = c - a;
            if e1.cross(e2).length_squared() <= 1e-10
                || !a.is_finite()
                || !b.is_finite()
                || !c.is_finite()
            {
                continue;
            }
            let min = a.min(b).min(c);
            let max = a.max(b).max(c);
            let centroid = (a + b + c) * (1.0 / 3.0);
            tris.push(Tri {
                v0: a,
                e1,
                e2,
                centroid,
                min,
                max,
            });
        }
        if tris.is_empty() {
            return Self {
                tris,
                nodes: Vec::new(),
            };
        }
        let mut nodes = Vec::with_capacity(tris.len() * 2);
        let len = tris.len();
        build_recursive(&mut tris, 0, len, &mut nodes);
        Self { tris, nodes }
    }

    /// Build a world-space occluder BVH from a [`crate::MeshedBuilding`],
    /// skipping glass/glazing pieces so exterior daylight reaches interiors.
    #[must_use]
    pub fn from_meshed(meshed: &crate::MeshedBuilding) -> Self {
        let mut occluders = Vec::new();
        for piece in meshed.pieces() {
            if !is_transparent_slot(&piece.binding.material) {
                append_world_triangles(piece.mesh, piece.pose, &mut occluders);
            }
        }
        Self::build(&occluders)
    }

    /// Whether no occluder triangles are present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Closest ray hit distance in `(1e-4, max_dist)`, or `None` if unoccluded.
    #[must_use]
    pub fn closest_hit(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<f32> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_dir = Vec3::new(safe_rcp(dir.x), safe_rcp(dir.y), safe_rcp(dir.z));
        let mut closest = max_dist;
        let mut hit = false;
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp] as usize];
            if !ray_aabb(origin, inv_dir, node.min, node.max, closest) {
                continue;
            }
            if (node.right_or_count & INTERNAL_FLAG) == 0 {
                let first = node.left_or_first as usize;
                let count = node.right_or_count as usize;
                for tri in &self.tris[first..first + count] {
                    if let Some(t) = ray_tri(origin, dir, tri, closest) {
                        closest = t;
                        hit = true;
                    }
                }
            } else {
                let left = node.left_or_first;
                let right = node.right_or_count & !INTERNAL_FLAG;
                if sp + 2 <= stack.len() {
                    stack[sp] = right;
                    stack[sp + 1] = left;
                    sp += 2;
                }
            }
        }
        hit.then_some(closest)
    }

    /// The nearest hit in `(1e-4, max_dist)` along `dir`, with the hit
    /// triangle's unit geometric normal as the triangle is wound
    /// (`normalize(e1 × e2)`, outward for an outward-wound solid). `None` if
    /// nothing is hit. Same traversal as [`closest_hit`](Self::closest_hit),
    /// so the distance is the one it answers.
    #[must_use]
    pub fn closest_hit_normal(
        &self,
        origin: Vec3,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<(f32, Vec3)> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_dir = Vec3::new(safe_rcp(dir.x), safe_rcp(dir.y), safe_rcp(dir.z));
        let mut closest = max_dist;
        let mut hit: Option<&Tri> = None;
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp] as usize];
            if !ray_aabb(origin, inv_dir, node.min, node.max, closest) {
                continue;
            }
            if (node.right_or_count & INTERNAL_FLAG) == 0 {
                let first = node.left_or_first as usize;
                let count = node.right_or_count as usize;
                for tri in &self.tris[first..first + count] {
                    if let Some(t) = ray_tri(origin, dir, tri, closest) {
                        closest = t;
                        hit = Some(tri);
                    }
                }
            } else {
                let left = node.left_or_first;
                let right = node.right_or_count & !INTERNAL_FLAG;
                if sp + 2 <= stack.len() {
                    stack[sp] = right;
                    stack[sp + 1] = left;
                    sp += 2;
                }
            }
        }
        hit.map(|tri| (closest, tri.e1.cross(tri.e2).normalize()))
    }

    /// Fast shadow / sky-escape query returning `true` as soon as any triangle
    /// blocks `origin + t * dir` within `(1e-4, max_dist)`.
    #[must_use]
    pub fn any_hit(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let inv_dir = Vec3::new(safe_rcp(dir.x), safe_rcp(dir.y), safe_rcp(dir.z));
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp] as usize];
            if !ray_aabb(origin, inv_dir, node.min, node.max, max_dist) {
                continue;
            }
            if (node.right_or_count & INTERNAL_FLAG) == 0 {
                let first = node.left_or_first as usize;
                let count = node.right_or_count as usize;
                for tri in &self.tris[first..first + count] {
                    if ray_tri(origin, dir, tri, max_dist).is_some() {
                        return true;
                    }
                }
            } else {
                let left = node.left_or_first;
                let right = node.right_or_count & !INTERNAL_FLAG;
                if sp + 2 <= stack.len() {
                    stack[sp] = right;
                    stack[sp + 1] = left;
                    sp += 2;
                }
            }
        }
        false
    }
}

fn safe_rcp(v: f32) -> f32 {
    if v.abs() > 1e-9 {
        1.0 / v
    } else if v >= 0.0 {
        1e9
    } else {
        -1e9
    }
}

#[inline]
fn ray_aabb(origin: Vec3, inv_dir: Vec3, bmin: Vec3, bmax: Vec3, max_t: f32) -> bool {
    let t1 = (bmin - origin) * inv_dir;
    let t2 = (bmax - origin) * inv_dir;
    let tmin = t1.min(t2);
    let tmax = t1.max(t2);
    let enter = tmin.x.max(tmin.y).max(tmin.z).max(0.0);
    let exit = tmax.x.min(tmax.y).min(tmax.z).min(max_t);
    enter <= exit
}

#[inline]
fn ray_tri(origin: Vec3, dir: Vec3, tri: &Tri, max_t: f32) -> Option<f32> {
    let h = dir.cross(tri.e2);
    let a = tri.e1.dot(h);
    if a.abs() < 1e-8 {
        return None;
    }
    let f = 1.0 / a;
    let s = origin - tri.v0;
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(tri.e1);
    let v = f * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * tri.e2.dot(q);
    (t > 1e-4 && t < max_t).then_some(t)
}

fn surface_area(bmin: Vec3, bmax: Vec3) -> f32 {
    let d = (bmax - bmin).max(Vec3::ZERO);
    2.0 * (d.x * d.y + d.y * d.z + d.z * d.x)
}

fn build_recursive(tris: &mut [Tri], start: usize, end: usize, nodes: &mut Vec<BvhNode>) -> u32 {
    let node_idx = nodes.len() as u32;
    let mut bmin = Vec3::splat(f32::INFINITY);
    let mut bmax = Vec3::splat(f32::NEG_INFINITY);
    let mut cmin = Vec3::splat(f32::INFINITY);
    let mut cmax = Vec3::splat(f32::NEG_INFINITY);
    for tri in &tris[start..end] {
        bmin = bmin.min(tri.min);
        bmax = bmax.max(tri.max);
        cmin = cmin.min(tri.centroid);
        cmax = cmax.max(tri.centroid);
    }
    let count = end - start;
    nodes.push(BvhNode {
        min: bmin,
        left_or_first: start as u32,
        max: bmax,
        right_or_count: count as u32,
    });
    if count <= MAX_LEAF_TRIS {
        return node_idx;
    }

    // Choose split axis & plane via 8-bin SAH.
    let extent = cmax - cmin;
    let axis = if extent.x >= extent.y && extent.x >= extent.z {
        0
    } else if extent.y >= extent.z {
        1
    } else {
        2
    };
    if extent[axis] <= 1e-5 {
        return node_idx;
    }

    let mut bin_count = [0usize; SAH_BINS];
    let mut bin_min = [Vec3::splat(f32::INFINITY); SAH_BINS];
    let mut bin_max = [Vec3::splat(f32::NEG_INFINITY); SAH_BINS];
    let scale = SAH_BINS as f32 / extent[axis];
    for tri in &tris[start..end] {
        let b = (((tri.centroid[axis] - cmin[axis]) * scale) as usize).min(SAH_BINS - 1);
        bin_count[b] += 1;
        bin_min[b] = bin_min[b].min(tri.min);
        bin_max[b] = bin_max[b].max(tri.max);
    }

    let mut left_area = [0.0f32; SAH_BINS - 1];
    let mut left_cnt = [0usize; SAH_BINS - 1];
    let mut cur_min = Vec3::splat(f32::INFINITY);
    let mut cur_max = Vec3::splat(f32::NEG_INFINITY);
    let mut cur_cnt = 0usize;
    for i in 0..(SAH_BINS - 1) {
        cur_cnt += bin_count[i];
        cur_min = cur_min.min(bin_min[i]);
        cur_max = cur_max.max(bin_max[i]);
        left_cnt[i] = cur_cnt;
        left_area[i] = if cur_cnt > 0 {
            surface_area(cur_min, cur_max)
        } else {
            0.0
        };
    }

    let mut best_cost = f32::INFINITY;
    let mut best_split = None;
    cur_min = Vec3::splat(f32::INFINITY);
    cur_max = Vec3::splat(f32::NEG_INFINITY);
    cur_cnt = 0;
    for i in (0..(SAH_BINS - 1)).rev() {
        cur_cnt += bin_count[i + 1];
        cur_min = cur_min.min(bin_min[i + 1]);
        cur_max = cur_max.max(bin_max[i + 1]);
        if left_cnt[i] > 0 && cur_cnt > 0 {
            let cost =
                left_cnt[i] as f32 * left_area[i] + cur_cnt as f32 * surface_area(cur_min, cur_max);
            if cost < best_cost {
                best_cost = cost;
                best_split = Some(i);
            }
        }
    }

    let leaf_cost = count as f32 * surface_area(bmin, bmax);
    let split_pos = if let Some(bin_idx) = best_split
        && best_cost < leaf_cost
    {
        cmin[axis] + (bin_idx as f32 + 1.0) / scale
    } else {
        cmin[axis] + extent[axis] * 0.5
    };

    // Partition in-place around `split_pos`.
    let mut mid = start;
    let mut hi = end;
    while mid < hi {
        if tris[mid].centroid[axis] < split_pos {
            mid += 1;
        } else {
            hi -= 1;
            tris.swap(mid, hi);
        }
    }
    if mid == start || mid == end {
        mid = start + count / 2;
    }

    let left_child = build_recursive(tris, start, mid, nodes);
    let right_child = build_recursive(tris, mid, end, nodes);
    nodes[node_idx as usize].left_or_first = left_child;
    nodes[node_idx as usize].right_or_count = INTERNAL_FLAG | right_child;
    node_idx
}

/// Append a mesh's world-space triangles at `pose` into an occluder list.
pub fn append_world_triangles(mesh: &TriangleMesh, pose: Pose, out: &mut Vec<[Vec3; 3]>) {
    out.reserve(mesh.indices.len() / 3);
    for tri in mesh.indices.as_chunks::<3>().0 {
        let a = pose
            .transform_point(mesh.positions[tri[0] as usize])
            .as_vec3();
        let b = pose
            .transform_point(mesh.positions[tri[1] as usize])
            .as_vec3();
        let c = pose
            .transform_point(mesh.positions[tri[2] as usize])
            .as_vec3();
        out.push([a, b, c]);
    }
}

/// Whether a slot name represents transparent window/glass geometry that
/// daylight and sky visibility pass through rather than occluding.
#[must_use]
pub fn is_transparent_slot(slot_or_material: &str) -> bool {
    let lower = slot_or_material.to_ascii_lowercase();
    lower.contains("glass")
        || lower.contains("glazing")
        || lower.contains("window-pane")
        || lower.contains("water")
}

/// Compute `[local_ao, sky_visibility]` in `[0.0, 1.0]` for one world-space
/// point and unit normal against `bvh`.
#[must_use]
pub fn sample_dual_ao(bvh: &OccluderBvh, world_pos: Vec3, world_normal: Vec3) -> [f32; 2] {
    let [ao, sky, _] = sample_dual_ao_buried(bvh, world_pos, world_normal);
    [ao, sky]
}

/// A hit nearer than this counts toward a sample being buried: the point sits
/// inside or flush against other geometry (a sill, a quoin, a stud standing
/// proud of the wall), so its hemisphere says nothing about the face around it.
const BURIED_DISTANCE: f32 = 0.06;

/// [`sample_dual_ao`], with the share of rays that hit within
/// [`BURIED_DISTANCE`] as the third value.
fn sample_dual_ao_buried(bvh: &OccluderBvh, world_pos: Vec3, world_normal: Vec3) -> [f32; 3] {
    let Some(n) = world_normal.try_normalize() else {
        return [1.0, 1.0, 0.0];
    };
    if bvh.is_empty() {
        let sky = (0.55 + 0.45 * n.y).clamp(0.18, 1.0);
        return [1.0, sky, 0.0];
    }

    let up = if n.y.abs() < 0.99 { Vec3::Y } else { Vec3::X };
    let tangent = up.cross(n).normalize();
    let bitangent = n.cross(tangent);
    let origin = world_pos + n * RAY_BIAS;

    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    let mut occ_sum = 0.0_f32;
    let mut sky_unblocked = 0.0_f32;
    let mut sky_weight_total = 0.0_f32;
    let mut near_hits = 0_u32;

    for i in 0..HEMISPHERE_RAYS {
        // Cosine-weighted Fibonacci hemisphere in local frame `(tangent, bitangent, n)`.
        let u = (i as f32 + 0.5) / HEMISPHERE_RAYS as f32;
        let r = u.sqrt();
        let z = (1.0 - u).max(0.0).sqrt();
        let phi = i as f32 * golden_angle;
        let (sin_p, cos_p) = phi.sin_cos();
        let dir = (tangent * (r * cos_p) + bitangent * (r * sin_p) + n * z).normalize();

        let sky_w = 0.35 + 0.65 * dir.y.max(0.0);
        sky_weight_total += sky_w;
        if let Some(hit_t) = bvh.closest_hit(origin, dir, LOCAL_AO_RADIUS) {
            let falloff = 1.0 - (hit_t / LOCAL_AO_RADIUS).clamp(0.0, 1.0);
            occ_sum += falloff * falloff;
            if hit_t < BURIED_DISTANCE {
                near_hits += 1;
            }
        } else if !bvh.any_hit(origin, dir, SKY_RAY_MAX) {
            sky_unblocked += sky_w;
        }
    }

    let local_ao = (1.0 - occ_sum / HEMISPHERE_RAYS as f32).clamp(0.0, 1.0);
    let sky_vis = (sky_unblocked / sky_weight_total.max(1e-4)).clamp(0.0, 1.0);

    [local_ao, sky_vis, near_hits as f32 / HEMISPHERE_RAYS as f32]
}

/// Compute 1-ring topological signed dihedral curvature per vertex of `mesh`
/// (`128` = flat, `> 128` = convex ridge/bevel, `< 128` = concave valley).
#[must_use]
pub fn compute_signed_curvature(mesh: &TriangleMesh) -> Vec<u8> {
    let v_count = mesh.positions.len();
    if v_count == 0 || mesh.indices.len() < 3 {
        return vec![128; v_count];
    }

    // Weld coincident positions (at `0.5 mm` grid) so split hard-edge corners
    // share topological adjacency across sharp 90° edges!
    let quant = |p: DVec3| -> [i64; 3] {
        [
            (p.x * 2000.0).round() as i64,
            (p.y * 2000.0).round() as i64,
            (p.z * 2000.0).round() as i64,
        ]
    };
    let mut pos_map: HashMap<[i64; 3], u32> = HashMap::with_capacity(v_count);
    let mut v_to_weld = Vec::with_capacity(v_count);
    let mut weld_count = 0u32;
    for &p in &mesh.positions {
        let key = quant(p);
        let wid = *pos_map.entry(key).or_insert_with(|| {
            let id = weld_count;
            weld_count += 1;
            id
        });
        v_to_weld.push(wid);
    }

    let tri_count = mesh.indices.len() / 3;
    let mut face_normals = Vec::with_capacity(tri_count);
    let mut face_centroids = Vec::with_capacity(tri_count);
    let mut edge_faces: HashMap<(u32, u32), u32> = HashMap::with_capacity(tri_count * 3);
    let mut accum = vec![0.0_f64; weld_count as usize];
    let mut weights = vec![0u32; weld_count as usize];

    for (f_idx, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let p0 = mesh.positions[tri[0] as usize];
        let p1 = mesh.positions[tri[1] as usize];
        let p2 = mesh.positions[tri[2] as usize];
        let n = (p1 - p0)
            .cross(p2 - p0)
            .try_normalize()
            .unwrap_or(DVec3::ZERO);
        let c = (p0 + p1 + p2) * (1.0 / 3.0);
        face_normals.push(n);
        face_centroids.push(c);

        let w = [
            v_to_weld[tri[0] as usize],
            v_to_weld[tri[1] as usize],
            v_to_weld[tri[2] as usize],
        ];
        for e in 0..3 {
            let u = w[e];
            let v = w[(e + 1) % 3];
            if u == v {
                continue;
            }
            let key = if u < v { (u, v) } else { (v, u) };
            if let Some(&other_f) = edge_faces.get(&key) {
                let n0 = face_normals[other_f as usize];
                let c0 = face_centroids[other_f as usize];
                if n0.length_squared() > 0.5 && n.length_squared() > 0.5 {
                    let cos_a = n0.dot(n).clamp(-1.0, 1.0);
                    let sin_half = ((1.0 - cos_a) * 0.5).max(0.0).sqrt();
                    if sin_half > 1e-4 {
                        let d = c - c0;
                        let sign = if (n0 - n).dot(d) < 0.0 { 1.0 } else { -1.0 };
                        let curv = sign * sin_half;
                        accum[u as usize] += curv;
                        accum[v as usize] += curv;
                        weights[u as usize] += 1;
                        weights[v as usize] += 1;
                    } else {
                        weights[u as usize] += 1;
                        weights[v as usize] += 1;
                    }
                }
            } else {
                edge_faces.insert(key, f_idx as u32);
            }
        }
    }

    v_to_weld
        .into_iter()
        .map(|wid| {
            let cnt = weights[wid as usize];
            if cnt == 0 {
                128
            } else {
                let mean = (accum[wid as usize] / f64::from(cnt)).clamp(-1.0, 1.0);
                ((mean * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8
            }
        })
        .collect()
}

/// Pack `[local_ao, sky_visibility, signed_curvature, flags]` per vertex of
/// `mesh`, averaging Dual-AO across `placements` (`&[Pose]`; pass
/// `&[Pose::default()]` for building-space groups or standalone props).
///
/// `wind_weights` optionally supplies per-vertex `[0.0, 1.0]` wind animation
/// weights (quantized to 6 bits in `flags >> 2`).
#[must_use]
pub fn bake_mesh_surface_data(
    mesh: &TriangleMesh,
    placements: &[Pose],
    bvh: &OccluderBvh,
    tangent_w_neg: &[bool],
    wind_weights: Option<&[f32]>,
) -> Vec<[u8; 4]> {
    let v_count = mesh.positions.len();
    if v_count == 0 {
        return Vec::new();
    }
    let curvatures = compute_signed_curvature(mesh);
    let mut cut_per_vertex = vec![false; v_count];
    let mut pull_dir = vec![DVec3::ZERO; v_count];
    let mut pull_count = vec![0u32; v_count];
    // Up to six incident face centres per vertex, for the buried-vertex resample below.
    let mut face_centers: Vec<Vec<DVec3>> = vec![Vec::new(); v_count];
    for (face, corners) in mesh.corners().enumerate() {
        if mesh.is_cut(face) {
            for c in corners {
                cut_per_vertex[c] = true;
            }
        }
        let center =
            (mesh.positions[corners[0]] + mesh.positions[corners[1]] + mesh.positions[corners[2]])
                / 3.0;
        for c in corners {
            pull_dir[c] += center - mesh.positions[c];
            pull_count[c] += 1;
            if face_centers[c].len() < 6 {
                face_centers[c].push(center);
            }
        }
    }

    // Deduplicate by quantized `(sample_pos, local_normal)` (`0.5 mm` pos, `1e-3` normal)
    // so UV-seam vertices share identical AO & sky visibility with zero seams, while
    // large architectural quads pull sample origins up to `4.5 cm` away from razor-thin
    // trim/baseboard lips at vertex corners!
    let mut ao_cache: HashMap<([i64; 3], [i32; 3]), [u8; 2]> = HashMap::with_capacity(v_count);
    let active_poses: &[Pose] = if placements.is_empty() {
        &[Pose::default()]
    } else {
        // Cap multi-instance averaging at 8 representative placements so a part
        // placed 200 times in a skyscraper cooks instantaneously while still
        // sampling authentic multi-placement neighborhood AO!
        &placements[..placements.len().min(8)]
    };
    let inv_poses = 1.0 / active_poses.len() as f32;

    let mut out = Vec::with_capacity(v_count);
    for i in 0..v_count {
        let p_raw = mesh.positions[i];
        let n = mesh.normals.get(i).copied().unwrap_or(DVec3::Y);
        let p = if pull_count[i] > 0 {
            let avg_to_center = pull_dir[i] / f64::from(pull_count[i]);
            // Project onto tangent plane perpendicular to `n`.
            let tangent_vec = avg_to_center - n * avg_to_center.dot(n);
            let len = tangent_vec.length();
            if len > 1e-6 {
                let pull = (len * 0.14).min(0.045);
                p_raw + (tangent_vec / len) * pull
            } else {
                p_raw
            }
        } else {
            p_raw
        };
        let key = (
            [
                (p.x * 2000.0).round() as i64,
                (p.y * 2000.0).round() as i64,
                (p.z * 2000.0).round() as i64,
            ],
            [
                (n.x * 1000.0).round() as i32,
                (n.y * 1000.0).round() as i32,
                (n.z * 1000.0).round() as i32,
            ],
        );

        let [ao_u8, sky_u8] = *ao_cache.entry(key).or_insert_with(|| {
            let mut sum_ao = 0.0_f32;
            let mut sum_sky = 0.0_f32;
            for pose in active_poses {
                let wp = pose.transform_point(p).as_vec3();
                let wn = (pose.rotation * n).as_vec3();
                let [mut ao, mut sky, mut buried] = sample_dual_ao_buried(bvh, wp, wn);
                // A vertex buried behind dressing (under a sill, behind a quoin or a
                // stud) would shade the whole triangle it belongs to as if indoors.
                // Its faces are mostly in the open, so sample part way into each
                // and keep the least buried answer.
                if buried > 0.5 {
                    for center in &face_centers[i] {
                        let toward = p_raw + (*center - p_raw) * 0.35;
                        let [a, s, b] =
                            sample_dual_ao_buried(bvh, pose.transform_point(toward).as_vec3(), wn);
                        if b < buried || (b <= buried && s > sky) {
                            ao = a;
                            sky = s;
                            buried = b;
                        }
                    }
                }
                sum_ao += ao;
                sum_sky += sky;
            }
            [
                (sum_ao * inv_poses * 255.0).round().clamp(0.0, 255.0) as u8,
                (sum_sky * inv_poses * 255.0).round().clamp(0.0, 255.0) as u8,
            ]
        });

        let is_cut = u8::from(cut_per_vertex[i]);
        let hand_neg = u8::from(tangent_w_neg.get(i).copied().unwrap_or(false));
        let wind_6 = wind_weights
            .and_then(|w| w.get(i).copied())
            .map_or(0u8, |w| (w.clamp(0.0, 1.0) * 63.0).round() as u8);
        let flags = is_cut | (hand_neg << 1) | (wind_6 << 2);

        out.push([ao_u8, sky_u8, curvatures[i], flags]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Geometry, UvMode, box_uvs, shade_normals};

    #[test]
    fn bvh_distinguishes_open_roof_from_enclosed_room_interior() {
        // Build a closed 6 m x 3 m x 6 m box room `[0..6, 0..3, 0..6]` out of 12 triangles.
        let c = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            Vec3::new(6.0, 0.0, 6.0),
            Vec3::new(0.0, 0.0, 6.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(6.0, 3.0, 0.0),
            Vec3::new(6.0, 3.0, 6.0),
            Vec3::new(0.0, 3.0, 6.0),
        ];
        let tris = [
            // Floor
            [c[0], c[1], c[2]],
            [c[0], c[2], c[3]],
            // Ceiling / Roof
            [c[4], c[6], c[5]],
            [c[4], c[7], c[6]],
            // South z=0
            [c[0], c[5], c[1]],
            [c[0], c[4], c[5]],
            // North z=6
            [c[2], c[7], c[3]],
            [c[2], c[6], c[7]],
            // West x=0
            [c[0], c[3], c[7]],
            [c[0], c[7], c[4]],
            // East x=6
            [c[1], c[6], c[2]],
            [c[1], c[5], c[6]],
        ];
        let bvh = OccluderBvh::build(&tris);

        // Outdoor roof top (`y = 3.0`, `N = +Y`): completely open to sky!
        let [roof_ao, roof_sky] = sample_dual_ao(&bvh, Vec3::new(3.0, 3.0, 3.0), Vec3::Y);
        assert!(roof_ao > 0.98, "roof_ao = {roof_ao}");
        assert!(roof_sky > 0.98, "roof_sky = {roof_sky}");

        // Deep indoor floor centre (`y = 0.0`, `N = +Y`): zero sky escape, high open room AO!
        let [floor_ao, floor_sky] = sample_dual_ao(&bvh, Vec3::new(3.0, 0.0, 3.0), Vec3::Y);
        assert!(floor_ao > 0.85, "open room centre floor_ao = {floor_ao}");
        assert!(floor_sky < 0.02, "enclosed room floor_sky = {floor_sky}");

        // Indoor room bottom corner (`[0.05, 0.0, 0.05]`, `N = +Y`): strong corner crevice AO!
        let [corner_ao, corner_sky] = sample_dual_ao(&bvh, Vec3::new(0.08, 0.0, 0.08), Vec3::Y);
        assert!(
            corner_ao < floor_ao - 0.25,
            "corner crevice ({corner_ao}) must be darker than room centre ({floor_ao})"
        );
        assert!(corner_sky < 0.02);

        // Indoor ceiling (`y = 3.0`, `N = -Y`): strictly zero sky escape!
        let [_ceil_ao, ceil_sky] = sample_dual_ao(&bvh, Vec3::new(3.0, 3.0, 3.0), -Vec3::Y);
        assert!(ceil_sky < 0.02, "enclosed ceiling_sky = {ceil_sky}");
    }

    #[test]
    fn signed_curvature_marks_convex_cube_edges_above_neutral_128() {
        let _ = Geometry::cuboid([1.0, 1.0, 1.0]);
        let positions = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 1.0),
            DVec3::new(0.0, 0.0, 1.0),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(1.0, 1.0, 1.0),
            DVec3::new(0.0, 1.0, 1.0),
        ];
        // Outward CCW faces of `[0..1]^3`:
        let indices = vec![
            // Top (+Y): 4, 7, 6, 5
            4, 7, 6, 4, 6, 5, // Bottom (-Y): 0, 1, 2, 3
            0, 1, 2, 0, 2, 3, // Front (+Z): 3, 2, 6, 7
            3, 2, 6, 3, 6, 7, // Back (-Z): 1, 0, 4, 5
            1, 0, 4, 1, 4, 5, // Right (+X): 2, 1, 5, 6
            2, 1, 5, 2, 5, 6, // Left (-X): 0, 3, 7, 4
            0, 3, 7, 0, 7, 4,
        ];
        let mesh = TriangleMesh {
            normals: vec![DVec3::Y; positions.len()],
            uvs: vec![[0.0; 2]; positions.len()],
            sources: vec![crate::FaceSource::default(); indices.len() / 3],
            positions,
            indices,
            colors: None,
            attributes: std::collections::BTreeMap::new(),
        };
        let _ = (UvMode::Box, box_uvs, shade_normals);
        let curv = compute_signed_curvature(&mesh);
        assert_eq!(curv.len(), mesh.positions.len());
        for &c in &curv {
            assert!(
                c > 155,
                "every convex 90-degree cube corner must have curvature > 155, got {c}"
            );
        }
    }
}
