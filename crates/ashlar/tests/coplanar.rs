//! The z-fighting lint: same-facing coplanar faces of different elements.
//!
//! Meshes are written by hand, as a mesher would hand them back, so each case
//! states exactly which faces share a plane.
use std::collections::BTreeMap;

use ashlar::{
    Building, Element, ElementMesh, FaceSource, Geometry, Instance, MeshedBuilding, Part, Pose,
    Side, TriangleMesh,
};
use glam::DVec3;

/// An axis-aligned box from `low` to `high`, outward-wound, two triangles a
/// face.
fn cuboid(low: [f64; 3], high: [f64; 3]) -> TriangleMesh {
    cuboid_split(low, high, 1)
}

/// The same box with each face cut into `split` by `split` squares, as a
/// finely tessellated surface would be.
#[allow(
    clippy::cast_precision_loss,
    reason = "a split count is a small whole number"
)]
fn cuboid_split(low: [f64; 3], high: [f64; 3], split: usize) -> TriangleMesh {
    let (low, high) = (DVec3::from(low), DVec3::from(high));
    let mut mesh = TriangleMesh::default();
    // Each face as its normal and the two in-plane axes, ordered so that
    // `u x v` is the outward normal.
    let faces = [
        (DVec3::X, DVec3::Y, DVec3::Z),
        (DVec3::NEG_X, DVec3::Z, DVec3::Y),
        (DVec3::Y, DVec3::Z, DVec3::X),
        (DVec3::NEG_Y, DVec3::X, DVec3::Z),
        (DVec3::Z, DVec3::X, DVec3::Y),
        (DVec3::NEG_Z, DVec3::Y, DVec3::X),
    ];
    let size = high - low;
    for (normal, u, v) in faces {
        // The face's own corner: on the high side for a positive normal.
        let base = low + size * normal.max(DVec3::ZERO);
        let (du, dv) = (u * size / split as f64, v * size / split as f64);
        for i in 0..split {
            for j in 0..split {
                let p = base + du * i as f64 + dv * j as f64;
                let corners = [p, p + du, p + du + dv, p + dv];
                for [a, b, c] in [[0, 1, 2], [0, 2, 3]] {
                    mesh.push_triangle(
                        [corners[a], corners[b], corners[c]],
                        [normal; 3],
                        [[0.0; 2]; 3],
                        FaceSource::BODY,
                    );
                }
            }
        }
    }
    mesh
}

fn element(id: &str, slot: &str, mesh: TriangleMesh) -> ElementMesh {
    ElementMesh {
        id: id.into(),
        material_slot: slot.into(),
        is_cut: false,
        side: Side::Exterior,
        zone: ashlar::ZoneId::Exterior,
        mesh,
    }
}

/// One part of the given elements, each placed by `instances` as
/// `(id, pose, slot overrides)`, with every slot bound to a material of its
/// own name.
fn meshed(
    elements: Vec<ElementMesh>,
    instances: &[(&str, Pose, &[(&str, &str)])],
) -> MeshedBuilding {
    let mut part = Part::builder("part");
    for mesh in &elements {
        part = part.element(Element::new(
            mesh.id.clone(),
            Geometry::cuboid([1.0; 3]),
            mesh.material_slot.clone(),
        ));
    }
    let mut building = Building::builder("building").part(part.build().expect("valid part"));
    for mesh in &elements {
        building = building.material(mesh.material_slot.clone(), mesh.material_slot.clone());
    }
    for (id, pose, overrides) in instances {
        let mut instance = Instance::new(*id, "part").placed(*pose);
        for (slot, material) in *overrides {
            instance = instance.material(*slot, *material);
        }
        building = building.instance(instance);
    }
    MeshedBuilding {
        building: building.build().expect("valid building"),
        parts: BTreeMap::from([("part".to_owned(), elements)]),
        part_colliders: BTreeMap::new(),
        part_portals: BTreeMap::new(),
        groups: Vec::new(),
    }
}

#[test]
fn boxes_stacked_face_to_face_do_not_fight() {
    // The lower box's top faces up and the upper box's bottom faces down on
    // the same plane: two solids touching, which is how a kit stacks.
    let meshed = meshed(
        vec![
            element("lower", "stone", cuboid([0.0; 3], [1.0; 3])),
            element("upper", "brick", cuboid([0.0, 1.0, 0.0], [1.0, 2.0, 1.0])),
        ],
        &[("one", Pose::default(), &[])],
    );
    assert_eq!(meshed.coplanar_overlaps(), Vec::new());
}

#[test]
fn a_slab_resting_on_a_box_does_not_fight_and_one_flush_with_its_top_does() {
    let resting = meshed(
        vec![
            element("box", "stone", cuboid([0.0; 3], [1.0; 3])),
            element(
                "slab",
                "trim",
                cuboid([0.25, 1.0, 0.25], [0.75, 1.02, 0.75]),
            ),
        ],
        &[("one", Pose::default(), &[])],
    );
    assert_eq!(resting.coplanar_overlaps(), Vec::new());

    // Sunk two centimetres into the box, the slab's top is the box's top.
    let flush = meshed(
        vec![
            element("box", "stone", cuboid([0.0; 3], [1.0; 3])),
            element(
                "slab",
                "trim",
                cuboid([0.25, 0.98, 0.25], [0.75, 1.0, 0.75]),
            ),
        ],
        &[("one", Pose::default(), &[])],
    );
    let found = flush.coplanar_overlaps();
    assert_eq!(found.len(), 1, "{found:#?}");
    let clash = &found[0];
    assert_eq!(clash.first, "instances[one].elements[box]");
    assert_eq!(clash.second, "instances[one].elements[slab]");
    assert_eq!(clash.first_binding.material, "stone");
    assert_eq!(clash.second_binding.material, "trim");
    assert!(!clash.same_binding());
    assert!((clash.area - 0.25).abs() < 1e-9, "{}", clash.area);
    assert!(clash.normal.abs_diff_eq(DVec3::Y, 1e-9));
    assert!((clash.point.y - 1.0).abs() < 1e-9);
    assert!(clash.point.x > 0.25 && clash.point.x < 0.75);
    assert!(!clash.covered, "the box's top is open to the sky");
}

#[test]
fn an_overlap_pressed_against_a_face_turned_the_other_way_is_marked_covered() {
    // Two blocks overlapping on a pad: their undersides share the pad's top
    // plane, facing down onto it, and nothing can see them there.
    let meshed = meshed(
        vec![
            element("pad", "stone", cuboid([0.0, -0.2, 0.0], [4.0, 0.0, 4.0])),
            element("left", "brick", cuboid([0.0; 3], [2.0, 0.1, 2.0])),
            element("right", "trim", cuboid([1.0, 0.0, 0.0], [3.0, 0.2, 2.0])),
        ],
        &[("one", Pose::default(), &[])],
    );
    let found = meshed.coplanar_overlaps();
    // The pad's top against the blocks' bottoms is antiparallel and absent;
    // the pad's own sides against the blocks' sides share no area.
    assert_eq!(found.len(), 1, "{found:#?}");
    let clash = &found[0];
    assert_eq!(clash.first, "instances[one].elements[left]");
    assert_eq!(clash.second, "instances[one].elements[right]");
    assert!(clash.normal.abs_diff_eq(DVec3::NEG_Y, 1e-9));
    assert!(clash.covered);
}

#[test]
fn a_centimetre_proud_is_clear() {
    let proud = meshed(
        vec![
            element("box", "stone", cuboid([0.0; 3], [1.0; 3])),
            element(
                "slab",
                "trim",
                cuboid([0.25, 0.99, 0.25], [0.75, 1.01, 0.75]),
            ),
        ],
        &[("one", Pose::default(), &[])],
    );
    assert_eq!(proud.coplanar_overlaps(), Vec::new());
}

#[test]
fn two_overlapping_walls_fight_across_instances() {
    // One wall part placed twice, the second two metres along and wearing
    // another material: their front, back, top and bottom faces share planes.
    let walls = meshed(
        vec![element("panel", "skin", cuboid([0.0; 3], [4.0, 3.0, 0.2]))],
        &[
            ("a", Pose::default(), &[]),
            ("b", Pose::at([2.0, 0.0, 0.0]), &[("skin", "paint")]),
        ],
    );
    let found = walls.coplanar_overlaps();
    assert_eq!(found.len(), 1, "{found:#?}");
    let clash = &found[0];
    assert_eq!(clash.first, "instances[a].elements[panel]");
    assert_eq!(clash.second, "instances[b].elements[panel]");
    // Two metres by three front and back, two by a fifth top and bottom.
    assert!(
        (clash.area - (2.0 * 6.0 + 2.0 * 0.4)).abs() < 1e-9,
        "{}",
        clash.area
    );
    assert!(!clash.same_binding());
    // The largest single overlap is on the front or the back.
    assert!(clash.normal.z.abs() > 0.999);

    // Without the override, the same overlap in one material is still found
    // and marked.
    let same = meshed(
        vec![element("panel", "skin", cuboid([0.0; 3], [4.0, 3.0, 0.2]))],
        &[
            ("a", Pose::default(), &[]),
            ("b", Pose::at([2.0, 0.0, 0.0]), &[]),
        ],
    );
    let found = same.coplanar_overlaps();
    assert_eq!(found.len(), 1);
    assert!(found[0].same_binding());
}

#[test]
fn a_wall_moved_a_centimetre_out_is_clear_of_its_neighbour() {
    // Offset in both directions the wall shares planes in, so no face is left
    // on its neighbour's plane.
    let walls = meshed(
        vec![element("panel", "skin", cuboid([0.0; 3], [4.0, 3.0, 0.2]))],
        &[
            ("a", Pose::default(), &[]),
            ("b", Pose::at([2.0, 0.01, 0.01]), &[("skin", "paint")]),
        ],
    );
    assert_eq!(walls.coplanar_overlaps(), Vec::new());
}

#[test]
fn findings_are_largest_first() {
    // Three walls in a row, each overlapping the next by a different length.
    let walls = meshed(
        vec![element("panel", "skin", cuboid([0.0; 3], [4.0, 3.0, 0.2]))],
        &[
            ("a", Pose::default(), &[]),
            ("b", Pose::at([3.0, 0.0, 0.0]), &[("skin", "paint")]),
            ("c", Pose::at([5.0, 0.0, 0.0]), &[]),
        ],
    );
    let found = walls.coplanar_overlaps();
    let pairs: Vec<(&str, &str)> = found
        .iter()
        .map(|clash| (clash.first.as_str(), clash.second.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            (
                "instances[b].elements[panel]",
                "instances[c].elements[panel]"
            ),
            (
                "instances[a].elements[panel]",
                "instances[b].elements[panel]"
            ),
        ]
    );
    assert!(found[0].area > found[1].area);
}

/// Not in CI: a debug build is an order of magnitude slower than the release
/// build this claim is about. `cargo test --release -p ashlar --test coplanar
/// -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, meaningful in a release build"]
fn a_million_triangles_are_checked_in_seconds() {
    // A 40 by 40 grid of wall panels, each face cut into 9 by 9, touching
    // their neighbours face to face and overlapping every tenth.
    let panel = cuboid_split([0.0; 3], [4.0, 3.0, 0.2], 9);
    let mut instances = Vec::new();
    for i in 0..40 {
        for j in 0..40 {
            let x = f64::from(i) * 4.0 - if (i + j) % 10 == 0 { 1.0 } else { 0.0 };
            instances.push((format!("p{i}-{j}"), Pose::at([x, f64::from(j) * 3.0, 0.0])));
        }
    }
    let ids: Vec<(&str, Pose, &[(&str, &str)])> = instances
        .iter()
        .map(|(id, pose)| (id.as_str(), *pose, &[][..]))
        .collect();
    let walls = meshed(vec![element("panel", "skin", panel)], &ids);
    let triangles: usize = walls
        .pieces()
        .map(|piece| piece.mesh.triangle_count())
        .sum();
    let start = std::time::Instant::now();
    let found = walls.coplanar_overlaps();
    let elapsed = start.elapsed();
    println!(
        "{triangles} triangles, {} findings, {elapsed:.2?}",
        found.len()
    );
    assert!(triangles >= 1_000_000);
    assert_ne!(found, [] as [ashlar::CoplanarOverlap; 0]);
    assert!(elapsed.as_secs_f64() < 10.0);
}
