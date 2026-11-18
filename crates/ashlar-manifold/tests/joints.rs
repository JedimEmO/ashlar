//! Jointed and fracturable elements through the bake: never joined into a
//! cell or a merge group, and a door's cooked collider swings with it.
#![allow(
    clippy::unwrap_used,
    clippy::unnecessary_wraps,
    reason = "fixtures built by hand; a tangent generator with the signature the cook asks for"
)]
use ashlar::{
    Axis, Building, Collision, CookedBuilding, Element, Fracture, Geometry, Instance, Joint,
    LodCell, LodPolicy, MergeGroup, Part, Pose, TangentInput,
};
use ashlar_manifold::{ManifoldMesher, bake};
use glam::DVec3;

fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

/// A 4 × 3 × 0.3 m wall with a 1.0 × 2.1 m doorway at x 1.5 to 2.5, and a
/// 5 cm leaf filling the doorway's outer half, hinged on its west jamb to
/// swing out to -Z.
fn doorway() -> Part {
    Part::builder("test:doorway")
        .element(
            Element::new(
                "wall",
                Geometry::cuboid([4.0, 3.0, 0.3]).subtract(
                    Geometry::cuboid([1.0, 2.1, 0.5])
                        .placed(Pose::at([1.5, 0.0, -0.1]))
                        .portal("door"),
                ),
                "wall",
            )
            .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "leaf",
                Geometry::cuboid([1.0, 2.1, 0.05]).placed(Pose::at([1.5, 0.0, 0.0])),
                "door",
            )
            .collision(Collision::Bounds)
            .on_joint("leaf"),
        )
        .joint(Joint::hinge("leaf", Pose::at([1.5, 0.0, 0.0]), Axis::Y, [0.0, 1.6]).closing("door"))
        .build()
        .unwrap()
}

fn crate_part() -> Part {
    Part::builder("test:crate")
        .element(
            Element::new(
                "body",
                Geometry::cuboid([0.9; 3])
                    .subtract(Geometry::cuboid([0.82; 3]).placed(Pose::at([0.04; 3]))),
                "crate",
            )
            .collision(Collision::Bounds)
            .fracture(Fracture::new(11, 8, "splinters")),
        )
        .build()
        .unwrap()
}

fn slab() -> Part {
    Part::builder("test:slab")
        .element(Element::new(
            "slab",
            Geometry::cuboid([6.0, 0.2, 6.0]),
            "floor",
        ))
        .element(Element::new(
            "step",
            Geometry::cuboid([1.0, 0.2, 0.6]).placed(Pose::at([1.5, 0.2, -0.6])),
            "floor",
        ))
        .build()
        .unwrap()
}

fn yard(merged: bool) -> Building {
    let mut builder = Building::builder("test:yard")
        .part(doorway())
        .part(crate_part())
        .part(slab())
        .material("wall", "test:plaster")
        .material("door", "test:oak")
        .material("crate", "test:oak")
        .material("splinters", "test:varnished-oak")
        .material("floor", "test:flags")
        .group(MergeGroup::new("ground"))
        .instance(Instance::new("house", "test:doorway").group("ground"))
        .instance(
            Instance::new("crate", "test:crate")
                .placed(Pose::at([0.5, 0.0, -2.0]))
                .group("ground"),
        )
        .instance(
            Instance::new("slab", "test:slab")
                .placed(Pose::at([-1.0, -0.2, -3.0]))
                .group("ground"),
        );
    if merged {
        builder = builder.merged();
    }
    builder.build().unwrap()
}

fn is_dynamic(instance: &str, element: &str) -> bool {
    matches!((instance, element), ("house", "leaf") | ("crate", "body"))
}

#[test]
fn a_cell_level_keeps_dynamic_elements_out_of_its_cells() {
    let building = yard(false);
    let ladder = [
        LodPolicy::full(Some(60.0)),
        LodPolicy {
            cell: Some(LodCell::Side(4.0)),
            ..LodPolicy::full(None)
        },
    ];
    let baked = bake(&building, &ladder, &ManifoldMesher::default()).unwrap();
    let level = &baked.levels[1];
    let parts: Vec<&str> = level.parts.keys().map(String::as_str).collect();
    assert_eq!(parts, ["test:crate", "test:doorway"]);
    assert!(
        level.parts["test:doorway"]
            .iter()
            .all(|mesh| mesh.id == "leaf"),
        "the doorway keeps only its leaf"
    );
    assert!(
        level.parts["test:crate"]
            .iter()
            .all(|mesh| mesh.id == "body")
    );
    assert!(
        level
            .parts
            .values()
            .flatten()
            .all(|mesh| mesh.mesh.triangle_count() > 0),
        "the kept meshes are whole"
    );
    assert!(!level.groups.is_empty(), "the rest is joined into cells");
    let operands: Vec<(&str, &str)> = level
        .groups
        .iter()
        .flat_map(|group| &group.operands)
        .map(|operand| (operand.instance.as_str(), operand.element.as_str()))
        .collect();
    assert!(
        operands.iter().all(|(i, e)| !is_dynamic(i, e)),
        "no cell names a dynamic element: {operands:?}"
    );
    for expected in [("house", "wall"), ("slab", "slab"), ("slab", "step")] {
        assert!(operands.contains(&expected), "{expected:?} is in a cell");
    }

    // The cooked file draws the leaf at that level under its joint.
    let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    let leaf = cooked
        .pieces(1)
        .find(|piece| {
            matches!(
                piece.origin,
                ashlar::PieceOrigin::Element {
                    element: "leaf",
                    ..
                }
            )
        })
        .expect("level 1 draws the leaf");
    assert_eq!(leaf.joint, cooked.joint_of(0, "leaf"));
}

#[test]
fn a_merged_building_keeps_a_jointed_leaf_its_own_piece() {
    let building = yard(true);
    let baked = bake(
        &building,
        &LodPolicy::ladder()[..2],
        &ManifoldMesher::default(),
    )
    .unwrap();
    for (index, level) in baked.levels.iter().enumerate() {
        assert!(
            level.parts["test:doorway"]
                .iter()
                .any(|mesh| mesh.id == "leaf" && mesh.mesh.triangle_count() > 0),
            "level {index} draws the leaf from parts"
        );
        assert!(!level.groups.is_empty(), "level {index} is merged");
        for group in &level.groups {
            assert!(
                group
                    .operands
                    .iter()
                    .all(|operand| !is_dynamic(&operand.instance, &operand.element)),
                "level {index} group {} holds a dynamic element",
                group.id
            );
        }
    }
}

/// Whether `point` lies in the convex hull of `vertices`, on the inner side of
/// every supporting plane through three of them.
fn hull_contains(vertices: &[DVec3], point: DVec3) -> bool {
    let eps = 1e-9;
    let n = vertices.len();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let [a, b, c] = [vertices[i], vertices[j], vertices[k]];
                let Some(normal) = (b - a).cross(c - a).try_normalize() else {
                    continue;
                };
                let sides: Vec<f64> = vertices.iter().map(|v| normal.dot(*v - a)).collect();
                let outward = if sides.iter().all(|d| *d <= eps) {
                    normal
                } else if sides.iter().all(|d| *d >= -eps) {
                    -normal
                } else {
                    continue;
                };
                if outward.dot(point - a) > eps {
                    return false;
                }
            }
        }
    }
    true
}

#[test]
fn a_cooked_door_swings_its_collider_with_it() {
    let building = Building::builder("test:house")
        .part(doorway())
        .material("wall", "test:plaster")
        .material("door", "test:oak")
        .instance(Instance::new("house", "test:doorway").placed(Pose::at([10.0, 0.0, 5.0])))
        .build()
        .unwrap();
    let baked = bake(&building, &[], &ManifoldMesher::default()).unwrap();
    let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    let joint = cooked.joint_of(0, "leaf").unwrap();
    assert_eq!(
        cooked.joints[joint].closes.len(),
        1,
        "the leaf shuts the doorway"
    );
    assert!(
        cooked
            .colliders()
            .iter()
            .all(|collider| collider.element != "leaf"),
        "the leaf is not static"
    );
    let colliders = cooked.joint_colliders(joint);
    assert_eq!(colliders.len(), 1);
    let blocked = |position: f64, point: DVec3| {
        let to_joint = cooked.joint_pose(joint, position).inverse();
        colliders.iter().any(|collider| {
            hull_contains(&collider.solid.vertices, to_joint.transform_point(point))
        })
    };
    // Five walking lines through the doorway at 1 m, 10 cm in from its jambs,
    // each from 1.5 m in front of the wall to 1.5 m behind it.
    let origin = DVec3::new(10.0, 0.0, 5.0);
    for x in [1.6, 1.8, 2.0, 2.2, 2.4] {
        let lane: Vec<DVec3> = (0..=300)
            .map(|step| origin + DVec3::new(x, 1.0, -1.5 + f64::from(step) * 0.01))
            .collect();
        assert!(
            lane.iter().any(|point| blocked(0.0, *point)),
            "the shut leaf blocks the lane at x = {x}"
        );
        assert!(
            lane.iter().all(|point| !blocked(1.6, *point)),
            "the open leaf clears the lane at x = {x}"
        );
    }
}
