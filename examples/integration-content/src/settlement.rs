//! The settlement the template game walks: fifteen 64 m chunks of river
//! valley, a cobbled road from the west edge through a hamlet, over a stone
//! bridge and up to a keep on the east rise.
//!
//! World frame: metres, `+Y` up, chunk `[cx, cz]` centred at
//! `(64 cx, 64 cz)`, so the world runs from `x = -32` to `288` and from
//! `z = -32` to `160`. The river runs north to south through `x = 128`.
//!
//! The numbers a game needs without reading a file, such as where the player
//! starts and where each door is, are constants here. Two are measured from
//! the generated ground and written down: the bridge deck's height over the
//! water, and the keep's pad. Their tests fail when the ground moves under
//! them.
use std::f64::consts::FRAC_PI_2;

use ashlar_organic::{DeadwoodSpec, GrassSpec, RockSpec, TreeSpec};
use ashlar_showcase::hamlet::BRIDGE_END;
use ashlar_terrain::{BuildingPad, Lake, PathSpline, RiverSpline};
use ashlar_world::{
    BiomeScatterRule, ScatterDensity, ScatterLayer, ScatterPatch, ScatterStratum, StructurePad,
    WorldBiome, WorldHeroProp, WorldPropArchetype, WorldSpec, WorldStructure, WorldTerrainConfig,
};

use crate::houses::{self, HOUSE_DOORS};

/// The world's id, as its manifest carries it.
pub const WORLD_ID: &str = "integration:settlement";
/// The seed every chunk's ground and scatter grow from.
pub const SEED: u64 = 5005;
/// A chunk's side, in metres.
pub const CHUNK_SIZE: f64 = 64.0;
/// The chunks, `[cx, cz]`: five across from west to east, three deep.
pub const CHUNKS_X: std::ops::RangeInclusive<i32> = 0..=4;
/// See [`CHUNKS_X`].
pub const CHUNKS_Z: std::ops::RangeInclusive<i32> = 0..=2;
/// A chunk within this many metres of the player is drawn in full.
pub const LOAD_DISTANCE: f32 = 100.0;
/// A near chunk is let go past this many metres, 1.22 times the load distance.
pub const UNLOAD_DISTANCE: f32 = 122.0;
/// A chunk within this many metres is drawn at its far levels.
pub const FAR_DISTANCE: f32 = 300.0;

/// The stratum of grass tufts, which the game draws as ground cover.
pub const GROUND_COVER: &str = "ground-cover";
/// The stratum of shrubs and ferns.
pub const UNDERSTORY: &str = "understory";
/// The stratum of oaks and birches, which the canopy rule plants.
pub const TREES: &str = "trees";
/// The side of a cell of the trees' lattice, metres. A tree is named by its
/// cell and stands within a tenth of this of where its rule placed it.
pub const TREE_FOOTPRINT: f64 = 0.5;
/// The stratum of reeds, along the river.
pub const REEDS: &str = "reeds";
/// The side of a cell of the reeds' lattice, metres.
pub const REED_FOOTPRINT: f64 = 0.55;
/// The side of a cell of the grass's lattice, metres: a tuft about every 35 cm
/// where the turf is whole.
pub const GRASS_FOOTPRINT: f64 = 0.35;
/// The side of a cell of the understory's lattice, metres.
pub const UNDERSTORY_FOOTPRINT: f64 = 1.2;

/// World `[x, z]` where the player starts: on the road near the west edge,
/// facing `+X` along it.
pub const SPAWN: [f64; 2] = [-4.0, 64.0];
/// The middle of the bridge, where it crosses the river.
pub const BRIDGE: [f64; 2] = [128.0, 64.0];
/// The road's height at both ends of the bridge: the water there plus
/// [`BRIDGE_WATER_DROP`](ashlar_showcase::hamlet::BRIDGE_WATER_DROP), measured from the generated river.
pub const BRIDGE_DECK: f64 = 3.37;
/// The green's lamp, which is the green's origin.
pub const GREEN: [f64; 2] = [36.0, 82.0];
/// The middle of the timber cottage's plan.
pub const COTTAGE: [f64; 2] = [86.0, 100.0];
/// The middle of the keep yard's plan.
pub const KEEP: [f64; 2] = [244.0, 72.0];
/// The keep yard's pad: the natural ground at [`KEEP`] plus 2.0 m, measured.
pub const KEEP_PAD: f64 = 4.55;
/// The top of the keep's chimney in the world: the middle of its cope's top,
/// between the two flues, where its smoke leaves. Measured once from the
/// meshed keep yard as the settlement places it, as [`BRIDGE_DECK`] is, so
/// the game can hang smoke there without reading the keep.
pub const KEEP_CHIMNEY: [f64; 3] = [249.3, 18.227, 66.26];

/// The doorsteps: the world `[x, z]` 0.6 m out from the foot of the steps in
/// front of each door, on the ground where the road ends.
pub const COTTAGE_DOOR: [f64; 2] = [83.5, 93.76];
/// See [`COTTAGE_DOOR`]; the keep's gate, which faces west.
pub const KEEP_GATE: [f64; 2] = [240.85, 67.31];
/// See [`COTTAGE_DOOR`]; the green's door is its cottage's, which faces the
/// road.
pub const GREEN_DOOR: [f64; 2] = [43.043, 86.313];

/// The walk from the spawn to the keep gate along the road's centreline,
/// over the bridge: the road's control points, the bridge's middle, and the
/// six metres square to the gate.
pub const WALK: &[[f64; 2]] = &[
    SPAWN,
    [0.0, 64.0],
    [24.0, 62.0],
    [56.0, 60.0],
    [80.0, 62.0],
    [107.0, 64.0],
    [115.5, 64.0],
    [128.0, 64.0],
    [140.5, 64.0],
    [149.0, 64.0],
    [180.0, 70.0],
    [212.0, 70.0],
    [234.85, 67.31],
    [237.85, 67.31],
    KEEP_GATE,
];

/// A building placed by its centre, its yaw and the offset from its plan
/// origin to that centre.
#[derive(Clone, Copy, Debug)]
pub struct Plot {
    /// World `[x, z]` of the plan's centre.
    pub centre: [f64; 2],
    /// Radians about `+Y`.
    pub yaw: f64,
    /// From the plan's origin to its centre, negated: what
    /// [`WorldStructure::with_local_offset`] takes.
    pub offset: [f64; 2],
}

impl Plot {
    /// The world `[x, z]` of a point in the building's own plan.
    #[must_use]
    pub fn plan_point(self, x: f64, z: f64) -> [f64; 2] {
        let (lx, lz) = (x + self.offset[0], z + self.offset[1]);
        let (sin, cos) = self.yaw.sin_cos();
        [
            self.centre[0] + lx * cos + lz * sin,
            self.centre[1] - lx * sin + lz * cos,
        ]
    }

    /// The structure for `asset`, placed by this plot.
    #[must_use]
    pub fn structure(self, id: &str, asset: &str) -> WorldStructure {
        WorldStructure::new(id, asset, self.centre, self.yaw).with_local_offset([
            self.offset[0],
            0.0,
            self.offset[1],
        ])
    }
}

/// The timber cottage, its front (`-Z` of its plan) to the road.
pub const COTTAGE_PLOT: Plot = Plot {
    centre: COTTAGE,
    yaw: 0.0,
    offset: [-4.80, -3.50],
};
/// The timber cottage's front door along its front, and the doorstep's depth
/// in its plan: the porch's lower step ends 2.14 m out from the wall line at
/// `z = 0`, and the doorstep is 0.6 m beyond it.
pub const COTTAGE_DOORSTEP: [f64; 2] = [2.30, -2.74];

/// The keep yard, turned so the keep's gate faces west.
///
/// The yard's own frame has the gate facing `+Z`
/// (`ashlar_showcase::yard::keep_pose`); a quarter turn clockwise seen from
/// above puts `+Z` on `-X`. The offset is the middle of the cooked yard's
/// bounds, which run from `(-2.92, -2.25)` to `(21.80, 14.55)` in its plan:
/// the keep at the west end and the mill and the wall run east of it.
pub const KEEP_PLOT: Plot = Plot {
    centre: KEEP,
    yaw: -FRAC_PI_2,
    offset: [-9.44, -6.15],
};
/// The keep's doorstep in the yard's frame: the gate is at `x = 2.65` of the
/// keep's plan, its lower step ends at `z = -1.90`, and the yard turns the
/// keep half round about `(7.4, 6.8)`.
pub const KEEP_DOORSTEP: [f64; 2] = [7.4 - 2.65, 6.8 + 1.90 + 0.6];

/// The bridge's axis runs along `+X` at its yaw of zero.
const BRIDGE_YAW: f64 = 0.0;

/// The world `[x, z]` of the point `s` metres along the bridge's axis.
#[must_use]
pub fn bridge_along(s: f64) -> [f64; 2] {
    [
        BRIDGE[0] + s * BRIDGE_YAW.cos(),
        BRIDGE[1] - s * BRIDGE_YAW.sin(),
    ]
}

/// The green's door in the green's frame: its cottage's door, 0.6 m out.
#[must_use]
pub fn green_doorstep_local() -> [f64; 2] {
    let (x, z, turn, _) = crate::kit::COTTAGE;
    let (sin, cos) = turn.sin_cos();
    let (dx, dz) = (crate::kit::DOOR[0], crate::kit::DOOR[1] - 0.6);
    [x + dx * cos + dz * sin, z - dx * sin + dz * cos]
}

/// The direction the green's door faces, in the green's frame: the
/// cottage's `-Z` turned with it.
#[must_use]
pub fn green_door_facing() -> [f64; 2] {
    let (_, _, turn, _) = crate::kit::COTTAGE;
    let (sin, cos) = turn.sin_cos();
    [-sin, -cos]
}

/// The road west of the river: from the world's west edge onto the
/// bridge, which it runs onto along its axis and ends 0.4 m under its deck,
/// as the river kingdom's lanes do.
#[must_use]
pub fn west_road() -> PathSpline {
    let lead = BRIDGE_END;
    PathSpline::new(
        vec![
            [-32.0, 66.0],
            [0.0, 64.0],
            [24.0, 62.0],
            [56.0, 60.0],
            [80.0, 62.0],
            [107.0, 64.0],
            bridge_along(-lead - 3.5),
            bridge_along(-lead - 1.0),
            bridge_along(-lead + 0.4),
        ],
        3.75,
        2.5,
        "library:soi-cobblestone",
    )
}

/// The timber cottage's spur, from its doorstep to the road.
#[must_use]
pub fn cottage_spur() -> PathSpline {
    PathSpline::new(
        vec![
            COTTAGE_DOOR,
            COTTAGE_PLOT.plan_point(COTTAGE_DOORSTEP[0], COTTAGE_DOORSTEP[1] - 2.5),
            [83.0, 76.0],
            [82.0, 62.4],
        ],
        2.4,
        1.8,
        "library:soi-cobblestone",
    )
}

/// The green's spur, from its cottage's door to the road.
#[must_use]
pub fn green_spur() -> PathSpline {
    let facing = green_door_facing();
    PathSpline::new(
        vec![
            GREEN_DOOR,
            [
                GREEN_DOOR[0] + 3.0 * facing[0],
                GREEN_DOOR[1] + 3.0 * facing[1],
            ],
            [GREEN[0] + 9.0, GREEN[1] - 10.0],
            [GREEN[0] + 9.5, 60.8],
        ],
        2.4,
        1.8,
        "library:soi-cobblestone",
    )
}

/// Every spur off the road: each house's, the timber cottage's and the
/// green's.
#[must_use]
pub fn spurs() -> Vec<PathSpline> {
    let mut out: Vec<PathSpline> = houses::SITES
        .iter()
        .zip(HOUSE_DOORS)
        .map(|(site, door)| houses::spur(site, door))
        .collect();
    out.push(cottage_spur());
    out.push(green_spur());
    out
}

/// Where the river narrows, as a share of its length from its source: `z`
/// about 118, north of the bridge.
pub const NARROWS_ALONG: f64 = 0.36;
/// Where the bridge crosses the river, as a share of the river's length
/// from its source: `z = 64` of a river that runs from 230 to -80.
pub const BRIDGE_ALONG: f64 = 0.535;
/// Where the river's waterfall is, as a share of its length: `z = 114`.
pub const FALL_ALONG: f64 = 0.375;
/// The middle of the rapid below it: `z = 93`.
pub const RAPID_ALONG: f64 = 0.4415;
/// The foot of the waterfall, world `[x, z]`, where its mist rises.
pub const FALL_FOOT: [f64; 2] = [128.0, 112.9];
/// The archetype of the stones that stand in the river.
pub const RIVER_STONE: &str = "river-stone";

/// The stones in the river as hero props: a boulder at each of the river's
/// rocks, as wide as the rock the water was parted for and turned by its
/// place, so no two lie alike.
fn river_stones(river: &RiverSpline, named: &str) -> Vec<WorldHeroProp> {
    river
        .rock_sites()
        .iter()
        .enumerate()
        .map(|(k, site)| {
            let yaw = (site.xz[0] * 12.9898 + site.xz[1] * 78.233).sin() * std::f64::consts::PI;
            WorldHeroProp::new(
                format!("{named}-{k}"),
                RIVER_STONE,
                site.xz,
                yaw,
                site.radius,
            )
        })
        .collect()
}

/// The middle of the pond, in the meadow east of the river and north of the
/// keep's road, where no building, road or yard stands.
pub const POND: [f64; 2] = [184.0, 118.0];
/// The pond's level. The meadow there is a hollow from 0.9 m to 2.7 m, so
/// the west bank stands over the water and the east one is low.
pub const POND_LEVEL: f64 = 1.45;

/// The pond: about 22 m across, a bean and not a circle, 1.4 m deep past a
/// 3.5 m shelf, filled with the river's water.
#[must_use]
pub fn pond() -> Lake {
    Lake::pond(POND, 11.0, 0.22, 41, POND_LEVEL, 1.4, crate::POND_WATER).with_shore(3.5, 3.0)
}

/// The brook that feeds the pond: it leaves the river's east bank 6 m above
/// the waterfall, where the water stands 2.7 m over the pond, and runs
/// 45 m down the meadow to the pond's west shore, over three stones on its
/// lower half. It is a metre and a half wide and a hand deep.
#[must_use]
pub fn brook() -> RiverSpline {
    RiverSpline::new(
        vec![
            [130.9, 121.5],
            [142.0, 124.0],
            [158.0, 119.5],
            [174.4, 118.6],
        ],
        1.5,
        0.22,
        1.6,
        [4.1, 1.5],
        "showcase:riverbed",
        "showcase:river-water",
    )
    .with_banks(0.3, 6.0, 0.4, 131)
    .with_rock(0.70, -0.3, 0.2)
    .with_rock(0.80, 0.35, 0.16)
    .with_rock(0.91, -0.1, 0.22)
}

/// The pond's overflow: out of its east shore and 94 m on down the meadow
/// to the world's east edge, half a metre lower. The river stands above the
/// pond from the waterfall to 120 m south of it, past the bridge and the
/// road, so the overflow cannot go back to the river and goes east. It
/// crosses no road and no yard; the keep's road is 45 m south of it.
#[must_use]
pub fn overflow() -> RiverSpline {
    RiverSpline::new(
        vec![
            [193.8, 119.0],
            [215.0, 123.0],
            [250.0, 118.0],
            [288.0, 121.0],
        ],
        1.3,
        0.2,
        1.8,
        [1.43, 0.9],
        "showcase:riverbed",
        "showcase:river-water",
    )
    .with_banks(0.3, 7.0, 0.4, 137)
}

/// The open water of the two brooks. Reeds wade 0.7 m in from each bank,
/// which is all of a brook a metre and a half wide, so a strip down the
/// middle of each is kept clear and the reeds stand along it.
fn brook_clearings() -> Vec<ashlar_world::ScatterClearing> {
    [brook(), overflow()]
        .iter()
        .flat_map(|brook| {
            let line = ashlar_terrain::spline_centreline(&brook.points);
            line.windows(2)
                .map(|pair| {
                    let along = pair[1] - pair[0];
                    ashlar_world::ScatterClearing::new(
                        (pair[0] + 0.5 * along).to_array(),
                        [0.5 * along.length() + 0.1, 0.55],
                    )
                    .with_yaw(-along.y.atan2(along.x))
                    .with_margin(0.9)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The settlement as a world spec: its ground, river, road, buildings and
/// what grows on it.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one declaration of the whole settlement, in the order a reader walks it"
)]
pub fn spec() -> WorldSpec {
    // The river flows south, from 2.05 m at its source to 1.25 m where it
    // leaves the world.
    let river = RiverSpline::new(
        vec![
            [128.0, 230.0],
            [128.0, 110.0],
            [128.0, 20.0],
            [120.0, -80.0],
        ],
        7.6,
        1.50,
        4.4,
        [2.05, 1.25],
        "showcase:riverbed",
        "showcase:river-water",
    )
    // The river is 7.6 m wide and narrows to 4.4 m for thirty metres above
    // the bridge, between `z = 103` and `134`, where the same water runs
    // 1.7 times as fast. Mid-channel it runs 0.9 m/s at its own width.
    .with_narrows(NARROWS_ALONG, 0.10, 4.4)
    .with_flow_speed(0.9)
    // Its banks wander by up to half of the half width, a bay every 17 m, and
    // its deepest line swings from side to side, so a gravel shoal lies
    // against one bank and then the other. Under the bridge it keeps the
    // line the abutments were built to.
    .with_banks(0.46, 17.0, 0.7, 97)
    .with_steady_banks(BRIDGE_ALONG, 0.055)
    // And at the waterfall, where a bay in the lip would leave the sheet
    // wider than the rock it falls over.
    .with_steady_banks(FALL_ALONG, 0.035)
    // Stones stand in it from the north edge of the world to the south one,
    // most of them toward a bank. Each is a boulder a walker meets
    // ([`river_stones`]), and the water parts round it.
    .with_rocks(53, 46, [0.24, 0.83], [0.32, 1.15])
    // It falls 2.4 m in the narrows, at `z = 114`, over a ledge the land
    // within 18 m of it stands on, and then runs a rapid of half a metre
    // from `z = 100` to `86`. Both are above the bridge, where the water is
    // where it was; upstream of them it stands 2.9 m higher.
    .with_fall(FALL_ALONG, 0.009, 2.4, 18.0)
    // The fall's rock is the bluffs' rock.
    .with_fall_rock("showcase:cliff-rock")
    // What has fallen from them is the river's stone, mossed as it is.
    .with_fall_stone("showcase:mossy-rock")
    .with_fall(RAPID_ALONG, 0.045, 0.5, 0.0);

    let west_road = west_road();
    let lead = BRIDGE_END;
    // East of the river the road climbs to the keep's gate, square to it for
    // its last six metres.
    let east_road = PathSpline::new(
        vec![
            bridge_along(lead - 0.4),
            bridge_along(lead + 1.0),
            bridge_along(lead + 3.5),
            [149.0, 64.0],
            [180.0, 70.0],
            [212.0, 70.0],
            KEEP_PLOT.plan_point(KEEP_DOORSTEP[0], KEEP_DOORSTEP[1] + 6.0),
            KEEP_PLOT.plan_point(KEEP_DOORSTEP[0], KEEP_DOORSTEP[1] + 3.0),
            KEEP_GATE,
        ],
        3.75,
        2.6,
        "library:soi-cobblestone",
    );
    // A spur from the road to each door the player can reach.
    let cottage_spur = cottage_spur();
    let green_spur = green_spur();

    // The bridge, with an embankment pad at each end that holds the road at
    // deck height for 2.6 m and grades down over 8 m. The banks here are
    // about 1.6 m under the deck, and over the river kingdom's 6.5 m the road
    // would climb 0.36 m in its steepest metre.
    let abutment = |s: f64| BuildingPad::new(bridge_along(s), [2.6, 2.6], BRIDGE_DECK + 0.02, 8.0);
    let bridge = WorldStructure::new("bridge", "stone-bridge", BRIDGE, BRIDGE_YAW)
        .with_elevation(BRIDGE_DECK)
        .with_scatter_exclusion([BRIDGE_END + 2.5, 4.5])
        .with_extra_pad(abutment(-BRIDGE_END - 1.4))
        .with_extra_pad(abutment(BRIDGE_END + 1.4));

    // The green's cottage stands north-east of its lamp, from 2.5 m to 9.7 m
    // east of it and from 4 m to 10.6 m north.
    let green = WorldStructure::new("green", "green", GREEN, 0.0).with_pad(StructurePad {
        center_offset_xz: [4.5, 4.5],
        ..StructurePad::auto([7.0, 7.0], 4.0)
    });
    let cottage = COTTAGE_PLOT
        .structure("cottage", "timber-cottage")
        .with_pad(StructurePad::auto([6.4, 6.8], 5.0));
    let keep = KEEP_PLOT
        .structure("keep", "keep-yard")
        .with_pad(StructurePad::at_elevation([16.0, 14.0], KEEP_PAD, 8.0));

    let mut stones = river_stones(&river, "river-stone");
    stones.extend(river_stones(&brook(), "brook-stone"));
    let spec = WorldSpec::new(WORLD_ID, SEED, CHUNK_SIZE, WorldBiome::RiverValley)
        .with_rect_chunks(CHUNKS_X, CHUNKS_Z)
        .with_stream_distances(LOAD_DISTANCE, UNLOAD_DISTANCE)
        .with_terrain_config(WorldTerrainConfig {
            grid_resolution: [65, 65],
            height_amplitude: Some(6.0),
            skirt_depth: Some(3.8),
            // The river valley's own 75 m ends level 0 at 82.5 m with the
            // crossfade, past the far ring's 80 m, so every far chunk spawned
            // a full 65 × 65 mesh it never drew. At 65 m it ends at 71.5 m.
            lod_distances: Some([65.0, 160.0]),
            ..WorldTerrainConfig::default()
        })
        .with_river(river)
        .with_river(brook())
        .with_river(overflow())
        .with_lake(pond());
    // The houses' spurs go first, so where one meets the road the road keeps
    // its own grade.
    let mut spec = spec;
    for stone in stones {
        spec = spec.with_hero_prop(stone);
    }
    for (site, door) in houses::SITES.iter().zip(HOUSE_DOORS) {
        spec = spec.with_road(houses::spur(site, door));
    }
    // The houses' pads come after the green's, so where an apron of one
    // reaches the other the house's level ground wins.
    let mut spec = spec
        .with_road(west_road)
        .with_road(east_road)
        .with_road(cottage_spur)
        .with_road(green_spur)
        .with_structure(bridge)
        .with_structure(green)
        .with_structure(cottage)
        .with_structure(keep);
    for site in &houses::SITES {
        spec = spec.with_structure(houses::structure(site).expect("every site is a village house"));
    }
    // The yards, the common and the streets have no pad, so they change no
    // ground and no scatter; they are built after the world, over it.
    for lot in &crate::yards::LOTS {
        spec = spec.with_structure(crate::yards::structure(lot).expect("every lot is a house's"));
    }
    spec = spec.with_structure(crate::streets::common_structure());
    for chunk in crate::streets::STREET_CHUNKS {
        spec = spec.with_structure(crate::streets::street_structure(chunk));
    }
    // What stands on the ground without a pad keeps the strata off it: the
    // yards to their fences, and the common's well, stall, stones and field.
    for clearing in crate::yards::clearings()
        .expect("every lot is a house's")
        .into_iter()
        .chain(crate::streets::clearings())
        .chain(brook_clearings())
    {
        spec = spec.with_scatter_clearing(clearing);
    }
    // Grass thins toward a trunk and stops at a rock's foot.
    spec.with_archetype(
        WorldPropArchetype::tree("oak", TreeSpec::broadleaf("settlement:oak", 103))
            .with_ground_clearing(0.3, 1.3),
    )
    .with_archetype(
        WorldPropArchetype::tree("birch", TreeSpec::birch("settlement:birch", 61))
            .with_ground_clearing(0.2, 0.9),
    )
    .with_archetype(WorldPropArchetype::tree(
        "shrub",
        TreeSpec::shrub("settlement:shrub", 131),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "fern",
        TreeSpec::fern("settlement:fern", 157),
    ))
    .with_archetype(WorldPropArchetype::littoral_reeds(
        "reeds-a",
        TreeSpec::reeds("settlement:reeds-a", 17),
        0.22,
    ))
    .with_archetype(WorldPropArchetype::littoral_reeds(
        "reeds-b",
        TreeSpec::reeds("settlement:reeds-b", 43),
        0.22,
    ))
    .with_archetype(
        WorldPropArchetype::rock(
            "bluff",
            RockSpec::cliff("settlement:bluff", 181)
                .with_dimensions([12.5, 8.2, 5.2])
                .with_material("showcase:cliff-rock"),
        )
        .with_seating(2.8, 0.35, 0.0)
        .with_ground_clearing(4.0, 2.0),
    )
    .with_archetype(
        WorldPropArchetype::rock(
            "boulder",
            RockSpec::mossy_erratic("settlement:boulder", 211).with_material("showcase:mossy-rock"),
        )
        .with_ground_clearing(0.7, 0.5),
    )
    // A river stone is two metres across at scale 1, so a rock's radius is
    // its scale. It is seated a little into the bed's mound.
    .with_archetype(
        WorldPropArchetype::rock(
            RIVER_STONE,
            RockSpec::mossy_erratic("settlement:river-stone", 233)
                .with_dimensions([2.0, 1.5, 1.7])
                .with_material("showcase:mossy-rock"),
        )
        .with_seating(0.8, 0.12, 0.0)
        // And lowered until the water closes round it: a stone is widest
        // above its foot, and seated by the bed alone the river ran under
        // its rim.
        .settled(),
    )
    .with_archetype(
        WorldPropArchetype::deadwood("log", DeadwoodSpec::fallen_log("settlement:log", 277))
            .with_ground_clearing(0.5, 0.6),
    )
    .with_archetype(WorldPropArchetype::grass("meadow-tuft", sward()))
    .with_archetype(WorldPropArchetype::grass("dry-tuft", seed_heads()))
    .with_hero_prop(WorldHeroProp::new(
        "keep-bluff",
        "bluff",
        [272.0, 120.0],
        0.3,
        1.0,
    ))
    // The trees are placed by a rule and planted as a stratum, so each is an
    // instance and not an entity, and stands within 5 cm of where the rule
    // puts it. The boulders and the logs are props. The erratics keep the
    // stream they had as the fourth rule.
    .with_scatter(
        BiomeScatterRule::new("canopy", vec!["oak".into(), "birch".into()], 9.5, 10)
            .with_occupancy(0.62)
            .with_terrain_filter(1.8, 12.0, 26.0)
            .with_scale_range(0.88, 1.18)
            .as_stratum(TREES, TREE_FOOTPRINT),
    )
    .with_scatter(
        BiomeScatterRule::new("erratics", vec!["boulder".into(), "log".into()], 14.5, 4)
            .with_occupancy(0.48)
            .with_terrain_filter(1.6, 12.0, 32.0)
            .with_scale_range(0.78, 1.08)
            .with_stream(3),
    )
    .with_stratum(understory())
    .with_stratum(reeds())
    .with_stratum(ground_cover())
}

/// The tuft most of the settlement's grass is: a grazed sward 22 cm high,
/// which stands between the ankle and the shin at the lattice's scales.
///
/// The library's meadow tuft is 36 cm, a hay meadow nobody keeps, and a
/// village with that at its fences looks left to go wild. A shorter tuft
/// shows less of its dark root between the blades. It also covers less
/// ground, and at 16 blades in a 16 cm clump the turf showed between tufts
/// as much as the grass did, so this one roots 22 narrower blades in a clump
/// of 21 cm, which is wider than the lattice's cell is across. Its sway is
/// a little lower too: the wind moves a blade's tip about as far whatever
/// its height, 5 cm in a gust of the default wind at this weight and 7 cm in
/// the storm's, which lays a 22 cm blade over by a quarter of its height.
/// At less the sward stood still while the reeds beside it bent.
#[must_use]
pub fn sward() -> GrassSpec {
    GrassSpec {
        blades: 22,
        height: 0.22,
        clump_radius: 0.26,
        blade_width: 0.036,
        lean: 0.56,
        bend: 0.45,
        sway: 0.42,
        camber: 0.8,
        ..GrassSpec::meadow("settlement:meadow-tuft", 21)
    }
}

/// The taller tuft that stands out of the sward in stands of its own: the
/// library's dry grass at 34 cm in place of 55, knee-low at its largest.
#[must_use]
pub fn seed_heads() -> GrassSpec {
    GrassSpec {
        height: 0.34,
        clump_radius: 0.12,
        sway: 0.60,
        camber: 1.4,
        ..GrassSpec::dry_tall("settlement:dry-tuft", 23)
    }
}

/// The grass: [`sward`] and [`seed_heads`] on one lattice, so the two never
/// share a place.
///
/// Both grow by the turf's weight in the ground's splat, so the grass gives
/// out where the ground turns to rock, scree or road, and between 28 and 40
/// degrees of slope. The meadow tuft thins in patches about 7 m across, and
/// the dry one stands in stands of its own about 11 m across. It grows up to
/// the flat of a pad and not onto it.
#[must_use]
pub fn ground_cover() -> ScatterStratum {
    let turf = |base: f64, size: f64, strength: f64| {
        ScatterDensity::new(base)
            .with_splat([1.0, 0.0, 0.0, 0.0])
            .with_slope([28.0, 40.0])
            .with_patch(ScatterPatch::new(size, strength))
    };
    ScatterStratum::new(GROUND_COVER, GRASS_FOOTPRINT)
        .with_pad_weight(0.999)
        .with_layer(
            ScatterLayer::new("meadow", "meadow-tuft", turf(0.66, 7.0, 0.4))
                .with_scale_range([0.7, 1.35]),
        )
        .with_layer(
            ScatterLayer::new("dry", "dry-tuft", turf(0.14, 11.0, 0.9))
                .with_scale_range([0.75, 1.25]),
        )
}

/// The understory: shrubs and ferns in stands over the valley.
///
/// Both grow on turf up to 24 to 34 degrees of slope, in stands with bare
/// ground between: a hamlet's lawns are open, and at an even spread the same
/// plants ring every house and line the road. Neither grows within 2 m of a
/// road's paving, where a stratum alone would plant a shrub with its crown
/// over the cobbles, and both are whole from 5 m.
#[must_use]
pub fn understory() -> ScatterStratum {
    let stands = |base: f64, size: f64| {
        ScatterDensity::new(base)
            .with_splat([1.0, 0.0, 0.25, 0.0])
            .with_slope([24.0, 34.0])
            .with_road([2.0, 5.0])
            .with_patch(ScatterPatch::new(size, 1.0))
    };
    ScatterStratum::new(UNDERSTORY, UNDERSTORY_FOOTPRINT)
        .with_layer(
            ScatterLayer::new("shrub", "shrub", stands(0.022, 22.0)).with_scale_range([0.82, 1.16]),
        )
        .with_layer(
            ScatterLayer::new("fern", "fern", stands(0.07, 13.0)).with_scale_range([0.82, 1.16]),
        )
}

/// The reeds: beds along the river, in its shallows and on its wet margin.
///
/// They have a lattice of their own, finer than the understory's, so a bed is
/// four plants deep where the understory's would be one. A reed wades 0.7 m
/// out from the water's edge and stands on the bed there, is at its thickest
/// to 0.4 m up the bank, and is gone by 1.6 m. Each of the two clumps grows
/// in beds of its own about ten metres long, so some of the bank has both,
/// some one and some neither.
#[must_use]
pub fn reeds() -> ScatterStratum {
    let beds = |base: f64, size: f64| {
        ScatterDensity::new(base)
            .with_shore([0.4, 1.6])
            .with_wade(0.7)
            .with_patch(ScatterPatch::new(size, 1.0))
    };
    ScatterStratum::new(REEDS, REED_FOOTPRINT)
        .with_layer(
            ScatterLayer::new("reeds-a", "reeds-a", beds(0.42, 5.0)).with_scale_range([0.80, 1.20]),
        )
        .with_layer(
            ScatterLayer::new("reeds-b", "reeds-b", beds(0.2, 3.5)).with_scale_range([0.80, 1.20]),
        )
}
