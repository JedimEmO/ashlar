//! One-level Catmull-Clark quad subdivision with split-seam UV preservation,
//! exact linear morph-delta stencils, skinning weight blending, and region
//! preservation for `LodLevel::Lod0Hero`.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::{eval::normalize_weights, mask::BodyRegion};

/// Result of subdividing a quad cage by one Catmull-Clark level.
pub struct SubdividedCage {
    /// Smoothed topological vertex positions.
    pub positions: Vec<Vec3>,
    /// Per-vertex fallback UV0 coordinates (used when `face_uvs` is empty).
    pub uvs: Vec<Vec2>,
    /// Subdivided face-varying UV pool (preserves UV seams cleanly without
    /// smearing across islands).
    pub uv_pool: Vec<Vec2>,
    /// Per-output-quad corner indices into [`Self::uv_pool`].
    pub face_uvs: Vec<[u32; 4]>,
    /// Interpolated skinning joint indices (top-4).
    pub joint_indices: Vec<[u16; 4]>,
    /// Interpolated normalized skinning weights.
    pub joint_weights: Vec<[f32; 4]>,
    /// Subdivided quads (4× input quad count for pure quads).
    pub quads: Vec<[u32; 4]>,
    /// Preserved [`BodyRegion`] per output quad.
    pub face_regions: Vec<BodyRegion>,
    /// Preserved pack-declared region index per output quad.
    pub face_region_ids: Vec<u16>,
    /// Coarse-vertex lineage for held-region ownership checks.
    pub morph_sources: Vec<MorphSource>,
    /// Compact topological stencil tables so runtime morph deltas can be
    /// subdivided by the exact same Catmull-Clark linear operator as the rest
    /// positions (eliminating C0 creasing on morphed `Lod0Hero` meshes).
    stencil: SubdivStencil,
}

/// How one subdivided vertex maps back to coarse cage vertices.
#[derive(Clone, Copy, Debug)]
pub enum MorphSource {
    /// Original control vertex.
    Vertex(u32),
    /// Edge midpoint.
    Edge(u32, u32),
    /// Face center (`v3 == v2` for triangles).
    Face([u32; 4]),
}

/// Compact edge-to-face adjacency storing up to 2 incident faces without heap
/// allocations per edge.
#[derive(Clone, Copy, Default)]
struct EdgeAdj {
    faces: [usize; 2],
    count: u8,
}

impl EdgeAdj {
    #[inline]
    fn push(&mut self, face: usize) {
        if (self.count as usize) < 2 {
            self.faces[self.count as usize] = face;
        }
        self.count = self.count.saturating_add(1);
    }
}

struct SubdivStencil {
    orig_v: usize,
    quads: Vec<[u32; 4]>,
    edge_keys: Vec<(u32, u32)>,
    edge_adj: Vec<EdgeAdj>,
    vert_faces: Vec<Vec<usize>>,
    vert_edges: Vec<Vec<(u32, u32)>>,
    vert_boundary_neighbors: Vec<Vec<u32>>,
    vert_non_manifold: Vec<bool>,
}

impl SubdividedCage {
    /// Apply the exact Catmull-Clark linear subdivision stencil used for rest
    /// positions to a slice of per-coarse-vertex morph deltas.
    pub fn apply_morph_stencil(&self, coarse_deltas: &[Vec3]) -> Vec<Vec3> {
        let s = &self.stencil;
        let f_count = s.quads.len();
        let e_count = s.edge_keys.len();

        let mut face_d = Vec::with_capacity(f_count);
        for &q in &s.quads {
            let d = if q[2] == q[3] {
                (coarse_deltas[q[0] as usize]
                    + coarse_deltas[q[1] as usize]
                    + coarse_deltas[q[2] as usize])
                    / 3.0
            } else {
                (coarse_deltas[q[0] as usize]
                    + coarse_deltas[q[1] as usize]
                    + coarse_deltas[q[2] as usize]
                    + coarse_deltas[q[3] as usize])
                    * 0.25
            };
            face_d.push(d);
        }

        let mut edge_d = Vec::with_capacity(e_count);
        for (&(a, b), &adj) in s.edge_keys.iter().zip(&s.edge_adj) {
            let da = coarse_deltas[a as usize];
            let db = coarse_deltas[b as usize];
            let d = if adj.count == 2 {
                (da + db + face_d[adj.faces[0]] + face_d[adj.faces[1]]) * 0.25
            } else {
                (da + db) * 0.5
            };
            edge_d.push(d);
        }

        let mut out = Vec::with_capacity(s.orig_v + f_count + e_count);
        for vi in 0..s.orig_v {
            let p = coarse_deltas[vi];
            let b_nbrs = &s.vert_boundary_neighbors[vi];
            let new_d = if s.vert_non_manifold[vi] {
                p
            } else if b_nbrs.len() == 2 {
                p * 0.75
                    + (coarse_deltas[b_nbrs[0] as usize] + coarse_deltas[b_nbrs[1] as usize])
                        * 0.125
            } else if !b_nbrs.is_empty() || s.vert_faces[vi].len() < 3 {
                p
            } else {
                let n = s.vert_faces[vi].len() as f32;
                let mut f_avg = Vec3::ZERO;
                for &fi in &s.vert_faces[vi] {
                    f_avg += face_d[fi];
                }
                f_avg /= n;

                let mut r_avg = Vec3::ZERO;
                let e_len = s.vert_edges[vi].len().max(1) as f32;
                for &(ea, eb) in &s.vert_edges[vi] {
                    r_avg += (coarse_deltas[ea as usize] + coarse_deltas[eb as usize]) * 0.5;
                }
                r_avg /= e_len;

                (f_avg + r_avg * 2.0 + p * (n - 3.0)) / n
            };
            out.push(new_d);
        }
        out.extend_from_slice(&face_d);
        out.extend_from_slice(&edge_d);
        out
    }
}

/// Apply one level of Catmull-Clark subdivision to a quad/triangle cage.
///
/// When `in_face_uvs` is non-empty, UVs are subdivided in face-varying UV space
/// so UV islands and seams stay razor-sharp with zero cross-seam bleeding.
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub fn subdivide_catmull_clark(
    positions: &[Vec3],
    uvs: &[Vec2],
    joint_indices: &[[u16; 4]],
    joint_weights: &[[f32; 4]],
    quads: &[[u32; 4]],
    face_regions: &[BodyRegion],
) -> SubdividedCage {
    let region_ids: Vec<u16> = face_regions.iter().map(|&r| u16::from(r as u8)).collect();
    subdivide_catmull_clark_split_uv(
        positions,
        uvs,
        &[],
        &[],
        joint_indices,
        joint_weights,
        quads,
        face_regions,
        &region_ids,
    )
}

/// Apply one level of Catmull-Clark subdivision with optional split-seam
/// face-varying UVs (`in_uv_pool` + `in_face_uvs`) and pack-declared region IDs.
#[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::similar_names
)]
pub fn subdivide_catmull_clark_split_uv(
    positions: &[Vec3],
    uvs: &[Vec2],
    in_uv_pool: &[Vec2],
    in_face_uvs: &[[u32; 4]],
    joint_indices: &[[u16; 4]],
    joint_weights: &[[f32; 4]],
    quads: &[[u32; 4]],
    face_regions: &[BodyRegion],
    face_region_ids: &[u16],
) -> SubdividedCage {
    let orig_v = positions.len();
    let f_count = quads.len();
    let has_split_uvs = !in_uv_pool.is_empty() && in_face_uvs.len() == f_count;

    // 1. Face points (one per face).
    let mut face_pts = Vec::with_capacity(f_count);
    let mut face_uvs_per_vert = Vec::with_capacity(f_count);
    let mut face_ji = Vec::with_capacity(f_count);
    let mut face_jw = Vec::with_capacity(f_count);

    let mut edge_faces: HashMap<(u32, u32), EdgeAdj> = HashMap::with_capacity(f_count * 2);
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); orig_v];

    for (fi, &q) in quads.iter().enumerate() {
        let is_tri = q[2] == q[3];
        let corners: &[u32] = if is_tri { &q[0..3] } else { &q[0..4] };
        let inv_n = 1.0 / (corners.len() as f32);

        let mut fp = Vec3::ZERO;
        let mut fuv = Vec2::ZERO;
        for &vi in corners {
            let idx = vi as usize;
            if idx < orig_v {
                fp += positions[idx];
                if idx < uvs.len() {
                    fuv += uvs[idx];
                }
                vert_faces[idx].push(fi);
            }
        }
        face_pts.push(fp * inv_n);
        face_uvs_per_vert.push(fuv * inv_n);
        let (ji, jw) = blend_vertex_weights(corners, joint_indices, joint_weights);
        face_ji.push(ji);
        face_jw.push(jw);

        let n = corners.len();
        for k in 0..n {
            let a = corners[k];
            let b = corners[(k + 1) % n];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push(fi);
        }
    }

    // 2. Deterministic edge indices & edge points.
    let mut edge_keys: Vec<(u32, u32)> = edge_faces.keys().copied().collect();
    edge_keys.sort_unstable();
    let mut edge_to_idx: HashMap<(u32, u32), u32> = HashMap::with_capacity(edge_keys.len());
    let mut edge_adj = Vec::with_capacity(edge_keys.len());

    let mut edge_pts = Vec::with_capacity(edge_keys.len());
    let mut edge_uvs = Vec::with_capacity(edge_keys.len());
    let mut edge_ji = Vec::with_capacity(edge_keys.len());
    let mut edge_jw = Vec::with_capacity(edge_keys.len());

    let mut vert_edges: Vec<Vec<(u32, u32)>> = vec![Vec::new(); orig_v];
    let mut vert_boundary_neighbors: Vec<Vec<u32>> = vec![Vec::new(); orig_v];
    let mut vert_non_manifold = vec![false; orig_v];

    for (ei, &key) in edge_keys.iter().enumerate() {
        edge_to_idx.insert(key, ei as u32);
        let (a, b) = key;
        let adj = edge_faces[&key];
        edge_adj.push(adj);
        vert_edges[a as usize].push(key);
        vert_edges[b as usize].push(key);

        let pa = positions[a as usize];
        let pb = positions[b as usize];
        let ep = if adj.count == 2 {
            (pa + pb + face_pts[adj.faces[0]] + face_pts[adj.faces[1]]) * 0.25
        } else if adj.count == 1 {
            vert_boundary_neighbors[a as usize].push(b);
            vert_boundary_neighbors[b as usize].push(a);
            (pa + pb) * 0.5
        } else {
            // Non-manifold edge (>2 incident faces): crease midpoint & pin endpoints.
            vert_non_manifold[a as usize] = true;
            vert_non_manifold[b as usize] = true;
            (pa + pb) * 0.5
        };
        edge_pts.push(ep);
        let uv_a = uvs.get(a as usize).copied().unwrap_or(Vec2::ZERO);
        let uv_b = uvs.get(b as usize).copied().unwrap_or(Vec2::ZERO);
        edge_uvs.push((uv_a + uv_b) * 0.5);
        let (ji, jw) = blend_vertex_weights(&[a, b], joint_indices, joint_weights);
        edge_ji.push(ji);
        edge_jw.push(jw);
    }

    // 3. Reposition original control vertices via Catmull-Clark stencil.
    let total_v = orig_v + f_count + edge_keys.len();
    let mut out_positions = Vec::with_capacity(total_v);
    let mut out_uvs = Vec::with_capacity(total_v);
    let mut out_ji = Vec::with_capacity(total_v);
    let mut out_jw = Vec::with_capacity(total_v);
    let mut morph_sources = Vec::with_capacity(total_v);

    for vi in 0..orig_v {
        let p = positions[vi];
        let b_nbrs = &vert_boundary_neighbors[vi];
        let new_p = if vert_non_manifold[vi] {
            p
        } else if b_nbrs.len() == 2 {
            p * 0.75 + (positions[b_nbrs[0] as usize] + positions[b_nbrs[1] as usize]) * 0.125
        } else if !b_nbrs.is_empty() || vert_faces[vi].len() < 3 {
            // Corner, isolated, or low-valence (<3) vertex stays pinned to avoid
            // negative `(n - 3)` stencil weights.
            p
        } else {
            let n = vert_faces[vi].len() as f32;
            let mut f_avg = Vec3::ZERO;
            for &fi in &vert_faces[vi] {
                f_avg += face_pts[fi];
            }
            f_avg /= n;

            let mut r_avg = Vec3::ZERO;
            let e_len = vert_edges[vi].len().max(1) as f32;
            for &(ea, eb) in &vert_edges[vi] {
                r_avg += (positions[ea as usize] + positions[eb as usize]) * 0.5;
            }
            r_avg /= e_len;

            (f_avg + r_avg * 2.0 + p * (n - 3.0)) / n
        };
        out_positions.push(new_p);
        out_uvs.push(uvs.get(vi).copied().unwrap_or(Vec2::ZERO));
        out_ji.push(joint_indices[vi]);
        out_jw.push(joint_weights[vi]);
        morph_sources.push(MorphSource::Vertex(vi as u32));
    }

    let face_base = orig_v as u32;
    for fi in 0..f_count {
        out_positions.push(face_pts[fi]);
        out_uvs.push(face_uvs_per_vert[fi]);
        out_ji.push(face_ji[fi]);
        out_jw.push(face_jw[fi]);
        morph_sources.push(MorphSource::Face(quads[fi]));
    }

    let edge_base = (orig_v + f_count) as u32;
    for (ei, &(a, b)) in edge_keys.iter().enumerate() {
        out_positions.push(edge_pts[ei]);
        out_uvs.push(edge_uvs[ei]);
        out_ji.push(edge_ji[ei]);
        out_jw.push(edge_jw[ei]);
        morph_sources.push(MorphSource::Edge(a, b));
    }

    // 4. Optional face-varying UV subdivision (zero bleeding across UV seams).
    let mut out_uv_pool = Vec::new();
    let mut out_face_uvs = Vec::new();
    let mut uv_edge_map: HashMap<(u32, u32), u32> = HashMap::new();
    if has_split_uvs {
        out_uv_pool.reserve(in_uv_pool.len() + f_count * 3);
        out_uv_pool.extend_from_slice(in_uv_pool);
        out_face_uvs.reserve(f_count * 4);
    }

    // 5. Emit 4 child quads per input quad (3 child quads per triangle).
    let mut out_quads = Vec::with_capacity(f_count * 4);
    let mut out_regions = Vec::with_capacity(f_count * 4);
    let mut out_region_ids = Vec::with_capacity(f_count * 4);

    for (fi, &q) in quads.iter().enumerate() {
        let is_tri = q[2] == q[3];
        let corners: &[u32] = if is_tri { &q[0..3] } else { &q[0..4] };
        let n = corners.len();
        let fp_idx = face_base + fi as u32;
        let region = face_regions.get(fi).copied().unwrap_or(BodyRegion::Chest);
        let region_id = face_region_ids
            .get(fi)
            .copied()
            .unwrap_or_else(|| u16::from(region as u8));

        let uv_face_idx = if has_split_uvs {
            let fq = in_face_uvs[fi];
            let u_corners: &[u32] = if is_tri { &fq[0..3] } else { &fq[0..4] };
            let mut sum = Vec2::ZERO;
            for &ui in u_corners {
                sum += in_uv_pool.get(ui as usize).copied().unwrap_or(Vec2::ZERO);
            }
            let idx = out_uv_pool.len() as u32;
            out_uv_pool.push(sum / (n as f32));
            idx
        } else {
            0
        };

        for k in 0..n {
            let v = corners[k];
            let v_next = corners[(k + 1) % n];
            let v_prev = corners[(k + n - 1) % n];
            let k_next = if v < v_next { (v, v_next) } else { (v_next, v) };
            let k_prev = if v_prev < v { (v_prev, v) } else { (v, v_prev) };
            let e_next = edge_base + edge_to_idx[&k_next];
            let e_prev = edge_base + edge_to_idx[&k_prev];
            out_quads.push([v, e_next, fp_idx, e_prev]);
            out_regions.push(region);
            out_region_ids.push(region_id);

            if has_split_uvs {
                let fq = in_face_uvs[fi];
                let u_corners: &[u32] = if is_tri { &fq[0..3] } else { &fq[0..4] };
                let u = u_corners[k];
                let u_next = u_corners[(k + 1) % n];
                let u_prev = u_corners[(k + n - 1) % n];
                let mut get_uv_edge = |a: u32, b: u32| -> u32 {
                    let key = if a < b { (a, b) } else { (b, a) };
                    *uv_edge_map.entry(key).or_insert_with(|| {
                        let pa = out_uv_pool.get(a as usize).copied().unwrap_or(Vec2::ZERO);
                        let pb = out_uv_pool.get(b as usize).copied().unwrap_or(Vec2::ZERO);
                        let idx = out_uv_pool.len() as u32;
                        out_uv_pool.push((pa + pb) * 0.5);
                        idx
                    })
                };
                let ue_next = get_uv_edge(u, u_next);
                let ue_prev = get_uv_edge(u_prev, u);
                out_face_uvs.push([u, ue_next, uv_face_idx, ue_prev]);
            }
        }
    }

    SubdividedCage {
        positions: out_positions,
        uvs: out_uvs,
        uv_pool: out_uv_pool,
        face_uvs: out_face_uvs,
        joint_indices: out_ji,
        joint_weights: out_jw,
        quads: out_quads,
        face_regions: out_regions,
        face_region_ids: out_region_ids,
        morph_sources,
        stencil: SubdivStencil {
            orig_v,
            quads: quads.to_vec(),
            edge_keys,
            edge_adj,
            vert_faces,
            vert_edges,
            vert_boundary_neighbors,
            vert_non_manifold,
        },
    }
}

#[allow(clippy::similar_names)]
fn blend_vertex_weights(
    verts: &[u32],
    all_ji: &[[u16; 4]],
    all_jw: &[[f32; 4]],
) -> ([u16; 4], [f32; 4]) {
    let mut accum: Vec<(u16, f32)> = Vec::with_capacity(16);
    let inv = 1.0 / (verts.len().max(1) as f32);
    for &vi in verts {
        let Some(&ji) = all_ji.get(vi as usize) else {
            continue;
        };
        let Some(&jw) = all_jw.get(vi as usize) else {
            continue;
        };
        for k in 0..4 {
            let w = jw[k] * inv;
            if w <= 1e-6 {
                continue;
            }
            if let Some(entry) = accum.iter_mut().find(|(j, _)| *j == ji[k]) {
                entry.1 += w;
            } else {
                accum.push((ji[k], w));
            }
        }
    }
    accum.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out_j = [0u16; 4];
    let mut out_w = [0.0f32; 4];
    for (slot, &(j, w)) in accum.iter().take(4).enumerate() {
        out_j[slot] = j;
        out_w[slot] = w;
    }
    (out_j, normalize_weights(out_w))
}
