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

use crate::hamlet::BRIDGE_END;
use ashlar_organic::{DeadwoodSpec, RockSpec, TreeSpec};
use ashlar_terrain::{BuildingPad, PathSpline, RiverSpline};
use ashlar_world::{
    BiomeScatterRule, GeneratedWorld, StructurePad, WorldBiome, WorldError, WorldHeroProp,
    WorldPropArchetype, WorldSpec, WorldStructure, WorldTerrainConfig, generate_world,
};

/// A stone bridge in the world: its centre, the yaw that turns its axis
/// square to the river, and its road height at the ends.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    centre: [f64; 2],
    yaw: f64,
    elevation: f64,
}

impl Crossing {
    /// The world `[x, z]` of the point `s` metres along the bridge's axis.
    fn along(self, s: f64) -> [f64; 2] {
        [
            self.centre[0] + s * self.yaw.cos(),
            self.centre[1] - s * self.yaw.sin(),
        ]
    }

    /// The bridge, with an embankment pad at each end that holds the road
    /// at deck height for 2.6 m and grades down over 6.5 m.
    fn structure(self, id: &str) -> WorldStructure {
        let pad = |s: f64| BuildingPad::new(self.along(s), [2.6, 2.6], self.elevation + 0.02, 6.5);
        WorldStructure::new(id, "stone-bridge", self.centre, self.yaw)
            .with_elevation(self.elevation)
            .with_scatter_exclusion([BRIDGE_END + 2.5, 4.5])
            .with_extra_pad(pad(-BRIDGE_END - 1.4))
            .with_extra_pad(pad(BRIDGE_END + 1.4))
    }
}

/// The lower crossing. Water is at 1.48 m here, so the deck ends are
/// [`BRIDGE_WATER_DROP`] above it at 3.23 m.
const LOWER_CROSSING: Crossing = Crossing {
    centre: [8.0, 4.0],
    yaw: 0.43,
    elevation: 3.23,
};
/// The upper crossing, over water at 1.84 m.
const UPPER_CROSSING: Crossing = Crossing {
    centre: [21.5, 50.0],
    yaw: -0.115,
    elevation: 3.59,
};

/// A corner-authored building placed by its centre, yaw and the offset from
/// its plan origin to its centre.
#[derive(Clone, Copy, Debug)]
struct Plot {
    centre: [f64; 2],
    yaw: f64,
    offset: [f64; 2],
}

impl Plot {
    /// The world `[x, z]` of a point in the building's own plan.
    fn plan_point(self, x: f64, z: f64) -> [f64; 2] {
        let (lx, lz) = (x + self.offset[0], z + self.offset[1]);
        let (sin, cos) = self.yaw.sin_cos();
        [
            self.centre[0] + lx * cos + lz * sin,
            self.centre[1] - lx * sin + lz * cos,
        ]
    }

    fn structure(self, id: &str, asset: &str) -> WorldStructure {
        WorldStructure::new(id, asset, self.centre, self.yaw).with_local_offset([
            self.offset[0],
            0.0,
            self.offset[1],
        ])
    }
}

// Front doors are at `DoorSpec` positions in each building's plan (`x` along
// the `-Z` front); porches and the gatehouse stand about 2 m proud of it.
const WEST_COTTAGE: Plot = Plot {
    centre: [-14.5, 14.5],
    yaw: -0.38,
    offset: [-4.80, -3.50],
};
const EAST_VILLA: Plot = Plot {
    centre: [46.0, -5.0],
    yaw: 2.65,
    offset: [-5.25, -3.75],
};
const HIGH_KEEP: Plot = Plot {
    centre: [52.5, 54.0],
    yaw: 0.60,
    offset: [-3.70, -3.40],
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

    // Cobblestone lanes. Each one runs onto a bridge along the bridge's own
    // axis and ends 0.4 m under its deck, or ends on a building's doorstep.
    let (lower, upper) = (LOWER_CROSSING, UPPER_CROSSING);
    let lead = BRIDGE_END;
    let west_hamlet_lane = PathSpline::new(
        vec![
            [-25.5, 8.6],
            [-18.5, 5.4],
            [-12.5, 5.0],
            [-7.4, 8.0],
            lower.along(-lead - 3.5),
            lower.along(-lead - 1.0),
            lower.along(-lead + 0.4),
        ],
        3.75,
        2.5,
        "library:soi-cobblestone",
    );
    let cottage_door = WEST_COTTAGE.plan_point(2.30, -2.4);
    let cottage_walk = PathSpline::new(
        vec![
            cottage_door,
            WEST_COTTAGE.plan_point(2.30, -4.0),
            [-13.2, 5.1],
        ],
        2.4,
        1.8,
        "library:soi-cobblestone",
    );
    let kings_highway = PathSpline::new(
        vec![
            lower.along(lead - 0.4),
            lower.along(lead + 1.0),
            lower.along(lead + 3.5),
            [26.0, -0.4],
            [34.5, 7.5],
            [34.5, 26.0],
            [36.2, 41.0],
            [35.8, 48.6],
            upper.along(lead + 3.5),
            upper.along(lead + 1.0),
            upper.along(lead - 0.4),
        ],
        3.75,
        2.6,
        "library:soi-cobblestone",
    );
    // The causeway climbs from the highway to the keep's gate, square to it
    // for its last six metres.
    let keep_gate = HIGH_KEEP.plan_point(2.65, -2.8);
    let keep_causeway = PathSpline::new(
        vec![
            [35.7, 36.0],
            [40.0, 40.4],
            HIGH_KEEP.plan_point(2.65, -8.8),
            HIGH_KEEP.plan_point(2.65, -5.8),
            keep_gate,
        ],
        3.4,
        2.6,
        "library:soi-cobblestone",
    );
    // The villa's drive leaves the highway and ends at its porch steps.
    let villa_door = EAST_VILLA.plan_point(2.45, -2.4);
    let villa_spur = PathSpline::new(
        vec![
            [34.5, 11.0],
            [38.6, 10.6],
            EAST_VILLA.plan_point(2.45, -8.4),
            EAST_VILLA.plan_point(2.45, -5.4),
            villa_door,
        ],
        3.1,
        2.4,
        "library:soi-cobblestone",
    );
    let north_glade_trail = PathSpline::new(
        vec![
            upper.along(-lead + 0.4),
            upper.along(-lead - 1.0),
            upper.along(-lead - 3.5),
            [3.5, 50.8],
            [-8.0, 56.5],
            // On west out of the kingdom: the map's edge is at x = -26.
            [-18.0, 60.0],
            [-29.0, 62.5],
        ],
        3.65,
        2.4,
        "library:soi-cobblestone",
    );

    let lower_bridge = lower.structure("lower-bridge");
    let upper_bridge = upper.structure("upper-bridge");

    let west_cottage = WEST_COTTAGE
        .structure("west-cottage", "timber-cottage")
        .with_pad(StructurePad::at_elevation([6.4, 6.8], 2.75, 5.0));

    let east_villa = EAST_VILLA
        .structure("east-villa", "villa")
        .with_pad(StructurePad::at_elevation([7.4, 7.4], 3.35, 5.8));

    let high_keep = HIGH_KEEP
        .structure("high-keep", "stone-keep")
        .with_pad(StructurePad::at_elevation([6.6, 6.6], 6.35, 7.6));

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
    .with_road(cottage_walk)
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
    .with_archetype(WorldPropArchetype::rock(
        "river-boulder",
        // The shoals stand in 0.65-0.87 m of water; a boulder this size
        // breaks the surface by about a third of a metre.
        RockSpec::river_boulder("showcase:kingdom-river-boulder", 223)
            .with_dimensions([2.0, 1.8, 1.6])
            .with_material("showcase:mossy-rock"),
    ))
    .with_archetype(WorldPropArchetype::deadwood(
        "fallen-log",
        DeadwoodSpec::fallen_log("showcase:kingdom-log", 277),
    ))
    // Hero geological anchors, and rolled boulders on the river's shoals:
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
        "river-boulder",
        [11.8, 16.5],
        0.5,
        0.92,
    ))
    .with_hero_prop(WorldHeroProp::new(
        "river-shoal-b",
        "river-boulder",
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
    use crate::hamlet::BRIDGE_WATER_DROP;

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

    /// The chunk holding a world point, and the point in that chunk's frame.
    fn chunk_of(world: &GeneratedWorld, [x, z]: [f64; 2]) -> ([i32; 2], [f64; 2]) {
        let size = world.manifest.chunk_size;
        #[expect(clippy::cast_possible_truncation, reason = "a chunk index")]
        let coords = [
            (x / size + 0.5).floor() as i32,
            (z / size + 0.5).floor() as i32,
        ];
        (
            coords,
            [
                x - f64::from(coords[0]) * size,
                z - f64::from(coords[1]) * size,
            ],
        )
    }

    #[test]
    fn bridge_structures_meet_terrain_roads_flush_at_all_four_thresholds() {
        let world = river_kingdom_world().expect("generate river-kingdom world");

        // Both bridges sit at their crossing's elevation (never double-offset).
        for (id, crossing) in [
            ("lower-bridge", LOWER_CROSSING),
            ("upper-bridge", UPPER_CROSSING),
        ] {
            let (coords, _) = chunk_of(&world, crossing.centre);
            let chunk = world
                .manifest
                .chunks
                .iter()
                .find(|c| c.coords == coords)
                .expect("the bridge's chunk");
            let bridge = chunk
                .structures
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("{id}"));
            assert!(
                (bridge.translation[1] - crossing.elevation).abs() < 1e-6,
                "{id} Y={} expected {}",
                bridge.translation[1],
                crossing.elevation
            );
        }

        // Half a metre past each end of each bridge the terrain holds the
        // deck's height (within 4 cm) and is paved (> 98% road splat, `w[3]`).
        for (label, crossing) in [("lower", LOWER_CROSSING), ("upper", UPPER_CROSSING)] {
            for side in [-1.0, 1.0] {
                let point = crossing.along(side * (BRIDGE_END + 0.5));
                let h = world.sample_height(point[0], point[1]);
                assert!(
                    (h - crossing.elevation).abs() < 0.04,
                    "{label} {side} terrain height {h:.3} drifted from bridge deck {:.3}",
                    crossing.elevation
                );
                let (coords, [lx, lz]) = chunk_of(&world, point);
                let splat = world.chunk_specs[&coords].sample_splat_weights(lx, lz);
                assert!(
                    splat[3] > 0.98,
                    "{label} {side} road splat weight {:.3} < 0.98: {splat:?}",
                    splat[3]
                );
            }
        }
    }

    #[test]
    fn each_bridge_stands_its_drop_above_the_river() {
        let world = river_kingdom_world().expect("generate river-kingdom world");
        for crossing in [LOWER_CROSSING, UPPER_CROSSING] {
            let (coords, [lx, lz]) = chunk_of(&world, crossing.centre);
            let water = world.chunk_specs[&coords]
                .water_height(lx, lz)
                .expect("a bridge crosses water");
            assert!(
                (crossing.elevation - water - BRIDGE_WATER_DROP).abs() < 0.03,
                "deck {} over water {water}",
                crossing.elevation
            );
        }
    }

    #[test]
    fn lanes_end_on_doorsteps_that_stand_on_their_pads() {
        let world = river_kingdom_world().expect("generate river-kingdom world");
        for (label, plot, door_x, pad_y) in [
            ("cottage", WEST_COTTAGE, 2.30, 2.75),
            ("villa", EAST_VILLA, 2.45, 3.35),
            ("keep", HIGH_KEEP, 2.65, 6.35),
        ] {
            let step = plot.plan_point(door_x, -2.4);
            let h = world.sample_height(step[0], step[1]);
            assert!(
                (h - pad_y).abs() < 0.1,
                "{label} doorstep at {h:.3}, pad {pad_y}"
            );
            let (coords, [lx, lz]) = chunk_of(&world, step);
            let splat = world.chunk_specs[&coords].sample_splat_weights(lx, lz);
            assert!(splat[3] > 0.5, "{label} doorstep is not paved: {splat:?}");
        }
    }
}
