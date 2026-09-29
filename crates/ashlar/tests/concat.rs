//! A level joined into cells: `MeshedBuilding::concatenated`, with no kernel.
//! Every mesh here is built by hand, so every triangle's place is known.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "fixtures built in the test, compared against the same arithmetic"
)]
use std::collections::BTreeMap;

use ashlar::{
    BakedBuilding, BakedLevel, Binding, Building, DamageLog, Element, ElementMesh, FaceOrigin,
    FaceSource, Geometry, GroupBatch, Instance, LodCell, MergeGroup, MergedGroup, MeshedBuilding,
    Operand, Part, PieceOrigin, Pose, Side, TriangleMesh,
};
use glam::{DQuat, DVec3};

/// `sources.len()` distinct, tilted triangles in part space, each with its own
/// three vertices and its face normal, so a rotation shows in every one.
fn soup(sources: &[FaceSource], offset: f64) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    for (k, source) in sources.iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "a handful of triangles")]
        let x = offset + k as f64 * 0.5;
        let points = [
            DVec3::new(x, 0.0, 0.0),
            DVec3::new(x + 0.4, 0.1, 0.2),
            DVec3::new(x, 1.0, 0.1),
        ];
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize();
        mesh.push_triangle(points, [normal; 3], points.map(|p| [p.x, p.y]), *source);
    }
    mesh
}

fn tile() -> Part {
    Part::builder("t:tile")
        .element(Element::new("body", Geometry::cuboid([1.0; 3]), "wall").cut_material("reveal"))
        .element(Element::new("liner", Geometry::cuboid([1.0, 1.0, 0.1]), "wall").interior())
        .element(Element::new(
            "trim",
            Geometry::cuboid([1.0, 0.1, 0.1]),
            "trim",
        ))
        .build()
        .unwrap()
}

/// The tile's meshes: the body in two batches, its own faces and its cut
/// faces (from cutters 0 and 2), the liner, and the trim.
fn tile_meshes() -> Vec<ElementMesh> {
    let element = |id: &str, slot: &str, is_cut, side, mesh| ElementMesh {
        id: id.into(),
        material_slot: slot.into(),
        is_cut,
        side,
        mesh,
    };
    vec![
        element(
            "body",
            "wall",
            false,
            Side::Exterior,
            soup(&[FaceSource::BODY; 3], 0.0),
        ),
        element(
            "body",
            "reveal",
            true,
            Side::Exterior,
            soup(&[FaceSource::cutter(0), FaceSource::cutter(2)], 0.0),
        ),
        element(
            "liner",
            "wall",
            false,
            Side::Interior,
            soup(&[FaceSource::BODY; 2], 0.1),
        ),
        element(
            "trim",
            "trim",
            false,
            Side::Exterior,
            soup(&[FaceSource::BODY], 0.2),
        ),
    ]
}

fn meshed(building: Building) -> MeshedBuilding {
    MeshedBuilding {
        building,
        parts: BTreeMap::from([("t:tile".to_owned(), tile_meshes())]),
        part_colliders: BTreeMap::new(),
        part_portals: BTreeMap::new(),
        groups: Vec::new(),
        damage: DamageLog::default(),
    }
}

/// Three tiles: one where it was authored, one turned a quarter about Y and
/// moved, one turned about a skew axis and moved to negative coordinates. The
/// last wears its own trim.
fn street() -> Building {
    Building::builder("t:street")
        .part(tile())
        .material("wall", "t:plaster")
        .material("reveal", "t:steel")
        .material("trim", "t:brass")
        .instance(Instance::new("a", "t:tile"))
        .instance(Instance::new("b", "t:tile").placed(
            Pose::at([12.0, 0.0, 3.0]).rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
        ))
        .instance(
            Instance::new("c", "t:tile")
                .placed(Pose::at([-7.0, 2.0, -13.0]).rotated(DQuat::from_axis_angle(
                    DVec3::new(1.0, 2.0, 0.5).normalize(),
                    0.7,
                )))
                .material("trim", "t:copper"),
        )
        .build()
        .unwrap()
}

fn close(a: DVec3, b: DVec3) -> bool {
    a.distance(b) < 1e-12
}

#[test]
fn every_triangle_is_the_placed_input_triangle_and_none_is_lost() {
    let meshed = meshed(street());
    let groups = meshed.concatenated(LodCell::Whole).unwrap();
    assert_eq!(groups.len(), 1, "one cell for the whole building");
    let group = &groups[0];
    assert_eq!(group.id, "cell:whole");
    assert_eq!(group.storey, None);
    assert!(group.collider.is_none());

    let input: usize = meshed.pieces().map(|p| p.mesh.triangle_count()).sum();
    let output: usize = group.batches.iter().map(|b| b.mesh.triangle_count()).sum();
    assert_eq!(output, input, "concatenation keeps every triangle");

    // Each batch is the pieces of its binding and side, in walk order, placed.
    for batch in &group.batches {
        assert!(batch.mesh.is_consistent());
        let mut expected: Vec<([DVec3; 3], [DVec3; 3], [[f64; 2]; 3])> = Vec::new();
        for piece in meshed
            .pieces()
            .filter(|p| *p.binding == batch.binding && p.side == batch.side)
        {
            for corners in piece.mesh.corners() {
                expected.push((
                    corners.map(|i| piece.pose.transform_point(piece.mesh.positions[i])),
                    corners.map(|i| piece.pose.rotation * piece.mesh.normals[i]),
                    corners.map(|i| piece.mesh.uvs[i]),
                ));
            }
        }
        let got: Vec<_> = batch.mesh.corners().collect();
        assert_eq!(got.len(), expected.len(), "{:?}", batch.binding);
        for (corners, (positions, normals, uvs)) in got.iter().zip(&expected) {
            for k in 0..3 {
                assert!(close(batch.mesh.positions[corners[k]], positions[k]));
                assert!(close(batch.mesh.normals[corners[k]], normals[k]));
                assert!((batch.mesh.normals[corners[k]].length() - 1.0).abs() < 1e-12);
                assert_eq!(batch.mesh.uvs[corners[k]], uvs[k], "UVs are carried");
            }
            // Winding: the placed face normal agrees with the turned normal.
            let [p0, p1, p2] = corners.map(|i| batch.mesh.positions[i]);
            let face = (p1 - p0).cross(p2 - p0).normalize();
            assert!(face.dot(batch.mesh.normals[corners[0]]) > 0.999);
        }
    }

    // Bounds are the bounds of the vertices.
    let [low, high] = group.bounds.unwrap();
    for batch in &group.batches {
        for point in &batch.mesh.positions {
            assert!(point.cmpge(low).all() && point.cmple(high).all());
        }
    }
    assert!(low.x < -5.0 && high.x > 11.0, "{low} {high}");
}

#[test]
fn batches_split_by_binding_and_side() {
    let groups = meshed(street()).concatenated(LodCell::Whole).unwrap();
    let keys: Vec<(String, Side)> = groups[0]
        .batches
        .iter()
        .map(|b| (b.binding.material.clone(), b.side))
        .collect();
    // Plaster twice, outside and in; the steel reveals; two trims, because the
    // third tile's override is a binding of its own.
    assert_eq!(
        keys,
        vec![
            ("t:brass".to_owned(), Side::Exterior),
            ("t:copper".to_owned(), Side::Exterior),
            ("t:plaster".to_owned(), Side::Exterior),
            ("t:plaster".to_owned(), Side::Interior),
            ("t:steel".to_owned(), Side::Exterior),
        ]
    );
}

#[test]
fn pieces_land_in_the_cell_of_their_centre_negative_coordinates_included() {
    let meshed = meshed(street());
    let groups = meshed.concatenated(LodCell::Side(10.0)).unwrap();
    let ids: Vec<&str> = groups.iter().map(|g| g.id.as_str()).collect();
    // `a` stands about (0.3, 0.5, 0.1): cell (0, 0). `b` about (12.1, 0.5,
    // 2.7): cell (1, 0). `c` about (-7, 2.5, -13): cell (-1, -2).
    assert_eq!(ids, vec!["cell:10m:-1,-2", "cell:10m:0,0", "cell:10m:1,0"]);
    for group in &groups {
        let [low, high] = group.bounds.unwrap();
        let centre = (low + high) * 0.5;
        let expected = LodCell::Side(10.0).of(centre.x, centre.z);
        assert!(
            group
                .id
                .ends_with(&format!("{},{}", expected.0, expected.1))
        );
        let instances: Vec<&str> = group.operands.iter().map(|o| o.instance.as_str()).collect();
        assert!(instances.windows(2).all(|w| w[0] == w[1]), "{instances:?}");
    }
    assert_eq!(LodCell::Side(10.0).of(-0.0, -1e-9), (0, -1));
    assert_eq!(LodCell::Side(10.0).of(-10.0, 9.999), (-1, 0));
    assert_eq!(LodCell::Whole.of(-1e9, 1e9), (0, 0));
}

#[test]
fn operands_and_faces_name_the_instance_and_element_they_came_from() {
    let mut meshed = meshed(street());
    // A merge group over two placed elements, with a face a hit exposed.
    let mut batch = soup(
        &[
            FaceSource {
                operand: 1,
                origin: FaceOrigin::Cutter(4),
            },
            FaceSource::BODY,
            FaceSource {
                operand: FaceSource::NO_OPERAND,
                origin: FaceOrigin::Damage(0),
            },
        ],
        0.3,
    );
    batch.weld(ashlar::WELD_TOLERANCE);
    meshed.groups.push(MergedGroup {
        id: "g".into(),
        storey: Some(2),
        operands: vec![
            Operand {
                instance: "b".into(),
                element: "liner".into(),
            },
            Operand {
                instance: "c".into(),
                element: "body".into(),
            },
        ],
        batches: vec![GroupBatch {
            binding: Binding::new("t:plaster"),
            side: Side::Exterior,
            mesh: batch,
        }],
        bounds: None,
        collider: None,
    });
    let groups = meshed.concatenated(LodCell::Whole).unwrap();
    let group = &groups[0];
    let operands: Vec<(&str, &str)> = group
        .operands
        .iter()
        .map(|o| (o.instance.as_str(), o.element.as_str()))
        .collect();
    // In the order the walk first meets them: the merge group's batch, then
    // the instances' elements.
    assert_eq!(
        operands,
        vec![
            ("c", "body"),
            ("b", "liner"),
            ("a", "body"),
            ("a", "liner"),
            ("a", "trim"),
            ("b", "body"),
            ("b", "trim"),
            ("c", "liner"),
            ("c", "trim"),
        ]
    );

    // Walk the pieces again and check each one's faces where they landed.
    let mut cursor: BTreeMap<(Binding, Side), usize> = BTreeMap::new();
    for piece in meshed.pieces() {
        let batch = group
            .batches
            .iter()
            .find(|b| b.binding == *piece.binding && b.side == piece.side)
            .unwrap();
        let start = cursor
            .entry((piece.binding.clone(), piece.side))
            .or_default();
        for (face, source) in piece.mesh.sources.iter().enumerate() {
            let landed = batch.mesh.sources[*start + face];
            assert_eq!(landed.origin, source.origin, "the origin is carried");
            let named = match piece.origin {
                PieceOrigin::Element {
                    instance, element, ..
                } => Some((instance.to_owned(), element.to_owned())),
                PieceOrigin::Group { group: id, .. } => {
                    let members = &meshed.groups.iter().find(|g| g.id == id).unwrap().operands;
                    members
                        .get(source.operand as usize)
                        .map(|o| (o.instance.clone(), o.element.clone()))
                }
                _ => unreachable!(),
            };
            match named {
                Some((instance, element)) => {
                    let operand = &group.operands[landed.operand as usize];
                    assert_eq!((&operand.instance, &operand.element), (&instance, &element));
                }
                None => assert_eq!(landed.operand, FaceSource::NO_OPERAND),
            }
            assert_eq!(landed.is_cut(), source.is_cut(), "a cut face stays cut");
        }
        *start += piece.mesh.triangle_count();
    }
}

#[test]
fn a_cell_id_never_takes_a_declared_group_or_the_building_id() {
    let mut recipe = street().into_recipe();
    recipe.id = "cell:whole".into();
    recipe.groups.push(MergeGroup::new("cell:whole~"));
    recipe.groups.push(MergeGroup::new("cell:2m:0,0"));
    let meshed = meshed(recipe.build().unwrap());
    assert_eq!(
        meshed.concatenated(LodCell::Whole).unwrap()[0].id,
        "cell:whole~~"
    );
    let ids: Vec<String> = meshed
        .concatenated(LodCell::Side(2.0))
        .unwrap()
        .into_iter()
        .map(|g| g.id)
        .collect();
    assert!(ids.contains(&"cell:2m:0,0~".to_owned()), "{ids:?}");
}

#[test]
fn a_cell_that_is_not_a_positive_length_is_refused() {
    let meshed = meshed(street());
    for side in [0.0, -4.0, f64::NAN, f64::INFINITY] {
        let error = meshed.concatenated(LodCell::Side(side)).unwrap_err();
        assert!(error.reason.contains("positive"), "{error}");
        assert!(error.reason.contains("LodCell::Whole"), "{error}");
    }
}

#[test]
fn empty_pieces_are_skipped_and_an_empty_level_joins_to_nothing() {
    let mut meshed = meshed(street());
    meshed.parts.get_mut("t:tile").unwrap().push(ElementMesh {
        id: "trim".into(),
        material_slot: "trim".into(),
        is_cut: false,
        side: Side::Interior,
        mesh: TriangleMesh::default(),
    });
    let groups = meshed.concatenated(LodCell::Whole).unwrap();
    assert!(
        groups[0]
            .batches
            .iter()
            .all(|b| !(b.side == Side::Interior && b.binding.material == "t:brass")),
        "an empty piece makes no batch"
    );
    meshed.parts.clear();
    assert!(meshed.concatenated(LodCell::Whole).unwrap().is_empty());
}

fn baked(building: &Building) -> BakedBuilding {
    let meshed = meshed(building.clone());
    let joined = meshed.concatenated(LodCell::Side(10.0)).unwrap();
    BakedBuilding::new(
        building.clone(),
        vec![
            BakedLevel {
                until: Some(80.0),
                parts: meshed.parts.clone(),
                groups: Vec::new(),
            },
            BakedLevel {
                until: None,
                parts: BTreeMap::new(),
                groups: joined,
            },
        ],
        BTreeMap::new(),
        BTreeMap::new(),
    )
}

#[test]
fn the_same_input_writes_the_same_bytes() {
    let building = street();
    let first = baked(&building).write().unwrap();
    let second = baked(&building).write().unwrap();
    assert!(first == second, "a bake is compared byte for byte");
}

#[test]
fn a_concatenated_last_level_writes_and_reads_back_with_no_parts() {
    let original = baked(&street());
    let bytes = original.write().unwrap();
    let back = BakedBuilding::read(&bytes).unwrap();
    assert_eq!(back.levels.len(), 2);
    assert!(
        back.levels[1].parts.is_empty(),
        "a joined level has no parts"
    );
    assert_eq!(back.triangles(), original.triangles());
    let (ours, theirs) = (&original.levels[1].groups, &back.levels[1].groups);
    assert_eq!(ours.len(), theirs.len());
    for (a, b) in ours.iter().zip(theirs) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.operands, b.operands);
        assert_eq!(a.storey, b.storey);
        assert_eq!(a.batches.len(), b.batches.len());
        for (x, y) in a.batches.iter().zip(&b.batches) {
            assert_eq!(x.binding, y.binding);
            assert_eq!(x.side, y.side);
            assert_eq!(x.mesh.sources, y.mesh.sources);
            assert_eq!(x.mesh.indices, y.mesh.indices);
        }
    }
    // Positions narrow to f32 on disk; a second write of what was read is the
    // same file.
    assert!(
        back.write().unwrap() == bytes,
        "a read file writes back as itself"
    );
    // The level draws exactly its groups.
    let level = back.level(1).unwrap();
    assert_eq!(
        level.pieces().count(),
        theirs.iter().map(|g| g.batches.len()).sum::<usize>()
    );
    assert!(
        level
            .pieces()
            .all(|p| matches!(p.origin, PieceOrigin::Group { .. }))
    );
}
