//! Deterministic heightfield + cliff-skirt terrain chunk generator with
//! building-pad grading, horizon-swept Dual-AO, Laplacian curvature, continuous
//! 4-layer splat weights (`[turf, rock, scree, road]`), [`PropCollider::HeightField`]
//! physics, and scatter mounts.
//!
//! ```
//! use ashlar_terrain::{BuildingPad, TerrainSpec, generate_terrain};
//!
//! let spec = TerrainSpec::alpine("terrain:chunk-0-0", 42)
//!     .with_pad(BuildingPad::new([0.0, 0.0], [7.0, 6.0], 2.5, 5.0));
//! let prop = generate_terrain(&spec)?;
//! prop.check()?;
//! assert_eq!(prop.levels.len(), 3);
//! # Ok::<(), ashlar::ValidationError>(())
//! ```

use ashlar::prop::{Prop, PropCollider, PropLevel, PropPiece};
use ashlar::scatter::{ScatterFile, ScatterFileLayer, ScatterFileStratum, ScatterInstance};
use ashlar::water::{WaterField, WaterFlow};
use ashlar::{
    FaceSource, PlacedGltfMount, Pose, TerrainPatch, TriangleMesh, ValidationError, VertexData,
    glam::{DQuat, DVec2, DVec3},
    triplanar_uvs,
};
use serde::{Deserialize, Serialize};

mod fall;
pub use fall::{FallRock, FallRockKind, SHEET_PACE};

const fn all_skirt_edges() -> [bool; 4] {
    [true; 4]
}

/// Rectangular foundation pad graded smoothly into a [`TerrainSpec`] heightfield.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildingPad {
    /// Pad centre `[x, z]` in chunk-local metres.
    pub center_xz: [f64; 2],
    /// Flat pad half-extents `[hx, hz]` in metres.
    pub half_extents_xz: [f64; 2],
    /// Target pad surface elevation `Y` in metres.
    pub elevation: f64,
    /// Smooth cut/fill embankment transition width in metres (`> 0`).
    pub blend_margin: f64,
}

impl BuildingPad {
    /// Define a flat `[center_x, center_z]` foundation pad with smooth `blend_margin` grading.
    #[must_use]
    pub const fn new(
        center_xz: [f64; 2],
        half_extents_xz: [f64; 2],
        elevation: f64,
        blend_margin: f64,
    ) -> Self {
        Self {
            center_xz,
            half_extents_xz,
            elevation,
            blend_margin,
        }
    }

    /// Blend weight in `[0.0, 1.0]` (`1.0` inside flat pad, `0.0` outside `blend_margin`).
    #[must_use]
    pub fn weight_at(&self, x: f64, z: f64) -> f64 {
        let dx = (x - self.center_xz[0]).abs() - self.half_extents_xz[0].max(0.0);
        let dz = (z - self.center_xz[1]).abs() - self.half_extents_xz[1].max(0.0);
        let outside = DVec2::new(dx.max(0.0), dz.max(0.0)).length();
        if outside <= 0.0 {
            return 1.0;
        }
        let margin = self.blend_margin.max(1e-3);
        if outside >= margin {
            return 0.0;
        }
        let t = outside / margin;
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

/// Deterministic surface scatter rule avoiding building pads and steep cliffs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterRule {
    /// Identifier prefix for emitted [`PlacedGltfMount`] entries.
    pub id_prefix: String,
    /// External glTF asset path (or logical prop tag).
    pub asset: String,
    /// Minimum cell spacing in metres between candidate scatter points.
    pub spacing: f64,
    /// Maximum allowed terrain slope in degrees (`0.0..=85.0`).
    pub max_slope_degrees: f64,
    /// Uniform scale range `[min_scale, max_scale]`.
    pub scale_range: [f64; 2],
    /// Maximum instances emitted by this rule.
    pub max_count: usize,
}

impl ScatterRule {
    /// Create a scatter rule for `asset` with `spacing` metres between candidates.
    #[must_use]
    pub fn new(id_prefix: impl Into<String>, asset: impl Into<String>, spacing: f64) -> Self {
        Self {
            id_prefix: id_prefix.into(),
            asset: asset.into(),
            spacing,
            max_slope_degrees: 28.0,
            scale_range: [0.85, 1.20],
            max_count: 64,
        }
    }
}

/// Layers that share one lattice of candidate points, so no two of them claim the same point.
///
/// The lattice lies in world XZ with one jittered candidate in each cell of side `footprint`.
/// Put plants that must not stand in each other in one stratum, and plants that may
/// overlap, such as trees over grass, in two.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterStratum {
    /// Names the stratum. The lattice is hashed from it, so two strata never share candidates.
    pub id: String,
    /// Side of a lattice cell in metres (`> 0`), which is the mean distance between candidates.
    pub footprint: f64,
    /// Layers in claiming order. Where their densities sum past `1.0` the earlier layers win.
    pub layers: Vec<ScatterLayer>,
    /// The most a [`BuildingPad`] may weigh at a candidate that is kept
    /// (`0.0..=1.0`). The default, 0.12, keeps trees off a pad's flat and all
    /// of its graded apron but the outer edge. Grass grows on an apron, so a
    /// ground cover takes a value just under `1.0` and stops where the flat
    /// begins.
    #[serde(default = "default_pad_weight")]
    pub pad_weight: f64,
}

const fn default_pad_weight() -> f64 {
    0.12
}

impl ScatterStratum {
    /// Create a stratum without layers whose candidates lie `footprint` metres apart.
    #[must_use]
    pub fn new(id: impl Into<String>, footprint: f64) -> Self {
        Self {
            id: id.into(),
            footprint,
            layers: Vec::new(),
            pad_weight: default_pad_weight(),
        }
    }

    /// Keep candidates where no pad weighs more than `pad_weight`.
    #[must_use]
    pub const fn with_pad_weight(mut self, pad_weight: f64) -> Self {
        self.pad_weight = pad_weight;
        self
    }

    /// Append `layer` after the layers already present.
    #[must_use]
    pub fn with_layer(mut self, layer: ScatterLayer) -> Self {
        self.layers.push(layer);
        self
    }
}

/// One species placed over a [`ScatterStratum`]'s candidates where its density allows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterLayer {
    /// Names the layer within its stratum.
    pub id: String,
    /// Asset key of what stands at each point.
    pub species: String,
    /// Fraction of the stratum's candidates the layer claims at a place.
    pub density: ScatterDensity,
    /// Uniform scale range `[min_scale, max_scale]`, both `> 0`.
    pub scale_range: [f64; 2],
}

impl ScatterLayer {
    /// Create a layer of `species` with a scale range of `[0.85, 1.20]`.
    #[must_use]
    pub fn new(id: impl Into<String>, species: impl Into<String>, density: ScatterDensity) -> Self {
        Self {
            id: id.into(),
            species: species.into(),
            density,
            scale_range: [0.85, 1.20],
        }
    }

    /// Set the uniform scale range `[min_scale, max_scale]`.
    #[must_use]
    pub const fn with_scale_range(mut self, scale_range: [f64; 2]) -> Self {
        self.scale_range = scale_range;
        self
    }
}

/// Fraction of a stratum's candidates a layer claims at a place, `0.0..=1.0`.
///
/// The fraction is the product of `base` and one term for each field below.
/// Every term lies in `0.0..=1.0`, so no place has a density above `base`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterDensity {
    /// Fraction claimed where every other term is full (`0.0..=1.0`).
    pub base: f64,
    /// Weight for each splat layer `[turf, rock, scree, road]`, each `0.0..=1.0`.
    /// The term is the dot product with [`TerrainSpec::sample_splat_weights`] at the point.
    /// Four equal weights give that weight everywhere.
    pub splat: [f64; 4],
    /// Slope band in degrees from level, `0.0..=90.0`: full at or below `[0]`,
    /// zero at or above `[1]`, a smoothstep between. `[90.0, 90.0]` cuts nothing.
    pub slope_degrees: [f64; 2],
    /// Height band in world `Y` metres: zero below `[0]`, full from `[1]` to `[2]`,
    /// zero above `[3]`, a smoothstep on either ramp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<[f64; 4]>,
    /// Shore band in metres from the nearest river's water edge: full within `[0]`,
    /// zero beyond `[1]`, a smoothstep between. Zero everywhere on a chunk without a river.
    ///
    /// The distance is the horizontal distance to the river's carved centreline less
    /// half the river's `width`, so it is measured from where the water surface ends
    /// and not from the outer edge of the graded bank. Candidates closer than 0.75 m
    /// are in the river's corridor and are placed only by a layer that wades
    /// ([`Self::wade`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shore: Option<[f64; 2]>,
    /// How far into a river's water the layer grows, in metres from the water's
    /// edge (`>= 0`). `None`, the default, keeps the layer 0.75 m off the water, on
    /// the dry bank. With `Some(reach)` the layer also takes the candidates of the
    /// wet margin and of the shallows out to `reach` from the edge, each standing
    /// on the bed under the water. Reeds wade; grass does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wade: Option<f64>,
    /// Road band in metres from the nearest road's paved edge: zero within `[0]`,
    /// full beyond `[1]`, a smoothstep between. Full everywhere on a chunk without a road.
    ///
    /// The distance is the horizontal distance to the road's centreline less half
    /// its `width`. Every candidate within 0.4 m of the paving is dropped whatever
    /// this says, so the band is for a plant that wants more room than that: a
    /// shrub two metres across stands with its crown over the cobbles at 0.4 m.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub road: Option<[f64; 2]>,
    /// Low-frequency noise that gathers the layer into stands with clearings between.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<ScatterPatch>,
}

impl ScatterDensity {
    /// Claim the fraction `base` everywhere: every splat weight `1.0`, no slope cut,
    /// no height band, no shore band and no patches.
    #[must_use]
    pub const fn new(base: f64) -> Self {
        Self {
            base,
            splat: [1.0; 4],
            slope_degrees: [90.0, 90.0],
            height: None,
            shore: None,
            wade: None,
            road: None,
            patch: None,
        }
    }

    /// Weight the density by the splat layers `[turf, rock, scree, road]`.
    #[must_use]
    pub const fn with_splat(mut self, splat: [f64; 4]) -> Self {
        self.splat = splat;
        self
    }

    /// Keep full density up to `slope_degrees[0]` and none from `slope_degrees[1]`.
    #[must_use]
    pub const fn with_slope(mut self, slope_degrees: [f64; 2]) -> Self {
        self.slope_degrees = slope_degrees;
        self
    }

    /// Keep the layer to a band of world `Y`: rising over `[0]..[1]`, falling over `[2]..[3]`.
    #[must_use]
    pub const fn with_height(mut self, height: [f64; 4]) -> Self {
        self.height = Some(height);
        self
    }

    /// Keep the layer near rivers: full within `shore[0]` metres of the water's edge,
    /// none beyond `shore[1]`.
    #[must_use]
    pub const fn with_shore(mut self, shore: [f64; 2]) -> Self {
        self.shore = Some(shore);
        self
    }

    /// Let the layer grow on a river's wet margin and into its water, out to
    /// `reach` metres from the water's edge.
    #[must_use]
    pub const fn with_wade(mut self, reach: f64) -> Self {
        self.wade = Some(reach);
        self
    }

    /// Keep the layer back from roads: none within `road[0]` metres of a road's
    /// paved edge, full beyond `road[1]`.
    #[must_use]
    pub const fn with_road(mut self, road: [f64; 2]) -> Self {
        self.road = Some(road);
        self
    }

    /// Gather the layer into stands with clearings between.
    #[must_use]
    pub const fn with_patch(mut self, patch: ScatterPatch) -> Self {
        self.patch = Some(patch);
        self
    }
}

/// Low-frequency noise over a [`ScatterDensity`], so stands and clearings form.
///
/// The noise is value noise in world XZ with one lattice point every `size` metres,
/// hashed from the placement seed and the ids of the stratum and the layer.
/// The term is `1.0` in a stand and `1.0 - strength` in a clearing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterPatch {
    /// Distance in metres between the noise's lattice points (`> 0`);
    /// a stand and the clearing beside it together span about twice this.
    pub size: f64,
    /// How empty a clearing is (`0.0..=1.0`): `0.0` leaves the density alone, `1.0` bares clearings.
    pub strength: f64,
}

impl ScatterPatch {
    /// Create patches about `size` metres across that thin clearings by `strength`.
    #[must_use]
    pub const fn new(size: f64, strength: f64) -> Self {
        Self { size, strength }
    }
}

/// Ground the strata keep clear: a box in world XZ, turned about `Y`, with a
/// margin round it over which the plants come back.
///
/// A [`BuildingPad`] and a road or river corridor are kept clear already. A
/// clearing is for what stands on the ground without changing it: a fenced
/// yard, a bridge's deck, the foot of a tree. Inside the box, and within
/// `bare` metres of it, every density is zero. Across the margin past that it
/// rises to its own value along a smoothstep, so a field thins toward a wall
/// and does not stop at a line.
///
/// Distance is measured to the box, so its corners are rounded. A box of no
/// size is a point, and [`ScatterClearing::round`] makes a disc of one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterClearing {
    /// The box's centre `[x, z]` in world metres.
    pub center_xz: [f64; 2],
    /// The box's half-extents `[hx, hz]` in metres, each `>= 0`. `[0, 0]` is a point.
    pub half_extents_xz: [f64; 2],
    /// The box's turn about `+Y` in radians, as a structure's yaw.
    pub yaw: f64,
    /// Metres past the box within which nothing grows (`>= 0`); the margin starts there.
    #[serde(default)]
    pub bare: f64,
    /// Metres past the bare ground over which the density rises from nothing to its own
    /// (`>= 0`).
    pub margin: f64,
    /// How far the margin's edge wanders in and out, in metres (`>= 0`), in
    /// lobes about 0.7 m across. The bare ground stays bare. Zero, the
    /// default, is an exact box or disc.
    #[serde(default)]
    pub ragged: f64,
}

impl ScatterClearing {
    /// A clearing with its sides along the world's axes and no margin.
    #[must_use]
    pub const fn new(center_xz: [f64; 2], half_extents_xz: [f64; 2]) -> Self {
        Self {
            center_xz,
            half_extents_xz,
            yaw: 0.0,
            bare: 0.0,
            margin: 0.0,
            ragged: 0.0,
        }
    }

    /// A disc: nothing grows within `radius` metres of `center_xz`.
    #[must_use]
    pub const fn round(center_xz: [f64; 2], radius: f64) -> Self {
        Self {
            center_xz,
            half_extents_xz: [0.0, 0.0],
            yaw: 0.0,
            bare: radius,
            margin: 0.0,
            ragged: 0.0,
        }
    }

    /// Let the edge wander in and out by up to `ragged` metres, so the patch
    /// round a trunk is not a compass's circle.
    #[must_use]
    pub const fn with_ragged(mut self, ragged: f64) -> Self {
        self.ragged = ragged;
        self
    }

    /// Keep the ground bare for `bare` metres past the box.
    #[must_use]
    pub const fn with_bare(mut self, bare: f64) -> Self {
        self.bare = bare;
        self
    }

    /// Turn the box about `+Y`.
    #[must_use]
    pub const fn with_yaw(mut self, yaw: f64) -> Self {
        self.yaw = yaw;
        self
    }

    /// Let the density rise over `margin` metres past the bare ground.
    #[must_use]
    pub const fn with_margin(mut self, margin: f64) -> Self {
        self.margin = margin;
        self
    }

    /// What is left of a density at world `(x, z)`: `0.0` on the bare ground, `1.0` past
    /// the margin.
    #[must_use]
    pub fn share_at(&self, x: f64, z: f64) -> f64 {
        let dx = x - self.center_xz[0];
        let dz = z - self.center_xz[1];
        let (sin, cos) = self.yaw.sin_cos();
        let lx = (dx * cos - dz * sin).abs() - self.half_extents_xz[0].max(0.0);
        let lz = (dx * sin + dz * cos).abs() - self.half_extents_xz[1].max(0.0);
        let mut past = DVec2::new(lx.max(0.0), lz.max(0.0)).length() - self.bare.max(0.0);
        if past <= 0.0 {
            return 0.0;
        }
        if self.ragged > 0.0 && past < self.margin + self.ragged {
            // Noise of the place, seeded by the clearing's own, so two trees'
            // patches differ and a chunk's border does not show. The bare
            // ground itself stays bare: only the margin's edge wanders.
            let seed = self.center_xz[0].to_bits() ^ self.center_xz[1].to_bits().rotate_left(29);
            past += self.ragged * (2.0 * value2(DVec2::new(x, z) / 0.7, seed) - 1.0);
        }
        if past >= self.margin {
            1.0
        } else {
            smoothstep_f64(0.0, self.margin, past)
        }
    }

    /// The farthest the clearing changes a density from its centre, in metres.
    #[must_use]
    pub fn reach(&self) -> f64 {
        DVec2::from_array(self.half_extents_xz).length()
            + self.bare.max(0.0)
            + self.margin.max(0.0)
            + self.ragged.max(0.0)
    }
}

/// One placed point of a [`PlacedLayer`].
///
/// Every field but `position[1]` and `normal` comes from the hash of the point's
/// lattice cell, so a point keeps them all when densities change.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterPoint {
    /// Chunk-local position in metres, `Y` on the terrain surface.
    pub position: [f64; 3],
    /// Turn about `Y` in radians, uniform in `0.0..TAU`.
    pub yaw: f64,
    /// Uniform scale, drawn uniformly from the layer's `scale_range`.
    pub scale: f64,
    /// Thinning order in `0.0..1.0`, independent of the threshold that placed the point.
    pub rank: f64,
    /// Per-point value for a renderer's variation.
    pub seed: u32,
    /// The point's cell `[ix, iz]` on its stratum's world lattice.
    ///
    /// A stratum has one candidate a cell, so the stratum's id and this name the point,
    /// whichever chunk holds it and however its densities are tuned afterwards.
    pub cell: [i64; 2],
    /// The terrain's unit normal at the point, which a renderer tilts a plant by
    /// where the plant follows the slope. Straight up where a point was written
    /// without one.
    #[serde(default = "straight_up")]
    pub normal: [f64; 3],
}

const fn straight_up() -> [f64; 3] {
    [0.0, 1.0, 0.0]
}

/// The points [`TerrainSpec::place_scatter`] gave one [`ScatterLayer`] on one chunk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlacedLayer {
    /// [`ScatterStratum::id`] of the layer's stratum.
    pub stratum: String,
    /// [`ScatterLayer::id`].
    pub layer: String,
    /// [`ScatterLayer::species`].
    pub species: String,
    /// Points in ascending `rank`, so a prefix is an even thinning over the whole chunk.
    pub points: Vec<ScatterPoint>,
}

/// Meandering road, trail or cobblestone lane graded smoothly into terrain and
/// partitioned into its own material piece.
///
/// Control points are expressed in world XZ metres (identical to chunk-local XZ
/// when [`TerrainSpec::chunk_coords`] is `[0, 0]`), so a single [`PathSpline`]
/// crosses multi-chunk borders seamlessly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathSpline {
    /// Control points `[world_x, world_z]` along the path centreline (`>= 2`).
    pub points: Vec<[f64; 2]>,
    /// Paved / trodden path bed width in metres (`> 0`).
    pub width: f64,
    /// Smooth cut/fill shoulder grading margin on each side in metres (`> 0`).
    pub blend_margin: f64,
    /// Vertical offset in metres relative to the smoothed centreline grade.
    #[serde(default)]
    pub height_offset: f64,
    /// Material key applied to triangles along the path bed.
    pub material: String,
}

impl PathSpline {
    /// Create a spline road or trail of `width` metres wearing `material`.
    #[must_use]
    pub fn new(
        points: impl Into<Vec<[f64; 2]>>,
        width: f64,
        blend_margin: f64,
        material: impl Into<String>,
    ) -> Self {
        Self {
            points: points.into(),
            width,
            blend_margin,
            height_offset: -0.03,
            material: material.into(),
        }
    }
}

/// Meandering river or stream channel carved into terrain with a wet bed
/// material and a subdivided physical water surface ribbon.
///
/// Control points are expressed in world XZ metres from upstream to downstream,
/// so a single [`RiverSpline`] carves continuously across adjacent chunks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverSpline {
    /// Control points `[world_x, world_z]` from upstream (`t = 0`) to downstream (`t = 1`).
    pub points: Vec<[f64; 2]>,
    /// Water-surface channel width in metres (`> 0`).
    pub width: f64,
    /// Thalweg channel depth below the water surface in metres (`> 0`).
    pub depth: f64,
    /// Smooth bank slope margin outside the shoreline in metres (`> 0`).
    pub bank_margin: f64,
    /// Monotonic water surface elevation `[upstream_y, downstream_y]` in metres.
    pub water_elevation: [f64; 2],
    /// Wet cobblestone, gravel or silt material key for the riverbed and splash banks.
    pub bed_material: String,
    /// Physical [`ashlar::WaterProfile`] material key for the water surface ribbon.
    pub water_material: String,
    /// Stretches where the channel is narrower or wider than [`Self::width`].
    /// The same water goes through less room, so it runs faster there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub narrows: Vec<RiverNarrows>,
    /// Metres a second the water runs mid-channel where the river has its
    /// own width. `None` works it out from the fall and the depth:
    /// `8 * sqrt(slope) * depth^(2/3)`, held between 0.25 and 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow_speed: Option<f64>,
    /// How the banks and the bed wander. `None` is a channel with parallel
    /// banks and its deepest line down the middle, and is not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banks: Option<RiverBanks>,
    /// Rocks standing in the channel, which the water runs round. The
    /// terrain places no prop for one; see [`Self::rock_sites`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rocks: Vec<RiverRock>,
    /// Where the river drops faster than its even fall: a rapid, a
    /// waterfall. [`Self::water_elevation`] is the river without them, and
    /// each raises the water upstream of it by its drop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub falls: Vec<RiverFall>,
    /// The material of the rock a world stands round each sheer fall
    /// ([`Self::fall_rocks`]). `None` is the bed's material, and is not
    /// written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall_rock: Option<String>,
    /// The material of the loose stone at a sheer fall: the stones in its
    /// lip, the blocks at its foot and the scree against its cliff. A cliff
    /// and what has fallen from it weather apart, and in one material every
    /// rock of a fall has the same cracks. `None` is [`Self::fall_rock`]'s
    /// answer, and is not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall_stone: Option<String>,
    /// Whether the river's sheer falls go without rock: no stones in the
    /// lip, so the sheet falls whole, and nothing for a world to stand
    /// round them ([`Self::without_fall_rocks`]). Not written when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bare_falls: bool,
}

/// A stretch where a [`RiverSpline`] drops: long and low for a rapid, short
/// and high for a waterfall.
///
/// The water downstream of it stays where [`RiverSpline::water_elevation`]
/// puts it, and everything upstream stands `drop` higher, so a fall added
/// above a bridge leaves the bridge alone. The water runs faster down it by
/// the square root of how much steeper it is, up to three and a half times,
/// and is white in it and for a few metres below it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverFall {
    /// Where the stretch is centred, as a share of the river's length from
    /// upstream, `0.0..=1.0`.
    pub at: f64,
    /// How long it is, as a share of the river's length (`> 0`).
    pub span: f64,
    /// Metres the water drops over it (`> 0`).
    pub drop: f64,
    /// Metres either side of the channel over which the land upstream is
    /// raised with the water, easing to nothing at that distance. Zero
    /// raises none, for a rapid between banks that are high enough already.
    pub ground: f64,
    /// Whether the water leaves the rock and falls free: a waterfall and not
    /// a chute. [`RiverSpline::with_fall`] says so of a fall steeper than one
    /// in two and a metre high or more. The bed under a sheer fall is a step
    /// at the upstream end of its span, the water stands at its upper level
    /// as far as that brink, and a sheet hangs from it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sheer: bool,
}

/// How a [`RiverSpline`]'s banks and bed leave the ruled line.
///
/// Each bank moves in and out on its own, so the channel widens into a bay
/// on one side while the other holds. The deepest line swings from side to
/// side, which leaves a gravel shoal against the bank it swings away from,
/// and on a bend it keeps to the outside, so the inside of the bend shoals.
/// The centreline does not move.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverBanks {
    /// How far a bank moves in or out, as a share of half the channel's
    /// width, `0.0..=0.6`.
    pub wander: f64,
    /// Metres along the river from one bay to the next (`> 0`).
    pub reach: f64,
    /// How far the deepest line swings from mid-channel toward a bank, as a
    /// share of half the width, `0.0..=0.8`.
    pub thalweg: f64,
    /// Seeds the wander, so two rivers do not wander alike.
    pub seed: u64,
    /// Stretches that keep the ruled line, each `[at, span]` as shares of
    /// the river's length: under a bridge, past a quay. The wander eases out
    /// toward the middle of one and back in after it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steady: Vec<[f64; 2]>,
}

/// A rock standing in a [`RiverSpline`]'s channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverRock {
    /// Where it stands, as a share of the river's length from upstream,
    /// `0.0..=1.0`.
    pub along: f64,
    /// Where it stands across the channel: 0 mid-channel, -1 and 1 at the
    /// water's edges, 1 being to the right of the way the river runs.
    pub across: f64,
    /// Its radius at the waterline, in metres (`> 0`).
    pub radius: f64,
}

/// Where a [`RiverRock`] stands in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RockSite {
    /// World `[x, z]` of its middle, in metres.
    pub xz: [f64; 2],
    /// Its radius at the waterline, in metres.
    pub radius: f64,
    /// Which way the river runs past it, a unit world `[x, z]`.
    pub downstream: [f64; 2],
}

/// A stretch of a [`RiverSpline`] with another width.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverNarrows {
    /// Where the stretch is centred, as a share of the river's length from
    /// upstream, `0.0..=1.0`.
    pub at: f64,
    /// How long the stretch is, as a share of the river's length (`> 0`). The
    /// width eases in and out over it.
    pub span: f64,
    /// The channel's width at the middle of the stretch, in metres (`> 0`).
    pub width: f64,
}

/// The fastest a ribbon's vertex can say its water runs, metres a second.
///
/// A water ribbon's surface is level, so its vertex normal has nothing to
/// say about shape and carries the flow: the normal leans along the flow by
/// `speed / FLOW_LEAN_SPEED`, which [`flow_normal`] writes and [`normal_flow`]
/// reads back. A renderer lights the water as level and scrolls its detail by
/// what the lean says. It costs no vertex attribute and no texture.
pub const FLOW_LEAN_SPEED: f64 = 8.0;

/// The normal a level water vertex carries for the flow `velocity`, world
/// `[x, z]` in metres a second. A speed over [`FLOW_LEAN_SPEED`] is held to it.
#[must_use]
pub fn flow_normal(velocity: DVec2) -> DVec3 {
    let lean = (velocity / FLOW_LEAN_SPEED).clamp_length_max(1.0);
    DVec3::new(lean.x, 1.0, lean.y).normalize()
}

/// The flow a water vertex's `normal` carries, world `[x, z]` in metres a
/// second: the inverse of [`flow_normal`]. A normal more than 45 degrees from
/// up is a shape's own and carries none.
#[must_use]
pub fn normal_flow(normal: DVec3) -> DVec2 {
    if normal.y < std::f64::consts::FRAC_1_SQRT_2 - 1e-6 {
        return DVec2::ZERO;
    }
    DVec2::new(normal.x, normal.z) / normal.y * FLOW_LEAN_SPEED
}

impl RiverSpline {
    /// Narrow or widen the channel to `width` metres over `span` of the
    /// river's length round `at`, both as shares of the length.
    #[must_use]
    pub fn with_narrows(mut self, at: f64, span: f64, width: f64) -> Self {
        self.narrows.push(RiverNarrows { at, span, width });
        self
    }

    /// Set the mid-channel speed at the river's own width, metres a second.
    #[must_use]
    pub const fn with_flow_speed(mut self, speed: f64) -> Self {
        self.flow_speed = Some(speed);
        self
    }

    /// Let the banks wander by `wander` of half the width, a bay every
    /// `reach` metres, and the deepest line swing by `thalweg` of half the
    /// width; see [`RiverBanks`].
    #[must_use]
    pub fn with_banks(mut self, wander: f64, reach: f64, thalweg: f64, seed: u64) -> Self {
        let steady = self
            .banks
            .take()
            .map(|banks| banks.steady)
            .unwrap_or_default();
        self.banks = Some(RiverBanks {
            wander,
            reach,
            thalweg,
            seed,
            steady,
        });
        self
    }

    /// Keep the ruled line over `span` of the river's length round `at`,
    /// both as shares of the length. It does nothing to a river without
    /// [`Self::with_banks`], which has the ruled line everywhere.
    #[must_use]
    pub fn with_steady_banks(mut self, at: f64, span: f64) -> Self {
        if let Some(banks) = &mut self.banks {
            banks.steady.push([at, span]);
        }
        self
    }

    /// Drop the river by `drop` metres over `span` of its length round `at`,
    /// and raise the land upstream within `ground` metres of the channel
    /// with it; see [`RiverFall`].
    #[must_use]
    pub fn with_fall(mut self, at: f64, span: f64, drop: f64, ground: f64) -> Self {
        let line = spline_centreline(&self.points);
        let length: f64 = line.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
        self.falls.push(RiverFall {
            at,
            span,
            drop,
            ground,
            sheer: drop >= 1.0 && drop > 0.5 * span * length,
        });
        self
    }

    /// Leave the river's sheer falls bare: [`Self::fall_rocks`] answers
    /// none, no stone stands in a lip, and a game dresses them itself.
    #[must_use]
    pub fn without_fall_rocks(mut self) -> Self {
        self.bare_falls = true;
        self
    }

    /// Name the rock a sheer fall is dressed with, a material key; see
    /// [`Self::fall_rock`].
    #[must_use]
    pub fn with_fall_rock(mut self, material: impl Into<String>) -> Self {
        self.fall_rock = Some(material.into());
        self
    }

    /// Name the loose stone at a sheer fall, a material key; see
    /// [`Self::fall_stone`].
    #[must_use]
    pub fn with_fall_stone(mut self, material: impl Into<String>) -> Self {
        self.fall_stone = Some(material.into());
        self
    }

    /// How far through each fall the river is `along` it, 0 above the fall
    /// and 1 below, eased at both ends.
    fn fallen(fall: &RiverFall, along: f64) -> f64 {
        let t = ((along - (fall.at - fall.span * 0.5)) / fall.span.max(1e-9)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// The water's level `along` the river, world `Y` in metres: the even
    /// fall of [`Self::water_elevation`], and above each [`RiverFall`] its
    /// drop on top.
    #[must_use]
    pub fn level_at(&self, along: f64) -> f64 {
        let even =
            self.water_elevation[0] + (self.water_elevation[1] - self.water_elevation[0]) * along;
        self.falls.iter().fold(even, |level, fall| {
            // Mid-channel a sheer fall's brink is the start of its span.
            let fallen = if fall.sheer {
                f64::from(u8::from(along >= (fall.at - fall.span * 0.5).max(0.0)))
            } else {
                Self::fallen(fall, along)
            };
            level + fall.drop * (1.0 - fallen)
        })
    }

    /// [`Self::level_at`] for a point `dist` metres from the centreline of
    /// a river `length` metres long whose bank stands `half` from it: the
    /// brink of a sheer fall is a bow and not a line.
    fn level_hit(&self, length: f64, along: f64, dist: f64, half: f64) -> f64 {
        let even =
            self.water_elevation[0] + (self.water_elevation[1] - self.water_elevation[0]) * along;
        self.falls.iter().fold(even, |level, fall| {
            level + fall.drop * (1.0 - fall.poured_at(length, along, dist, half))
        })
    }

    /// How many times faster than its even pace the water runs `along` a
    /// river `length` metres long: the square root of how much steeper it
    /// falls there, `1.0..=3.5`, and up to 1.8 times that over the last
    /// four metres above a sheer fall's brink.
    #[must_use]
    pub fn pace_at(&self, along: f64, length: f64) -> f64 {
        if self.falls.is_empty() {
            return 1.0;
        }
        let even =
            ((self.water_elevation[0] - self.water_elevation[1]) / length.max(1e-6)).max(2e-3);
        let steeper: f64 = self
            .falls
            .iter()
            .filter(|fall| !fall.sheer)
            .map(|fall| {
                let t =
                    ((along - (fall.at - fall.span * 0.5)) / fall.span.max(1e-9)).clamp(0.0, 1.0);
                fall.drop * 6.0 * t * (1.0 - t) / (fall.span.max(1e-9) * length.max(1e-6))
            })
            .sum();
        // Water draws down and quickens over the last metres to a brink.
        let drawn: f64 = self
            .falls
            .iter()
            .filter(|fall| fall.sheer && along * length < fall.lip(length))
            .map(|fall| 1.0 + 0.8 * smoothstep_f64(-4.0, 0.0, along * length - fall.lip(length)))
            .product();
        ((even + steeper) / even).sqrt().clamp(1.0, 3.5) * drawn
    }

    /// How white the falls make the water `along` a river `length` metres
    /// long: a fall is white all the way down, and its pool is white where
    /// the water lands and for some metres on.
    fn fall_white(&self, along: f64, length: f64) -> f64 {
        let mut white = 0.0;
        for fall in self.falls.iter().filter(|fall| !fall.sheer) {
            let through = (along - (fall.at - fall.span * 0.5)) / fall.span.max(1e-9);
            let high = (fall.drop / 1.5).min(1.0);
            if (0.0..=1.0).contains(&through) {
                white += high;
            } else if through > 1.0 {
                let below = (along - (fall.at + fall.span * 0.5)) * length;
                white += high * (-below / (2.5 + 2.0 * fall.drop)).exp();
            }
        }
        white
    }

    /// Stand a rock of `radius` metres in the channel; see [`RiverRock`].
    #[must_use]
    pub fn with_rock(mut self, along: f64, across: f64, radius: f64) -> Self {
        self.rocks.push(RiverRock {
            along,
            across,
            radius,
        });
        self
    }

    /// Stand `count` rocks in the channel between `along[0]` and `along[1]`
    /// of its length, each with a radius in `radius`, from `seed`. Most
    /// stand toward a bank, some in a group of two or three, and none in a
    /// stretch [`Self::with_steady_banks`] holds.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_wrap,
        reason = "a rock's index and a stream's number are small"
    )]
    pub fn with_rocks(
        mut self,
        seed: u64,
        count: usize,
        along: [f64; 2],
        radius: [f64; 2],
    ) -> Self {
        let steady = self
            .banks
            .as_ref()
            .map(|banks| banks.steady.clone())
            .unwrap_or_default();
        let mut last = (0.5, 0.0);
        for k in 0..count {
            let draw = |stream: u64| hash2(k as i64, stream as i64, seed);
            // Every third rock keeps near the one before it.
            let (at, across) = if k % 3 == 2 {
                (
                    last.0 + (draw(5) - 0.5) * 0.012,
                    (last.1 + (draw(6) - 0.5) * 0.5_f64).clamp(-0.95, 0.95),
                )
            } else {
                let side = if draw(2) < 0.5 { -1.0 } else { 1.0 };
                (
                    along[0] + (along[1] - along[0]) * ((k as f64 + draw(1)) / count as f64),
                    side * (0.15 + 0.8 * draw(3).powf(0.6)),
                )
            };
            last = (at, across);
            let held = steady
                .iter()
                .any(|[middle, span]| (at - middle).abs() < span * 0.5);
            if held || !(0.0..=1.0).contains(&at) {
                continue;
            }
            self.rocks.push(RiverRock {
                along: at,
                across,
                radius: radius[0] + (radius[1] - radius[0]) * draw(4).powi(2),
            });
        }
        self
    }

    /// Where each of [`Self::rocks`] stands in the world, in their order.
    /// A content step places a boulder at each, so the rock the water runs
    /// round is one a walker meets.
    #[must_use]
    pub fn rock_sites(&self) -> Vec<RockSite> {
        let course = PreparedPoly::from_points(&self.points, 0.0);
        self.rocks
            .iter()
            .map(|rock| course.rock_site(self, rock))
            .collect()
    }

    /// The channel's width `along` the river, a share of its length from
    /// upstream: [`Self::width`] but through a [`RiverNarrows`].
    #[must_use]
    pub fn width_at(&self, along: f64) -> f64 {
        let mut width = self.width;
        for narrows in &self.narrows {
            let half = (narrows.span * 0.5).max(1e-9);
            let s = ((along - narrows.at).abs() / half).min(1.0);
            // A smooth bump: all the way at the middle, none at the ends.
            let share = 1.0 - s * s * (3.0 - 2.0 * s);
            width += (narrows.width - self.width) * share;
        }
        width
    }

    /// The most a bank can stand from the centreline anywhere along the
    /// river, in metres: half its widest stretch, and the wander on top.
    fn widest_half(&self) -> f64 {
        let widest = self.narrows.iter().fold(self.width, |w, n| w.max(n.width));
        let wander = self
            .banks
            .as_ref()
            .map_or(0.0, |banks| banks.wander.clamp(0.0, 0.6));
        widest.max(0.4) * 0.5 * (1.0 + wander)
    }

    /// Half the channel's width `along` the river, never under 0.2 m.
    fn half_width_at(&self, along: f64) -> f64 {
        self.width_at(along).max(0.4) * 0.5
    }

    /// The mid-channel speed where the river has its own width, metres a
    /// second: [`Self::flow_speed`], or the fall's and the depth's.
    #[must_use]
    pub fn base_speed(&self) -> f64 {
        if let Some(speed) = self.flow_speed {
            return speed;
        }
        let line = spline_centreline(&self.points);
        self.base_speed_over(line.windows(2).map(|pair| pair[0].distance(pair[1])).sum())
    }

    /// [`Self::base_speed`] for a river whose centreline is `length` metres:
    /// what a caller that has measured the line already asks, so the spline
    /// is not resampled for each sample.
    pub(crate) fn base_speed_over(&self, length: f64) -> f64 {
        self.flow_speed.unwrap_or_else(|| {
            let slope =
                ((self.water_elevation[0] - self.water_elevation[1]) / length.max(1e-6)).max(0.0);
            (8.0 * slope.sqrt() * self.depth.max(0.1).powf(2.0 / 3.0)).clamp(0.25, 3.0)
        })
    }

    /// How fast the water runs `along` the river and `across` it, metres a
    /// second. `across` is 0 mid-channel and 1 at either water's edge.
    ///
    /// The same water passes every section, so the speed rises as the width
    /// falls, and the banks hold it back: a quarter of the mid-channel speed
    /// at the edge.
    #[must_use]
    pub fn speed_at(&self, along: f64, across: f64) -> f64 {
        let line = spline_centreline(&self.points);
        let length: f64 = line.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
        self.speed_over(length, self.base_speed_over(length), along, across)
    }

    /// [`Self::speed_at`] for a river whose centreline is `length` metres
    /// and whose [`Self::base_speed`] is `base`, both measured once by the
    /// caller.
    pub(crate) fn speed_over(&self, length: f64, base: f64, along: f64, across: f64) -> f64 {
        let squeeze = self.width.max(0.4) / self.width_at(along).max(0.4);
        let u = across.abs().min(1.0);
        base * squeeze * (1.0 - 0.75 * u * u) * self.pace_at(along, length)
    }

    /// Create a meandering river channel of `width` and `depth` metres flowing from
    /// `water_elevation[0]` to `water_elevation[1]`.
    #[must_use]
    pub fn new(
        points: impl Into<Vec<[f64; 2]>>,
        width: f64,
        depth: f64,
        bank_margin: f64,
        water_elevation: [f64; 2],
        bed_material: impl Into<String>,
        water_material: impl Into<String>,
    ) -> Self {
        Self {
            points: points.into(),
            width,
            depth,
            bank_margin,
            water_elevation,
            bed_material: bed_material.into(),
            water_material: water_material.into(),
            narrows: Vec::new(),
            flow_speed: None,
            banks: None,
            rocks: Vec::new(),
            falls: Vec::new(),
            fall_rock: None,
            fall_stone: None,
            bare_falls: false,
        }
    }
}

/// A lake or a pond: a body the terrain is carved for and filled to a level.
///
/// The outline is the water's edge. Inside it the bed falls from the level
/// at the shore to [`Self::depth`] below it over [`Self::shelf`] metres;
/// outside it the bank rises to the ground over [`Self::bank_margin`], as a
/// river's does. [`TerrainSpec::water_height`] answers its level, and strata
/// treat its shore as a river's: a density's `shore` band is measured from
/// it and only a layer that wades grows within 0.75 m of it or in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lake {
    /// The water's edge: a closed polygon in world XZ metres, three corners
    /// or more, in either winding. The last corner joins the first.
    pub outline: Vec<[f64; 2]>,
    /// The water's level, world `Y` in metres.
    pub level: f64,
    /// How far under the level the bed lies past the shelf, in metres (`> 0`).
    pub depth: f64,
    /// How far in from the shore the bed takes to reach [`Self::depth`], in
    /// metres (`> 0`).
    pub shelf: f64,
    /// Smooth bank slope margin outside the shoreline in metres (`> 0`).
    pub bank_margin: f64,
    /// Physical [`ashlar::WaterProfile`] material key for the water's surface.
    pub water_material: String,
}

impl Lake {
    /// A lake with `outline` as its shore, filled to `level` and `depth`
    /// metres deep past a 4 m shelf, with a 3 m bank.
    #[must_use]
    pub fn new(
        outline: impl Into<Vec<[f64; 2]>>,
        level: f64,
        depth: f64,
        water_material: impl Into<String>,
    ) -> Self {
        Self {
            outline: outline.into(),
            level,
            depth,
            shelf: 4.0,
            bank_margin: 3.0,
            water_material: water_material.into(),
        }
    }

    /// A pond about `radius` metres across each way from `center`: 24 corners
    /// on a circle that `wobble` (0 for none, 0.3 for a bean) pushes in and
    /// out, seeded by `seed`.
    #[must_use]
    pub fn pond(
        center: [f64; 2],
        radius: f64,
        wobble: f64,
        seed: u64,
        level: f64,
        depth: f64,
        water_material: impl Into<String>,
    ) -> Self {
        let outline: Vec<[f64; 2]> = (0..24_u32)
            .map(|k| {
                let turn = f64::from(k) / 24.0 * std::f64::consts::TAU;
                // Two slow lobes and a quicker one, so no two ponds match.
                let at = DVec2::new(turn.cos(), turn.sin());
                let lobe = value2(at * 1.3 + DVec2::splat(7.0), seed) - 0.5
                    + 0.5 * (value2(at * 2.9 + DVec2::splat(3.0), seed ^ 0x9E37) - 0.5);
                let r = radius * (1.0 + wobble * 2.0 * lobe);
                [center[0] + r * at.x, center[1] + r * at.y]
            })
            .collect();
        Self::new(outline, level, depth, water_material)
    }

    /// Set the shelf and the bank margin, metres.
    #[must_use]
    pub const fn with_shore(mut self, bed_shelf: f64, bank_margin: f64) -> Self {
        self.shelf = bed_shelf;
        self.bank_margin = bank_margin;
        self
    }

    /// Metres from world `q` to the shore: negative over the water.
    #[must_use]
    pub fn shore_distance(&self, at: DVec2) -> f64 {
        let corners = self.outline.len();
        let mut nearest = f64::INFINITY;
        let mut inside = false;
        for k in 0..corners {
            let from = DVec2::from(self.outline[k]);
            let to = DVec2::from(self.outline[(k + 1) % corners]);
            let side = to - from;
            let along = ((at - from).dot(side) / side.length_squared().max(1e-12)).clamp(0.0, 1.0);
            nearest = nearest.min(at.distance(from + side * along));
            if (from.y > at.y) != (to.y > at.y)
                && at.x < from.x + (at.y - from.y) / (to.y - from.y) * side.x
            {
                inside = !inside;
            }
        }
        if inside { -nearest } else { nearest }
    }

    /// The box of the outline, grown by `by` metres.
    fn bounds(&self, by: f64) -> (DVec2, DVec2) {
        let mut low = DVec2::splat(f64::INFINITY);
        let mut high = DVec2::splat(f64::NEG_INFINITY);
        for corner in &self.outline {
            low = low.min(DVec2::from(*corner));
            high = high.max(DVec2::from(*corner));
        }
        (low - by, high + by)
    }

    /// The shore distance at `q` where `q` is within `reach` of the lake,
    /// `None` farther off: the box is asked before the outline.
    fn near(&self, q: DVec2, reach: f64) -> Option<f64> {
        let (low, high) = self.bounds(reach);
        if q.cmplt(low).any() || q.cmpgt(high).any() {
            return None;
        }
        let distance = self.shore_distance(q);
        (distance < reach).then_some(distance)
    }

    /// How far under the level the bed lies `inside` metres in from the shore.
    fn bed_depth(&self, inside: f64) -> f64 {
        let s = (inside / self.shelf.max(0.1)).clamp(0.0, 1.0);
        self.depth.max(0.05) * s * s * (3.0 - 2.0 * s)
    }
}

/// Parametric specification for a procedural heightfield + cliff-skirt terrain chunk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainSpec {
    /// Namespaced chunk identifier (e.g. `"terrain:alpine-0-0"`).
    pub id: String,
    /// Deterministic seed controlling ridges, valleys, terraces and scatter.
    pub seed: u64,
    /// Integer chunk grid coordinates `[chunk_x, chunk_z]` for seamless multi-chunk worlds.
    #[serde(default)]
    pub chunk_coords: [i32; 2],
    /// Which of the 4 borders `[-Z, +Z, -X, +X]` emit vertical diorama skirts.
    #[serde(default = "all_skirt_edges")]
    pub skirt_edges: [bool; 4],
    /// Chunk horizontal size `[width_x, depth_z]` in metres, centred on `(0, 0)`.
    pub size_xz: [f64; 2],
    /// LOD0 sample grid dimensions `[cols_x, rows_z]`, each `4k + 1` and at least 5,
    /// so the half and quarter levels keep level 0's grid lines.
    pub grid_resolution: [u32; 2],
    /// Peak-to-trough vertical relief amplitude in metres.
    pub height_amplitude: f64,
    /// Ridged-multifractal mountain spine contribution (`0.0..=1.0`).
    pub ridge_strength: f64,
    /// Subtle geological terrace stepping (`0.0..=1.0`).
    pub terrace_strength: f64,
    /// Vertical perimeter cliff-skirt depth below minimum chunk elevation in metres.
    pub skirt_depth: f64,
    /// Optional explicit world `Y` floor datum for perimeter cliff skirts so adjacent
    /// outer-border chunks in a multi-chunk world share a flush horizontal base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skirt_floor_y: Option<f64>,
    /// Surface normal `Y` threshold below which faces switch to `cliff_material`.
    pub cliff_normal_y: f64,
    /// Surface normal `Y` threshold below which gentle slopes switch from `grass_material` to `scree_material`.
    pub scree_normal_y: f64,
    /// Gentle-slope turf / meadow material key (fallback when [`Self::splat_material`] is `None`).
    pub grass_material: String,
    /// Intermediate talus / gravel transition material key.
    pub scree_material: String,
    /// Steep cliff / exposed bedrock + border skirt material key.
    pub cliff_material: String,
    /// Unified 4-layer [`ashlar::TerrainSplat`] material key (`[turf, rock, scree, road]`)
    /// applied across the continuous welded heightfield top surface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub splat_material: Option<String>,
    /// Optional graded building foundation pads (in world XZ metres).
    pub pads: Vec<BuildingPad>,
    /// Optional graded spline roads, lanes or trails (in world XZ metres).
    #[serde(default)]
    pub paths: Vec<PathSpline>,
    /// Optional carved river or stream channels with physical water ribbons (in world XZ metres).
    #[serde(default)]
    pub rivers: Vec<RiverSpline>,
    /// Lakes and ponds the ground is carved for (in world XZ metres).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lakes: Vec<Lake>,
    /// Optional deterministic detail scatter rules.
    pub scatter: Vec<ScatterRule>,
    /// Ground [`Self::place_scatter`] keeps clear, in world XZ.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scatter_clearings: Vec<ScatterClearing>,
    /// Distance thresholds `[lod0_until, lod1_until]` in metres.
    pub lod_distances: [f32; 2],
}

impl TerrainSpec {
    /// Rolling alpine hillside (`44 m × 44 m`, `65 × 65` vertices, `7.5 m` relief).
    #[must_use]
    pub fn alpine(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            chunk_coords: [0, 0],
            skirt_edges: [true; 4],
            size_xz: [44.0, 44.0],
            grid_resolution: [65, 65],
            height_amplitude: 7.5,
            ridge_strength: 0.52,
            terrace_strength: 0.24,
            skirt_depth: 3.0,
            skirt_floor_y: None,
            cliff_normal_y: 0.72,
            scree_normal_y: 0.84,
            grass_material: "showcase:alpine-turf".into(),
            scree_material: "library:rubble".into(),
            cliff_material: "showcase:cliff-rock".into(),
            splat_material: Some("showcase:alpine-terrain".into()),
            pads: Vec::new(),
            paths: Vec::new(),
            rivers: Vec::new(),
            lakes: Vec::new(),
            scatter: Vec::new(),
            scatter_clearings: Vec::new(),
            lod_distances: [65.0, 160.0],
        }
    }

    /// Lush meandering river valley (`56 m × 56 m`, `81 × 81` vertices, `6.4 m` relief).
    #[must_use]
    pub fn river_valley(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            chunk_coords: [0, 0],
            skirt_edges: [true; 4],
            size_xz: [56.0, 56.0],
            grid_resolution: [81, 81],
            height_amplitude: 6.4,
            ridge_strength: 0.36,
            terrace_strength: 0.16,
            skirt_depth: 3.2,
            skirt_floor_y: None,
            cliff_normal_y: 0.68,
            scree_normal_y: 0.82,
            grass_material: "showcase:alpine-turf".into(),
            scree_material: "showcase:riverbed".into(),
            cliff_material: "showcase:cliff-rock".into(),
            splat_material: Some("showcase:valley-terrain".into()),
            pads: Vec::new(),
            paths: Vec::new(),
            rivers: Vec::new(),
            lakes: Vec::new(),
            scatter: Vec::new(),
            scatter_clearings: Vec::new(),
            lod_distances: [75.0, 180.0],
        }
    }

    /// Rolling leaf-strewn autumn woodland floor (`32 m × 32 m`, `3.6 m` relief)
    /// with mossy hollows and exposed granite erratics.
    #[must_use]
    pub fn autumn_woodland(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            chunk_coords: [0, 0],
            skirt_edges: [true; 4],
            size_xz: [32.0, 32.0],
            grid_resolution: [57, 57],
            height_amplitude: 3.6,
            ridge_strength: 0.28,
            terrace_strength: 0.14,
            skirt_depth: 2.2,
            skirt_floor_y: None,
            cliff_normal_y: 0.70,
            scree_normal_y: 0.88,
            grass_material: "showcase:autumn-turf".into(),
            scree_material: "library:moss-carpet".into(),
            cliff_material: "showcase:cliff-rock".into(),
            splat_material: Some("showcase:autumn-terrain".into()),
            pads: Vec::new(),
            paths: Vec::new(),
            rivers: Vec::new(),
            lakes: Vec::new(),
            scatter: Vec::new(),
            scatter_clearings: Vec::new(),
            lod_distances: [55.0, 140.0],
        }
    }

    /// Arid cross-bedded red-sandstone canyon (`42 m × 42 m`, `8.8 m` terraced relief)
    /// with wind-rippled desert sand valley floor and steep Navajo sandstone cliffs.
    #[must_use]
    pub fn canyon(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            chunk_coords: [0, 0],
            skirt_edges: [true; 4],
            size_xz: [42.0, 42.0],
            grid_resolution: [65, 65],
            height_amplitude: 8.8,
            ridge_strength: 0.68,
            terrace_strength: 0.76,
            skirt_depth: 3.6,
            skirt_floor_y: None,
            cliff_normal_y: 0.86,
            scree_normal_y: 0.94,
            grass_material: "library:desert-sand".into(),
            scree_material: "library:red-sandstone".into(),
            cliff_material: "library:red-sandstone".into(),
            splat_material: Some("showcase:canyon-terrain".into()),
            pads: Vec::new(),
            paths: Vec::new(),
            rivers: Vec::new(),
            lakes: Vec::new(),
            scatter: Vec::new(),
            scatter_clearings: Vec::new(),
            lod_distances: [65.0, 165.0],
        }
    }

    /// Snow-blanketed high-altitude mountain ridge (`48 m × 48 m`, `8.2 m` relief)
    /// with wind-drifted snowpack and exposed volcanic basalt crags.
    #[must_use]
    pub fn snowy_timberline(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            chunk_coords: [0, 0],
            skirt_edges: [true; 4],
            size_xz: [48.0, 48.0],
            grid_resolution: [65, 65],
            height_amplitude: 8.2,
            ridge_strength: 0.58,
            terrace_strength: 0.22,
            skirt_depth: 3.4,
            skirt_floor_y: None,
            cliff_normal_y: 0.68,
            scree_normal_y: 0.73,
            grass_material: "library:snow".into(),
            scree_material: "library:basalt".into(),
            cliff_material: "library:basalt".into(),
            splat_material: Some("showcase:timberline-terrain".into()),
            pads: Vec::new(),
            paths: Vec::new(),
            rivers: Vec::new(),
            lakes: Vec::new(),
            scatter: Vec::new(),
            scatter_clearings: Vec::new(),
            lod_distances: [65.0, 165.0],
        }
    }

    /// Sun-warmed terraced Mediterranean limestone hillside (`34 m × 34 m`, `4.8 m` relief).
    #[must_use]
    pub fn mediterranean(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            chunk_coords: [0, 0],
            skirt_edges: [true; 4],
            size_xz: [34.0, 34.0],
            grid_resolution: [57, 57],
            height_amplitude: 4.8,
            ridge_strength: 0.36,
            terrace_strength: 0.62,
            skirt_depth: 2.5,
            skirt_floor_y: None,
            cliff_normal_y: 0.72,
            scree_normal_y: 0.84,
            grass_material: "showcase:mediterranean-turf".into(),
            scree_material: "library:rubble".into(),
            cliff_material: "showcase:cliff-rock".into(),
            splat_material: Some("showcase:mediterranean-terrain".into()),
            pads: Vec::new(),
            paths: Vec::new(),
            rivers: Vec::new(),
            lakes: Vec::new(),
            scatter: Vec::new(),
            scatter_clearings: Vec::new(),
            lod_distances: [55.0, 145.0],
        }
    }

    /// Override the unified 4-layer [`ashlar::TerrainSplat`] material key on the top surface.
    #[must_use]
    pub fn with_splat_material(mut self, material: impl Into<String>) -> Self {
        self.splat_material = Some(material.into());
        self
    }

    /// Set world grid coordinates `[chunk_x, chunk_z]` for seamless multi-chunk terrain.
    #[must_use]
    pub const fn with_chunk_coords(mut self, chunk_coords: [i32; 2]) -> Self {
        self.chunk_coords = chunk_coords;
        self
    }

    /// Configure which borders `[-Z, +Z, -X, +X]` emit vertical skirts.
    #[must_use]
    pub const fn with_skirt_edges(mut self, skirt_edges: [bool; 4]) -> Self {
        self.skirt_edges = skirt_edges;
        self
    }

    /// Append a graded [`BuildingPad`] to this terrain chunk.
    #[must_use]
    pub fn with_pad(mut self, pad: BuildingPad) -> Self {
        self.pads.push(pad);
        self
    }

    /// Append ground that [`Self::place_scatter`] keeps clear.
    #[must_use]
    pub fn with_scatter_clearing(mut self, clearing: ScatterClearing) -> Self {
        self.scatter_clearings.push(clearing);
        self
    }

    /// Append a graded [`PathSpline`] road, trail or lane to this terrain chunk.
    #[must_use]
    pub fn with_path(mut self, path: PathSpline) -> Self {
        self.paths.push(path);
        self
    }

    /// Append a carved [`RiverSpline`] channel and water ribbon to this terrain chunk.
    #[must_use]
    pub fn with_river(mut self, river: RiverSpline) -> Self {
        self.rivers.push(river);
        self
    }

    /// Append a [`Lake`]: the ground is carved for it and its surface drawn.
    #[must_use]
    pub fn with_lake(mut self, lake: Lake) -> Self {
        self.lakes.push(lake);
        self
    }

    /// Append a deterministic [`ScatterRule`] to this terrain chunk.
    #[must_use]
    pub fn with_scatter(mut self, rule: ScatterRule) -> Self {
        self.scatter.push(rule);
        self
    }

    /// Convert chunk-local `(x, z)` into continuous world XZ metres.
    #[must_use]
    pub fn world_xz(&self, x: f64, z: f64) -> [f64; 2] {
        [
            x + f64::from(self.chunk_coords[0]) * self.size_xz[0],
            z + f64::from(self.chunk_coords[1]) * self.size_xz[1],
        ]
    }

    /// Base geological + pad-graded height at world `(wx, wz)` prior to path/river carving.
    fn sample_base_world_height(&self, wx: f64, wz: f64) -> f64 {
        let freq = 1.0 / (self.size_xz[0].max(self.size_xz[1]).max(4.0) * 0.55);
        let pos = DVec2::new(wx * freq, wz * freq);
        let base_fbm = fbm2(pos, 5, self.seed);
        let ridge = ridged2(
            pos * 1.15 + DVec2::new(4.7, -3.1),
            4,
            self.seed.wrapping_add(97),
        );
        let combined = base_fbm * (1.0 - self.ridge_strength * 0.55)
            + (ridge * 2.0 - 0.85) * self.ridge_strength;
        let mut height = (combined * 0.5 + 0.45) * self.height_amplitude;

        if self.terrace_strength > 0.0 {
            let step_m = (self.height_amplitude / 4.5).max(0.6);
            let cell = (height / step_m).floor();
            let frac = (height / step_m) - cell;
            let smooth_terrace = (cell + frac * frac * (3.0 - 2.0 * frac)) * step_m;
            height += (smooth_terrace - height) * self.terrace_strength.clamp(0.0, 1.0);
        }

        for pad in &self.pads {
            let weight = pad.weight_at(wx, wz);
            if weight > 0.0 {
                height += (pad.elevation - height) * weight;
            }
        }
        height
    }

    /// Evaluate exact chunk-local terrain height `Y` in metres at `(x, z)`,
    /// incorporating seamless chunk offsets, [`BuildingPad`]s, [`PathSpline`]s,
    /// and carved [`RiverSpline`] beds.
    #[must_use]
    pub fn sample_height(&self, x: f64, z: f64) -> f64 {
        PreparedTerrain::new(self).sample_height(x, z)
    }

    /// Query the river water surface elevation `Y` in metres at chunk-local `(x, z)`
    /// if `(x, z)` lies over a [`RiverSpline`] channel (`None` on dry land).
    #[must_use]
    pub fn water_height(&self, x: f64, z: f64) -> Option<f64> {
        PreparedTerrain::new(self).water_height(x, z)
    }

    /// Metres from chunk-local `(x, z)` to the nearest water's edge, along
    /// the ground: negative over the water, where it is how far in from the
    /// edge the point lies, and infinite for a chunk with no river and no
    /// lake. It is the edge the terrain was carved to, wander and all.
    #[must_use]
    pub fn shore_distance(&self, x: f64, z: f64) -> f64 {
        let [wx, wz] = self.world_xz(x, z);
        let q = DVec2::new(wx, wz);
        let prepared = PreparedTerrain::new(self);
        let rivers = prepared
            .rivers
            .iter()
            .map(|(river, poly)| poly.river_hit(river, q).ashore());
        let lakes = self.lakes.iter().map(|lake| lake.shore_distance(q));
        rivers.chain(lakes).fold(f64::INFINITY, f64::min)
    }

    /// The water at chunk-local `(x, z)`: which way it runs and how fast, in
    /// world `[x, z]` metres a second, the white water it makes and how far
    /// its edge is. `None` on dry ground and inside a river's rock.
    #[must_use]
    pub fn water_flow(&self, x: f64, z: f64) -> Option<WaterFlow> {
        let [wx, wz] = self.world_xz(x, z);
        let flow = PreparedTerrain::new(self).flow_at(DVec2::new(wx, wz));
        (flow.edge > 0.0).then_some(flow)
    }

    /// The chunk's water as a grid, a sample every `cell` metres from its
    /// low corner to its high one: what a renderer draws the flow from and
    /// what a game drifts a thing by. `None` for a chunk with no water.
    ///
    /// The samples lie on the world's lattice when the chunk's size is a
    /// multiple of `cell`, so two chunks hold the same samples along the
    /// border they share.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a chunk's side in cells is small and positive"
    )]
    pub fn water_field(&self, cell: f64) -> Option<WaterField> {
        if self.rivers.is_empty() && self.lakes.is_empty() {
            return None;
        }
        let cell = cell.max(0.05);
        let prepared = PreparedTerrain::new(self);
        let low = self.world_xz(-self.size_xz[0] * 0.5, -self.size_xz[1] * 0.5);
        let cols = (self.size_xz[0] / cell).round() as u32 + 1;
        let rows = (self.size_xz[1] / cell).round() as u32 + 1;
        let field = WaterField::from_fn(low, cell, cols, rows, |[x, z]| {
            prepared.flow_at(DVec2::new(x, z))
        });
        (!field.is_dry()).then_some(field)
    }

    /// Estimate the analytical unit surface normal at `(x, z)` via central finite differences.
    #[must_use]
    pub fn sample_normal(&self, x: f64, z: f64) -> DVec3 {
        PreparedTerrain::new(self).sample_normal(x, z)
    }

    /// Evaluate continuous normalized 4-layer splat weights `[turf, rock, scree, road]`
    /// (`sum == 1.0`) at chunk-local `(x, z)` purely from continuous world coordinates
    /// so adjacent terrain chunks agree bit-for-bit along shared borders.
    #[must_use]
    pub fn sample_splat_weights(&self, x: f64, z: f64) -> [f32; 4] {
        PreparedTerrain::new(self).sample_splat_weights(x, z)
    }

    /// Compute a terrain-seated [`Pose`] at chunk-local `(x, z)` that samples an
    /// 8-point perimeter ring of `footprint_radius` metres to sink wide props into
    /// downhill slopes and convex ridges while blending their up-axis toward the
    /// smoothed local terrain normal by `slope_align` (`0.0 = vertical`, `1.0 = flush`).
    pub fn embed_pose(
        &self,
        x: f64,
        z: f64,
        yaw: f64,
        footprint_radius: f64,
        sink: f64,
        slope_align: f64,
    ) -> Pose {
        let prepared = PreparedTerrain::new(self);
        let center_h = prepared.sample_height(x, z);
        let r = footprint_radius.max(0.0);
        let align = slope_align.clamp(0.0, 1.0);

        let (min_h, mean_h, avg_n) = if r > 1e-4 {
            let mut min_h = center_h;
            let mut sum_h = center_h;
            let mut sum_n = prepared.sample_normal(x, z) * 2.0;
            for dir_idx in 0..8_u32 {
                let ang = f64::from(dir_idx) * (std::f64::consts::TAU / 8.0);
                let (sin_a, cos_a) = ang.sin_cos();
                let sx = x + cos_a * r;
                let sz = z + sin_a * r;
                let sh = prepared.sample_height(sx, sz);
                min_h = min_h.min(sh);
                sum_h += sh;
                sum_n += prepared.sample_normal(sx, sz);
            }
            (
                min_h,
                sum_h / 9.0,
                sum_n.try_normalize().unwrap_or(DVec3::Y),
            )
        } else {
            (center_h, center_h, prepared.sample_normal(x, z))
        };

        let base_h = center_h.min(mean_h);
        let slope_drop = (base_h - min_h).max(0.0) * (0.48 * (1.0 - 0.62 * align));
        let y = base_h - slope_drop - sink;
        let tilted_up = DVec3::Y
            .lerp(avg_n, align)
            .try_normalize()
            .unwrap_or(DVec3::Y);
        let rot = DQuat::from_rotation_arc(DVec3::Y, tilted_up) * DQuat::from_rotation_y(yaw);
        Pose::at([x, y, z]).rotated(rot)
    }

    /// Sample an [`ashlar::TerrainPatch`] starting at `origin` with grid spacing
    /// `step` metres across `counts = [nx, nz]` vertices so [`ashlar::fit_ground`]
    /// grounds buildings onto this exact terrain surface.
    ///
    /// # Errors
    ///
    /// Returns [`ashlar::GroundError`] if `step <= 0` or `counts` are `< 2`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "terrain grid indices are small integers (<= 1025)"
    )]
    pub fn terrain_patch(
        &self,
        origin: [f64; 2],
        step: f64,
        counts: [usize; 2],
    ) -> Result<TerrainPatch, ashlar::GroundError> {
        let prepared = PreparedTerrain::new(self);
        let [nx, nz] = counts;
        let mut heights = Vec::with_capacity(nx.saturating_mul(nz));
        for iz in 0..nz {
            let z = origin[1] + (iz as f64) * step;
            for ix in 0..nx {
                let x = origin[0] + (ix as f64) * step;
                heights.push(prepared.sample_height(x, z));
            }
        }
        TerrainPatch::new(origin, step, counts, heights)
    }

    /// Deterministically sample `(Pose, scale)` placements for `rule`, avoiding
    /// [`BuildingPad`] interiors/margins, [`PathSpline`] lanes, [`RiverSpline`]
    /// channels, and slopes steeper than `rule.max_slope_degrees`.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        clippy::many_single_char_names,
        reason = "positive grid counts and deterministic lattice coordinates over finite chunk dimensions"
    )]
    pub fn sample_scatter(&self, rule: &ScatterRule, rule_seed: u64) -> Vec<(Pose, f64)> {
        let prepared = PreparedTerrain::new(self);
        let spacing = rule.spacing.max(0.5);
        let half_x = self.size_xz[0] * 0.5 - spacing * 0.45;
        let half_z = self.size_xz[1] * 0.5 - spacing * 0.45;
        if half_x <= 0.0 || half_z <= 0.0 {
            return Vec::new();
        }
        let cols = ((half_x * 2.0) / spacing).floor().max(1.0) as usize;
        let rows = ((half_z * 2.0) / spacing).floor().max(1.0) as usize;
        let min_normal_y = rule.max_slope_degrees.clamp(0.0, 89.0).to_radians().cos();

        // Every cell that passes is a candidate with a hashed rank; the cap keeps
        // the lowest ranks, so a capped rule thins evenly over the chunk instead of
        // filling the first rows of the scan and leaving the rest bare.
        let mut candidates: Vec<(f64, (Pose, f64))> = Vec::new();
        for rz in 0..rows {
            for cx in 0..cols {
                let s = self
                    .seed
                    .wrapping_add(rule_seed)
                    .wrapping_add((rz as u64) * 7919 + (cx as u64) * 104_729);
                // Keep ~68% occupancy so natural clearings form organically.
                if hash2(cx as i64, rz as i64, s) > 0.68 {
                    continue;
                }
                let jx = (hash2(cx as i64 + 17, rz as i64 + 31, s) - 0.5) * spacing * 0.76;
                let jz = (hash2(cx as i64 + 53, rz as i64 + 89, s) - 0.5) * spacing * 0.76;
                let x = -half_x + (cx as f64 + 0.5) * ((half_x * 2.0) / cols as f64) + jx;
                let z = -half_z + (rz as f64 + 0.5) * ((half_z * 2.0) / rows as f64) + jz;
                let [wx, wz] = self.world_xz(x, z);

                if self.pads.iter().any(|pad| pad.weight_at(wx, wz) > 0.12) {
                    continue;
                }
                if prepared.encroaches_corridor(wx, wz) {
                    continue;
                }
                let n = prepared.sample_normal(x, z);
                if n.y < min_normal_y {
                    continue;
                }
                let y = prepared.sample_height(x, z);
                let yaw = hash2(cx as i64 + 101, rz as i64 + 211, s) * std::f64::consts::TAU;
                let t_scale = hash2(cx as i64 + 307, rz as i64 + 401, s);
                let scale =
                    rule.scale_range[0] + (rule.scale_range[1] - rule.scale_range[0]) * t_scale;
                let rank = hash2(cx as i64 + 613, rz as i64 + 727, s);
                candidates.push((
                    rank,
                    (
                        Pose::at([x, y, z]).rotated(DQuat::from_rotation_y(yaw)),
                        scale.max(0.05),
                    ),
                ));
            }
        }
        thin_to_cap(candidates, rule.max_count)
    }

    /// Place every layer of `strata` on this chunk, one [`PlacedLayer`] per layer in
    /// the order given, a layer without points included.
    ///
    /// Each stratum has a lattice in world XZ with one jittered candidate per cell,
    /// hashed from `seed`, the stratum's id and the cell's world coordinates.
    /// Neither [`Self::seed`] nor [`Self::chunk_coords`] enters the hash, and a
    /// candidate belongs to the chunk whose square contains it. Chunks of one world
    /// placed with one `seed` therefore tile: no point twice, none missing at a border.
    ///
    /// A candidate carries a threshold in `0.0..1.0`. The layers of its stratum stack
    /// their densities at the candidate in order, and the layer whose span holds the
    /// threshold claims it. Raising a density adds points and moves none. Where the
    /// densities sum past `1.0`, later layers get what is left.
    ///
    /// Candidates on a [`BuildingPad`] or in a road or river corridor are dropped,
    /// as [`Self::sample_scatter`] drops them, but that a layer which wades
    /// ([`ScatterDensity::wade`]) keeps those of the river's; how much of a pad's apron counts
    /// is the stratum's [`ScatterStratum::pad_weight`]. Every density is
    /// multiplied by what [`Self::scatter_clearings`] leave of it at the
    /// candidate, the least share where two overlap.
    ///
    /// ```
    /// use ashlar_terrain::{
    ///     ScatterDensity, ScatterLayer, ScatterPatch, ScatterStratum, TerrainSpec,
    /// };
    ///
    /// let spec = TerrainSpec::autumn_woodland("terrain:chunk-0-0", 42);
    /// let fern = ScatterDensity::new(0.5)
    ///     .with_splat([1.0, 0.0, 0.2, 0.0])
    ///     .with_slope([20.0, 35.0])
    ///     .with_patch(ScatterPatch::new(6.0, 0.8));
    /// let floor = ScatterStratum::new("floor", 0.5)
    ///     .with_layer(ScatterLayer::new("fern", "plants/fern", fern))
    ///     .with_layer(ScatterLayer::new("heath", "plants/heath", ScatterDensity::new(0.3)));
    /// let placed = spec.place_scatter(&[floor], 7)?;
    /// assert_eq!(placed.len(), 2);
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError`] with the path of the first field that is empty,
    /// duplicated, non-finite, out of range or reversed, and for a `footprint` that
    /// puts more than 16,777,216 cells on the chunk.
    pub fn place_scatter(
        &self,
        strata: &[ScatterStratum],
        seed: u64,
    ) -> Result<Vec<PlacedLayer>, ValidationError> {
        validate_scatter_strata(strata)?;
        validate_scatter_clearings(&self.scatter_clearings)?;
        if self.size_xz.iter().any(|&s| !s.is_finite() || s <= 0.0) {
            return Err(ValidationError {
                path: "size_xz".into(),
                reason: "terrain chunk size_xz must be finite and > 0 to place scatter".into(),
            });
        }
        let prepared = PreparedTerrain::new(self);
        let mut placed = Vec::with_capacity(strata.iter().map(|s| s.layers.len()).sum());
        for (index, stratum) in strata.iter().enumerate() {
            prepared.place_stratum(stratum, index, seed, &mut placed)?;
        }
        Ok(placed)
    }

    /// Gather what [`Self::place_scatter`] placed on this chunk into the cooked
    /// file a game reads without this crate.
    ///
    /// `strata` are the strata `placed` came from. They give the file each
    /// stratum's footprint and each layer's scale range, which a [`PlacedLayer`]
    /// does not carry. Positions narrow to `f32` here and are quantised by
    /// [`ScatterFile::encode`]; a point's [`ScatterPoint::cell`] is not stored and
    /// [`ScatterFile::cell`] answers it.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError`] for a chunk that is not square, and with the
    /// path of the first layer of `placed` that is not the layer `strata` has at
    /// that place.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "chunk-local metres, a turn, a scale and a unit rank narrow to the f32 a file point holds"
    )]
    pub fn scatter_file(
        &self,
        strata: &[ScatterStratum],
        placed: &[PlacedLayer],
    ) -> Result<ScatterFile, ValidationError> {
        if self.size_xz[0].to_bits() != self.size_xz[1].to_bits() {
            return Err(scatter_error(
                "size_xz".into(),
                "a scatter file covers a square chunk",
            ));
        }
        let expected: usize = strata.iter().map(|stratum| stratum.layers.len()).sum();
        if placed.len() != expected {
            return Err(ValidationError {
                path: "placed".into(),
                reason: format!(
                    "{} placed layers for strata that hold {expected}",
                    placed.len()
                ),
            });
        }
        let mut layers = Vec::with_capacity(placed.len());
        let mut placed_layers = placed.iter().enumerate();
        for (s, stratum) in strata.iter().enumerate() {
            for layer in &stratum.layers {
                let Some((at, from)) = placed_layers.next() else {
                    break;
                };
                if from.stratum != stratum.id || from.layer != layer.id {
                    return Err(ValidationError {
                        path: format!("placed[{at}]"),
                        reason: format!(
                            "is layer {:?} of stratum {:?} where the strata have {:?} of {:?}",
                            from.layer, from.stratum, layer.id, stratum.id
                        ),
                    });
                }
                layers.push(ScatterFileLayer {
                    stratum: u32::try_from(s).unwrap_or(u32::MAX),
                    id: from.layer.clone(),
                    species: from.species.clone(),
                    scale_range: layer.scale_range,
                    points: from
                        .points
                        .iter()
                        .map(|point| ScatterInstance {
                            position: point.position.map(|v| v as f32),
                            yaw: point.yaw as f32,
                            scale: point.scale as f32,
                            rank: point.rank as f32,
                            seed: (point.seed >> 16) as u16,
                            normal: point.normal.map(|v| v as f32),
                        })
                        .collect(),
                });
            }
        }
        Ok(ScatterFile {
            coords: self.chunk_coords,
            chunk_size: self.size_xz[0],
            strata: strata
                .iter()
                .map(|stratum| ScatterFileStratum {
                    id: stratum.id.clone(),
                    footprint: stratum.footprint,
                })
                .collect(),
            layers,
        })
    }
}

/// Most lattice cells one stratum may put on a chunk.
const SCATTER_MAX_CELLS: f64 = 16_777_216.0;

/// Share of a lattice cell's side a candidate may land in, centred in the cell,
/// so two candidates are never closer than a fifth of the footprint.
const SCATTER_JITTER: f64 = 0.8;

fn scatter_error(path: String, reason: &str) -> ValidationError {
    ValidationError {
        path,
        reason: reason.into(),
    }
}

/// Whether `values` are all finite and none is below the one before it.
fn ascending(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite()) && values.windows(2).all(|pair| pair[0] <= pair[1])
}

fn validate_scatter_strata(strata: &[ScatterStratum]) -> Result<(), ValidationError> {
    for (s, stratum) in strata.iter().enumerate() {
        let at = format!("strata[{s}]");
        if stratum.id.is_empty() {
            return Err(scatter_error(
                format!("{at}.id"),
                "scatter stratum id is empty",
            ));
        }
        if strata[..s].iter().any(|other| other.id == stratum.id) {
            return Err(ValidationError {
                path: format!("{at}.id"),
                reason: format!("scatter stratum id {:?} is used twice", stratum.id),
            });
        }
        if !stratum.footprint.is_finite() || stratum.footprint <= 0.0 {
            return Err(scatter_error(
                format!("{at}.footprint"),
                "scatter footprint must be finite and > 0",
            ));
        }
        if !(stratum.pad_weight.is_finite() && (0.0..=1.0).contains(&stratum.pad_weight)) {
            return Err(scatter_error(
                format!("{at}.pad_weight"),
                "scatter pad_weight must lie in 0..=1",
            ));
        }
        for (l, layer) in stratum.layers.iter().enumerate() {
            let at = format!("{at}.layers[{l}]");
            if layer.id.is_empty() {
                return Err(scatter_error(
                    format!("{at}.id"),
                    "scatter layer id is empty",
                ));
            }
            if stratum.layers[..l].iter().any(|other| other.id == layer.id) {
                return Err(ValidationError {
                    path: format!("{at}.id"),
                    reason: format!(
                        "scatter layer id {:?} is used twice in its stratum",
                        layer.id
                    ),
                });
            }
            if layer.species.is_empty() {
                return Err(scatter_error(
                    format!("{at}.species"),
                    "scatter layer species is empty",
                ));
            }
            if !ascending(&layer.scale_range) || layer.scale_range[0] <= 0.0 {
                return Err(scatter_error(
                    format!("{at}.scale_range"),
                    "scatter scale_range must be finite, > 0 and not reversed",
                ));
            }
            validate_scatter_density(&layer.density, &format!("{at}.density"))?;
        }
    }
    Ok(())
}

fn validate_scatter_clearings(clearings: &[ScatterClearing]) -> Result<(), ValidationError> {
    for (c, clearing) in clearings.iter().enumerate() {
        clearing.validate(&format!("scatter_clearings[{c}]"))?;
    }
    Ok(())
}

impl ScatterClearing {
    /// Check the clearing's fields as [`TerrainSpec::place_scatter`] does,
    /// naming a field under `at`: a caller that hands the terrain clearings
    /// of its own making checks the author's first, under the author's path.
    ///
    /// # Errors
    ///
    /// A centre, half-extent or yaw that is not finite, or a half-extent,
    /// bare ground, margin or raggedness below zero.
    pub fn validate(&self, at: &str) -> Result<(), ValidationError> {
        let clearing = self;
        if !clearing.center_xz.iter().all(|v| v.is_finite()) {
            return Err(scatter_error(
                format!("{at}.center_xz"),
                "scatter clearing center_xz must be finite",
            ));
        }
        if !clearing
            .half_extents_xz
            .iter()
            .all(|v| v.is_finite() && *v >= 0.0)
        {
            return Err(scatter_error(
                format!("{at}.half_extents_xz"),
                "scatter clearing half_extents_xz must be finite and >= 0",
            ));
        }
        if !clearing.yaw.is_finite() {
            return Err(scatter_error(
                format!("{at}.yaw"),
                "scatter clearing yaw must be finite",
            ));
        }
        if !clearing.bare.is_finite() || clearing.bare < 0.0 {
            return Err(scatter_error(
                format!("{at}.bare"),
                "scatter clearing bare must be finite and >= 0",
            ));
        }
        if !clearing.margin.is_finite() || clearing.margin < 0.0 {
            return Err(scatter_error(
                format!("{at}.margin"),
                "scatter clearing margin must be finite and >= 0",
            ));
        }
        if !clearing.ragged.is_finite() || clearing.ragged < 0.0 {
            return Err(scatter_error(
                format!("{at}.ragged"),
                "scatter clearing ragged must be finite and >= 0",
            ));
        }
        Ok(())
    }
}

fn validate_scatter_density(density: &ScatterDensity, at: &str) -> Result<(), ValidationError> {
    let unit = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
    if !unit(density.base) {
        return Err(scatter_error(
            format!("{at}.base"),
            "scatter density base must lie in 0..=1",
        ));
    }
    if let Some(channel) = density.splat.iter().position(|&w| !unit(w)) {
        return Err(scatter_error(
            format!("{at}.splat[{channel}]"),
            "scatter density splat weight must lie in 0..=1",
        ));
    }
    let [gentle, steep] = density.slope_degrees;
    if !ascending(&density.slope_degrees) || gentle < 0.0 || steep > 90.0 {
        return Err(scatter_error(
            format!("{at}.slope_degrees"),
            "scatter density slope_degrees must lie in 0..=90 and not be reversed",
        ));
    }
    if let Some(height) = density.height
        && !ascending(&height)
    {
        return Err(scatter_error(
            format!("{at}.height"),
            "scatter density height must be four finite values in ascending order",
        ));
    }
    if let Some(shore) = density.shore
        && (!ascending(&shore) || shore[0] < 0.0)
    {
        return Err(scatter_error(
            format!("{at}.shore"),
            "scatter density shore must be finite, >= 0 and not reversed",
        ));
    }
    if let Some(wade) = density.wade
        && !(wade.is_finite() && wade >= 0.0)
    {
        return Err(scatter_error(
            format!("{at}.wade"),
            "scatter density wade must be finite and >= 0",
        ));
    }
    if let Some(road) = density.road
        && (!ascending(&road) || road[0] < 0.0)
    {
        return Err(scatter_error(
            format!("{at}.road"),
            "scatter density road must be finite, >= 0 and not reversed",
        ));
    }
    if let Some(patch) = density.patch {
        if !patch.size.is_finite() || patch.size <= 0.0 {
            return Err(scatter_error(
                format!("{at}.patch.size"),
                "scatter patch size must be finite and > 0",
            ));
        }
        if !unit(patch.strength) {
            return Err(scatter_error(
                format!("{at}.patch.strength"),
                "scatter patch strength must lie in 0..=1",
            ));
        }
    }
    Ok(())
}

/// What the terrain answers at one scatter candidate, each answer worked out once
/// and only when a density asks for it.
struct ScatterSite<'p, 'a> {
    prepared: &'p PreparedTerrain<'a>,
    world: DVec2,
    local: DVec2,
    height: Option<f64>,
    normal: Option<DVec3>,
    splat: Option<[f32; 4]>,
    bank_distance: Option<f64>,
    road_distance: Option<f64>,
    /// Where the site lies in a river's corridor, by [`PreparedTerrain::in_the_wet`].
    wet: Option<f64>,
}

impl<'p, 'a> ScatterSite<'p, 'a> {
    const fn new(prepared: &'p PreparedTerrain<'a>, world: DVec2, local: DVec2) -> Self {
        Self {
            prepared,
            world,
            local,
            height: None,
            normal: None,
            splat: None,
            bank_distance: None,
            road_distance: None,
            wet: None,
        }
    }

    fn height(&mut self) -> f64 {
        let (prepared, world) = (self.prepared, self.world);
        *self
            .height
            .get_or_insert_with(|| prepared.sample_world_height(world.x, world.y))
    }

    /// The terrain's unit normal here, sampled once for the slope term of every
    /// density and for the point that is placed.
    fn normal(&mut self) -> DVec3 {
        let (prepared, local) = (self.prepared, self.local);
        *self
            .normal
            .get_or_insert_with(|| prepared.sample_normal(local.x, local.y))
    }

    /// The fraction of candidates `rule` claims here; cheap terms first, and
    /// nothing more is sampled once the product is zero.
    fn density(&mut self, rule: &ScatterDensity, patch_seed: u64) -> f64 {
        let mut density = rule.base;
        // In a river's corridor a layer has its density only as far out as it wades.
        let kept_dry = self
            .wet
            .is_some_and(|at| !rule.wade.is_some_and(|reach| at >= -reach));
        if density <= 0.0 || kept_dry {
            return 0.0;
        }
        if let Some(patch) = rule.patch {
            let noise = value2(self.world / patch.size, patch_seed);
            let stand = smoothstep_f64(0.35, 0.65, noise);
            density *= 1.0 - patch.strength * (1.0 - stand);
        }
        if density > 0.0
            && let Some([zero_below, full_from, full_to, zero_above]) = rule.height
        {
            let y = self.height();
            density *= ramp_up(zero_below, full_from, y) * ramp_down(full_to, zero_above, y);
        }
        if density > 0.0
            && let Some([full_within, zero_beyond]) = rule.shore
        {
            let (prepared, world) = (self.prepared, self.world);
            let distance = *self
                .bank_distance
                .get_or_insert_with(|| prepared.bank_distance(world));
            density *= ramp_down(full_within, zero_beyond, distance);
        }
        if density > 0.0
            && let Some([zero_within, full_beyond]) = rule.road
        {
            let (prepared, world) = (self.prepared, self.world);
            let distance = *self
                .road_distance
                .get_or_insert_with(|| prepared.road_distance(world));
            density *= ramp_up(zero_within, full_beyond, distance);
        }
        let [gentle, steep] = rule.slope_degrees;
        if density > 0.0 && gentle < 90.0 {
            let slope = self.normal().y.clamp(-1.0, 1.0).acos().to_degrees();
            density *= ramp_down(gentle, steep, slope);
        }
        if density > 0.0 {
            let least = rule.splat.iter().copied().fold(f64::INFINITY, f64::min);
            let most = rule.splat.iter().copied().fold(0.0, f64::max);
            density *= if most <= least {
                most
            } else {
                let (prepared, local) = (self.prepared, self.local);
                let weights = *self
                    .splat
                    .get_or_insert_with(|| prepared.sample_splat_weights(local.x, local.y));
                let dot: f64 = (0..4).map(|i| rule.splat[i] * f64::from(weights[i])).sum();
                dot.clamp(0.0, 1.0)
            };
        }
        density
    }
}

/// What `clearings` leave of a density at world `(x, z)`: the least share of any,
/// and `1.0` where none reaches.
fn open_share(clearings: &[&ScatterClearing], x: f64, z: f64) -> f64 {
    clearings
        .iter()
        .fold(1.0_f64, |open, clearing| open.min(clearing.share_at(x, z)))
}

/// `0.0` at or below `zero`, `1.0` at or above `full`, a smoothstep between.
fn ramp_up(zero: f64, full: f64, x: f64) -> f64 {
    if x >= full {
        1.0
    } else if x <= zero {
        0.0
    } else {
        smoothstep_f64(zero, full, x)
    }
}

/// `1.0` at or below `full`, `0.0` at or above `zero`, a smoothstep between.
fn ramp_down(full: f64, zero: f64, x: f64) -> f64 {
    if x <= full {
        1.0
    } else if x >= zero {
        0.0
    } else {
        1.0 - smoothstep_f64(full, zero, x)
    }
}

/// FNV-1a over `text`, so an id hashes the same on every machine and toolchain.
fn hash_text(text: &str) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325_u64;
    for byte in text.bytes() {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// The `SplitMix64` finalizer.
const fn mix64(mut h: u64) -> u64 {
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

struct PreparedPoly {
    pts: Vec<DVec2>,
    min: DVec2,
    max: DVec2,
    /// The polyline's length, in metres.
    length: f64,
    /// Metres along the polyline to each of its points.
    arc: Vec<f64>,
    /// How sharply the line turns at each point, 1 / metres: positive where
    /// it turns to the right of the way it runs.
    turn: Vec<f64>,
}

/// Where a point lies against a river: [`PreparedPoly::river_hit`].
#[derive(Clone, Copy, Debug)]
struct RiverHit {
    /// Metres to the centreline.
    dist: f64,
    /// Share of the river's length, from upstream.
    along: f64,
    /// The way the river runs there.
    tan: DVec2,
    /// Which side the point is on: 1 to the right of the way the river runs.
    side: f64,
    /// Metres from the centreline to the water's edge on that side.
    half: f64,
    /// Where the deepest line lies across the channel, `-0.8..=0.8` of the
    /// half width, on the scale `across` is on.
    thalweg: f64,
}

impl RiverHit {
    /// Where the point lies across the channel, 0 at the centreline and 1
    /// at the water's edge on its side, signed by the side.
    fn across(&self) -> f64 {
        self.side * self.dist / self.half.max(1e-6)
    }

    /// The same about the deepest line: 0 over it, -1 and 1 at the edges.
    fn off_thalweg(&self) -> f64 {
        let across = self.across().clamp(-1.0, 1.0);
        let offset = across - self.thalweg;
        if offset >= 0.0 {
            offset / (1.0 - self.thalweg).max(1e-6)
        } else {
            offset / (1.0 + self.thalweg).max(1e-6)
        }
    }

    /// Metres from the point to the water's edge: negative over the water.
    fn ashore(&self) -> f64 {
        self.dist - self.half
    }
}

impl PreparedPoly {
    fn from_points(points: &[[f64; 2]], expand: f64) -> Self {
        let pts = spline_centreline(points);
        let mut min = DVec2::splat(f64::INFINITY);
        let mut max = DVec2::splat(f64::NEG_INFINITY);
        for &p in &pts {
            min = min.min(p);
            max = max.max(p);
        }
        let mut arc = Vec::with_capacity(pts.len());
        let mut length = 0.0;
        for (k, &p) in pts.iter().enumerate() {
            if k > 0 {
                length += p.distance(pts[k - 1]);
            }
            arc.push(length);
        }
        // The turn at a point, from the pieces three points either side of
        // it, so one kink of the resampled line does not read as a bend.
        let turn = (0..pts.len())
            .map(|k| {
                let (a, b) = (
                    k.saturating_sub(3),
                    (k + 3).min(pts.len().saturating_sub(1)),
                );
                if a == k || b == k {
                    return 0.0;
                }
                let before = (pts[k] - pts[a]).try_normalize().unwrap_or(DVec2::X);
                let after = (pts[b] - pts[k]).try_normalize().unwrap_or(DVec2::X);
                let span = (arc[b] - arc[a]).max(1e-6) * 0.5;
                // Turning right is turning toward `(tan.y, -tan.x)`.
                -before.perp_dot(after).clamp(-1.0, 1.0).asin() / span
            })
            .collect();
        let pad = DVec2::splat(expand.max(0.0));
        Self {
            pts,
            min: min - pad,
            max: max + pad,
            length: length.max(1e-9),
            arc,
            turn,
        }
    }

    fn contains_aabb(&self, q: DVec2) -> bool {
        q.x >= self.min.x && q.x <= self.max.x && q.y >= self.min.y && q.y <= self.max.y
    }

    /// The point, the way the line runs and its turn, `along` it.
    fn at(&self, along: f64) -> (DVec2, DVec2, f64) {
        if self.pts.len() < 2 {
            return (
                self.pts.first().copied().unwrap_or(DVec2::ZERO),
                DVec2::X,
                0.0,
            );
        }
        let metres = along.clamp(0.0, 1.0) * self.length;
        let next = self
            .arc
            .partition_point(|&arc| arc <= metres)
            .clamp(1, self.pts.len() - 1);
        let (from, to) = (self.pts[next - 1], self.pts[next]);
        let share = ((metres - self.arc[next - 1])
            / (self.arc[next] - self.arc[next - 1]).max(1e-9))
        .clamp(0.0, 1.0);
        (
            from.lerp(to, share),
            (to - from).try_normalize().unwrap_or(DVec2::X),
            self.turn[next - 1] + (self.turn[next] - self.turn[next - 1]) * share,
        )
    }

    /// How much of the wander a river's banks keep `along` it: none in the
    /// middle of a steady stretch.
    fn loose(banks: &RiverBanks, along: f64) -> f64 {
        banks.steady.iter().fold(1.0, |loose: f64, [at, span]| {
            let s = ((along - at).abs() / (span * 0.5).max(1e-9)).min(1.0);
            loose.min(s * s * (3.0 - 2.0 * s))
        })
    }

    /// Metres from the centreline to the water's edge `along` the river on
    /// `side`, and where the deepest line lies across the channel there.
    fn banks_at(&self, river: &RiverSpline, along: f64, side: f64) -> (f64, f64) {
        let half = river.half_width_at(along);
        let Some(banks) = &river.banks else {
            return (half, 0.0);
        };
        let loose = Self::loose(banks, along);
        let s = along * self.length / banks.reach.max(0.5);
        // Each bank has its own line of noise, so one holds while the other
        // gives.
        let lane = if side >= 0.0 { 11.5 } else { 47.5 };
        let bay = |s: f64, lane: f64, seed: u64| {
            (value2(DVec2::new(s, lane), seed) - 0.5) * 1.5
                + (value2(DVec2::new(s * 2.7, lane + 3.0), seed ^ 0x51) - 0.5) * 0.5
        };
        let (_, _, turn) = self.at(along);
        // On a bend the water keeps to the outside: the deepest line moves
        // there and the inside bank comes in over its shoal.
        let bend = (turn * half * 4.0).clamp(-0.6, 0.6) * loose;
        let inside = (bend * side).max(0.0);
        let wander =
            banks.wander.clamp(0.0, 0.6) * loose * bay(s, lane, banks.seed).clamp(-1.0, 1.0);
        let thalweg =
            (banks.thalweg.clamp(0.0, 0.8) * loose * bay(s * 0.6, 83.5, banks.seed) * 1.6 - bend)
                .clamp(-0.8, 0.8);
        ((half * (1.0 + wander - 0.35 * inside)).max(0.2), thalweg)
    }

    /// Where `q` lies against `river`, whose centreline this is.
    fn river_hit(&self, river: &RiverSpline, q: DVec2) -> RiverHit {
        let (dist, point, tan, along) = polyline_closest(&self.pts, q);
        let right = DVec2::new(tan.y, -tan.x);
        let side = if (q - point).dot(right) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let (half, thalweg) = self.banks_at(river, along, side);
        RiverHit {
            dist,
            along,
            tan,
            side,
            half,
            thalweg,
        }
    }

    /// Where `rock` of `river` stands.
    fn rock_site(&self, river: &RiverSpline, rock: &RiverRock) -> RockSite {
        let (point, tan, _) = self.at(rock.along);
        let side = if rock.across >= 0.0 { 1.0 } else { -1.0 };
        let (half, _) = self.banks_at(river, rock.along, side);
        let at = point + DVec2::new(tan.y, -tan.x) * (rock.across.clamp(-1.0, 1.0) * half);
        RockSite {
            xz: at.to_array(),
            radius: rock.radius,
            downstream: tan.to_array(),
        }
    }
}

/// A river measured once, as the terrain carves it: where its water's edge
/// lies and how high its water stands at a point of the world.
///
/// The edge is the one [`generate_terrain`] cuts, through a [`RiverNarrows`]
/// and along banks that wander, and the level is the water's above and below
/// each [`RiverFall`]. A content step that places things by a river asks this
/// and not the river's ruled width and even fall.
///
/// ```
/// use ashlar_terrain::{RiverCourse, RiverSpline};
///
/// let river = RiverSpline::new(
///     vec![[-30.0, 0.0], [30.0, 0.0]],
///     4.0,
///     1.0,
///     2.0,
///     [3.0, 1.0],
///     "riverbed",
///     "water",
/// )
/// .with_narrows(0.5, 0.2, 10.0);
/// let course = RiverCourse::new(&river);
/// // Mid-river the channel is 10 m wide, so 4 m off the centreline is water.
/// assert!(course.shore_distance([0.0, 4.0]) < 0.0);
/// assert!(course.shore_distance([-25.0, 4.0]) > 0.0);
/// assert!((course.water_level([0.0, 0.0]) - 2.0).abs() < 1e-9);
/// ```
pub struct RiverCourse<'a> {
    river: &'a RiverSpline,
    poly: PreparedPoly,
}

impl<'a> RiverCourse<'a> {
    /// Measure `river` out along its centreline.
    #[must_use]
    pub fn new(river: &'a RiverSpline) -> Self {
        Self {
            river,
            poly: PreparedPoly::from_points(&river.points, 0.0),
        }
    }

    /// Metres from world `[x, z]` to the water's edge: negative over the
    /// water, and infinite for a river of fewer than two points.
    #[must_use]
    pub fn shore_distance(&self, xz: [f64; 2]) -> f64 {
        if self.poly.pts.len() < 2 {
            return f64::INFINITY;
        }
        self.poly.river_hit(self.river, DVec2::from(xz)).ashore()
    }

    /// The water's level, world `Y` in metres, at the point of the river
    /// nearest world `[x, z]`: [`TerrainSpec::water_height`]'s answer over
    /// the water, and the level of the water beside it for a point ashore.
    #[must_use]
    pub fn water_level(&self, xz: [f64; 2]) -> f64 {
        let hit = self.poly.river_hit(self.river, DVec2::from(xz));
        self.river
            .level_hit(self.poly.length, hit.along, hit.dist, hit.half)
    }
}

struct PreparedTerrain<'a> {
    spec: &'a TerrainSpec,
    paths: Vec<(&'a PathSpline, PreparedPoly)>,
    rivers: Vec<(&'a RiverSpline, PreparedPoly)>,
    /// What every sample of a river's water asks the same, one for each of
    /// [`Self::rivers`] and in its order, so a water field or a ribbon does
    /// not resample the spline at each texel or vertex.
    flows: Vec<RiverFlow<'a>>,
    /// Every rock the water runs round, where it stands: the rivers' own
    /// and the stones in the lips of their sheer falls.
    rocks: Vec<RockSite>,
    /// The rivers' own rocks, which the bed mounds under. A lip's stones
    /// stand on its sill.
    mounds: Vec<RockSite>,
}

/// A river's mid-channel speed and its sheer falls, worked out once.
struct RiverFlow<'a> {
    /// [`RiverSpline::base_speed`].
    base_speed: f64,
    sheers: Vec<fall::Sheer<'a>>,
}

impl<'a> PreparedTerrain<'a> {
    fn new(spec: &'a TerrainSpec) -> Self {
        let paths = spec
            .paths
            .iter()
            .filter(|p| p.points.len() >= 2)
            .map(|p| {
                let reach = p.width.max(0.2) * 0.5 + p.blend_margin.max(0.1) + 0.5;
                (p, PreparedPoly::from_points(&p.points, reach))
            })
            .collect();
        let rivers = spec
            .rivers
            .iter()
            .filter(|r| r.points.len() >= 2)
            .map(|r| {
                let ground = r
                    .falls
                    .iter()
                    .fold(0.0_f64, |most, fall| most.max(fall.ground));
                let reach = r.widest_half() + r.bank_margin.max(0.25).max(ground) + 1.0;
                (r, PreparedPoly::from_points(&r.points, reach))
            })
            .collect::<Vec<(&RiverSpline, PreparedPoly)>>();
        let flows = rivers
            .iter()
            .map(|(river, poly)| RiverFlow {
                base_speed: river.base_speed_over(poly.length),
                sheers: fall::Sheer::of(river, poly),
            })
            .collect::<Vec<RiverFlow<'a>>>();
        // A river's own rocks, and the stones in the lip of each sheer fall.
        let rocks = rivers
            .iter()
            .zip(&flows)
            .flat_map(|((river, poly), flow)| {
                river
                    .rocks
                    .iter()
                    .map(|rock| poly.rock_site(river, rock))
                    .chain(flow.sheers.iter().flat_map(fall::Sheer::lip_sites))
            })
            .collect();
        let mounds = rivers
            .iter()
            .flat_map(|(river, poly)| river.rocks.iter().map(|rock| poly.rock_site(river, rock)))
            .collect();
        Self {
            spec,
            paths,
            rivers,
            flows,
            rocks,
            mounds,
        }
    }

    /// The water at world `q`: which way it runs and how fast, the white
    /// water it makes and how far its edge is. Dry ground is the default,
    /// with no edge.
    ///
    /// A river runs along its centreline, fastest over its deepest line and
    /// still at its banks, faster where it is narrow, and it follows a bank
    /// that moves in or out. Round a rock it parts as an ideal fluid does
    /// round a cylinder, and behind the rock it is slack, turns back on
    /// itself a little and is white. A lake stands still.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "metres and metres a second narrow from f64 to a texel's f32"
    )]
    fn flow_at(&self, q: DVec2) -> WaterFlow {
        let mut best = WaterFlow::default();
        let mut best_edge = 0.0_f64;
        for ((river, poly), flow) in self.rivers.iter().zip(&self.flows) {
            if !poly.contains_aabb(q) {
                continue;
            }
            let hit = poly.river_hit(river, q);
            let mut edge = -hit.ashore();
            if edge <= 0.0 {
                continue;
            }
            let off = hit.off_thalweg().clamp(-1.0, 1.0);
            let (other, _) = poly.banks_at(river, hit.along, -hit.side);
            let squeeze = river.width.max(0.4) / (hit.half + other).max(0.4);
            let open = (1.0 - off * off).max(0.0);
            let speed = (flow.base_speed
                * squeeze
                * 1.15
                * open.powf(0.6)
                * river.pace_at(hit.along, poly.length))
            .min(f64::from(ashlar::water::FLOW_RANGE));
            // A bank that moves out downstream draws the water by it out too.
            let metre = 1.0 / poly.length;
            let (ahead, _) = poly.banks_at(river, hit.along + metre, hit.side);
            let (behind, _) = poly.banks_at(river, hit.along - metre, hit.side);
            let right = DVec2::new(hit.tan.y, -hit.tan.x);
            let across = (hit.dist / hit.half.max(1e-6)).min(1.0);
            let heading = (hit.tan + right * (hit.side * across * (ahead - behind) * 0.5))
                .try_normalize()
                .unwrap_or(hit.tan);
            let mut undisturbed = heading * speed;
            let mut slack = 1.0_f64;
            let mut white = 0.0_f64;
            // Water goes over a brink as glass: it is drawn down smooth
            // and breaks only once it has left.
            let mut glass = 1.0_f64;
            // A riffle: fast water over radius shallow bed breaks.
            let depth = river.depth.max(0.1) * open.powf(0.85);
            let froude = speed / (9.81 * depth.max(0.03)).sqrt();
            // White water runs in tongues, lanes a metre or two wide that
            // break and start again, with green water between them.
            let lanes = {
                let at = DVec2::new(
                    hit.across() * hit.half * 0.75,
                    hit.along * poly.length * 0.11,
                );
                smoothstep_f64(0.38, 0.62, value2(at, 0x7a91))
            };
            white += 0.5 * smoothstep_f64(0.45, 1.2, froude) * (0.35 + 0.65 * lanes);
            white += river.fall_white(hit.along, poly.length) * (0.15 + 2.1 * lanes);
            for sheer in &flow.sheers {
                let stirred = sheer.stir(hit.along, hit.dist, hit.across(), q, undisturbed);
                white += stirred.0;
                glass = glass.min(stirred.1);
                undisturbed = stirred.2;
            }
            let mut velocity = undisturbed;
            for rock in &self.rocks {
                let radius = rock.radius.max(0.05);
                let offset = q - DVec2::from(rock.xz);
                let reach = offset.length();
                if reach > radius * 12.0 + 2.0 {
                    continue;
                }
                if reach <= radius {
                    edge = 0.0;
                    break;
                }
                edge = edge.min(reach - radius);
                let out = offset / reach;
                let near = radius * radius / (reach * reach);
                velocity -= (out * (2.0 * undisturbed.dot(out)) - undisturbed) * near;
                let Some(run) = undisturbed.try_normalize() else {
                    continue;
                };
                let down = offset.dot(run);
                let aside = offset.perp_dot(run).abs();
                let fast = (speed / 0.6).min(1.0);
                if down > 0.0 {
                    let width = radius * (0.9 + 0.12 * down / radius);
                    let wake = (-down / (4.0 * radius)).exp() * (-(aside / width).powi(2)).exp();
                    slack *= 1.0 - 0.9 * wake;
                    velocity -= undisturbed
                        * (0.35 * wake * (1.0 - smoothstep_f64(radius, 3.0 * radius, down)));
                    white += 0.9 * wake * fast;
                } else {
                    // The pillow where the water meets the rock's face.
                    let face =
                        (1.0 - (reach - radius) / 0.3).clamp(0.0, 1.0) * (-aside / radius).exp();
                    white += 0.6 * face * fast;
                }
            }
            if edge > best_edge {
                best_edge = edge;
                let velocity = velocity * slack;
                best = WaterFlow {
                    velocity: [velocity.x as f32, velocity.y as f32],
                    foam: (white * glass).clamp(0.0, 1.0) as f32,
                    edge: edge as f32,
                };
            }
        }
        self.lake_flow(q, best_edge).unwrap_or(best)
    }

    /// The water of the lake `q` lies in, if it lies further into one than
    /// `edge` metres: a lake's water is not quite still. It turns slowly
    /// about its middle, a hand's breadth a second out in the open and
    /// nothing at the shore, so a thing afloat drifts.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "metres and metres a second narrow from f64 to a texel's f32"
    )]
    fn lake_flow(&self, q: DVec2, mut edge: f64) -> Option<WaterFlow> {
        let mut best = None;
        for lake in &self.spec.lakes {
            if let Some(shore) = lake.near(q, 0.0)
                && -shore > edge
            {
                edge = -shore;
                let (low, high) = lake.bounds(0.0);
                let out = q - (low + high) * 0.5;
                let turn = DVec2::new(-out.y, out.x)
                    .try_normalize()
                    .unwrap_or(DVec2::ZERO)
                    * (0.09 * smoothstep_f64(0.3, 3.0, -shore) * (out.length() / 4.0).min(1.0));
                best = Some(WaterFlow {
                    velocity: [turn.x as f32, turn.y as f32],
                    foam: 0.0,
                    edge: (-shore) as f32,
                });
            }
        }
        best
    }

    fn sample_world_height(&self, wx: f64, wz: f64) -> f64 {
        let mut height = self.spec.sample_base_world_height(wx, wz);
        let q = DVec2::new(wx, wz);

        for (path, poly) in &self.paths {
            if !poly.contains_aabb(q) {
                continue;
            }
            let half_w = path.width.max(0.2) * 0.5;
            let margin = path.blend_margin.max(0.1);
            let (dist, closest, tan, _) = polyline_closest(&poly.pts, q);
            if dist < half_w + margin {
                let p_prev = closest - tan * 1.2;
                let p_next = closest + tan * 1.2;
                let road_y = (self.spec.sample_base_world_height(p_prev.x, p_prev.y)
                    + self.spec.sample_base_world_height(closest.x, closest.y) * 2.0
                    + self.spec.sample_base_world_height(p_next.x, p_next.y))
                    * 0.25
                    + path.height_offset;
                let w = if dist <= half_w {
                    1.0
                } else {
                    let s = ((dist - half_w) / margin).clamp(0.0, 1.0);
                    1.0 - s * s * (3.0 - 2.0 * s)
                };
                height += (road_y - height) * w;
            }
        }

        for (river, poly) in &self.rivers {
            if !poly.contains_aabb(q) {
                continue;
            }
            let bank = river.bank_margin.max(0.25);
            let hit = poly.river_hit(river, q);
            let (dist, half_w, t_along) = (hit.dist, hit.half, hit.along);
            // How far past its brink a sheer fall's step is held: most of
            // a cell of the height field.
            let cells = self.spec.grid_resolution.map(|n| f64::from(n.max(2) - 1));
            let hold = 0.6 * (self.spec.size_xz[0] / cells[0]).max(self.spec.size_xz[1] / cells[1]);
            // Above a fall the land stands higher with the water.
            for fall in &river.falls {
                if fall.ground > 0.0 {
                    let near = 1.0
                        - smoothstep_f64(half_w + 0.35 * fall.ground, half_w + fall.ground, dist);
                    height += fall.drop
                        * (1.0 - fall.fallen_at(poly.length, t_along, dist, half_w, hold))
                        * near;
                }
            }
            if dist < half_w + bank {
                let (water_y, gain) = river.cut_at(poly.length, t_along, dist, half_w, hold);
                if dist <= half_w {
                    // Deepest over the deepest line, which may not be the
                    // middle: the bank it lies away from has a long shoal.
                    let off = hit.off_thalweg().clamp(-1.0, 1.0);
                    let u = off.abs();
                    // The bank the deepest line swung away from has a long
                    // shelf of gravel under a hand or two of water.
                    let shallows = (-hit.thalweg * off.signum()).max(0.0);
                    height = water_y
                        - river.depth.max(0.1) * gain * (1.0 - u * u).powf(0.85 + 2.6 * shallows);
                    // A rock stands on a mound of the bed that brings it out
                    // of the water, however deep the channel is there.
                    for rock in &self.mounds {
                        let a = rock.radius.max(0.05);
                        let r = q.distance(DVec2::from(rock.xz));
                        if r < a * 2.4 {
                            let top = water_y - 0.45 * a;
                            let share = 1.0 - smoothstep_f64(0.5 * a, 2.4 * a, r);
                            height += (top - height).max(0.0) * share;
                        }
                    }
                } else {
                    let s = ((dist - half_w) / bank).clamp(0.0, 1.0);
                    let blend = s * s * (3.0 - 2.0 * s);
                    // The bank stands at least a little above the water, but where the
                    // natural ground lies lower that raise fades out toward the outer edge
                    // of the bank, which must land on `height` itself: otherwise ground
                    // below the water meets the corridor in a cliff.
                    let raised = height.max(water_y + 0.16 + 0.65 * blend);
                    let dry_h = raised + (height - raised) * blend;
                    let bank_h = water_y + 0.02 + (dry_h - (water_y + 0.02)) * blend;
                    let shore_guard = smoothstep_f64(0.15, 1.15, dist - half_w);
                    let pad_hold = self
                        .spec
                        .pads
                        .iter()
                        .map(|p| p.weight_at(wx, wz))
                        .fold(0.0_f64, f64::max)
                        * shore_guard;
                    height = bank_h + (height - bank_h) * pad_hold;
                }
            }
        }
        for lake in &self.spec.lakes {
            let bank = lake.bank_margin.max(0.25);
            let Some(shore) = lake.near(q, bank) else {
                continue;
            };
            if shore <= 0.0 {
                height = lake.level - lake.bed_depth(-shore);
            } else {
                // The bank a river has, about the lake's level.
                let s = (shore / bank).clamp(0.0, 1.0);
                let blend = s * s * (3.0 - 2.0 * s);
                let raised = height.max(lake.level + 0.16 + 0.65 * blend);
                let dry_h = raised + (height - raised) * blend;
                height = lake.level + 0.02 + (dry_h - (lake.level + 0.02)) * blend;
            }
        }
        height
    }

    fn sample_height(&self, x: f64, z: f64) -> f64 {
        let [wx, wz] = self.spec.world_xz(x, z);
        self.sample_world_height(wx, wz)
    }

    fn sample_normal(&self, x: f64, z: f64) -> DVec3 {
        let eps = 0.20;
        let hx0 = self.sample_height(x - eps, z);
        let hx1 = self.sample_height(x + eps, z);
        let hz0 = self.sample_height(x, z - eps);
        let hz1 = self.sample_height(x, z + eps);
        DVec3::new(hx0 - hx1, 2.0 * eps, hz0 - hz1)
            .try_normalize()
            .unwrap_or(DVec3::Y)
    }

    fn water_height(&self, x: f64, z: f64) -> Option<f64> {
        let [wx, wz] = self.spec.world_xz(x, z);
        let q = DVec2::new(wx, wz);
        let mut best: Option<f64> = None;
        for (river, poly) in &self.rivers {
            if !poly.contains_aabb(q) {
                continue;
            }
            let hit = poly.river_hit(river, q);
            let t_along = hit.along;
            if hit.dist <= hit.half {
                let wy = river.level_hit(poly.length, t_along, hit.dist, hit.half);
                best = Some(best.map_or(wy, |cur| cur.max(wy)));
            }
        }
        for lake in &self.spec.lakes {
            if lake.near(q, 0.0).is_some() {
                best = Some(best.map_or(lake.level, |cur| cur.max(lake.level)));
            }
        }
        best
    }

    fn encroaches_corridor(&self, wx: f64, wz: f64) -> bool {
        let q = DVec2::new(wx, wz);
        for (river, poly) in &self.rivers {
            if poly.contains_aabb(q) && poly.river_hit(river, q).ashore() < 0.75 {
                return true;
            }
        }
        for (path, poly) in &self.paths {
            if poly.contains_aabb(q) {
                let (dist, _, _, _) = polyline_closest(&poly.pts, q);
                if dist < path.width.max(0.2) * 0.5 + 0.40 {
                    return true;
                }
            }
        }
        self.spec
            .lakes
            .iter()
            .any(|lake| lake.near(q, 0.75).is_some())
    }

    /// How wet the ground at world `q` and height `y` is from the water
    /// beside it, `0.0..=1.0`: all of it at the waterline, none a hand over
    /// the water or a metre up the bank, and none under the water, where the
    /// bed is seen through it.
    fn wet_margin(&self, q: DVec2, y: f64) -> f64 {
        let wet = |ashore: f64, level: f64| {
            let over = y - level;
            if over < -0.04 || ashore > 1.2 {
                return 0.0;
            }
            (1.0 - smoothstep_f64(0.02, 0.4, over)) * (1.0 - smoothstep_f64(0.3, 1.2, ashore))
        };
        let mut most = 0.0_f64;
        for ((river, poly), flow) in self.rivers.iter().zip(&self.flows) {
            if !poly.contains_aabb(q) {
                continue;
            }
            let hit = poly.river_hit(river, q);
            let level = river.level_hit(poly.length, hit.along, hit.dist, hit.half);
            most = most.max(wet(hit.ashore(), level));
            // Spray keeps the ground round the foot of a sheer fall wet.
            for sheer in &flow.sheers {
                let reach = 2.5 + 1.6 * sheer.fall.drop;
                let from = q.distance(sheer.point(0.6 * sheer.throw(0.0), 0.0));
                if y > sheer.lower - 0.05 {
                    most = most.max(0.85 * (1.0 - smoothstep_f64(0.4 * reach, reach, from)));
                }
            }
        }
        for lake in &self.spec.lakes {
            if let Some(shore) = lake.near(q, 1.2) {
                most = most.max(wet(shore, lake.level));
            }
        }
        most
    }

    /// How much of world `q` is a lake's bed or its wet margin, `0.0..=1.0`,
    /// as a river's is; `n_edge` roughens the edge.
    fn lake_bed(&self, q: DVec2, n_edge: f64) -> f64 {
        let mut bed = 0.0_f64;
        for lake in &self.spec.lakes {
            let shore_band = (lake.bank_margin * 0.55).clamp(0.95, 2.6);
            if let Some(shore) = lake.near(q, shore_band + 0.3) {
                bed = bed.max(1.0 - smoothstep_f64(-1.0, shore_band, shore + 0.22 * n_edge));
            }
        }
        bed
    }

    /// Horizontal distance in metres from world `q` to the nearest river's water edge:
    /// the distance to the carved centreline less half the river's width, zero over
    /// the water, infinite when the chunk has no river.
    fn bank_distance(&self, q: DVec2) -> f64 {
        let mut best = f64::INFINITY;
        for (river, poly) in &self.rivers {
            let widest = river.widest_half();
            // The box holds the centreline, so a river whose box is farther than the
            // best bank so far cannot be nearer.
            let to_box = (poly.min - q).max(q - poly.max).max(DVec2::ZERO).length();
            if to_box - widest >= best {
                continue;
            }
            best = best.min(poly.river_hit(river, q).ashore().max(0.0));
        }
        for lake in &self.spec.lakes {
            let (low, high) = lake.bounds(0.0);
            let to_box = (low - q).max(q - high).max(DVec2::ZERO).length();
            if to_box < best {
                best = best.min(lake.shore_distance(q).max(0.0));
            }
        }
        best
    }

    /// Horizontal distance in metres from world `q` to the nearest road's paved edge:
    /// the distance to the centreline less half the road's width, zero on the
    /// paving, infinite when the chunk has no road.
    fn road_distance(&self, q: DVec2) -> f64 {
        let mut best = f64::INFINITY;
        for (path, poly) in &self.paths {
            let half_w = path.width.max(0.2) * 0.5;
            // As for a bank: a road whose box is farther than the best so far
            // cannot be nearer.
            let to_box = (poly.min - q).max(q - poly.max).max(DVec2::ZERO).length();
            if to_box - half_w >= best {
                continue;
            }
            let (dist, _, _, _) = polyline_closest(&poly.pts, q);
            best = best.min((dist - half_w).max(0.0));
        }
        best
    }

    /// Whether `stratum` places nothing at world `(wx, wz)` whatever its densities:
    /// on a pad past the stratum's [`ScatterStratum::pad_weight`], or in a road's
    /// or a river's corridor.
    fn never_placed(&self, stratum: &ScatterStratum, wx: f64, wz: f64) -> bool {
        self.spec
            .pads
            .iter()
            .any(|pad| pad.weight_at(wx, wz) > stratum.pad_weight)
            || self.on_a_road(wx, wz)
    }

    /// Whether world `(wx, wz)` lies within 0.4 m of a road's paving.
    fn on_a_road(&self, wx: f64, wz: f64) -> bool {
        let q = DVec2::new(wx, wz);
        self.paths.iter().any(|(path, poly)| {
            poly.contains_aabb(q)
                && polyline_closest(&poly.pts, q).0 < path.width.max(0.2) * 0.5 + 0.40
        })
    }

    /// Where world `(wx, wz)` lies in a river's corridor: metres from the water's
    /// edge, negative over the water, and `None` further than 0.75 m up the bank.
    /// Only a layer that wades is placed there.
    fn in_the_wet(&self, wx: f64, wz: f64) -> Option<f64> {
        let q = DVec2::new(wx, wz);
        self.rivers
            .iter()
            .filter(|(_, poly)| poly.contains_aabb(q))
            .map(|(river, poly)| poly.river_hit(river, q).ashore())
            .chain(self.spec.lakes.iter().filter_map(|lake| lake.near(q, 0.75)))
            .filter(|offset| *offset < 0.75)
            .reduce(f64::min)
    }

    /// The clearings that reach the square from `low` to `high` in world XZ, so a
    /// world's worth of them costs a chunk only its own.
    fn clearings_reaching(&self, low: DVec2, high: DVec2) -> Vec<&'a ScatterClearing> {
        self.spec
            .scatter_clearings
            .iter()
            .filter(|clearing| {
                let c = DVec2::from_array(clearing.center_xz);
                (low - c).max(c - high).max(DVec2::ZERO).length() < clearing.reach()
            })
            .collect()
    }

    /// Append one [`PlacedLayer`] per layer of `stratum`: the candidates of its world
    /// lattice that fall in this chunk's square and that a layer claims.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "lattice cell coordinates are checked to be few and far below 2^53, and hashes lie in [0, 1)"
    )]
    fn place_stratum(
        &self,
        stratum: &ScatterStratum,
        index: usize,
        seed: u64,
        placed: &mut Vec<PlacedLayer>,
    ) -> Result<(), ValidationError> {
        let spec = self.spec;
        let cell = stratum.footprint;
        let coords = spec.chunk_coords.map(f64::from);
        // A chunk owns the half-open square from `coords - 0.5` to `coords + 0.5` chunk
        // sizes. Both neighbours work a shared border out from the same two numbers,
        // so they agree on it to the bit and a candidate has exactly one owner.
        let low = DVec2::new(
            (coords[0] - 0.5) * spec.size_xz[0],
            (coords[1] - 0.5) * spec.size_xz[1],
        );
        let high = DVec2::new(
            (coords[0] + 0.5) * spec.size_xz[0],
            (coords[1] + 0.5) * spec.size_xz[1],
        );
        let centre = DVec2::new(coords[0] * spec.size_xz[0], coords[1] * spec.size_xz[1]);
        let first = (low / cell).floor();
        let last = (high / cell).floor();
        let cells = (last.x - first.x + 1.0) * (last.y - first.y + 1.0);
        let farthest = first.abs().max(last.abs()).max_element();
        if !(cells <= SCATTER_MAX_CELLS && farthest < 4.0e15) {
            return Err(ValidationError {
                path: format!("strata[{index}].footprint"),
                reason: format!(
                    "scatter footprint {cell} m puts more than {SCATTER_MAX_CELLS} candidate cells on the chunk"
                ),
            });
        }

        let stratum_seed = mix64(mix64(seed) ^ hash_text(&stratum.id));
        let stream = |n: u64| stratum_seed.wrapping_add(n);
        let patch_seeds: Vec<u64> = stratum
            .layers
            .iter()
            .map(|layer| mix64(stratum_seed ^ hash_text(&layer.id)))
            .collect();
        // No candidate's densities can sum past the sum of the bases, so a threshold
        // at or above it is turned away before the terrain is sampled.
        let reach = stratum
            .layers
            .iter()
            .fold(0.0, |sum, layer| sum + layer.density.base)
            .min(1.0);
        let mut points: Vec<Vec<ScatterPoint>> = vec![Vec::new(); stratum.layers.len()];
        let clearings = self.clearings_reaching(low, high);
        let wades = stratum.layers.iter().any(|l| l.density.wade.is_some());

        for iz in (first.y as i64)..=(last.y as i64) {
            for ix in (first.x as i64)..=(last.x as i64) {
                let in_cell = |h: f64| (1.0 - SCATTER_JITTER) * 0.5 + SCATTER_JITTER * h;
                let wx = (ix as f64 + in_cell(hash2(ix, iz, stream(1)))) * cell;
                if wx < low.x || wx >= high.x {
                    continue;
                }
                let wz = (iz as f64 + in_cell(hash2(ix, iz, stream(2)))) * cell;
                if wz < low.y || wz >= high.y {
                    continue;
                }
                let threshold = hash2(ix, iz, stream(3));
                if threshold >= reach {
                    continue;
                }
                if self.never_placed(stratum, wx, wz) {
                    continue;
                }
                let open = open_share(&clearings, wx, wz);
                let wet = self.in_the_wet(wx, wz);
                if open <= 0.0 || (wet.is_some() && !wades) {
                    continue;
                }

                let world = DVec2::new(wx, wz);
                let local = world - centre;
                let mut site = ScatterSite::new(self, world, local);
                site.wet = wet;
                let mut claimed = 0.0_f64;
                for (l, layer) in stratum.layers.iter().enumerate() {
                    let density =
                        (site.density(&layer.density, patch_seeds[l]) * open).min(1.0 - claimed);
                    if threshold < claimed + density {
                        let [small, large] = layer.scale_range;
                        points[l].push(ScatterPoint {
                            position: [local.x, site.height(), local.y],
                            yaw: hash2(ix, iz, stream(5)) * std::f64::consts::TAU,
                            scale: small + (large - small) * hash2(ix, iz, stream(6)),
                            rank: hash2(ix, iz, stream(4)),
                            seed: (hash2(ix, iz, stream(7)) * 4_294_967_296.0) as u32,
                            cell: [ix, iz],
                            normal: site.normal().to_array(),
                        });
                        break;
                    }
                    claimed += density;
                    if claimed >= 1.0 {
                        break;
                    }
                }
            }
        }

        for (layer, mut points) in stratum.layers.iter().zip(points) {
            // The scan order is fixed and the sort is stable, so equal ranks keep it.
            points.sort_by(|a, b| a.rank.total_cmp(&b.rank));
            placed.push(PlacedLayer {
                stratum: stratum.id.clone(),
                layer: layer.id.clone(),
                species: layer.species.clone(),
                points,
            });
        }
        Ok(())
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "normalized [0, 1] splat weights narrow losslessly to f32"
    )]
    fn sample_splat_weights(&self, x: f64, z: f64) -> [f32; 4] {
        let [wx, wz] = self.spec.world_xz(x, z);
        let q = DVec2::new(wx, wz);

        // 5-tap world-space smoothed normal so multi-chunk borders and LOD levels
        // share identical slope transitions without clamping to chunk grid edges.
        let r_n = 0.35;
        let smooth_ny = (self.sample_normal(x, z).y * 2.0
            + self.sample_normal(x - r_n, z).y
            + self.sample_normal(x + r_n, z).y
            + self.sample_normal(x, z - r_n).y
            + self.sample_normal(x, z + r_n).y)
            / 6.0;

        // World-space finite-difference Laplacian (`< 0` in concave erosion gullies).
        let h_c = self.sample_world_height(wx, wz);
        let r_l = 0.55;
        let mean_nbr = (self.sample_world_height(wx - r_l, wz)
            + self.sample_world_height(wx + r_l, wz)
            + self.sample_world_height(wx, wz - r_l)
            + self.sample_world_height(wx, wz + r_l))
            * 0.25;
        let gully_concavity = ((mean_nbr - h_c) / 0.28).clamp(0.0, 1.0);

        let n_macro = fbm2(
            DVec2::new(wx * 0.14 + 31.7, wz * 0.14 - 19.3),
            3,
            self.spec.seed.wrapping_add(311),
        );
        let n_edge = fbm2(
            DVec2::new(wx * 0.58 - 7.1, wz * 0.58 + 43.9),
            2,
            self.spec.seed.wrapping_add(617),
        );

        // 1. Steep cliff / bedrock weight (`w[1]`).
        let ny_pert = smooth_ny + 0.042 * n_macro + 0.022 * n_edge;
        let rock_slope = 1.0
            - smoothstep_f64(
                self.spec.cliff_normal_y - 0.10,
                self.spec.cliff_normal_y + 0.08,
                ny_pert,
            );

        // 2. Talus scree + concave gullies + submerged/littoral riverbed (`w[2]`).
        let talus = smoothstep_f64(
            self.spec.cliff_normal_y - 0.06,
            self.spec.cliff_normal_y + 0.06,
            ny_pert,
        ) * (1.0
            - smoothstep_f64(
                self.spec.scree_normal_y - 0.07,
                self.spec.scree_normal_y + 0.07,
                smooth_ny + 0.036 * n_macro,
            ));
        let gully = gully_concavity
            * (1.0 - smoothstep_f64(self.spec.scree_normal_y - 0.02, 0.985, smooth_ny))
            * 0.62;

        let mut river_bed = 0.0_f64;
        for (river, poly) in &self.rivers {
            if poly.contains_aabb(q) {
                let hit = poly.river_hit(river, q);
                let (dist, half_w) = (hit.dist, hit.half);
                let shore_band = (river.bank_margin * 0.55).clamp(0.95, 2.6);
                let w = 1.0
                    - smoothstep_f64(
                        (half_w * 0.78).max(0.15),
                        half_w + shore_band,
                        dist + 0.22 * n_edge,
                    );
                river_bed = river_bed.max(w);
            }
        }
        river_bed = river_bed.max(self.lake_bed(q, n_edge));
        let scree_raw = talus.max(gully).max(river_bed).clamp(0.0, 1.0);

        // 3. Cobblestone road / trail weight (`w[3]`) with continuous shoulder ramp
        // so individual stones emerge organically through grass via shader height-lerp.
        let mut road_w = 0.0_f64;
        for (path, poly) in &self.paths {
            if poly.contains_aabb(q) {
                let (dist, _, _, _) = polyline_closest(&poly.pts, q);
                let half_w = path.width.max(0.2) * 0.5;
                let verge = (path.blend_margin * 0.48).clamp(0.55, 1.45);
                let w = 1.0
                    - smoothstep_f64(
                        (half_w * 0.66).max(0.10),
                        half_w + verge,
                        dist + 0.14 * n_edge,
                    );
                road_w = road_w.max(w);
            }
        }
        let road_w = road_w.clamp(0.0, 1.0);

        // Compose normalized `[turf, rock, scree, road]` summing to exact `1.0`.
        let remain = (1.0 - road_w).max(0.0);
        let rock = (rock_slope * (1.0 - 0.80 * river_bed)).clamp(0.0, 1.0);
        let scree = (scree_raw * (1.0 - rock)).clamp(0.0, 1.0 - rock);
        let turf = (1.0 - rock - scree).max(0.0);

        let w = [
            (turf * remain) as f32,
            (rock * remain) as f32,
            (scree * remain) as f32,
            road_w as f32,
        ];
        let sum = w[0] + w[1] + w[2] + w[3];
        if sum > 1e-6 {
            [w[0] / sum, w[1] / sum, w[2] / sum, w[3] / sum]
        } else {
            [1.0, 0.0, 0.0, 0.0]
        }
    }
}

fn smoothstep_f64(edge0: f64, edge1: f64, x: f64) -> f64 {
    let span = (edge1 - edge0).max(1e-9);
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Pack normalized 4-layer splat weights `[turf, rock, scree, road]` into a
/// compact little-endian `Unorm8x4` `u32` whose four byte channels sum to exact `255`.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped [0, 255] largest-remainder byte quantization"
)]
pub fn pack_splat_weights(weights: [f32; 4]) -> u32 {
    let clamped = weights.map(|w| if w.is_finite() { w.max(0.0) } else { 0.0 });
    let sum = clamped[0] + clamped[1] + clamped[2] + clamped[3];
    let norm = if sum > 1e-6 {
        clamped.map(|w| w / sum)
    } else {
        [1.0, 0.0, 0.0, 0.0]
    };
    let scaled = norm.map(|w| w * 255.0);
    let mut bytes = scaled.map(|s| s.floor().clamp(0.0, 255.0) as u8);
    let mut rem_sum = 255_u16.saturating_sub(
        u16::from(bytes[0]) + u16::from(bytes[1]) + u16::from(bytes[2]) + u16::from(bytes[3]),
    );
    let mut order = [0_usize, 1, 2, 3];
    order.sort_by(|&a, &b| {
        let fa = scaled[a] - f32::from(bytes[a]);
        let fb = scaled[b] - f32::from(bytes[b]);
        fb.total_cmp(&fa)
    });
    for &idx in &order {
        if rem_sum == 0 {
            break;
        }
        if bytes[idx] < 255 {
            bytes[idx] += 1;
            rem_sum -= 1;
        }
    }
    u32::from_le_bytes(bytes)
}

/// Unpack a little-endian `Unorm8x4` `u32` produced by [`pack_splat_weights`]
/// back into normalized `[turf, rock, scree, road]` weights in `[0.0, 1.0]`.
#[must_use]
pub fn unpack_splat_weights(packed: u32) -> [f32; 4] {
    packed.to_le_bytes().map(|b| f32::from(b) / 255.0)
}

/// Keep at most `cap` of `candidates`, the ones with the lowest rank, in the
/// order they came in.
///
/// A scatter scans its lattice row by row; stopping the scan at the cap would fill
/// the first rows and leave the rest of the chunk bare. Ranking every candidate
/// by a hash of its cell and keeping the lowest thins the whole lattice evenly
/// instead, and the result depends only on the candidates, never on a map's order.
#[must_use]
pub fn thin_to_cap<T>(candidates: Vec<(f64, T)>, cap: usize) -> Vec<T> {
    if candidates.len() <= cap {
        return candidates.into_iter().map(|(_, item)| item).collect();
    }
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by(|&a, &b| candidates[a].0.total_cmp(&candidates[b].0).then(a.cmp(&b)));
    let mut keep = vec![false; candidates.len()];
    for &i in &order[..cap] {
        keep[i] = true;
    }
    candidates
        .into_iter()
        .zip(keep)
        .filter_map(|((_, item), kept)| kept.then_some(item))
        .collect()
}

/// How many straight pieces each span of a [`PathSpline`] or [`RiverSpline`] is
/// cut into for carving and for every distance measured against it.
const CENTRELINE_SUBDIVISIONS: usize = 8;

/// The centreline of a [`PathSpline`] or [`RiverSpline`] (its `points`) as the
/// terrain carves it: a Catmull-Rom curve through the control points, its end
/// tangents taken from end points reflected through their neighbours, cut into
/// eight straight pieces per span.
///
/// Anything that measures against a carved road or river (scatter clearance,
/// shoreline bands, water seating) uses this with [`closest_on_centreline`],
/// so it measures the same curve the ground was cut to.
#[must_use]
pub fn spline_centreline(points: &[[f64; 2]]) -> Vec<DVec2> {
    resample_catmull_rom(points, CENTRELINE_SUBDIVISIONS)
}

/// Where a query point lies relative to a centreline polyline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CentrelineHit {
    /// Horizontal distance from the query to the closest point, in metres.
    pub distance: f64,
    /// The closest point on the centreline.
    pub point: DVec2,
    /// Unit direction of the piece the closest point lies on.
    pub tangent: DVec2,
    /// Arc-length fraction of the closest point along the centreline, `0.0..=1.0`
    /// (upstream to downstream for a river).
    pub along: f64,
}

/// The closest point to `query` on a polyline from [`spline_centreline`].
/// An empty polyline answers an infinite distance.
#[must_use]
pub fn closest_on_centreline(centreline: &[DVec2], query: DVec2) -> CentrelineHit {
    let (distance, point, tangent, along) = polyline_closest(centreline, query);
    CentrelineHit {
        distance,
        point,
        tangent,
        along,
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "small spline span subdivision indices"
)]
fn resample_catmull_rom(points: &[[f64; 2]], subdivisions_per_span: usize) -> Vec<DVec2> {
    if points.is_empty() {
        return Vec::new();
    }
    if points.len() == 1 {
        return vec![DVec2::from(points[0])];
    }
    if points.len() == 2 || subdivisions_per_span <= 1 {
        let steps = subdivisions_per_span.max(1);
        let p0 = DVec2::from(points[0]);
        let p1 = DVec2::from(points[1]);
        if points.len() == 2 {
            return (0..=steps)
                .map(|i| p0.lerp(p1, (i as f64) / (steps as f64)))
                .collect();
        }
        return points.iter().copied().map(DVec2::from).collect();
    }

    let steps = subdivisions_per_span.max(2);
    let n = points.len();
    let mut out = Vec::with_capacity((n - 1) * steps + 1);
    for seg in 0..(n - 1) {
        let p1 = DVec2::from(points[seg]);
        let p2 = DVec2::from(points[seg + 1]);
        let p0 = if seg == 0 {
            p1 * 2.0 - p2
        } else {
            DVec2::from(points[seg - 1])
        };
        let p3 = if seg + 2 >= n {
            p2 * 2.0 - p1
        } else {
            DVec2::from(points[seg + 2])
        };
        for s in 0..steps {
            let t = (s as f64) / (steps as f64);
            let t2 = t * t;
            let t3 = t2 * t;
            let pt = 0.5
                * ((2.0 * p1)
                    + (-p0 + p2) * t
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                    + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
            out.push(pt);
        }
    }
    if let Some(&last) = points.last() {
        out.push(DVec2::from(last));
    }
    out
}

fn polyline_closest(poly: &[DVec2], query: DVec2) -> (f64, DVec2, DVec2, f64) {
    if poly.is_empty() {
        return (f64::INFINITY, query, DVec2::X, 0.0);
    }
    if poly.len() == 1 {
        return (query.distance(poly[0]), poly[0], DVec2::X, 0.0);
    }

    let mut total_len = 0.0;
    for pair in poly.windows(2) {
        total_len += pair[0].distance(pair[1]);
    }
    let total_len = total_len.max(1e-9);

    let mut best_dist_sq = f64::INFINITY;
    let mut best_pt = poly[0];
    let mut best_tan = (poly[1] - poly[0]).try_normalize().unwrap_or(DVec2::X);
    let mut best_arc = 0.0;
    let mut accum_arc = 0.0;

    for pair in poly.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let ab = b - a;
        let seg_len_sq = ab.length_squared();
        let seg_len = seg_len_sq.sqrt();
        let t = if seg_len_sq > 1e-12 {
            ((query - a).dot(ab) / seg_len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let proj = a + ab * t;
        let d_sq = query.distance_squared(proj);
        if d_sq < best_dist_sq {
            best_dist_sq = d_sq;
            best_pt = proj;
            best_tan = ab.try_normalize().unwrap_or(DVec2::X);
            best_arc = accum_arc + seg_len * t;
        }
        accum_arc += seg_len;
    }

    (
        best_dist_sq.sqrt(),
        best_pt,
        best_tan,
        (best_arc / total_len).clamp(0.0, 1.0),
    )
}

#[expect(
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "intentional deterministic lattice hash into [0, 1)"
)]
fn hash2(ix: i64, iz: i64, seed: u64) -> f64 {
    let mut h = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= (ix as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = h.rotate_left(29).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= (iz as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "floor() of finite normalized terrain coordinates"
)]
fn value2(p: DVec2, seed: u64) -> f64 {
    let f = p.floor();
    let ix = f.x as i64;
    let iz = f.y as i64;
    let u = p.x - f.x;
    let v = p.y - f.y;
    let u = u * u * u * (u * (u * 6.0 - 15.0) + 10.0);
    let v = v * v * v * (v * (v * 6.0 - 15.0) + 10.0);

    let c00 = hash2(ix, iz, seed);
    let c10 = hash2(ix + 1, iz, seed);
    let c01 = hash2(ix, iz + 1, seed);
    let c11 = hash2(ix + 1, iz + 1, seed);

    let x0 = c00 + (c10 - c00) * u;
    let x1 = c01 + (c11 - c01) * u;
    x0 + (x1 - x0) * v
}

fn fbm2(mut p: DVec2, octaves: u32, seed: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let rot = glam::DMat2::from_cols_array(&[0.8, 0.6, -0.6, 0.8]);
    for oct in 0..octaves.clamp(1, 8) {
        let s = seed.wrapping_add(u64::from(oct).wrapping_mul(0x9E37_79B9));
        sum += (value2(p, s) * 2.0 - 1.0) * amp;
        norm += amp;
        p = rot * (p * 2.02) + DVec2::new(11.3, 7.9);
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

fn ridged2(mut p: DVec2, octaves: u32, seed: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut weight = 1.0;
    let mut norm = 0.0;
    let rot = glam::DMat2::from_cols_array(&[0.8, -0.6, 0.6, 0.8]);
    for oct in 0..octaves.clamp(1, 8) {
        let s = seed.wrapping_add(u64::from(oct).wrapping_mul(0x517C_C1B7));
        let n = 1.0 - (value2(p, s) * 2.0 - 1.0).abs();
        let sig = n * n * weight;
        weight = (sig * 1.85).clamp(0.0, 1.0);
        sum += sig * amp;
        norm += amp;
        p = rot * (p * 2.07) + DVec2::new(5.1, 13.7);
        amp *= 0.5;
    }
    if norm > 0.0 {
        (sum / norm).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

struct PartitionBuilder {
    mesh: TriangleMesh,
    ao_sky: Vec<[f32; 2]>,
    curv: Vec<f32>,
}

impl PartitionBuilder {
    fn new() -> Self {
        Self {
            mesh: TriangleMesh::default(),
            ao_sky: Vec::new(),
            curv: Vec::new(),
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "chunk vertex counts fit comfortably within u32"
    )]
    fn push_tri(
        &mut self,
        pts: [DVec3; 3],
        norms: [DVec3; 3],
        ao_sky: [[f32; 2]; 3],
        curv: [f32; 3],
        triplanar: bool,
    ) {
        let base = self.mesh.positions.len() as u32;
        let uvs = if triplanar {
            triplanar_uvs(pts).unwrap_or_else(|| pts.map(|p| [p.x, p.z]))
        } else {
            pts.map(|p| [p.x, -p.z])
        };
        for i in 0..3 {
            self.mesh.positions.push(pts[i]);
            self.mesh.normals.push(norms[i]);
            self.mesh.uvs.push(uvs[i]);
            self.ao_sky.push(ao_sky[i]);
            self.curv.push(curv[i]);
        }
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2]);
        self.mesh.sources.push(FaceSource::BODY);
    }

    fn finish(mut self, material: &str) -> Option<PropPiece> {
        if self.mesh.positions.is_empty() {
            return None;
        }
        self.mesh
            .attributes
            .insert("ashlar:ao_sky".into(), VertexData::F32x2(self.ao_sky));
        self.mesh
            .attributes
            .insert("ashlar:curvature".into(), VertexData::F32(self.curv));
        Some(PropPiece {
            mesh: self.mesh,
            material: material.into(),
        })
    }
}

/// The level-of-detail steps: level `n` keeps every `LEVEL_STEPS[n]`-th grid
/// line of level 0. The grid must be `4k + 1` vertices per axis for them to nest.
const LEVEL_STEPS: [usize; 3] = [1, 2, 4];

/// The top surface's vertex streams, built one vertex at a time.
#[derive(Default)]
struct TopVertices {
    positions: Vec<DVec3>,
    normals: Vec<DVec3>,
    uvs: Vec<[f64; 2]>,
    splat: Vec<u32>,
    ao_sky: Vec<[f32; 2]>,
    curv: Vec<f32>,
}

impl TopVertices {
    /// Sample one vertex at chunk-local `(x, z)`. `spacing` is the grid step
    /// the curvature and the horizon sweep measure over; a border vertex is given
    /// level 0's at every level, so it is the same vertex in every level and in
    /// the neighbouring chunk.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "AO, sky and curvature are clamped to small ranges before narrowing to f32"
    )]
    fn push(&mut self, prepared: &PreparedTerrain<'_>, x: f64, z: f64, spacing: [f64; 2]) -> u32 {
        let index = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
        let spec = prepared.spec;
        let y = prepared.sample_height(x, z);
        let [wx, wz] = spec.world_xz(x, z);
        let [dx, dz] = spacing;

        // Discrete Laplacian curvature (`> 0` on a convex knoll, `< 0` in a gully),
        // from world queries so a border vertex agrees with its neighbour's.
        let step_len = dx.min(dz).max(0.25);
        let mean_nbr = (prepared.sample_height(x - dx, z)
            + prepared.sample_height(x + dx, z)
            + prepared.sample_height(x, z - dz)
            + prepared.sample_height(x, z + dz))
            * 0.25;
        let lap = ((y - mean_nbr) / (step_len * 0.42)).clamp(-1.0, 1.0) as f32;

        // Horizon sweep: 8 directions, 6 steps out; the first two steps give the
        // local occlusion and all six the sky visibility.
        let mut open_sky = 0.0_f32;
        let mut local_open = 0.0_f32;
        for dir_idx in 0..8 {
            let angle = f64::from(dir_idx) * (std::f64::consts::TAU / 8.0);
            let (sin_a, cos_a) = angle.sin_cos();
            let mut max_slope = 0.0_f64;
            let mut short_slope = 0.0_f64;
            for s in 1..=6 {
                let dist = f64::from(s) * step_len * 1.4;
                let sh = prepared.sample_height(x + cos_a * dist, z + sin_a * dist);
                let slope = (sh - y) / dist;
                max_slope = max_slope.max(slope);
                if s <= 2 {
                    short_slope = short_slope.max(slope);
                }
            }
            open_sky += (1.0 - (max_slope.atan() / std::f64::consts::FRAC_PI_2)) as f32;
            local_open += (1.0 - (short_slope.atan() / std::f64::consts::FRAC_PI_2)) as f32;
        }
        let sky = (open_sky / 8.0).clamp(0.28, 1.0);
        // Ground the water has wetted is darker: the short-range occlusion
        // carries it, so a renderer needs nothing new to draw a wet bank.
        let wet = prepared.wet_margin(DVec2::new(wx, wz), y) as f32;
        let ao = ((local_open / 8.0) * (1.0 - (-lap).max(0.0) * 0.28) * (1.0 - 0.55 * wet))
            .clamp(0.32, 1.0);

        self.positions.push(DVec3::new(x, y, z));
        self.normals.push(prepared.sample_normal(x, z));
        self.uvs.push([wx, -wz]);
        self.splat
            .push(pack_splat_weights(prepared.sample_splat_weights(x, z)));
        self.ao_sky.push([ao, sky]);
        self.curv.push(lap);
        index
    }
}

/// Build one terrain level: a welded heightfield carrying 4-layer `"ashlar:splat"`
/// weights (`[turf, rock, scree, road]`), the gated perimeter cliff skirts, and
/// the river water ribbons.
///
/// Level `step` keeps every `step`-th grid line of the `cols0 × rows0` level-0
/// grid inside the chunk, but keeps the border at level 0's full resolution.
/// That is what lets two neighbouring chunks drawn at different levels meet: each
/// draws the same border vertices at whatever level it is at, so there is no
/// coarse chord across a fine edge and no crack to hide. A cell of the coarse grid
/// that touches the border is fanned from a vertex at its centre, which reaches
/// every border vertex along its edge without a sliver.
#[expect(
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    reason = "grid indices are small (<= 4097 per axis); one pass builds the welded grid, its border fans, and the skirts"
)]
fn build_terrain_level(
    prepared: &PreparedTerrain<'_>,
    [cols0, rows0]: [usize; 2],
    step: usize,
    skirt_floor_y: f64,
) -> Vec<PropPiece> {
    let spec = prepared.spec;
    let half_x = spec.size_xz[0] * 0.5;
    let half_z = spec.size_xz[1] * 0.5;
    let dx0 = spec.size_xz[0] / (cols0 - 1) as f64;
    let dz0 = spec.size_xz[1] / (rows0 - 1) as f64;
    let fine_spacing = [dx0, dz0];
    let coarse_spacing = [dx0 * step as f64, dz0 * step as f64];
    let x_at = |i: usize| -half_x + (i as f64) * dx0;
    let z_at = |j: usize| -half_z + (j as f64) * dz0;
    let on_border = |i: usize, j: usize| i == 0 || j == 0 || i == cols0 - 1 || j == rows0 - 1;

    // Every vertex of the level, in row-major order of the level-0 grid.
    let mut top = TopVertices::default();
    let mut index_of = vec![u32::MAX; cols0 * rows0];
    for j in 0..rows0 {
        for i in 0..cols0 {
            let border = on_border(i, j);
            if border || (i % step == 0 && j % step == 0) {
                let spacing = if border { fine_spacing } else { coarse_spacing };
                index_of[j * cols0 + i] = top.push(prepared, x_at(i), z_at(j), spacing);
            }
        }
    }
    let at = |i: usize, j: usize| index_of[j * cols0 + i];

    let cell_cols = (cols0 - 1) / step;
    let cell_rows = (rows0 - 1) / step;
    let mut indices = Vec::with_capacity(cell_cols * cell_rows * 6);
    for cj in 0..cell_rows {
        for ci in 0..cell_cols {
            let (i0, i1) = (ci * step, (ci + 1) * step);
            let (j0, j1) = (cj * step, (cj + 1) * step);
            let touches_border = i0 == 0 || j0 == 0 || i1 == cols0 - 1 || j1 == rows0 - 1;
            if step == 1 || !touches_border {
                let (i00, i10, i01, i11) = (at(i0, j0), at(i1, j0), at(i0, j1), at(i1, j1));
                // Alternate the diagonal on a checkerboard to avoid a directional bias.
                let tris = if (ci + cj) % 2 == 0 {
                    [[i00, i01, i11], [i00, i11, i10]]
                } else {
                    [[i00, i01, i10], [i10, i01, i11]]
                };
                for tri in tris {
                    indices.extend_from_slice(&tri);
                }
                continue;
            }

            // The cell's outline, counter-clockwise seen from above: up the west
            // side, along the north, down the east and back along the south. A side
            // on the chunk border carries every level-0 vertex; an inner side only
            // its corners.
            let mut outline = Vec::with_capacity(4 * step);
            let west: Vec<usize> = if i0 == 0 {
                (j0..j1).collect()
            } else {
                vec![j0]
            };
            outline.extend(west.into_iter().map(|j| at(i0, j)));
            let north: Vec<usize> = if j1 == rows0 - 1 {
                (i0..i1).collect()
            } else {
                vec![i0]
            };
            outline.extend(north.into_iter().map(|i| at(i, j1)));
            let east: Vec<usize> = if i1 == cols0 - 1 {
                (j0 + 1..=j1).rev().collect()
            } else {
                vec![j1]
            };
            outline.extend(east.into_iter().map(|j| at(i1, j)));
            let south: Vec<usize> = if j0 == 0 {
                (i0 + 1..=i1).rev().collect()
            } else {
                vec![i1]
            };
            outline.extend(south.into_iter().map(|i| at(i, j0)));

            let centre = top.push(
                prepared,
                f64::midpoint(x_at(i0), x_at(i1)),
                f64::midpoint(z_at(j0), z_at(j1)),
                coarse_spacing,
            );
            for k in 0..outline.len() {
                indices.extend_from_slice(&[centre, outline[k], outline[(k + 1) % outline.len()]]);
            }
        }
    }

    // Perimeter cliff skirts gated per border `[-Z, +Z, -X, +X]`, wound to face
    // outward, along the full-resolution border every level shares.
    let border_point = |i: usize, j: usize| top.positions[at(i, j) as usize];
    let mut cliff_skirt = PartitionBuilder::new();
    if spec.skirt_edges[0] {
        // South (`j = 0`, outward `-Z`): `x` increasing.
        for i in 0..(cols0 - 1) {
            let (top0, top1) = (border_point(i, 0), border_point(i + 1, 0));
            push_skirt_quad(&mut cliff_skirt, top0, top1, -DVec3::Z, skirt_floor_y);
        }
    }
    if spec.skirt_edges[1] {
        // North (`j = rows0 - 1`, outward `+Z`): `x` decreasing.
        for i in 0..(cols0 - 1) {
            let (top0, top1) = (border_point(i + 1, rows0 - 1), border_point(i, rows0 - 1));
            push_skirt_quad(&mut cliff_skirt, top0, top1, DVec3::Z, skirt_floor_y);
        }
    }
    if spec.skirt_edges[2] {
        // West (`i = 0`, outward `-X`): `z` decreasing.
        for j in 0..(rows0 - 1) {
            let (top0, top1) = (border_point(0, j + 1), border_point(0, j));
            push_skirt_quad(&mut cliff_skirt, top0, top1, -DVec3::X, skirt_floor_y);
        }
    }
    if spec.skirt_edges[3] {
        // East (`i = cols0 - 1`, outward `+X`): `z` increasing.
        for j in 0..(rows0 - 1) {
            let (top0, top1) = (border_point(cols0 - 1, j), border_point(cols0 - 1, j + 1));
            push_skirt_quad(&mut cliff_skirt, top0, top1, DVec3::X, skirt_floor_y);
        }
    }

    let TopVertices {
        positions,
        normals,
        uvs,
        splat,
        ao_sky,
        curv,
    } = top;
    let tri_count = indices.len() / 3;
    let mut top_mesh = TriangleMesh {
        positions,
        normals,
        uvs,
        indices,
        sources: vec![FaceSource::BODY; tri_count],
        colors: None,
        attributes: std::collections::BTreeMap::new(),
    };
    top_mesh
        .attributes
        .insert("ashlar:ao_sky".into(), VertexData::F32x2(ao_sky));
    top_mesh
        .attributes
        .insert("ashlar:curvature".into(), VertexData::F32(curv));
    top_mesh
        .attributes
        .insert("ashlar:splat".into(), VertexData::U32(splat));

    let top_material = spec
        .splat_material
        .as_deref()
        .unwrap_or(&spec.grass_material)
        .to_owned();

    let mut pieces = Vec::with_capacity(2 + spec.rivers.len());
    pieces.push(PropPiece {
        mesh: top_mesh,
        material: top_material,
    });
    if let Some(p) = cliff_skirt.finish(&spec.cliff_material) {
        pieces.push(p);
    }
    for river in &spec.rivers {
        if let Some(water_piece) = build_water_ribbon(prepared, river, cell_cols + 1) {
            pieces.push(water_piece);
        }
    }
    for lake in &spec.lakes {
        if let Some(water_piece) = build_lake_surface(prepared, lake, cell_cols + 1) {
            pieces.push(water_piece);
        }
    }
    pieces
}

/// A lake's surface on this chunk: a level grid over the water, a cell wider
/// than its shore and dipping there so the bank covers its edge, cut to the
/// chunk's square.
///
/// The grid is the world's, so two chunks' halves of a lake meet vertex to
/// vertex. A cell is 1.5 m on the finest level, fine enough for the waves a
/// renderer raises on it, and coarser on the others.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a lake's vertex counts, and a depth fraction"
)]
fn build_lake_surface(
    prepared: &PreparedTerrain<'_>,
    lake: &Lake,
    lod_cols: usize,
) -> Option<PropPiece> {
    let spec = prepared.spec;
    let half = DVec2::new(spec.size_xz[0], spec.size_xz[1]) * 0.5;
    let centre = DVec2::new(
        f64::from(spec.chunk_coords[0]) * spec.size_xz[0],
        f64::from(spec.chunk_coords[1]) * spec.size_xz[1],
    );
    let step = if lod_cols >= 50 {
        1.5
    } else if lod_cols >= 25 {
        3.0
    } else {
        6.0
    };
    let (low, high) = lake.bounds(step);
    let low = low.max(centre - half);
    let high = high.min(centre + half);
    if low.cmpge(high).any() {
        return None;
    }
    let first = (low / step).floor();
    let last = (high / step).ceil();
    let corner = |ix: f64, iz: f64| -> WaterCorner {
        let world = DVec2::new(ix, iz) * step;
        let local = world - centre;
        let bed = prepared.sample_height(local.x, local.y);
        let depth = ((lake.level - bed).max(0.0) / lake.depth.max(0.1)).clamp(0.0, 1.0);
        // Past the shore the surface dips under the bank, which may itself
        // fall below the level a metre or two out where the lake stands
        // higher than the ground round it.
        let ashore = (lake.shore_distance(world) - 0.5).max(0.0);
        (
            DVec3::new(local.x, lake.level - 0.6 * ashore, local.y),
            depth as f32,
            DVec3::Y,
            DVec2::new(world.x, -world.y),
        )
    };
    let mut mesh = TriangleMesh::default();
    let mut depths: Vec<f32> = Vec::new();
    let mut iz = first.y;
    while iz < last.y {
        let mut ix = first.x;
        while ix < last.x {
            // A cell is drawn where any of it is water or within a cell of it.
            let middle = DVec2::new(ix + 0.5, iz + 0.5) * step;
            if lake.shore_distance(middle) < step * 1.2 {
                let quad = [
                    corner(ix, iz),
                    corner(ix, iz + 1.0),
                    corner(ix + 1.0, iz + 1.0),
                    corner(ix + 1.0, iz),
                ];
                let cut = clip_water_quad_to_chunk(&quad, half.x, half.y);
                for k in 1..cut.len().saturating_sub(1) {
                    let mut tri = [cut[0], cut[k], cut[k + 1]];
                    let cross = (tri[1].0 - tri[0].0).cross(tri[2].0 - tri[0].0);
                    if cross.length_squared() <= 1e-8 {
                        continue;
                    }
                    if cross.y < 0.0 {
                        tri.swap(1, 2);
                    }
                    let base = mesh.positions.len() as u32;
                    for (point, depth, normal, uv) in tri {
                        mesh.positions.push(point);
                        mesh.normals.push(normal);
                        mesh.uvs.push(uv.to_array());
                        depths.push(depth * 2.0 - 1.0);
                    }
                    mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
                    mesh.sources.push(FaceSource::BODY);
                }
            }
            ix += 1.0;
        }
        iz += 1.0;
    }
    if mesh.positions.is_empty() {
        return None;
    }
    mesh.attributes
        .insert("ashlar:curvature".into(), VertexData::F32(depths));
    Some(PropPiece {
        mesh,
        material: lake.water_material.clone(),
    })
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    reason = "small river ribbon vertex counts, normalized water depth fraction, and complete CCW ribbon meshing"
)]
fn build_water_ribbon(
    prepared: &PreparedTerrain<'_>,
    river: &RiverSpline,
    lod_cols: usize,
) -> Option<PropPiece> {
    if river.points.len() < 2 {
        return None;
    }
    let spec = prepared.spec;
    let half_x = spec.size_xz[0] * 0.5;
    let half_z = spec.size_xz[1] * 0.5;
    let chunk_offset_x = f64::from(spec.chunk_coords[0]) * spec.size_xz[0];
    let chunk_offset_z = f64::from(spec.chunk_coords[1]) * spec.size_xz[1];

    // The prepared line has eight points a span: the ribbon takes all of
    // them near and every other one far off.
    let stride = if lod_cols >= 25 { 1 } else { 2 };
    let cross_cols: usize = if lod_cols >= 50 {
        9
    } else if lod_cols >= 25 {
        7
    } else {
        5
    };

    // The ribbon stands on the line the bed is carved along and measures
    // `along` as the bed does, so a fall's step, its rapid and its brink
    // rows are where the carved ones are at every level of detail.
    let index = prepared
        .rivers
        .iter()
        .position(|(known, _)| std::ptr::eq(*known, river));
    let owned;
    let (centreline, sheers, base_speed): (&PreparedPoly, &[fall::Sheer<'_>], f64) =
        if let Some(index) = index {
            let flow = &prepared.flows[index];
            (&prepared.rivers[index].1, &flow.sheers, flow.base_speed)
        } else {
            // A river the terrain does not hold: measured here, and with
            // no sheet, as before.
            owned = PreparedPoly::from_points(&river.points, 0.0);
            (&owned, &[], river.base_speed_over(owned.length))
        };
    let (coarse, coarse_len) = (&centreline.pts, &centreline.arc);
    if coarse.len() < 2 {
        return None;
    }
    let total_len = centreline.length.max(1e-9);
    // A fall needs stations of its own: the line's are metres apart, and a
    // sheet of water two metres high has to bend over a lip in between.
    let last = coarse_len.len() - 1;
    let mut marks: Vec<f64> = coarse_len
        .iter()
        .enumerate()
        .filter(|&(k, _)| k.is_multiple_of(stride) || k == last)
        .map(|(_, &len)| len)
        .collect();
    for fall in river.falls.iter().filter(|fall| !fall.sheer) {
        let from = (fall.at - fall.span * 0.5 - 1.0 / total_len).max(0.0) * total_len;
        let to = (fall.at + fall.span * 0.5 + 1.0 / total_len).min(1.0) * total_len;
        let steep = fall.drop / (fall.span * total_len).max(1e-6);
        // A rapid's standing waves are a metre or two long.
        let stride = if steep > 0.3 { 0.3 } else { 0.5 } * if lod_cols >= 50 { 1.0 } else { 4.0 };
        let mut at = from;
        while at <= to {
            marks.push(at);
            at += stride;
        }
    }
    marks.sort_by(f64::total_cmp);
    marks.dedup_by(|a, b| (*a - *b).abs() < 0.05);
    // A sheer fall has two rows a hand apart: the last of the water above,
    // which follows the brink, and the first of the pool, behind the sheet.
    // Nothing joins them but the sheet.
    for sheer in sheers {
        let lip = sheer.fall.lip(total_len);
        marks.retain(|mark| (mark - lip).abs() > 0.2);
        marks.extend([lip - BRINK_GAP, lip + BRINK_GAP]);
    }
    marks.sort_by(f64::total_cmp);
    let brink_above = |mark: f64| {
        sheers
            .iter()
            .find(|sheer| (mark - (sheer.fall.lip(total_len) - BRINK_GAP)).abs() < 1e-6)
    };
    let brink_below = |mark: f64| {
        sheers
            .iter()
            .any(|sheer| (mark - (sheer.fall.lip(total_len) + BRINK_GAP)).abs() < 1e-6)
    };
    let (poly, cum_len): (Vec<DVec2>, Vec<f64>) = marks
        .iter()
        .map(|&mark| {
            let k = coarse_len
                .partition_point(|&len| len <= mark)
                .clamp(1, coarse.len() - 1);
            let t = ((mark - coarse_len[k - 1]) / (coarse_len[k] - coarse_len[k - 1]).max(1e-9))
                .clamp(0.0, 1.0);
            (coarse[k - 1].lerp(coarse[k], t), mark)
        })
        .unzip();
    // Evaluate un-clamped chunk-local station rows `(lx, water_y, lz, depth_frac)`,
    // each with the normal that carries the water's flow there.
    let mut stations: Vec<Vec<WaterCorner>> = Vec::with_capacity(poly.len());
    for i in 0..poly.len() {
        let t_along = (cum_len[i] / total_len).clamp(0.0, 1.0);
        let water_y = river.level_at(t_along);
        let tan = if i == 0 {
            (poly[1] - poly[0]).try_normalize().unwrap_or(DVec2::X)
        } else if i + 1 == poly.len() {
            (poly[i] - poly[i - 1]).try_normalize().unwrap_or(DVec2::X)
        } else {
            (poly[i + 1] - poly[i - 1])
                .try_normalize()
                .unwrap_or(DVec2::X)
        };
        // How steeply the surface falls here, metres a metre.
        let (before, after) = (i.saturating_sub(1), (i + 1).min(poly.len() - 1));
        let run = (cum_len[after] - cum_len[before]).max(1e-6);
        let above = brink_above(cum_len[i]);
        let steep = if above.is_some() || brink_below(cum_len[i]) {
            0.0
        } else {
            (river.level_at(cum_len[before] / total_len)
                - river.level_at(cum_len[after] / total_len))
                / run
        };
        let side = DVec2::new(tan.y, -tan.x);
        // Where the banks wander the ribbon is as wide as they ever stand,
        // and the ground that rises past the water's edge covers the rest.
        // Where a stretch keeps the ruled line the ribbon keeps it too: at
        // a fall the ground drops away beside the lip and would not cover
        // an overhang.
        let wander = river.banks.as_ref().map_or(0.0, |banks| {
            banks.wander.clamp(0.0, 0.6) * PreparedPoly::loose(banks, t_along)
        });
        let half_w = river.half_width_at(t_along) * (1.0 + wander) * 1.08;
        let mut row = Vec::with_capacity(cross_cols);
        for j in 0..cross_cols {
            let u = (j as f64) / ((cross_cols - 1) as f64) * 2.0 - 1.0;
            // The row at a brink follows its bow.
            let wp = above.map_or(poly[i] + side * (u * half_w), |sheer| {
                sheer.point(sheer.bow(u * half_w), u * half_w)
            });
            let lx = wp.x - chunk_offset_x;
            let lz = wp.y - chunk_offset_z;
            let bed_y = prepared.sample_height(lx, lz);
            let depth_frac =
                ((water_y - bed_y).max(0.0) / river.depth.max(0.1)).clamp(0.0, 1.0) as f32;
            // The ribbon overhangs the water's edge by 8 %, where nothing runs.
            let flow = tan * river.speed_over(total_len, base_speed, t_along, u * 1.08);
            // A sheet steeper than one in one and a half is a shape, and
            // carries its own normal; level water's normal carries its flow.
            let normal = if steep > 0.66 {
                DVec3::new(tan.x * steep, 1.0, tan.y * steep).normalize()
            } else {
                flow_normal(flow)
            };
            // The texture coordinates are the river's own: metres across
            // from the centreline and metres along from the source, so a
            // renderer can draw streaks that follow the channel.
            row.push((
                DVec3::new(lx, water_y, lz),
                depth_frac,
                normal,
                DVec2::new(u * half_w, cum_len[i]),
            ));
        }
        stations.push(row);
    }

    let mut mesh = TriangleMesh::default();
    let mut water_curv: Vec<f32> = Vec::new();

    for i in 0..(stations.len() - 1) {
        if brink_above(cum_len[i]).is_some() {
            continue;
        }
        for j in 0..(cross_cols - 1) {
            let q = [
                stations[i][j],
                stations[i + 1][j],
                stations[i + 1][j + 1],
                stations[i][j + 1],
            ];
            let poly_clipped = clip_water_quad_to_chunk(&q, half_x, half_z);
            if poly_clipped.len() < 3 {
                continue;
            }

            for k in 1..(poly_clipped.len() - 1) {
                let mut tri = [poly_clipped[0], poly_clipped[k], poly_clipped[k + 1]];
                let cross = (tri[1].0 - tri[0].0).cross(tri[2].0 - tri[0].0);
                if cross.length_squared() <= 1e-8 {
                    continue;
                }
                if cross.y < 0.0 {
                    tri.swap(1, 2);
                }
                let base = mesh.positions.len() as u32;
                for (pt, depth_frac, normal, uv) in tri {
                    mesh.positions.push(pt);
                    mesh.normals.push(normal);
                    mesh.uvs.push(uv.to_array());
                    water_curv.push(depth_frac * 2.0 - 1.0);
                }
                mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
                mesh.sources.push(FaceSource::BODY);
            }
        }
    }

    weld_water(&mut mesh, &mut water_curv);

    // The sheet of each sheer fall whose lip is in this chunk, whole: a grid
    // across the lip and down the fall, a row for each step of time, so the
    // rows crowd where the sheet bends over. Its depth is how far down it
    // is, and its wind weight how much water it has, which is what tells a
    // renderer it is a sheet at all.
    let level_vertices = mesh.positions.len();
    let mut thick: Vec<f32> = Vec::new();
    for sheer in sheers {
        let local = sheer.origin - DVec2::new(chunk_offset_x, chunk_offset_z);
        if local.x < -half_x || local.x >= half_x || local.y < -half_z || local.y >= half_z {
            continue;
        }
        let cols = (cross_cols - 1) * 2 + 1;
        let rows = if lod_cols >= 50 {
            10
        } else if lod_cols >= 25 {
            6
        } else {
            4
        };
        // It goes on a little way under the pool, so the pool cuts it.
        let seconds =
            sheer.fall.fall_seconds() * ((sheer.fall.drop + 0.3) / sheer.fall.drop).sqrt();
        let lip = sheer.fall.lip(total_len);
        let corner = |col: usize, row: usize| {
            let u = (col as f64) / ((cols - 1) as f64) * 2.0 - 1.0;
            let t = seconds * (row as f64) / ((rows - 1) as f64);
            let (at, normal, share) = sheer.sheet_point(u, t);
            (
                DVec3::new(at.x - chunk_offset_x, at.y, at.z - chunk_offset_z),
                share as f32,
                normal,
                DVec2::new(u * sheer.half, lip + SHEET_PACE * t),
                sheer.thickness(u, share).max(0.03) as f32,
            )
        };
        // Its vertices are shared between its triangles: a sheet is a few
        // hundred triangles, and a chunk's terrain has bytes to keep to.
        let first = mesh.positions.len() as u32;
        for row in 0..rows {
            for col in 0..cols {
                let (at, share, normal, uv, water) = corner(col, row);
                mesh.positions.push(at);
                mesh.normals.push(normal);
                mesh.uvs.push(uv.to_array());
                water_curv.push(share * 2.0 - 1.0);
                thick.push(water);
            }
        }
        let index = |col: usize, row: usize| first + (row * cols + col) as u32;
        for row in 0..rows - 1 {
            for col in 0..cols - 1 {
                let quad = [
                    index(col, row),
                    index(col, row + 1),
                    index(col + 1, row + 1),
                    index(col + 1, row),
                ];
                for mut tri in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                    let [a, b, c] = tri.map(|i| mesh.positions[i as usize]);
                    let cross = (b - a).cross(c - a);
                    if cross.length_squared() <= 1e-10 {
                        continue;
                    }
                    if cross.dot(mesh.normals[tri[0] as usize]) < 0.0 {
                        tri.swap(1, 2);
                    }
                    mesh.indices.extend_from_slice(&tri);
                    mesh.sources.push(FaceSource::BODY);
                }
            }
        }
    }

    if mesh.positions.is_empty() {
        return None;
    }
    if !thick.is_empty() {
        let mut weights = vec![0.0_f32; level_vertices];
        weights.extend(thick);
        mesh.attributes
            .insert("ashlar:wind_weight".into(), VertexData::F32(weights));
    }
    // Deliberately leave `"ashlar:ao_sky"` unset so `OccluderBvh` ray-traces bridge
    // vaults, piers, and riverbank boulders directly onto the water vertices!
    mesh.attributes
        .insert("ashlar:curvature".into(), VertexData::F32(water_curv));
    Some(PropPiece {
        mesh,
        material: river.water_material.clone(),
    })
}

/// Give the triangles of a water ribbon the corners they share. They are
/// made a triangle at a time, each clipped to its chunk, so a corner six
/// triangles meet at is written six times; here it is written once.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a ribbon has far fewer vertices than a u32 counts"
)]
fn weld_water(mesh: &mut TriangleMesh, depths: &mut Vec<f32>) {
    let mut seen: std::collections::BTreeMap<[u64; 9], u32> = std::collections::BTreeMap::new();
    let (mut positions, mut normals, mut uvs, mut kept) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for index in &mut mesh.indices {
        let at = *index as usize;
        let (p, n, uv) = (mesh.positions[at], mesh.normals[at], mesh.uvs[at]);
        let key = [
            p.x.to_bits(),
            p.y.to_bits(),
            p.z.to_bits(),
            n.x.to_bits(),
            n.y.to_bits(),
            n.z.to_bits(),
            uv[0].to_bits(),
            uv[1].to_bits(),
            u64::from(depths[at].to_bits()),
        ];
        *index = *seen.entry(key).or_insert_with(|| {
            positions.push(p);
            normals.push(n);
            uvs.push(uv);
            kept.push(depths[at]);
            positions.len() as u32 - 1
        });
    }
    mesh.positions = positions;
    mesh.normals = normals;
    mesh.uvs = uvs;
    *depths = kept;
}

/// How far either side of a sheer fall's lip a ribbon's last row above it
/// and its first row below stand, metres.
const BRINK_GAP: f64 = 0.03;

/// A corner of a water surface: where it is, its depth fraction, the normal
/// that carries its flow and its texture coordinates.
type WaterCorner = (DVec3, f32, DVec3, DVec2);

fn clip_water_quad_to_chunk(quad: &[WaterCorner; 4], half_x: f64, half_z: f64) -> Vec<WaterCorner> {
    fn clip_plane<F>(poly: &[WaterCorner], dist: F) -> Vec<WaterCorner>
    where
        F: Fn(DVec3) -> f64,
    {
        if poly.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(poly.len() + 2);
        let mut prev = poly[poly.len() - 1];
        let mut d_prev = dist(prev.0);
        for &curr in poly {
            let d_curr = dist(curr.0);
            let prev_in = d_prev >= 0.0;
            let curr_in = d_curr >= 0.0;
            if prev_in != curr_in {
                let denom = d_prev - d_curr;
                let t = if denom.abs() > 1e-12 {
                    (d_prev / denom).clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let p = prev.0.lerp(curr.0, t);
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "0..=1 interpolation weight"
                )]
                let df = prev.1 + (curr.1 - prev.1) * (t as f32);
                let normal = prev.2.lerp(curr.2, t).try_normalize().unwrap_or(DVec3::Y);
                out.push((p, df, normal, prev.3.lerp(curr.3, t)));
            }
            if curr_in {
                out.push(curr);
            }
            prev = curr;
            d_prev = d_curr;
        }
        out
    }

    let p = clip_plane(quad, |v| v.x + half_x);
    let p = clip_plane(&p, |v| half_x - v.x);
    let p = clip_plane(&p, |v| v.z + half_z);
    clip_plane(&p, |v| half_z - v.z)
}

fn push_skirt_quad(
    cliff: &mut PartitionBuilder,
    top0: DVec3,
    top1: DVec3,
    outward_n: DVec3,
    skirt_floor_y: f64,
) {
    let bot0 = DVec3::new(top0.x, skirt_floor_y, top0.z);
    let bot1 = DVec3::new(top1.x, skirt_floor_y, top1.z);
    let top_ao = [0.78_f32, 0.65_f32];
    let bot_ao = [0.42_f32, 0.35_f32];
    cliff.push_tri(
        [top0, bot1, bot0],
        [outward_n; 3],
        [top_ao, bot_ao, bot_ao],
        [0.45, -0.15, -0.15],
        true,
    );
    cliff.push_tri(
        [top0, top1, bot1],
        [outward_n; 3],
        [top_ao, top_ao, bot_ao],
        [0.45, 0.45, -0.15],
        true,
    );
}

/// Generate a deterministic heightfield + cliff-skirt terrain chunk [`Prop`]
/// with 3 LOD levels, horizon-swept AO, Laplacian curvature, slope-partitioned
/// material pieces, spline roads/rivers, [`PropCollider::HeightField`] physics,
/// and scatter mounts.
///
/// # Errors
///
/// Returns [`ValidationError`] if chunk dimensions, grid resolution, splines, or
/// asset/material identifiers are invalid.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    reason = "validates chunk spec and builds 3 LOD meshes plus HeightField collider in one pass"
)]
pub fn generate_terrain(spec: &TerrainSpec) -> Result<Prop, ValidationError> {
    if spec.size_xz.iter().any(|&s| !s.is_finite() || s <= 1.0) {
        return Err(ValidationError {
            path: "size_xz".into(),
            reason: "terrain chunk size_xz must be finite and > 1.0 m".into(),
        });
    }
    if spec.grid_resolution[0] < 5 || spec.grid_resolution[1] < 5 {
        return Err(ValidationError {
            path: "grid_resolution".into(),
            reason: "terrain grid_resolution must be at least 5x5".into(),
        });
    }
    if spec.grid_resolution.iter().any(|&n| (n - 1) % 4 != 0) {
        return Err(ValidationError {
            path: "grid_resolution".into(),
            reason: format!(
                "terrain grid_resolution {:?} must be 4k + 1 per axis (17, 33, 65, ...) \
                 so the half and quarter levels keep level 0's grid lines",
                spec.grid_resolution
            ),
        });
    }
    if !spec.skirt_depth.is_finite() || spec.skirt_depth <= 0.05 {
        return Err(ValidationError {
            path: "skirt_depth".into(),
            reason: "terrain skirt_depth must be finite and > 0.05 m".into(),
        });
    }
    for (i, path) in spec.paths.iter().enumerate() {
        if path.points.len() < 2 {
            return Err(ValidationError {
                path: format!("paths[{i}].points"),
                reason: "path spline requires at least 2 control points".into(),
            });
        }
        if !path.width.is_finite() || path.width <= 0.0 {
            return Err(ValidationError {
                path: format!("paths[{i}].width"),
                reason: "path spline width must be finite and > 0".into(),
            });
        }
    }
    for (i, river) in spec.rivers.iter().enumerate() {
        if river.points.len() < 2 {
            return Err(ValidationError {
                path: format!("rivers[{i}].points"),
                reason: "river spline requires at least 2 control points".into(),
            });
        }
        if !river.width.is_finite()
            || river.width <= 0.0
            || !river.depth.is_finite()
            || river.depth <= 0.0
        {
            return Err(ValidationError {
                path: format!("rivers[{i}]"),
                reason: "river spline width and depth must be finite and > 0".into(),
            });
        }
        for (n, narrows) in river.narrows.iter().enumerate() {
            let fine = (0.0..=1.0).contains(&narrows.at)
                && narrows.span.is_finite()
                && narrows.span > 0.0
                && narrows.width.is_finite()
                && narrows.width > 0.0;
            if !fine {
                return Err(ValidationError {
                    path: format!("rivers[{i}].narrows[{n}]"),
                    reason: "a narrows is at 0..=1 with a span and a width that are finite and > 0"
                        .into(),
                });
            }
        }
        if let Some(banks) = &river.banks {
            let fine = (0.0..=0.6).contains(&banks.wander)
                && banks.reach.is_finite()
                && banks.reach > 0.0
                && (0.0..=0.8).contains(&banks.thalweg)
                && banks
                    .steady
                    .iter()
                    .all(|[at, span]| (0.0..=1.0).contains(at) && span.is_finite() && *span > 0.0);
            if !fine {
                return Err(ValidationError {
                    path: format!("rivers[{i}].banks"),
                    reason: "banks wander by 0..=0.6, a bay every reach > 0 metres, the deepest line swings by 0..=0.8, and a steady stretch is at 0..=1 with a span > 0".into(),
                });
            }
        }
        for (n, fall) in river.falls.iter().enumerate() {
            let fine = (0.0..=1.0).contains(&fall.at)
                && fall.span.is_finite()
                && fall.span > 0.0
                && fall.drop.is_finite()
                && fall.drop > 0.0
                && fall.ground.is_finite()
                && fall.ground >= 0.0;
            if !fine {
                return Err(ValidationError {
                    path: format!("rivers[{i}].falls[{n}]"),
                    reason: "a fall is at 0..=1 with a span and a drop that are finite and > 0 and a ground that is finite and >= 0".into(),
                });
            }
            // A sheer fall's brink is the start of its span, and the water
            // above it is the river upstream of that: there has to be some.
            if fall.sheer && fall.at - fall.span * 0.5 <= 0.0 {
                return Err(ValidationError {
                    path: format!("rivers[{i}].falls[{n}]"),
                    reason:
                        "a sheer fall starts below the river's source: at - span / 2 must be > 0"
                            .into(),
                });
            }
        }
        for (n, rock) in river.rocks.iter().enumerate() {
            let fine = (0.0..=1.0).contains(&rock.along)
                && (-1.0..=1.0).contains(&rock.across)
                && rock.radius.is_finite()
                && rock.radius > 0.0;
            if !fine {
                return Err(ValidationError {
                    path: format!("rivers[{i}].rocks[{n}]"),
                    reason: "a rock is at 0..=1 along, -1..=1 across, with a radius that is finite and > 0".into(),
                });
            }
        }
        if river
            .flow_speed
            .is_some_and(|speed| !(speed.is_finite() && speed > 0.0 && speed <= FLOW_LEAN_SPEED))
        {
            return Err(ValidationError {
                path: format!("rivers[{i}].flow_speed"),
                reason: "a river's flow speed is finite, > 0 and at most 8 m/s".into(),
            });
        }
    }

    for (i, lake) in spec.lakes.iter().enumerate() {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        let fine = lake.outline.len() >= 3
            && lake.outline.iter().flatten().all(|v| v.is_finite())
            && lake.level.is_finite()
            && positive(lake.depth)
            && positive(lake.shelf)
            && positive(lake.bank_margin);
        if !fine {
            return Err(ValidationError {
                path: format!("lakes[{i}]"),
                reason: "a lake has an outline of 3 finite corners or more, a finite level, and a depth, shelf and bank margin that are finite and > 0".into(),
            });
        }
    }

    let prepared = PreparedTerrain::new(spec);
    let cols0 = spec.grid_resolution[0] as usize;
    let rows0 = spec.grid_resolution[1] as usize;
    let half_x = spec.size_xz[0] * 0.5;
    let half_z = spec.size_xz[1] * 0.5;
    let dx = spec.size_xz[0] / (cols0 - 1) as f64;
    let dz = spec.size_xz[1] / (rows0 - 1) as f64;

    let mut heights_f32 = Vec::with_capacity(cols0 * rows0);
    let mut min_h = f64::INFINITY;
    for rz in 0..rows0 {
        let z = -half_z + (rz as f64) * dz;
        for cx in 0..cols0 {
            let x = -half_x + (cx as f64) * dx;
            let h = prepared.sample_height(x, z);
            min_h = min_h.min(h);
            heights_f32.push(h as f32);
        }
    }
    let skirt_floor_y = spec.skirt_floor_y.unwrap_or(min_h - spec.skirt_depth);

    let [lod0, lod1, lod2] =
        LEVEL_STEPS.map(|step| build_terrain_level(&prepared, [cols0, rows0], step, skirt_floor_y));

    let collider = PropCollider::HeightField {
        origin: DVec3::new(-half_x, 0.0, -half_z),
        cell_size: [dx, dz],
        cols: spec.grid_resolution[0],
        rows: spec.grid_resolution[1],
        heights: heights_f32,
    };

    let mut mounts = Vec::new();
    for (r_idx, rule) in spec.scatter.iter().enumerate() {
        for (m_idx, (pose, scale)) in spec
            .sample_scatter(rule, r_idx as u64 * 1009)
            .into_iter()
            .enumerate()
        {
            mounts.push(PlacedGltfMount {
                id: format!("{}-{m_idx}", rule.id_prefix),
                asset: rule.asset.clone(),
                pose,
                scale,
            });
        }
    }

    let mut prop = Prop::new(
        spec.id.clone(),
        vec![
            PropLevel {
                until: Some(spec.lod_distances[0]),
                cast_shadows: true,
                pieces: lod0,
                impostor: None,
            },
            PropLevel {
                until: Some(spec.lod_distances[1]),
                cast_shadows: true,
                pieces: lod1,
                impostor: None,
            },
            PropLevel {
                until: None,
                cast_shadows: false,
                pieces: lod2,
                impostor: None,
            },
        ],
        vec![collider],
    );
    prop.mounts = mounts;
    prop.check()?;
    Ok(prop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::CookedBuilding;

    #[test]
    fn alpine_terrain_grades_building_pad_partitions_slopes_and_cooks() {
        let pad = BuildingPad::new([2.0, -3.0], [6.0, 5.0], 3.25, 4.5);
        let spec = TerrainSpec::alpine("terrain:test-alpine", 77)
            .with_pad(pad)
            .with_scatter(ScatterRule::new("pine", "trees/pine.glb", 5.5));

        // Inside the pad's flat core, height must match `pad.elevation` exactly.
        assert!((spec.sample_height(2.0, -3.0) - 3.25).abs() < 1e-9);
        assert!((spec.sample_height(5.0, 0.0) - 3.25).abs() < 1e-9);

        let prop = generate_terrain(&spec).expect("valid terrain prop");
        prop.check().expect("prop check");
        let tris = prop.triangles();
        assert_eq!(tris.len(), 3);
        assert!(tris[0] > tris[1] && tris[1] > tris[2], "tris: {tris:?}");
        assert!(
            prop.levels[0].pieces.len() >= 2,
            "expected slope-partitioned pieces (grass + cliff skirt)"
        );
        assert!(
            !prop.mounts.is_empty(),
            "expected scattered mounts outside pad"
        );
        for m in &prop.mounts {
            assert!(
                pad.weight_at(m.pose.translation.x, m.pose.translation.z) <= 0.12,
                "scatter mount encroached on building pad: {:?}",
                m.pose.translation
            );
        }

        let bytes = prop
            .write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
            .expect("write cooked terrain");
        let cooked = CookedBuilding::read(&bytes).expect("read cooked terrain");
        assert_eq!(cooked.levels.len(), 3);
        assert_eq!(cooked.root_colliders.len(), 1);
        assert_eq!(cooked.mounts.len(), prop.mounts.len());
    }

    #[test]
    fn biome_presets_partition_and_cook_cleanly() {
        for spec in [
            TerrainSpec::autumn_woodland("terrain:autumn", 19),
            TerrainSpec::canyon("terrain:canyon", 37),
            TerrainSpec::snowy_timberline("terrain:snow", 53),
            TerrainSpec::mediterranean("terrain:med", 71),
        ] {
            let prop = generate_terrain(&spec).expect("valid biome terrain");
            prop.check().expect("biome check");
            for (lod_idx, level) in prop.levels.iter().enumerate() {
                for piece in &level.pieces {
                    for &[i0, i1, i2] in piece.mesh.indices.as_chunks::<3>().0 {
                        let [i0, i1, i2] = [i0 as usize, i1 as usize, i2 as usize];
                        let p0 = piece.mesh.positions[i0];
                        let p1 = piece.mesh.positions[i1];
                        let p2 = piece.mesh.positions[i2];
                        let geom_n = (p1 - p0).cross(p2 - p0);
                        let vtx_n = piece.mesh.normals[i0]
                            + piece.mesh.normals[i1]
                            + piece.mesh.normals[i2];
                        assert!(
                            geom_n.dot(vtx_n) > 0.0,
                            "{} LOD{lod_idx} ({}) has reversed triangle winding: geom_n={geom_n}, vtx_n={vtx_n}",
                            spec.id,
                            piece.material
                        );
                    }
                }
            }
            let tris = prop.triangles();
            assert!(tris[0] > tris[1] && tris[1] > tris[2]);
            let bytes = prop
                .write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
                .expect("write cooked biome");
            let cooked = CookedBuilding::read(&bytes).expect("read cooked biome");
            assert_eq!(cooked.levels.len(), 3);
        }
    }

    #[test]
    fn embed_pose_seats_below_slope_and_tilts_toward_normal() {
        let spec = TerrainSpec::alpine("terrain:embed", 41);
        let center_h = spec.sample_height(6.0, -5.0);
        let upright = spec.embed_pose(6.0, -5.0, 0.4, 1.8, 0.12, 0.0);
        let tilted = spec.embed_pose(6.0, -5.0, 0.4, 1.8, 0.12, 0.85);
        assert!(upright.translation.y < center_h - 0.12);
        assert!((upright.rotation.mul_vec3(DVec3::Y).y - 1.0).abs() < 1e-9);
        assert!(tilted.rotation.mul_vec3(DVec3::Y).dot(DVec3::Y) < 0.9999);
    }

    #[test]
    fn multi_chunk_borders_and_river_road_splines_stitch_seamlessly() {
        let river = RiverSpline::new(
            vec![[-45.0, -8.0], [-10.0, 4.0], [22.0, -3.0], [55.0, 6.0]],
            6.5,
            1.4,
            3.5,
            [1.6, 1.1],
            "showcase:riverbed",
            "showcase:river-water",
        );
        let road = PathSpline::new(
            vec![[-40.0, 14.0], [0.0, 12.0], [45.0, 15.0]],
            3.2,
            2.4,
            "library:soi-cobblestone",
        );

        let west = TerrainSpec::river_valley("terrain:valley-0-0", 91)
            .with_chunk_coords([0, 0])
            .with_skirt_edges([true, true, true, false])
            .with_river(river.clone())
            .with_path(road.clone());
        let east = TerrainSpec::river_valley("terrain:valley-1-0", 91)
            .with_chunk_coords([1, 0])
            .with_skirt_edges([true, true, false, true])
            .with_river(river)
            .with_path(road);

        let hx = west.size_xz[0] * 0.5;
        let hz = west.size_xz[1] * 0.5;
        for step in 0..=16 {
            let z = -hz + (f64::from(step) / 16.0) * west.size_xz[1];
            let hw = west.sample_height(hx, z);
            let he = east.sample_height(-hx, z);
            assert!(
                (hw - he).abs() < 1e-9,
                "seam height mismatch at z={z}: west={hw}, east={he}"
            );
            let nw = west.sample_normal(hx, z);
            let ne = east.sample_normal(-hx, z);
            assert!(
                nw.distance(ne) < 1e-9,
                "seam normal mismatch at z={z}: west={nw}, east={ne}"
            );
            let sw = west.sample_splat_weights(hx, z);
            let se = east.sample_splat_weights(-hx, z);
            for ch in 0..4 {
                assert!(
                    (sw[ch] - se[ch]).abs() < 1e-6,
                    "seam splat mismatch at z={z} ch={ch}: west={sw:?}, east={se:?}"
                );
            }
        }

        // Verify river carves below `water_height` along thalweg and splat weights
        // transition continuously across road shoulders and riverbanks.
        let wy = west.water_height(-10.0, 4.0).expect("in river channel");
        assert!(west.sample_height(-10.0, 4.0) < wy - 0.8);

        let thalweg_splat = west.sample_splat_weights(-10.0, 4.0);
        assert!(
            thalweg_splat[2] > 0.90,
            "riverbed channel should dominate thalweg: {thalweg_splat:?}"
        );
        let road_center = west.sample_splat_weights(0.0, 12.15);
        assert!(
            road_center[3] > 0.90,
            "road channel should dominate road centreline: {road_center:?}"
        );
        let road_verge = west.sample_splat_weights(0.0, 12.15 + 1.85);
        assert!(
            road_verge[3] > 0.08 && road_verge[3] < 0.88,
            "road verge should blend continuously into turf: {road_verge:?}"
        );
    }

    /// The vertices of `mesh` on the chunk border `z == at` (`along_x`) or
    /// `x == at`, in order along it, after checking that the mesh's open edges on
    /// that line chain them end to end with no gap.
    fn border_chain(mesh: &TriangleMesh, along_x: bool, at: f64) -> Vec<DVec3> {
        let on_line = |p: DVec3| (if along_x { p.z } else { p.x } - at).abs() < 1e-9;
        let key = |p: DVec3| if along_x { p.x } else { p.z };
        let mut edge_uses = std::collections::BTreeMap::new();
        for tri in mesh.indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                *edge_uses.entry((a.min(b), a.max(b))).or_insert(0_u32) += 1;
            }
        }
        let mut open: Vec<(DVec3, DVec3)> = edge_uses
            .iter()
            .filter(|&(_, &uses)| uses == 1)
            .map(|(&(a, b), _)| (mesh.positions[a as usize], mesh.positions[b as usize]))
            .filter(|&(a, b)| on_line(a) && on_line(b))
            .map(|(a, b)| if key(a) <= key(b) { (a, b) } else { (b, a) })
            .collect();
        open.sort_by(|a, b| key(a.0).total_cmp(&key(b.0)));
        assert!(!open.is_empty(), "no open edges on the border at {at}");
        for pair in open.windows(2) {
            assert!(
                (key(pair[0].1) - key(pair[1].0)).abs() < 1e-9,
                "the border at {at} has a gap or overlap between {:?} and {:?}",
                pair[0],
                pair[1]
            );
        }
        let mut chain = vec![open[0].0];
        chain.extend(open.iter().map(|e| e.1));
        chain
    }

    #[test]
    fn every_level_keeps_the_level_zero_border_so_neighbours_at_any_levels_meet() {
        let spec = TerrainSpec::alpine("terrain:levels", 5)
            .with_river(RiverSpline::new(
                vec![[-30.0, -10.0], [0.0, 6.0], [30.0, -4.0]],
                5.0,
                1.2,
                3.0,
                [2.0, 1.6],
                "showcase:riverbed",
                "showcase:river-water",
            ))
            .with_skirt_edges([false; 4]);
        let prop = generate_terrain(&spec).expect("valid terrain");
        let hx = spec.size_xz[0] * 0.5;
        let hz = spec.size_xz[1] * 0.5;
        let borders = [(true, -hz), (true, hz), (false, -hx), (false, hx)];
        let level0 = &prop.levels[0].pieces[0].mesh;
        for (along_x, at) in borders {
            let reference = border_chain(level0, along_x, at);
            assert_eq!(reference.len(), spec.grid_resolution[0] as usize);
            for (lod, level) in prop.levels.iter().enumerate().skip(1) {
                let chain = border_chain(&level.pieces[0].mesh, along_x, at);
                assert_eq!(
                    chain, reference,
                    "level {lod} border at {at} differs from level 0's"
                );
            }
        }
    }

    #[test]
    fn grid_resolution_whose_levels_do_not_nest_is_rejected() {
        let mut spec = TerrainSpec::alpine("terrain:odd-grid", 5);
        spec.grid_resolution = [63, 65];
        let err = generate_terrain(&spec).expect_err("a 63-column grid does not nest");
        assert_eq!(err.path, "grid_resolution");
    }

    #[test]
    fn a_river_above_low_ground_meets_the_ground_without_a_step_at_its_bank() {
        // Water 20 m up, above anything the 7.5 m alpine relief reaches.
        let river = RiverSpline::new(
            vec![[-40.0, 0.0], [40.0, 0.0]],
            4.0,
            1.0,
            2.0,
            [20.0, 20.0],
            "showcase:riverbed",
            "showcase:river-water",
        );
        let spec = TerrainSpec::alpine("terrain:perched", 3).with_river(river);
        let plain = TerrainSpec::alpine("terrain:perched", 3);
        let edge = 4.0 * 0.5 + 2.0;
        for x in [-12.0, 0.0, 9.0] {
            let inside = spec.sample_height(x, edge - 1e-6);
            let outside = spec.sample_height(x, edge + 1e-6);
            assert!(
                (inside - outside).abs() < 1e-3,
                "the bank steps {:.3} m at x={x}",
                inside - outside
            );
            assert!((outside - plain.sample_height(x, edge + 1e-6)).abs() < 1e-12);
        }
    }

    #[test]
    fn a_capped_scatter_rule_thins_across_the_whole_chunk() {
        let mut rule = ScatterRule::new("grass", "props/tuft.glb", 1.5);
        rule.max_slope_degrees = 85.0;
        rule.max_count = 40;
        let spec = TerrainSpec::mediterranean("terrain:cap", 8).with_scatter(rule.clone());
        let placed = spec.sample_scatter(&rule, 0);
        assert_eq!(placed.len(), 40);
        let south = placed.iter().filter(|(p, _)| p.translation.z < 0.0).count();
        let north = placed.len() - south;
        assert!(
            south >= 10 && north >= 10,
            "capped scatter is lopsided: {south} south, {north} north"
        );
        let mut west_east = [0_usize; 2];
        for (p, _) in &placed {
            west_east[usize::from(p.translation.x >= 0.0)] += 1;
        }
        assert!(
            west_east[0] >= 10 && west_east[1] >= 10,
            "capped scatter is lopsided: {west_east:?} west/east"
        );
    }

    #[test]
    fn generating_the_same_spec_twice_cooks_identical_bytes() {
        let spec = || {
            TerrainSpec::river_valley("terrain:twice", 17)
                .with_pad(BuildingPad::new([6.0, -9.0], [4.0, 3.0], 2.0, 3.0))
                .with_path(PathSpline::new(
                    vec![[-30.0, 12.0], [0.0, 10.0], [30.0, 14.0]],
                    3.0,
                    2.0,
                    "library:soi-cobblestone",
                ))
                .with_river(RiverSpline::new(
                    vec![[-30.0, -8.0], [0.0, 2.0], [30.0, -5.0]],
                    5.0,
                    1.2,
                    3.0,
                    [1.6, 1.1],
                    "showcase:riverbed",
                    "showcase:river-water",
                ))
                .with_scatter(ScatterRule::new("pine", "trees/pine.glb", 4.0))
        };
        let cook = |prop: &Prop| {
            prop.write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
                .expect("cook terrain")
        };
        let first = generate_terrain(&spec()).expect("first");
        let second = generate_terrain(&spec()).expect("second");
        assert_eq!(format!("{first:?}"), format!("{second:?}"));
        assert_eq!(cook(&first), cook(&second));
    }

    #[test]
    fn splatted_valley_terrain_welds_grid_and_round_trips_cooked_weights() {
        let river = RiverSpline::new(
            vec![[-45.0, -8.0], [-10.0, 4.0], [22.0, -3.0], [55.0, 6.0]],
            6.5,
            1.4,
            3.5,
            [1.6, 1.1],
            "showcase:riverbed",
            "showcase:river-water",
        );
        let road = PathSpline::new(
            vec![[-40.0, 14.0], [0.0, 12.0], [45.0, 15.0]],
            3.2,
            2.4,
            "library:soi-cobblestone",
        );
        let west = TerrainSpec::river_valley("terrain:valley-0-0", 91)
            .with_chunk_coords([0, 0])
            .with_skirt_edges([true, true, true, false])
            .with_river(river)
            .with_path(road);

        let prop_w = generate_terrain(&west).expect("west terrain");
        prop_w.check().expect("west check");
        assert!(
            prop_w.levels[0]
                .pieces
                .iter()
                .any(|p| p.material == "showcase:river-water")
        );
        let top_piece = prop_w.levels[0]
            .pieces
            .iter()
            .find(|p| p.material == "showcase:valley-terrain")
            .expect("unified splatted top terrain piece");
        let expected_verts = (west.grid_resolution[0] * west.grid_resolution[1]) as usize;
        assert_eq!(
            top_piece.mesh.positions.len(),
            expected_verts,
            "welded heightfield must share grid vertices without 3x triangle duplication"
        );
        let Some(VertexData::U32(packed_splat)) = top_piece.mesh.attributes.get("ashlar:splat")
        else {
            panic!("missing ashlar:splat VertexData::U32 stream");
        };
        assert_eq!(packed_splat.len(), expected_verts);
        for &word in packed_splat {
            let b = word.to_le_bytes();
            assert_eq!(
                u16::from(b[0]) + u16::from(b[1]) + u16::from(b[2]) + u16::from(b[3]),
                255,
                "packed Unorm8x4 splat weights must sum to exact 255"
            );
        }

        let cooked_bytes = prop_w
            .write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
            .expect("cook splatted terrain");
        let cooked = CookedBuilding::read(&cooked_bytes).expect("read cooked splatted terrain");
        assert!(
            cooked
                .meshes
                .iter()
                .any(|m| m.attributes.contains_key("ashlar:splat")),
            "cooked .ashlar v2 must preserve ashlar:splat vertex stream"
        );

        for (lod_idx, level) in prop_w.levels.iter().enumerate() {
            for piece in &level.pieces {
                for &[i0, i1, i2] in piece.mesh.indices.as_chunks::<3>().0 {
                    let [i0, i1, i2] = [i0 as usize, i1 as usize, i2 as usize];
                    let p0 = piece.mesh.positions[i0];
                    let p1 = piece.mesh.positions[i1];
                    let p2 = piece.mesh.positions[i2];
                    let geom_n = (p1 - p0).cross(p2 - p0);
                    let vtx_n =
                        piece.mesh.normals[i0] + piece.mesh.normals[i1] + piece.mesh.normals[i2];
                    assert!(
                        geom_n.dot(vtx_n) > 0.0,
                        "valley LOD{lod_idx} ({}) reversed winding: geom_n={geom_n}, vtx_n={vtx_n}",
                        piece.material
                    );
                }
            }
        }
    }

    /// What a terrain works out once for a river's water answers what
    /// asking each time did, to the bit: the reach's speed, and the speed
    /// at a point above and below a sheer fall, down a rapid and through a
    /// narrows.
    #[test]
    fn a_river_s_speed_and_sheers_worked_out_once_answer_as_asked_each_time() {
        let river = RiverSpline::new(
            vec![[-45.0, 12.0], [-15.0, -6.0], [15.0, 4.0], [45.0, 0.0]],
            6.0,
            1.2,
            3.0,
            [4.0, 1.1],
            "showcase:riverbed",
            "showcase:river-water",
        )
        .with_narrows(0.5, 0.3, 3.0)
        .with_fall(0.3, 0.02, 2.0, 6.0)
        .with_fall(0.7, 0.1, 0.5, 0.0);
        assert!(river.falls[0].sheer && !river.falls[1].sheer);
        let mut spec = TerrainSpec::river_valley("terrain:once", 7);
        spec.size_xz = [96.0, 96.0];
        spec.rivers = vec![river.clone()];
        let prepared = PreparedTerrain::new(&spec);
        let (_, poly) = &prepared.rivers[0];
        let flow = &prepared.flows[0];
        assert_eq!(flow.base_speed.to_bits(), river.base_speed().to_bits());
        assert_eq!(flow.sheers.len(), 1);
        let sheer = &flow.sheers[0];
        assert_ne!(sheer.lip_stones().len(), 0, "the lip has its stones");
        for along in [0.05, 0.29, 0.31, 0.5, 0.7, 0.95] {
            for across in [0.0, 0.4, 1.0] {
                assert_eq!(
                    river
                        .speed_over(poly.length, flow.base_speed, along, across)
                        .to_bits(),
                    river.speed_at(along, across).to_bits(),
                    "{along} {across}"
                );
            }
        }
    }
}
