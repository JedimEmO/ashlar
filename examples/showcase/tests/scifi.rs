//! The sci-fi kit: every piece is a watertight solid, every scene builds, meshes
//! and binds every slot it draws, and the scenes stay inside a triangle budget.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use ashlar::GeometryMesher;
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::{Scene, building, library, scifi};

#[test]
fn every_piece_of_the_kit_is_a_closed_solid() {
    let mesher = ManifoldMesher::default();
    for part in scifi::parts().unwrap() {
        for element in &part.elements {
            let mut mesh = mesher
                .mesh(&element.geometry)
                .unwrap_or_else(|error| panic!("{}/{}: {error}", part.id, element.id));
            mesh.unweld();
            assert!(
                mesh.triangle_count() > 0,
                "{}/{} is empty",
                part.id,
                element.id
            );
            assert!(
                common::closed(&mesh, 1e6),
                "{}/{} is not closed",
                part.id,
                element.id
            );
            assert_eq!(
                common::degenerate_triangles(&mesh, 1e6),
                0,
                "{}/{} has triangles with two corners on one point",
                part.id,
                element.id
            );
        }
    }
}

#[test]
fn every_scene_builds_meshes_and_binds_its_slots() {
    let definitions = library::materials();
    for scene in [Scene::ScifiKit, Scene::ScifiOutpost, Scene::ScifiColony] {
        let building = building(scene).unwrap_or_else(|error| panic!("{scene:?}: {error}"));
        definitions
            .check_for(&building)
            .unwrap_or_else(|error| panic!("{scene:?}: {error}"));
        let meshed = mesh_building(&building, &ManifoldMesher::default())
            .unwrap_or_else(|error| panic!("{scene:?}: {error}"));
        let unique: usize = meshed
            .parts
            .values()
            .flatten()
            .map(|element| element.mesh.triangle_count())
            .sum();
        let instances = building.recipe().instances.len();
        println!("{scene:?}: {unique} unique triangles, {instances} instances");
        assert!(unique < 400_000, "{scene:?}: {unique}");
    }
}
