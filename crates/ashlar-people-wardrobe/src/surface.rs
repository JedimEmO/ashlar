use ashlar_people::{BakedMesh, BodyRegionMask};
use glam::Vec3;

use crate::BodyProfile;

/// Ray intersections against a selected set of body regions.
pub(crate) struct RaySurface(Vec<[Vec3; 3]>);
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
        Self(tris)
    }

    pub(crate) fn from_mesh(mesh: &BakedMesh) -> Self {
        Self(
            mesh.indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| {
                    let [a, b, c] = tri.map(|index| mesh.positions[index as usize]);
                    [a, b - a, c - a]
                })
                .collect(),
        )
    }

    pub(crate) fn radius(&self, origin: Vec3, dir: Vec3, limit: f32) -> Option<f32> {
        let mut nearest = limit;
        for &[a, ab, ac] in &self.0 {
            let cross = dir.cross(ac);
            let det = ab.dot(cross);
            if det.abs() < 1e-9 {
                continue;
            }
            let from = origin - a;
            let u = from.dot(cross) / det;
            let perp = from.cross(ab);
            let v = dir.dot(perp) / det;
            let depth = ac.dot(perp) / det;
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && depth > 0.0 && depth < nearest {
                nearest = depth;
            }
        }
        (nearest < limit).then_some(nearest)
    }
}
