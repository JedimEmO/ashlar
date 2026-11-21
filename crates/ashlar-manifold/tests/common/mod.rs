//! Mesh measures and a cook's tangents, shared by the crate's tests.
#![allow(dead_code, reason = "each test file uses part of it")]

use std::collections::BTreeMap;

use ashlar::{TangentInput, TriangleMesh};
use glam::DVec3;

/// The signed volume a closed surface encloses.
pub fn volume(mesh: &TriangleMesh) -> f64 {
    mesh.triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

/// The area of one triangle.
pub fn triangle_area([a, b, c]: [DVec3; 3]) -> f64 {
    (b - a).cross(c - a).length() * 0.5
}

/// The surface area of a mesh.
pub fn area(mesh: &TriangleMesh) -> f64 {
    mesh.triangles().map(triangle_area).sum()
}

/// The edges the triangles of `meshes` leave open, once their end points are
/// quantised to `1 / scale` metres: an edge between two positions is open
/// unless as many triangles run it one way as the other. Vertices split at
/// creases are matched by position, and an edge whose ends quantise to one
/// point is skipped.
pub fn open_edges<'a>(meshes: impl IntoIterator<Item = &'a TriangleMesh>, scale: f64) -> usize {
    #[expect(clippy::cast_possible_truncation, reason = "quantised positions")]
    let key = |p: DVec3| [p.x, p.y, p.z].map(|v| (v * scale).round() as i64);
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for mesh in meshes {
        for corners in mesh.corners() {
            let points = corners.map(|index| key(mesh.positions[index]));
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (from, to) = (points[a], points[b]);
                if from < to {
                    *edges.entry((from, to)).or_default() += 1;
                } else if to < from {
                    *edges.entry((to, from)).or_default() -= 1;
                }
            }
        }
    }
    edges.values().filter(|count| **count != 0).count()
}

/// The same tangent for every vertex, for a test that cooks a building and
/// reads back nothing a tangent decides.
#[allow(clippy::unnecessary_wraps, reason = "the signature the cook asks for")]
pub fn flat_tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}
