//! The timber cottage's and the keep's windows: clear glass near, which shows
//! the rooms behind it, and an interior-mapped pane far, where those rooms are
//! dropped. Every pane sits in a window portal, so the culler walks through it
//! to the room it shows.
#![allow(
    clippy::unwrap_used,
    reason = "the showcase's own scenes, where a failure is the test failing"
)]
use ashlar::{Building, LodPolicy, MaterialDefinition, MaterialLibrary};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::{Scene, building, library};
use glam::DVec3;

/// The slots a pane wears: the clear one near, the far one from level 1.
const PANE_SLOTS: [&str; 2] = ["glass", "glass_far"];

/// The definition each pane of `building` binds, by `instance/element`.
fn panes<'a>(
    building: &Building,
    library: &'a MaterialLibrary,
) -> Vec<(String, &'a MaterialDefinition)> {
    let recipe = building.recipe();
    let mut found = Vec::new();
    for instance in &recipe.instances {
        let part = building
            .part(&instance.part)
            .expect("every instance names a part");
        for element in &part.elements {
            if !PANE_SLOTS.contains(&element.material_slot.as_str()) {
                continue;
            }
            let binding = instance
                .materials
                .get(&element.material_slot)
                .or_else(|| recipe.materials.get(&element.material_slot))
                .unwrap_or_else(|| panic!("{} is bound", element.material_slot));
            let definition = library
                .materials
                .get(&binding.material)
                .unwrap_or_else(|| panic!("{} is in the library", binding.material));
            found.push((format!("{}/{}", instance.id, element.id), definition));
        }
    }
    found
}

#[test]
fn the_cottage_and_keep_panes_are_clear_near_and_mapped_far() {
    let library = library::materials();
    let ladder = LodPolicy::ladder();
    for scene in [Scene::TimberCottage, Scene::StoneKeep] {
        let whole = building(scene).unwrap();
        let near = whole.simplified(&ladder[0]).unwrap().unwrap();
        let near_panes = panes(&near, &library);
        assert!(
            near_panes.len() >= 4,
            "{scene:?}: {} panes",
            near_panes.len()
        );
        for (pane, definition) in &near_panes {
            assert!(
                definition.glazing.is_some(),
                "{scene:?}: {pane} is not clear glass at level 0"
            );
            assert!(
                definition.interior_mapping.is_none(),
                "{scene:?}: {pane} paints a virtual room at level 0"
            );
        }

        let far = whole.simplified(&ladder[1]).unwrap().unwrap();
        let far_panes = panes(&far, &library);
        assert_eq!(
            far_panes.len(),
            near_panes.len(),
            "{scene:?}: every pane has one far twin at level 1"
        );
        for (pane, definition) in &far_panes {
            assert!(
                definition.interior_mapping.is_some(),
                "{scene:?}: {pane} at level 1 is not interior mapped"
            );
            assert!(
                definition.glazing.is_none(),
                "{scene:?}: {pane} at level 1 still looks into the dropped rooms"
            );
        }
    }
}

#[test]
fn every_cottage_and_keep_pane_is_in_a_portal() {
    for scene in [Scene::TimberCottage, Scene::StoneKeep] {
        let meshed = mesh_building(&building(scene).unwrap(), &ManifoldMesher::default()).unwrap();
        let portals: Vec<DVec3> = meshed
            .portals()
            .iter()
            .map(|portal| portal.corners.iter().sum::<DVec3>() * 0.25)
            .collect();
        let mut checked = 0;
        for instance in &meshed.building.recipe().instances {
            let Some(elements) = meshed.parts.get(&instance.part) else {
                continue;
            };
            for element in elements {
                if element.material_slot != "glass" {
                    continue;
                }
                assert!(
                    instance.attach.is_none(),
                    "{scene:?}: {} is attached, not placed",
                    instance.id
                );
                let positions = &element.mesh.positions;
                let low = positions.iter().copied().fold(DVec3::INFINITY, DVec3::min);
                let high = positions
                    .iter()
                    .copied()
                    .fold(DVec3::NEG_INFINITY, DVec3::max);
                let centre = instance.pose.transform_point((low + high) * 0.5);
                let nearest = portals
                    .iter()
                    .map(|portal| portal.distance(centre))
                    .fold(f64::INFINITY, f64::min);
                assert!(
                    nearest <= 0.3,
                    "{scene:?}: the pane {}/{} at {centre} is {nearest:.2} m from the nearest \
                     portal, so the culler never looks through it",
                    instance.id,
                    element.id
                );
                checked += 1;
            }
        }
        assert!(checked >= 4, "{scene:?}: only {checked} panes checked");
    }
}
