//! One-level Catmull-Clark quad subdivision with UV, skinning weight, and
//! `BodyRegion` preservation for `LodLevel::Lod0Hero`.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::{eval::normalize_weights, mask::BodyRegion};

/// Result of subdividing a quad cage by one Catmull-Clark level.
pub struct SubdividedCage {
    /// Smoothed vertex positions.
    pub positions: Vec<Vec3>,
    /// Interpolated UV0 coordinates.
    pub uvs: Vec<Vec2>,
    /// Interpolated skinning joint indices (top-4).
    pub joint_indices: Vec<[u16; 4]>,
    /// Interpolated normalized skinning weights.
    pub joint_weights: Vec<[f32; 4]>,
    /// Subdivided quads (4× input quad count for pure quads).
    pub quads: Vec<[u32; 4]>,
    /// Preserved [`BodyRegion`] per output quad.
    pub face_regions: Vec<BodyRegion>,
    /// Vertex lineage (`None` or source vertex indices & equal weights) for
    /// transferring sparse `ARKit` morph deltas smoothly onto subdivided verts.
    pub morph_sources: Vec<MorphSource>,
}

/// How one subdivided vertex inherits morph deltas from the coarse cage.
#[derive(Clone, Copy, Debug)]
pub enum MorphSource {
    /// Original control vertex (inherits coarse vertex delta directly).
    Vertex(u32),
    /// Edge midpoint (average of two coarse vertices).
    Edge(u32, u32),
    /// Face center (average of quad corners; `v3 == v2` for triangles).
    Face([u32; 4]),
}

/// Apply one level of Catmull-Clark subdivision to a quad/triangle cage.
///
/// Open boundary edges (such as eye openings or mouth slits) use boundary
/// smoothing rules so openings never collapse or tear.
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub fn subdivide_catmull_clark(
    positions: &[Vec3],
    uvs: &[Vec2],
    joint_indices: &[[u16; 4]],
    joint_weights: &[[f32; 4]],
    quads: &[[u32; 4]],
    face_regions: &[BodyRegion],
) -> SubdividedCage {
    let orig_v = positions.len();
    let f_count = quads.len();

    // 1. Face points (one per face).
    let mut face_pts = Vec::with_capacity(f_count);
    let mut face_uvs = Vec::with_capacity(f_count);
    let mut face_ji = Vec::with_capacity(f_count);
    let mut face_jw = Vec::with_capacity(f_count);

    // Track undirected edge -> (adjacent face indices, edge index)
    let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::with_capacity(f_count * 2);
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); orig_v];

    for (fi, &q) in quads.iter().enumerate() {
        let is_tri = q[2] == q[3];
        let corners: &[u32] = if is_tri { &q[0..3] } else { &q[0..4] };
        let inv_n = 1.0 / (corners.len() as f32);

        let mut fp = Vec3::ZERO;
        let mut fuv = Vec2::ZERO;
        for &vi in corners {
            fp += positions[vi as usize];
            fuv += uvs[vi as usize];
            vert_faces[vi as usize].push(fi);
        }
        face_pts.push(fp * inv_n);
        face_uvs.push(fuv * inv_n);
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

    // 2. Assign deterministic edge indices & compute edge points.
    let mut edge_keys: Vec<(u32, u32)> = edge_faces.keys().copied().collect();
    edge_keys.sort_unstable();
    let mut edge_to_idx: HashMap<(u32, u32), u32> = HashMap::with_capacity(edge_keys.len());

    let mut edge_pts = Vec::with_capacity(edge_keys.len());
    let mut edge_uvs = Vec::with_capacity(edge_keys.len());
    let mut edge_ji = Vec::with_capacity(edge_keys.len());
    let mut edge_jw = Vec::with_capacity(edge_keys.len());

    // Track per-vertex incident edges and boundary edges.
    let mut vert_edges: Vec<Vec<(u32, u32)>> = vec![Vec::new(); orig_v];
    let mut vert_boundary_neighbors: Vec<Vec<u32>> = vec![Vec::new(); orig_v];

    for (ei, &key) in edge_keys.iter().enumerate() {
        edge_to_idx.insert(key, ei as u32);
        let (a, b) = key;
        let adj = &edge_faces[&key];
        vert_edges[a as usize].push(key);
        vert_edges[b as usize].push(key);

        let pa = positions[a as usize];
        let pb = positions[b as usize];
        let ep = if adj.len() == 2 {
            (pa + pb + face_pts[adj[0]] + face_pts[adj[1]]) * 0.25
        } else {
            vert_boundary_neighbors[a as usize].push(b);
            vert_boundary_neighbors[b as usize].push(a);
            (pa + pb) * 0.5
        };
        edge_pts.push(ep);
        edge_uvs.push((uvs[a as usize] + uvs[b as usize]) * 0.5);
        let (ji, jw) = blend_vertex_weights(&[a, b], joint_indices, joint_weights);
        edge_ji.push(ji);
        edge_jw.push(jw);
    }

    // 3. Reposition original control vertices via Catmull-Clark stencil.
    let mut out_positions = Vec::with_capacity(orig_v + f_count + edge_keys.len());
    let mut out_uvs = Vec::with_capacity(orig_v + f_count + edge_keys.len());
    let mut out_ji = Vec::with_capacity(orig_v + f_count + edge_keys.len());
    let mut out_jw = Vec::with_capacity(orig_v + f_count + edge_keys.len());
    let mut morph_sources = Vec::with_capacity(orig_v + f_count + edge_keys.len());

    for vi in 0..orig_v {
        let p = positions[vi];
        let b_nbrs = &vert_boundary_neighbors[vi];
        let new_p = if b_nbrs.len() == 2 {
            // Smooth boundary crease rule: 3/4 P + 1/8 (B0 + B1)
            p * 0.75 + (positions[b_nbrs[0] as usize] + positions[b_nbrs[1] as usize]) * 0.125
        } else if !b_nbrs.is_empty() || vert_faces[vi].is_empty() {
            // Corner or isolated vertex stays pinned.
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
        out_uvs.push(uvs[vi]);
        out_ji.push(joint_indices[vi]);
        out_jw.push(joint_weights[vi]);
        morph_sources.push(MorphSource::Vertex(vi as u32));
    }

    // Append face points (`orig_v .. orig_v + f_count`)
    let face_base = orig_v as u32;
    for fi in 0..f_count {
        out_positions.push(face_pts[fi]);
        out_uvs.push(face_uvs[fi]);
        out_ji.push(face_ji[fi]);
        out_jw.push(face_jw[fi]);
        morph_sources.push(MorphSource::Face(quads[fi]));
    }

    // Append edge points (`orig_v + f_count ..`)
    let edge_base = (orig_v + f_count) as u32;
    for (ei, &(a, b)) in edge_keys.iter().enumerate() {
        out_positions.push(edge_pts[ei]);
        out_uvs.push(edge_uvs[ei]);
        out_ji.push(edge_ji[ei]);
        out_jw.push(edge_jw[ei]);
        morph_sources.push(MorphSource::Edge(a, b));
    }

    // 4. Emit 4 child quads per input quad (3 child quads per triangle).
    let mut out_quads = Vec::with_capacity(f_count * 4);
    let mut out_regions = Vec::with_capacity(f_count * 4);

    for (fi, (&q, &region)) in quads.iter().zip(face_regions).enumerate() {
        let is_tri = q[2] == q[3];
        let corners: &[u32] = if is_tri { &q[0..3] } else { &q[0..4] };
        let n = corners.len();
        let fp_idx = face_base + fi as u32;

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
        }
    }

    SubdividedCage {
        positions: out_positions,
        uvs: out_uvs,
        joint_indices: out_ji,
        joint_weights: out_jw,
        quads: out_quads,
        face_regions: out_regions,
        morph_sources,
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
        let ji = all_ji[vi as usize];
        let jw = all_jw[vi as usize];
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
