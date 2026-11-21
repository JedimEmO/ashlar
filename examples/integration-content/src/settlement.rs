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

use ashlar_organic::{DeadwoodSpec, RockSpec, TreeSpec};
use ashlar_showcase::hamlet::BRIDGE_END;
use ashlar_terrain::{BuildingPad, PathSpline, RiverSpline};
use ashlar_world::{
    BiomeScatterRule, StructurePad, WorldBiome, WorldHeroProp, WorldPropArchetype, WorldSpec,
    WorldStructure, WorldTerrainConfig,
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
    );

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
        .with_river(river);
    // The houses' spurs go first, so where one meets the road the road keeps
    // its own grade.
    let mut spec = spec;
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
    spec.with_archetype(WorldPropArchetype::tree(
        "oak",
        TreeSpec::broadleaf("settlement:oak", 103),
    ))
    .with_archetype(WorldPropArchetype::tree(
        "birch",
        TreeSpec::birch("settlement:birch", 61),
    ))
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
        .with_seating(2.8, 0.35, 0.0),
    )
    .with_archetype(WorldPropArchetype::rock(
        "boulder",
        RockSpec::mossy_erratic("settlement:boulder", 211).with_material("showcase:mossy-rock"),
    ))
    .with_archetype(WorldPropArchetype::deadwood(
        "log",
        DeadwoodSpec::fallen_log("settlement:log", 277),
    ))
    .with_hero_prop(WorldHeroProp::new(
        "keep-bluff",
        "bluff",
        [272.0, 120.0],
        0.3,
        1.0,
    ))
    .with_scatter(
        BiomeScatterRule::new("canopy", vec!["oak".into(), "birch".into()], 9.5, 10)
            .with_occupancy(0.62)
            .with_terrain_filter(1.8, 12.0, 26.0)
            .with_scale_range(0.88, 1.18),
    )
    .with_scatter(
        BiomeScatterRule::new("understory", vec!["shrub".into(), "fern".into()], 7.2, 12)
            .with_occupancy(0.54)
            .with_terrain_filter(1.6, 11.0, 30.0)
            .with_scale_range(0.82, 1.16),
    )
    .with_scatter(
        BiomeScatterRule::new("reeds", vec!["reeds-a".into(), "reeds-b".into()], 3.4, 16)
            .with_occupancy(0.74)
            .with_shoreline_band(-0.55, 1.35)
            .with_scale_range(0.90, 1.15),
    )
    .with_scatter(
        BiomeScatterRule::new("erratics", vec!["boulder".into(), "log".into()], 14.5, 4)
            .with_occupancy(0.48)
            .with_terrain_filter(1.6, 12.0, 32.0)
            .with_scale_range(0.78, 1.08),
    )
}
