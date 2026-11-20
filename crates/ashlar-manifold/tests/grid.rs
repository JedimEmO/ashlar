//! Grid solids through the kernel: a draped sheet and a cushion mesh as closed
//! solids, a cut keeps the rest-space UVs on the faces that survive, a union
//! with a box closes, and a sheet that crosses itself is refused by path.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use ashlar::glam::DVec3;
use ashlar::{Geometry, GeometryMesher, GridBack, Pose, TriangleMesh};
use ashlar_cloth::{ClothSpec, Collider, CushionSpec, cushion, drape};
use ashlar_manifold::ManifoldMesher;

fn assert_closed(mesh: &TriangleMesh, what: &str) {
    let mut copy = mesh.clone();
    copy.unweld();
    #[expect(clippy::cast_possible_truncation, reason = "micrometre keys")]
    let key = |p: DVec3| p.to_array().map(|v| (v * 1e6).round() as i64);
    let mut edges: BTreeMap<_, (i32, i32)> = BTreeMap::new();
    for tri in copy.positions.as_chunks::<3>().0 {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (ka, kb) = (key(tri[a]), key(tri[b]));
            let entry = edges.entry((ka.min(kb), ka.max(kb))).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += if ka < kb { 1 } else { -1 };
        }
    }
    let open = edges.values().filter(|e| **e != (2, 0)).count();
    assert_eq!(open, 0, "{what}: {open} edges are not shared once each way");
}

fn draped_sheet() -> Geometry {
    drape(&ClothSpec {
        size: [0.6, 0.6],
        spacing: 0.05,
        start: Pose::at([-0.3, 0.45, -0.3]),
        colliders: vec![Collider::RoundBox {
            pose: Pose::at([0.0, 0.2, 0.0]),
            half: [0.2, 0.2, 0.2],
            rounding: 0.03,
        }],
        thickness: 0.004,
        steps: 60,
        ..ClothSpec::default()
    })
    .unwrap()
    .geometry()
}

/// A flat 0.6 m square sheet at 5 cm, front up at y = 0, whose rest UVs are
/// its x and z moved by `UV_SHIFT`, so no planar fallback could guess them.
fn flat_sheet() -> Geometry {
    let points: Vec<[f64; 3]> = (0..13)
        .flat_map(|r: i32| {
            (0..13).map(move |c: i32| [f64::from(c) * 0.05, 0.0, f64::from(r) * 0.05])
        })
        .collect();
    let uvs = points
        .iter()
        .map(|p| [p[0] + UV_SHIFT[0], p[2] + UV_SHIFT[1]])
        .collect();
    Geometry::grid(points, 13, GridBack::Thickness(0.004)).with_grid_uvs(uvs)
}

const UV_SHIFT: [f64; 2] = [0.37, 1.21];

/// Every vertex of the front (y = 0, facing up) that a cut did not make wears
/// its own x and z, moved by `UV_SHIFT`, as its UV.
fn assert_front_uvs(mesh: &TriangleMesh, what: &str) -> usize {
    let mut seen = 0;
    for (face, [a, b, c]) in mesh.corners().enumerate() {
        if mesh.is_cut(face) {
            continue;
        }
        let tri = [a, b, c].map(|i| mesh.positions[i]);
        let normal = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize();
        if normal.y < 0.99 || tri.iter().any(|p| p.y.abs() > 1e-9) {
            continue;
        }
        for i in [a, b, c] {
            let (p, uv) = (mesh.positions[i], mesh.uvs[i]);
            assert!(
                (uv[0] - p.x - UV_SHIFT[0]).abs() < 1e-6
                    && (uv[1] - p.z - UV_SHIFT[1]).abs() < 1e-6,
                "{what}: {p} wears {uv:?}"
            );
            seen += 1;
        }
    }
    seen
}

#[test]
fn a_draped_sheet_and_a_cushion_mesh_as_closed_solids() {
    let mesher = ManifoldMesher::default();
    let sheet = mesher.mesh(&draped_sheet()).unwrap();
    assert_closed(&sheet, "draped sheet");
    let (pillow, _) = cushion(&CushionSpec::default()).unwrap();
    let pillow = mesher.mesh(&pillow).unwrap();
    assert_closed(&pillow, "pillow");
    // Both also go through the kernel as operands of a boolean.
    let joined = mesher
        .mesh(&draped_sheet().union(Geometry::cuboid([0.1; 3]).placed(Pose::at([0.5, 0.0, 0.5]))))
        .unwrap();
    assert_closed(&joined, "sheet and a far box");
}

#[test]
fn a_cut_keeps_the_rest_uvs_on_the_faces_that_survive() {
    let mesher = ManifoldMesher::default();
    let whole = mesher.mesh(&flat_sheet()).unwrap();
    let before = assert_front_uvs(&whole, "whole sheet");
    // A 12 cm hole through the middle, off the grid lines.
    let cut = flat_sheet()
        .subtract(Geometry::cuboid([0.12, 0.1, 0.12]).placed(Pose::at([0.23, -0.05, 0.21])));
    let mesh = mesher.mesh(&cut).unwrap();
    assert_closed(&mesh, "cut sheet");
    assert!(
        mesh.cut_faces().any(|cut| cut),
        "the hole's walls are cut faces"
    );
    let after = assert_front_uvs(&mesh, "cut sheet");
    assert!(after > 0 && before > 0);
    // Something is gone from the front.
    let front_area = |m: &TriangleMesh| -> f64 {
        m.corners()
            .map(|[a, b, c]| {
                let n = (m.positions[b] - m.positions[a]).cross(m.positions[c] - m.positions[a]);
                if n.y > 0.0 && m.positions[a].y.abs() < 1e-9 {
                    n.length() * 0.5
                } else {
                    0.0
                }
            })
            .sum()
    };
    let lost = front_area(&whole) - front_area(&mesh);
    assert!(
        (lost - 0.12 * 0.12).abs() < 1e-6,
        "the front lost {lost} m²"
    );
}

#[test]
fn a_union_with_a_box_closes_and_keeps_the_rest_uvs() {
    let mesher = ManifoldMesher::default();
    let joined =
        flat_sheet().union(Geometry::cuboid([0.1, 0.1, 0.1]).placed(Pose::at([0.22, -0.05, 0.22])));
    let mesh = mesher.mesh(&joined).unwrap();
    assert_closed(&mesh, "sheet and box");
    assert!(assert_front_uvs(&mesh, "sheet and box") > 0);
}

#[test]
fn a_sheet_that_crosses_itself_is_refused_by_path() {
    // A sheet that runs forward, turns at a crease and runs back under itself
    // 2 mm down: two 4 mm layers in 2 mm.
    let rows = [
        (0.0, 0.0),
        (0.05, 0.0),
        (0.10, 0.01),
        (0.05, -0.002),
        (0.0, -0.002),
        (-0.05, -0.002),
    ];
    let points: Vec<[f64; 3]> = rows
        .iter()
        .flat_map(|&(z, y)| (0..6).map(move |c: i32| [f64::from(c) * 0.05, y, z]))
        .collect();
    let crossed = Geometry::grid(points, 6, GridBack::Thickness(0.004));
    crossed.check().unwrap();
    let mesher = ManifoldMesher::default();
    let err = mesher.mesh(&crossed).unwrap_err();
    assert_eq!(err.path, "geometry", "{}", err.reason);
    assert!(err.reason.contains("cross"), "{}", err.reason);
    let err = mesher
        .mesh(
            &Geometry::cuboid([0.1; 3])
                .placed(Pose::at([1.0, 0.0, 0.0]))
                .union(crossed),
        )
        .unwrap_err();
    assert_eq!(err.path, "geometry.solids[1]", "{}", err.reason);
}

#[test]
fn a_rounded_box_fills_its_size_with_every_edge_rounded() {
    let mesher = ManifoldMesher::default();
    for (size, radius, segments) in [([0.96, 0.49, 0.54], 0.003, 2), ([0.3, 0.2, 0.1], 0.02, 3)] {
        let mesh = mesher
            .mesh(&Geometry::rounded_box(size, radius, segments))
            .unwrap();
        assert_closed(&mesh, "rounded box");
        let (lo, hi) = mesh.positions.iter().fold(
            (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        assert!(lo.abs().max_element() < 1e-6, "starts at {lo}");
        assert!(
            (hi - DVec3::from_array(size)).abs().max_element() < 1e-6,
            "ends at {hi}"
        );
        // No corner of the box is a vertex: every edge is rounded away.
        let corner = DVec3::from_array(size);
        let nearest = mesh
            .positions
            .iter()
            .map(|p| p.distance(corner))
            .fold(f64::INFINITY, f64::min);
        assert!(
            nearest > radius * 0.5,
            "a vertex {nearest} m from the corner"
        );
    }
}
