//! `Floorplan` dress through the kernel: a plan with every piece of dress
//! meshes with no face on another's plane at level 0 or level 1, and a door
//! leaf's cooked collider turns with its hinge.
#![allow(
    clippy::unwrap_used,
    clippy::unnecessary_wraps,
    clippy::cast_precision_loss,
    reason = "fixtures built by hand; a tangent generator with the signature the cook asks for; \
              a count of hull vertices"
)]

use ashlar::glam::DVec3;
use ashlar::{
    Building, CookedBuilding, Cutout, DoorLeaf, DoorSpec, Floorplan, LodPolicy, MeshedBuilding,
    RoomSpec, StoreyPlan, TangentInput, WindowDress, WindowSpec,
};
use ashlar_manifold::{ManifoldMesher, bake, mesh_building};

const SLOTS: [&str; 13] = [
    "facade",
    "structure",
    "trim",
    "sill",
    "reveal",
    "glass",
    "plaster",
    "floor",
    "ceiling",
    "door",
    "metal",
    "curtain",
    "glass_far",
];

fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

fn rect(id: &str, min: [f64; 2], size: [f64; 2]) -> RoomSpec {
    RoomSpec::rect(id, min, size, "plaster", "floor", "ceiling")
}

fn floorplan() -> Floorplan {
    let mut plan = Floorplan::new("fp")
        .wall_thicknesses(0.28, 0.14)
        .door_slot("door")
        .far_glass_slot("glass_far");
    for slot in SLOTS {
        plan = plan.material(slot, format!("test:{slot}"));
    }
    plan
}

fn dress(bars: [u32; 2], shutters: bool) -> WindowDress {
    WindowDress {
        bars,
        shutters,
        stool: true,
        curtains: true,
    }
}

/// Two storeys: a hall and a living room in front of an L-shaped kitchen,
/// two bedrooms over them, every door leafed, both styles of leaf, every
/// window barred, stooled and curtained, most shuttered, and a stair well.
fn dressed_house() -> Building {
    let ground = StoreyPlan::new("g", 0, 0.0, 2.7)
        .room(rect("hall", [0.0, 0.0], [3.0, 4.0]).with_trim("trim"))
        .room(rect("living", [3.0, 0.0], [5.0, 4.0]))
        .room(RoomSpec::polygon(
            "kitchen",
            [
                [0.0, 4.0],
                [8.0, 4.0],
                [8.0, 6.0],
                [4.0, 6.0],
                [4.0, 7.5],
                [0.0, 7.5],
            ],
            "plaster",
            "floor",
            "ceiling",
        ))
        .door(
            DoorSpec::new("front", [1.5, 0.0])
                .size(1.0, 2.1)
                .with_leaf(DoorLeaf::boarded()),
        )
        .door(
            DoorSpec::new("hall-living", [3.0, 2.0])
                .size(0.9, 2.05)
                .with_leaf(DoorLeaf::panelled().into_room("living").standing_open(1.45)),
        )
        .door(
            DoorSpec::new("hall-kitchen", [1.5, 4.0])
                .size(0.9, 2.05)
                .with_leaf(DoorLeaf::boarded().into_room("kitchen")),
        )
        .window(
            WindowSpec::new("living-front", [5.5, 0.0])
                .dimensions(1.2, 1.3, 0.9)
                .dressed(dress([3, 3], true)),
        )
        .window(
            WindowSpec::new("living-east", [8.0, 2.0])
                .dimensions(1.0, 1.3, 0.9)
                .dressed(dress([2, 3], true)),
        )
        .window(
            WindowSpec::new("kitchen-back", [2.0, 7.5])
                .dimensions(1.0, 1.2, 0.9)
                .dressed(dress([3, 3], true)),
        )
        .window(
            WindowSpec::new("kitchen-east", [8.0, 5.0])
                .dimensions(1.0, 1.2, 0.9)
                .dressed(dress([2, 2], false)),
        )
        .window(
            WindowSpec::new("hall-west", [0.0, 2.0])
                .dimensions(0.6, 0.8, 1.2)
                .with_glazing(false),
        );
    let upper = StoreyPlan::new("u", 1, 2.9, 2.5)
        .room(rect("bed1", [0.0, 0.0], [4.0, 4.0]))
        .room(rect("bed2", [4.0, 0.0], [4.0, 4.0]))
        .door(
            DoorSpec::new("beds", [4.0, 2.0])
                .size(0.85, 2.0)
                .with_leaf(DoorLeaf::panelled().into_room("bed2").standing_open(1.45)),
        )
        .window(
            WindowSpec::new("bed1-front", [2.0, 0.0])
                .dimensions(1.0, 1.2, 0.8)
                .dressed(dress([3, 3], true)),
        )
        .window(
            WindowSpec::new("bed2-front", [6.0, 0.0])
                .dimensions(1.0, 1.2, 0.8)
                .dressed(dress([2, 3], true)),
        )
        .cutout(Cutout::rect("well", [0.5, 1.0], [1.0, 2.0]));
    floorplan().storey(ground).storey(upper).build().unwrap()
}

fn fights(name: &str, meshed: &MeshedBuilding) -> usize {
    let overlaps = meshed.coplanar_overlaps();
    for overlap in &overlaps {
        println!(
            "{name}: {} ({}) / {} ({}): {:.5} m^2 at {:?} facing {:?}, covered {}",
            overlap.first,
            overlap.first_binding.material,
            overlap.second,
            overlap.second_binding.material,
            overlap.area,
            overlap.point,
            overlap.normal,
            overlap.covered
        );
    }
    overlaps.len()
}

#[test]
fn a_fully_dressed_plan_meshes_with_no_coplanar_overlap() {
    let mesher = ManifoldMesher::default();
    let building = dressed_house();
    let near = mesh_building(&building, &mesher).unwrap();
    // The dress is there to be checked: leaves, irons, stools, curtains,
    // shutters and barred frames are all among the pieces.
    let pieces: Vec<String> = near
        .parts
        .values()
        .flatten()
        .map(|element| element.id.clone())
        .collect();
    for prefix in [
        "leaf_",
        "leaf_iron_",
        "win_stool_",
        "curtains_",
        "shutters_",
        "win_frame_",
    ] {
        assert!(
            pieces.iter().any(|id| id.starts_with(prefix)),
            "level 0 meshes a {prefix} piece"
        );
    }
    assert_eq!(fights("level 0", &near), 0, "level 0 has coplanar pairs");

    let ladder = LodPolicy::ladder();
    let coarse = building.simplified(&ladder[1]).unwrap().unwrap();
    let far = mesh_building(&coarse, &mesher).unwrap();
    assert_eq!(fights("level 1", &far), 0, "level 1 has coplanar pairs");
}

/// Whether `point` lies in the convex hull of `vertices`, on the inner side
/// of every supporting plane through three of them.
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
fn the_door_proxy_moves_with_its_joint() {
    // Two rooms either side of a partition at x = 4, and a boarded leaf
    // swinging into the east room.
    let building = floorplan()
        .storey(
            StoreyPlan::new("g", 0, 0.0, 2.7)
                .room(rect("a", [0.0, 0.0], [4.0, 3.0]))
                .room(rect("b", [4.0, 0.0], [3.0, 3.0]))
                .door(
                    DoorSpec::new("d", [4.0, 1.5])
                        .size(0.9, 2.05)
                        .with_leaf(DoorLeaf::boarded().into_room("b")),
                ),
        )
        .build()
        .unwrap();
    let baked = bake(&building, &[], &ManifoldMesher::default()).unwrap();
    let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    let joint = cooked
        .joints
        .iter()
        .position(|joint| joint.id == "d")
        .expect("the leaf's joint is cooked");
    assert_eq!(
        cooked.joints[joint].closes.len(),
        1,
        "the leaf shuts the doorway"
    );
    assert!(
        cooked
            .colliders()
            .iter()
            .all(|collider| !collider.element.starts_with("leaf_")),
        "the leaf is not static"
    );
    let colliders = cooked.joint_colliders(joint);
    assert_eq!(
        colliders.len(),
        1,
        "the leaf has one proxy, and its iron none"
    );
    let [low, high] = cooked.joints[joint].kind.limits().unwrap();
    let open = if high > 0.0 { high } else { low };
    let blocked = |position: f64, point: DVec3| {
        let to_joint = cooked.joint_pose(joint, position).inverse();
        colliders.iter().any(|collider| {
            hull_contains(&collider.solid.vertices, to_joint.transform_point(point))
        })
    };
    // Lanes through the doorway at 1 m, from 15 cm off the hinge jamb to
    // 15 cm off the other, each from 1.5 m in room a to 1.5 m in room b.
    let hinge = cooked.joint_pose(joint, 0.0).translation;
    let towards = (1.5 - hinge.z).signum();
    for k in 0..=6 {
        let z = hinge.z + towards * (0.15 + 0.1 * f64::from(k));
        let lane: Vec<DVec3> = (0..=300)
            .map(|step| DVec3::new(2.5 + f64::from(step) * 0.01, 1.0, z))
            .collect();
        assert!(
            lane.iter().any(|point| blocked(0.0, *point)),
            "the shut leaf blocks the lane at z = {z}"
        );
        assert!(
            lane.iter().all(|point| !blocked(open, *point)),
            "the open leaf clears the lane at z = {z}"
        );
    }
    // And it stands open in room b, clear of the partition's face at 4.07.
    let to_world = cooked.joint_pose(joint, open);
    for collider in &colliders {
        let vertices = &collider.solid.vertices;
        let middle = vertices.iter().copied().sum::<DVec3>() / vertices.len() as f64;
        let middle = to_world.transform_point(middle);
        assert!(
            middle.x > 4.07 + 0.3,
            "the open leaf stands at {middle}, not in room b"
        );
    }
}
