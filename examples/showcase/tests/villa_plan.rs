//! The villa's floorplan output against itself.
//!
//! `villa.rs` checks the villa's dressing against the plan and leaves the
//! plan's own pieces out. This test is the other half: only the pairs where
//! both sides are the plan's walls, floors, ceilings and slab apron, with
//! covered and same-binding pairs counted too, because nothing else holds
//! `Floorplan` to fighting nothing for depth.
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::{Scene, building};

#[test]
fn the_villa_plan_fights_nothing_for_depth() {
    let villa = building(Scene::Villa).expect("the villa builds");
    let meshed = mesh_building(&villa, &ManifoldMesher::default()).expect("the villa meshes");
    let generated = |label: &str| {
        ["wall_", "floor_", "ceil_", "slab_apron_"]
            .iter()
            .any(|prefix| label.starts_with(&format!("instances[{prefix}")))
    };
    let fights: Vec<_> = meshed
        .coplanar_overlaps()
        .into_iter()
        .filter(|overlap| generated(&overlap.first) && generated(&overlap.second))
        .collect();
    for overlap in &fights {
        println!(
            "{} ({}) / {} ({}): {:.4} m^2 at {:?} facing {:?}, covered {}",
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
    assert!(
        fights.is_empty(),
        "{} coplanar pairs inside the plan",
        fights.len()
    );
}
