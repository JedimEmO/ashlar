//! A room's plan outline: a polygon room is a prism and not its bounding box, its outline is
//! validated by path, a box room reads and writes as it did, and the outline survives cooking.
#![allow(clippy::unwrap_used, reason = "fixtures built by hand")]

use std::collections::BTreeMap;

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    BakedBuilding, BakedError, BakedLevel, Building, COOKED_VERSION, CookedBuilding, Element,
    ElementCollider, ElementMesh, FaceSource, Geometry, Instance, Part, Pose, Room, Side,
    TangentInput, TriangleMesh,
};

/// An L in a 10 by 10 box: the notch is `x > 4, z > 4`.
const L: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [10.0, 0.0],
    [10.0, 4.0],
    [4.0, 4.0],
    [4.0, 10.0],
    [0.0, 10.0],
];

fn l_room() -> Room {
    Room::new("hall", [10.0, 3.0, 10.0]).with_outline(L)
}

fn building(room: Room) -> Result<Building, ashlar::ValidationError> {
    Building::builder("fixture:house")
        .part(
            Part::builder("fixture:slab")
                .element(Element::new(
                    "body",
                    Geometry::cuboid([10.0, 0.2, 10.0]),
                    "floor",
                ))
                .build()
                .unwrap(),
        )
        .material("floor", "fixture:boards")
        .instance(Instance::new("slab", "fixture:slab"))
        .room(room)
        .build()
}

#[test]
fn a_polygon_room_contains_what_its_outline_does() {
    let pose = Pose::at([20.0, 1.0, -5.0]).rotated(DQuat::from_rotation_y(0.7));
    let room = l_room().placed(pose);
    let at = |x: f64, y: f64, z: f64| pose.transform_point(DVec3::new(x, y, z));

    assert!(room.contains(at(2.0, 1.5, 2.0)), "the corner of the L");
    assert!(room.contains(at(8.0, 1.5, 2.0)), "the foot of the L");
    assert!(room.contains(at(2.0, 1.5, 8.0)), "the stem of the L");
    assert!(
        !room.contains(at(7.0, 1.5, 7.0)),
        "the notch, inside the box"
    );
    assert!(
        room.contains(at(4.0, 0.0, 7.0)),
        "the notch's wall, on the floor"
    );
    assert!(!room.contains(at(2.0, 3.1, 2.0)), "above the ceiling");
    assert!(!room.contains(at(2.0, -0.1, 2.0)), "under the floor");

    // A box room still contains its whole box, notch and all.
    let boxed = Room::new("hall", [10.0, 3.0, 10.0]).placed(pose);
    assert!(boxed.contains(at(7.0, 1.5, 7.0)));
    for corner in boxed.corners() {
        assert!(boxed.contains(corner), "{corner}");
    }
    // The corners stay the bounding box's.
    assert_eq!(room.corners(), boxed.corners());
}

#[test]
fn bad_outlines_are_refused_by_path() {
    assert!(building(l_room()).is_ok());
    let cases: [(&str, Vec<[f64; 2]>); 4] = [
        (
            "crossing",
            vec![[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]],
        ),
        (
            "outside its size",
            vec![[0.0, 0.0], [10.5, 0.0], [10.0, 10.0], [0.0, 10.0]],
        ),
        ("two points", vec![[0.0, 0.0], [10.0, 0.0]]),
        ("clockwise", L.iter().rev().copied().collect()),
    ];
    for (what, outline) in cases {
        let room = Room::new("hall", [10.0, 3.0, 10.0]).with_outline(outline);
        let error = building(room).expect_err(what);
        assert_eq!(error.path, "rooms[hall].outline", "{what}: {error}");
    }
    // A point a micrometre past the size is rounding, and is accepted.
    let room = Room::new("hall", [10.0, 3.0, 10.0]).with_outline([
        [0.0, -1e-7],
        [10.0 + 1e-7, 0.0],
        [10.0, 10.0],
        [0.0, 10.0],
    ]);
    assert!(building(room).is_ok());
}

#[test]
fn a_box_room_serialises_as_before() {
    let room = Room::new("hall", [4.0, 3.0, 5.0]).placed(Pose::at([1.0, 0.0, 2.0]));
    let text = ron::to_string(&room).unwrap();
    assert!(!text.contains("outline"), "{text}");
    assert_eq!(ron::from_str::<Room>(&text).unwrap(), room);
    // What a box room was written as before the field existed reads as a box room.
    let old = "(id: \"hall\", size: (4.0, 3.0, 5.0))";
    assert_eq!(
        ron::from_str::<Room>(old).unwrap(),
        Room::new("hall", [4.0, 3.0, 5.0])
    );
    // An outlined room writes its outline and reads it back.
    let text = ron::to_string(&l_room()).unwrap();
    assert!(text.contains("outline"), "{text}");
    assert_eq!(ron::from_str::<Room>(&text).unwrap(), l_room());
}

#[allow(clippy::unnecessary_wraps, reason = "the signature the cook asks for")]
fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

/// The slab's top as two triangles, which is all the cook needs to have a mesh.
fn top() -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let corners = [
        DVec3::new(0.0, 0.2, 0.0),
        DVec3::new(0.0, 0.2, 10.0),
        DVec3::new(10.0, 0.2, 10.0),
        DVec3::new(10.0, 0.2, 0.0),
    ];
    for face in [[0, 1, 2], [0, 2, 3]] {
        let points = face.map(|k| corners[k]);
        mesh.push_triangle(
            points,
            [DVec3::Y; 3],
            points.map(|p| [p.x, p.z]),
            FaceSource::BODY,
        );
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

#[test]
fn an_outlined_room_survives_the_cooked_file() {
    let house = building(l_room()).unwrap();
    let level = BakedLevel {
        until: None,
        parts: BTreeMap::from([(
            "fixture:slab".to_owned(),
            vec![ElementMesh {
                id: "body".into(),
                material_slot: "floor".into(),
                is_cut: false,
                side: Side::Exterior,
                zone: ashlar::ZoneId::Exterior,
                mesh: top(),
            }],
        )]),
        groups: Vec::new(),
    };
    let baked = BakedBuilding::new(
        house,
        vec![level],
        BTreeMap::from([(
            "fixture:slab".to_owned(),
            vec![ElementCollider {
                id: "body".into(),
                solid: ashlar::ConvexSolid::from_bounds(DVec3::ZERO, DVec3::new(10.0, 0.2, 10.0)),
            }],
        )]),
        BTreeMap::new(),
    );
    let mut bytes = baked.write_cooked(&tangents).unwrap();
    let cooked = CookedBuilding::read(&bytes).unwrap();
    assert_eq!(cooked.rooms.len(), 1);
    assert_eq!(cooked.rooms[0].outline, L.to_vec());
    assert_eq!(cooked.rooms[0], l_room());

    // The version is the `u32` after the twelve identifying bytes.
    assert_eq!(COOKED_VERSION, 4);
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 4);
    bytes[12..16].copy_from_slice(&3_u32.to_le_bytes());
    assert!(!CookedBuilding::is_cooked(&bytes));
    let error = CookedBuilding::read(&bytes).unwrap_err();
    assert!(matches!(error, BakedError::Version(3)), "{error}");
    assert!(error.to_string().contains("version 3"), "{error}");
}
