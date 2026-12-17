//! Spatial-grid-accelerated ray casting against body or garment triangle meshes.

use std::collections::HashMap;

use ashlar_people::{BakedMesh, BodyRegionMask};
use glam::{IVec3, Vec3};

use crate::BodyProfile;

const GRID_CELL_M: f32 = 0.06;

/// Ray intersections against a selected set of body or garment triangles,
/// accelerated by a 3D uniform spatial voxel grid with exact 3D DDA traversal.
pub(crate) struct RaySurface {
    tris: Vec<[Vec3; 3]>,
    grid: HashMap<IVec3, Vec<u32>>,
    bounds_min: Vec3,
    bounds_max: Vec3,
    inv_cell: f32,
}

impl RaySurface {
    pub(crate) fn new(profile: &BodyProfile<'_>, mask: BodyRegionMask) -> Self {
        let mut tris = Vec::new();
        for (&q, &r) in profile
            .canonical
            .quads
            .iter()
            .zip(&profile.canonical.face_regions)
        {
            if mask.contains(r) {
                let [a, b, c, d] = q.map(|i| profile.deformed[i as usize]);
                tris.push([a, b - a, c - a]);
                if q[2] != q[3] {
                    tris.push([a, c - a, d - a]);
                }
            }
        }
        Self::from_tris(tris)
    }

    pub(crate) fn from_mesh(mesh: &BakedMesh) -> Self {
        let tris = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|tri| {
                let [a, b, c] = tri.map(|index| mesh.positions[index as usize]);
                [a, b - a, c - a]
            })
            .collect();
        Self::from_tris(tris)
    }

    fn from_tris(tris: Vec<[Vec3; 3]>) -> Self {
        let inv_cell = 1.0 / GRID_CELL_M;
        let mut bounds_min = Vec3::splat(f32::INFINITY);
        let mut bounds_max = Vec3::splat(f32::NEG_INFINITY);
        let mut grid: HashMap<IVec3, Vec<u32>> = HashMap::with_capacity(tris.len() / 4);
        for (idx, &[a, ab, ac]) in tris.iter().enumerate() {
            let b = a + ab;
            let c = a + ac;
            let tmin = a.min(b).min(c);
            let tmax = a.max(b).max(c);
            bounds_min = bounds_min.min(tmin);
            bounds_max = bounds_max.max(tmax);
            let lo = (tmin * inv_cell).floor().as_ivec3();
            let hi = (tmax * inv_cell).floor().as_ivec3();
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        grid.entry(IVec3::new(x, y, z))
                            .or_default()
                            .push(idx as u32);
                    }
                }
            }
        }
        Self {
            tris,
            grid,
            bounds_min,
            bounds_max,
            inv_cell,
        }
    }

    #[inline]
    fn intersect_tri(&self, idx: usize, origin: Vec3, dir: Vec3, limit: f32) -> Option<f32> {
        let [a, ab, ac] = self.tris[idx];
        let cross = dir.cross(ac);
        let det = ab.dot(cross);
        if det.abs() < 1e-9 {
            return None;
        }
        let inv_det = 1.0 / det;
        let from = origin - a;
        let u = from.dot(cross) * inv_det;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let perp = from.cross(ab);
        let v = dir.dot(perp) * inv_det;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let depth = ac.dot(perp) * inv_det;
        (depth > 0.0 && depth < limit).then_some(depth)
    }

    /// How far from `origin` along `dir` the surface reaches at its furthest, within
    /// `limit`: the outermost of its crossings, where [`Self::radius`] is the first. Two
    /// thighs seen from between them are crossed twice each, and a skirt hangs outside
    /// the last.
    pub(crate) fn reach(&self, origin: Vec3, dir: Vec3, limit: f32) -> Option<f32> {
        self.radius(origin + dir * limit, -dir, limit)
            .map(|inward| limit - inward)
    }

    pub(crate) fn radius(&self, origin: Vec3, dir: Vec3, limit: f32) -> Option<f32> {
        if self.tris.is_empty() || limit <= 0.0 {
            return None;
        }
        // Fast AABB slab clip to find the ray's entry/exit segment `[t_enter, t_exit]`.
        let mut t_enter = 0.0_f32;
        let mut t_exit = limit;
        let eps = 1e-4_f32;
        let bmin = self.bounds_min - Vec3::splat(eps);
        let bmax = self.bounds_max + Vec3::splat(eps);
        for axis in 0..3 {
            let o = origin[axis];
            let d = dir[axis];
            if d.abs() < 1e-9 {
                if o < bmin[axis] || o > bmax[axis] {
                    return None;
                }
            } else {
                let inv_d = 1.0 / d;
                let mut t0 = (bmin[axis] - o) * inv_d;
                let mut t1 = (bmax[axis] - o) * inv_d;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                t_enter = t_enter.max(t0);
                t_exit = t_exit.min(t1);
                if t_enter > t_exit {
                    return None;
                }
            }
        }

        // 3D Amanatides-Woo DDA voxel walk from `t_enter` up to `nearest.min(t_exit)`.
        let start = origin + dir * t_enter;
        let mut cell = (start * self.inv_cell).floor().as_ivec3();
        let mut step = IVec3::ZERO;
        let mut t_max = Vec3::splat(f32::INFINITY);
        let mut t_delta = Vec3::splat(f32::INFINITY);
        for axis in 0..3 {
            let d = dir[axis];
            if d > 1e-9 {
                step[axis] = 1;
                let next_border = ((cell[axis] + 1) as f32) * GRID_CELL_M;
                t_max[axis] = t_enter + (next_border - start[axis]) / d;
                t_delta[axis] = GRID_CELL_M / d;
            } else if d < -1e-9 {
                step[axis] = -1;
                let next_border = (cell[axis] as f32) * GRID_CELL_M;
                t_max[axis] = t_enter + (next_border - start[axis]) / d;
                t_delta[axis] = -GRID_CELL_M / d;
            }
        }

        let mut nearest = limit;
        let mut t_curr = t_enter;
        // A segment crosses one cell per border on each axis, so it visits at most its
        // extent in cells summed over the three axes, plus the cell it starts in on each.
        // The grid's own extent bounds the same count for a segment as long as the grid.
        let along = (t_exit - t_enter) * self.inv_cell * dir.abs().element_sum();
        let across = ((self.bounds_max - self.bounds_min) * self.inv_cell).element_sum();
        let max_steps = along.min(across).ceil() as usize + 4;
        for _ in 0..max_steps {
            if t_curr > nearest || t_curr > t_exit {
                break;
            }
            if let Some(bucket) = self.grid.get(&cell) {
                for &ti in bucket {
                    if let Some(d) = self.intersect_tri(ti as usize, origin, dir, nearest) {
                        nearest = d;
                    }
                }
            }
            if t_max.x <= t_max.y && t_max.x <= t_max.z {
                t_curr = t_max.x;
                t_max.x += t_delta.x;
                cell.x += step.x;
            } else if t_max.y <= t_max.z {
                t_curr = t_max.y;
                t_max.y += t_delta.y;
                cell.y += step.y;
            } else {
                t_curr = t_max.z;
                t_max.z += t_delta.z;
                cell.z += step.z;
            }
        }
        (nearest < limit).then_some(nearest)
    }

    #[cfg(test)]
    fn radius_brute_force(&self, origin: Vec3, dir: Vec3, limit: f32) -> Option<f32> {
        let mut nearest = limit;
        for i in 0..self.tris.len() {
            if let Some(d) = self.intersect_tri(i, origin, dir, nearest) {
                nearest = d;
            }
        }
        (nearest < limit).then_some(nearest)
    }
}

#[cfg(test)]
mod tests {
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    use super::*;

    #[test]
    fn grid_dda_matches_brute_force_ray_intersections_exactly() {
        let pack = build_synthetic_pack();
        let ch = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("generate");
        let profile =
            BodyProfile::build(&pack.mesh, &ch.deformed_canonical_positions, &ch.skeleton);
        let surf = RaySurface::new(&profile, BodyRegionMask::TORSO);
        for yi in 0..12 {
            let y = 0.95 + (yi as f32) * 0.045;
            for ai in 0..16 {
                let ang = (ai as f32) * (std::f32::consts::TAU / 16.0);
                let dir = Vec3::new(ang.sin(), 0.05 * (ang * 2.0).cos(), ang.cos()).normalize();
                let origin = Vec3::new(0.0, y, 0.0);
                let fast = surf.radius(origin, dir, 0.6);
                let ref_d = surf.radius_brute_force(origin, dir, 0.6);
                match (fast, ref_d) {
                    (Some(a), Some(b)) => assert!(
                        (a - b).abs() < 1e-5,
                        "DDA hit {a} != brute-force {b} at y={y}, ang={ang}"
                    ),
                    (None, None) => {}
                    _ => panic!("DDA ({fast:?}) disagreed with brute force ({ref_d:?})"),
                }
            }
        }
    }

    /// A ray along a full 3D diagonal crosses about 1.7 times as many cells as its length
    /// in cells, so a walk bounded by its length stops short of a far hit.
    #[test]
    fn a_long_diagonal_ray_reaches_the_far_corner() {
        let far = Vec3::splat(1.2);
        let normal = Vec3::ONE.normalize();
        let side = normal.cross(Vec3::Y).normalize() * 0.05;
        let up = normal.cross(side);
        let near = Vec3::splat(-0.05);
        let tris = vec![
            [far - side - up, side * 2.0, side + up * 2.0],
            [near, Vec3::X * 0.01, Vec3::Y * 0.01],
        ];
        let surf = RaySurface::from_tris(tris);
        let hit = surf.radius(Vec3::ZERO, normal, 3.0);
        let reference = surf.radius_brute_force(Vec3::ZERO, normal, 3.0);
        assert!(reference.is_some());
        assert_eq!(hit, reference);
    }
}
