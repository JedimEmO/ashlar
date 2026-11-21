//! Mesh checks the showcase's tests share. The library's own tests reach them
//! as `crate::test_common`.
#![allow(dead_code, reason = "each test file uses part of it")]

use std::collections::BTreeMap;

use ashlar::glam::DVec3;
use ashlar::{MeshedBuilding, TriangleMesh};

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

/// The triangles of `mesh` with two corners on one point once positions are
/// quantised to `1 / scale` metres. [`open_edges`] skips their short edge and
/// their other two cancel, so a sliver never shows as open; a test that wants
/// none asks for this as well.
pub fn degenerate_triangles(mesh: &TriangleMesh, scale: f64) -> usize {
    #[expect(clippy::cast_possible_truncation, reason = "quantised positions")]
    let key = |p: DVec3| [p.x, p.y, p.z].map(|v| (v * scale).round() as i64);
    mesh.corners()
        .filter(|corners| {
            let [a, b, c] = corners.map(|index| key(mesh.positions[index]));
            a == b || b == c || c == a
        })
        .count()
}

/// Whether `mesh` closes at `1 / scale` metres: no edge is open.
pub fn closed(mesh: &TriangleMesh, scale: f64) -> bool {
    open_edges([mesh], scale) == 0
}

/// The elements of a meshed building whose triangles do not close at a
/// micrometre, as `part/element: n open edges`. An element split into an outer
/// and a cut batch is judged whole.
pub fn open_elements(meshed: &MeshedBuilding) -> Vec<String> {
    let mut open = Vec::new();
    for (part, elements) in &meshed.parts {
        let mut by_id: BTreeMap<&str, Vec<&TriangleMesh>> = BTreeMap::new();
        for element in elements {
            by_id
                .entry(element.id.as_str())
                .or_default()
                .push(&element.mesh);
        }
        for (id, meshes) in by_id {
            let unmatched = open_edges(meshes, 1e6);
            if unmatched > 0 {
                open.push(format!("{part}/{id}: {unmatched} open edges"));
            }
        }
    }
    open
}

/// The signed volume a closed surface encloses.
pub fn volume(mesh: &TriangleMesh) -> f64 {
    mesh.triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}
