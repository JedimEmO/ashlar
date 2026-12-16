//! Tangent-frame barycentric conforming garment fitting & weight transfer.
//!
//! Upgraded over raw `.mhclo`: vertex offsets relative to the nearest canonical
//! body triangle are stored in that triangle's orthonormal `(T, B, N)` frame so
//! offsets rotate naturally with body curvature across extreme proportions.

use std::collections::HashMap;

use ashlar_people::{
    BakedMesh, BodyRegionMask, CanonicalMesh, HairClipMode, MaterialBinding,
    compute_mikktspace_tangents, compute_smooth_normals, normalize_weights,
};
use glam::{IVec3, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Clothing stacking layer driving automatic radial clearance push-out.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum GarmentLayer {
    /// Underwear / skin-tight base layer (+1 mm).
    Base = 0,
    /// Tunics, shirts, trousers (+5 mm).
    #[default]
    Mid = 1,
    /// Coats, gambesons, surcoats (+11 mm).
    Outer = 2,
    /// Flexible armour overlays / chainmail (+16 mm).
    Armor = 3,
}

impl GarmentLayer {
    /// Default radial clearance above bare skin in metres.
    pub const fn default_clearance_m(self) -> f32 {
        match self {
            Self::Base => 0.001,
            Self::Mid => 0.005,
            Self::Outer => 0.011,
            Self::Armor => 0.016,
        }
    }
}

/// One garment vertex bound to a canonical base-mesh triangle in local `(T, B, N)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BarycentricBinding {
    /// Canonical base-mesh vertex indices forming the reference triangle.
    pub tri: [u32; 3],
    /// Clamped barycentric weights (`w0 + w1 + w2 == 1.0`).
    pub weights: [f32; 3],
    /// Local offset `[tangent, bitangent, normal]` in metres relative to the triangle frame.
    pub tbn_offset: [f32; 3],
}

/// Pre-bound conforming garment ready to fit onto any character generated from
/// the same canonical topology.
#[derive(Clone, Debug)]
pub struct ConformingGarment {
    /// Garment name (e.g. `"linen_tunic"`).
    pub name: String,
    /// Stacking layer (determines default clearance).
    pub layer: GarmentLayer,
    /// Additional user radial clearance in metres.
    pub extra_clearance_m: f32,
    /// Body regions hidden underneath this garment.
    pub occludes: BodyRegionMask,
    /// Hair interaction mode (e.g. hood).
    pub hair_mode: HairClipMode,
    /// Per-vertex barycentric bindings onto the canonical body.
    pub bindings: Vec<BarycentricBinding>,
    /// Garment UV0 coordinates.
    pub uvs: Vec<Vec2>,
    /// Garment triangle indices.
    pub indices: Vec<u32>,
    /// Material binding (e.g. `ashlar` key `"linen:tunic"`).
    pub material: MaterialBinding,
}

/// Spatial index shared by canonical garment binding and fitted pattern panels.
pub(crate) struct TriangleSurface<'a> {
    positions: &'a [Vec3],
    triangles: Vec<[usize; 3]>,
    grid: HashMap<IVec3, Vec<usize>>,
    cell_size: f32,
}

impl<'a> TriangleSurface<'a> {
    pub(crate) fn new(
        positions: &'a [Vec3],
        quads: impl Iterator<Item = [u32; 4]>,
        cell_size: f32,
    ) -> Self {
        let mut grid: HashMap<IVec3, Vec<usize>> = HashMap::new();
        let mut triangles = Vec::new();
        for quad in quads {
            let [a, b, c, d] = quad.map(|id| id as usize);
            for tri in [[a, b, c], [a, c, d]] {
                if tri[1] == tri[2] {
                    continue;
                }
                let [first, second, third] = tri.map(|i| positions[i]);
                let lo = (first.min(second).min(third) / cell_size)
                    .floor()
                    .as_ivec3();
                let hi = (first.max(second).max(third) / cell_size)
                    .floor()
                    .as_ivec3();
                for z in lo.z..=hi.z {
                    for y in lo.y..=hi.y {
                        for x in lo.x..=hi.x {
                            grid.entry(IVec3::new(x, y, z))
                                .or_default()
                                .push(triangles.len());
                        }
                    }
                }
                triangles.push(tri);
            }
        }
        Self {
            positions,
            triangles,
            grid,
            cell_size,
        }
    }

    pub(crate) fn nearest(&self, pos: Vec3) -> Option<([usize; 3], Vec3, [f32; 3])> {
        let cell = (pos / self.cell_size).floor().as_ivec3();
        let mut best = None;
        let mut closest = f32::INFINITY;
        let consider = |tri: [usize; 3],
                        closest: &mut f32,
                        best: &mut Option<([usize; 3], Vec3, [f32; 3])>| {
            let [a, b, c] = tri.map(|i| self.positions[i]);
            let (point, bary) = closest_point_on_triangle(pos, a, b, c);
            let distance = point.distance_squared(pos);
            if distance < *closest {
                *closest = distance;
                *best = Some((tri, point, bary));
            }
        };
        // Expand grid shell rings until guaranteed no closer triangle can lie outside the
        // searched cube (fixes boundary misses when a vertex sits near a cell face/corner
        // and the nearest hit inside the 3×3×3 cube exceeds `cell_size`).
        let mut ring = 1i32;
        while ring <= 3 {
            for z in -ring..=ring {
                for y in -ring..=ring {
                    for x in -ring..=ring {
                        if ring > 1 && x.abs() < ring && y.abs() < ring && z.abs() < ring {
                            continue;
                        }
                        if let Some(bucket) = self.grid.get(&(cell + IVec3::new(x, y, z))) {
                            for &index in bucket {
                                consider(self.triangles[index], &mut closest, &mut best);
                            }
                        }
                    }
                }
            }
            // Minimum possible distance from `pos` (inside `cell`) to any cell strictly
            // outside `[-ring..=ring]^3` is `(ring as f32) * self.cell_size`.
            let safe_r = (ring as f32) * self.cell_size;
            if closest <= safe_r * safe_r {
                return best;
            }
            ring += 1;
        }
        // Fallback exact sweep for outliers more than 3 cells away from the body mesh.
        for &tri in &self.triangles {
            consider(tri, &mut closest, &mut best);
        }
        best
    }
}

/// Bind a garment mesh authored on the neutral canonical body into a reusable
/// [`ConformingGarment`].
#[allow(clippy::too_many_arguments)]
pub fn bind_garment_to_canonical(
    name: impl Into<String>,
    layer: GarmentLayer,
    occludes: BodyRegionMask,
    hair_mode: HairClipMode,
    garment_positions: &[Vec3],
    garment_uvs: Vec<Vec2>,
    garment_indices: Vec<u32>,
    material: MaterialBinding,
    canonical: &CanonicalMesh,
) -> ConformingGarment {
    let surface = TriangleSurface::new(&canonical.positions, canonical.quads.iter().copied(), 0.06);
    let mut bindings = Vec::with_capacity(garment_positions.len());
    for &gp in garment_positions {
        let (best_tri, best_pt, best_w) = surface
            .nearest(gp)
            .expect("garment binding requires a nonempty canonical body");
        let p0 = canonical.positions[best_tri[0]];
        let p1 = canonical.positions[best_tri[1]];
        let p2 = canonical.positions[best_tri[2]];
        let (t, b, n) = triangle_tbn(p0, p1, p2);
        let delta = gp - best_pt;
        bindings.push(BarycentricBinding {
            tri: best_tri.map(|i| i as u32),
            weights: best_w,
            tbn_offset: [delta.dot(t), delta.dot(b), delta.dot(n)],
        });
    }

    ConformingGarment {
        name: name.into(),
        layer,
        extra_clearance_m: 0.0,
        occludes,
        hair_mode,
        bindings,
        uvs: garment_uvs,
        indices: garment_indices,
        material,
    }
}

/// Fit a bound [`ConformingGarment`] onto a deformed character body, transfer
/// smooth skinning weights, and compute normals & `MikkTSpace` tangents.
pub fn fit_conforming_garment(
    garment: &ConformingGarment,
    canonical: &CanonicalMesh,
    deformed_positions: &[Vec3],
    stack_clearance_m: f32,
) -> BakedMesh {
    let v_count = garment.bindings.len();
    let mut positions = Vec::with_capacity(v_count);
    let mut joint_indices = Vec::with_capacity(v_count);
    let mut joint_weights = Vec::with_capacity(v_count);

    let extra_n = garment.extra_clearance_m + stack_clearance_m;

    for bind in &garment.bindings {
        let i0 = bind.tri[0] as usize;
        let i1 = bind.tri[1] as usize;
        let i2 = bind.tri[2] as usize;
        let p0 = deformed_positions[i0];
        let p1 = deformed_positions[i1];
        let p2 = deformed_positions[i2];

        let base_pt = p0 * bind.weights[0] + p1 * bind.weights[1] + p2 * bind.weights[2];
        let (t, b, n) = triangle_tbn(p0, p1, p2);
        let pos = base_pt
            + t * bind.tbn_offset[0]
            + b * bind.tbn_offset[1]
            + n * (bind.tbn_offset[2] + extra_n);
        positions.push(pos);

        let (ji, jw) = transfer_triangle_weights(
            [i0, i1, i2],
            bind.weights,
            &canonical.joint_indices,
            &canonical.joint_weights,
        );
        joint_indices.push(ji);
        joint_weights.push(jw);
    }

    let normals = compute_smooth_normals(&positions, &garment.indices);
    let tangents =
        compute_mikktspace_tangents(&positions, &normals, &garment.uvs, &garment.indices);

    BakedMesh {
        name: garment.name.clone(),
        positions,
        normals,
        tangents,
        uvs: garment.uvs.clone(),
        indices: garment.indices.clone(),
        joint_indices,
        joint_weights,
        morph_targets: Vec::new(),
        material: garment.material.clone(),
        colors: Vec::new(),
    }
}

fn triangle_tbn(p0: Vec3, p1: Vec3, p2: Vec3) -> (Vec3, Vec3, Vec3) {
    let e1 = p1 - p0;
    let e2 = p2 - p0;
    let n = e1.cross(e2).normalize_or(Vec3::Y);
    let t = e1.normalize_or(if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X });
    let t_ortho = (t - n * t.dot(n)).normalize_or(Vec3::X);
    let b = n.cross(t_ortho).normalize_or(Vec3::Z);
    (t_ortho, b, n)
}

/// Closest point on triangle `(a, b, c)` to point `p` plus its barycentric weights.
/// (Ericson, *Real-Time Collision Detection*, §5.1.5.)
#[allow(clippy::many_single_char_names)]
fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f32; 3]) {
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

    let denom = 1.0 / (va + vb + vc).max(1e-12);
    let v = vb * denom;
    let w = vc * denom;
    let u = (1.0 - v - w).max(0.0);
    (a * u + b * v + c * w, [u, v, w])
}

/// Barycentrically blend the 4-bone influences of 3 vertices and keep top-4 normalized.
pub(crate) fn transfer_triangle_weights(
    tri: [usize; 3],
    bw: [f32; 3],
    all_joints: &[[u16; 4]],
    all_weights: &[[f32; 4]],
) -> ([u16; 4], [f32; 4]) {
    let mut accum: Vec<(u16, f32)> = Vec::with_capacity(12);
    for (corner_idx, &v) in tri.iter().enumerate() {
        let corner_w = bw[corner_idx];
        if corner_w <= 1e-6 {
            continue;
        }
        let ji = all_joints[v];
        let jw = all_weights[v];
        for k in 0..4 {
            let contrib = jw[k] * corner_w;
            if contrib <= 1e-6 {
                continue;
            }
            if let Some(entry) = accum.iter_mut().find(|(j, _)| *j == ji[k]) {
                entry.1 += contrib;
            } else {
                accum.push((ji[k], contrib));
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
