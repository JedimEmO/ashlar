//! Deterministic procedural generators for organic environment props: rocks,
//! cliffs, boulders, talus, broadleaf trees, conifers, shrubs, deadwood,
//! grass tufts ([`grass`]), and ivy grown over a building ([`ivy`]).
//!
//! Each generator is pure, seed-deterministic, and free of Bevy and solid
//! kernels, returning a validated [`ashlar::prop::Prop`] equipped with:
//! - Multi-level LOD ladders (`LOD0`, `LOD1`, `LOD2`)
//! - Metre-scale UVs matching [`ashlar::MaterialDefinition::tile_metres`]
//! - Pre-baked per-vertex `"ashlar:ao_sky"`, `"ashlar:curvature"`, and
//!   `"ashlar:wind_weight"` streams ready for Ashlar v2's 32-byte GPU layout
//! - Physics colliders (`ConvexHull`, `TriMesh`, `Capsule`, `Cylinder`)
//!
//! ```
//! use ashlar_organic::{RockKind, RockSpec, TreeKind, TreeSpec, generate_rock, generate_tree};
//!
//! let boulder = generate_rock(&RockSpec::boulder("env:granite-boulder", 42))?;
//! boulder.check()?;
//! assert_eq!(boulder.levels.len(), 3);
//!
//! let oak = generate_tree(&TreeSpec::broadleaf("env:oak", 7))?;
//! oak.check()?;
//! assert_eq!(oak.levels.len(), 3);
//! # Ok::<(), ashlar::ValidationError>(())
//! ```

pub mod deadwood;
pub mod grass;
pub mod ivy;
pub mod noise;
pub mod rock;
pub mod tree;

pub use deadwood::{DeadwoodKind, DeadwoodSpec, generate_deadwood};
pub use grass::{GrassSpec, generate_grass};
pub use ivy::{IvyHost, IvySpec, KeepOut, grow_ivy};
pub use rock::{RockKind, RockSpec, generate_rock};
pub use tree::{TreeKind, TreeSpec, generate_tree};

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::{CookedBuilding, VertexData};

    #[test]
    fn rocks_validate_and_reduce_triangles_across_lod_levels() {
        for spec in [
            RockSpec::boulder("test:boulder", 11),
            RockSpec::cliff("test:cliff", 22),
            RockSpec::talus("test:talus", 33),
            RockSpec::columnar_basalt("test:basalt", 44),
            RockSpec::sandstone_hoodoo("test:hoodoo", 55),
            RockSpec::mossy_erratic("test:erratic", 66),
            RockSpec::river_boulder("test:river-boulder", 77),
        ] {
            let prop = generate_rock(&spec).expect("valid rock prop");
            prop.check().expect("prop check");
            let tris = prop.triangles();
            assert_eq!(tris.len(), 3);
            assert!(
                tris[0] > tris[1] && tris[1] > tris[2],
                "expected decreasing LOD triangles for {}: {tris:?}",
                spec.id
            );
            let piece = &prop.levels[0].pieces[0];
            assert!(piece.mesh.attributes.contains_key("ashlar:ao_sky"));
            assert!(piece.mesh.attributes.contains_key("ashlar:curvature"));

            let (min_y, max_y) = piece
                .mesh
                .positions
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p.y), hi.max(p.y))
                });
            let h = spec.dimensions[1];
            assert!(
                min_y < -0.22 * h && max_y > 0.35 * h,
                "expected rock {} to span deep below Y=0 and well above Y=0, got [{min_y:.3}, {max_y:.3}] for h={h:.3}",
                spec.id
            );

            let bytes = prop
                .write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
                .expect("write cooked rock");
            let cooked = CookedBuilding::read(&bytes).expect("read cooked rock");
            assert_eq!(cooked.levels.len(), 3);
            assert_eq!(cooked.root_colliders.len(), 1);
        }
    }

    #[test]
    fn trees_and_deadwood_carry_streams_and_round_trip_cooked() {
        for spec in [
            TreeSpec::broadleaf("test:oak", 101),
            TreeSpec::oak_autumn("test:oak-autumn", 102),
            TreeSpec::pine("test:pine", 202),
            TreeSpec::snowy_pine("test:snowy-pine", 203),
            TreeSpec::shrub("test:shrub", 303),
            TreeSpec::birch("test:birch", 404),
            TreeSpec::birch_autumn("test:birch-autumn", 405),
            TreeSpec::cypress("test:cypress", 505),
            TreeSpec::olive("test:olive", 606),
            TreeSpec::fern("test:fern", 707),
            TreeSpec::reeds("test:reeds", 708),
        ] {
            let prop = generate_tree(&spec).expect("valid tree prop");
            prop.check().expect("prop check");
            let tris = prop.triangles();
            assert_eq!(tris.len(), 3);
            assert!(
                tris[0] > tris[1] && tris[1] > tris[2],
                "expected decreasing LOD triangles for {}: {tris:?}",
                spec.id
            );
            let foliage = &prop.levels[0].pieces[1];
            let Some(VertexData::F32(wind)) = foliage.mesh.attributes.get("ashlar:wind_weight")
            else {
                panic!("missing foliage wind_weight stream");
            };
            assert!(wind.iter().any(|&w| w > 0.6));

            let bytes = prop
                .write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
                .expect("write cooked tree");
            let cooked = CookedBuilding::read(&bytes).expect("read cooked tree");
            assert_eq!(cooked.levels.len(), 3);
            assert_eq!(cooked.root_colliders.len(), 1);
        }

        for dw_spec in [
            DeadwoodSpec::fallen_log("test:log", 808),
            DeadwoodSpec::stump("test:stump", 909),
        ] {
            let prop = generate_deadwood(&dw_spec).expect("valid deadwood prop");
            prop.check().expect("deadwood check");
            let tris = prop.triangles();
            assert_eq!(tris.len(), 3);
            assert!(
                tris[0] > tris[1] && tris[1] > tris[2],
                "expected decreasing LOD triangles for {}: {tris:?}",
                dw_spec.id
            );
            assert_eq!(prop.levels[0].pieces.len(), 2);
            let bytes = prop
                .write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
                .expect("write cooked deadwood");
            let cooked = CookedBuilding::read(&bytes).expect("read cooked deadwood");
            assert_eq!(cooked.levels.len(), 3);
            assert_eq!(cooked.root_colliders.len(), 1);
        }
    }

    #[test]
    fn generating_the_same_spec_twice_cooks_identical_bytes() {
        let cook = |prop: &ashlar::prop::Prop| {
            prop.write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
                .expect("cook prop")
        };
        let twice = |make: &dyn Fn() -> ashlar::prop::Prop| {
            let (first, second) = (make(), make());
            assert_eq!(format!("{first:?}"), format!("{second:?}"), "{}", first.id);
            assert_eq!(cook(&first), cook(&second), "{}", first.id);
        };
        for spec in [
            TreeSpec::broadleaf("test:oak", 101),
            TreeSpec::pine("test:pine", 202),
            TreeSpec::reeds("test:reeds", 708),
        ] {
            twice(&|| generate_tree(&spec).expect("tree"));
        }
        for spec in [
            RockSpec::boulder("test:boulder", 11),
            RockSpec::cliff("test:cliff", 22),
            RockSpec::talus("test:talus", 33),
            RockSpec::river_boulder("test:river-boulder", 77),
        ] {
            twice(&|| generate_rock(&spec).expect("rock"));
        }
        for spec in [
            DeadwoodSpec::fallen_log("test:log", 808),
            DeadwoodSpec::stump("test:stump", 909),
        ] {
            twice(&|| generate_deadwood(&spec).expect("deadwood"));
        }
    }
}
