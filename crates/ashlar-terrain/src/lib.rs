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
use ashlar::{
    FaceSource, PlacedGltfMount, Pose, TerrainPatch, TriangleMesh, ValidationError, VertexData,
    glam::{DQuat, DVec2, DVec3},
    triplanar_uvs,
};
use serde::{Deserialize, Serialize};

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
}

impl RiverSpline {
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
        }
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
    /// Optional deterministic detail scatter rules.
    pub scatter: Vec<ScatterRule>,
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
            scatter: Vec::new(),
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
            scatter: Vec::new(),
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
            scatter: Vec::new(),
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
            scatter: Vec::new(),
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
            scatter: Vec::new(),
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
            scatter: Vec::new(),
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
}

struct PreparedPoly {
    pts: Vec<DVec2>,
    min: DVec2,
    max: DVec2,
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
        let pad = DVec2::splat(expand.max(0.0));
        Self {
            pts,
            min: min - pad,
            max: max + pad,
        }
    }

    fn contains_aabb(&self, q: DVec2) -> bool {
        q.x >= self.min.x && q.x <= self.max.x && q.y >= self.min.y && q.y <= self.max.y
    }
}

struct PreparedTerrain<'a> {
    spec: &'a TerrainSpec,
    paths: Vec<(&'a PathSpline, PreparedPoly)>,
    rivers: Vec<(&'a RiverSpline, PreparedPoly)>,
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
                let reach = r.width.max(0.4) * 0.5 + r.bank_margin.max(0.25) + 1.0;
                (r, PreparedPoly::from_points(&r.points, reach))
            })
            .collect();
        Self {
            spec,
            paths,
            rivers,
        }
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
            let half_w = river.width.max(0.4) * 0.5;
            let bank = river.bank_margin.max(0.25);
            let (dist, _, _, t_along) = polyline_closest(&poly.pts, q);
            if dist < half_w + bank {
                let water_y = river.water_elevation[0]
                    + (river.water_elevation[1] - river.water_elevation[0]) * t_along;
                if dist <= half_w {
                    let u = (dist / half_w).clamp(0.0, 1.0);
                    height = water_y - river.depth.max(0.1) * (1.0 - u * u).powf(0.85);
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
            let (dist, _, _, t_along) = polyline_closest(&poly.pts, q);
            if dist <= river.width.max(0.4) * 0.5 {
                let wy = river.water_elevation[0]
                    + (river.water_elevation[1] - river.water_elevation[0]) * t_along;
                best = Some(best.map_or(wy, |cur| cur.max(wy)));
            }
        }
        best
    }

    fn encroaches_corridor(&self, wx: f64, wz: f64) -> bool {
        let q = DVec2::new(wx, wz);
        for (river, poly) in &self.rivers {
            if poly.contains_aabb(q) {
                let (dist, _, _, _) = polyline_closest(&poly.pts, q);
                if dist < river.width.max(0.4) * 0.5 + 0.75 {
                    return true;
                }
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
        false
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
                let (dist, _, _, _) = polyline_closest(&poly.pts, q);
                let half_w = river.width.max(0.4) * 0.5;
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
        let ao = ((local_open / 8.0) * (1.0 - (-lap).max(0.0) * 0.28)).clamp(0.32, 1.0);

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
    pieces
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

    let spans = if lod_cols >= 50 {
        10
    } else if lod_cols >= 25 {
        6
    } else {
        4
    };
    let cross_cols: usize = if lod_cols >= 50 {
        9
    } else if lod_cols >= 25 {
        7
    } else {
        5
    };

    let poly = resample_catmull_rom(&river.points, spans);
    if poly.len() < 2 {
        return None;
    }

    let mut cum_len = vec![0.0_f64; poly.len()];
    for i in 1..poly.len() {
        cum_len[i] = cum_len[i - 1] + poly[i - 1].distance(poly[i]);
    }
    let total_len = cum_len.last().copied().unwrap_or(1.0).max(1e-9);
    let half_w = river.width.max(0.4) * 0.5 * 1.08;

    // Evaluate un-clamped chunk-local station rows `(lx, water_y, lz, depth_frac)`.
    let mut stations: Vec<Vec<(DVec3, f32)>> = Vec::with_capacity(poly.len());
    for i in 0..poly.len() {
        let t_along = (cum_len[i] / total_len).clamp(0.0, 1.0);
        let water_y = river.water_elevation[0]
            + (river.water_elevation[1] - river.water_elevation[0]) * t_along;
        let tan = if i == 0 {
            (poly[1] - poly[0]).try_normalize().unwrap_or(DVec2::X)
        } else if i + 1 == poly.len() {
            (poly[i] - poly[i - 1]).try_normalize().unwrap_or(DVec2::X)
        } else {
            (poly[i + 1] - poly[i - 1])
                .try_normalize()
                .unwrap_or(DVec2::X)
        };
        let side = DVec2::new(tan.y, -tan.x);
        let mut row = Vec::with_capacity(cross_cols);
        for j in 0..cross_cols {
            let u = (j as f64) / ((cross_cols - 1) as f64) * 2.0 - 1.0;
            let wp = poly[i] + side * (u * half_w);
            let lx = wp.x - chunk_offset_x;
            let lz = wp.y - chunk_offset_z;
            let bed_y = prepared.sample_height(lx, lz);
            let depth_frac =
                ((water_y - bed_y).max(0.0) / river.depth.max(0.1)).clamp(0.0, 1.0) as f32;
            row.push((DVec3::new(lx, water_y, lz), depth_frac));
        }
        stations.push(row);
    }

    let mut mesh = TriangleMesh::default();
    let mut water_curv: Vec<f32> = Vec::new();

    for i in 0..(stations.len() - 1) {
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
                for (pt, depth_frac) in tri {
                    mesh.positions.push(pt);
                    mesh.normals.push(DVec3::Y);
                    mesh.uvs
                        .push([pt.x + chunk_offset_x, -(pt.z + chunk_offset_z)]);
                    water_curv.push(depth_frac * 2.0 - 1.0);
                }
                mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
                mesh.sources.push(FaceSource::BODY);
            }
        }
    }

    if mesh.positions.is_empty() {
        return None;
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

fn clip_water_quad_to_chunk(
    quad: &[(DVec3, f32); 4],
    half_x: f64,
    half_z: f64,
) -> Vec<(DVec3, f32)> {
    fn clip_plane<F>(poly: &[(DVec3, f32)], dist: F) -> Vec<(DVec3, f32)>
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
                out.push((p, df));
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
}
