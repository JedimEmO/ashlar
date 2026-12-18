//! Unified `ashlar-material` graph library and PBR baker for character clothing,
//! leather, armour, polymer, and wood equipment.
//!
//! Every built-in equipment material (`cloth:linen`, `cloth:calico`, `cloth:satin`,
//! `cloth:silk`, `cloth:wool`, `cloth:gambeson`, `cloth:doublet`, `cloth:velvet`,
//! `cloth:cloak`, `cloth:tabard`, `cloth:ripstop`, `cloth:webbing`, `cloth:coated`,
//! `polymer:rubber`, `polymer:boots`, `polymer:gloves`, `leather:cured`,
//! `leather:belt`, `leather:boots`, `leather:brigandine`, `metal:forged_steel`,
//! `metal:dark_iron`, `metal:gilded_bronze`, `metal:blade_steel`, `jewel:cut_stone`, `wood:oak`)
//! is authored as a validated [`MaterialGraph`] in [`people_material_library`]
//! (built on `ashlar-material`'s own stdlib & node vocabulary), guaranteeing:
//! - Exact integer-period tiling with zero seam tears.
//! - Resolution-independent height-derived tangent-space normals.
//! - Native `f32` [`Planes`] output directly consumable by `ashlar-material`'s
//!   Toksvig roughness-widening mip chain and parallel KTX2 block encoders.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroUsize;

use ashlar_material::{
    Channel, HammeredOutput, Input, MaterialGraph, MaterialGraphBuilder, MaterialGraphLibrary,
    MathOp, Param, ParamValue, PbrOutput, StreakDirection, WeaveOutput, WeavePattern, WoodOutput,
    bake::{BakeRequest, MIN_RESOLUTION, Planes, rasterise},
    nodes::{
        AnisotropicStreak, Clamp, Decompose, HammeredMetal, Invert, Levels, Math, Mix, Noise,
        OcclusionFromHeight, Scratches, Uv, Voronoi, VoronoiOutput, Weave, WoodGrain,
    },
    stdlib,
};
use ashlar_people::{MaterialBinding, MaterialParam};

use crate::image::{RgbaImage, downsample_rgba, planes_to_rgba};

/// Complete glTF 2.0 / Bevy 0.20 PBR texture triplet synthesized from a [`MaterialBinding`].
#[derive(Clone, Debug)]
pub struct PbrTextureSet {
    /// sRGB RGBA8 base colour map.
    pub albedo: RgbaImage,
    /// Linear tangent-space RGBA8 normal map.
    pub normal: RgbaImage,
    /// Linear RGBA8 ORM map (`R = AO`, `G = Roughness`, `B = Metallic`, `A = 255`).
    pub orm: RgbaImage,
    /// Suggested UV tiling scale `(u, v)` for tileable materials (`(1.0, 1.0)` for trim-banded).
    pub uv_scale: [f32; 2],
    /// Cloth sheen intensity in `[0, 1]` (non-zero for woven/velvet fabrics).
    pub sheen: f32,
}

/// A material written in Rust rather than as a graph, registered with
/// [`MaterialSynthCatalog::register`].
///
/// It is handed the binding and the bake's side in texels, and returns planes of that
/// side and the cloth sheen in `[0, 1]`.
pub type MaterialGeneratorFn = fn(&MaterialBinding, u32) -> (Planes, f32);

/// Why a material could not be baked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabricError {
    /// The key that was baked: the graph's, or the binding's for a generator.
    pub key: String,
    /// What went wrong.
    pub message: String,
}

impl std::fmt::Display for FabricError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "material '{}': {}", self.key, self.message)
    }
}

impl std::error::Error for FabricError {}

/// The equipment materials: a [`MaterialGraphLibrary`] of graphs, the sheen each one is
/// drawn with, and any generators written in Rust.
///
/// A binding's key picks, in order: a generator registered under it with
/// [`Self::register`], a graph registered under it, or the built-in graph its prefix
/// names (`cloth:*_wool` reads as wool). A game adds a graph with [`Self::register_graph`].
pub struct MaterialSynthCatalog {
    library: MaterialGraphLibrary,
    sheens: HashMap<String, f32>,
    /// Each built-in graph's normal strength at each of [`SLOPE_SIZES`], as a multiple
    /// of the strength it is authored with.
    slopes: HashMap<String, [f32; 4]>,
    overrides: HashMap<String, MaterialGeneratorFn>,
}

impl Default for MaterialSynthCatalog {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl MaterialSynthCatalog {
    /// Create a catalog pre-populated with `ashlar-material`'s stdlib plus all
    /// built-in character clothing, leather, polymer, metal, and wood graphs.
    #[must_use]
    pub fn with_builtins() -> Self {
        let library = people_material_library();
        let sheens = BUILTIN_SHEENS
            .iter()
            .map(|&(key, sheen)| (key.to_owned(), sheen))
            .collect();
        let slopes = BUILTIN_SLOPES
            .iter()
            .map(|&(key, slope)| (key.to_owned(), slope))
            .collect();
        Self {
            library,
            sheens,
            slopes,
            overrides: HashMap::new(),
        }
    }

    /// Access the underlying validated [`MaterialGraphLibrary`].
    #[must_use]
    pub const fn library(&self) -> &MaterialGraphLibrary {
        &self.library
    }

    /// Register or replace a graph under its `id`, drawn with cloth sheen `sheen` in
    /// `[0, 1]` (zero for anything that is not cloth). It bakes with the normal strength
    /// it declares at every size.
    pub fn register_graph(&mut self, graph: MaterialGraph, sheen: f32) {
        self.sheens.insert(graph.id.clone(), sheen.clamp(0.0, 1.0));
        self.slopes.remove(&graph.id);
        self.library.insert(graph);
    }

    /// Register a generator written in Rust for `material_key`. It takes precedence over
    /// any graph under the same key.
    pub fn register(&mut self, material_key: impl Into<String>, generator: MaterialGeneratorFn) {
        self.overrides.insert(material_key.into(), generator);
    }

    /// Resolve a [`MaterialBinding`] into a graph key in [`Self::library`], typed
    /// `ashlar-surface` parameter map, and cloth sheen scalar.
    #[must_use]
    pub fn resolve_graph<'a>(
        &'a self,
        binding: &'a MaterialBinding,
    ) -> (&'a str, BTreeMap<String, ParamValue>, f32) {
        let key = binding.material.as_str();
        let graph_key = if self.library.get(key).is_some() {
            key
        } else {
            fallback_graph_key(key)
        };
        let sheen = self.sheens.get(graph_key).copied().unwrap_or(0.0);
        let params = build_graph_params(binding, self.library.get(graph_key));
        (graph_key, params, sheen)
    }

    /// Bake `binding` to linear `f32` [`Planes`] and its cloth sheen, through a
    /// registered generator or through `ashlar-material`'s CPU rasteriser with its rows
    /// divided across at most `threads` threads.
    ///
    /// `resolution` is clamped to a power-of-two in `256..=4096`.
    ///
    /// # Errors
    ///
    /// Returns [`FabricError`] when the graph does not rasterise, or a generator returns
    /// planes of the wrong size.
    pub fn synthesize_planes(
        &self,
        binding: &MaterialBinding,
        resolution: u32,
        threads: NonZeroUsize,
    ) -> Result<(Planes, f32), FabricError> {
        let bake_res = resolution
            .next_power_of_two()
            .clamp(MIN_RESOLUTION, ashlar_material::bake::MAX_RESOLUTION);
        if let Some(generator) = self.overrides.get(binding.material.as_str()) {
            let (planes, sheen) = generator(binding, bake_res);
            let texels = (bake_res as usize).pow(2);
            if planes.resolution != bake_res
                || planes.base_color.len() != texels
                || planes.normal.len() != texels
                || planes.roughness.len() != texels
                || planes.metallic.len() != texels
                || planes.occlusion.len() != texels
            {
                return Err(FabricError {
                    key: binding.material.clone(),
                    message: format!(
                        "the generator returned planes of {} texels a side, asked for {bake_res}",
                        planes.resolution
                    ),
                });
            }
            return Ok((planes, sheen.clamp(0.0, 1.0)));
        }
        let (graph_key, params, sheen) = self.resolve_graph(binding);
        let graph = self.library.get(graph_key).ok_or_else(|| FabricError {
            key: graph_key.to_owned(),
            message: "no graph under this key".to_owned(),
        })?;
        let sized;
        let graph = match self.slopes.get(graph_key) {
            Some(slope) => {
                sized = sized_builtin(graph, bake_res, slope);
                &sized
            }
            None => graph,
        };
        let req = BakeRequest {
            graph,
            library: &self.library,
            params: &params,
            resolution: bake_res,
            mips: false,
            threads: Some(threads),
        };
        let (planes, _report) = rasterise(&req).map_err(|err| FabricError {
            key: graph_key.to_owned(),
            message: err.to_string(),
        })?;
        Ok((planes, sheen))
    }

    /// [`Self::synthesize_planes`] on one thread, encoded as RGBA8 at `size × size`.
    ///
    /// # Errors
    ///
    /// Returns [`FabricError`] as [`Self::synthesize_planes`] does.
    pub fn synthesize(
        &self,
        binding: &MaterialBinding,
        size: u32,
    ) -> Result<PbrTextureSet, FabricError> {
        let (planes, sheen) = self.synthesize_planes(binding, size, NonZeroUsize::MIN)?;
        let (albedo, normal, orm) = planes_to_rgba(&planes, false);
        let (albedo, normal, orm) = if planes.resolution == size {
            (albedo, normal, orm)
        } else {
            (
                downsample_rgba(&albedo, size),
                downsample_rgba(&normal, size),
                downsample_rgba(&orm, size),
            )
        };
        Ok(PbrTextureSet {
            albedo,
            normal,
            orm,
            uv_scale: [1.0, 1.0],
            sheen,
        })
    }
}

/// The map sizes a built-in graph's normal strength is given at.
const SLOPE_SIZES: [u32; 4] = [256, 512, 1024, 2048];

/// Each built-in graph's normal strength at 256, 512, 1024 and 2048 texels, as a
/// multiple of the strength the graph is authored with.
///
/// The graphs replaced hand-written synthesisers that took the normal from a two-texel
/// difference, so on a smaller map the same relief came out steeper and on a larger one
/// shallower, and the looks were tuned with that. These are the ratios of the old maps'
/// RMS slope to the graphs' at each size, so a garment's relief reads as it did at every
/// size the cook bakes. Where a graph's finest detail is too fine for a small map the
/// ratio is above the map's texel ratio, and the coarser relief carries the slope the fine
/// one had. The doublet keeps its ratio at 1024 at every size, because its old placket
/// edges were one texel hard and no height in `0..=1` reaches them. Satin's normal is
/// under one step of an eight-bit map at every size, so it is left as authored; linen at
/// 256 and coated cloth at 256 and 512 are within one step of the old maps whatever the
/// multiple.
const BUILTIN_SLOPES: [(&str, [f32; 4]); 31] = [
    ("cloth:linen", [1.74, 1.61, 0.997, 0.506]),
    ("cloth:linen_tunic", [2.3, 1.23, 0.64, 0.33]),
    ("cloth:calico", [1.74, 1.61, 0.997, 0.506]),
    ("cloth:damask", [1.; 4]),
    ("cloth:satin", [1.0, 1.0, 1.0, 1.0]),
    ("cloth:silk", [1.0, 1.0, 1.0, 1.0]),
    ("cloth:wool", [4.33, 1.66, 1.02, 0.446]),
    ("cloth:wool_trousers", [5.0, 2.45, 1.08, 0.52]),
    ("cloth:bound_wool", [5.0, 2.45, 1.08, 0.52]),
    ("cloth:gambeson", [3.63, 1.91, 1.01, 0.527]),
    ("cloth:velvet", [7.04, 2.23, 1.0, 0.466]),
    ("cloth:cloak", [6.24, 2.35, 1.1, 0.561]),
    ("cloth:tabard", [6.02, 2.43, 1.19, 0.638]),
    ("cloth:doublet", [4.97, 1.94, 1.0, 0.599]),
    ("cloth:ripstop", [2.65, 1.53, 0.997, 0.596]),
    ("cloth:webbing", [5.51, 2.22, 1.0, 0.48]),
    ("cloth:coated", [1.73, 1.35, 1.02, 0.449]),
    ("polymer:rubber", [2.35, 1.33, 0.981, 0.576]),
    ("polymer:boots", [4.13, 2.16, 1.0, 0.497]),
    ("polymer:gloves", [2.35, 1.33, 0.981, 0.576]),
    ("leather:cured", [2.94, 1.52, 0.997, 0.598]),
    ("leather:belt", [3.51, 1.59, 1.0, 0.612]),
    ("leather:boots", [2.94, 1.52, 0.997, 0.598]),
    ("leather:brigandine", [2.87, 1.62, 0.995, 0.589]),
    ("metal:forged_steel", [2.49, 1.7, 0.98, 0.525]),
    ("metal:dark_iron", [2.49, 1.7, 0.98, 0.525]),
    ("metal:gilded_bronze", [2.49, 1.7, 0.98, 0.525]),
    ("jewel:cut_stone", [1.; 4]),
    ("metal:blade_steel", [2.49, 1.7, 0.98, 0.525]),
    ("wood:oak", [5.41, 2.26, 0.987, 0.449]),
    ("wood:oak_painted_shield", [5.41, 2.26, 0.987, 0.449]),
];

/// Linen's threads across a repeat: about 4 mm each over a metre-wide panel.
const LINEN_THREADS: u32 = 256;

/// The normal-strength multiple for a bake of `size` texels: read off `slope` in steps of
/// log2 of the size, and carried on by the last step's ratio past 2048.
fn slope_at(slope: &[f32; 4], size: u32) -> f32 {
    let step = (size.max(1) as f32).log2() - (SLOPE_SIZES[0] as f32).log2();
    let lower = (step.floor().max(0.0) as usize).min(2);
    let t = step - lower as f32;
    let (a, b) = (slope[lower].ln(), slope[lower + 1].ln());
    (a + (b - a) * t).exp()
}

/// A built-in graph as it bakes at `size`: its normal strength scaled by `slope`, and
/// linen's weave halved on a 512 map, where 256 threads land two texels to a thread and
/// sample to a flat field.
fn sized_builtin(graph: &MaterialGraph, size: u32, slope: &[f32; 4]) -> MaterialGraph {
    let mut sized = match graph.id.as_str() {
        // The jacket and trousers reserve four samples per crossing. Two can
        // put both samples on the same flank, one always lands on the crest.
        "cloth:linen_tunic" if size < 4 * LINEN_THREADS => cloth_linen(&graph.id, false, size / 4),
        "cloth:wool_trousers" | "cloth:bound_wool" if size < 512 => cloth_wool(&graph.id, size / 4),
        "cloth:linen" | "cloth:calico" if size == 512 => {
            cloth_linen(&graph.id, graph.id == "cloth:calico", LINEN_THREADS / 2)
        }
        _ => graph.clone(),
    };
    sized.output.normal_strength *= slope_at(slope, size);
    sized
}

/// Build the complete [`MaterialGraphLibrary`] containing `ashlar-material`'s
/// stdlib graphs plus all people equipment material graphs.
#[must_use]
pub fn people_material_library() -> MaterialGraphLibrary {
    let mut lib = stdlib::graphs();
    for graph in [
        cloth_linen("cloth:linen", false, LINEN_THREADS),
        cloth_linen("cloth:linen_tunic", false, LINEN_THREADS),
        cloth_linen("cloth:calico", true, LINEN_THREADS),
        cloth_damask("cloth:damask"),
        cloth_satin("cloth:satin"),
        cloth_satin("cloth:silk"),
        cloth_wool("cloth:wool", 128),
        cloth_wool("cloth:wool_trousers", 128),
        cloth_wool("cloth:bound_wool", 128),
        cloth_gambeson("cloth:gambeson"),
        cloth_velvet("cloth:velvet", Emblem::None),
        cloth_velvet("cloth:cloak", Emblem::None),
        cloth_velvet("cloth:tabard", Emblem::Sun),
        cloth_velvet("cloth:doublet", Emblem::Placket),
        cloth_ripstop("cloth:ripstop", false),
        cloth_ripstop("cloth:webbing", true),
        cloth_coated("cloth:coated"),
        polymer_rubber("polymer:rubber", false),
        polymer_rubber("polymer:boots", true),
        polymer_rubber("polymer:gloves", false),
        leather_cured("leather:cured", false, false),
        leather_cured("leather:belt", true, false),
        leather_cured("leather:boots", false, true),
        leather_brigandine("leather:brigandine"),
        metal_forged("metal:forged_steel"),
        metal_forged("metal:dark_iron"),
        metal_forged("metal:gilded_bronze"),
        metal_forged("metal:blade_steel"),
        cut_stone("jewel:cut_stone"),
        wood_oak("wood:oak"),
        wood_oak("wood:oak_painted_shield"),
    ] {
        lib.insert(graph);
    }
    lib
}

/// The cloth sheen of each built-in graph that has one.
const BUILTIN_SHEENS: [(&str, f32); 24] = [
    ("cloth:velvet", 0.72),
    ("cloth:cloak", 0.72),
    ("cloth:tabard", 0.72),
    ("cloth:doublet", 0.72),
    ("cloth:damask", 0.244),
    ("cloth:satin", 0.55),
    ("cloth:silk", 0.55),
    ("cloth:wool", 0.55),
    ("cloth:wool_trousers", 0.55),
    ("cloth:bound_wool", 0.55),
    ("cloth:gambeson", 0.48),
    ("cloth:linen", 0.42),
    ("cloth:linen_tunic", 0.42),
    ("cloth:calico", 0.42),
    ("cloth:ripstop", 0.30),
    ("cloth:webbing", 0.30),
    ("cloth:coated", 0.12),
    ("leather:cured", 0.08),
    ("leather:belt", 0.08),
    ("leather:boots", 0.08),
    ("leather:brigandine", 0.08),
    ("polymer:rubber", 0.02),
    ("polymer:boots", 0.02),
    ("polymer:gloves", 0.02),
];

fn fallback_graph_key(key: &str) -> &'static str {
    if key.starts_with("cloth:") {
        if key.contains("gambeson") || key.contains("quilted") {
            return "cloth:gambeson";
        }
        if key.contains("doublet") {
            return "cloth:doublet";
        }
        if key.contains("tabard") {
            return "cloth:tabard";
        }
        if key.contains("velvet") || key.contains("cloak") || key.contains("mantle") {
            return "cloth:velvet";
        }
        if key.contains("silk") || key.contains("satin") {
            return "cloth:satin";
        }
        if key.contains("wool") || key.contains("trousers") {
            return "cloth:wool";
        }
        if key.contains("webbing") {
            return "cloth:webbing";
        }
        if key.contains("ripstop") {
            return "cloth:ripstop";
        }
        if key.contains("coated") {
            return "cloth:coated";
        }
        return "cloth:linen";
    }
    if key.starts_with("leather:") {
        if key.contains("brigandine") || key.contains("studded") {
            return "leather:brigandine";
        }
        if key.contains("belt") {
            return "leather:belt";
        }
        if key.contains("boots") {
            return "leather:boots";
        }
        return "leather:cured";
    }
    if key.starts_with("metal:") || key.starts_with("steel:") {
        return "metal:forged_steel";
    }
    if key.starts_with("wood:") {
        return "wood:oak";
    }
    if key.starts_with("polymer:") {
        if key.contains("boots") {
            return "polymer:boots";
        }
        return "polymer:rubber";
    }
    "cloth:linen"
}

fn build_graph_params(
    binding: &MaterialBinding,
    graph: Option<&MaterialGraph>,
) -> BTreeMap<String, ParamValue> {
    let mut out = BTreeMap::new();
    let Some(graph) = graph else {
        return out;
    };
    let declared = |name: &str| graph.params.iter().any(|p| p.name == name);

    let fb = binding.fallback;
    let dye = match binding.params.get("dye") {
        Some(MaterialParam::Color(c)) => c.map(|x| x.clamp(0.005, 1.0)),
        _ => [
            fb.base_color[0].clamp(0.005, 1.0),
            fb.base_color[1].clamp(0.005, 1.0),
            fb.base_color[2].clamp(0.005, 1.0),
        ],
    };
    if declared("dye") {
        out.insert("dye".into(), ParamValue::Color(dye));
    } else if declared("color") {
        out.insert("color".into(), ParamValue::Color(dye));
    } else if declared("tint") {
        out.insert("tint".into(), ParamValue::Color(dye));
    }

    if let Some(MaterialParam::Color(tcol)) = binding.params.get("trim") {
        if declared("trim") {
            out.insert("trim".into(), ParamValue::Color(*tcol));
        }
        if declared("has_trim") {
            out.insert("has_trim".into(), ParamValue::Float(1.0));
        }
    }

    let clamp_to_param = |name: &str, v: f32| -> f32 {
        graph
            .params
            .iter()
            .find(|p| p.name == name)
            .and_then(|p| p.range)
            .map_or(v, |(lo, hi)| v.clamp(lo, hi))
    };

    if let Some(MaterialParam::Float(w)) = binding.params.get("wear")
        && declared("wear")
    {
        out.insert("wear".into(), ParamValue::Float(clamp_to_param("wear", *w)));
    }
    if let Some(MaterialParam::Float(et)) = binding.params.get("edge_trim")
        && declared("edge_trim")
    {
        out.insert(
            "edge_trim".into(),
            ParamValue::Float(clamp_to_param("edge_trim", *et)),
        );
    }
    if declared("base_roughness") {
        out.insert(
            "base_roughness".into(),
            ParamValue::Float(clamp_to_param("base_roughness", fb.roughness)),
        );
    }
    if declared("base_metallic") {
        // The range starts at 0.75, so a fallback with no metal in it still reads as steel.
        out.insert(
            "base_metallic".into(),
            ParamValue::Float(clamp_to_param("base_metallic", fb.metallic)),
        );
    }

    // Forward any additional graph-declared parameters directly, clamped to declared ranges.
    for (k, &v) in &binding.params {
        if !out.contains_key(k)
            && let Some(param) = graph.params.iter().find(|p| p.name == *k)
            && std::mem::discriminant(&param.value) == std::mem::discriminant(&v)
        {
            let v = match (v, param.range) {
                (ParamValue::Float(f), Some((lo, hi))) => ParamValue::Float(f.clamp(lo, hi)),
                _ => v,
            };
            out.insert(k.clone(), v);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Graph builder helpers
// ---------------------------------------------------------------------------

fn m(op: MathOp, a: impl Into<Input>, b: impl Into<Input>) -> Math {
    Math::new(op, a, b)
}

fn p(name: &str) -> Input {
    Input::param(name)
}

fn remap(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).out_range(low, high)
}

fn ramp(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).in_range(low, high)
}

/// Horizontal band in `[v_lo, v_hi]`, rising to one over 0.008 in UV inside each edge.
fn v_band(v_node: &str, v_lo: f32, v_hi: f32) -> Math {
    let feather = 0.008;
    let rise = ramp(v_node, v_lo, v_lo + feather);
    let fall = Invert::new(ramp(v_node, v_hi - feather, v_hi));
    m(MathOp::Mul, rise, fall)
}

/// Distance from nearest integer multiple of `count` along `coord`, in `0..=0.5`.
fn from_line(coord: &str, count: f32) -> Math {
    Math::unary(
        MathOp::Abs,
        m(
            MathOp::Sub,
            Math::unary(
                MathOp::Fract,
                m(MathOp::Add, m(MathOp::Mul, coord, count), 0.5),
            ),
            0.5,
        ),
    )
}

fn finish_graph(
    g: MaterialGraphBuilder,
    output: PbrOutput,
    tile_m: f32,
    relief_m: f32,
) -> MaterialGraph {
    finish_graph_with_cavity(g, output, tile_m, relief_m, None)
}

/// Bind `height` with a normal of `relief_m` metres over a `tile_m` repeat, and an
/// occlusion from that relief, darkened further by the node `cavity` names.
fn finish_graph_with_cavity(
    g: MaterialGraphBuilder,
    output: PbrOutput,
    tile_m: f32,
    relief_m: f32,
    cavity: Option<&str>,
) -> MaterialGraph {
    let strength = relief_m / tile_m;
    let g = g
        .node("phys_h", m(MathOp::Mul, "height", strength))
        .node("ao_raw", OcclusionFromHeight::new("phys_h").radius(0.012));
    let g = match cavity {
        Some(cavity) => g.node(
            "ao_clamped",
            Clamp::new(m(
                MathOp::Mul,
                remap("ao_raw", 0.55, 1.0),
                Invert::new(cavity),
            )),
        ),
        None => g.node("ao_clamped", Clamp::new(remap("ao_raw", 0.55, 1.0))),
    };
    g.tile_metres([tile_m; 2])
        .output(
            output
                .height("height")
                .occlusion("ao_clamped")
                .normal_strength(strength),
        )
        .into_graph()
}

// ---------------------------------------------------------------------------
// Built-in equipment MaterialGraphs (all periods <= 256 for 256..=4096 baking)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_lines)]
fn cloth_linen(id: &str, printed: bool, threads: u32) -> MaterialGraph {
    use MathOp::{Add, Max, Mul};
    // A garment panel spans about a metre, so 256 threads is roughly a 4 mm thread: coarse
    // homespun, but cloth and not a waffle.
    let cloth = Weave::new()
        .x(threads)
        .y(threads)
        .pattern(WeavePattern::Plain)
        .width(0.86)
        .seed(211);
    let homespun = id == "cloth:linen_tunic";
    // Calico's trim is its ink.
    let trim = if printed {
        [0.88, 0.70, 0.49]
    } else {
        [0.82, 0.66, 0.36]
    };
    let mut g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.45, 0.40, 0.32]))
        .param(Param::color("trim", trim))
        .param(Param::float("has_trim", 0.0).range(0.0, 1.0))
        .param(Param::float("wear", 0.18).range(0.0, 1.0))
        .param(Param::float("edge_trim", 1.0).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("on_thread", cloth.output(WeaveOutput::Mask))
        .node("thread_id", cloth.output(WeaveOutput::Id))
        .node("slub", Noise::perlin().periods(16, 32).octaves(2).seed(213))
        .node("mottle", Noise::perlin().period(4).octaves(3).seed(217))
        .node(
            "weave_shade",
            m(
                Mul,
                if homespun {
                    Mix::new(0.67, 1.14, "weave_h")
                } else {
                    Mix::new(0.84, 1.08, "weave_h")
                },
                if homespun {
                    m(Mul, remap("slub", 0.66, 1.22), remap("mottle", 0.53, 1.20))
                } else {
                    m(Mul, remap("slub", 0.92, 1.08), remap("mottle", 0.90, 1.08))
                },
            ),
        );
    g = if homespun {
        // Long streaks from the dye bath run with the warp. Small irregular
        // flecks of raw flax show through at the tops of raised threads.
        g.node(
            "dye_bath",
            Noise::perlin().periods(64, 4).octaves(2).seed(219),
        )
        .node(
            "thread_rgb",
            m(
                Mul,
                p("dye"),
                m(Mul, "weave_shade", remap("dye_bath", 0.56, 1.34)),
            ),
        )
        .node(
            "flecks",
            m(Mul, ramp("slub", 0.60, 0.81), ramp("weave_h", 0.55, 0.9)),
        )
        .node(
            "cloth_rgb",
            Mix::new(
                "thread_rgb",
                [0.49, 0.41, 0.32],
                m(Mul, "flecks", m(Add, 0.13, p("wear"))),
            ),
        )
    } else {
        g.node("cloth_rgb", m(Mul, p("dye"), "weave_shade"))
    };

    if printed {
        g = calico_print(g);
    } else if homespun {
        g = tablet_braid(g);
    } else {
        g = g
            .node(
                "border_raw",
                m(
                    Max,
                    v_band("v", 0.89, 0.96),
                    m(Mul, v_band("v", 0.015, 0.055), 0.85),
                ),
            )
            .node(
                "border_mask",
                m(Mul, m(Mul, "border_raw", p("has_trim")), p("edge_trim")),
            )
            .node(
                "dyed_rgb",
                Mix::new(
                    "cloth_rgb",
                    m(Mul, p("trim"), Mix::new(0.82, 1.12, "weave_h")),
                    "border_mask",
                ),
            );
    }

    let g = g
        .node(
            "worn_rgb",
            Mix::new(
                "dyed_rgb",
                m(Add, m(Mul, "dyed_rgb", 1.16), 0.012),
                m(Mul, m(Mul, p("wear"), 0.25), "weave_h"),
            ),
        )
        .node(
            "rough_base",
            Clamp::new(m(
                Add,
                Mix::new(0.88, 0.78, "weave_h"),
                m(Mul, p("wear"), 0.06),
            )),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new(
                "rough_base",
                m(Mul, "rough_base", 0.72),
                "border_mask",
            )),
        )
        .node("metallic", Clamp::new(m(Mul, "border_mask", 0.22)))
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, m(Mul, "weave_h", 0.62), m(Mul, "slub", 0.16)),
                m(Add, m(Mul, "mottle", 0.08), m(Mul, "border_mask", 0.14)),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("worn_rgb")
            .roughness("roughness")
            .metallic("metallic"),
        0.5,
        0.000_49,
    )
}

/// Five linked lozenges with contrasting eyes, between two lines of
/// backstitch. The band either fills a narrow facing or occupies just the
/// last few centimetres of a longer panel. Keep the same yarn and ageing
/// as the field, lifting the lighter thread where it crosses the dark warp.
fn tablet_braid(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Abs, Add, Max, Mul, Sub};
    g.param(Param::float("band_scale", 1.).range(1., 32.))
        .node("along", from_line("u", 5.))
        .node("across", m(Mul, p("band_scale"), Invert::new("v")))
        .node("radius", Math::unary(Abs, m(Sub, "across", 0.5)))
        .node("diamond", m(Add, "along", m(Mul, "radius", 1.54)))
        .node("outline", v_band("diamond", 0.345, 0.51))
        .node("eye", Invert::new(ramp("diamond", 0.09, 0.16)))
        .node(
            "stitch",
            m(
                Mul,
                v_band("radius", 0.365, 0.425),
                Invert::new(ramp(from_line("u", 30.), 0.31, 0.43)),
            ),
        )
        .node("pattern", m(Max, m(Max, "eye", "outline"), "stitch"))
        .node(
            "band",
            m(
                Mul,
                m(Mul, p("has_trim"), p("edge_trim")),
                Invert::new(ramp("radius", 0.47, 0.5)),
            ),
        )
        .node("border_mask", m(Mul, "band", "pattern"))
        .node(
            "ground",
            Mix::new("cloth_rgb", m(Mul, "cloth_rgb", 0.19), "band"),
        )
        .node(
            "dyed_rgb",
            Mix::new(
                "ground",
                m(Mul, p("trim"), Mix::new(0.57, 1.15, "weave_h")),
                "border_mask",
            ),
        )
}

/// Calico's print: a staggered repeat of five-petal flowers with a pair of leaves each,
/// ten across and ten down, every flower turned, shifted and sized by its cell. The ink
/// follows the weave. Wires `dyed_rgb` and a zero `border_mask`.
#[allow(clippy::too_many_lines)]
fn calico_print(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Add, Atan2, Cos, Floor, Fract, Max, Mul, Sin, Sqrt, Sub};
    // Angles in radians as the old print wrote them, read by `Sin` and `Cos` in turns.
    let turns = |x: &str| m(Mul, x, 1.0 / std::f32::consts::TAU);
    let length = |x: &str, y: &str| Math::unary(Sqrt, m(Add, m(Mul, x, x), m(Mul, y, y)));
    let leaf = |g: MaterialGraphBuilder, name: &str, x: f32, y: f32, tilt: f32| {
        let dx = format!("{name}_dx");
        let dy = format!("{name}_dy");
        let ex = format!("{name}_ex");
        let ey = format!("{name}_ey");
        g.node(dx.as_str(), m(Sub, "motif_x", x))
            .node(dy.as_str(), m(Sub, "motif_y", y))
            .node(
                ex.as_str(),
                m(
                    Mul,
                    m(Add, dx.as_str(), m(Mul, dy.as_str(), tilt)),
                    1.0 / 0.056,
                ),
            )
            .node(ey.as_str(), m(Mul, dy.as_str(), 1.0 / 0.106))
            .node(name, Clamp::new(m(Mul, m(Sub, 1.0, length(&ex, &ey)), 5.0)))
    };
    let g = g
        .node("row", Math::unary(Floor, m(Mul, "v", 10.0)))
        .node("column", m(Add, m(Mul, "u", 10.0), m(Mul, "row", 0.5)))
        .node(
            "column_id",
            Math::unary(
                Floor,
                m(Sub, Math::unary(Floor, "column"), m(Mul, "row", 0.5)),
            ),
        )
        // `column_id` mod 10, plus ten per row.
        .node(
            "cell_id",
            m(
                Add,
                m(
                    Sub,
                    "column_id",
                    m(Mul, Math::unary(Floor, m(Mul, "column_id", 0.1)), 10.0),
                ),
                m(Mul, "row", 10.0),
            ),
        )
        .node("phase", m(Mul, "cell_id", 2.39996))
        .node("phase_sin", Math::unary(Sin, turns("phase")))
        .node("phase_cos", Math::unary(Cos, turns("phase")))
        .node(
            "cell_x",
            m(
                Sub,
                m(Sub, Math::unary(Fract, "column"), 0.5),
                m(Mul, Math::unary(Sin, m(Mul, turns("phase"), 2.0)), 0.13),
            ),
        )
        .node(
            "cell_y",
            m(
                Sub,
                m(Sub, Math::unary(Fract, m(Mul, "v", 10.0)), 0.5),
                m(Mul, "phase_cos", 0.12),
            ),
        )
        .node("motif_scale", m(Add, 0.95, m(Mul, "phase_sin", 0.2)))
        .node(
            "motif_x",
            m(
                Mul,
                m(
                    Sub,
                    m(Mul, "phase_cos", "cell_x"),
                    m(Mul, "phase_sin", "cell_y"),
                ),
                "motif_scale",
            ),
        )
        .node(
            "motif_y",
            m(
                Mul,
                m(
                    Add,
                    m(Mul, "phase_sin", "cell_x"),
                    m(Mul, "phase_cos", "cell_y"),
                ),
                "motif_scale",
            ),
        )
        .node("bloom_x", m(Add, "motif_x", 0.07))
        .node("bloom_y", m(Add, "motif_y", 0.07))
        .node("bloom_r", length("bloom_x", "bloom_y"))
        .node(
            "petals",
            Math::unary(Cos, m(Mul, m(Atan2, "bloom_y", "bloom_x"), 5.0)),
        )
        .node(
            "flower",
            Clamp::new(m(
                Add,
                m(
                    Mul,
                    m(Sub, m(Add, 0.105, m(Mul, "petals", 0.064)), "bloom_r"),
                    45.0,
                ),
                0.5,
            )),
        );
    let g = leaf(g, "leaf_a", 0.02, 0.14, -0.66);
    let g = leaf(g, "leaf_b", 0.13, 0.075, 0.77);
    g.node("leaves", m(Max, "leaf_a", "leaf_b"))
        .node(
            "with_leaf",
            Mix::new("cloth_rgb", m(Mul, p("dye"), 0.38), m(Mul, "leaves", 0.82)),
        )
        .node(
            "dyed_rgb",
            Mix::new(
                "with_leaf",
                m(Mul, p("trim"), Mix::new(0.82, 1.0, "weave_h")),
                m(Mul, "flower", 0.94),
            ),
        )
        .node("border_mask", Clamp::new(0.0))
}

// A silk damask. The field and the sprigs are the same dye, with
// the warp facing out on one and the weft on the other. A second,
// metallic thread is only thrown across the narrow woven borders.
#[allow(clippy::too_many_lines)]
fn cloth_damask(id: &str) -> MaterialGraph {
    use MathOp::{Abs, Add, Cos, Max, Mul, Sub};
    let cloth = Weave::new()
        .x(96)
        .y(96)
        .pattern(WeavePattern::Twill { step: 4 });
    let streak = AnisotropicStreak::new()
        .periods(4, 4)
        .stretch(18)
        .octaves(2)
        .sharpness(0.42)
        .direction(StreakDirection::AlongV)
        .seed(372);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.092, 0.008, 0.021]))
        .param(Param::color("trim", [0.55, 0.274, 0.061]))
        .param(Param::float("has_trim", 0.).range(0., 1.))
        .param(Param::float("wear", 0.06).range(0., 1.))
        .param(Param::float("edge_trim", 0.).range(0., 1.))
        .param(Param::float("band_scale", 1.).range(1., 32.))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("weave", cloth.output(WeaveOutput::Height))
        .node("fibre", streak)
        .node("mottle", Noise::perlin().period(6).octaves(3).seed(381))
        // Pointed leaves branch from a rising stem. Mirroring a single
        // quadrant makes both edges of a full repeat match.
        .node("x", from_line("u", 4.))
        .node("row", m(Mul, "v", m(Max, 3., m(Mul, 0.5, p("band_scale")))))
        .node("y", from_line("row", 1.))
        .node("stem", Invert::new(ramp("x", 0.013, 0.031)))
        .node("arc", Math::unary(Cos, "row"))
        .node(
            "arch",
            Math::unary(Abs, m(Sub, "x", m(Add, 0.286, m(Mul, "arc", 0.154)))),
        )
        .node("vine", Invert::new(ramp("arch", 0.013, 0.034)))
        .node(
            "blade",
            m(
                Add,
                m(Mul, 1.82, Math::unary(Abs, m(Sub, "x", m(Mul, "y", 0.53)))),
                Math::unary(Abs, m(Sub, "y", 0.17)),
            ),
        )
        .node("leaf", Invert::new(ramp("blade", 0.138, 0.17)))
        .node(
            "bud",
            m(Add, m(Mul, "y", 0.7), Math::unary(Abs, m(Sub, "x", 0.263))),
        )
        .node("eye", Invert::new(ramp("bud", 0.048, 0.075)))
        .node(
            "bough",
            m(Max, "leaf", m(Max, "stem", m(Max, "eye", "vine"))),
        )
        // At the hem, a continuous scrolling thread with two couched
        // selvedges. A neck binding uses the same repeat at full width.
        .node("across", m(Mul, p("band_scale"), Invert::new("v")))
        .node("dist", Math::unary(Abs, m(Sub, "across", 0.5)))
        .node(
            "wave",
            m(
                Mul,
                0.225,
                Math::unary(Abs, Math::unary(Cos, m(Mul, "u", 4.))),
            ),
        )
        .node("cord", Math::unary(Abs, m(Sub, "dist", "wave")))
        .node("scroll", Invert::new(ramp("cord", 0.037, 0.067)))
        .node("beads", m(Add, from_line("u", 8.), m(Mul, "dist", 1.7)))
        .node("pearl", Invert::new(ramp("beads", 0.108, 0.162)))
        .node(
            "braid",
            m(Max, "pearl", m(Max, "scroll", v_band("dist", 0.34, 0.415))),
        )
        .node(
            "band",
            m(
                Mul,
                p("edge_trim"),
                m(Mul, p("has_trim"), Invert::new(ramp("dist", 0.46, 0.50))),
            ),
        )
        .node("thread", m(Mul, "braid", "band"))
        .node(
            "body",
            m(
                Mul,
                p("dye"),
                m(
                    Mul,
                    remap("fibre", 0.86, 1.09),
                    remap("mottle", 0.91, 1.085),
                ),
            ),
        )
        .node("figured", m(Mul, "body", Mix::new(0.91, 1.65, "bough")))
        .node("ground", Mix::new("figured", m(Mul, "body", 0.36), "band"))
        .node(
            "albedo",
            Mix::new(
                "ground",
                m(Mul, p("trim"), remap("weave", 0.65, 1.2)),
                "thread",
            ),
        )
        .node(
            "nap",
            m(
                Add,
                Mix::new(0.682, 0.552, "bough"),
                remap("fibre", -0.054, 0.054),
            ),
        )
        .node(
            "roughness",
            Mix::new(m(Add, "nap", m(Mul, p("wear"), 0.1)), 0.305, "thread"),
        )
        .node("metallic", m(Mul, "thread", 0.72))
        .node(
            "height",
            m(
                Add,
                m(Add, m(Mul, "weave", 0.32), m(Mul, "fibre", 0.26)),
                m(Add, m(Mul, "thread", 0.24), m(Mul, "bough", 0.125)),
            ),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic"),
        0.38,
        0.000_56,
    )
}

fn cloth_satin(id: &str) -> MaterialGraph {
    use MathOp::{Add, Mul};
    let streak = AnisotropicStreak::new()
        .periods(2, 2)
        .stretch(32)
        .octaves(2)
        .sharpness(0.35)
        .direction(StreakDirection::AlongV)
        .seed(241);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.18, 0.26, 0.24]))
        .param(Param::float("wear", 0.12).range(0.0, 1.0))
        .param(Param::float("base_roughness", 0.45).range(0.30, 0.70))
        .node("streak", streak)
        .node("mottle", Noise::perlin().period(4).octaves(2).seed(243))
        .node("rumple", Noise::perlin().period(8).octaves(3).seed(245))
        .node(
            "albedo",
            m(
                Mul,
                p("dye"),
                m(
                    Mul,
                    remap("streak", 0.96, 1.04),
                    remap("mottle", 0.94, 1.06),
                ),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                p("base_roughness"),
                m(
                    Add,
                    remap("streak", -0.04, 0.04),
                    m(Add, remap("mottle", -0.05, 0.05), m(Mul, p("wear"), 0.12)),
                ),
            )),
        )
        .node(
            "height",
            Clamp::new(m(Add, m(Mul, "rumple", 0.55), m(Mul, "streak", 0.18))),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0),
        0.5,
        0.000_49,
    )
}

// Turn the diagonal of the twill back on itself down the centre
// of the binding. The silk thread stands proud of the felted wool.
fn herringbone_edge(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Abs, Add, Max, Mul, Sub};
    g.param(Param::color("trim", [0.44, 0.29, 0.085]))
        .param(Param::float("edge_trim", 1.).range(0., 1.))
        .param(Param::float("has_trim", 0.).range(0., 1.))
        .param(Param::float("band_scale", 1.).range(1., 32.))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("across", m(Mul, p("band_scale"), Invert::new("v")))
        .node("radius", Math::unary(Abs, m(Sub, "across", 0.5)))
        .node(
            "band",
            m(
                Mul,
                m(Mul, p("has_trim"), p("edge_trim")),
                Invert::new(ramp("radius", 0.46, 0.5)),
            ),
        )
        .node("angle", m(Sub, m(Mul, "u", 12.), m(Mul, "radius", 2.3)))
        .node(
            "twist",
            m(
                Mul,
                Invert::new(ramp(from_line("angle", 1.), 0.10, 0.22)),
                Invert::new(ramp("radius", 0.24, 0.30)),
            ),
        )
        .node("selvedge", v_band("radius", 0.32, 0.425))
        .node("silk", m(Mul, "band", m(Max, "twist", "selvedge")))
        .node("ribbon", Mix::new("ground", m(Mul, "ground", 0.23), "band"))
        .node(
            "albedo",
            Mix::new(
                "ribbon",
                m(Mul, p("trim"), Mix::new(0.61, 1.09, "weave_h")),
                "silk",
            ),
        )
        .node(
            "roughness",
            Mix::new("nap", remap("warp", 0.43, 0.58), "silk"),
        )
        .node(
            "height",
            Clamp::new(m(Add, "cloth_h", m(Mul, "silk", 0.25))),
        )
}

fn cloth_wool(id: &str, threads: u32) -> MaterialGraph {
    use MathOp::{Add, Mul};
    let cloth = Weave::new()
        .x(threads)
        .y(threads)
        .pattern(WeavePattern::Twill { step: 4 })
        .width(0.90)
        .seed(223);
    let bound = id == "cloth:bound_wool";
    let coarse = id == "cloth:wool_trousers" || bound;
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.06, 0.05, 0.045]))
        .param(Param::float("wear", 0.22).range(0.0, 1.0))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("warp", cloth.output(WeaveOutput::Warp))
        .node("fuzz", Noise::perlin().period(128).octaves(2).seed(227))
        .node("felt", Noise::perlin().period(8).octaves(3).seed(229))
        .node(
            if bound { "ground" } else { "albedo" },
            m(
                Mul,
                p("dye"),
                m(
                    Mul,
                    if coarse {
                        Mix::new(0.64, 1.11, "weave_h")
                    } else {
                        Mix::new(0.88, 1.07, "weave_h")
                    },
                    if coarse {
                        m(Mul, remap("felt", 0.6, 1.22), remap("fuzz", 0.72, 1.16))
                    } else {
                        m(Mul, remap("felt", 0.92, 1.07), remap("fuzz", 0.95, 1.04))
                    },
                ),
            ),
        )
        .node(
            if bound { "nap" } else { "roughness" },
            Clamp::new(m(Add, remap("fuzz", 0.85, 0.95), m(Mul, p("wear"), 0.03))),
        )
        .node(
            if bound { "cloth_h" } else { "height" },
            Clamp::new(m(
                Add,
                m(Add, m(Mul, "weave_h", 0.56), m(Mul, "warp", 0.18)),
                m(Add, m(Mul, "fuzz", 0.14), m(Mul, "felt", 0.10)),
            )),
        );
    let g = if bound { herringbone_edge(g) } else { g };
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0),
        0.5,
        0.000_23,
    )
}

#[allow(clippy::too_many_lines)]
fn cloth_gambeson(id: &str) -> MaterialGraph {
    use MathOp::{Add, Max, Min, Mul, Pow, Sin, Sub};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Plain)
        .width(0.88)
        .seed(251);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.05, 0.06, 0.055]))
        .param(Param::color("trim", [0.42, 0.32, 0.16]))
        .param(Param::float("has_trim", 0.0).range(0.0, 1.0))
        .param(Param::float("wear", 0.22).range(0.0, 1.0))
        .param(Param::float("edge_trim", 1.0).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("mottle", Noise::perlin().period(4).octaves(3).seed(253))
        // Rotated diamond grid (`10 × 10` diamonds across UV repeat).
        .node("du_raw", m(Add, m(Mul, "u", 10.0), m(Mul, "v", 10.0)))
        .node("dv_raw", m(Sub, m(Mul, "u", 10.0), m(Mul, "v", 10.0)))
        .node("du", Math::unary(MathOp::Fract, "du_raw"))
        .node("dv", Math::unary(MathOp::Fract, "dv_raw"))
        // Half-sine cushion dome inside each quilted diamond (`sin(du * 0.5 turns) = sin(pi * du)`).
        .node("su", Clamp::new(Math::unary(Sin, m(Mul, "du", 0.5))))
        .node("sv", Clamp::new(Math::unary(Sin, m(Mul, "dv", 0.5))))
        .node("cushion", m(Pow, m(Mul, "su", "sv"), 0.45))
        // Recessed stitch grooves along diamond boundaries.
        .node("edge_u", m(Min, "du", m(Sub, 1.0, "du")))
        .node("edge_v", m(Min, "dv", m(Sub, 1.0, "dv")))
        .node("edge_d", m(Min, "edge_u", "edge_v"))
        .node("groove", Invert::new(ramp("edge_d", 0.0, 0.06)))
        .node(
            "quilted_rgb",
            m(
                Mul,
                m(
                    Mul,
                    p("dye"),
                    m(
                        Add,
                        Mix::new(0.68, 1.10, "cushion"),
                        m(
                            Add,
                            remap("weave_h", -0.05, 0.06),
                            remap("mottle", -0.06, 0.06),
                        ),
                    ),
                ),
                Mix::new(1.0, 0.70, "groove"),
            ),
        )
        .node(
            "worn_rgb",
            Mix::new(
                "quilted_rgb",
                m(Add, m(Mul, "quilted_rgb", 1.18), 0.014),
                m(Mul, m(Mul, p("wear"), 0.35), m(Mul, "cushion", "cushion")),
            ),
        )
        .node(
            "border_raw",
            m(Max, v_band("v", 0.90, 0.97), v_band("v", 0.01, 0.06)),
        )
        .node(
            "border_mask",
            m(Mul, m(Mul, "border_raw", p("has_trim")), p("edge_trim")),
        )
        .node(
            "albedo",
            Mix::new(
                "worn_rgb",
                m(Mul, p("trim"), Mix::new(0.80, 1.08, "weave_h")),
                m(Mul, "border_mask", 0.85),
            ),
        )
        .node(
            "rough_base",
            Clamp::new(m(
                Add,
                Mix::new(0.90, 0.78, "cushion"),
                m(Mul, "groove", 0.08),
            )),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new(
                "rough_base",
                m(Mul, "rough_base", 0.75),
                "border_mask",
            )),
        )
        .node("metallic", Clamp::new(m(Mul, "border_mask", 0.18)))
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(
                    Sub,
                    m(Add, m(Mul, "cushion", 0.72), m(Mul, "weave_h", 0.08)),
                    m(Mul, "groove", 0.28),
                ),
                m(Mul, "border_mask", 0.14),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic"),
        0.5,
        0.002_1,
    )
}

/// What a velvet graph draws besides its hem.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Emblem {
    /// Plain velvet.
    None,
    /// The tabard's heraldic sun on the chest (a disc, a ring and eight rays) and a stripe
    /// down each edge, in the trim colour.
    Sun,
    /// The doublet's placket down the front: two braids, a row of frogs and a recessed
    /// seam between them, drawn in the trim colour, gold unless a trim is given.
    Placket,
}

/// A smooth mask that is one where `x` lies within `half` of `centre`, with a feather
/// of `feather` either side.
fn near(x: impl Into<Input>, centre: f32, half: f32, feather: f32) -> Invert {
    Invert::new(ramp(
        Math::unary(MathOp::Abs, m(MathOp::Sub, x, centre)),
        (half - feather).max(0.0),
        half + feather,
    ))
}

#[allow(clippy::too_many_lines)]
fn cloth_velvet(id: &str, emblem: Emblem) -> MaterialGraph {
    use MathOp::{Abs, Add, Atan2, Cos, Max, Min, Mul, Pow, Sqrt, Sub};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Plain)
        .width(0.92)
        .seed(261);
    let mut g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.10, 0.02, 0.03]))
        .param(Param::color("trim", [0.68, 0.52, 0.20]))
        .param(Param::float("has_trim", 0.0).range(0.0, 1.0))
        .param(Param::float("wear", 0.16).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("nap", Noise::perlin().period(128).octaves(2).seed(263))
        .node("mottle", Noise::perlin().period(4).octaves(3).seed(265))
        .node(
            "hem_grime",
            m(Mul, ramp("v", 0.82, 1.0), m(Mul, p("wear"), 0.32)),
        )
        .node(
            "base_rgb",
            m(
                Mul,
                m(
                    Mul,
                    p("dye"),
                    m(
                        Mul,
                        Mix::new(0.84, 1.08, "nap"),
                        m(
                            Mul,
                            remap("mottle", 0.90, 1.10),
                            Mix::new(0.95, 1.04, "weave_h"),
                        ),
                    ),
                ),
                Invert::new("hem_grime"),
            ),
        )
        // The hem: a band of diamond keys between two pinstripes.
        .node("hem_band", v_band("v", 0.87, 0.955))
        .node("pin_top", v_band("v", 0.850, 0.862))
        .node("pin_bot", v_band("v", 0.962, 0.974))
        .node(
            "key_u",
            Math::unary(
                Abs,
                m(Sub, Math::unary(MathOp::Fract, m(Mul, "u", 26.0)), 0.5),
            ),
        )
        .node(
            "key_v",
            Math::unary(
                Abs,
                m(Sub, Clamp::new(m(Mul, m(Sub, "v", 0.87), 1.0 / 0.085)), 0.5),
            ),
        )
        .node(
            "diamond",
            m(Sub, 1.0, m(Mul, m(Add, "key_u", "key_v"), 2.0)),
        )
        .node(
            "key",
            m(
                Mul,
                ramp("diamond", 0.16, 0.20),
                Invert::new(ramp("diamond", 0.60, 0.64)),
            ),
        )
        .node(
            "hem_emb",
            Clamp::new(m(
                Add,
                m(Mul, m(Mul, "hem_band", "key"), 0.92),
                m(Mul, m(Max, "pin_top", "pin_bot"), 0.88),
            )),
        );

    g = match emblem {
        Emblem::None => g
            .node("emb", m(Mul, "hem_emb", p("has_trim")))
            .node("placket", Clamp::new(0.0))
            .node("seam", Clamp::new(0.0)),
        Emblem::Sun => g
            // The sun on the chest, centred at (0.5, 0.40), squashed in v as the old one was.
            .node("sx", m(Sub, "u", 0.5))
            .node("sy", m(Mul, m(Sub, "v", 0.40), 2.1))
            .node(
                "sun_r",
                Math::unary(Sqrt, m(Add, m(Mul, "sx", "sx"), m(Mul, "sy", "sy"))),
            )
            .node("disc", Invert::new(ramp("sun_r", 0.072, 0.076)))
            .node("ring", near("sun_r", 0.098, 0.009, 0.002))
            // Eight rays: cos(8θ) cubed above zero sets how far each reaches past r = 0.126.
            .node(
                "ray",
                m(
                    Pow,
                    m(
                        Max,
                        Math::unary(Cos, m(Mul, m(Atan2, "sy", "sx"), 8.0)),
                        0.0,
                    ),
                    3.0,
                ),
            )
            .node(
                "rays",
                m(
                    Mul,
                    ramp("sun_r", 0.123, 0.125),
                    Invert::new(ramp(
                        m(Sub, "sun_r", m(Add, 0.126, m(Mul, "ray", 0.100))),
                        -0.002,
                        0.002,
                    )),
                ),
            )
            .node("d_edge", m(Min, "u", m(Sub, 1.0, "u")))
            .node("edge_stripe", near("d_edge", 0.043, 0.008, 0.001))
            .node(
                "sun",
                m(Max, m(Max, "disc", "ring"), m(Max, "rays", "edge_stripe")),
            )
            .node(
                "emb",
                m(Mul, m(Max, "hem_emb", m(Mul, "sun", 0.94)), p("has_trim")),
            )
            .node("placket", Clamp::new(0.0))
            .node("seam", Clamp::new(0.0)),
        Emblem::Placket => g
            // The front of the doublet is at u = 0 and u = 1.
            .node("d_front", m(Min, "u", m(Sub, 1.0, "u")))
            .node("in_placket_v", v_band("v", 0.05, 0.88))
            .node("braid_a", near("d_front", 0.015, 0.0042, 0.0008))
            .node("braid_b", near("d_front", 0.044, 0.0038, 0.0008))
            .node(
                "clasp_row",
                near(
                    Math::unary(MathOp::Fract, m(Mul, "v", 11.0)),
                    0.5,
                    0.07,
                    0.01,
                ),
            )
            .node("in_frog_u", Invert::new(ramp("d_front", 0.040, 0.044)))
            .node(
                "placket",
                m(
                    Mul,
                    "in_placket_v",
                    Clamp::new(m(
                        Add,
                        m(Mul, m(Max, "braid_a", "braid_b"), 0.92),
                        m(Mul, m(Mul, "clasp_row", "in_frog_u"), 0.85),
                    )),
                ),
            )
            // The recessed seam down the very front, where nothing is embroidered.
            .node(
                "seam",
                m(
                    Mul,
                    m(
                        Mul,
                        "in_placket_v",
                        Invert::new(ramp("d_front", 0.005, 0.007)),
                    ),
                    Invert::new("placket"),
                ),
            )
            .node("emb", m(Mul, "hem_emb", p("has_trim"))),
    };

    let g = g
        .node(
            "hem_rgb",
            Mix::new(
                "base_rgb",
                m(Mul, p("trim"), Mix::new(0.86, 1.14, "weave_h")),
                "emb",
            ),
        )
        .node(
            "placket_rgb",
            Mix::new(
                "hem_rgb",
                m(Mul, p("trim"), Mix::new(0.82, 1.10, "weave_h")),
                "placket",
            ),
        )
        .node(
            "albedo",
            // 0.55 of the encoded colour, which is 0.27 of the linear one.
            m(Mul, "placket_rgb", Mix::new(1.0, 0.27, "seam")),
        )
        .node(
            "rough_cloth",
            Clamp::new(m(Add, remap("nap", 0.80, 0.92), m(Mul, "hem_grime", 0.12))),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new(
                Mix::new("rough_cloth", 0.42, "emb"),
                0.36,
                "placket",
            )),
        )
        .node(
            "metallic",
            Clamp::new(Mix::new(m(Mul, "emb", 0.52), 0.62, "placket")),
        )
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(
                    Add,
                    m(Add, m(Mul, "nap", 0.28), m(Mul, "weave_h", 0.18)),
                    m(
                        Add,
                        m(Mul, "mottle", 0.12),
                        // The placket's braid is raised further than the hem's, as it was
                        // drawn with a normal two and a half times as strong.
                        m(Max, m(Mul, "emb", 0.36), m(Mul, "placket", 0.62)),
                    ),
                ),
                m(Mul, "seam", 0.32),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic"),
        0.5,
        0.000_47,
    )
}

fn cloth_ripstop(id: &str, webbing: bool) -> MaterialGraph {
    use MathOp::{Add, Max, Mul, Sin, Sub};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Plain)
        .width(0.90)
        .seed(241);
    let mut g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.05, 0.056, 0.064]))
        .param(Param::float("wear", 0.15).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("grain", Noise::perlin().period(128).octaves(1).seed(243))
        .node("mottle", Noise::perlin().period(4).octaves(2).seed(247));
    if webbing {
        g = g.node(
            "ridge",
            remap(Math::unary(Sin, m(Mul, "v", 36.0)), 0.0, 1.0),
        );
    } else {
        g = g.node(
            "ridge",
            m(
                Max,
                Invert::new(ramp(from_line("u", 48.0), 0.06, 0.16)),
                Invert::new(ramp(from_line("v", 48.0), 0.06, 0.16)),
            ),
        );
    }
    let g = g
        .node(
            "albedo",
            m(
                Mul,
                p("dye"),
                m(
                    Mul,
                    Mix::new(0.93, 1.08, "ridge"),
                    m(
                        Mul,
                        remap("grain", 0.96, 1.04),
                        m(Add, remap("mottle", 0.96, 1.04), m(Mul, p("wear"), 0.04)),
                    ),
                ),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(Sub, 0.74, m(Mul, "ridge", 0.06)),
                m(Mul, p("wear"), 0.05),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, m(Mul, "ridge", 0.55), m(Mul, "weave_h", 0.18)),
                m(Mul, "grain", 0.10),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0),
        0.4,
        if webbing { 0.000_20 } else { 0.000_145 },
    )
}

fn cloth_coated(id: &str) -> MaterialGraph {
    use MathOp::{Abs, Add, Mul, Sub};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Plain)
        .width(0.92)
        .seed(271);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.60, 0.61, 0.59]))
        .param(Param::float("wear", 0.15).range(0.0, 1.0))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("mottle", Noise::perlin().period(4).octaves(2).seed(273))
        .node("flex_n", Noise::perlin().period(8).octaves(2).seed(277))
        .node(
            "dull",
            m(
                Mul,
                Invert::new(ramp(Math::unary(Abs, m(Sub, "flex_n", 0.5)), 0.0, 0.06)),
                Mix::new(0.3, 1.0, p("wear")),
            ),
        )
        .node(
            "albedo",
            m(
                Mul,
                m(Mul, p("dye"), Mix::new(0.97, 1.01, "weave_h")),
                m(
                    Mul,
                    remap("mottle", 0.97, 1.03),
                    Mix::new(1.0, 0.95, "dull"),
                ),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(Add, 0.44, m(Mul, "weave_h", 0.06)),
                m(Mul, "dull", 0.18),
            )),
        )
        .node(
            "height",
            Clamp::new(m(Add, m(Mul, "weave_h", 0.16), m(Mul, "mottle", 0.14))),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0),
        0.5,
        0.000_15,
    )
}

fn polymer_rubber(id: &str, boots: bool) -> MaterialGraph {
    use MathOp::{Add, Mul, Sin, Sub};
    let mut g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.025, 0.026, 0.028]))
        .param(Param::float("wear", 0.20).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node(
            "stipple",
            Voronoi::new()
                .period(128)
                .jitter(1.0)
                .seed(501)
                .output(VoronoiOutput::Distance),
        )
        .node("mottle", Noise::perlin().period(4).octaves(2).seed(503))
        .node("scuff_n", Noise::perlin().period(8).octaves(3).seed(505))
        .node("scuff", m(Mul, ramp("scuff_n", 0.62, 0.86), p("wear")));

    if boots {
        g = g.node("sole", ramp("v", 0.85, 0.87)).node(
            "tread",
            m(
                Mul,
                "sole",
                // Lugs round the sole about a centimetre apart.
                remap(Math::unary(Sin, m(Mul, "u", 90.0)), 0.0, 1.0),
            ),
        );
    } else {
        g = g
            .node("sole", Clamp::new(0.0))
            .node("tread", Clamp::new(0.0));
    }

    let g = g
        .node(
            "base_rgb",
            m(
                Mul,
                p("dye"),
                m(
                    Mul,
                    remap("stipple", 0.94, 1.04),
                    remap("mottle", 0.94, 1.06),
                ),
            ),
        )
        .node(
            "scuffed",
            Mix::new(
                "base_rgb",
                m(Add, m(Mul, p("dye"), 1.5), 0.025),
                m(Mul, "scuff", 0.4),
            ),
        )
        .node(
            "albedo",
            Mix::new("scuffed", m(Mul, p("dye"), 0.55), m(Mul, "sole", 0.8)),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(
                    Sub,
                    m(Add, 0.64, m(Mul, "stipple", 0.08)),
                    m(Mul, "scuff", 0.10),
                ),
                m(Mul, "sole", 0.12),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, m(Mul, "stipple", 0.18), m(Mul, "mottle", 0.08)),
                m(Mul, "tread", 0.62),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0),
        0.3,
        if boots { 0.000_22 } else { 0.000_27 },
    )
}

#[allow(clippy::too_many_lines)]
fn leather_cured(id: &str, is_belt: bool, is_boots: bool) -> MaterialGraph {
    use MathOp::{Abs, Add, Max, Mul, Sub};
    let grain = if is_belt {
        Voronoi::new().periods(100, 36)
    } else {
        Voronoi::new().period(96)
    }
    .jitter(0.92)
    .seed(301);
    let tooled = is_belt || is_boots;
    let mut g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.10, 0.05, 0.025]))
        .param(Param::float("wear", 0.28).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("border", grain.output(VoronoiOutput::Edge))
        .node("pebble", ramp("border", 0.0, 0.34))
        .node(
            "crease_n",
            Noise::perlin().periods(8, 16).octaves(3).seed(305),
        )
        .node(
            "crack",
            m(
                Mul,
                Invert::new(ramp(
                    Math::unary(Abs, m(Sub, "crease_n", 0.5)),
                    0.005,
                    0.028,
                )),
                Mix::new(0.35, 1.0, p("wear")),
            ),
        )
        .node("burnish", Noise::perlin().period(4).octaves(2).seed(309))
        .node("patina", Noise::perlin().period(2).octaves(2).seed(311));

    if is_belt {
        g = g
            .node(
                "edge_dark",
                Mix::new(
                    1.0,
                    0.70,
                    ramp(Math::unary(Abs, m(Sub, "v", 0.5)), 0.35, 0.5),
                ),
            )
            .node(
                "st_band",
                m(
                    Max,
                    Invert::new(ramp(Math::unary(Abs, m(Sub, "v", 0.18)), 0.009, 0.020)),
                    Invert::new(ramp(Math::unary(Abs, m(Sub, "v", 0.82)), 0.009, 0.020)),
                ),
            )
            .node(
                "st_dash",
                Invert::new(ramp(from_line("u", 28.0), 0.27, 0.33)),
            )
            .node("stitch", m(Mul, "st_band", "st_dash"))
            .node(
                "channel",
                m(Max, v_band("v", 0.199, 0.22), v_band("v", 0.78, 0.801)),
            )
            .node("finish_tone", Mix::new(0.78, 0.25, "channel"));
    } else if is_boots {
        g = boot_panels(g);
    } else {
        g = g
            .node("edge_dark", Clamp::new(1.0))
            .node("stitch", Clamp::new(0.0))
            .node("finish_tone", Clamp::new(1.0));
    }

    let g = g
        .node(
            "base_rgb",
            m(
                Mul,
                m(
                    Mul,
                    p("dye"),
                    m(
                        Mul,
                        if tooled {
                            Mix::new(0.58, 1.09, "pebble")
                        } else {
                            Mix::new(0.84, 1.02, "pebble")
                        },
                        m(
                            Mul,
                            if tooled {
                                remap("burnish", 0.55, 1.27)
                            } else {
                                remap("burnish", 0.88, 1.12)
                            },
                            if tooled {
                                remap("patina", 0.56, 1.24)
                            } else {
                                remap("patina", 0.86, 1.14)
                            },
                        ),
                    ),
                ),
                m(
                    Mul,
                    Mix::new(1.0, if tooled { 0.51 } else { 0.82 }, "crack"),
                    m(Mul, "edge_dark", "finish_tone"),
                ),
            ),
        )
        .node(
            "scuff",
            m(Mul, ramp("burnish", 0.62, 0.86), m(Mul, p("wear"), 0.35)),
        )
        .node(
            "scuffed",
            Mix::new("base_rgb", m(Add, m(Mul, p("dye"), 1.32), 0.018), "scuff"),
        )
        .node(
            "albedo",
            Mix::new(
                "scuffed",
                m(Add, m(Mul, p("dye"), 1.66), 0.046),
                m(Mul, "stitch", if is_boots { 0.62 } else { 0.94 }),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(Sub, Mix::new(0.68, 0.44, "burnish"), m(Mul, "pebble", 0.04)),
                m(Add, m(Mul, "scuff", 0.16), m(Mul, "crack", 0.14)),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(
                    Add,
                    m(Add, 0.25, m(Mul, "pebble", 0.42)),
                    m(Mul, "stitch", 0.26),
                ),
                m(Mul, "crack", 0.18),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0),
        0.3,
        if is_belt {
            0.000_256
        } else if is_boots {
            0.000_24
        } else {
            0.000_146
        },
    )
}

/// The upper is laid out toe forward at u=0 and welt down at v=1.
/// On the quarter the seam dips from the high heel counter to the vamp,
/// with a second row of saddle stitching following the folded cuff.
fn boot_panels(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Add, Max, Mul};
    g.param(Param::float("panels", 1.).range(0., 1.))
        .node("side", from_line("u", 1.))
        .node("inset", ramp("side", 0.10, 0.33))
        .node("line", m(Add, "v", m(Mul, "inset", 0.10)))
        .node("welt", ramp("v", 0.931, 0.946))
        .node("toe", ramp("line", 0.804, 0.823))
        .node("fold", Invert::new(ramp("v", 0.118, 0.136)))
        .node("reinforced", m(Max, "fold", "toe"))
        .node("panel", m(Mul, p("panels"), "reinforced"))
        .node(
            "channel",
            m(Max, v_band("line", 0.797, 0.823), v_band("v", 0.113, 0.143)),
        )
        .node(
            "edge_dark",
            Mix::new(1., 0.29, m(Mul, "channel", p("panels"))),
        )
        .node(
            "finish_tone",
            Mix::new(
                Mix::new(0.93, 0.46, "panel"),
                0.22,
                m(Mul, "welt", p("panels")),
            ),
        )
        .node(
            "stitched",
            m(
                Max,
                m(Max, v_band("line", 0.820, 0.835), v_band("v", 0.093, 0.109)),
                v_band("v", 0.916, 0.931),
            ),
        )
        .node("dash", Invert::new(ramp(from_line("u", 56.), 0.21, 0.31)))
        .node("stitch", m(Mul, m(Mul, "stitched", "dash"), p("panels")))
}

/// Leather over hidden steel plates in eight courses of ten, each plate held by a pair of
/// rivets near its top, the courses staggered by half a plate so the rivets follow the
/// overlap.
#[allow(clippy::too_many_lines)]
fn leather_brigandine(id: &str) -> MaterialGraph {
    use MathOp::{Abs, Add, Floor, Fract, Mul, Sqrt, Sub};
    let grain = Voronoi::new().period(96).jitter(0.9).seed(331);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.09, 0.045, 0.024]))
        .param(Param::color("trim", [0.68, 0.56, 0.34]))
        .param(Param::float("wear", 0.28).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("pebble", ramp(grain.output(VoronoiOutput::Edge), 0.0, 0.32))
        .node("burnish", Noise::perlin().period(4).octaves(2).seed(333))
        // Position within the plate: `cu` across, `cv` down, both in `-0.5..0.5`.
        .node("course", m(Mul, "v", 8.0))
        .node(
            "stagger",
            m(
                Mul,
                m(
                    Sub,
                    Math::unary(Floor, "course"),
                    m(Mul, Math::unary(Floor, m(Mul, "course", 0.5)), 2.0),
                ),
                0.5,
            ),
        )
        .node(
            "cu",
            m(
                Sub,
                Math::unary(Fract, m(Add, m(Mul, "u", 10.0), "stagger")),
                0.5,
            ),
        )
        .node("cv", m(Sub, Math::unary(Fract, "course"), 0.5))
        .node("rx", m(Sub, Math::unary(Abs, "cu"), 0.17))
        .node("ry", m(Add, "cv", 0.22))
        .node(
            "rivet_r",
            Math::unary(Sqrt, m(Add, m(Mul, "rx", "rx"), m(Mul, "ry", "ry"))),
        )
        .node("stud_mask", Invert::new(ramp("rivet_r", 0.069, 0.075)))
        .node(
            "stud_dome",
            Math::unary(
                Sqrt,
                m(
                    Sub,
                    1.0,
                    m(Mul, m(Mul, "rivet_r", "rivet_r"), 1.0 / (0.073 * 0.073)),
                ),
            ),
        )
        // A darker ring where each rivet head bears on the leather.
        .node(
            "contact",
            m(
                Mul,
                Invert::new(ramp("rivet_r", 0.073, 0.095)),
                Invert::new("stud_mask"),
            ),
        )
        .node(
            "lap_groove",
            Invert::new(ramp(from_line("v", 8.0), 0.01, 0.045)),
        )
        .node(
            "hide_rgb",
            m(
                Mul,
                p("dye"),
                m(
                    Mul,
                    Mix::new(0.82, 1.04, "pebble"),
                    m(
                        Mul,
                        remap("burnish", 0.88, 1.12),
                        // The laps show in the relief, not the colour.
                        Mix::new(1.0, 0.84, "contact"),
                    ),
                ),
            ),
        )
        .node(
            "albedo",
            Mix::new(
                "hide_rgb",
                m(Mul, p("trim"), Mix::new(0.74, 1.02, "stud_dome")),
                "stud_mask",
            ),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new(Mix::new(0.66, 0.46, "burnish"), 0.35, "stud_mask")),
        )
        .node("metallic", Clamp::new(m(Mul, "stud_mask", 0.82)))
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(
                    Sub,
                    m(Add, 0.20, m(Mul, "pebble", 0.12)),
                    m(Mul, "lap_groove", 0.16),
                ),
                m(Mul, m(Mul, "stud_dome", "stud_mask"), 0.72),
            )),
        );
    let g = g.node("ao_contact", m(Mul, "contact", 0.20));
    finish_graph_with_cavity(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic"),
        0.4,
        0.000_50,
        Some("ao_contact"),
    )
}

#[allow(clippy::too_many_lines)]
fn metal_forged(id: &str) -> MaterialGraph {
    use MathOp::{Add, Max, Mul, Sub};
    let blows = HammeredMetal::new()
        .period(16)
        .jitter(0.85)
        .bevel_smoothness(0.35)
        .depth_variation(0.40)
        .seed(401);
    let brush = AnisotropicStreak::new()
        .periods(2, 2)
        .stretch(32)
        .octaves(2)
        .sharpness(0.40)
        .direction(StreakDirection::AlongV)
        .seed(403);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.54, 0.57, 0.62]))
        .param(Param::color("trim", [0.64, 0.48, 0.19]))
        .param(Param::float("has_trim", 0.0).range(0.0, 1.0))
        .param(Param::float("wear", 0.30).range(0.0, 1.0))
        .param(Param::float("base_roughness", 0.28).range(0.16, 0.55))
        .param(Param::float("base_metallic", 0.92).range(0.75, 0.98))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("blow_h", blows.output(HammeredOutput::Height))
        .node("brush", brush)
        .node("patina", Noise::perlin().period(4).octaves(3).seed(407))
        .node(
            "scratches_raw",
            Scratches::new()
                .count(48)
                .length(0.08)
                .width(0.003)
                .angle(24.0)
                .angle_spread(65.0)
                .seed(409),
        )
        .node("scratch", m(Mul, "scratches_raw", p("wear")))
        .node(
            "steel_rgb",
            m(
                Mul,
                p("dye"),
                m(Mul, remap("brush", 0.88, 1.08), remap("patina", 0.92, 1.08)),
            ),
        )
        .node(
            "scratched_rgb",
            Mix::new(
                "steel_rgb",
                m(Add, m(Mul, p("dye"), 1.24), 0.07),
                m(Mul, "scratch", 0.62),
            ),
        )
        .node(
            "rim_raw",
            m(Max, v_band("v", 0.0, 0.068), v_band("v", 0.932, 1.0)),
        )
        .node("rim", m(Mul, "rim_raw", p("has_trim")))
        .node(
            "albedo",
            Mix::new(
                "scratched_rgb",
                m(Mul, p("trim"), remap("brush", 0.90, 1.08)),
                "rim",
            ),
        )
        .node(
            "rough_steel",
            Clamp::new(m(
                Sub,
                m(
                    Add,
                    p("base_roughness"),
                    m(
                        Add,
                        remap("brush", -0.05, 0.05),
                        remap("patina", -0.06, 0.06),
                    ),
                ),
                m(Mul, "scratch", 0.10),
            )),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new("rough_steel", 0.24, "rim")),
        )
        .node(
            "metal_steel",
            Clamp::new(m(
                Sub,
                p("base_metallic"),
                m(Mul, Invert::new("patina"), m(Mul, p("wear"), 0.10)),
            )),
        )
        .node("metallic", Clamp::new(Mix::new("metal_steel", 0.95, "rim")))
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(
                    Sub,
                    m(Add, m(Mul, "blow_h", 0.45), m(Mul, "brush", 0.18)),
                    m(Mul, "scratch", 0.26),
                ),
                m(Mul, "rim", 0.28),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic"),
        0.4,
        0.000_68,
    )
}

// The mesh supplies a flat normal for each facet. The cutter assigns
// V by the depth of colour through the stone. U runs around its rim.
// A cloudy inclusion changes colour without turning the polished face.
fn cut_stone(id: &str) -> MaterialGraph {
    use MathOp::{Add, Mul};
    let graph = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.42, 0.009, 0.028]))
        .node("transmission", Decompose::new(Uv::new(), Channel::G))
        .node("cloud", Noise::perlin().period(3).octaves(4).seed(413))
        .node(
            "value",
            m(
                Mul,
                remap("transmission", 0.24, 1.57),
                remap("cloud", 0.78, 1.14),
            ),
        )
        .node("albedo", m(Mul, p("dye"), "value"))
        .node("roughness", m(Add, 0.108, m(Mul, "cloud", 0.062)))
        .node("height", m(Mul, "cloud", 0.0));
    finish_graph(
        graph,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.08),
        0.02,
        0.,
    )
}

fn wood_oak(id: &str) -> MaterialGraph {
    use MathOp::{Add, Mul, Sub};
    let wood = WoodGrain::new()
        .periods(2, 2)
        .rings(10)
        .ring_sharpness(0.50)
        .distortion(0.35)
        .fibre_strength(0.35)
        .knot_count(2)
        .knot_radius(0.14)
        .seed(511);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.36, 0.22, 0.11]))
        .param(Param::float("wear", 0.20).range(0.0, 1.0))
        .node("grain", wood.output(WoodOutput::Grain))
        .node("pores", wood.output(WoodOutput::Pores))
        .node("albedo", m(Mul, p("dye"), remap("grain", 0.74, 1.12)))
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(Sub, 0.64, m(Mul, "grain", 0.12)),
                m(Add, m(Mul, "pores", 0.16), m(Mul, p("wear"), 0.08)),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(Add, 0.45, m(Mul, "grain", 0.35)),
                m(Mul, "pores", 0.20),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0),
        0.5,
        0.000_30,
    )
}

#[cfg(test)]
mod tests {
    use ashlar_people::PbrFallback;

    use super::*;

    const FOUR: NonZeroUsize = NonZeroUsize::new(4).unwrap();
    const GOLD: MaterialParam = MaterialParam::Color([0.68, 0.52, 0.20]);

    fn bake(binding: &MaterialBinding, resolution: u32) -> Planes {
        MaterialSynthCatalog::with_builtins()
            .synthesize_planes(binding, resolution, FOUR)
            .expect("bakes")
            .0
    }

    fn binding(key: &str) -> MaterialBinding {
        let fallback = PbrFallback {
            base_color: [0.30, 0.06, 0.05, 1.0],
            ..PbrFallback::default()
        };
        MaterialBinding::new(key, fallback)
    }

    fn texel(planes: &Planes, u: f32, v: f32) -> usize {
        let side = planes.resolution as usize;
        let x = ((u * side as f32) as usize).min(side - 1);
        let y = ((v * side as f32) as usize).min(side - 1);
        y * side + x
    }

    fn luma(planes: &Planes, u: f32, v: f32) -> f32 {
        let rgb = planes.base_color[texel(planes, u, v)];
        0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
    }

    #[test]
    fn damask_keeps_the_metal_thread_at_the_hem() {
        let cloth = binding("cloth:damask")
            .with_param("trim", GOLD)
            .with_param("band_scale", MaterialParam::Float(14.));
        let field = bake(&cloth, 256);
        assert!(field.metallic.iter().all(|v| *v < 0.001));
        let hem = bake(
            &cloth.with_param("edge_trim", MaterialParam::Float(1.)),
            256,
        );
        for row in 0..232 {
            assert!(
                hem.metallic[row * 256..(row + 1) * 256]
                    .iter()
                    .all(|v| *v < 0.001)
            );
        }
        assert!(hem.metallic.iter().filter(|&&v| v > 0.5).count() > 600);
        // The field is woven in two directions, with visibly different nap.
        let (min, max) = field
            .roughness
            .iter()
            .fold((1f32, 0f32), |(low, high), &value| {
                (low.min(value), high.max(value))
            });
        assert!(max - min > 0.10 && min > 0.38);
    }

    #[test]
    fn cut_stone_takes_its_tone_from_the_facet_and_keeps_the_mesh_normal() {
        let planes = bake(&binding("jewel:cut_stone"), 256);
        assert!(luma(&planes, 0.3, 0.83) > 1.8 * luma(&planes, 0.3, 0.17));
        assert!(metal(&planes, 0.5, 0.5) < 0.15);
        let height = planes.height.as_ref().expect("polished");
        let sample = height[0];
        assert!(height.iter().all(|&h| (h - sample).abs() < 1e-6));
    }

    fn metal(planes: &Planes, u: f32, v: f32) -> f32 {
        planes.metallic[texel(planes, u, v)]
    }

    /// RMS of `|n.xy| / n.z` over an eight-bit normal map.
    fn rms_slope(planes: &Planes) -> f32 {
        let (_, normal, _) = planes_to_rgba(planes, false);
        let mut sum = 0.0_f64;
        for px in normal.data.chunks(4) {
            let x = f32::from(px[0]) / 255.0 * 2.0 - 1.0;
            let y = f32::from(px[1]) / 255.0 * 2.0 - 1.0;
            let z = (f32::from(px[2]) / 255.0 * 2.0 - 1.0).max(0.05);
            sum += f64::from((x * x + y * y) / (z * z));
        }
        (sum / (normal.data.len() / 4) as f64).sqrt() as f32
    }

    /// The RMS slope of the normal maps 8da77b5's synthesisers wrote at 256, 512 and 1024
    /// texels, measured by `rms_slope` on `MaterialSynthCatalog::synthesize` from
    /// `git show 8da77b5:crates/ashlar-people-skin/src/materials.rs`, the tabard with a
    /// trim of `GOLD`.
    const OLD_SLOPES: [(&str, bool, [f32; 3]); 4] = [
        ("cloth:gambeson", false, [0.4999, 0.3322, 0.1928]),
        ("cloth:linen", false, [0.0096, 0.1490, 0.1848]),
        ("leather:brigandine", false, [0.0786, 0.0622, 0.0463]),
        ("cloth:tabard", true, [0.0932, 0.0833, 0.0548]),
    ];

    #[test]
    fn garment_relief_is_as_steep_as_it_was_at_every_size() {
        for (key, trimmed, old) in OLD_SLOPES {
            let mut binding = binding(key);
            if trimmed {
                binding = binding.with_param("trim", GOLD);
            }
            for (size, old) in [256, 512, 1024].into_iter().zip(old) {
                let new = rms_slope(&bake(&binding, size));
                // One step of an eight-bit map is the finest difference either can show.
                let within = (old * 0.05).max(2.0 / 255.0);
                assert!(
                    (new - old).abs() <= within,
                    "{key} at {size}: slope {new}, was {old}"
                );
            }
        }
    }

    #[test]
    fn the_slope_multiple_follows_the_size_in_octaves() {
        let slope = [4.0, 2.0, 1.0, 0.5];
        for (size, want) in [
            (256, 4.0),
            (512, 2.0),
            (1024, 1.0),
            (2048, 0.5),
            (4096, 0.25),
        ] {
            assert!((slope_at(&slope, size) - want).abs() < 1e-5, "{size}");
        }
        // A graph a game registers bakes as it declares.
        let mut cat = MaterialSynthCatalog::with_builtins();
        let authored = cloth_linen("cloth:linen", false, LINEN_THREADS);
        let strength = authored.output.normal_strength;
        cat.register_graph(authored, 0.42);
        let (planes, _) = cat
            .synthesize_planes(&binding("cloth:linen"), 256, FOUR)
            .expect("bakes");
        assert_eq!(planes.normal_strength, strength);
    }

    #[test]
    fn every_people_material_graph_validates_and_tiles() {
        let lib = people_material_library();
        lib.check()
            .expect("every people MaterialGraph must pass ashlar-material tiling & type checks");
    }

    #[test]
    fn catalog_bakes_planes_and_pbr_triplets_for_all_classes() {
        let cat = MaterialSynthCatalog::with_builtins();
        for key in [
            "cloth:linen",
            "cloth:calico",
            "cloth:satin",
            "cloth:wool",
            "cloth:gambeson",
            "cloth:doublet",
            "cloth:velvet",
            "cloth:tabard",
            "cloth:ripstop",
            "cloth:webbing",
            "cloth:coated",
            "polymer:rubber",
            "polymer:boots",
            "leather:cured",
            "leather:belt",
            "leather:boots",
            "leather:brigandine",
            "metal:forged_steel",
            "wood:oak",
        ] {
            let binding = binding(key).with_param("trim", GOLD);
            let (planes, _) = cat.synthesize_planes(&binding, 256, FOUR).expect(key);
            assert_eq!(planes.resolution, 256, "{key} planes resolution");
            assert_eq!(planes.base_color.len(), 256 * 256);
            assert!(planes.normal_strength > 0.0, "{key} has a flat normal");
            let set = cat.synthesize(&binding, 256).expect(key);
            assert_eq!(set.albedo.data.len(), 256 * 256 * 4);
            assert_eq!(set.normal.data.len(), 256 * 256 * 4);
            assert_eq!(set.orm.data.len(), 256 * 256 * 4);
        }
    }

    #[test]
    fn the_tabard_wears_a_sun_on_its_chest_and_stripes_at_its_edges() {
        let plain = bake(&binding("cloth:tabard"), 512);
        let trimmed = bake(&binding("cloth:tabard").with_param("trim", GOLD), 512);
        let field = luma(&trimmed, 0.25, 0.62);
        // The disc, the ring, a ray straight up and the gap between disc and ring.
        assert!(luma(&trimmed, 0.5, 0.40) > field * 3.0, "no disc");
        assert!(luma(&trimmed, 0.5 + 0.098, 0.40) > field * 3.0, "no ring");
        assert!(
            luma(&trimmed, 0.5, 0.40 + 0.18 / 2.1) > field * 3.0,
            "no ray"
        );
        assert!(
            luma(&trimmed, 0.5 + 0.085, 0.40) < field * 1.5,
            "disc and ring merged"
        );
        // Between two rays there is no ray.
        let between = 0.18 * (std::f32::consts::TAU / 16.0).cos();
        let between_v = 0.18 * (std::f32::consts::TAU / 16.0).sin() / 2.1;
        assert!(luma(&trimmed, 0.5 + between, 0.40 + between_v) < field * 1.5);
        assert!(metal(&trimmed, 0.5, 0.40) > 0.4);
        assert!(luma(&trimmed, 0.043, 0.5) > field * 3.0, "no edge stripe");
        assert!(
            luma(&trimmed, 1.0 - 0.043, 0.5) > field * 3.0,
            "no edge stripe"
        );
        // Without a trim the tabard is plain, as it was.
        assert!(luma(&plain, 0.5, 0.40) < luma(&plain, 0.25, 0.62) * 1.5);
    }

    #[test]
    fn the_velvet_hem_is_a_row_of_diamond_keys() {
        let hem = bake(&binding("cloth:cloak").with_param("trim", GOLD), 512);
        let field = luma(&hem, 0.3, 0.5);
        // Along the middle of the band a diamond's outline is crossed twice per key.
        let lit: Vec<bool> = (0..512)
            .map(|x| luma(&hem, (x as f32 + 0.5) / 512.0, 0.9125) > field * 2.0)
            .collect();
        let rises = (0..512)
            .filter(|&x| lit[x] && !lit[(x + 511) % 512])
            .count();
        assert_eq!(rises, 52, "two edges for each of 26 keys");
        // The pinstripes above and below.
        assert!(luma(&hem, 0.3, 0.856) > field * 2.0);
        assert!(luma(&hem, 0.3, 0.968) > field * 2.0);
    }

    #[test]
    fn the_doublet_placket_is_gold_without_a_trim_and_its_seam_is_shadowed() {
        let doublet = bake(&binding("cloth:doublet"), 1024);
        let field = luma(&doublet, 0.25, 0.5);
        // A braid on either side of the front, at u = 0.015 and 1 - 0.015.
        assert!(metal(&doublet, 0.015, 0.5) > 0.5);
        assert!(metal(&doublet, 1.0 - 0.015, 0.5) > 0.5);
        assert!(luma(&doublet, 0.015, 0.5) > field * 3.0);
        // A frog across both braids on each clasp row.
        let frog_v = 5.5 / 11.0;
        assert!(metal(&doublet, 0.030, frog_v) > 0.5);
        assert!(metal(&doublet, 0.030, frog_v + 0.5 / 11.0) < 0.1);
        // The seam between two frogs is darker than the velvet beside it.
        let seam_v = 6.0 / 11.0;
        assert!(luma(&doublet, 0.001, seam_v) < field * 0.5);
        assert!(luma(&doublet, 0.999, seam_v) < field * 0.5);
        // Below the placket there is no seam.
        assert!(luma(&doublet, 0.001, 0.95) > field * 0.7);
    }

    #[test]
    fn brigandine_rivets_pair_up_and_stagger_between_courses() {
        let plates = bake(&binding("leather:brigandine"), 512);
        // A course is an eighth of v; each plate's rivets sit 0.22 of a course above its
        // middle and 0.17 of a plate either side of it.
        let rivet_v = |course: f32| (course + 0.5 - 0.22) / 8.0;
        let left = (0.5 - 0.17) / 10.0;
        let right = (0.5 + 0.17) / 10.0;
        for column in 0..10 {
            let shift = column as f32 / 10.0;
            assert!(
                metal(&plates, shift + left, rivet_v(0.0)) > 0.5,
                "plate {column}"
            );
            assert!(
                metal(&plates, shift + right, rivet_v(0.0)) > 0.5,
                "plate {column}"
            );
            // Between the pair, and below it, is leather.
            assert!(metal(&plates, shift + 0.05, rivet_v(0.0)) < 0.1);
            assert!(metal(&plates, shift + left, rivet_v(0.0) + 0.06) < 0.1);
            // The next course is shifted by half a plate.
            assert!(metal(&plates, shift + right, rivet_v(1.0)) < 0.1);
            assert!(metal(&plates, shift + right - 0.05, rivet_v(1.0)) > 0.5);
        }
    }

    #[test]
    fn calico_prints_flowers_with_leaves() {
        let calico = bake(&binding("cloth:calico"), 512);
        let ink = [0.88_f32, 0.70, 0.49];
        let dye = [0.30_f32, 0.06, 0.05];
        let (mut flower, mut leaf) = (0usize, 0usize);
        for [r, g, _] in &calico.base_color {
            // Ink is far brighter than the dye in green; a leaf is the dye darkened.
            if *g > dye[1] * 4.0 && *g > ink[1] * 0.5 {
                flower += 1;
            } else if *r < dye[0] * 0.6 && *r > dye[0] * 0.2 {
                leaf += 1;
            }
        }
        let texels = calico.base_color.len();
        let (flower, leaf) = (flower as f32 / texels as f32, leaf as f32 / texels as f32);
        assert!((0.02..0.12).contains(&flower), "flowers cover {flower}");
        assert!((0.01..0.10).contains(&leaf), "leaves cover {leaf}");
        let linen = bake(&binding("cloth:linen"), 512);
        assert!(linen.base_color.iter().all(|c| c[1] < dye[1] * 4.0));
    }

    #[test]
    fn a_calico_flower_has_five_petals() {
        let calico = bake(&binding("cloth:calico"), 1024);
        // The first cell's flower turns by nothing and stands 0.12 of a cell up, so its
        // centre is at 0.07 / 0.95 of a cell below and left of that.
        let (cu, cv) = (
            (0.5 - 0.07 / 0.95) / 10.0,
            (0.5 + 0.12 - 0.07 / 0.95) / 10.0,
        );
        let radius = 0.12 / 0.95 / 10.0;
        let inked: Vec<bool> = (0..360)
            .map(|k| {
                let a = (k as f32).to_radians();
                let [_, g, _] =
                    calico.base_color[texel(&calico, cu + radius * a.cos(), cv + radius * a.sin())];
                g > 0.3
            })
            .collect();
        let petals = (0..360)
            .filter(|&k| inked[k] && !inked[(k + 359) % 360])
            .count();
        assert_eq!(petals, 5);
    }

    #[test]
    fn boot_soles_have_ninety_lugs_round_them() {
        let boots = bake(&binding("polymer:boots"), 1024);
        let height = boots.height.as_ref().expect("height");
        let row = (0.95 * 1024.0) as usize * 1024;
        // Smoothed over five texels, so the mould's stipple does not count as a lug.
        let smooth: Vec<f32> = (0..1024)
            .map(|x| {
                (0..5)
                    .map(|k| height[row + (x + 1022 + k) % 1024])
                    .sum::<f32>()
                    / 5.0
            })
            .collect();
        let mean = smooth.iter().sum::<f32>() / 1024.0;
        let peaks = (0..1024)
            .filter(|&x| smooth[x] >= mean && smooth[(x + 1023) % 1024] < mean)
            .count();
        assert_eq!(peaks, 90);
    }

    #[test]
    fn tailored_weaves_resolve_on_street_and_dialogue_maps() {
        for key in [
            "cloth:linen_tunic",
            "cloth:wool_trousers",
            "cloth:bound_wool",
        ] {
            for size in [256, 512] {
                let planes = bake(&binding(key), size);
                let slope = rms_slope(&planes);
                assert!((0.035..0.21).contains(&slope), "{key} {size} slope {slope}");
            }
        }
    }

    #[test]
    fn wool_binding_is_a_raised_thread_at_the_edge_only() {
        let wool = binding("cloth:bound_wool")
            .with_param("trim", GOLD)
            .with_param("band_scale", MaterialParam::Float(22.));
        let hem = bake(&wool, 256);
        let bare = bake(&wool.with_param("edge_trim", MaterialParam::Float(0.)), 256);
        for row in 0..244 {
            let span = row * 256..(row + 1) * 256;
            assert_eq!(hem.base_color[span.clone()], bare.base_color[span]);
        }
        let binding = &hem.roughness[245 * 256..];
        assert!(binding.iter().any(|r| *r < 0.6));
        assert!(binding.iter().any(|r| *r > 0.8));
        let raised = hem
            .height
            .as_ref()
            .expect("woven height map")
            .iter()
            .zip(bare.height.as_ref().expect("woven height map"))
            .filter(|(a, b)| **a > **b + 0.1)
            .count();
        assert!(raised > 256);
    }

    #[test]
    fn tablet_braid_follows_the_cut_and_only_uses_the_last_band_of_a_skirt() {
        let linen = binding("cloth:linen_tunic").with_param("trim", GOLD);
        let band = bake(&linen, 256);
        let hem = bake(
            &linen
                .clone()
                .with_param("band_scale", MaterialParam::Float(8.)),
            256,
        );
        let bare = bake(
            &linen.with_param("edge_trim", MaterialParam::Float(0.)),
            256,
        );
        for i in 0..5 {
            let eye = i as f32 / 5.;
            let dark = eye + 0.046;
            assert!(luma(&band, eye, 0.5) > luma(&band, dark, 0.5) * 3.);
            assert!(luma(&hem, eye, 0.9375) > luma(&hem, dark, 0.9375) * 3.);
        }
        for y in 0..220 {
            let at = texel(&hem, 0.5, y as f32 / 256.);
            assert_eq!(hem.base_color[at], bare.base_color[at]);
        }
    }

    #[test]
    fn linen_weaves_256_threads() {
        let linen = bake(&binding("cloth:linen"), 1024);
        let height = linen.height.as_ref().expect("height");
        // Down one column, a thread's crest every four texels.
        let column: Vec<f32> = (0..1024).map(|y| height[y * 1024 + 3]).collect();
        let lag = |k: usize| {
            (0..1024)
                .map(|y| column[y] * column[(y + k) % 1024])
                .sum::<f32>()
        };
        assert!(lag(4) > lag(2), "threads are not four texels apart");
        assert!(lag(4) > lag(8) * 0.95 && lag(8) > lag(6));
    }

    #[test]
    fn a_metal_with_no_metal_in_its_fallback_is_three_quarters_metallic() {
        let cat = MaterialSynthCatalog::with_builtins();
        let steel = binding("metal:forged_steel");
        let (_, params, _) = cat.resolve_graph(&steel);
        assert_eq!(params.get("base_metallic"), Some(&ParamValue::Float(0.75)));
        let mithril = binding("metal:mithril");
        let (_, params, _) = cat.resolve_graph(&mithril);
        assert_eq!(params.get("base_metallic"), Some(&ParamValue::Float(0.75)));
    }

    #[test]
    fn a_registered_generator_is_what_the_planes_path_bakes() {
        fn flat_blue(_: &MaterialBinding, side: u32) -> (Planes, f32) {
            let texels = (side * side) as usize;
            let planes = crate::image::make_planes(
                side,
                0.0,
                vec![[0.0, 0.0, 1.0]; texels],
                vec![[0.0, 0.0, 1.0]; texels],
                vec![1.0; texels],
                vec![0.5; texels],
                vec![0.0; texels],
                None,
            );
            (planes, 0.33)
        }
        let mut cat = MaterialSynthCatalog::with_builtins();
        cat.register("cloth:linen", flat_blue);
        let (planes, sheen) = cat
            .synthesize_planes(&binding("cloth:linen"), 256, FOUR)
            .expect("bakes");
        assert_eq!(planes.base_color[0], [0.0, 0.0, 1.0]);
        assert_eq!(sheen, 0.33);
        let set = cat.synthesize(&binding("cloth:linen"), 256).expect("bakes");
        assert_eq!(&set.albedo.data[0..3], &[0, 0, 255]);
    }

    #[test]
    fn a_graph_under_a_new_key_states_its_sheen() {
        let mut cat = MaterialSynthCatalog::with_builtins();
        cat.register_graph(cloth_linen("cloth:banner", false, LINEN_THREADS), 0.6);
        let banner = binding("cloth:banner");
        let (key, _, sheen) = cat.resolve_graph(&banner);
        assert_eq!((key, sheen), ("cloth:banner", 0.6));
        // A key nothing is registered under takes its fallback's sheen.
        let pennant = binding("cloth:pennant");
        let (key, _, sheen) = cat.resolve_graph(&pennant);
        assert_eq!((key, sheen), ("cloth:linen", 0.42));
    }

    #[test]
    fn a_graph_that_does_not_rasterise_is_an_error() {
        let mut cat = MaterialSynthCatalog::with_builtins();
        let fine = MaterialGraph::builder("cloth:too_fine")
            .node("n", Noise::perlin().period(1024))
            .output(
                PbrOutput::new()
                    .base_color("n")
                    .roughness(0.5)
                    .metallic(0.0),
            )
            .into_graph();
        cat.register_graph(fine, 0.4);
        let err = cat
            .synthesize_planes(&binding("cloth:too_fine"), 256, FOUR)
            .expect_err("a 1024 lattice cannot bake at 256");
        assert_eq!(err.key, "cloth:too_fine");
    }
}
