//! `UvMode::Slope` through the kernel: a pitched slab courses one metre of V per metre up its fall
//! line whether it is meshed on its own or unioned into a merged group, where the mapping is read
//! in the building frame and would silently become `Box` without an arm of its own.

use ashlar::{Building, Element, Geometry, Instance, Part, Pose, TriangleMesh, UvMode};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use glam::{DQuat, DVec3};

const PITCH_DEGREES: f64 = 35.0;

/// A 4 m wide slab rising 3 m along its slope toward `+Z`, 0.16 m thick across it.
fn slab(uv: UvMode) -> Part {
    let pitch = PITCH_DEGREES.to_radians();
    let (sin, cos) = pitch.sin_cos();
    let normal = DVec3::new(0.0, cos, -sin);
    let mut points = Vec::new();
    for x in [0.0, 4.0] {
        for run in [0.0, 3.0] {
            let bottom = DVec3::new(x, run * sin, run * cos);
            for p in [bottom, bottom + normal * 0.16] {
                points.push(p.to_array());
            }
        }
    }
    Part::builder("fixture:slab")
        .element(Element::new("deck", Geometry::hull(points), "roof").uv(uv))
        .build()
        .expect("a slab")
}

fn building(uv: UvMode, merged: bool) -> Building {
    let mut builder = Building::builder("fixture:roof")
        .part(slab(uv))
        .material("roof", "fixture:pantiles")
        .instance(
            Instance::new("deck", "fixture:slab")
                .placed(Pose::at([5.0, 1.5, -3.0]).rotated(DQuat::from_rotation_y(0.8))),
        );
    if merged {
        builder = builder.merged();
    }
    builder.build().expect("a building")
}

/// The largest miss, over every up-facing triangle, of `dV/d(fall line) = 1` and
/// `dV/d(level line) = 0`, with the count of triangles read.
fn worst_course(meshes: &[&TriangleMesh]) -> (f64, usize) {
    let mut worst = 0.0_f64;
    let mut read = 0;
    for mesh in meshes {
        for face in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [face[0], face[1], face[2]].map(|i| i as usize);
            let (p, uv) = (
                [a, b, c].map(|i| mesh.positions[i]),
                [a, b, c].map(|i| mesh.uvs[i]),
            );
            let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
            let normal = e1.cross(e2).normalize();
            if normal.y < 0.3 {
                continue;
            }
            // The gradient of V in the triangle's plane: `g·e1 = dv1`, `g·e2 = dv2`.
            let (dv1, dv2) = (uv[1][1] - uv[0][1], uv[2][1] - uv[0][1]);
            let (g11, g12, g22) = (e1.dot(e1), e1.dot(e2), e2.dot(e2));
            let det = g11 * g22 - g12 * g12;
            let alpha = (dv1 * g22 - dv2 * g12) / det;
            let beta = (dv2 * g11 - dv1 * g12) / det;
            let gradient = e1 * alpha + e2 * beta;
            let fall = (DVec3::Y - normal * normal.y).normalize();
            let level = DVec3::Y.cross(normal).normalize();
            worst = worst
                .max((gradient.dot(fall) - 1.0).abs())
                .max(gradient.dot(level).abs());
            read += 1;
        }
    }
    (worst, read)
}

#[test]
fn a_sloped_element_courses_up_the_slope_alone_and_merged() {
    let kernel = ManifoldMesher::default();

    let alone = mesh_building(&building(UvMode::Slope, false), &kernel).expect("meshes");
    assert!(alone.groups.is_empty());
    let meshes: Vec<&TriangleMesh> = alone.parts["fixture:slab"]
        .iter()
        .map(|e| &e.mesh)
        .collect();
    let (worst, read) = worst_course(&meshes);
    assert!(read >= 2, "{read} up-facing triangles");
    assert!(worst < 1e-6, "standalone: off by {worst}");

    let merged = mesh_building(&building(UvMode::Slope, true), &kernel).expect("meshes");
    assert_eq!(merged.groups.len(), 1);
    let meshes: Vec<&TriangleMesh> = merged.groups[0].batches.iter().map(|b| &b.mesh).collect();
    let (worst, read) = worst_course(&meshes);
    assert!(read >= 2, "{read} up-facing triangles");
    assert!(worst < 1e-6, "merged, moved and turned: off by {worst}");

    // What the group would draw if `Slope` fell through to the box mapping: V is the plan
    // depth, cos 35° = 0.82 of a metre per metre of slope, and the check above fails.
    let boxed = mesh_building(&building(UvMode::Box, true), &kernel).expect("meshes");
    let meshes: Vec<&TriangleMesh> = boxed.groups[0].batches.iter().map(|b| &b.mesh).collect();
    let (worst, _) = worst_course(&meshes);
    assert!(
        worst > 0.1,
        "the box mapping should miss, and is off by only {worst}"
    );
}
