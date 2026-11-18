//! Sculpted solids meshed by the kernel's level set: closed, two-manifold, of
//! the right sign, and taking part in booleans, merge groups and the ladder.
#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    reason = "test fixtures, where a failure is the test failing"
)]

use std::collections::{BTreeMap, BTreeSet};

use ashlar::{
    Axis, Building, Element, Geometry, GeometryMesher, Instance, LodPolicy, Part, PlacedGeometry,
    Pose, Sdf, TriangleMesh, UvMode,
};
use ashlar_manifold::{ManifoldMesher, bake, mesh_building};
use glam::{DQuat, DVec3};
use manifold_csg::Manifold;

/// The gargoyle of the showcase's carving, copied as a test field: about 0.75 m
/// out of the wall along +Z, 0.36 m wide and 0.42 m tall.
fn gargoyle() -> Sdf {
    Sdf::smooth_union(
        [
            Sdf::round_cone([0.0, 0.0, -0.05], [0.0, 0.04, 0.42], 0.15, 0.10),
            Sdf::ellipsoid([0.0, 0.10, 0.12], [0.17, 0.12, 0.16]),
            Sdf::ellipsoid([0.0, 0.10, 0.55], [0.09, 0.10, 0.11]),
            Sdf::round_cone([0.0, 0.07, 0.60], [0.0, 0.04, 0.74], 0.065, 0.045),
            Sdf::capsule([-0.06, 0.17, 0.58], [0.06, 0.17, 0.58], 0.03),
            Sdf::round_cone([0.05, 0.17, 0.52], [0.10, 0.28, 0.46], 0.028, 0.02)
                .folded(Axis::X, 0.0),
            Sdf::round_cone([0.09, 0.02, 0.30], [0.11, -0.12, 0.40], 0.05, 0.035)
                .folded(Axis::X, 0.0),
            Sdf::ellipsoid([0.11, -0.14, 0.42], [0.05, 0.03, 0.06]).folded(Axis::X, 0.0),
            Sdf::ellipsoid([0.0, 0.0, 0.0], [0.04, 0.14, 0.20])
                .posed(Pose::at([0.15, 0.16, 0.10]).rotated(DQuat::from_rotation_z(0.35)))
                .folded(Axis::X, 0.0),
        ],
        0.04,
    )
    .displaced(0.006, 0.05, 3, 7)
}

/// Positions welded at 1e-5 m: each triangle's three corners as weld indices,
/// with the welded positions.
fn welded(mesh: &TriangleMesh) -> (Vec<DVec3>, Vec<[usize; 3]>) {
    let mut seen: BTreeMap<[i64; 3], usize> = BTreeMap::new();
    let mut positions = Vec::new();
    let mut weld = |p: DVec3| {
        let key = [
            (p.x * 1e5).round() as i64,
            (p.y * 1e5).round() as i64,
            (p.z * 1e5).round() as i64,
        ];
        *seen.entry(key).or_insert_with(|| {
            positions.push(p);
            positions.len() - 1
        })
    };
    let triangles = mesh
        .triangles()
        .map(|triangle| triangle.map(&mut weld))
        .collect();
    (positions, triangles)
}

/// What the tests mean by a two-manifold: positions welded at 1e-5 m, every
/// directed edge once and its reverse once, and the kernel takes the welded
/// mesh back as a valid solid. Answers the Euler characteristic.
#[track_caller]
fn assert_two_manifold(mesh: &TriangleMesh, what: &str) -> i64 {
    let (positions, triangles) = welded(mesh);
    assert!(!triangles.is_empty(), "{what}: no triangles");
    let mut edges: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for triangle in &triangles {
        assert!(
            triangle[0] != triangle[1] && triangle[1] != triangle[2] && triangle[2] != triangle[0],
            "{what}: a triangle collapses when welded at 1e-5 m"
        );
        for k in 0..3 {
            *edges
                .entry((triangle[k], triangle[(k + 1) % 3]))
                .or_default() += 1;
        }
    }
    for (&(a, b), &count) in &edges {
        assert_eq!(count, 1, "{what}: edge {a}->{b} is used {count} times");
        assert_eq!(
            edges.get(&(b, a)),
            Some(&1),
            "{what}: edge {a}->{b} has no single reverse"
        );
    }
    let vertices: Vec<f64> = positions.iter().flat_map(DVec3::to_array).collect();
    let indices: Vec<u64> = triangles.iter().flatten().map(|&i| i as u64).collect();
    let back = Manifold::from_mesh_f64(&vertices, 3, &indices)
        .unwrap_or_else(|e| panic!("{what}: the kernel refuses the mesh: {e}"));
    back.status()
        .unwrap_or_else(|e| panic!("{what}: the kernel refuses the mesh: {e}"));
    positions.len() as i64 - edges.len() as i64 / 2 + triangles.len() as i64
}

/// Connected components over welded positions.
fn components(mesh: &TriangleMesh) -> usize {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let (positions, triangles) = welded(mesh);
    let mut parent: Vec<usize> = (0..positions.len()).collect();
    for triangle in &triangles {
        for k in 1..3 {
            let a = root(&mut parent, triangle[0]);
            let b = root(&mut parent, triangle[k]);
            parent[a] = b;
        }
    }
    let used: BTreeSet<usize> = triangles.iter().flatten().copied().collect();
    used.into_iter()
        .map(|i| root(&mut parent, i))
        .collect::<BTreeSet<_>>()
        .len()
}

fn volume(mesh: &TriangleMesh) -> f64 {
    mesh.triangles()
        .map(|triangle| triangle[0].dot(triangle[1].cross(triangle[2])) / 6.0)
        .sum()
}

#[test]
fn a_sculpted_sphere_is_a_two_manifold_of_the_right_volume() {
    let mesh = ManifoldMesher::default()
        .mesh(&Geometry::sdf(Sdf::sphere([0.0; 3], 0.3), 0.01))
        .unwrap();
    let euler = assert_two_manifold(&mesh, "sphere");
    assert_eq!(euler, 2, "a sphere is one closed surface of genus zero");
    // A field passed to the kernel unnegated meshes the lattice box less the
    // ball, about 0.15 m³, and that box's surface too.
    let expected = 4.0 / 3.0 * std::f64::consts::PI * 0.3_f64.powi(3);
    let measured = volume(&mesh);
    assert!(
        (measured - expected).abs() < 0.015 * expected,
        "volume {measured} against {expected}"
    );
}

#[test]
fn a_smooth_union_bridges_where_the_hard_union_does_not() {
    let pair = |blend: f64| {
        let field = Sdf::smooth_union(
            [
                Sdf::sphere([-0.25, 0.0, 0.0], 0.2),
                Sdf::sphere([0.25, 0.0, 0.0], 0.2),
            ],
            blend,
        );
        let mesh = ManifoldMesher::default()
            .mesh(&Geometry::sdf(field, 0.02))
            .unwrap();
        assert_two_manifold(&mesh, &format!("pair at blend {blend}"));
        components(&mesh)
    };
    assert_eq!(pair(0.0), 2, "a 10 cm gap is two balls");
    // At the origin both balls are 5 cm away, and `smin(0.05, 0.05, 0.25)` is
    // below zero, so the blend closes the gap.
    assert_eq!(pair(0.25), 1, "the blend bridges the gap");
}

#[test]
fn a_sculpt_cut_by_a_box_is_closed_and_marks_its_cut_faces() {
    let part = Part::builder("test:egg")
        .element(
            Element::new(
                "egg",
                Geometry::sdf(Sdf::ellipsoid([0.0; 3], [0.4, 0.25, 0.3]), 0.02).subtract(
                    Geometry::cuboid([1.0, 1.0, 1.0]).placed(Pose::at([0.1, -0.5, -0.5])),
                ),
                "stone",
            )
            .cut_material("dressed")
            .uv(UvMode::Triplanar),
        )
        .build()
        .unwrap();
    let building = Building::builder("test:egg")
        .part(part)
        .material("stone", "test:stone")
        .material("dressed", "test:dressed")
        .instance(Instance::new("egg", "test:egg"))
        .build()
        .unwrap();
    let meshed = mesh_building(&building, &ManifoldMesher::default()).unwrap();
    // A cut slot splits the element into its body and its cut batch; the two
    // together are the solid.
    let pieces = &meshed.parts["test:egg"];
    assert_eq!(pieces.len(), 2, "a body and a cut batch");
    let mut egg = TriangleMesh::default();
    for piece in pieces {
        egg.append(&piece.mesh).unwrap();
    }
    assert_two_manifold(&egg, "cut egg");
    let cut = pieces.iter().find(|piece| piece.is_cut).unwrap();
    assert_eq!(cut.material_slot, "dressed");
    assert!(
        cut.mesh.cut_faces().all(|cut| cut),
        "the cut face is marked"
    );
    let body = pieces.iter().find(|piece| !piece.is_cut).unwrap();
    assert!(
        body.mesh.cut_faces().all(|cut| !cut),
        "the sculpted surface is the body"
    );
    assert!(
        egg.positions.iter().all(|p| p.x <= 0.1 + 1e-6),
        "nothing of the egg is left past the cut"
    );
}

#[test]
fn a_sculpt_cuts_a_block() {
    // A ball of 0.3 m centred on the block's top face takes a hemisphere.
    let block = Geometry::cuboid([1.0, 1.0, 1.0])
        .subtract(Geometry::sdf(Sdf::sphere([0.5, 1.0, 0.5], 0.3), 0.01));
    let mesh = ManifoldMesher::default().mesh(&block).unwrap();
    assert_two_manifold(&mesh, "bored block");
    // Measured within 0.002 %. The design's 2 % would pass a sculpt meshed
    // with the wrong sign, whose block loses its lattice box less the ball:
    // 1.9 % off.
    let expected = 1.0 - 2.0 / 3.0 * std::f64::consts::PI * 0.3_f64.powi(3);
    let measured = volume(&mesh);
    assert!(
        (measured - expected).abs() < 0.005 * expected,
        "volume {measured} against {expected}"
    );
    assert!(
        mesh.cut_faces().any(|cut| cut),
        "the sculpt's faces in the block are marked as cut"
    );
}

#[test]
fn a_sculpt_joins_a_merge_group_with_a_block() {
    let sculpt = Geometry::sdf(gargoyle(), 0.024);
    let block = Geometry::cuboid([0.6, 0.5, 0.4]);
    let placed = [
        PlacedGeometry {
            geometry: &sculpt,
            pose: Pose::default(),
        },
        PlacedGeometry {
            geometry: &block,
            pose: Pose::at([-0.3, -0.2, -0.35]),
        },
    ];
    let group = ManifoldMesher::default().mesh_group(&placed).unwrap();
    assert_two_manifold(&group.mesh, "sculpt and block");
    assert_eq!(
        components(&group.mesh),
        1,
        "the block is fused to the sculpt"
    );
    let operands: BTreeSet<u32> = group
        .mesh
        .sources
        .iter()
        .map(|source| source.operand)
        .collect();
    assert!(
        operands.contains(&0) && operands.contains(&1),
        "{operands:?}"
    );
}

#[test]
fn the_ladder_meshes_a_sculpt_coarser_and_closed_at_every_level() {
    let part = Part::builder("test:gargoyle")
        .element(
            Element::new("gargoyle", Geometry::sdf(gargoyle(), 0.018), "stone")
                .uv(UvMode::Triplanar)
                .lod_size(2.0),
        )
        .build()
        .unwrap();
    let building = Building::builder("test:gargoyle")
        .part(part)
        .material("stone", "test:stone")
        .instance(Instance::new("gargoyle", "test:gargoyle"))
        .build()
        .unwrap();
    let baked = bake(&building, &LodPolicy::ladder(), &ManifoldMesher::default()).unwrap();
    assert_eq!(baked.levels.len(), 3);
    let mut triangles = Vec::new();
    for (index, level) in baked.levels.iter().enumerate() {
        let elements = &level.parts["test:gargoyle"];
        assert_eq!(elements.len(), 1, "level {index}");
        assert_two_manifold(&elements[0].mesh, &format!("level {index}"));
        triangles.push(elements[0].mesh.triangle_count() as f64);
    }
    assert!(
        triangles[1] <= 0.35 * triangles[0] && triangles[2] <= 0.35 * triangles[1],
        "{triangles:?}"
    );
}

#[test]
fn sculpting_the_same_field_twice_gives_the_same_triangles() {
    let sculpt = Geometry::sdf(gargoyle(), 0.018);
    let first = ManifoldMesher::default().mesh(&sculpt).unwrap();
    let second = ManifoldMesher::default().mesh(&sculpt).unwrap();
    assert_eq!(first.indices, second.indices);
    let bits = |mesh: &TriangleMesh| -> Vec<[u64; 3]> {
        mesh.positions
            .iter()
            .map(|p| p.to_array().map(f64::to_bits))
            .collect()
    };
    assert_eq!(bits(&first), bits(&second));
}

#[test]
fn a_field_with_no_inside_is_refused_by_path() {
    let hollow = Sdf::sphere([0.0; 3], 0.2).minus([Sdf::sphere([0.0; 3], 0.3)], 0.0);
    let error = ManifoldMesher::default()
        .mesh(&Geometry::sdf(hollow, 0.02))
        .unwrap_err();
    assert_eq!(error.path, "geometry");
    assert!(error.reason.contains("no inside"), "{}", error.reason);
}

/// The showcase gargoyle's beast as it is carved now, wings laid along the
/// flanks, without its tail block.
fn beast() -> Sdf {
    Sdf::smooth_union(
        [
            Sdf::round_cone([0.0, 0.0, -0.05], [0.0, 0.04, 0.42], 0.15, 0.10),
            Sdf::ellipsoid([0.0, 0.10, 0.12], [0.17, 0.12, 0.16]),
            Sdf::ellipsoid([0.0, 0.10, 0.55], [0.09, 0.10, 0.11]),
            Sdf::round_cone([0.0, 0.07, 0.60], [0.0, 0.04, 0.74], 0.065, 0.045),
            Sdf::capsule([-0.06, 0.17, 0.58], [0.06, 0.17, 0.58], 0.03),
            Sdf::round_cone([0.05, 0.17, 0.52], [0.10, 0.28, 0.46], 0.028, 0.02)
                .folded(Axis::X, 0.0),
            Sdf::round_cone([0.09, 0.02, 0.30], [0.11, -0.12, 0.40], 0.05, 0.035)
                .folded(Axis::X, 0.0),
            Sdf::ellipsoid([0.11, -0.14, 0.42], [0.05, 0.03, 0.06]).folded(Axis::X, 0.0),
            Sdf::ellipsoid([0.0, 0.0, 0.0], [0.035, 0.11, 0.21])
                .posed(
                    Pose::at([0.14, 0.13, 0.10])
                        .rotated(DQuat::from_rotation_z(0.35) * DQuat::from_rotation_x(-0.3)),
                )
                .folded(Axis::X, 0.0),
        ],
        0.04,
    )
    .displaced(0.006, 0.05, 3, 7)
}

/// Positions welded at 1e-5 m: no triangle collapses, and every directed
/// edge is used as often as its reverse, so the surface is closed. Answers
/// the number of directed edges used more than once, where the kernel holds
/// two vertices apart at one position and two sheets touch along an edge.
#[track_caller]
fn assert_closed(mesh: &TriangleMesh, what: &str) -> usize {
    let (_, triangles) = welded(mesh);
    assert!(!triangles.is_empty(), "{what}: no triangles");
    let mut edges: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for triangle in &triangles {
        assert!(
            triangle[0] != triangle[1] && triangle[1] != triangle[2] && triangle[2] != triangle[0],
            "{what}: a triangle collapses when welded at 1e-5 m"
        );
        for k in 0..3 {
            *edges
                .entry((triangle[k], triangle[(k + 1) % 3]))
                .or_default() += 1;
        }
    }
    for (&(a, b), &count) in &edges {
        assert_eq!(
            edges.get(&(b, a)),
            Some(&count),
            "{what}: edge {a}->{b} is open"
        );
    }
    edges.values().filter(|&&count| count > 1).count()
}

#[test]
fn a_sculpt_meshed_alone_meshes_at_every_edge() {
    // The level set can collapse a triangle to zero area at one lattice and
    // not the next, and a solid meshed alone refuses a zero-area triangle.
    // So whether a sculpt baked would hang on which edge a ladder level
    // landed on: this beast was refused at 0.048 and 0.072 m.
    let mut refused = Vec::new();
    let mut pinched = Vec::new();
    for step in 0..=24 {
        let edge = 0.024 + 0.002 * f64::from(step);
        match ManifoldMesher::default().mesh(&Geometry::sdf(beast(), edge)) {
            Ok(mesh) => {
                let what = format!("beast at {edge:.3}");
                if assert_closed(&mesh, &what) > 0 {
                    pinched.push(what);
                }
            }
            Err(error) => refused.push(format!("{edge:.3}: {error}")),
        }
    }
    // The kernel's own pinches, where the wing thinner than a lattice cell
    // touches the body, are not what this test holds; it says where they are.
    eprintln!("pinched along an edge: {pinched:?}");
    // A sheet a hundredth as thick as it is wide, roughened, was refused at
    // 0.02 m. Thinner than the lattice, it comes out in slivers that a 1e-5 m
    // weld would collapse, so it is held only to meshing.
    let sheet = Sdf::ellipsoid([0.0; 3], [1.0, 0.005, 1.0]).displaced(0.02, 0.08, 6, 3);
    for edge in [0.02, 0.03, 0.04] {
        if let Err(error) = ManifoldMesher::default().mesh(&Geometry::sdf(sheet.clone(), edge)) {
            refused.push(format!("sheet at {edge}: {error}"));
        }
    }
    assert!(refused.is_empty(), "refused: {refused:#?}");
}
