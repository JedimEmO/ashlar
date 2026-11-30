//! A pair of orthographic silhouettes for a tree beyond the last building band.
use ashlar::{FaceSource, TriangleMesh};
use glam::DVec3;

/// Slice the actual crown in two views. At 250 m a 30 cm slice is about a
/// pixel tall. The crossed profiles keep their width as a viewer turns.
pub(super) fn crown(leaves: &TriangleMesh) -> TriangleMesh {
    let low = leaves
        .positions
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    let high = leaves
        .positions
        .iter()
        .map(|p| p.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut mesh = TriangleMesh::default();
    for axis in [DVec3::X, DVec3::Z] {
        let mut previous: Option<[DVec3; 2]> = None;
        for row in 0..=16 {
            // Sample just inside the tips to avoid a zero-area cap.
            let y = low + (high - low) * (f64::from(row) / 16.0).clamp(0.001, 0.999);
            let mut left = f64::INFINITY;
            let mut right = -left;
            for triangle in leaves.triangles() {
                for edge in 0..3 {
                    let a = triangle[edge];
                    let b = triangle[(edge + 1) % 3];
                    if (a.y > y) != (b.y > y) {
                        let across = a.lerp(b, (y - a.y) / (b.y - a.y)).dot(axis);
                        left = left.min(across);
                        right = right.max(across);
                    }
                }
            }
            if left >= right {
                previous = None;
                continue;
            }
            let ends = [axis * left + DVec3::Y * y, axis * right + DVec3::Y * y];
            if let Some([a, b]) = previous {
                let [c, d] = ends;
                for corners in [[a, b, d], [a, d, c], [a, d, b], [a, c, d]] {
                    let normal = (corners[1] - corners[0])
                        .cross(corners[2] - corners[0])
                        .normalize();
                    mesh.push_triangle(
                        corners,
                        [normal; 3],
                        corners.map(|p| [p.dot(axis), p.y]),
                        FaceSource::BODY,
                    );
                }
            }
            previous = Some(ends);
        }
    }
    mesh
}
