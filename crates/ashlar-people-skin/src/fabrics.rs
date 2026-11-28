//! Unified `ashlar-material` graph library and PBR baker for character clothing,
//! leather, armour, polymer, and wood equipment.
//!
//! Every built-in equipment material (`cloth:linen`, `cloth:calico`, `cloth:satin`,
//! `cloth:silk`, `cloth:wool`, `cloth:gambeson`, `cloth:doublet`, `cloth:velvet`,
//! `cloth:cloak`, `cloth:tabard`, `cloth:ripstop`, `cloth:webbing`, `cloth:coated`,
//! `polymer:rubber`, `polymer:boots`, `polymer:gloves`, `leather:cured`,
//! `leather:belt`, `leather:boots`, `leather:brigandine`, `metal:forged_steel`,
//! `metal:dark_iron`, `metal:gilded_bronze`, `metal:blade_steel`, `wood:oak`)
//! is authored as a validated [`MaterialGraph`] in [`people_material_library`]
//! (built on `ashlar-material`'s own stdlib & node vocabulary), guaranteeing:
//! - Exact integer-period tiling with zero seam tears.
//! - Resolution-independent height-derived tangent-space normals.
//! - Native `f32` [`Planes`] output directly consumable by `ashlar-material`'s
//!   Toksvig roughness-widening mip chain and parallel KTX2 block encoders.

use std::collections::{BTreeMap, HashMap};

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

/// Optional custom Rust fallback generator registered in [`MaterialSynthCatalog`].
pub type MaterialGeneratorFn = fn(&MaterialBinding, u32) -> PbrTextureSet;

/// Extensible material catalog backed by an [`ashlar_material::MaterialGraphLibrary`].
///
/// Downstream games can register additional [`MaterialGraph`]s via
/// [`Self::register_graph`] (preferred — inherits tiling validation, `Planes`,
/// Toksvig mips, and KTX2 baking) or custom Rust generators via [`Self::register`].
pub struct MaterialSynthCatalog {
    library: MaterialGraphLibrary,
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
        Self {
            library: people_material_library(),
            overrides: HashMap::new(),
        }
    }

    /// Access the underlying validated [`MaterialGraphLibrary`].
    #[must_use]
    pub const fn library(&self) -> &MaterialGraphLibrary {
        &self.library
    }

    /// Register or replace an `ashlar-material` [`MaterialGraph`] under its `id`.
    pub fn register_graph(&mut self, graph: MaterialGraph) {
        self.library.insert(graph);
    }

    /// Register a custom procedural generator override for `material_key`.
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
        let (graph_key, sheen) = if self.library.get(key).is_some() {
            (key, sheen_for_key(key))
        } else {
            let fallback = fallback_graph_key(key);
            (fallback, sheen_for_key(fallback))
        };
        let params = build_graph_params(graph_key, binding, self.library.get(graph_key));
        (graph_key, params, sheen)
    }

    /// Bake `binding` directly to linear `f32` [`Planes`] through `ashlar-material`'s
    /// multi-threaded CPU rasteriser.
    ///
    /// `resolution` is clamped to a power-of-two in `256..=4096`.
    #[must_use]
    pub fn synthesize_planes(&self, binding: &MaterialBinding, resolution: u32) -> (Planes, f32) {
        let bake_res = resolution
            .next_power_of_two()
            .clamp(MIN_RESOLUTION, ashlar_material::bake::MAX_RESOLUTION);
        let (graph_key, params, sheen) = self.resolve_graph(binding);
        let graph = self
            .library
            .get(graph_key)
            .or_else(|| self.library.get("cloth:linen"))
            .expect("built-in cloth:linen graph must exist");
        let req = BakeRequest {
            graph,
            library: &self.library,
            params: &params,
            resolution: bake_res,
            mips: false,
            threads: None,
        };
        let (planes, _report) = rasterise(&req).unwrap_or_else(|err| {
            panic!("failed to rasterise people material '{graph_key}': {err}")
        });
        (planes, sheen)
    }

    /// Synthesize a [`PbrTextureSet`] for `binding` at `size × size` resolution.
    #[must_use]
    pub fn synthesize(&self, binding: &MaterialBinding, size: u32) -> PbrTextureSet {
        if let Some(gen_fn) = self.overrides.get(binding.material.as_str()) {
            return gen_fn(binding, size);
        }
        let (planes, sheen) = self.synthesize_planes(binding, size);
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
        PbrTextureSet {
            albedo,
            normal,
            orm,
            uv_scale: [1.0, 1.0],
            sheen,
        }
    }
}

/// Convenience helper synthesizing a [`PbrTextureSet`] using the default built-in catalog.
#[must_use]
pub fn synthesize_material(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    MaterialSynthCatalog::with_builtins().synthesize(binding, size)
}

/// Build the complete [`MaterialGraphLibrary`] containing `ashlar-material`'s
/// stdlib graphs plus all people equipment material graphs.
#[must_use]
pub fn people_material_library() -> MaterialGraphLibrary {
    let mut lib = stdlib::graphs();
    for graph in [
        cloth_linen("cloth:linen", false),
        cloth_linen("cloth:linen_tunic", false),
        cloth_linen("cloth:calico", true),
        cloth_satin("cloth:satin"),
        cloth_satin("cloth:silk"),
        cloth_wool("cloth:wool"),
        cloth_wool("cloth:wool_trousers"),
        cloth_gambeson("cloth:gambeson"),
        cloth_velvet("cloth:velvet", false, false),
        cloth_velvet("cloth:cloak", false, false),
        cloth_velvet("cloth:tabard", true, false),
        cloth_velvet("cloth:doublet", false, true),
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
        wood_oak("wood:oak"),
        wood_oak("wood:oak_painted_shield"),
    ] {
        lib.insert(graph);
    }
    lib
}

fn sheen_for_key(key: &str) -> f32 {
    match key {
        "cloth:velvet" | "cloth:cloak" | "cloth:tabard" | "cloth:doublet" => 0.72,
        "cloth:satin" | "cloth:silk" | "cloth:wool" | "cloth:wool_trousers" => 0.55,
        "cloth:gambeson" => 0.48,
        "cloth:linen" | "cloth:linen_tunic" | "cloth:calico" => 0.42,
        "cloth:ripstop" | "cloth:webbing" => 0.30,
        "cloth:coated" => 0.12,
        "leather:cured" | "leather:belt" | "leather:boots" | "leather:brigandine" => 0.08,
        "polymer:rubber" | "polymer:boots" | "polymer:gloves" => 0.02,
        _ => 0.0,
    }
}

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
    _graph_key: &str,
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
        // Only override graph default metallic if caller explicitly provided a metallic value
        // (PbrFallback::default() has metallic=0.0, which shouldn't demetalize a steel key).
        let m_val = if fb.metallic > 0.01 {
            fb.metallic
        } else {
            0.92
        };
        out.insert(
            "base_metallic".into(),
            ParamValue::Float(clamp_to_param("base_metallic", m_val)),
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

/// Smooth horizontal band in `[v_lo, v_hi]` with a 0.008 UV feather.
fn v_band(v_node: &str, v_lo: f32, v_hi: f32) -> Math {
    let feather = 0.008;
    let rise = ramp(v_node, (v_lo - feather).max(0.0), v_lo + feather);
    let fall = Invert::new(ramp(v_node, v_hi - feather, (v_hi + feather).min(1.0)));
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
    let strength = relief_m / tile_m;
    g.node("phys_h", m(MathOp::Mul, "height", strength))
        .node("ao_raw", OcclusionFromHeight::new("phys_h").radius(0.012))
        .node("ao_clamped", Clamp::new(remap("ao_raw", 0.55, 1.0)))
        .tile_metres([tile_m; 2])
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
fn cloth_linen(id: &str, printed: bool) -> MaterialGraph {
    use MathOp::{Add, Max, Mul};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Plain)
        .width(0.86)
        .seed(211);
    let mut g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.45, 0.40, 0.32]))
        .param(Param::color("trim", [0.82, 0.66, 0.36]))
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
                Mix::new(0.84, 1.08, "weave_h"),
                m(Mul, remap("slub", 0.92, 1.08), remap("mottle", 0.90, 1.08)),
            ),
        )
        .node("cloth_rgb", m(Mul, p("dye"), "weave_shade"));

    if printed {
        // Staggered calico floral motif over the plain weave.
        let dots = Voronoi::new().period(12).jitter(0.35).seed(219);
        g = g
            .node("motif_d", dots.output(VoronoiOutput::Distance))
            .node("motif_cell", dots.output(VoronoiOutput::Cell))
            .node("petal", Invert::new(ramp("motif_d", 0.12, 0.24)))
            .node("leaf_ring", Invert::new(ramp("motif_d", 0.22, 0.34)))
            .node(
                "ink_rgb",
                m(Mul, p("trim"), Mix::new(0.86, 1.04, "weave_h")),
            )
            .node(
                "with_leaf",
                Mix::new(
                    "cloth_rgb",
                    m(Mul, p("dye"), 0.42),
                    m(Mul, "leaf_ring", 0.72),
                ),
            )
            .node(
                "dyed_rgb",
                Mix::new("with_leaf", "ink_rgb", m(Mul, "petal", 0.92)),
            )
            .node("border_mask", Clamp::new(0.0));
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
        0.0012,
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
        .param(Param::float("base_roughness", 0.45).range(0.25, 0.80))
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
        0.0007,
    )
}

fn cloth_wool(id: &str) -> MaterialGraph {
    use MathOp::{Add, Mul};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Twill { step: 4 })
        .width(0.90)
        .seed(223);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.06, 0.05, 0.045]))
        .param(Param::float("wear", 0.22).range(0.0, 1.0))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("warp", cloth.output(WeaveOutput::Warp))
        .node("fuzz", Noise::perlin().period(128).octaves(2).seed(227))
        .node("felt", Noise::perlin().period(8).octaves(3).seed(229))
        .node(
            "albedo",
            m(
                Mul,
                p("dye"),
                m(
                    Mul,
                    Mix::new(0.88, 1.07, "weave_h"),
                    m(Mul, remap("felt", 0.92, 1.07), remap("fuzz", 0.95, 1.04)),
                ),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(Add, remap("fuzz", 0.85, 0.95), m(Mul, p("wear"), 0.03))),
        )
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, m(Mul, "weave_h", 0.56), m(Mul, "warp", 0.18)),
                m(Add, m(Mul, "fuzz", 0.14), m(Mul, "felt", 0.10)),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0),
        0.5,
        0.0014,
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
        0.0045,
    )
}

#[allow(clippy::too_many_lines)]
fn cloth_velvet(id: &str, heraldic: bool, doublet_placket: bool) -> MaterialGraph {
    use MathOp::{Abs, Add, Max, Min, Mul, Sub};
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
        // Ornate hem trim border + pinstripes.
        .node("hem_band", v_band("v", 0.87, 0.955))
        .node("pin_top", v_band("v", 0.850, 0.864))
        .node("pin_bot", v_band("v", 0.960, 0.974))
        .node("motif_u", from_line("u", 24.0))
        .node("motif_wave", Invert::new(ramp("motif_u", 0.10, 0.35)))
        .node(
            "hem_emb",
            Clamp::new(m(
                Max,
                m(Mul, "hem_band", "motif_wave"),
                m(Max, "pin_top", "pin_bot"),
            )),
        );

    if heraldic {
        g = g
            .node("d_edge", m(Min, "u", m(Sub, 1.0, "u")))
            .node(
                "edge_stripe",
                Invert::new(ramp(
                    Math::unary(Abs, m(Sub, "d_edge", 0.043)),
                    0.004,
                    0.012,
                )),
            )
            .node("emb_raw", m(Max, "hem_emb", "edge_stripe"));
    } else if doublet_placket {
        g = g
            .node("d_front", m(Min, "u", m(Sub, 1.0, "u")))
            .node("in_placket_v", v_band("v", 0.05, 0.88))
            .node(
                "braid_a",
                Invert::new(ramp(
                    Math::unary(Abs, m(Sub, "d_front", 0.016)),
                    0.002,
                    0.006,
                )),
            )
            .node(
                "braid_b",
                Invert::new(ramp(
                    Math::unary(Abs, m(Sub, "d_front", 0.044)),
                    0.002,
                    0.006,
                )),
            )
            .node(
                "clasp_row",
                Invert::new(ramp(from_line("v", 11.0), 0.05, 0.11)),
            )
            .node("in_frog_u", Invert::new(ramp("d_front", 0.038, 0.044)))
            .node(
                "placket",
                m(
                    Mul,
                    "in_placket_v",
                    m(
                        Max,
                        m(Max, "braid_a", "braid_b"),
                        m(Mul, "clasp_row", "in_frog_u"),
                    ),
                ),
            )
            .node("emb_raw", m(Max, "hem_emb", "placket"));
    } else {
        g = g.node("emb_raw", Clamp::new("hem_emb"));
    }

    let g = g
        .node("emb", m(Mul, "emb_raw", p("has_trim")))
        .node(
            "albedo",
            Mix::new(
                "base_rgb",
                m(Mul, p("trim"), Mix::new(0.86, 1.14, "weave_h")),
                "emb",
            ),
        )
        .node(
            "rough_cloth",
            Clamp::new(m(Add, remap("nap", 0.80, 0.92), m(Mul, "hem_grime", 0.12))),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new("rough_cloth", 0.42, "emb")),
        )
        .node("metallic", Clamp::new(m(Mul, "emb", 0.52)))
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, m(Mul, "nap", 0.28), m(Mul, "weave_h", 0.18)),
                m(Add, m(Mul, "mottle", 0.12), m(Mul, "emb", 0.36)),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic"),
        0.5,
        0.0018,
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
        0.0008,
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
        0.0005,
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
                remap(Math::unary(Sin, m(Mul, "u", 64.0)), 0.0, 1.0),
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
        0.0010,
    )
}

#[allow(clippy::too_many_lines)]
fn leather_cured(id: &str, is_belt: bool, is_boots: bool) -> MaterialGraph {
    use MathOp::{Abs, Add, Max, Mul, Sub};
    let grain = Voronoi::new().period(96).jitter(0.92).seed(301);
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
                    Invert::new(ramp(Math::unary(Abs, m(Sub, "v", 0.18)), 0.008, 0.016)),
                    Invert::new(ramp(Math::unary(Abs, m(Sub, "v", 0.82)), 0.008, 0.016)),
                ),
            )
            .node(
                "st_dash",
                Invert::new(ramp(from_line("u", 48.0), 0.18, 0.28)),
            )
            .node("stitch", m(Mul, "st_band", "st_dash"))
            .node("sole_dark", Clamp::new(1.0));
    } else if is_boots {
        g = g
            .node("edge_dark", Clamp::new(1.0))
            .node("stitch", Clamp::new(0.0))
            .node("sole_dark", Mix::new(1.0, 0.52, ramp("v", 0.84, 0.88)));
    } else {
        g = g
            .node("edge_dark", Clamp::new(1.0))
            .node("stitch", Clamp::new(0.0))
            .node("sole_dark", Clamp::new(1.0));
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
                        Mix::new(0.84, 1.02, "pebble"),
                        m(
                            Mul,
                            remap("burnish", 0.88, 1.12),
                            remap("patina", 0.86, 1.14),
                        ),
                    ),
                ),
                m(
                    Mul,
                    Mix::new(1.0, 0.82, "crack"),
                    m(Mul, "edge_dark", "sole_dark"),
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
                m(Add, m(Mul, p("dye"), 1.60), 0.042),
                m(Mul, "stitch", 0.55),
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
        0.0010,
    )
}

fn leather_brigandine(id: &str) -> MaterialGraph {
    use MathOp::{Add, Mul, Sub};
    let grain = Voronoi::new().period(96).jitter(0.9).seed(331);
    let studs = Voronoi::new().period(16).jitter(0.0).seed(337);
    let g = MaterialGraph::builder(id)
        .param(Param::color("dye", [0.09, 0.045, 0.024]))
        .param(Param::color("trim", [0.68, 0.56, 0.34]))
        .param(Param::float("wear", 0.28).range(0.0, 1.0))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("pebble", ramp(grain.output(VoronoiOutput::Edge), 0.0, 0.32))
        .node("burnish", Noise::perlin().period(4).octaves(2).seed(333))
        .node("stud_d", studs.output(VoronoiOutput::Distance))
        .node("stud_mask", Invert::new(ramp("stud_d", 0.10, 0.15)))
        .node("stud_dome", Invert::new(ramp("stud_d", 0.0, 0.14)))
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
                        Mix::new(1.0, 0.72, "lap_groove"),
                    ),
                ),
            ),
        )
        .node(
            "albedo",
            Mix::new(
                "hide_rgb",
                m(Mul, p("trim"), Mix::new(0.76, 1.04, "stud_dome")),
                "stud_mask",
            ),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new(Mix::new(0.66, 0.46, "burnish"), 0.34, "stud_mask")),
        )
        .node("metallic", Clamp::new(m(Mul, "stud_mask", 0.84)))
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(
                    Sub,
                    m(Add, 0.25, m(Mul, "pebble", 0.22)),
                    m(Mul, "lap_groove", 0.18),
                ),
                m(Mul, "stud_dome", 0.48),
            )),
        );
    finish_graph(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic"),
        0.4,
        0.0022,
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
        .param(Param::float("base_roughness", 0.28).range(0.14, 0.65))
        .param(Param::float("base_metallic", 0.92).range(0.65, 0.98))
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
        0.0020,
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
        0.0018,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let binding = MaterialBinding::new(key, ashlar_people::PbrFallback::default())
                .with_param("trim", MaterialParam::Color([0.65, 0.50, 0.20]));
            let (planes, _) = cat.synthesize_planes(&binding, 256);
            assert_eq!(planes.resolution, 256, "{key} planes resolution");
            assert_eq!(planes.base_color.len(), 256 * 256);
            let set = cat.synthesize(&binding, 256);
            assert_eq!(set.albedo.data.len(), 256 * 256 * 4);
            assert_eq!(set.normal.data.len(), 256 * 256 * 4);
            assert_eq!(set.orm.data.len(), 256 * 256 * 4);
        }
    }
}
