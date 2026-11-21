//! The stone keep's exterior is assembled from many small solids (plinth
//! runs, quoins, surrounds, corbels, merlons, a turret, a roof). These tests
//! hold it to what a walkable building needs: every solid closed, the gate,
//! back door and wall walk clear of collision proxies, the rooms clear of the
//! exterior's proxies, and a triangle count that stays sane.
use std::collections::BTreeMap;

use ashlar::{ConvexSolid, GeometryMesher, LodPolicy, TriangleMesh};
use ashlar_manifold::{ManifoldMesher, bake, mesh_building};
use ashlar_showcase::{Scene, building};
use glam::DVec3;

/// The keep's own exterior parts; the rest are the floorplan's and the
/// furniture's.
const EXTERIOR_PARTS: [&str; 10] = [
    "keep:plinth",
    "keep:dressings",
    "keep:gate",
    "keep:postern",
    "keep:turret",
    "keep:parapet",
    "keep:roof",
    "keep:roof-slope",
    "keep:loop",
    "keep:light",
];

/// Wall walk level: wall head (7.66 m) plus the 0.22 m deck.
const WALK_Y: f64 = 7.88;

/// Every undirected edge of an unwelded mesh appears exactly twice, in
/// opposite directions, once its end points are quantised.
fn closed(mesh: &TriangleMesh) -> bool {
    let mut mesh = mesh.clone();
    mesh.unweld();
    let key = |p: DVec3| {
        #[expect(clippy::cast_possible_truncation, reason = "quantised micrometres")]
        let q = |v: f64| (v * 1e5).round() as i64;
        [q(p.x), q(p.y), q(p.z)]
    };
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for corners in mesh.corners() {
        let points = corners.map(|index| key(mesh.positions[index]));
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (from, to) = (points[a], points[b]);
            if from == to {
                continue;
            }
            if from < to {
                *edges.entry((from, to)).or_default() += 1;
            } else {
                *edges.entry((to, from)).or_default() -= 1;
            }
        }
    }
    edges.values().all(|count| *count == 0)
}

/// Whether `point` lies in the axis-aligned box round a proxy. A box is
/// conservative for a hull, so a point outside it is outside the proxy.
fn in_box(point: DVec3, solid: &ConvexSolid) -> bool {
    let [min, max] = solid.bounds().expect("a proxy has vertices");
    (0..3).all(|axis| point[axis] > min[axis] + 1e-6 && point[axis] < max[axis] - 1e-6)
}

#[test]
fn every_exterior_solid_of_the_keep_is_closed() {
    let keep = building(Scene::StoneKeep).expect("the keep builds");
    let mesher = ManifoldMesher::default();
    let mut open = Vec::new();
    for part in &keep.recipe().parts {
        if !EXTERIOR_PARTS.contains(&part.id.as_str()) {
            continue;
        }
        for element in &part.elements {
            let mesh = mesher
                .mesh(&element.geometry)
                .unwrap_or_else(|error| panic!("{}/{}: {error}", part.id, element.id));
            assert!(
                mesh.triangle_count() > 0,
                "{}/{} is empty",
                part.id,
                element.id
            );
            if !closed(&mesh) {
                open.push(format!("{}/{}", part.id, element.id));
            }
        }
    }
    assert!(open.is_empty(), "open solids: {open:?}");
}

#[test]
fn the_gate_the_back_door_and_the_wall_walk_are_clear_to_walk() {
    let keep = building(Scene::StoneKeep).expect("the keep builds");
    let meshed = mesh_building(&keep, &ManifoldMesher::default()).expect("the keep meshes");
    let colliders = meshed.colliders();
    let mut paths: Vec<(&str, DVec3)> = Vec::new();
    // Up the steps, through the gate arch and into the guardroom, at chest
    // height and at head height, 2.1 m above the 0.26 m threshold: the arch
    // springs at 2.21 m, so a proxy over the head that starts at the
    // springing would stop a tall walker.
    for step in 0..=30 {
        let z = -2.0 + f64::from(step) * 0.1;
        paths.push(("gate", DVec3::new(2.65, 1.20, z)));
        paths.push(("gate at head height", DVec3::new(2.65, 0.26 + 2.10, z)));
    }
    // Out of the armoury through the back door and down its step.
    for step in 0..=22 {
        let z = 6.0 + f64::from(step) * 0.1;
        paths.push(("postern", DVec3::new(5.95, 1.20, z)));
    }
    // Round the wall walk between the wall head and the roof, a metre up,
    // except at the front-east corner where the stair turret stands.
    let y = WALK_Y + 1.0;
    for step in 0..=70 {
        let t = f64::from(step) * 0.1;
        paths.push(("west walk", DVec3::new(-0.2, y, t)));
        paths.push(("back walk", DVec3::new(t, y, 6.8)));
        if t < 6.0 {
            paths.push(("front walk", DVec3::new(t, y, 0.0)));
        }
        if t > 1.0 {
            paths.push(("east walk", DVec3::new(7.6, y, t)));
        }
    }
    let mut blocked = Vec::new();
    for (path, point) in paths {
        for collider in &colliders {
            if in_box(point, &collider.solid) {
                blocked.push(format!(
                    "{path} at {point:?} by {}/{}",
                    collider.instance, collider.element
                ));
            }
        }
    }
    assert!(blocked.is_empty(), "blocked:\n{}", blocked.join("\n"));
}

#[test]
fn the_exterior_proxies_stay_out_of_the_rooms() {
    let keep = building(Scene::StoneKeep).expect("the keep builds");
    let meshed = mesh_building(&keep, &ManifoldMesher::default()).expect("the keep meshes");
    let exterior: Vec<_> = meshed
        .colliders()
        .into_iter()
        .filter(|collider| {
            keep.instance(&collider.instance)
                .is_some_and(|instance| EXTERIOR_PARTS.contains(&instance.part.as_str()))
        })
        .collect();
    assert_ne!(exterior, [] as [ashlar::InstanceCollider; 0]);
    let mut intruding = Vec::new();
    for room in keep.rooms() {
        let size = room.size;
        let at = room.pose.translation;
        // Half a metre in from every wall, so a proxy's box that only grazes
        // a corner from outside does not count.
        for i in 0..=8 {
            for j in 0..=8 {
                for k in 0..=3 {
                    let point = at
                        + DVec3::new(
                            0.5 + (size[0] - 1.0) * f64::from(i) / 8.0,
                            0.3 + (size[1] - 0.6) * f64::from(k) / 3.0,
                            0.5 + (size[2] - 1.0) * f64::from(j) / 8.0,
                        );
                    for collider in &exterior {
                        if in_box(point, &collider.solid) {
                            intruding.push(format!(
                                "{}/{} in {}",
                                collider.instance, collider.element, room.id
                            ));
                        }
                    }
                }
            }
        }
    }
    intruding.sort();
    intruding.dedup();
    assert!(intruding.is_empty(), "{intruding:?}");
}

#[test]
fn the_keep_stays_within_a_triangle_budget() {
    let keep = building(Scene::StoneKeep).expect("the keep builds");
    let meshed = mesh_building(&keep, &ManifoldMesher::default()).expect("the keep meshes");
    let drawn: usize = meshed
        .pieces()
        .map(|piece| piece.mesh.triangle_count())
        .sum();
    println!("stone keep: {drawn} triangles drawn");
    // The keep and the things its rooms are dressed with: the budget catches growth.
    assert!(drawn < 100_000, "{drawn} triangles");
}

#[test]
fn the_keep_bakes_down_the_ladder_with_closed_solids_at_every_level() {
    let keep = building(Scene::StoneKeep).expect("the keep builds");
    let mesher = ManifoldMesher::default();
    let baked = bake(&keep, &LodPolicy::ladder(), &mesher).expect("the keep bakes");
    let drawn: Vec<usize> = (0..baked.levels.len())
        .map(|level| {
            baked
                .level(level)
                .expect("a level")
                .pieces()
                .map(|piece| piece.mesh.triangle_count())
                .sum()
        })
        .collect();
    println!("stone keep levels: {drawn:?} triangles drawn");
    assert_eq!(drawn.len(), 3);
    assert!(drawn.windows(2).all(|pair| pair[1] < pair[0]), "{drawn:?}");
    let zero = baked.level(0).expect("level 0");
    let two = baked.level(2).expect("level 2");
    assert_eq!(zero.colliders().len(), two.colliders().len());
    assert_eq!(zero.portals().len(), two.portals().len());
    let ladder = LodPolicy::ladder();
    for (level, policy) in ladder.iter().enumerate().skip(1) {
        let simplified = keep
            .simplified(policy)
            .expect("simplifies")
            .expect("the keep survives");
        for part in &simplified.recipe().parts {
            for element in &part.elements {
                let mesh = mesher
                    .mesh(&element.geometry)
                    .unwrap_or_else(|error| panic!("{}/{}: {error}", part.id, element.id));
                assert!(
                    closed(&mesh),
                    "at {policy:?}: {}/{} is not closed",
                    part.id,
                    element.id
                );
            }
        }
        // The keep's silhouette survives every level: both roof slopes with
        // the strip under the ridge, the parapet runs and their merlons, the
        // wallheads under the eaves, the chimney, the porch and the plinth.
        let has = |part_id: &str, element_id: &str| {
            simplified.recipe().parts.iter().any(|part| {
                part.id == part_id && part.elements.iter().any(|element| element.id == element_id)
            })
        };
        let mut missing = Vec::new();
        for (part_id, element_id) in [
            ("keep:roof-slope", "slates_0_0"),
            ("keep:roof-slope", "slates_1_1"),
            ("keep:roof-slope", "slates_2_3"),
            ("keep:parapet", "parapet_front"),
            ("keep:parapet", "parapet_back"),
            ("keep:parapet", "parapet_east"),
            ("keep:parapet", "parapet_west"),
            ("keep:roof", "wallhead_0"),
            ("keep:roof", "wallhead_1"),
            ("keep:roof", "gable_0"),
            ("keep:roof", "gable_1"),
            ("keep:roof", "ridge"),
            ("keep:roof", "chimney_stack"),
            ("keep:gate", "porch_pier_west"),
            ("keep:gate", "porch_pier_east"),
            ("keep:gate", "porch_spandrels"),
            ("keep:gate", "porch_lintel"),
            ("keep:gate", "step_lower"),
            ("keep:plinth", "batter_west"),
            ("keep:turret", "turret_roof"),
        ] {
            if !has(part_id, element_id) {
                missing.push(format!("{part_id}/{element_id}"));
            }
        }
        assert!(missing.is_empty(), "level {level} lost {missing:?}");
        // A far parapet run keeps its merlons: it rises 2 m above the walk.
        let parapet = simplified
            .recipe()
            .parts
            .iter()
            .find(|part| part.id == "keep:parapet")
            .and_then(|part| {
                part.elements
                    .iter()
                    .find(|element| element.id == "parapet_front")
            })
            .expect("the front parapet run");
        let mesh = mesher
            .mesh(&parapet.geometry)
            .expect("the front run meshes");
        let (low, high) = mesh
            .positions
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
                (low.min(p.y), high.max(p.y))
            });
        assert!(
            high - low > 1.8,
            "level {level}: the front run is {:.2} m tall",
            high - low
        );
    }
}

/// The keep's play rows find what they name: each chest by its instance id with its body
/// `chest_body` and its lid on the hinge `lid`, the solar's bookcase with its `carcass`, the
/// bed, and the guard room's table.
#[test]
fn the_keep_keeps_its_named_instances() {
    let keep = building(Scene::StoneKeep).expect("the keep builds");
    let mut missing = Vec::new();
    for (instance, element, joint) in [
        ("armoury_chest_a", "chest_body", Some("lid")),
        ("armoury_chest_b", "chest_body", Some("lid")),
        ("chamber_chest", "chest_body", Some("lid")),
        ("solar_shelf", "carcass", None),
        ("chamber_bed", "bedframe", None),
        ("guard_hearth", "masonry", None),
        ("solar_hearth", "masonry", None),
    ] {
        let Some(found) = keep.instance(instance) else {
            missing.push(format!("no instance {instance}"));
            continue;
        };
        let part = keep.part(&found.part).expect("an instance's part");
        if !part.elements.iter().any(|e| e.id == element) {
            missing.push(format!("{instance} has no {element}"));
        }
        if let Some(joint) = joint
            && !part.joints.iter().any(|j| j.id == joint)
        {
            missing.push(format!("{instance} has no joint {joint}"));
        }
    }
    let table = keep
        .instance("guard_table")
        .expect("the guard room's table");
    assert!(
        keep.part(&table.part)
            .expect("the table's part")
            .sockets
            .iter()
            .any(|s| s.id == "top"),
        "the guard table is a trestle with a top"
    );
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
