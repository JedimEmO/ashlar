//! The building file stays the bytes it was: a building written today is byte
//! for byte the file the code before per-vertex data wrote, and that file still
//! reads. The fixture is built by hand, with no kernel, so every byte of it is
//! decided by this file and the container.
use std::collections::BTreeMap;

use ashlar::{
    BakedBuilding, BakedError, BakedLevel, Binding, Building, ConvexSolid, Element,
    ElementCollider, ElementMesh, FaceSource, Geometry, GroupBatch, Instance, MergedGroup, Operand,
    Part, PortalShape, Side, TriangleCollider, TriangleMesh, VertexData,
};
use glam::DVec3;

/// A quad of two triangles, the second cut, at a height so the levels differ.
fn quad(height: f64) -> TriangleMesh {
    let corners = [
        DVec3::new(0.0, height, 0.0),
        DVec3::new(2.0, height, 0.0),
        DVec3::new(2.0, height + 3.0, 0.0),
        DVec3::new(0.0, height + 3.0, 0.0),
    ];
    let mut mesh = TriangleMesh::default();
    for (face, source) in [
        ([0, 1, 2], FaceSource::BODY),
        ([0, 2, 3], FaceSource::cutter(1)),
    ] {
        let points = face.map(|i| corners[i]);
        mesh.push_triangle(points, [DVec3::Z; 3], points.map(|p| [p.x, p.y]), source);
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

fn building() -> Building {
    Building::builder("fixture:wall")
        .part(
            Part::builder("fixture:bay")
                .element(Element::new(
                    "body",
                    Geometry::cuboid([2.0, 3.0, 0.2]),
                    "wall",
                ))
                .build()
                .expect("a part"),
        )
        .instance(Instance::new("one", "fixture:bay"))
        .material("wall", "fixture:plaster")
        .build()
        .expect("a building")
}

/// Two levels, a shared mesh, a group with a triangle collider, a convex
/// proxy and a portal: every record kind the table and manifest hold.
fn baked() -> BakedBuilding {
    let element = |height| ElementMesh {
        id: "body".into(),
        material_slot: "wall".into(),
        is_cut: false,
        side: Side::Exterior,
        mesh: quad(height),
    };
    let group = MergedGroup {
        id: "fixture:wall".into(),
        storey: Some(0),
        operands: vec![Operand {
            instance: "one".into(),
            element: "body".into(),
        }],
        batches: vec![GroupBatch {
            binding: Binding::new("fixture:plaster"),
            side: Side::Exterior,
            mesh: quad(0.5),
        }],
        bounds: Some([DVec3::ZERO, DVec3::new(2.0, 3.5, 0.0)]),
        collider: Some(TriangleCollider {
            positions: vec![DVec3::ZERO, DVec3::X, DVec3::Y],
            indices: vec![0, 1, 2],
        }),
    };
    BakedBuilding::new(
        building(),
        vec![
            BakedLevel {
                until: Some(60.0),
                parts: BTreeMap::from([("fixture:bay".to_owned(), vec![element(0.0)])]),
                groups: vec![group.clone()],
            },
            BakedLevel {
                until: None,
                parts: BTreeMap::from([("fixture:bay".to_owned(), vec![element(0.0)])]),
                groups: Vec::new(),
            },
        ],
        BTreeMap::from([(
            "fixture:bay".to_owned(),
            vec![ElementCollider {
                id: "body".into(),
                solid: ConvexSolid::from_bounds(DVec3::ZERO, DVec3::new(2.0, 3.0, 0.2)),
            }],
        )]),
        BTreeMap::from([(
            "fixture:bay".to_owned(),
            vec![(
                "body".to_owned(),
                PortalShape {
                    id: "door".into(),
                    corners: [
                        DVec3::ZERO,
                        DVec3::X,
                        DVec3::new(1.0, 2.0, 0.0),
                        DVec3::new(0.0, 2.0, 0.0),
                    ],
                    normal: DVec3::Z,
                },
            )],
        )]),
    )
}

/// Written by the code before per-vertex data existed, from [`baked`].
const FIXTURE: &[u8] = include_bytes!("fixtures/building-v1.ashlar");

#[test]
fn a_building_writes_the_bytes_it_wrote_before_vertex_data() {
    let bytes = baked().write().expect("writes");
    assert_eq!(ashlar::baked_file::VERSION, 1);
    assert_eq!(&bytes[..12], &ashlar::baked_file::IDENTIFIER);
    assert!(bytes == FIXTURE, "the building file changed");
}

#[test]
fn a_building_written_before_vertex_data_still_reads() {
    let back = BakedBuilding::read(FIXTURE).expect("reads");
    assert_eq!(back.levels.len(), 2);
    let mesh = &back.levels[0].parts["fixture:bay"][0].mesh;
    assert!(mesh.is_consistent());
    assert!(!mesh.has_vertex_data());
    assert_eq!(back.write().expect("writes again"), FIXTURE);
}

#[test]
fn a_building_refuses_vertex_data() {
    let mut coloured = baked();
    let mesh = &mut coloured
        .levels
        .first_mut()
        .expect("level zero")
        .parts
        .get_mut("fixture:bay")
        .expect("the bay")[0]
        .mesh;
    mesh.colors = Some(vec![[1.0; 4]; mesh.positions.len()]);
    assert!(matches!(coloured.write(), Err(BakedError::Mesh(_))));

    let mut attributed = baked();
    let mesh = &mut attributed.levels[1]
        .parts
        .get_mut("fixture:bay")
        .expect("the bay")[0]
        .mesh;
    mesh.attributes.insert(
        "pivot".into(),
        VertexData::F32x3(vec![[0.0; 3]; mesh.positions.len()]),
    );
    assert!(matches!(attributed.write(), Err(BakedError::Mesh(_))));
}
