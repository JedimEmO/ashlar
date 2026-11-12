//! Multi-chunk stitched world showcase (`river-kingdom`) authored with [`ashlar_world`].
//!
//! Demonstrates a `2 × 2` (`104 m × 104 m`) continuous river valley stitched across
//! four `52 m × 52 m` terrain chunks (`[0, 0]`, `[1, 0]`, `[0, 1]`, `[1, 1]`):
//! - Zero-seam cross-chunk height, normal, UV, AO, and 4-layer height-modulated splat
//!   stitching across all four interior chunk boundaries, with automatic suppression of
//!   interior cliff skirts.
//! - A `104 m` meandering S-curve [`RiverSpline`] traversing three chunks with clipped
//!   physical `WaterProfile` ribbons and littoral reed beds.
//! - Twin medieval [`crate::hamlet::stone_arch_bridge`] crossings, a half-timbered
//!   [`crate::cottage`] hamlet on the west meadow, a sun-lit [`crate::villa`] homestead
//!   on the south-east terrace, and a fortified [`crate::keep`] commanding the north-east
//!   escarpment bluff, linked by cross-chunk [`PathSpline`] cobblestone lanes.

use std::collections::BTreeMap;

use ashlar::prop::Prop;
use ashlar::{Building, Pose};
use ashlar_organic::{DeadwoodSpec, RockSpec, TreeSpec};
use ashlar_terrain::{BuildingPad, PathSpline, RiverSpline};
use ashlar_world::{
    BiomeScatterRule, GeneratedWorld, StructurePad, WorldBiome, WorldError, WorldHeroProp,
    WorldPropArchetype, WorldSpec, WorldStructure, WorldTerrainConfig, generate_world,
};

/// Build the declarative [`WorldSpec`] for the `2 × 2` (`104 m × 104 m`) `river-kingdom`.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "declares the full 2x2 river-kingdom topology, splines, structures, archetypes and biome scatter rules"
)]
pub fn river_kingdom_spec() -> WorldSpec {
    // Continuous S-curve river flowing north -> south across [0, 1] -> [0, 0] -> south exit.
    let river = RiverSpline::new(
        vec![
            [14.0, 78.0],
            [21.5, 50.0],
            [20.0, 26.0],
            [8.0, 4.0],
            [-4.0, -26.0],
        ],
        7.6,
        1.50,
        4.4,
        [2.05, 1.25],
        "showcase:riverbed",
        "showcase:river-water",
    );

    // Cobblestone road network crossing chunk boundaries seamlessly, with collinear
    // straight lead-ins and buried threshold tucks at all four bridge approaches:
    let west_hamlet_lane = PathSpline::new(
        vec![
            [-22.5, 15.8],
            [-14.8, 10.4],
            [-7.6, 9.8],
            [-2.18, 8.67],
            [0.55, 7.42],
            [1.82, 6.83],
        ],
        3.75,
        2.5,
        "library:soi-cobblestone",
    );
    let kings_highway = PathSpline::new(
        vec![
            [14.18, 1.17],
            [15.45, 0.58],
            [18.45, -0.79],
            [26.0, -0.4],
            [34.5, 7.5],
            [34.5, 26.0],
            [36.2, 41.0],
            [35.8, 48.6],
            [33.02, 51.33],
            [29.65, 50.94],
            [28.26, 50.78],
        ],
        3.75,
        2.6,
        "library:soi-cobblestone",
    );
    let keep_causeway = PathSpline::new(
        vec![[35.4, 47.6], [40.5, 49.2], [46.5, 50.5]],
        3.4,
        2.6,
        "library:soi-cobblestone",
    );
    let villa_spur = PathSpline::new(
        vec![[27.5, -0.1], [34.5, -1.6], [39.0, -2.8]],
        3.1,
        2.4,
        "library:soi-cobblestone",
    );
    let north_glade_trail = PathSpline::new(
        vec![
            [14.74, 49.22],
            [13.35, 49.06],
            [10.18, 48.69],
            [3.5, 50.8],
            [-8.0, 56.5],
        ],
        3.65,
        2.4,
        "library:soi-cobblestone",
    );

    let lower_bridge_elev = 2.12;
    let upper_bridge_elev = 2.55;

    // Lower bridge at (8.0, 4.0) rotated yaw = +0.43 rad (axis (+0.909, -0.417) across river)
    let lower_bridge = WorldStructure::new("lower-bridge", "stone-bridge", [8.0, 4.0], 0.43)
        .with_elevation(lower_bridge_elev)
        .with_scatter_exclusion([9.2, 3.6])
        .with_extra_pad(BuildingPad::new(
            [0.18, 7.58],
            [3.2, 3.2],
            lower_bridge_elev + 0.02,
            4.0,
        ))
        .with_extra_pad(BuildingPad::new(
            [15.82, 0.42],
            [3.2, 3.2],
            lower_bridge_elev + 0.02,
            4.0,
        ));

    // Upper bridge at (21.5, 50.0) rotated yaw = -0.115 rad; its east abutment at X = 30.04
    // grades seamlessly across the X = 26.0 border into chunk [1, 1]!
    let upper_bridge = WorldStructure::new("upper-bridge", "stone-bridge", [21.5, 50.0], -0.115)
        .with_elevation(upper_bridge_elev)
        .with_scatter_exclusion([9.2, 3.6])
        .with_extra_pad(BuildingPad::new(
            [12.96, 49.01],
            [3.2, 3.2],
            upper_bridge_elev + 0.02,
            4.0,
        ))
        .with_extra_pad(BuildingPad::new(
            [30.04, 50.99],
            [3.2, 3.2],
            upper_bridge_elev + 0.02,
            4.0,
        ));

    let west_cottage = WorldStructure::new("west-cottage", "timber-cottage", [-14.5, 14.5], -0.38)
        .with_local_offset([-4.80, 0.0, -3.50])
        .with_pad(StructurePad::at_elevation([6.4, 5.2], 2.75, 5.0));

    let east_villa = WorldStructure::new("east-villa", "villa", [46.0, -5.0], 2.65)
        .with_local_offset([-5.25, 0.0, -3.75])
        .with_pad(StructurePad::at_elevation([7.2, 5.6], 3.35, 5.8));

    let high_keep = WorldStructure::new("high-keep", "stone-keep", [52.5, 54.0], 0.60)
        .with_local_offset([-3.70, 0.0, -3.40])
        .with_pad(StructurePad::at_elevation([6.2, 5.8], 6.35, 7.6));

    WorldSpec::new(
        "showcase:river-kingdom",
        5150,
        52.0,
        WorldBiome::RiverValley,
    )
    .with_rect_chunks(0..=1, 0..=1)
    .with_stream_distances(125.0, 155.0)
    .with_terrain_config(WorldTerrainConfig {
        grid_resolution: [73, 73],
        height_amplitude: Some(6.2),
        skirt_depth: Some(3.8),
        ..WorldTerrainConfig::default()
    })
    .with_river(river)
    .with_road(west_hamlet_lane)
    .with_road(kings_highway)
    .with_road(keep_causeway)
    .with_road(villa_spur)
    .with_road(north_glade_trail)
    .with_structure(lower_bridge)
    .with_structure(upper_bridge)
    .with_structure(west_cottage)
    .with_structure(east_villa)
    .with_structure(high_keep)
    // Reusable deduplicated organic & geological archetypes:
    .with_archetype(WorldPropArchetype::tree(
        "oak",
        TreeSpec::broadleaf("showcase:kingdom-oak", 103),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "birch",
        TreeSpec::birch("showcase:kingdom-birch", 61),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "birch-gold",
        TreeSpec::birch_autumn("showcase:kingdom-birch-gold", 79),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "shrub",
        TreeSpec::shrub("showcase:kingdom-shrub", 131),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "fern",
        TreeSpec::fern("showcase:kingdom-fern", 157),
    ))
    .with_archetype(WorldPropArchetype::littoral_reeds(
        "reeds-a",
        TreeSpec::reeds("showcase:kingdom-reeds-a", 17),
        0.22,
    ))
    .with_archetype(WorldPropArchetype::littoral_reeds(
        "reeds-b",
        TreeSpec::reeds("showcase:kingdom-reeds-b", 43),
        0.22,
    ))
    .with_archetype(
        WorldPropArchetype::rock(
            "bluff-cliff",
            RockSpec::cliff("showcase:kingdom-bluff-cliff", 181)
                .with_dimensions([12.5, 8.2, 5.2])
                .with_material("showcase:cliff-rock"),
        )
        .with_seating(2.8, 0.35, 0.0),
    )
    .with_archetype(WorldPropArchetype::rock(
        "mossy-boulder",
        RockSpec::mossy_erratic("showcase:kingdom-boulder", 211)
            .with_material("showcase:mossy-rock"),
    ))
    .with_archetype(WorldPropArchetype::deadwood(
        "fallen-log",
        DeadwoodSpec::fallen_log("showcase:kingdom-log", 277),
    ))
    // Hero geological anchors & riverside boulders:
    .with_hero_prop(WorldHeroProp::new(
        "keep-escarpment-a",
        "bluff-cliff",
        [61.0, 62.5],
        -0.42,
        1.05,
    ))
    .with_hero_prop(WorldHeroProp::new(
        "keep-escarpment-b",
        "bluff-cliff",
        [45.5, 65.5],
        0.35,
        0.92,
    ))
    .with_hero_prop(WorldHeroProp::new(
        "river-shoal-a",
        "mossy-boulder",
        [11.8, 16.5],
        0.5,
        0.92,
    ))
    .with_hero_prop(WorldHeroProp::new(
        "river-shoal-b",
        "mossy-boulder",
        [19.2, 36.0],
        -0.8,
        0.96,
    ))
    // Seeded biome scatter rules across all 4 chunks:
    .with_scatter(
        BiomeScatterRule::new(
            "valley-canopy",
            vec!["oak".into(), "birch".into(), "birch-gold".into()],
            9.5,
            16,
        )
        .with_occupancy(0.62)
        .with_terrain_filter(1.8, 12.0, 26.0)
        .with_scale_range(0.88, 1.18),
    )
    .with_scatter(
        BiomeScatterRule::new("understory", vec!["shrub".into(), "fern".into()], 7.2, 18)
            .with_occupancy(0.54)
            .with_terrain_filter(1.6, 11.0, 30.0)
            .with_scale_range(0.82, 1.16),
    )
    .with_scatter(
        BiomeScatterRule::new(
            "littoral-reeds",
            vec!["reeds-a".into(), "reeds-b".into()],
            3.4,
            22,
        )
        .with_occupancy(0.74)
        .with_shoreline_band(-0.55, 1.35)
        .with_scale_range(0.90, 1.15),
    )
    .with_scatter(
        BiomeScatterRule::new(
            "valley-erratics",
            vec!["mossy-boulder".into(), "fallen-log".into()],
            14.5,
            6,
        )
        .with_occupancy(0.48)
        .with_terrain_filter(1.6, 12.0, 32.0)
        .with_scale_range(0.78, 1.08),
    )
}

/// Catalog of architectural [`Building`]s referenced by [`river_kingdom_spec`].
///
/// # Errors
///
/// Propagates any [`ashlar::ValidationError`] from building construction.
pub fn river_kingdom_structures() -> Result<BTreeMap<String, Building>, ashlar::ValidationError> {
    let mut map = BTreeMap::new();
    map.insert("stone-bridge".into(), crate::hamlet::stone_arch_bridge()?);
    map.insert("timber-cottage".into(), crate::cottage::building()?);
    map.insert("villa".into(), crate::villa::building()?);
    map.insert("stone-keep".into(), crate::keep::building()?);
    Ok(map)
}

/// Generate the stitched `2 × 2` [`GeneratedWorld`] for `river-kingdom`.
///
/// # Errors
///
/// Propagates any [`WorldError`].
pub fn river_kingdom_world() -> Result<GeneratedWorld, WorldError> {
    generate_world(&river_kingdom_spec())
}

/// Compose `river-kingdom` into `(Building, Vec<(Prop, Pose, f64)>)` for preview & meshing.
///
/// # Errors
///
/// Propagates any [`WorldError`].
pub fn river_kingdom_parts() -> Result<(Building, Vec<(Prop, Pose, f64)>), WorldError> {
    let world = river_kingdom_world()?;
    let structures = river_kingdom_structures()?;
    world.compose_scene(&structures)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn river_kingdom_world_composes_and_binds_known_materials() {
        let lib = crate::library::materials();
        let (bldg, props) = river_kingdom_parts().expect("build river-kingdom");
        lib.check_for(&bldg).expect("all structure materials exist");
        // 4 terrain chunks + hero & scattered props
        assert!(
            props.len() > 20,
            "expected rich multi-chunk props, got {}",
            props.len()
        );
        for (prop, _, _) in &props {
            for lvl in &prop.levels {
                for piece in &lvl.pieces {
                    assert!(
                        lib.materials.contains_key(&piece.material),
                        "unknown prop material {:?}",
                        piece.material
                    );
                }
            }
        }
    }

    #[test]
    fn bridge_structures_meet_terrain_roads_flush_at_all_four_thresholds() {
        let world = river_kingdom_world().expect("generate river-kingdom world");

        // Verify both bridges sit at exact intended elevations (never double-offset).
        let chunk_00 = world
            .manifest
            .chunks
            .iter()
            .find(|c| c.coords == [0, 0])
            .expect("chunk [0,0]");
        let lower = chunk_00
            .structures
            .iter()
            .find(|s| s.id == "lower-bridge")
            .expect("lower-bridge");
        assert!(
            (lower.translation[1] - 2.12).abs() < 1e-6,
            "lower-bridge Y={} expected 2.12",
            lower.translation[1]
        );

        let chunk_01 = world
            .manifest
            .chunks
            .iter()
            .find(|c| c.coords == [0, 1])
            .expect("chunk [0,1]");
        let upper = chunk_01
            .structures
            .iter()
            .find(|s| s.id == "upper-bridge")
            .expect("upper-bridge");
        assert!(
            (upper.translation[1] - 2.55).abs() < 1e-6,
            "upper-bridge Y={} expected 2.55",
            upper.translation[1]
        );

        // Verify all 4 bridge thresholds hold graded road height (within 4 cm of bridge_elev)
        // and > 98% cobblestone splat weight (`w[3]`).
        let thresholds = [
            ("lower-west", [0, 0], [0.55_f64, 7.42_f64], 2.12_f64),
            ("lower-east", [0, 0], [15.45, 0.58], 2.12),
            ("upper-west", [0, 1], [13.35, 49.06], 2.55),
            ("upper-east", [1, 1], [29.65, 50.94], 2.55),
        ];
        for (label, coords, [wx, wz], bridge_y) in thresholds {
            let h = world.sample_height(wx, wz);
            assert!(
                (h - bridge_y).abs() < 0.04,
                "{label} terrain height {h:.3} drifted from bridge deck {bridge_y:.3}"
            );
            let spec = &world.chunk_specs[&coords];
            let lx = wx - f64::from(coords[0]) * world.manifest.chunk_size;
            let lz = wz - f64::from(coords[1]) * world.manifest.chunk_size;
            let splat = spec.sample_splat_weights(lx, lz);
            assert!(
                splat[3] > 0.98,
                "{label} road splat weight {:.3} < 0.98: {splat:?}",
                splat[3]
            );
        }
    }
}
