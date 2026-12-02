//! Declarative multi-chunk world authoring, cross-chunk terrain stitching,
//! biome prop scatter and streaming world manifests.
//!
//! `ashlar-world` sits above [`ashlar`], [`ashlar_terrain`], and [`ashlar_organic`]
//! with **zero** Bevy and **zero** native solid-kernel dependencies:
//! - Author a [`WorldSpec`] declaring a grid (or arbitrary set) of chunk coordinates,
//!   continuous world-space [`RiverSpline`]s and [`PathSpline`]s, [`WorldStructure`]s
//!   with automatic cross-chunk [`BuildingPad`] grading, [`WorldPropArchetype`]s, and
//!   seeded [`BiomeScatterRule`]s, and [`ScatterStratum`]s for plants too many to be
//!   a placement each.
//! - Call [`generate_world`] to synthesize stitched per-chunk [`Prop`] terrains
//!   (with interior borders automatically suppressing cliff skirts and sharing exact
//!   world-space heights, normals, UVs, AO, and 4-layer splat weights), deduplicated
//!   organic/geological [`Prop`] catalogs, each chunk's density-driven scatter points,
//!   and a serializable [`WorldManifest`].
//! - Cook the result to disk via `ashlar-content::Content::write_world` for
//!   distance-streamed playback in `ashlar-bevy`, or compose it directly in memory via
//!   [`GeneratedWorld::compose_scene`].

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::prop::Prop;
use ashlar::scatter::ScatterFile;
use ashlar::water::WaterField;
use ashlar::{Building, BuildingRecipe, Pose, Room, ValidationError};
use ashlar_organic::{
    DeadwoodSpec, GrassSpec, RockSpec, TreeSpec, generate_deadwood, generate_grass, generate_rock,
    generate_tree,
};
use ashlar_terrain::{
    BuildingPad, PathSpline, RiverCourse, RiverSpline, TerrainSpec, closest_on_centreline,
    generate_terrain, spline_centreline, thin_to_cap,
};
use serde::{Deserialize, Serialize};

pub mod falls;

pub use ashlar_terrain::{
    Lake, PlacedLayer, RiverNarrows, ScatterClearing, ScatterDensity, ScatterLayer, ScatterPatch,
    ScatterPoint, ScatterStratum,
};

pub use ashlar::world::{
    ChunkManifest, MIN_STREAM_HYSTERESIS, PlacedWorldAsset, WORLD_MANIFEST_EXTENSION,
    WORLD_MANIFEST_VERSION, WorldManifest,
};

/// Errors returned during multi-chunk world authoring, generation, or manifest serialization.
#[derive(Debug, thiserror::Error)]
pub enum WorldError {
    /// Underlying recipe, prop, terrain, or manifest validation failed.
    #[error(transparent)]
    Validation(#[from] ValidationError),
    /// The world specification declared no chunk coordinates.
    #[error("world {0:?} must declare at least one chunk coordinate")]
    EmptyChunks(String),
    /// A scatter rule or hero placement referenced an unregistered prop archetype key.
    #[error("unknown world prop archetype key {0:?}")]
    UnknownArchetype(String),
    /// Scene composition referenced a structure asset key missing from the supplied building map.
    #[error("missing Building for world structure asset_key {0:?}")]
    MissingStructureBuilding(String),
    /// RON serialization or deserialization failed.
    #[error("world manifest RON error: {0}")]
    Ron(String),
}

/// High-level geological and material biome presets mapping onto [`TerrainSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorldBiome {
    /// Lush meandering river valley with turf, rock, riverbed gravel, and road splatting.
    RiverValley,
    /// High-relief alpine crags and turf meadows.
    Alpine,
    /// Leaf-strewn autumn woodland hollows and mossy granite erratics.
    AutumnWoodland,
    /// Cross-bedded red-sandstone desert canyon with terraced mesas.
    Canyon,
    /// High-altitude snowpack ridge with volcanic basalt crags.
    SnowyTimberline,
    /// Sun-warmed terraced Mediterranean limestone hillside.
    Mediterranean,
}

impl WorldBiome {
    fn base_spec(self, id: String, seed: u64) -> TerrainSpec {
        match self {
            Self::RiverValley => TerrainSpec::river_valley(id, seed),
            Self::Alpine => TerrainSpec::alpine(id, seed),
            Self::AutumnWoodland => TerrainSpec::autumn_woodland(id, seed),
            Self::Canyon => TerrainSpec::canyon(id, seed),
            Self::SnowyTimberline => TerrainSpec::snowy_timberline(id, seed),
            Self::Mediterranean => TerrainSpec::mediterranean(id, seed),
        }
    }
}

/// Optional terrain tuning applied uniformly across every chunk in a [`WorldSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldTerrainConfig {
    /// LOD0 vertex grid resolution `[cols, rows]` per chunk, each `4k + 1` and at
    /// least 5 (see [`TerrainSpec::grid_resolution`]).
    pub grid_resolution: [u32; 2],
    /// Optional override for peak-to-trough geological relief in metres.
    pub height_amplitude: Option<f64>,
    /// Optional override for sharp ridged mountain fold weight (`0.0..=1.0`).
    pub ridge_strength: Option<f64>,
    /// Optional override for stepped geological terrace weight (`0.0..=1.0`).
    pub terrace_strength: Option<f64>,
    /// Optional override for outer-perimeter cliff skirt depth in metres.
    pub skirt_depth: Option<f64>,
    /// Optional override for `[lod0_to_lod1, lod1_to_lod2]` switch distances in metres.
    pub lod_distances: Option<[f32; 2]>,
    /// Optional override for the 4-layer [`ashlar::TerrainSplat`] material key.
    pub splat_material: Option<String>,
}

impl Default for WorldTerrainConfig {
    fn default() -> Self {
        Self {
            grid_resolution: [65, 65],
            height_amplitude: None,
            ridge_strength: None,
            terrace_strength: None,
            skirt_depth: None,
            lod_distances: None,
            splat_material: None,
        }
    }
}

/// Automatic foundation pad specification attached to a [`WorldStructure`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructurePad {
    /// Flat foundation half-extents `[half_x, half_z]` in metres.
    pub half_extents_xz: [f64; 2],
    /// Explicit world elevation in metres, or `None` to sample the natural terrain height.
    pub elevation: Option<f64>,
    /// Smooth C2 Hermite grading apron width in metres around `half_extents_xz`.
    pub blend_margin: f64,
    /// Optional world XZ offset `[dx, dz]` from [`WorldStructure::world_xz`].
    pub center_offset_xz: [f64; 2],
}

impl StructurePad {
    /// Create a foundation pad with automatic terrain-sampled elevation (`elevation: None`).
    #[must_use]
    pub const fn auto(half_extents_xz: [f64; 2], blend_margin: f64) -> Self {
        Self {
            half_extents_xz,
            elevation: None,
            blend_margin,
            center_offset_xz: [0.0, 0.0],
        }
    }

    /// Create a foundation pad pinned to an explicit `elevation` in world metres.
    #[must_use]
    pub const fn at_elevation(
        half_extents_xz: [f64; 2],
        elevation: f64,
        blend_margin: f64,
    ) -> Self {
        Self {
            half_extents_xz,
            elevation: Some(elevation),
            blend_margin,
            center_offset_xz: [0.0, 0.0],
        }
    }
}

/// One architectural building placed in continuous world coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldStructure {
    /// Unique structure placement id within the world (for example `"north-keep"`).
    pub id: String,
    /// Logical building key resolved when cooking or composing (for example `"stone-keep"`).
    pub asset_key: String,
    /// World XZ anchor `[wx, wz]` in metres.
    pub world_xz: [f64; 2],
    /// Optional explicit world-space `Y` elevation (used by bridges or piers spanning water
    /// without grading a central terrain pad in the channel).
    #[serde(default)]
    pub fixed_elevation: Option<f64>,
    /// Vertical offset added to `fixed_elevation` or the resolved pad/terrain height at `world_xz`.
    pub elevation_offset: f64,
    /// Rotation around `+Y` in radians.
    pub yaw: f64,
    /// Local recipe offset (for example `[-4.0, 0.0, -3.0]` when a recipe is authored from its corner).
    pub local_origin_offset: [f64; 3],
    /// Oriented half-extents `[hx, hz]` around `(world_xz, yaw)` kept clear of biome scatter
    /// and of every [`ScatterStratum`].
    #[serde(default)]
    pub scatter_exclusion_xz: [f64; 2],
    /// Optional primary foundation pad graded into all overlapping chunks.
    pub pad: Option<StructurePad>,
    /// Additional world-space [`BuildingPad`]s (such as opposite-bank bridge abutments).
    pub extra_pads: Vec<BuildingPad>,
}

impl WorldStructure {
    /// Place `asset_key` at `world_xz` with `yaw` radians around `+Y`.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        asset_key: impl Into<String>,
        world_xz: [f64; 2],
        yaw: f64,
    ) -> Self {
        Self {
            id: id.into(),
            asset_key: asset_key.into(),
            world_xz,
            fixed_elevation: None,
            elevation_offset: 0.0,
            yaw,
            local_origin_offset: [0.0, 0.0, 0.0],
            scatter_exclusion_xz: [0.0, 0.0],
            pad: None,
            extra_pads: Vec::new(),
        }
    }

    /// Offset a corner-authored recipe so its footprint centres on `world_xz`.
    #[must_use]
    pub const fn with_local_offset(mut self, offset: [f64; 3]) -> Self {
        self.local_origin_offset = offset;
        self
    }

    /// Pin this structure at an explicit world-space `Y` elevation in metres without
    /// requiring a central terrain [`StructurePad`] (ideal for bridges spanning water).
    #[must_use]
    pub const fn with_elevation(mut self, elevation: f64) -> Self {
        self.fixed_elevation = Some(elevation);
        self
    }

    /// Shift vertical placement by `offset` metres relative to the resolved pad/terrain height.
    #[must_use]
    pub const fn with_elevation_offset(mut self, offset: f64) -> Self {
        self.elevation_offset = offset;
        self
    }

    /// Keep biome scatter props and the strata clear of an oriented `[half_x, half_z]` box
    /// around `(world_xz, yaw)`. A [`WorldSpec::with_scatter_clearing`] says the same of
    /// ground that is not centred on a structure, with a margin the strata thin across.
    #[must_use]
    pub const fn with_scatter_exclusion(mut self, half_extents_xz: [f64; 2]) -> Self {
        self.scatter_exclusion_xz = half_extents_xz;
        self
    }

    /// Attach a primary [`StructurePad`] graded seamlessly across chunk borders.
    #[must_use]
    pub const fn with_pad(mut self, pad: StructurePad) -> Self {
        self.pad = Some(pad);
        self
    }

    /// Attach an auxiliary world-space [`BuildingPad`] (for example a bridge abutment).
    #[must_use]
    pub fn with_extra_pad(mut self, pad: BuildingPad) -> Self {
        self.extra_pads.push(pad);
        self
    }
}

/// Generator source for a reusable [`WorldPropArchetype`].
#[derive(Clone, Debug)]
pub enum WorldPropSource {
    /// Botanical tree, shrub, fern, or reed clump generated via [`ashlar_organic::generate_tree`].
    Tree(TreeSpec),
    /// Geological boulder, cliff, basalt column, or hoodoo via [`ashlar_organic::generate_rock`].
    Rock(RockSpec),
    /// Fallen trunk or weathered stump via [`ashlar_organic::generate_deadwood`].
    Deadwood(DeadwoodSpec),
    /// Grass tuft via [`ashlar_organic::generate_grass`].
    Grass(GrassSpec),
    /// Pre-built custom [`Prop`].
    Custom(Prop),
}

impl WorldPropSource {
    fn build(&self) -> Result<Prop, ValidationError> {
        match self {
            Self::Tree(spec) => generate_tree(spec),
            Self::Rock(spec) => generate_rock(spec),
            Self::Deadwood(spec) => generate_deadwood(spec),
            Self::Grass(spec) => generate_grass(spec),
            Self::Custom(prop) => {
                prop.check()?;
                Ok(prop.clone())
            }
        }
    }
}

/// Reusable, deduplicated organic or geological prop archetype registered in a [`WorldSpec`].
#[derive(Clone, Debug)]
pub struct WorldPropArchetype {
    /// Unique catalog key (for example `"oak-a"`, `"birch-gold"`, `"river-reeds"`).
    pub key: String,
    /// Procedural or custom prop source.
    pub source: WorldPropSource,
    /// Basal footprint radius in metres sampled when seating on sloped terrain.
    pub footprint_radius: f64,
    /// Additional vertical embed depth in metres below the lowest footprint rim.
    pub sink: f64,
    /// Fraction (`0.0..=1.0`) of surface normal tilt applied (`0.05` trees, `0.35` rocks).
    pub slope_align: f64,
    /// When `true`, seats at the nearest river's water elevation (for littoral reeds).
    pub seat_at_water_surface: bool,
    /// `[radius, margin]` in metres at scale 1 of the ground every placement of the
    /// archetype keeps clear of the strata: bare within the radius, and thinning over
    /// the margin past it. `None` clears nothing, which is the default.
    pub ground_clearing: Option<[f64; 2]>,
    /// Whether a hero placement is seated by its own mesh and the water it
    /// stands in ([`Self::settled`]). `false` by default.
    pub settle: bool,
}

impl WorldPropArchetype {
    /// Register a tree/shrub/reed archetype with sensible trunk/clump seating defaults.
    #[must_use]
    pub fn tree(key: impl Into<String>, spec: TreeSpec) -> Self {
        Self {
            key: key.into(),
            source: WorldPropSource::Tree(spec),
            footprint_radius: 0.42,
            sink: 0.06,
            slope_align: 0.05,
            seat_at_water_surface: false,
            ground_clearing: None,
            settle: false,
        }
    }

    /// Register a littoral reed/aquatic archetype seated relative to river water level.
    #[must_use]
    pub fn littoral_reeds(key: impl Into<String>, spec: TreeSpec, water_submerge: f64) -> Self {
        Self {
            key: key.into(),
            source: WorldPropSource::Tree(spec),
            footprint_radius: 0.25,
            sink: water_submerge,
            slope_align: 0.02,
            seat_at_water_surface: true,
            ground_clearing: None,
            settle: false,
        }
    }

    /// Register a boulder/outcrop archetype with footprint rim seating and slope alignment.
    #[must_use]
    pub fn rock(key: impl Into<String>, spec: RockSpec) -> Self {
        // A rock's own root runs a third of its height below `Y = 0`, so a
        // seat sunk a little past the footprint's lowest rim hides its base.
        let r = spec.dimensions[0].min(spec.dimensions[2]) * 0.36;
        let sink = spec.dimensions[1] * 0.05;
        Self {
            key: key.into(),
            source: WorldPropSource::Rock(spec),
            footprint_radius: r,
            sink,
            slope_align: 0.32,
            seat_at_water_surface: false,
            ground_clearing: None,
            settle: false,
        }
    }

    /// Register a fallen log or stump archetype.
    #[must_use]
    pub fn deadwood(key: impl Into<String>, spec: DeadwoodSpec) -> Self {
        Self {
            key: key.into(),
            source: WorldPropSource::Deadwood(spec),
            footprint_radius: 0.38,
            sink: 0.08,
            slope_align: 0.24,
            seat_at_water_surface: false,
            ground_clearing: None,
            settle: false,
        }
    }

    /// Register a grass tuft, the species of a ground-cover [`ScatterStratum`].
    ///
    /// The seating is for a tuft placed by a [`BiomeScatterRule`]. A stratum
    /// puts a point on the surface and tilts nothing, and the tuft's own
    /// roots start below `Y = 0` ([`GrassSpec::root_depth`]).
    #[must_use]
    pub fn grass(key: impl Into<String>, spec: GrassSpec) -> Self {
        let radius = spec.clump_radius;
        Self {
            key: key.into(),
            source: WorldPropSource::Grass(spec),
            footprint_radius: radius,
            sink: 0.0,
            slope_align: 1.0,
            seat_at_water_surface: false,
            ground_clearing: None,
            settle: false,
        }
    }

    /// Override `(footprint_radius, sink, slope_align)`.
    #[must_use]
    pub const fn with_seating(
        mut self,
        footprint_radius: f64,
        sink: f64,
        slope_align: f64,
    ) -> Self {
        self.footprint_radius = footprint_radius;
        self.sink = sink;
        self.slope_align = slope_align;
        self
    }

    /// Seat every hero placement by its own mesh and by the water it is in.
    ///
    /// Seating goes by the ground at a ring of eight points, which a stone
    /// in a river does not survive: the bed is far under the surface, and a
    /// stone seated on it shows a flat cap or nothing. A settled placement
    /// that stands in water is raised or lowered until its underside is
    /// under the surface out to 85 % of its footprint, so the water closes
    /// round it; where the bed is deeper than the stone it goes
    /// down by no more than a third of what stands out. On dry ground it is
    /// lowered until the underside within six tenths of its footprint is in
    /// the ground. Scattered placements are seated as before.
    #[must_use]
    pub const fn settled(mut self) -> Self {
        self.settle = true;
        self
    }

    /// Keep the strata off the ground at the foot of every placement: bare within
    /// `radius` metres and thinning over `margin` metres past it, both at scale 1.
    ///
    /// Grass does not grow under a boulder, and it thins in the shade at the foot
    /// of a trunk.
    #[must_use]
    pub const fn with_ground_clearing(mut self, radius: f64, margin: f64) -> Self {
        self.ground_clearing = Some([radius, margin]);
        self
    }
}

/// Explicit hero prop placement in continuous world XZ coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldHeroProp {
    /// Unique placement id.
    pub id: String,
    /// Key of a registered [`WorldPropArchetype`].
    pub archetype_key: String,
    /// World XZ coordinates `[wx, wz]` in metres.
    pub world_xz: [f64; 2],
    /// Rotation around `+Y` in radians.
    pub yaw: f64,
    /// Uniform scale factor.
    pub scale: f64,
}

impl WorldHeroProp {
    /// Construct a hero prop placement.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        archetype_key: impl Into<String>,
        world_xz: [f64; 2],
        yaw: f64,
        scale: f64,
    ) -> Self {
        Self {
            id: id.into(),
            archetype_key: archetype_key.into(),
            world_xz,
            yaw,
            scale,
        }
    }
}

/// Declarative seeded biome scatter rule evaluated seamlessly across chunks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BiomeScatterRule {
    /// Placement id prefix (for example `"woodland-oak"`).
    pub id_prefix: String,
    /// Candidate [`WorldPropArchetype`] keys chosen deterministically per cell.
    pub archetypes: Vec<String>,
    /// Jittered lattice spacing in metres (`>= 0.75`).
    pub spacing: f64,
    /// Cell occupancy probability in `0.0..=1.0` (`~0.68` leaves natural meadow clearings).
    pub occupancy: f64,
    /// Allowed `[min_y, max_y]` world terrain elevation range in metres.
    pub elevation_range: [f64; 2],
    /// Maximum surface slope in degrees (`0..89`).
    pub max_slope_degrees: f64,
    /// Extra buffer in metres kept clear around [`BuildingPad`] flat interiors.
    pub pad_clearance: f64,
    /// Extra buffer in metres kept clear outside [`PathSpline`] road edges.
    pub road_clearance: f64,
    /// Buffer in metres kept clear outside [`RiverSpline`] water edges when `shoreline_band` is `None`.
    pub river_clearance: f64,
    /// Optional littoral band `[min_edge_offset, max_edge_offset]` in metres measured from the
    /// river water edge (`< 0` inside shallow margin, `> 0` up the bank). When `Some`, placements
    /// occur *only* within this shoreline band!
    pub shoreline_band: Option<[f64; 2]>,
    /// Uniform `[min_scale, max_scale]` variation.
    pub scale_range: [f64; 2],
    /// Cap on instances emitted per chunk by this rule.
    pub max_per_chunk: usize,
    /// The rule's stream of random numbers. `None` takes the rule's place among the
    /// world's rules, so removing a rule moves what every later rule places.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<u64>,
    /// Plant the rule's placements as a stratum of the chunks' scatter files
    /// and not as props. See [`Self::as_stratum`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stratum: Option<RuleStratum>,
}

/// The stratum a [`BiomeScatterRule`] plants its placements in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleStratum {
    /// The stratum's id, which no other stratum of the world has.
    pub id: String,
    /// Side of a cell of the stratum's lattice in metres. It names a plant and
    /// bounds how far one is moved: a tenth of it along each axis at most.
    pub footprint: f64,
}

/// What became of the placements of one rule planted as a stratum.
#[derive(Clone, Debug, PartialEq)]
pub struct RulePlanting {
    /// The stratum's id.
    pub stratum: String,
    /// Plants in the scatter files.
    pub planted: usize,
    /// How many of them stand elsewhere than the rule placed them.
    pub moved: usize,
    /// The furthest any was moved, metres.
    pub furthest: f64,
    /// Placements left out: an earlier one held their cell, or a chunk's
    /// border left the chunk only the outer tenth of the cell.
    pub dropped: usize,
}

impl BiomeScatterRule {
    /// Create a scatter rule over `archetypes` with sensible woodland clearance defaults.
    #[must_use]
    pub fn new(
        id_prefix: impl Into<String>,
        archetypes: Vec<String>,
        spacing: f64,
        max_per_chunk: usize,
    ) -> Self {
        Self {
            id_prefix: id_prefix.into(),
            archetypes,
            spacing,
            occupancy: 0.68,
            elevation_range: [-500.0, 500.0],
            max_slope_degrees: 30.0,
            pad_clearance: 1.6,
            road_clearance: 1.4,
            river_clearance: 1.2,
            shoreline_band: None,
            scale_range: [0.85, 1.18],
            max_per_chunk,
            stream: None,
            stratum: None,
        }
    }

    /// Plant what the rule places as scatter: a stratum called `id` with a
    /// layer for each of the rule's archetypes, in the chunks' scatter files,
    /// and no prop.
    ///
    /// The rule places as it does for props, so a tree stands where it stood
    /// as one, turned and scaled the same, and keeps what it clears of the
    /// other strata. A plant is named by its cell of a lattice `footprint`
    /// metres a side and has to stand in the middle 80 % of that cell, so one
    /// in the outer tenth is moved in, by at most a tenth of the footprint
    /// along each axis. Of two placements in one cell the second is left out;
    /// a footprint well under the rule's spacing has none. A plant is never
    /// moved out of its chunk: where a chunk's border leaves the chunk only
    /// the outer tenth of a cell, a placement there is left out too, which a
    /// footprint that divides half the chunk's size never does.
    /// [`GeneratedWorld::plantings`] says how many were moved and left out.
    ///
    /// A plant's normal is its prop's own up, so a renderer that leans a
    /// plant all the way to its normal stands it as the prop stood.
    #[must_use]
    pub fn as_stratum(mut self, id: impl Into<String>, footprint: f64) -> Self {
        self.stratum = Some(RuleStratum {
            id: id.into(),
            footprint,
        });
        self
    }

    /// Draw the rule's placements from stream `stream` whatever its place among the
    /// world's rules, so a rule keeps its placements when one before it is removed.
    #[must_use]
    pub const fn with_stream(mut self, stream: u64) -> Self {
        self.stream = Some(stream);
        self
    }

    /// Restrict placements to a littoral shoreline band `[min_edge_offset, max_edge_offset]` around rivers.
    #[must_use]
    pub const fn with_shoreline_band(mut self, min_offset: f64, max_offset: f64) -> Self {
        self.shoreline_band = Some([min_offset, max_offset]);
        self
    }

    /// Configure uniform `[min_scale, max_scale]` range.
    #[must_use]
    pub const fn with_scale_range(mut self, min_scale: f64, max_scale: f64) -> Self {
        self.scale_range = [min_scale, max_scale];
        self
    }

    /// Configure allowed `[min_y, max_y]` elevation band and `max_slope_degrees`.
    #[must_use]
    pub const fn with_terrain_filter(
        mut self,
        min_y: f64,
        max_y: f64,
        max_slope_degrees: f64,
    ) -> Self {
        self.elevation_range = [min_y, max_y];
        self.max_slope_degrees = max_slope_degrees;
        self
    }

    /// Configure cell `occupancy` (`0.0..=1.0`).
    #[must_use]
    pub const fn with_occupancy(mut self, occupancy: f64) -> Self {
        self.occupancy = occupancy;
        self
    }
}

/// Complete declarative specification for a multi-chunk Ashlar world.
#[derive(Clone, Debug)]
pub struct WorldSpec {
    /// World identifier (for example `"showcase:river-kingdom"`).
    pub id: String,
    /// Master deterministic world seed.
    pub seed: u64,
    /// Square chunk side length in metres (`> 4.0`).
    pub chunk_size: f64,
    /// Active integer chunk coordinates `[cx, cz]`.
    pub chunks: BTreeSet<[i32; 2]>,
    /// Geological & material biome preset.
    pub biome: WorldBiome,
    /// Optional uniform terrain overrides.
    pub terrain: WorldTerrainConfig,
    /// Continuous world-space river splines carved across all intersected chunks.
    pub rivers: Vec<RiverSpline>,
    /// Lakes and ponds in world XZ, carved into every chunk they reach.
    pub lakes: Vec<Lake>,
    /// Continuous world-space path/road splines graded & splatted across chunks.
    pub roads: Vec<PathSpline>,
    /// Standalone world-space grading pads.
    pub extra_pads: Vec<BuildingPad>,
    /// Architectural structures placed in world space.
    pub structures: Vec<WorldStructure>,
    /// Reusable organic & geological prop archetypes.
    pub archetypes: Vec<WorldPropArchetype>,
    /// Explicit hero props seated onto the stitched world.
    pub hero_props: Vec<WorldHeroProp>,
    /// Seeded biome scatter rules evaluated per chunk.
    pub scatter_rules: Vec<BiomeScatterRule>,
    /// Density-driven scatter placed per chunk with [`Self::seed`]. Every layer's
    /// `species` is the key of one of [`Self::archetypes`].
    pub strata: Vec<ScatterStratum>,
    /// Ground the strata keep clear beside pads, roads, rivers and the structures'
    /// own exclusions.
    pub scatter_clearings: Vec<ScatterClearing>,
    /// Default runtime streaming load distance in metres, from the origin to the
    /// nearest point of a chunk's square.
    pub stream_load_distance: f32,
    /// Default runtime streaming unload distance in metres, measured the same way
    /// (`>= load * 1.12`).
    pub stream_unload_distance: f32,
    /// Metres between the samples of each chunk's water field
    /// ([`GeneratedWorld::water`]), which divides [`Self::chunk_size`]. Half
    /// a metre resolves the water parting round a rock a metre across; a
    /// world of wide slow rivers takes a metre and a quarter of the bytes.
    pub water_cell: f64,
}

impl WorldSpec {
    /// Start a new world specification with sensible streaming defaults derived from `chunk_size`.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "finite metre distances fit easily in f32"
    )]
    pub fn new(id: impl Into<String>, seed: u64, chunk_size: f64, biome: WorldBiome) -> Self {
        let load = (chunk_size * 2.25).max(80.0) as f32;
        let unload = load * 1.22;
        Self {
            id: id.into(),
            seed,
            chunk_size,
            chunks: BTreeSet::new(),
            biome,
            terrain: WorldTerrainConfig::default(),
            rivers: Vec::new(),
            lakes: Vec::new(),
            roads: Vec::new(),
            extra_pads: Vec::new(),
            structures: Vec::new(),
            archetypes: Vec::new(),
            hero_props: Vec::new(),
            scatter_rules: Vec::new(),
            strata: Vec::new(),
            scatter_clearings: Vec::new(),
            stream_load_distance: load,
            stream_unload_distance: unload,
            water_cell: 0.5,
        }
    }

    /// Populate all integer chunk coordinates in `x_range × z_range`.
    #[must_use]
    pub fn with_rect_chunks(
        mut self,
        x_range: RangeInclusive<i32>,
        z_range: RangeInclusive<i32>,
    ) -> Self {
        for cz in z_range {
            for cx in x_range.clone() {
                self.chunks.insert([cx, cz]);
            }
        }
        self
    }

    /// Insert a single chunk coordinate `[cx, cz]`.
    #[must_use]
    pub fn with_chunk(mut self, coords: [i32; 2]) -> Self {
        self.chunks.insert(coords);
        self
    }

    /// Configure terrain resolution and relief overrides.
    #[must_use]
    pub fn with_terrain_config(mut self, terrain: WorldTerrainConfig) -> Self {
        self.terrain = terrain;
        self
    }

    /// Configure runtime streaming `(load_distance, unload_distance)` radii in metres.
    #[must_use]
    pub const fn with_stream_distances(mut self, load: f32, unload: f32) -> Self {
        self.stream_load_distance = load;
        self.stream_unload_distance = unload;
        self
    }

    /// Add a [`Lake`]: every chunk it reaches is carved for it and draws its
    /// share of the surface, strata treat its shore as a river's, and no rule
    /// places a prop in it.
    #[must_use]
    pub fn with_lake(mut self, lake: Lake) -> Self {
        self.lakes.push(lake);
        self
    }

    /// Add a continuous world-space [`RiverSpline`].
    #[must_use]
    pub fn with_river(mut self, river: RiverSpline) -> Self {
        self.rivers.push(river);
        self
    }

    /// Sample each chunk's water field every `cell` metres; see
    /// [`Self::water_cell`].
    #[must_use]
    pub const fn with_water_cell(mut self, cell: f64) -> Self {
        self.water_cell = cell;
        self
    }

    /// Add a continuous world-space [`PathSpline`].
    #[must_use]
    pub fn with_road(mut self, road: PathSpline) -> Self {
        self.roads.push(road);
        self
    }

    /// Add a standalone world-space [`BuildingPad`].
    #[must_use]
    pub fn with_pad(mut self, pad: BuildingPad) -> Self {
        self.extra_pads.push(pad);
        self
    }

    /// Place an architectural [`WorldStructure`].
    #[must_use]
    pub fn with_structure(mut self, structure: WorldStructure) -> Self {
        self.structures.push(structure);
        self
    }

    /// Register a reusable [`WorldPropArchetype`].
    #[must_use]
    pub fn with_archetype(mut self, archetype: WorldPropArchetype) -> Self {
        self.archetypes.push(archetype);
        self
    }

    /// Place a hero prop at an explicit world coordinate.
    #[must_use]
    pub fn with_hero_prop(mut self, hero: WorldHeroProp) -> Self {
        self.hero_props.push(hero);
        self
    }

    /// Add a seeded [`BiomeScatterRule`].
    #[must_use]
    pub fn with_scatter(mut self, rule: BiomeScatterRule) -> Self {
        self.scatter_rules.push(rule);
        self
    }

    /// Add a [`ScatterStratum`], whose points go to each chunk's scatter file and
    /// not to [`ChunkManifest::props`].
    ///
    /// A [`BiomeScatterRule`] makes a placement a plant, which suits a few dozen
    /// a chunk. A stratum suits a forest floor: its layers follow the ground by
    /// density, and a point costs 16 bytes in the cooked file. Each layer's
    /// `species` names a [`WorldPropArchetype`] by its key.
    #[must_use]
    pub fn with_stratum(mut self, stratum: ScatterStratum) -> Self {
        self.strata.push(stratum);
        self
    }

    /// Keep the strata off a box of ground in world XZ.
    ///
    /// A pad, a road and a river are clear already, and so is a structure's
    /// [`WorldStructure::with_scatter_exclusion`]. This is for ground a structure
    /// stands on without grading it: a fenced yard, a market's trodden earth. The
    /// seeded [`BiomeScatterRule`]s do not read it.
    #[must_use]
    pub fn with_scatter_clearing(mut self, clearing: ScatterClearing) -> Self {
        self.scatter_clearings.push(clearing);
        self
    }
}

/// Generated multi-chunk world ready for offline cooking (`ashlar-content`) or direct composition.
#[derive(Clone, Debug)]
pub struct GeneratedWorld {
    /// Serializable world manifest referencing logical keys (rewritten to `.ashlar` paths on cook).
    pub manifest: WorldManifest,
    /// Stitched terrain [`Prop`] per chunk `[cx, cz]`.
    pub terrain_chunks: BTreeMap<[i32; 2], Prop>,
    /// Deduplicated catalog of generated organic/geological [`Prop`]s keyed by archetype key.
    pub prop_catalog: BTreeMap<String, Prop>,
    /// Resolved [`TerrainSpec`] per chunk for exact height/normal queries.
    pub chunk_specs: BTreeMap<[i32; 2], TerrainSpec>,
    /// The strata of the [`WorldSpec`], which [`Self::scatter`] was placed from.
    pub scatter_strata: Vec<ScatterStratum>,
    /// What [`TerrainSpec::place_scatter`] placed on each chunk with the world's
    /// seed: one [`PlacedLayer`] for each layer of [`Self::scatter_strata`], in
    /// order. Empty for a world without strata.
    pub scatter: BTreeMap<[i32; 2], Vec<PlacedLayer>>,
    /// One entry for each rule planted with [`BiomeScatterRule::as_stratum`],
    /// in rule order. Their strata follow the spec's in [`Self::scatter_strata`].
    pub plantings: Vec<RulePlanting>,
    /// The water field of each chunk a river or a lake crosses: which way
    /// its water runs, where it breaks white and where its edge is. A chunk
    /// with no water has none, and a world with no water has an empty map.
    pub water: BTreeMap<[i32; 2], WaterField>,
}

impl GeneratedWorld {
    /// Serialize [`Self::manifest`] as pretty-printed RON.
    ///
    /// # Errors
    ///
    /// Returns [`WorldError::Ron`] if serialization fails.
    pub fn manifest_ron(&self) -> Result<String, WorldError> {
        ron::ser::to_string_pretty(&self.manifest, ron::ser::PrettyConfig::default())
            .map_err(|e| WorldError::Ron(e.to_string()))
    }

    /// Sample exact stitched world terrain height at continuous world `(wx, wz)` metres.
    #[must_use]
    pub fn sample_height(&self, wx: f64, wz: f64) -> f64 {
        let coords = owning_chunk(&self.manifest_coords(), self.manifest.chunk_size, wx, wz);
        if let Some(spec) = self.chunk_specs.get(&coords) {
            let lx = wx - f64::from(coords[0]) * self.manifest.chunk_size;
            let lz = wz - f64::from(coords[1]) * self.manifest.chunk_size;
            spec.sample_height(lx, lz)
        } else {
            0.0
        }
    }

    /// The cooked scatter file of chunk `coords`, or `None` for a chunk that is
    /// not in the world or a world without strata.
    ///
    /// The chunks of a world tile: a point is in exactly one chunk's file, and
    /// [`ScatterFile::id`] names it the same whichever chunk that is.
    ///
    /// # Errors
    ///
    /// Returns [`WorldError::Validation`] when [`Self::scatter`] does not hold the
    /// layers of [`Self::scatter_strata`], which only a world edited after
    /// [`generate_world`] does.
    pub fn scatter_file(&self, coords: [i32; 2]) -> Result<Option<ScatterFile>, WorldError> {
        let (Some(placed), Some(spec)) = (self.scatter.get(&coords), self.chunk_specs.get(&coords))
        else {
            return Ok(None);
        };
        Ok(Some(spec.scatter_file(&self.scatter_strata, placed)?))
    }

    fn manifest_coords(&self) -> BTreeSet<[i32; 2]> {
        self.manifest.chunks.iter().map(|c| c.coords).collect()
    }

    /// Compose all placed structures into a single [`Building`] and gather all terrain chunks
    /// and placed props into `Vec<(Prop, Pose, f64)>` for [`ashlar::MeshedBuilding::with_props`].
    ///
    /// # Errors
    ///
    /// Returns [`WorldError::MissingStructureBuilding`] if a placed structure's `asset_key` is
    /// absent from `buildings`, or [`WorldError::Validation`] if the composed recipe fails validation.
    pub fn compose_scene(
        &self,
        buildings: &BTreeMap<String, Building>,
    ) -> Result<(Building, Vec<(Prop, Pose, f64)>), WorldError> {
        let mut entries: Vec<(String, Building, Pose)> = Vec::new();
        for chunk in &self.manifest.chunks {
            for s in &chunk.structures {
                let bldg = buildings
                    .get(&s.asset)
                    .ok_or_else(|| WorldError::MissingStructureBuilding(s.asset.clone()))?;
                entries.push((s.id.clone(), bldg.clone(), s.pose()));
            }
        }

        let composed_building = compose_world_buildings(&self.manifest.id, entries)?;

        let mut props_out: Vec<(Prop, Pose, f64)> = Vec::new();
        for chunk in &self.manifest.chunks {
            if let Some(terrain_prop) = self.terrain_chunks.get(&chunk.coords) {
                props_out.push((
                    terrain_prop.clone(),
                    Pose::at(chunk.terrain_translation),
                    1.0,
                ));
            }
            for p in &chunk.props {
                let prop = self
                    .prop_catalog
                    .get(&p.asset)
                    .ok_or_else(|| WorldError::UnknownArchetype(p.asset.clone()))?;
                props_out.push((prop.clone(), p.pose(), p.scale));
            }
        }

        Ok((composed_building, props_out))
    }
}

/// Parse and validate a [`WorldManifest`] from RON text.
///
/// # Errors
///
/// Returns [`WorldError::Ron`] on syntax error or [`WorldError::Validation`] if validation fails.
pub fn parse_manifest_ron(text: &str) -> Result<WorldManifest, WorldError> {
    let manifest: WorldManifest =
        ron::from_str(text).map_err(|e| WorldError::Ron(e.to_string()))?;
    manifest.validate()?;
    Ok(manifest)
}

/// Generate a stitched multi-chunk [`GeneratedWorld`] from `spec`.
///
/// # Errors
///
/// Returns [`WorldError`] if `spec.chunks` is empty, an archetype key is unknown, or any
/// terrain/organic prop or manifest fails validation.
#[allow(
    clippy::too_many_lines,
    reason = "orchestrates pad resolution, cross-chunk terrain synthesis, shoreline/biome scatter, and manifest assembly"
)]
pub fn generate_world(spec: &WorldSpec) -> Result<GeneratedWorld, WorldError> {
    if spec.chunks.is_empty() {
        return Err(WorldError::EmptyChunks(spec.id.clone()));
    }
    if !spec.chunk_size.is_finite() || spec.chunk_size <= 4.0 {
        return Err(ValidationError {
            path: "world.chunk_size".into(),
            reason: "must be finite and > 4.0 m".into(),
        }
        .into());
    }

    let water_side = spec.chunk_size / spec.water_cell;
    if !(spec.water_cell.is_finite()
        && spec.water_cell > 0.0
        && water_side <= f64::from(ashlar::water::MAX_SIDE - 1))
    {
        return Err(ValidationError {
            path: "world.water_cell".into(),
            reason: format!(
                "must be finite, > 0 and at least 1 / {} of the chunk size",
                ashlar::water::MAX_SIDE - 1
            ),
        }
        .into());
    }

    // 1. Build deduplicated archetype catalog first so invalid specs fail early.
    let mut archetype_defs: BTreeMap<String, &WorldPropArchetype> = BTreeMap::new();
    let mut prop_catalog: BTreeMap<String, Prop> = BTreeMap::new();
    // A river's sheer falls bring their rock with them.
    let fall_archetypes = falls::archetypes(spec);
    for arch in spec.archetypes.iter().chain(&fall_archetypes) {
        if archetype_defs.insert(arch.key.clone(), arch).is_some() {
            return Err(ValidationError {
                path: format!("world.archetypes({})", arch.key),
                reason: "duplicate world prop archetype key".into(),
            }
            .into());
        }
        prop_catalog.insert(arch.key.clone(), arch.source.build()?);
        if let Some([radius, margin]) = arch.ground_clearing
            && !(radius.is_finite() && radius >= 0.0 && margin.is_finite() && margin >= 0.0)
        {
            return Err(ValidationError {
                path: format!("world.archetypes({}).ground_clearing", arch.key),
                reason: "radius and margin must be finite and >= 0".into(),
            }
            .into());
        }
    }
    // The strata see these among clearings of the world's own making, and
    // each chunk only those that reach it: check the author's here, under
    // the author's index.
    for (c, clearing) in spec.scatter_clearings.iter().enumerate() {
        clearing.validate(&format!("world.scatter_clearings[{c}]"))?;
    }
    for hero in &spec.hero_props {
        if !archetype_defs.contains_key(&hero.archetype_key) {
            return Err(WorldError::UnknownArchetype(hero.archetype_key.clone()));
        }
    }
    for (at, rule) in spec.scatter_rules.iter().enumerate() {
        if let Some(stratum) = &rule.stratum {
            let path = format!("world.scatter_rules({}).stratum", rule.id_prefix);
            let fail = |reason: &str| ValidationError {
                path: path.clone(),
                reason: reason.into(),
            };
            if stratum.id.is_empty() || !(stratum.footprint.is_finite() && stratum.footprint > 0.0)
            {
                return Err(fail("needs an id and a finite, positive footprint").into());
            }
            let shared = spec.strata.iter().any(|other| other.id == stratum.id)
                || spec.scatter_rules[..at]
                    .iter()
                    .any(|other| other.stratum.as_ref().is_some_and(|s| s.id == stratum.id));
            if shared {
                return Err(fail("has the id of another stratum of the world").into());
            }
            // A scatter file holds a scale as a share of this range.
            let [small, large] = rule.scale_range;
            if !(small.is_finite() && large.is_finite() && small > 0.0 && small <= large) {
                return Err(ValidationError {
                    path: format!("world.scatter_rules({}).scale_range", rule.id_prefix),
                    reason: "a rule planted as a stratum needs a scale range that is finite, > 0 and not reversed".into(),
                }
                .into());
            }
        }
        if rule.archetypes.is_empty() {
            return Err(ValidationError {
                path: format!("world.scatter_rules({})", rule.id_prefix),
                reason: "must list at least one archetype".into(),
            }
            .into());
        }
        for key in &rule.archetypes {
            if !archetype_defs.contains_key(key) {
                return Err(WorldError::UnknownArchetype(key.clone()));
            }
        }
    }

    // A stratum's species is cooked as a prop, so it has to be one the catalog holds.
    for (s, stratum) in spec.strata.iter().enumerate() {
        for (l, layer) in stratum.layers.iter().enumerate() {
            if !archetype_defs.contains_key(&layer.species) {
                return Err(ValidationError {
                    path: format!("world.strata[{s}].layers[{l}].species"),
                    reason: format!("unknown world prop archetype key {:?}", layer.species),
                }
                .into());
            }
        }
    }

    // 2. Construct an unpadded probe TerrainSpec at [0, 0] (with identical chunk_size & seed!)
    // so StructurePad::auto samples exact natural world height before pad grading.
    let probe_spec = configure_chunk_spec(spec, [0, 0], [false; 4], &[]);

    // 3. Resolve all world-space BuildingPads across structures + standalone extra_pads.
    let mut world_pads: Vec<BuildingPad> = spec.extra_pads.clone();
    let mut resolved_structure_elevs: Vec<f64> = Vec::with_capacity(spec.structures.len());
    for st in &spec.structures {
        let base_elev = if let Some(pad) = &st.pad {
            let cx = st.world_xz[0] + pad.center_offset_xz[0];
            let cz = st.world_xz[1] + pad.center_offset_xz[1];
            let elev = pad
                .elevation
                .unwrap_or_else(|| probe_spec.sample_height(cx, cz));
            world_pads.push(BuildingPad::new(
                [cx, cz],
                pad.half_extents_xz,
                elev,
                pad.blend_margin,
            ));
            elev
        } else {
            probe_spec.sample_height(st.world_xz[0], st.world_xz[1])
        };
        for extra in &st.extra_pads {
            world_pads.push(*extra);
        }
        resolved_structure_elevs.push(base_elev);
    }

    // 4. Generate stitched per-chunk TerrainSpecs and terrain Props, sharing a single
    // horizontal skirt floor datum across the entire world so outer-perimeter cliff skirts
    // meet flush without vertical steps at chunk boundaries.
    // Skirt edge convention in `ashlar-terrain`: `[-Z (south), +Z (north), -X (west), +X (east)]`.
    let mut chunk_specs: BTreeMap<[i32; 2], TerrainSpec> = BTreeMap::new();
    let mut world_min_h = f64::INFINITY;
    // At least 3 m unless the world says how deep its skirts go: a world
    // set inside a building, a garden in a hull, keeps them shallow.
    let mut max_skirt_depth = spec.terrain.skirt_depth.unwrap_or(3.0);
    let half = spec.chunk_size * 0.5;
    for &[cx, cz] in &spec.chunks {
        let skirt_edges = [
            !spec.chunks.contains(&[cx, cz - 1]),
            !spec.chunks.contains(&[cx, cz + 1]),
            !spec.chunks.contains(&[cx - 1, cz]),
            !spec.chunks.contains(&[cx + 1, cz]),
        ];
        let c_spec = configure_chunk_spec(spec, [cx, cz], skirt_edges, &world_pads);
        max_skirt_depth = max_skirt_depth.max(c_spec.skirt_depth);
        let probe_steps = 16_u32;
        for iz in 0..=probe_steps {
            let lz = -half + (f64::from(iz) / f64::from(probe_steps)) * spec.chunk_size;
            for ix in 0..=probe_steps {
                let lx = -half + (f64::from(ix) / f64::from(probe_steps)) * spec.chunk_size;
                world_min_h = world_min_h.min(c_spec.sample_height(lx, lz));
            }
        }
        chunk_specs.insert([cx, cz], c_spec);
    }
    let shared_skirt_floor_y = if world_min_h.is_finite() {
        world_min_h - max_skirt_depth
    } else {
        -max_skirt_depth
    };

    let mut terrain_chunks: BTreeMap<[i32; 2], Prop> = BTreeMap::new();
    for (&coords, c_spec) in &mut chunk_specs {
        c_spec.skirt_floor_y = Some(shared_skirt_floor_y);
        let prop = generate_terrain(c_spec)?;
        terrain_chunks.insert(coords, prop);
    }

    // Pre-resample rivers and roads in world XZ for fast, exact scatter clearance & shoreline seating.
    let prepared_rivers: Vec<RiverCourse<'_>> = spec
        .rivers
        .iter()
        .filter(|r| r.points.len() >= 2)
        .map(RiverCourse::new)
        .collect();
    let prepared_roads: Vec<PreparedCorridor> = spec
        .roads
        .iter()
        .filter(|p| p.points.len() >= 2)
        .map(PreparedCorridor::from_road)
        .collect();

    // 5. Partition structures and hero props into their owning chunk manifests.
    let mut structures_by_chunk: BTreeMap<[i32; 2], Vec<PlacedWorldAsset>> = BTreeMap::new();
    let mut props_by_chunk: BTreeMap<[i32; 2], Vec<PlacedWorldAsset>> = BTreeMap::new();

    for (st, &base_elev) in spec.structures.iter().zip(&resolved_structure_elevs) {
        let coords = owning_chunk(
            &spec.chunks,
            spec.chunk_size,
            st.world_xz[0],
            st.world_xz[1],
        );
        let anchor_y = if let Some(fixed_y) = st.fixed_elevation {
            fixed_y + st.elevation_offset
        } else if st.pad.is_some() {
            base_elev + st.elevation_offset
        } else if let Some(c_spec) = chunk_specs.get(&coords) {
            let lx = st.world_xz[0] - f64::from(coords[0]) * spec.chunk_size;
            let lz = st.world_xz[1] - f64::from(coords[1]) * spec.chunk_size;
            c_spec.sample_height(lx, lz) + st.elevation_offset
        } else {
            base_elev + st.elevation_offset
        };

        let anchor_pose = Pose::at([st.world_xz[0], anchor_y, st.world_xz[1]])
            .rotated(DQuat::from_rotation_y(st.yaw));
        let world_origin = anchor_pose.transform_point(DVec3::from_array(st.local_origin_offset));
        let final_pose = Pose {
            translation: world_origin,
            rotation: anchor_pose.rotation,
        };
        structures_by_chunk
            .entry(coords)
            .or_default()
            .push(PlacedWorldAsset::from_pose(
                &st.id,
                &st.asset_key,
                final_pose,
                1.0,
            ));
    }

    for hero in &spec.hero_props {
        let coords = owning_chunk(
            &spec.chunks,
            spec.chunk_size,
            hero.world_xz[0],
            hero.world_xz[1],
        );
        let arch = archetype_defs[&hero.archetype_key];
        let mut pose = seat_world_prop(
            &chunk_specs[&coords],
            coords,
            spec.chunk_size,
            hero.world_xz,
            hero.yaw,
            hero.scale,
            arch,
            &prepared_rivers,
        );
        if arch.settle
            && let Some(prop) = prop_catalog.get(&hero.archetype_key)
        {
            let bed = |at: DVec2| {
                let coords = owning_chunk(&spec.chunks, spec.chunk_size, at.x, at.y);
                chunk_specs.get(&coords).map_or(f64::MAX, |chunk| {
                    chunk.sample_height(
                        at.x - f64::from(coords[0]) * spec.chunk_size,
                        at.y - f64::from(coords[1]) * spec.chunk_size,
                    )
                })
            };
            let water = chunk_specs[&coords].water_height(
                hero.world_xz[0] - f64::from(coords[0]) * spec.chunk_size,
                hero.world_xz[1] - f64::from(coords[1]) * spec.chunk_size,
            );
            if let Some(water) = water {
                // In water it is raised or lowered until the water closes
                // round it, and goes down toward a deeper bed by no more
                // than a third of what then stands out.
                pose.translation.y -= falls::hang(prop, &pose, hero.scale, 0.85, |_| water);
                let top = pose.translation.y + prop.bounds[1].y * hero.scale;
                let over = falls::hang(prop, &pose, hero.scale, 0.6, bed);
                pose.translation.y -= over.clamp(0.0, (top - water).max(0.0) / 3.0);
            } else {
                pose.translation.y -= falls::hang(prop, &pose, hero.scale, 0.6, bed).max(0.0);
            }
        }
        props_by_chunk
            .entry(coords)
            .or_default()
            .push(PlacedWorldAsset::from_pose(
                &hero.id,
                &hero.archetype_key,
                pose,
                hero.scale,
            ));
    }

    // The rock round each sheer fall, posed by the fall and not seated by
    // the ground's slope, which at a cliff's edge would tip it over.
    let ground = |at: DVec2| {
        let coords = owning_chunk(&spec.chunks, spec.chunk_size, at.x, at.y);
        chunk_specs[&coords].sample_height(
            at.x - f64::from(coords[0]) * spec.chunk_size,
            at.y - f64::from(coords[1]) * spec.chunk_size,
        )
    };
    // What a rock at a fall may hang over: the ground, or the water on it.
    let wet = |at: DVec2| {
        let coords = owning_chunk(&spec.chunks, spec.chunk_size, at.x, at.y);
        let bed = ground(at);
        chunk_specs[&coords]
            .water_height(
                at.x - f64::from(coords[0]) * spec.chunk_size,
                at.y - f64::from(coords[1]) * spec.chunk_size,
            )
            .map_or(bed, |water| water.max(bed))
    };
    for (xz, rock) in falls::placements(spec, |key| prop_catalog.get(key), ground, wet) {
        let coords = owning_chunk(&spec.chunks, spec.chunk_size, xz[0], xz[1]);
        props_by_chunk.entry(coords).or_default().push(rock);
    }

    // 6. Evaluate seeded BiomeScatterRules per chunk.
    // What each rule planted as a stratum placed on each chunk.
    let mut planted: BTreeMap<(usize, [i32; 2]), Vec<PlacedWorldAsset>> = BTreeMap::new();
    for (&coords, c_spec) in &chunk_specs {
        let out_props = props_by_chunk.entry(coords).or_default();
        for (rule_idx, rule) in spec.scatter_rules.iter().enumerate() {
            let scattered = sample_chunk_biome_scatter(
                spec,
                c_spec,
                coords,
                rule,
                rule.stream.unwrap_or(rule_idx as u64),
                &archetype_defs,
                &world_pads,
                &prepared_roads,
                &prepared_rivers,
            );
            if rule.stratum.is_some() {
                planted.insert((rule_idx, coords), scattered);
            } else {
                out_props.extend(scattered);
            }
        }
    }

    // Place the strata on each chunk with the world's seed, so the chunks tile.
    let mut scatter: BTreeMap<[i32; 2], Vec<PlacedLayer>> = BTreeMap::new();
    let mut scatter_species: BTreeMap<String, String> = BTreeMap::new();
    let mut scatter_strata = spec.strata.clone();
    let mut plantings = Vec::new();
    if !spec.strata.is_empty() || !planted.is_empty() {
        let feet = props_by_chunk.values().chain(planted.values()).flatten();
        let clearings = strata_clearings(spec, &archetype_defs, feet);
        let half = 0.5 * spec.chunk_size;
        for (&coords, c_spec) in &mut chunk_specs {
            // A chunk keeps the clearings that reach its square, and no others:
            // a world of forests has a clearing a tree.
            let centre = [
                f64::from(coords[0]) * spec.chunk_size,
                f64::from(coords[1]) * spec.chunk_size,
            ];
            c_spec.scatter_clearings = clearings
                .iter()
                .filter(|clearing| {
                    let dx = ((clearing.center_xz[0] - centre[0]).abs() - half).max(0.0);
                    let dz = ((clearing.center_xz[1] - centre[1]).abs() - half).max(0.0);
                    dx.hypot(dz) < clearing.reach()
                })
                .copied()
                .collect();
            let placed = c_spec
                .place_scatter(&spec.strata, spec.seed)
                .map_err(|err| ValidationError {
                    path: format!("world.{}", err.path),
                    reason: err.reason,
                })?;
            scatter.insert(coords, placed);
        }
        for (rule_idx, rule) in spec.scatter_rules.iter().enumerate() {
            let Some(stratum) = &rule.stratum else {
                continue;
            };
            let mut planting = RulePlanting {
                stratum: stratum.id.clone(),
                planted: 0,
                moved: 0,
                furthest: 0.0,
                dropped: 0,
            };
            // The cells the rule has planted, over every chunk: a cell names
            // one plant, whichever chunks it lies across.
            let mut taken = BTreeSet::new();
            for (&coords, layers) in &mut scatter {
                let placed = planted.remove(&(rule_idx, coords)).unwrap_or_default();
                layers.extend(plant_rule(
                    rule,
                    stratum,
                    (coords, spec.chunk_size),
                    &placed,
                    &mut taken,
                    &mut planting,
                ));
            }
            let mut planted_as = ScatterStratum::new(stratum.id.clone(), stratum.footprint);
            for key in &rule.archetypes {
                planted_as = planted_as.with_layer(
                    ScatterLayer::new(key.clone(), key.clone(), ScatterDensity::new(0.0))
                        .with_scale_range(rule.scale_range),
                );
            }
            scatter_strata.push(planted_as);
            plantings.push(planting);
        }
        for layer in scatter_strata.iter().flat_map(|stratum| &stratum.layers) {
            scatter_species.insert(layer.species.clone(), layer.species.clone());
        }
    }

    // 7. Assemble and validate WorldManifest.
    let (eff_load, eff_unload) = {
        let load = spec.stream_load_distance.max(1.0);
        let unload = spec
            .stream_unload_distance
            .max(load * MIN_STREAM_HYSTERESIS);
        (load, unload)
    };

    let water: BTreeMap<[i32; 2], WaterField> = chunk_specs
        .iter()
        .filter_map(|(&coords, c_spec)| Some((coords, c_spec.water_field(spec.water_cell)?)))
        .collect();

    let mut chunks_manifest = Vec::with_capacity(spec.chunks.len());
    for &[cx, cz] in &spec.chunks {
        let center_xz = [
            f64::from(cx) * spec.chunk_size,
            f64::from(cz) * spec.chunk_size,
        ];
        chunks_manifest.push(ChunkManifest {
            coords: [cx, cz],
            center_xz,
            terrain_asset: format!("terrain_{cx}_{cz}"),
            terrain_translation: [center_xz[0], 0.0, center_xz[1]],
            structures: structures_by_chunk.remove(&[cx, cz]).unwrap_or_default(),
            props: props_by_chunk.remove(&[cx, cz]).unwrap_or_default(),
            scatter_asset: scatter
                .contains_key(&[cx, cz])
                .then(|| format!("scatter_{cx}_{cz}")),
            water_asset: water
                .contains_key(&[cx, cz])
                .then(|| format!("water_{cx}_{cz}")),
        });
    }

    let manifest = WorldManifest {
        version: WORLD_MANIFEST_VERSION,
        id: spec.id.clone(),
        chunk_size: spec.chunk_size,
        stream_load_distance: eff_load,
        stream_unload_distance: eff_unload,
        chunks: chunks_manifest,
        scatter_species,
    };
    manifest.validate()?;

    Ok(GeneratedWorld {
        manifest,
        terrain_chunks,
        prop_catalog,
        chunk_specs,
        scatter_strata,
        scatter,
        plantings,
        water,
    })
}

/// The layers of one chunk for a rule planted as a stratum: a layer for each
/// of the rule's archetypes, holding the rule's placements on the chunk as
/// points, each in the middle 80 % of its cell and in rank order.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a lattice cell of a finite world position, and 32 bits of a hash"
)]
fn plant_rule(
    rule: &BiomeScatterRule,
    stratum: &RuleStratum,
    (coords, chunk_size): ([i32; 2], f64),
    placed: &[PlacedWorldAsset],
    taken: &mut BTreeSet<[i64; 2]>,
    planting: &mut RulePlanting,
) -> Vec<PlacedLayer> {
    let footprint = stratum.footprint;
    let centre = DVec2::new(
        f64::from(coords[0]) * chunk_size,
        f64::from(coords[1]) * chunk_size,
    );
    // The chunk's own square, by the two numbers `place_scatter` takes it from.
    let low = (DVec2::new(f64::from(coords[0]), f64::from(coords[1])) - 0.5) * chunk_size;
    let high = (DVec2::new(f64::from(coords[0]), f64::from(coords[1])) + 0.5) * chunk_size;
    let name = ashlar::scatter::stratum_hash(&stratum.id);
    let mut layers: Vec<PlacedLayer> = rule
        .archetypes
        .iter()
        .map(|key| PlacedLayer {
            stratum: stratum.id.clone(),
            layer: key.clone(),
            species: key.clone(),
            points: Vec::new(),
        })
        .collect();
    for prop in placed {
        let Some(layer) = layers.iter_mut().find(|layer| layer.species == prop.asset) else {
            continue;
        };
        let at = DVec2::new(prop.translation[0], prop.translation[2]);
        let cell = (at / footprint).floor();
        let key = [cell.x as i64, cell.y as i64];
        // A plant stands in the middle 80 % of its cell and in its own chunk.
        // Where a border cuts a cell so that the chunk has only the cell's
        // outer tenth, the chunk has no room in it; and a cell two chunks
        // share holds one plant, the first chunk's.
        let room = (
            ((cell + 0.1) * footprint).max(low),
            ((cell + 0.9) * footprint).min(high),
        );
        if room.0.cmpgt(room.1).any() || !taken.insert(key) {
            planting.dropped += 1;
            continue;
        }
        let held = at.clamp(room.0, room.1);
        let moved = held.distance(at);
        if moved > 0.0 {
            planting.moved += 1;
            planting.furthest = planting.furthest.max(moved);
        }
        planting.planted += 1;
        let rotation = DQuat::from_array(prop.rotation).normalize();
        let ahead = rotation * DVec3::X;
        // Two draws from the cell and the stratum, the same on every run.
        let draw = |salt: u64| {
            let mut h = name
                ^ key[0].cast_unsigned().wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ key[1].cast_unsigned().wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ salt;
            h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            h ^ (h >> 31)
        };
        let local = held - centre;
        layer.points.push(ScatterPoint {
            position: [local.x, prop.translation[1], local.y],
            yaw: (-ahead.z).atan2(ahead.x).rem_euclid(std::f64::consts::TAU),
            scale: prop.scale.clamp(rule.scale_range[0], rule.scale_range[1]),
            rank: (draw(1) >> 11) as f64 / (1_u64 << 53) as f64,
            seed: (draw(2) >> 32) as u32,
            cell: key,
            normal: (rotation * DVec3::Y).to_array(),
        });
    }
    for layer in &mut layers {
        layer
            .points
            .sort_by(|a, b| a.rank.total_cmp(&b.rank).then(a.cell.cmp(&b.cell)));
    }
    layers
}

/// Everything the strata keep clear of besides pads, roads and rivers: the
/// world's own clearings, each structure's scatter exclusion, and the foot of
/// every placed prop whose archetype asks for one.
fn strata_clearings<'a>(
    spec: &WorldSpec,
    archetypes: &BTreeMap<String, &WorldPropArchetype>,
    props: impl Iterator<Item = &'a PlacedWorldAsset>,
) -> Vec<ScatterClearing> {
    let mut clearings = spec.scatter_clearings.clone();
    for st in &spec.structures {
        let [hx, hz] = st.scatter_exclusion_xz;
        if hx > 0.0 && hz > 0.0 {
            clearings.push(ScatterClearing::new(st.world_xz, [hx, hz]).with_yaw(st.yaw));
        }
    }
    for prop in props {
        let Some([radius, margin]) = archetypes
            .get(&prop.asset)
            .and_then(|arch| arch.ground_clearing)
        else {
            continue;
        };
        clearings.push(
            ScatterClearing::round(
                [prop.translation[0], prop.translation[2]],
                radius * prop.scale,
            )
            .with_margin(margin * prop.scale)
            // Half the margin, so the patch is no compass's circle and grass
            // comes back in lobes toward the foot.
            .with_ragged(0.5 * margin * prop.scale),
        );
    }
    clearings
}

fn configure_chunk_spec(
    world: &WorldSpec,
    coords: [i32; 2],
    skirt_edges: [bool; 4],
    pads: &[BuildingPad],
) -> TerrainSpec {
    let chunk_id = format!("{}:chunk:{}:{}", world.id, coords[0], coords[1]);
    let mut spec = world
        .biome
        .base_spec(chunk_id, world.seed)
        .with_chunk_coords(coords)
        .with_skirt_edges(skirt_edges);
    spec.size_xz = [world.chunk_size, world.chunk_size];
    spec.grid_resolution = world.terrain.grid_resolution;
    if let Some(v) = world.terrain.height_amplitude {
        spec.height_amplitude = v;
    }
    if let Some(v) = world.terrain.ridge_strength {
        spec.ridge_strength = v;
    }
    if let Some(v) = world.terrain.terrace_strength {
        spec.terrace_strength = v;
    }
    if let Some(v) = world.terrain.skirt_depth {
        spec.skirt_depth = v;
    }
    if let Some(v) = world.terrain.lod_distances {
        spec.lod_distances = v;
    }
    if let Some(mat) = &world.terrain.splat_material {
        spec.splat_material = Some(mat.clone());
    }
    spec.pads = pads.to_vec();
    spec.paths.clone_from(&world.roads);
    spec.rivers.clone_from(&world.rivers);
    spec.lakes.clone_from(&world.lakes);
    spec
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "finite chunk grid indices fit in i32"
)]
fn owning_chunk(chunks: &BTreeSet<[i32; 2]>, chunk_size: f64, wx: f64, wz: f64) -> [i32; 2] {
    let cx = ((wx + 0.5 * chunk_size) / chunk_size).floor() as i32;
    let cz = ((wz + 0.5 * chunk_size) / chunk_size).floor() as i32;
    if chunks.contains(&[cx, cz]) {
        return [cx, cz];
    }
    chunks
        .iter()
        .copied()
        .min_by(|&a, &b| {
            let da = (f64::from(a[0]) * chunk_size - wx).powi(2)
                + (f64::from(a[1]) * chunk_size - wz).powi(2);
            let db = (f64::from(b[0]) * chunk_size - wx).powi(2)
                + (f64::from(b[1]) * chunk_size - wz).powi(2);
            da.total_cmp(&db)
        })
        .unwrap_or([0, 0])
}

/// A road's centreline resampled once, measured with the same functions
/// `ashlar-terrain` grades with, so scatter clearance sees the road that was
/// laid. A river is measured by a [`RiverCourse`], which knows its narrows,
/// its banks and its falls.
struct PreparedCorridor {
    centreline: Vec<DVec2>,
    half_width: f64,
}

impl PreparedCorridor {
    fn from_road(road: &PathSpline) -> Self {
        Self {
            centreline: spline_centreline(&road.points),
            half_width: road.width.max(0.2) * 0.5,
        }
    }

    /// Metres from world `(wx, wz)` to the centreline.
    fn distance(&self, wx: f64, wz: f64) -> f64 {
        closest_on_centreline(&self.centreline, DVec2::new(wx, wz)).distance
    }
}

/// The level of the water nearest world `xz`, a river's or a lake's, by the
/// distance to its edge: `None` for a world with neither.
fn nearest_water_level(rivers: &[RiverCourse<'_>], lakes: &[Lake], xz: [f64; 2]) -> Option<f64> {
    let rivers = rivers
        .iter()
        .map(|river| (river.shore_distance(xz), river.water_level(xz)));
    let lakes = lakes
        .iter()
        .map(|lake| (lake.shore_distance(DVec2::from(xz)), lake.level));
    rivers
        .chain(lakes)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, level)| level)
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal terrain/water seating helper"
)]
fn seat_world_prop(
    chunk_spec: &TerrainSpec,
    coords: [i32; 2],
    chunk_size: f64,
    world_xz: [f64; 2],
    yaw: f64,
    scale: f64,
    arch: &WorldPropArchetype,
    rivers: &[RiverCourse<'_>],
) -> Pose {
    let offset_x = f64::from(coords[0]) * chunk_size;
    let offset_z = f64::from(coords[1]) * chunk_size;
    let lx = world_xz[0] - offset_x;
    let lz = world_xz[1] - offset_z;

    let mut local_pose = chunk_spec.embed_pose(
        lx,
        lz,
        yaw,
        arch.footprint_radius * scale,
        arch.sink * scale,
        arch.slope_align,
    );
    if arch.seat_at_water_surface
        && let Some(water_y) = nearest_water_level(rivers, &chunk_spec.lakes, world_xz)
    {
        let ground_y = chunk_spec.sample_height(lx, lz);
        local_pose.translation.y = ground_y.max(water_y - arch.sink * scale);
    }

    local_pose.translation.x += offset_x;
    local_pose.translation.z += offset_z;
    local_pose
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "deterministic lattice indices and corridor/shoreline filters over finite chunk dimensions"
)]
fn sample_chunk_biome_scatter(
    world: &WorldSpec,
    chunk_spec: &TerrainSpec,
    coords: [i32; 2],
    rule: &BiomeScatterRule,
    rule_idx: u64,
    archetypes: &BTreeMap<String, &WorldPropArchetype>,
    pads: &[BuildingPad],
    roads: &[PreparedCorridor],
    rivers: &[RiverCourse<'_>],
) -> Vec<PlacedWorldAsset> {
    let spacing = rule.spacing.max(0.75);
    let half = world.chunk_size * 0.5 - spacing * 0.35;
    if half <= 0.0 || rule.max_per_chunk == 0 {
        return Vec::new();
    }
    let cols = ((half * 2.0) / spacing).floor().max(1.0) as usize;
    let rows = ((half * 2.0) / spacing).floor().max(1.0) as usize;
    let min_normal_y = rule.max_slope_degrees.clamp(0.0, 89.0).to_radians().cos();
    let offset_x = f64::from(coords[0]) * world.chunk_size;
    let offset_z = f64::from(coords[1]) * world.chunk_size;

    let chunk_salt = ((i64::from(coords[0]) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ ((i64::from(coords[1]) as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    let base_seed = world
        .seed
        .wrapping_add(rule_idx.wrapping_mul(0x94D0_49BB_1331_11EB))
        ^ chunk_salt;

    // Every cell that passes the filters is a candidate with a hashed rank, and the
    // cap keeps the lowest ranks: stopping the row-major scan at the cap instead
    // would fill the south rows of the chunk and leave the north bare.
    let mut candidates: Vec<(f64, ([f64; 2], f64, f64, &String))> = Vec::new();
    for rz in 0..rows {
        for cx in 0..cols {
            let cell_seed = base_seed
                .wrapping_add((rz as u64).wrapping_mul(7919))
                .wrapping_add((cx as u64).wrapping_mul(104_729));
            if scatter_hash(cx as i64, rz as i64, cell_seed) > rule.occupancy.clamp(0.0, 1.0) {
                continue;
            }

            let jx =
                (scatter_hash(cx as i64 + 17, rz as i64 + 31, cell_seed) - 0.5) * spacing * 0.78;
            let jz =
                (scatter_hash(cx as i64 + 53, rz as i64 + 89, cell_seed) - 0.5) * spacing * 0.78;
            let lx = -half + (cx as f64 + 0.5) * ((half * 2.0) / cols as f64) + jx;
            let lz = -half + (rz as f64 + 0.5) * ((half * 2.0) / rows as f64) + jz;
            let wx = lx + offset_x;
            let wz = lz + offset_z;

            // Pad clearance check in world space.
            if pads.iter().any(|pad| {
                let dx = (wx - pad.center_xz[0]).abs()
                    - (pad.half_extents_xz[0] + rule.pad_clearance.max(0.0));
                let dz = (wz - pad.center_xz[1]).abs()
                    - (pad.half_extents_xz[1] + rule.pad_clearance.max(0.0));
                dx < 0.0 && dz < 0.0
            }) {
                continue;
            }

            // Oriented structure footprint clearance (e.g. bridges spanning rivers).
            if world.structures.iter().any(|st| {
                let [hx, hz] = st.scatter_exclusion_xz;
                if hx <= 0.0 || hz <= 0.0 {
                    return false;
                }
                let dx = wx - st.world_xz[0];
                let dz = wz - st.world_xz[1];
                let (sin_y, cos_y) = st.yaw.sin_cos();
                let local_x = (dx * cos_y - dz * sin_y).abs();
                let local_z = (dx * sin_y + dz * cos_y).abs();
                let pad_c = rule.pad_clearance.max(0.0);
                local_x < hx + pad_c && local_z < hz + pad_c
            }) {
                continue;
            }

            // Road clearance check in world space.
            if roads
                .iter()
                .any(|r| r.distance(wx, wz) < r.half_width + rule.road_clearance.max(0.0))
            {
                continue;
            }

            // River channel or littoral shoreline band check.
            if let Some([band_min, band_max]) = rule.shoreline_band {
                if rivers.is_empty() {
                    continue;
                }
                // From the edge the terrain carved: a narrows, a wandering
                // bank and a rock's bay all move it.
                let in_band = rivers.iter().any(|r| {
                    let edge_offset = r.shore_distance([wx, wz]);
                    edge_offset >= band_min && edge_offset <= band_max
                });
                if !in_band {
                    continue;
                }
            } else if rivers
                .iter()
                .any(|r| r.shore_distance([wx, wz]) < rule.river_clearance.max(0.0))
            {
                continue;
            }
            // A lake keeps a rule's props off as a river does. A shoreline
            // band is a river's alone.
            if chunk_spec
                .lakes
                .iter()
                .any(|lake| lake.shore_distance(DVec2::new(wx, wz)) < rule.river_clearance.max(0.0))
            {
                continue;
            }

            let y = chunk_spec.sample_height(lx, lz);
            if y < rule.elevation_range[0] || y > rule.elevation_range[1] {
                continue;
            }
            let n = chunk_spec.sample_normal(lx, lz);
            if n.y < min_normal_y {
                continue;
            }

            let arch_pick = (scatter_hash(cx as i64 + 409, rz as i64 + 521, cell_seed)
                * (rule.archetypes.len() as f64))
                .floor() as usize;
            let arch_key = &rule.archetypes[arch_pick.min(rule.archetypes.len() - 1)];

            let yaw =
                scatter_hash(cx as i64 + 101, rz as i64 + 211, cell_seed) * std::f64::consts::TAU;
            let t_scale = scatter_hash(cx as i64 + 307, rz as i64 + 401, cell_seed);
            let scale = (rule.scale_range[0]
                + (rule.scale_range[1] - rule.scale_range[0]) * t_scale)
                .max(0.05);
            let rank = scatter_hash(cx as i64 + 613, rz as i64 + 727, cell_seed);
            candidates.push((rank, ([wx, wz], yaw, scale, arch_key)));
        }
    }

    thin_to_cap(candidates, rule.max_per_chunk)
        .into_iter()
        .enumerate()
        .map(|(n, (world_xz, yaw, scale, arch_key))| {
            let pose = seat_world_prop(
                chunk_spec,
                coords,
                world.chunk_size,
                world_xz,
                yaw,
                scale,
                archetypes[arch_key],
                rivers,
            );
            let inst_id = format!("{}_{}_{}_{n}", rule.id_prefix, coords[0], coords[1]);
            PlacedWorldAsset::from_pose(inst_id, arch_key, pose, scale)
        })
        .collect()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "53-bit uniform mantissa normalization"
)]
fn scatter_hash(ix: i64, iz: i64, seed: u64) -> f64 {
    let mut h = seed;
    h ^= (ix.cast_unsigned()).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h = h.rotate_left(27).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= (iz.cast_unsigned()).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    ((h >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

#[allow(
    clippy::too_many_lines,
    reason = "carries each part, group, room, mount, thing and instance of every building in turn"
)]
fn compose_world_buildings(
    world_id: &str,
    entries: Vec<(String, Building, Pose)>,
) -> Result<Building, ValidationError> {
    if entries.is_empty() {
        // An uninhabited world still answers a valid empty anchor Building so callers
        // can pass `(building, props)` uniformly to `MeshedBuilding::with_props`.
        let anchor = ashlar::Part::builder("world:anchor")
            .element(ashlar::Element::new(
                "marker",
                ashlar::Geometry::cuboid([0.05, 0.05, 0.05]).placed(Pose::at([0.0, -50.0, 0.0])),
                "stone",
            ))
            .build()?;
        return Building::builder(world_id)
            .part(anchor)
            .material("stone", "library:rubble")
            .instance(ashlar::Instance::new("anchor", "world:anchor"))
            .build();
    }

    let mut recipe = BuildingRecipe {
        version: ashlar::SCHEMA_VERSION,
        id: world_id.to_owned(),
        grid: None,
        parts: Vec::new(),
        instances: Vec::new(),
        merged: false,
        groups: Vec::new(),
        rooms: Vec::new(),
        mounts: Vec::new(),
        materials: BTreeMap::new(),
        things: Vec::new(),
    };
    let mut seen_parts = BTreeSet::new();
    let mut seen_groups = BTreeSet::new();

    for (prefix, bldg, world_pose) in entries {
        for (slot, binding) in &bldg.recipe().materials {
            recipe
                .materials
                .entry(slot.clone())
                .or_insert_with(|| binding.clone());
        }

        let per_inst_bindings: Vec<Vec<(String, ashlar::Binding)>> = bldg
            .recipe()
            .instances
            .iter()
            .map(|inst| {
                let mut slots: BTreeSet<&str> =
                    bldg.recipe().materials.keys().map(String::as_str).collect();
                slots.extend(inst.materials.keys().map(String::as_str));
                slots
                    .into_iter()
                    .filter_map(|slot| {
                        bldg.binding(&inst.id, slot)
                            .map(|b| (slot.to_owned(), b.clone()))
                    })
                    .collect()
            })
            .collect();

        let sub = bldg.into_recipe();
        for part in sub.parts {
            if seen_parts.insert(part.id.clone()) {
                recipe.parts.push(part);
            }
        }
        for mut group in sub.groups {
            group.id = format!("{prefix}/{}", group.id);
            if seen_groups.insert(group.id.clone()) {
                recipe.groups.push(group);
            }
        }
        for room in sub.rooms {
            let mut moved = Room::new(format!("{prefix}/{}", room.id), room.size).placed(Pose {
                translation: world_pose.transform_point(room.pose.translation),
                rotation: world_pose.rotation * room.pose.rotation,
            });
            moved.group = room.group.map(|g| format!("{prefix}/{g}"));
            moved.portals = room.portals;
            recipe.rooms.push(moved);
        }
        for mount in sub.mounts {
            let mut moved = mount;
            moved.id = format!("{prefix}/{}", moved.id);
            moved.socket = moved.socket.map(|s| format!("{prefix}/{s}"));
            moved.pose = Pose {
                translation: world_pose.transform_point(moved.pose.translation),
                rotation: world_pose.rotation * moved.pose.rotation,
            };
            recipe.mounts.push(moved);
        }
        // Loose things go with their building, named and roomed under its prefix as its
        // rooms are, so a dressed house composed into a world keeps what is loose in it.
        for mut thing in sub.things {
            thing.id = format!("{prefix}/{}", thing.id);
            thing.room = thing.room.map(|room| format!("{prefix}/{room}"));
            thing.pose = world_pose.compose(thing.pose);
            recipe.things.push(thing);
        }
        for (mut inst, bindings) in sub.instances.into_iter().zip(per_inst_bindings) {
            inst.id = format!("{prefix}/{}", inst.id);
            inst.group = inst.group.map(|g| format!("{prefix}/{g}"));
            inst.attach = None;
            inst.pose = Pose {
                translation: world_pose.transform_point(inst.pose.translation),
                rotation: world_pose.rotation * inst.pose.rotation,
            };
            for (slot, binding) in bindings {
                inst = inst.binding(slot, binding);
            }
            recipe.instances.push(inst);
        }
    }

    recipe.build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::VertexData;

    #[test]
    fn a_composed_world_keeps_each_buildings_loose_things_under_its_prefix() {
        let part = ashlar::Part::builder("box")
            .element(ashlar::Element::new(
                "box",
                ashlar::Geometry::cuboid([1.0, 1.0, 1.0]),
                "stone",
            ))
            .build()
            .expect("the part builds");
        let thing = ashlar::ThingRef::new(
            "shelf/books#0",
            "things/book.ashlar",
            Pose::at([0.5, 1.0, 0.0]),
            "book",
            "small",
            20.0,
        );
        let house = Building::builder("house")
            .part(part)
            .material("stone", "library:rubble")
            .instance(ashlar::Instance::new("box", "box"))
            .thing(thing.clone())
            .build()
            .expect("the house builds");
        let at = Pose::at([10.0, 0.0, -4.0]).rotated(ashlar::glam::DQuat::from_rotation_y(0.5));
        let world =
            compose_world_buildings("world", vec![("a".into(), house, at)]).expect("composes");
        let things = world.things();
        assert_eq!(things.len(), 1, "the loose thing went missing");
        assert_eq!(things[0].id, "a/shelf/books#0");
        assert_eq!(things[0].asset, thing.asset);
        assert_eq!(things[0].room, None);
        let expected = at.compose(thing.pose);
        assert!(
            things[0]
                .pose
                .translation
                .abs_diff_eq(expected.translation, 1e-12)
        );
        assert!(
            things[0]
                .pose
                .rotation
                .abs_diff_eq(expected.rotation, 1e-12)
        );
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "verifies EW and SN positions, normals, UVs, splats, AO/sky, and cross-chunk pad grading in one 2x2 fixture"
    )]
    fn two_by_two_world_stitches_heights_normals_uvs_and_splats_with_zero_seam() {
        let grid_res_u32 = 49_u32;
        let grid_res = grid_res_u32 as usize;
        let chunk_size = 48.0_f64;
        let spec = WorldSpec::new("test:two-by-two", 4242, chunk_size, WorldBiome::RiverValley)
            .with_rect_chunks(0..=1, 0..=1)
            .with_terrain_config(WorldTerrainConfig {
                grid_resolution: [grid_res_u32, grid_res_u32],
                ..WorldTerrainConfig::default()
            })
            .with_river(RiverSpline::new(
                vec![[-20.0, -20.0], [18.0, 12.0], [58.0, 56.0]],
                6.5,
                1.4,
                3.8,
                [1.8, 1.1],
                "showcase:riverbed",
                "showcase:river-water",
            ))
            .with_road(PathSpline::new(
                vec![[-12.0, 24.0], [24.0, 24.0], [60.0, 20.0]],
                3.2,
                2.4,
                "library:soi-cobblestone",
            ))
            // Structure pad straddling the exact X = +24.0 boundary between [0, 0] and [1, 0]!
            .with_structure(
                WorldStructure::new("border-hall", "hall", [24.0, 4.0], 0.0)
                    .with_pad(StructurePad::at_elevation([5.0, 4.5], 3.75, 5.0)),
            );

        let world = generate_world(&spec).expect("generate 2x2 world");
        assert_eq!(world.terrain_chunks.len(), 4);

        // Verify east-west seams: ([0, z] east edge cx = grid_res - 1) vs ([1, z] west edge cx = 0)
        for cz in [0_i32, 1_i32] {
            let left = &world.terrain_chunks[&[0, cz]].levels[0].pieces[0].mesh;
            let right = &world.terrain_chunks[&[1, cz]].levels[0].pieces[0].mesh;
            let Some(VertexData::U32(splat_l)) = left.attributes.get("ashlar:splat") else {
                panic!("missing splat on left chunk");
            };
            let Some(VertexData::U32(splat_r)) = right.attributes.get("ashlar:splat") else {
                panic!("missing splat on right chunk");
            };
            let Some(VertexData::F32x2(ao_l)) = left.attributes.get("ashlar:ao_sky") else {
                panic!("missing ao_sky on left chunk");
            };
            let Some(VertexData::F32x2(ao_r)) = right.attributes.get("ashlar:ao_sky") else {
                panic!("missing ao_sky on right chunk");
            };

            for rz in 0..grid_res {
                let il = rz * grid_res + (grid_res - 1);
                let ir = rz * grid_res;
                let wl = left.positions[il] + DVec3::new(0.0, 0.0, f64::from(cz) * chunk_size);
                let wr =
                    right.positions[ir] + DVec3::new(chunk_size, 0.0, f64::from(cz) * chunk_size);
                assert!(
                    wl.abs_diff_eq(wr, 1e-9),
                    "EW position seam at cz={cz}, rz={rz}: {wl:?} vs {wr:?}"
                );
                assert!(
                    left.normals[il].abs_diff_eq(right.normals[ir], 1e-6),
                    "EW normal seam at cz={cz}, rz={rz}"
                );
                assert!(
                    (left.uvs[il][0] - right.uvs[ir][0]).abs() < 1e-9
                        && (left.uvs[il][1] - right.uvs[ir][1]).abs() < 1e-9,
                    "EW UV seam at cz={cz}, rz={rz}: {:?} vs {:?}",
                    left.uvs[il],
                    right.uvs[ir]
                );
                assert_eq!(
                    splat_l[il], splat_r[ir],
                    "EW splat mismatch at cz={cz}, rz={rz}"
                );
                assert!(
                    (ao_l[il][0] - ao_r[ir][0]).abs() < 1e-5
                        && (ao_l[il][1] - ao_r[ir][1]).abs() < 1e-5,
                    "EW AO/sky seam at cz={cz}, rz={rz}"
                );
            }
        }

        // Verify south-north seams: ([x, 0] north edge rz = grid_res - 1) vs ([x, 1] south edge rz = 0)
        for cx in [0_i32, 1_i32] {
            let south = &world.terrain_chunks[&[cx, 0]].levels[0].pieces[0].mesh;
            let north = &world.terrain_chunks[&[cx, 1]].levels[0].pieces[0].mesh;
            let Some(VertexData::U32(splat_s)) = south.attributes.get("ashlar:splat") else {
                panic!("missing splat on south chunk");
            };
            let Some(VertexData::U32(splat_n)) = north.attributes.get("ashlar:splat") else {
                panic!("missing splat on north chunk");
            };

            for ix in 0..grid_res {
                let is = (grid_res - 1) * grid_res + ix;
                let in_ = ix;
                let ws = south.positions[is] + DVec3::new(f64::from(cx) * chunk_size, 0.0, 0.0);
                let wn =
                    north.positions[in_] + DVec3::new(f64::from(cx) * chunk_size, 0.0, chunk_size);
                assert!(
                    ws.abs_diff_eq(wn, 1e-9),
                    "SN position seam at cx={cx}, ix={ix}: {ws:?} vs {wn:?}"
                );
                assert!(
                    south.normals[is].abs_diff_eq(north.normals[in_], 1e-6),
                    "SN normal seam at cx={cx}, ix={ix}"
                );
                assert!(
                    (south.uvs[is][0] - north.uvs[in_][0]).abs() < 1e-9
                        && (south.uvs[is][1] - north.uvs[in_][1]).abs() < 1e-9,
                    "SN UV seam at cx={cx}, ix={ix}"
                );
                assert_eq!(
                    splat_s[is], splat_n[in_],
                    "SN splat mismatch at cx={cx}, ix={ix}"
                );
            }
        }

        // Verify the straddling pad graded both [0, 0] and [1, 0] to exact 3.75 m at (24.0, 4.0).
        assert!((world.sample_height(23.5, 4.0) - 3.75).abs() < 1e-6);
        assert!((world.sample_height(24.5, 4.0) - 3.75).abs() < 1e-6);
    }

    #[test]
    fn interior_chunk_borders_suppress_skirts_and_center_of_three_by_three_has_none() {
        let grid_res_u32 = 17_u32;
        let grid_res = grid_res_u32 as usize;
        let spec = WorldSpec::new("test:skirts", 99, 32.0, WorldBiome::Alpine)
            .with_rect_chunks(-1..=1, -1..=1)
            .with_terrain_config(WorldTerrainConfig {
                grid_resolution: [grid_res_u32, grid_res_u32],
                ..WorldTerrainConfig::default()
            });
        let world = generate_world(&spec).expect("generate 3x3 world");

        // Centre chunk [0, 0] has all 4 neighbours -> zero skirt pieces (only top surface piece)!
        let center_pieces = &world.terrain_chunks[&[0, 0]].levels[0].pieces;
        assert_eq!(
            center_pieces.len(),
            1,
            "expected centre chunk [0, 0] to omit cliff skirts completely"
        );

        // Corner chunk [-1, -1] has 2 outer edges -> top surface + 1 skirt piece with 2 * (grid_res - 1) * 2 tris.
        let corner_pieces = &world.terrain_chunks[&[-1, -1]].levels[0].pieces;
        assert_eq!(corner_pieces.len(), 2);
        let corner_skirt_tris = corner_pieces[1].mesh.indices.len() / 3;
        assert_eq!(corner_skirt_tris, 2 * (grid_res - 1) * 2);

        // Edge chunk [0, -1] has 1 outer edge (-Z) -> 1 * (grid_res - 1) * 2 tris.
        let edge_pieces = &world.terrain_chunks[&[0, -1]].levels[0].pieces;
        assert_eq!(edge_pieces.len(), 2);
        let edge_skirt_tris = edge_pieces[1].mesh.indices.len() / 3;
        assert_eq!(edge_skirt_tris, (grid_res - 1) * 2);
    }

    #[test]
    fn biome_scatter_respects_pads_roads_rivers_and_shoreline_bands_and_manifest_round_trips() {
        let river = RiverSpline::new(
            vec![[0.0, -30.0], [0.0, 0.0], [0.0, 30.0]],
            6.0,
            1.4,
            3.5,
            [1.6, 1.4],
            "showcase:riverbed",
            "showcase:river-water",
        );
        let road = PathSpline::new(
            vec![[-24.0, 8.0], [24.0, 8.0]],
            3.0,
            2.0,
            "library:soi-cobblestone",
        );
        let pad = BuildingPad::new([12.0, -8.0], [4.0, 4.0], 3.2, 3.0);

        let spec = WorldSpec::new("test:scatter-ron", 777, 48.0, WorldBiome::RiverValley)
            .with_chunk([0, 0])
            .with_river(river)
            .with_road(road)
            .with_pad(pad)
            .with_archetype(WorldPropArchetype::tree(
                "oak",
                TreeSpec::broadleaf("test:oak", 11),
            ))
            .with_archetype(WorldPropArchetype::littoral_reeds(
                "reeds",
                TreeSpec::reeds("test:reeds", 22),
                0.15,
            ))
            .with_scatter(BiomeScatterRule::new(
                "forest-oak",
                vec!["oak".into()],
                4.5,
                40,
            ))
            .with_scatter(
                BiomeScatterRule::new("bank-reeds", vec!["reeds".into()], 2.8, 30)
                    .with_shoreline_band(-0.6, 1.8),
            );

        let world = generate_world(&spec).expect("generate scatter world");
        let chunk = &world.manifest.chunks[0];
        assert_ne!(chunk.props, [] as [ashlar::world::PlacedWorldAsset; 0]);

        let mut saw_oak = false;
        let mut saw_reeds = false;
        for p in &chunk.props {
            let [wx, _, wz] = p.translation;
            if p.asset == "oak" {
                saw_oak = true;
                // River half-width = 3.0 + river_clearance 1.2 => |wx| >= 4.2
                assert!(
                    wx.abs() >= 4.15,
                    "oak spawned inside river channel at wx={wx:.2}"
                );
                // Road at wz = 8.0, half-width = 1.5 + road_clearance 1.4 => |wz - 8.0| >= 2.9
                assert!(
                    (wz - 8.0).abs() >= 2.85,
                    "oak spawned on road corridor at wz={wz:.2}"
                );
                // Pad at (12, -8) half_extents (4, 4) + pad_clearance 1.6
                let in_pad =
                    (wx - pad.center_xz[0]).abs() < 5.55 && (wz - pad.center_xz[1]).abs() < 5.55;
                assert!(
                    !in_pad,
                    "oak spawned inside building pad at ({wx:.2}, {wz:.2})"
                );
            } else if p.asset == "reeds" {
                saw_reeds = true;
                let edge_offset = wx.abs() - 3.0;
                assert!(
                    (-0.65..=1.85).contains(&edge_offset),
                    "reed spawned outside shoreline band: edge_offset={edge_offset:.2}"
                );
            }
        }
        assert!(
            saw_oak && saw_reeds,
            "expected both woodland oaks and shoreline reeds"
        );

        let ron_text = world.manifest_ron().expect("serialize world manifest RON");
        let parsed = parse_manifest_ron(&ron_text).expect("parse world manifest RON");
        assert_eq!(parsed, world.manifest);
    }

    fn cook(prop: &Prop) -> Vec<u8> {
        prop.write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
            .expect("cook prop")
    }

    /// The vertices along the open edges of `mesh` that lie on the line `z == at`
    /// (`along_x`) or `x == at`, in order along it, after checking the edges chain
    /// end to end from `-half` to `half` with no gap.
    fn cooked_border(
        mesh: &ashlar::CookedMesh,
        along_x: bool,
        at: f32,
        half: f32,
        tol: f32,
    ) -> Vec<[f32; 3]> {
        let indices = mesh.indices.to_u32();
        let across = |p: [f32; 3]| if along_x { p[2] } else { p[0] };
        let key = |p: [f32; 3]| if along_x { p[0] } else { p[2] };
        let mut uses = BTreeMap::new();
        for tri in indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                *uses.entry((a.min(b), a.max(b))).or_insert(0_u32) += 1;
            }
        }
        let mut edges: Vec<([f32; 3], [f32; 3])> = uses
            .iter()
            .filter(|&(_, &n)| n == 1)
            .map(|(&(a, b), _)| (mesh.positions[a as usize], mesh.positions[b as usize]))
            .filter(|&(a, b)| (across(a) - at).abs() <= tol && (across(b) - at).abs() <= tol)
            .map(|(a, b)| if key(a) <= key(b) { (a, b) } else { (b, a) })
            .collect();
        edges.sort_by(|a, b| key(a.0).total_cmp(&key(b.0)));
        assert!(!edges.is_empty(), "no open edges on the border at {at}");
        assert!((key(edges[0].0) + half).abs() <= tol);
        assert!((key(edges[edges.len() - 1].1) - half).abs() <= tol);
        let mut chain = vec![edges[0].0];
        for pair in edges.windows(2) {
            assert!(
                (key(pair[0].1) - key(pair[1].0)).abs() <= tol,
                "a gap in the border at {at} between {:?} and {:?}",
                pair[0].1,
                pair[1].0
            );
        }
        chain.extend(edges.iter().map(|e| e.1));
        chain
    }

    #[test]
    fn cooked_neighbours_drawn_at_different_levels_share_every_border_vertex() {
        let chunk_size = 32.0_f64;
        let spec = WorldSpec::new("test:mixed-levels", 515, chunk_size, WorldBiome::Alpine)
            .with_rect_chunks(0..=1, 0..=1)
            .with_terrain_config(WorldTerrainConfig {
                grid_resolution: [17, 17],
                ..WorldTerrainConfig::default()
            })
            .with_river(RiverSpline::new(
                vec![[-16.0, -6.0], [16.0, 4.0], [48.0, 30.0]],
                4.0,
                1.0,
                2.0,
                [3.5, 2.5],
                "showcase:riverbed",
                "showcase:river-water",
            ));
        let world = generate_world(&spec).expect("generate world");
        let cooked: BTreeMap<[i32; 2], ashlar::CookedBuilding> = world
            .terrain_chunks
            .iter()
            .map(|(&c, prop)| (c, ashlar::CookedBuilding::read(&cook(prop)).expect("read")))
            .collect();
        let top = |coords: [i32; 2], level: usize| {
            let chunk = &cooked[&coords];
            let mesh = chunk.levels[level].groups[0].batches[0].mesh as usize;
            &chunk.meshes[mesh]
        };
        let quantum = |m: &ashlar::CookedMesh| {
            let [lo, hi] = m.bounds();
            (0..3).map(|a| hi[a] - lo[a]).fold(0.0_f32, f32::max) / 65_535.0
        };

        #[expect(clippy::cast_possible_truncation, reason = "a 32 m chunk")]
        let half = (chunk_size * 0.5) as f32;
        // (first chunk, its neighbour, along x, offset of the neighbour's frame)
        let seams = [
            ([0, 0], [1, 0], false, [half * 2.0, 0.0]),
            ([0, 1], [1, 1], false, [half * 2.0, 0.0]),
            ([0, 0], [0, 1], true, [0.0, half * 2.0]),
            ([1, 0], [1, 1], true, [0.0, half * 2.0]),
        ];
        for (a, b, along_x, [ox, oz]) in seams {
            for la in 0..3 {
                for lb in 0..3 {
                    let (ma, mb) = (top(a, la), top(b, lb));
                    let tol = quantum(ma) + quantum(mb) + 1e-5;
                    let side_a = cooked_border(ma, along_x, half, half, tol);
                    let side_b = cooked_border(mb, along_x, -half, half, tol);
                    assert_eq!(
                        side_a.len(),
                        side_b.len(),
                        "{a:?} level {la} and {b:?} level {lb} split their border differently"
                    );
                    for (pa, pb) in side_a.iter().zip(&side_b) {
                        let pb = [pb[0] + ox, pb[1], pb[2] + oz];
                        assert!(
                            (0..3).all(|k| (pa[k] - pb[k]).abs() <= tol),
                            "{a:?} level {la} and {b:?} level {lb} part at {pa:?} / {pb:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn scatter_and_seating_measure_the_river_the_terrain_carved() {
        // A tight bend makes the end spans depend on how the curve's ends are closed.
        let plain = RiverSpline::new(
            vec![[-20.0, -16.0], [0.0, 10.0], [20.0, -16.0]],
            4.0,
            1.0,
            2.0,
            [3.0, 1.0],
            "showcase:riverbed",
            "showcase:river-water",
        );
        // And the same river with every way a channel leaves its ruled line.
        let worked = plain
            .clone()
            .with_narrows(0.6, 0.2, 8.0)
            .with_banks(0.5, 9.0, 0.4, 3)
            .with_fall(0.4, 0.04, 2.0, 5.0);
        for river in [plain, worked] {
            let terrain = TerrainSpec::river_valley("test:carve", 3).with_river(river.clone());
            let course = RiverCourse::new(&river);
            let mut disagreements = 0;
            for iz in -48..=48 {
                for ix in -48..=48 {
                    let (x, z) = (f64::from(ix) * 0.5, f64::from(iz) * 0.5);
                    let carved = terrain.water_height(x, z);
                    let in_channel = course.shore_distance([x, z]) <= 0.0;
                    let same_level =
                        carved.is_none_or(|wy| (wy - course.water_level([x, z])).abs() < 1e-9);
                    if carved.is_some() != in_channel || !same_level {
                        disagreements += 1;
                    }
                }
            }
            assert_eq!(
                disagreements, 0,
                "the scatter's river and the carved river disagree at {disagreements} points"
            );
        }
    }

    #[test]
    fn a_capped_scatter_rule_thins_across_the_whole_chunk() {
        let spec = WorldSpec::new("test:cap", 31, 48.0, WorldBiome::Mediterranean)
            .with_chunk([0, 0])
            .with_archetype(WorldPropArchetype::rock(
                "pebble",
                ashlar_organic::RockSpec::boulder("test:pebble", 4),
            ))
            .with_scatter(
                BiomeScatterRule::new("pebbles", vec!["pebble".into()], 2.0, 40)
                    .with_terrain_filter(-500.0, 500.0, 89.0),
            );
        let world = generate_world(&spec).expect("generate world");
        let props = &world.manifest.chunks[0].props;
        assert_eq!(props.len(), 40);
        let north = props.iter().filter(|p| p.translation[2] >= 0.0).count();
        let east = props.iter().filter(|p| p.translation[0] >= 0.0).count();
        for (name, count) in [("north", north), ("east", east)] {
            assert!(
                (10..=30).contains(&count),
                "capped scatter is lopsided: {count} of 40 to the {name}"
            );
        }
    }

    #[test]
    fn generating_the_same_spec_twice_gives_identical_output() {
        let spec = || {
            WorldSpec::new("test:twice", 2024, 32.0, WorldBiome::RiverValley)
                .with_rect_chunks(0..=1, 0..=0)
                .with_terrain_config(WorldTerrainConfig {
                    grid_resolution: [17, 17],
                    ..WorldTerrainConfig::default()
                })
                .with_river(RiverSpline::new(
                    vec![[-16.0, -10.0], [10.0, 2.0], [48.0, -6.0]],
                    4.0,
                    1.0,
                    2.0,
                    [2.0, 1.4],
                    "showcase:riverbed",
                    "showcase:river-water",
                ))
                .with_road(PathSpline::new(
                    vec![[-16.0, 10.0], [48.0, 12.0]],
                    3.0,
                    2.0,
                    "library:soi-cobblestone",
                ))
                .with_structure(
                    WorldStructure::new("hall", "hall", [20.0, 8.0], 0.4)
                        .with_pad(StructurePad::auto([4.0, 3.0], 3.0)),
                )
                .with_archetype(WorldPropArchetype::rock(
                    "boulder",
                    ashlar_organic::RockSpec::boulder("test:boulder", 9),
                ))
                .with_archetype(WorldPropArchetype::littoral_reeds(
                    "reeds",
                    TreeSpec::reeds("test:reeds", 22),
                    0.15,
                ))
                .with_hero_prop(WorldHeroProp::new("big", "boulder", [4.0, -8.0], 1.0, 1.4))
                .with_scatter(BiomeScatterRule::new(
                    "boulders",
                    vec!["boulder".into()],
                    5.0,
                    6,
                ))
                .with_scatter(
                    BiomeScatterRule::new("bank", vec!["reeds".into()], 2.5, 8)
                        .with_shoreline_band(-0.5, 1.5),
                )
        };
        let first = generate_world(&spec()).expect("first");
        let second = generate_world(&spec()).expect("second");
        assert_eq!(
            first.manifest_ron().expect("ron"),
            second.manifest_ron().expect("ron")
        );
        assert_eq!(
            format!("{:?}", first.chunk_specs),
            format!("{:?}", second.chunk_specs)
        );
        for (coords, prop) in &first.terrain_chunks {
            assert_eq!(
                cook(prop),
                cook(&second.terrain_chunks[coords]),
                "{coords:?}"
            );
        }
        for (key, prop) in &first.prop_catalog {
            assert_eq!(cook(prop), cook(&second.prop_catalog[key]), "{key}");
        }
    }
}
