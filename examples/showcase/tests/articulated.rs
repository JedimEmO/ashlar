//! The keep yard's moving and breaking parts, held to what they are for: a
//! shut door blocks its doorway and shuts its portal and an open one clears
//! both, the sails turn clear of the ground and the buck, the banners never
//! reach the wall, and the breakables break into closed shards that fill
//! them. The cottage's doors are held to the same.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use ashlar::collision_file::CollisionFile;
use ashlar::glam::{DQuat, DVec3};
use ashlar::{CookedBuilding, InstanceCollider, JointKind, LodPolicy, TangentInput, TriangleMesh};
use ashlar_manifold::{ManifoldMesher, bake, mesh_building};
use ashlar_showcase::{Scene, building, yard};

/// The keep's front wall face, `z` in the keep's own frame.
const FRONT_FACE: f64 = -0.6;

/// `scene` baked at level zero alone and cooked.
fn cook(scene: Scene) -> CookedBuilding {
    // Nothing here reads a tangent.
    let tangents = |input: &TangentInput<'_>| -> Result<Vec<[f32; 4]>, String> {
        Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
    };
    let recipe = building(scene).expect("the scene builds");
    let baked = bake(
        &recipe,
        &[LodPolicy::full(None)],
        &ManifoldMesher::default(),
    )
    .expect("the scene bakes");
    CookedBuilding::read(&baked.write_cooked(&tangents).expect("it cooks")).expect("it reads")
}

/// The keep yard, cooked once for every test here that reads it.
fn keep_yard() -> &'static CookedBuilding {
    static COOKED: OnceLock<CookedBuilding> = OnceLock::new();
    COOKED.get_or_init(|| cook(Scene::KeepYard))
}

/// The joint `id` of placement `instance`.
fn joint(cooked: &CookedBuilding, instance: &str, id: &str) -> usize {
    let at = cooked
        .instances
        .iter()
        .position(|placed| placed.id == instance)
        .unwrap_or_else(|| panic!("no placement {instance}"));
    cooked
        .joint_of(u32::try_from(at).expect("few placements"), id)
        .unwrap_or_else(|| panic!("no joint {instance}/{id}"))
}

/// The open limit of a hinge: the one farther from zero.
fn open_limit(cooked: &CookedBuilding, joint: usize) -> f64 {
    let [low, high] = cooked.joints[joint].kind.limits().expect("a hinge");
    if low.abs() > high.abs() { low } else { high }
}

/// Whether `point` (building frame) is inside, or on, one of joint `joint`'s
/// proxies with the joint at `position`. Each proxy is a box in the joint's
/// own frame, so the point is taken into that frame and tested against the
/// box exactly.
fn blocked_by(cooked: &CookedBuilding, joint: usize, position: f64, point: DVec3) -> bool {
    let local = cooked
        .joint_pose(joint, position)
        .inverse()
        .transform_point(point);
    cooked.joint_colliders(joint).iter().any(|collider| {
        let [min, max] = collider.solid.bounds().expect("a proxy has points");
        (0..3).all(|axis| local[axis] >= min[axis] - 1e-6 && local[axis] <= max[axis] + 1e-6)
    })
}

/// How many of `points` any of `joints` blocks at the positions `at` gives.
fn blocked(
    cooked: &CookedBuilding,
    joints: &[usize],
    at: impl Fn(usize) -> f64,
    points: &[DVec3],
) -> usize {
    points
        .iter()
        .filter(|point| {
            joints
                .iter()
                .any(|&joint| blocked_by(cooked, joint, at(joint), **point))
        })
        .count()
}

/// A point in the keep's own frame, as the yard scene places it.
fn in_scene(point: DVec3) -> DVec3 {
    yard::keep_pose().transform_point(point)
}

/// A point of the yard scene, in the keep's own frame.
fn in_keep(point: DVec3) -> DVec3 {
    yard::keep_pose().inverse().transform_point(point)
}

/// The points of the keep's own walkability test through the gate, at chest
/// and head height, placed in the scene.
fn gate_path() -> Vec<DVec3> {
    (0..=30)
        .flat_map(|step| {
            let z = -2.0 + f64::from(step) * 0.1;
            [DVec3::new(2.65, 1.20, z), DVec3::new(2.65, 0.26 + 2.10, z)]
        })
        .map(in_scene)
        .collect()
}

/// The same test's points out through the back door.
fn postern_path() -> Vec<DVec3> {
    (0..=22)
        .map(|step| in_scene(DVec3::new(5.95, 1.20, 6.0 + f64::from(step) * 0.1)))
        .collect()
}

#[test]
fn the_keep_gate_leaves_block_the_gate_shut_and_clear_it_open() {
    let cooked = keep_yard();
    let leaves = [
        joint(cooked, "gate", "leaf-west"),
        joint(cooked, "gate", "leaf-east"),
    ];
    let postern = [joint(cooked, "postern", "leaf")];
    for (name, joints, path) in [
        ("gate", &leaves[..], gate_path()),
        ("postern", &postern[..], postern_path()),
    ] {
        let shut = blocked(cooked, joints, |_| 0.0, &path);
        assert_ne!(shut, 0, "the shut {name} blocks none of its path");
        let open = blocked(cooked, joints, |j| cooked.joints[j].initial, &path);
        assert_eq!(open, 0, "the {name} standing open blocks {open} points");
    }
    // The leaves start where they were authored open before they had joints,
    // and that is indoors: the gate's behind the front face, the postern's
    // inside the back one.
    for (joint, initial, indoors) in [
        (leaves[0], -1.25, true),
        (leaves[1], 1.15, true),
        (postern[0], -1.35, false),
    ] {
        assert!((cooked.joints[joint].initial - initial).abs() < 1e-12);
        let corner = in_keep(far_corner(cooked, joint, initial));
        assert!(
            if indoors {
                corner.z > FRONT_FACE
            } else {
                corner.z < 7.4
            },
            "{} stands open out to {corner}",
            cooked.joints[joint].id
        );
    }
}

/// The far corner of a leaf's proxy from its hinge, at the leaf's mid
/// height, with joint `joint` at `position`, in the building's frame.
fn far_corner(cooked: &CookedBuilding, joint: usize, position: f64) -> DVec3 {
    let colliders = cooked.joint_colliders(joint);
    let [min, max] = colliders
        .first()
        .unwrap_or_else(|| panic!("{} moves no proxy", cooked.joints[joint].id))
        .solid
        .bounds()
        .expect("a proxy has points");
    let far = if min.x.abs() > max.x.abs() {
        min.x
    } else {
        max.x
    };
    cooked
        .joint_pose(joint, position)
        .transform_point(DVec3::new(
            far,
            f64::midpoint(min.y, max.y),
            f64::midpoint(min.z, max.z),
        ))
}

#[test]
fn the_cottage_doors_block_their_doorways_shut_and_clear_them_open() {
    let cooked = cook(Scene::TimberCottage);
    // Straight through each doorway at chest height, a metre either side of
    // the wall; the cottage's floor is 0.22 m up and its walls 0.26 m thick.
    for (door, x, wall) in [("front-door", 2.30, -0.26), ("back-door", 3.60, 7.26)] {
        let path: Vec<DVec3> = (0..=40)
            .map(|step| DVec3::new(x, 1.22, wall - 1.0 + f64::from(step) * 0.05))
            .collect();
        let leaf = joint(&cooked, "doors", door);
        assert_ne!(
            blocked(&cooked, &[leaf], |_| 0.0, &path),
            0,
            "the shut {door} blocks none of its doorway"
        );
        let open = open_limit(&cooked, leaf);
        assert_eq!(
            blocked(&cooked, &[leaf], |_| open, &path),
            0,
            "the {door} open at {open} still blocks its doorway"
        );
        // It opens into the house: the free edge ends up indoors.
        let corner = far_corner(&cooked, leaf, open);
        let indoors = if wall < 0.0 {
            corner.z > 0.0
        } else {
            corner.z < 7.0
        };
        assert!(indoors, "the {door} opens out to {corner}");
    }
}

#[test]
fn the_cottage_collision_file_keeps_its_doors_and_their_hinges() {
    let recipe = building(Scene::TimberCottage).expect("the scene builds");
    let baked = bake(
        &recipe,
        &[LodPolicy::full(None)],
        &ManifoldMesher::default(),
    )
    .expect("the scene bakes");
    let written = CollisionFile::from_baked(&baked)
        .expect("a level zero")
        .write();
    let file = CollisionFile::read(&written).expect("it reads");
    // A box proxy's bounds, with the point taken back to where the joint
    // stands at zero; the cottage is placed unturned, so the bounds are the box.
    let inside = |colliders: &[InstanceCollider], point: DVec3| {
        colliders.iter().any(|collider| {
            let [min, max] = collider.solid.bounds().expect("a proxy has points");
            (0..3).all(|axis| point[axis] >= min[axis] && point[axis] <= max[axis])
        })
    };
    for (door, x, wall) in [("front-door", 2.30, -0.26), ("back-door", 3.60, 7.26)] {
        let path: Vec<DVec3> = (0..=40)
            .map(|step| DVec3::new(x, 1.22, wall - 1.0 + f64::from(step) * 0.05))
            .collect();
        let joint = file
            .joints
            .iter()
            .find(|joint| joint.instance == "doors" && joint.id == door)
            .unwrap_or_else(|| panic!("the collision file has no {door}"));
        assert!(
            joint
                .colliders
                .iter()
                .any(|c| c.element == format!("leaf_{door}")),
            "the {door}'s leaf is not on its joint"
        );
        let [low, high] = joint.kind.limits().expect("a hinge");
        let open = if low.abs() > high.abs() { low } else { high };
        let blocked = |position: f64| {
            let back = joint.motion_at(position).inverse();
            path.iter()
                .filter(|point| inside(&joint.colliders, back.transform_point(**point)))
                .count()
        };
        assert!(
            blocked(0.0) >= 1,
            "the shut {door} blocks none of its doorway"
        );
        assert_eq!(
            blocked(open),
            0,
            "the {door} open at {open} still blocks its doorway"
        );
        // `colliders_at` is the same placement, taken the other way.
        let at_zero = joint.colliders_at(0.0);
        assert!(path.iter().any(|point| inside(&at_zero, *point)));
        // The static set alone leaves the doorway open, as it always has.
        assert!(
            path.iter().all(|point| !inside(&file.colliders, *point)),
            "a static proxy stands in the {door}'s doorway"
        );
    }
}

#[test]
fn the_gate_and_postern_shut_their_floorplan_portals() {
    let cooked = keep_yard();
    let portal = |id: &str| {
        let found: Vec<u32> = cooked
            .portals
            .iter()
            .enumerate()
            .filter(|(_, portal)| portal.id == id)
            .map(|(index, _)| u32::try_from(index).expect("few portals"))
            .collect();
        assert_eq!(found.len(), 1, "portal {id}: {found:?}");
        found[0]
    };
    let gate = portal("front-gate");
    for leaf in ["leaf-west", "leaf-east"] {
        assert_eq!(cooked.joints[joint(cooked, "gate", leaf)].closes, [gate]);
    }
    assert_eq!(
        cooked.joints[joint(cooked, "postern", "leaf")].closes,
        [portal("postern-door")]
    );
}

/// The positions, in the joint's frame, of every level-zero piece of joint
/// `joint`, with each vertex's wind weight (0 to 63).
fn joint_vertices(
    cooked: &CookedBuilding,
    joint: usize,
    element: Option<&str>,
) -> Vec<(DVec3, u8)> {
    cooked
        .pieces(0)
        .filter(|piece| piece.joint == Some(joint))
        .filter(|piece| match (element, piece.origin) {
            (Some(wanted), ashlar::PieceOrigin::Element { element, .. }) => element == wanted,
            (Some(_), _) => false,
            (None, _) => true,
        })
        .flat_map(|piece| {
            let mesh = &cooked.meshes[piece.mesh as usize];
            mesh.positions
                .iter()
                .zip(&mesh.surface_data)
                .map(|(p, surface)| (DVec3::from(p.map(f64::from)), surface[3] >> 2))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn the_windmill_sails_clear_the_ground_and_the_buck_at_every_angle() {
    let cooked = keep_yard();
    let sails = joint(cooked, "windmill", "sails");
    assert!(matches!(cooked.joints[sails].kind, JointKind::Rotor { .. }));
    let vertices = joint_vertices(cooked, sails, Some("sails"));
    assert!(vertices.len() > 100, "{} sail vertices", vertices.len());
    let buck = cooked
        .colliders()
        .into_iter()
        .find(|collider| collider.instance == "windmill" && collider.element == "buck")
        .expect("the buck's proxy");
    let [min, max] = buck.solid.bounds().expect("a box");
    let (mut lowest, mut nearest) = (f64::INFINITY, f64::INFINITY);
    let mut position = 0.0;
    while position < std::f64::consts::TAU {
        let pose = cooked.joint_pose(sails, position);
        for (local, _) in &vertices {
            let point = pose.transform_point(*local);
            lowest = lowest.min(point.y);
            // Distance from the point to the buck's box.
            let outside = (min - point).max(point - max).max(DVec3::ZERO);
            nearest = nearest.min(outside.length());
        }
        position += 0.05;
    }
    println!("sails: lowest {lowest:.3} m, nearest the buck {nearest:.3} m");
    assert!(lowest > 0.3, "a sail comes down to {lowest:.3} m");
    assert!(
        nearest >= 0.1,
        "a sail comes within {nearest:.3} m of the buck"
    );
}

#[test]
fn the_banners_never_reach_the_wall() {
    let cooked = keep_yard();
    // The strongest gale the shader draws turns a weight-one vertex 0.525 rad.
    let gale = 0.35 * 1.5;
    let mut checked = 0;
    for instance in ["banner_west", "banner_east"] {
        let banner = joint(cooked, instance, "banner");
        assert!(matches!(
            cooked.joints[banner].kind,
            JointKind::Swing { flex: true, .. }
        ));
        let rest = cooked.joint_pose(banner, 0.0);
        let vertices = joint_vertices(cooked, banner, None);
        let mut hem = 0;
        for (local, weight) in vertices {
            hem = hem.max(weight);
            let angle = gale * f64::from(weight) / 63.0;
            let hung = in_keep(rest.transform_point(local)).z;
            for sign in [-1.0, 1.0] {
                let turned = DQuat::from_rotation_x(sign * angle) * local;
                let point = in_keep(rest.transform_point(turned));
                assert!(
                    point.z <= FRONT_FACE - 0.05,
                    "{instance} reaches {:.3} m from the wall",
                    FRONT_FACE - point.z
                );
                // The swing turns about the rod, which stands out of the
                // wall, so no gust brings any point of the cloth nearer it.
                assert!(
                    (point.z - hung).abs() < 1e-3,
                    "{instance} swings {:.3} m toward or away from the wall",
                    point.z - hung
                );
                checked += 1;
            }
        }
        // The hem carries 0.15 / 0.35 of a full swing.
        assert_eq!(hem, 27, "{instance}'s hem weight");
    }
    assert!(checked > 0);
}

/// Whether the triangles of `meshes` together close: every edge, once its
/// end points are quantised to 10 µm, is used once each way.
fn closed<'a>(meshes: impl IntoIterator<Item = &'a TriangleMesh>) -> bool {
    let key = |p: DVec3| {
        #[expect(clippy::cast_possible_truncation, reason = "quantised micrometres")]
        let q = |v: f64| (v * 1e5).round() as i64;
        [q(p.x), q(p.y), q(p.z)]
    };
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for mesh in meshes {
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
    }
    edges.values().all(|count| *count == 0)
}

#[test]
fn the_yard_breakables_break_into_closed_shards_that_fill_them() {
    let recipe = building(Scene::KeepYard).expect("the yard builds");
    let fractures =
        ashlar_manifold::fracture(&recipe, &ManifoldMesher::default()).expect("the yard breaks");
    for (part, element, least, most, volume, tolerance) in [
        (
            "yard:crate",
            "body",
            6,
            8,
            0.9_f64.powi(3) - 0.82_f64.powi(3),
            0.01,
        ),
        ("yard:wall-breach", "wall", 12, 12, 3.0 * 1.2 * 0.5, 0.005),
    ] {
        let fracture = fractures
            .get(part)
            .and_then(|elements| elements.iter().find(|f| f.element == element))
            .unwrap_or_else(|| panic!("no shards for {part}/{element}"));
        let count = fracture.shards.len();
        assert!(
            (least..=most).contains(&count),
            "{part}/{element}: {count} shards"
        );
        let sum: f64 = fracture.shards.iter().map(|shard| shard.volume).sum();
        println!("{part}/{element}: {count} shards, {sum:.6} m^3 of {volume:.6}");
        assert!(
            (sum - volume).abs() <= volume * tolerance,
            "{part}/{element}: {sum:.6} m^3, not {volume:.6}"
        );
        for (index, shard) in fracture.shards.iter().enumerate() {
            assert!(
                closed(shard.meshes.iter().map(|batch| &batch.mesh)),
                "{part}/{element} shard {index} is open"
            );
        }
    }
}

#[test]
fn every_joint_of_the_keep_yard_cooks() {
    let cooked = keep_yard();
    let mut joints: Vec<String> = cooked
        .joints
        .iter()
        .map(|joint| {
            format!(
                "{}/{}",
                cooked.instances[joint.instance as usize].id, joint.id
            )
        })
        .collect();
    joints.sort();
    let mut expected = [
        "gate/leaf-west",
        "gate/leaf-east",
        "postern/leaf",
        "banner_west/banner",
        "banner_east/banner",
        "windmill/sails",
        "yard_gate/slide",
        "banner_post/banner",
        "lantern_post/lantern",
        // The populate pass dressed the keep: its three chests open on a lid hinge.
        "armoury_chest_a/lid",
        "armoury_chest_b/lid",
        "chamber_chest/lid",
    ];
    expected.sort_unstable();
    assert_eq!(joints, expected);
    let placements = |part: &str| {
        cooked
            .instances
            .iter()
            .filter(|instance| instance.part == part)
            .count()
    };
    assert_eq!(placements("yard:crate"), 3);
    assert_eq!(placements("yard:wall-breach"), 1);
    let crate_shards = cooked
        .fracture_of("yard:crate", "body")
        .expect("the crate breaks")
        .shards
        .len();
    assert!(crate_shards >= 6, "{crate_shards} crate shards");
    assert_eq!(
        cooked
            .fracture_of("yard:wall-breach", "wall")
            .expect("the breach breaks")
            .shards
            .len(),
        12
    );
    assert_eq!(cooked.fractures.len(), 2);
    // The slider starts shut and runs 2.3 m.
    let slide = joint(cooked, "yard_gate", "slide");
    assert_eq!(cooked.joints[slide].kind.limits(), Some([0.0, 2.3]));
    assert_eq!(cooked.joints[slide].initial, 0.0);
}

#[test]
fn the_keep_yard_stays_within_a_triangle_budget() {
    let recipe = building(Scene::KeepYard).expect("the yard builds");
    let meshed = mesh_building(&recipe, &ManifoldMesher::default()).expect("the yard meshes");
    let drawn: usize = meshed
        .pieces()
        .map(|piece| piece.mesh.triangle_count())
        .sum();
    println!("keep yard: {drawn} triangles drawn at level zero");
    // The populate pass dressed the keep: it draws about 96 300 and its budget is 100 000.
    // The yard adds about 15 100 drawn with its own things, and its shards are drawn only
    // once broken. Measured 111 372.
    assert!(drawn < 116_000, "{drawn} triangles");
}
