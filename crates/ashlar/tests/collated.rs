//! A collated part in a cooked file: one piece per material slot and placement,
//! with the same triangles and occlusion as its elements drawn alone. Built by
//! hand, with no kernel.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::unnecessary_wraps,
    reason = "fixtures built by hand, and a tangent generator with the signature the cook asks for"
)]
use std::collections::BTreeMap;

use ashlar::{
    BakedBuilding, BakedLevel, Building, CookedBuilding, Element, ElementMesh, FaceSource,
    Geometry, Instance, Part, Pose, Side, TangentInput, TriangleMesh, ZoneId,
};
use glam::DVec3;

/// A flat grid of `n` by `n` quads in the XY plane at `origin`, facing +Z.
fn grid(n: usize, size: f64, origin: DVec3) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let step = size / n as f64;
    let at = |i: usize, j: usize| origin + DVec3::new(i as f64 * step, j as f64 * step, 0.0);
    for i in 0..n {
        for j in 0..n {
            let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            for face in [[0, 1, 2], [0, 2, 3]] {
                let points = face.map(|k| corners[k]);
                mesh.push_triangle(
                    points,
                    [DVec3::Z; 3],
                    points.map(|p| [p.x, p.y]),
                    FaceSource::BODY,
                );
            }
        }
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

/// A storey of two walls, a sill, a plinth, a lamp and a desk, placed twice,
/// collated or not.
fn storey_building(collated: bool) -> Building {
    let mut part = Part::builder("fixture:storey")
        .element(Element::new(
            "wall-a",
            Geometry::cuboid([3.0, 3.0, 0.2]),
            "wall",
        ))
        .element(Element::new(
            "wall-b",
            Geometry::cuboid([3.0, 3.0, 0.2]),
            "wall",
        ))
        .element(Element::new(
            "sill",
            Geometry::cuboid([3.0, 0.1, 0.2]),
            "trim",
        ))
        .element(Element::new(
            "plinth",
            Geometry::cuboid([0.3, 0.3, 0.3]),
            "wall",
        ))
        .element(Element::new("lamp", Geometry::cuboid([0.2, 0.2, 0.2]), "wall").standalone())
        .element(Element::new("desk", Geometry::cuboid([1.0, 0.8, 0.6]), "wood").interior());
    if collated {
        part = part.collated();
    }
    Building::builder("fixture:tower")
        .part(part.build().unwrap())
        .instance(Instance::new("ground", "fixture:storey"))
        .instance(Instance::new("first", "fixture:storey").placed(Pose::at([0.0, 3.0, 0.0])))
        .material("wall", "fixture:concrete")
        .material("trim", "fixture:steel")
        .material("wood", "fixture:oak")
        .build()
        .unwrap()
}

fn element(id: &str, slot: &str, side: Side, mesh: TriangleMesh) -> ElementMesh {
    ElementMesh {
        id: id.into(),
        material_slot: slot.into(),
        is_cut: false,
        side,
        zone: ZoneId::Exterior,
        mesh,
    }
}

/// Both walls, the first in front of the second.
fn walls() -> Vec<ElementMesh> {
    vec![
        element("wall-a", "wall", Side::Exterior, grid(4, 3.0, DVec3::ZERO)),
        element(
            "wall-b",
            "wall",
            Side::Exterior,
            grid(4, 3.0, DVec3::new(0.0, 0.0, 3.0)),
        ),
    ]
}

/// The walls, a sill just in front of the first, a lamp and a desk.
fn near() -> Vec<ElementMesh> {
    let mut near = walls();
    near.push(element(
        "sill",
        "trim",
        Side::Exterior,
        grid(1, 1.0, DVec3::new(1.0, 0.5, 0.3)),
    ));
    near.push(element(
        "lamp",
        "wall",
        Side::Exterior,
        grid(1, 0.2, DVec3::new(2.0, 2.5, 0.3)),
    ));
    near.push(element(
        "desk",
        "wood",
        Side::Interior,
        grid(2, 1.0, DVec3::new(1.0, 0.0, 1.5)),
    ));
    near
}

/// `building` cooked with one level per entry of `levels`, each drawing those
/// elements of its one part; every level but the last ends at 60 m.
fn cook(building: Building, levels: Vec<Vec<ElementMesh>>) -> Result<CookedBuilding, String> {
    let part = building.recipe().parts[0].id.clone();
    let count = levels.len();
    let levels = levels
        .into_iter()
        .enumerate()
        .map(|(at, elements)| BakedLevel {
            until: (at + 1 < count).then_some(60.0 * (at + 1) as f32),
            parts: BTreeMap::from([(part.clone(), elements)]),
            groups: Vec::new(),
        })
        .collect();
    let baked = BakedBuilding::new(building, levels, BTreeMap::new(), BTreeMap::new());
    let bytes = baked
        .write_cooked(&tangents)
        .map_err(|error| error.to_string())?;
    Ok(CookedBuilding::read(&bytes).unwrap())
}

/// Level 0 draws everything; level 1, the last, keeps the walls only.
fn cooked(collated: bool) -> CookedBuilding {
    cook(storey_building(collated), vec![near(), walls()]).unwrap()
}

/// Every vertex of the meshes `level` draws for one placement, as its
/// position and its occlusion, sky and curvature, sorted.
fn surfaces(cooked: &CookedBuilding, level: usize) -> Vec<([u32; 3], [u8; 3])> {
    let mut out: Vec<([u32; 3], [u8; 3])> = cooked.levels[level].parts["fixture:storey"]
        .iter()
        .flat_map(|element| {
            let mesh = &cooked.meshes[element.mesh as usize];
            mesh.positions
                .iter()
                .zip(&mesh.surface_data)
                .map(|(p, s)| (p.map(f32::to_bits), [s[0], s[1], s[2]]))
        })
        .collect();
    out.sort_unstable();
    out
}

#[test]
fn a_collated_part_is_one_piece_per_slot_and_shares_its_meshes() {
    let collated = cooked(true);
    let apart = cooked(false);
    let ids: Vec<&str> = collated.levels[0].parts["fixture:storey"]
        .iter()
        .map(|element| element.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "collated:wall",
            "collated:trim",
            "lamp",
            "collated:wood:interior"
        ],
        "a standalone element stays its own piece"
    );
    assert_eq!(collated.pieces(0).count(), 8, "four pieces a placement");
    assert_eq!(apart.pieces(0).count(), 10);
    let meshes = |instance: &str| -> Vec<u32> {
        collated
            .pieces(0)
            .filter(|piece| {
                matches!(piece.origin, ashlar::PieceOrigin::Element { instance: at, .. } if at == instance)
            })
            .map(|piece| piece.mesh)
            .collect()
    };
    assert_eq!(meshes("ground"), meshes("first"), "placements share meshes");
    assert_eq!(
        collated.triangles(),
        apart.triangles(),
        "the same triangles"
    );
    let members: Vec<&[String]> = collated.levels[0].parts["fixture:storey"]
        .iter()
        .map(|element| element.members.as_slice())
        .collect();
    assert_eq!(
        members,
        [
            &["wall-a".to_owned(), "wall-b".to_owned()][..],
            &["sill".to_owned()],
            &[],
            &["desk".to_owned()],
        ],
        "a collated element names what it draws, and a standalone one is itself"
    );
    assert!(
        collated.pieces(0).all(|piece| match piece.origin {
            ashlar::PieceOrigin::Element {
                element, members, ..
            } => members.is_empty() != element.starts_with("collated:"),
            _ => false,
        }),
        "a piece carries its members"
    );
}

#[test]
fn a_collated_element_keeps_the_occlusion_each_member_had_alone() {
    let collated = cooked(true);
    let apart = cooked(false);
    for level in 0..2 {
        assert_eq!(
            surfaces(&collated, level),
            surfaces(&apart, level),
            "level {level}"
        );
    }
}

#[test]
fn a_level_that_keeps_every_member_shares_the_collated_record() {
    let collated = cooked(true);
    let wall = |level: usize| collated.levels[level].parts["fixture:storey"][0].mesh;
    assert_eq!(wall(0), wall(1), "both walls are unchanged at level 1");
}

#[test]
fn collated_round_trips_and_is_off_unless_said() {
    let plain = storey_building(false);
    let text = ron::to_string(plain.recipe()).unwrap();
    assert!(
        !text.contains("collated"),
        "an old recipe reads and writes unchanged"
    );
    let collated = storey_building(true);
    let text = ron::to_string(collated.recipe()).unwrap();
    assert!(text.contains("collated:true"));
    let back: ashlar::BuildingRecipe = ron::from_str(&text).unwrap();
    assert_eq!(&back, collated.recipe());
    assert!(back.parts[0].collated);
}

#[test]
fn a_member_kept_beside_a_dropped_one_keeps_its_nearer_bake() {
    // Level 1 drops the plinth, one member of the wall slot, and the sill in
    // front of the first wall. The wall slot is a new mesh at level 1, but the
    // walls in it were baked at level 0 and keep that bake, the sill's shadow
    // included, as they do when the part is not collated.
    let mut first = near();
    first.push(element(
        "plinth",
        "wall",
        Side::Exterior,
        grid(1, 0.3, DVec3::new(2.5, 0.0, 2.6)),
    ));
    let collated = cook(storey_building(true), vec![first.clone(), walls()]).unwrap();
    let apart = cook(storey_building(false), vec![first, walls()]).unwrap();
    let wall = |cooked: &CookedBuilding, level: usize| {
        cooked.levels[level].parts["fixture:storey"][0].mesh
    };
    assert_ne!(
        wall(&collated, 0),
        wall(&collated, 1),
        "the slot lost a member, so its mesh is new"
    );
    assert_eq!(surfaces(&collated, 1), surfaces(&apart, 1));
    let unshaded = cook(storey_building(false), vec![walls(), walls()]).unwrap();
    assert_ne!(
        surfaces(&apart, 1),
        surfaces(&unshaded, 1),
        "the sill and plinth shade the walls, so a bake at level 1 would differ"
    );
}

#[test]
fn a_cut_batch_and_each_room_stay_pieces_of_their_own() {
    let part = Part::builder("fixture:flat")
        .element(Element::new(
            "shell",
            Geometry::cuboid([6.0, 3.0, 6.0]),
            "wall",
        ))
        .element(Element::new(
            "floor-a",
            Geometry::cuboid([3.0, 0.1, 6.0]),
            "wall",
        ))
        .element(Element::new(
            "floor-b",
            Geometry::cuboid([3.0, 0.1, 6.0]),
            "wall",
        ))
        .collated()
        .build()
        .unwrap();
    let building = Building::builder("fixture:flats")
        .part(part)
        .instance(Instance::new("one", "fixture:flat"))
        .material("wall", "fixture:concrete")
        .build()
        .unwrap();
    let room = |id: &str, name: &str, x: f64| ElementMesh {
        zone: ZoneId::Room(name.into()),
        ..element(
            id,
            "wall",
            Side::Interior,
            grid(2, 1.0, DVec3::new(x, 0.0, 1.0)),
        )
    };
    let cut = ElementMesh {
        is_cut: true,
        ..element(
            "shell",
            "wall",
            Side::Exterior,
            grid(1, 1.0, DVec3::new(0.0, 1.0, 0.0)),
        )
    };
    let level = vec![
        element("shell", "wall", Side::Exterior, grid(2, 3.0, DVec3::ZERO)),
        cut,
        room("floor-a", "a", 0.0),
        room("floor-b", "b", 3.0),
    ];
    let cooked = cook(building, vec![level]).unwrap();
    let ids: Vec<(&str, &[String])> = cooked.levels[0].parts["fixture:flat"]
        .iter()
        .map(|element| (element.id.as_str(), element.members.as_slice()))
        .collect();
    assert_eq!(
        ids,
        [
            ("collated:wall", &["shell".to_owned()][..]),
            ("collated:wall:cut", &["shell".to_owned()]),
            ("collated:wall:interior:room=a", &["floor-a".to_owned()]),
            ("collated:wall:interior:room=b", &["floor-b".to_owned()]),
        ]
    );
}

#[test]
fn members_with_other_vertex_data_are_a_piece_of_their_own() {
    let mut coloured = grid(1, 1.0, DVec3::new(0.0, 0.0, 1.0));
    coloured.colors = Some(vec![[1.0; 4]; coloured.positions.len()]);
    let level = vec![
        element("wall-a", "wall", Side::Exterior, grid(1, 1.0, DVec3::ZERO)),
        element("wall-b", "wall", Side::Exterior, coloured),
    ];
    let cooked = cook(storey_building(true), vec![level.clone()]).unwrap();
    let ids: Vec<&str> = cooked.levels[0].parts["fixture:storey"]
        .iter()
        .map(|element| element.id.as_str())
        .collect();
    assert_eq!(ids, ["collated:wall", "collated:wall:2"]);
    let apart = cook(storey_building(false), vec![level]).unwrap();
    assert_eq!(cooked.triangles(), apart.triangles());
}

#[test]
fn a_collated_part_refuses_names_that_would_make_two_ids_equal() {
    let part = |element: Element| {
        Part::builder("fixture:bay")
            .element(element)
            .collated()
            .build()
    };
    let reserved = part(Element::new(
        "collated:wall",
        Geometry::cuboid([1.0; 3]),
        "wall",
    ));
    assert!(reserved.unwrap_err().reason.contains("collated:"));
    let colon = part(Element::new("wall", Geometry::cuboid([1.0; 3]), "wall:cut"));
    assert!(colon.unwrap_err().reason.contains("wall:cut"));
    let cut_colon =
        part(Element::new("wall", Geometry::cuboid([1.0; 3]), "wall").cut_material("trim:cut"));
    assert!(cut_colon.is_err(), "a cut slot is a slot too");
    let plain = Part::builder("fixture:bay")
        .element(Element::new(
            "collated:wall",
            Geometry::cuboid([1.0; 3]),
            "wall:cut",
        ))
        .build();
    assert!(
        plain.is_ok(),
        "a part that is not collated keeps every name"
    );
}
