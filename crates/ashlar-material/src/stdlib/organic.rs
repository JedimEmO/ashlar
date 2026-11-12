//! Natural geological and botanical substrates: stratified cliff bedrock,
//! columnar basalt, cross-bedded red sandstone, alpine snowpack, deeply
//! furrowed oak/pine bark, and papery white silver-birch bark.
use super::surfaces::{finish, m, p, remap};
use crate::{
    BlendMode, MaterialGraph, MathOp, Param, PbrOutput,
    nodes::{
        Blend, Clamp, Colorize, Combine, Decompose, Invert, Levels, Math, Mix, Noise, Uv, Voronoi,
        VoronoiOutput, Warp,
    },
};

/// Stratified granitic/metamorphic cliff bedrock over a 2.4 m repeat, with
/// flat cleaved bedding slabs, sharp conjugate diagonal shear fractures, subtle
/// quartz veinlets, and crystalline mineral grain.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "single geological bedrock material graph in dependency order"
)]
pub fn bedrock() -> MaterialGraph {
    use MathOp::{Abs, Add, Fract, Max, Mul, Sub};
    let g = MaterialGraph::builder("library:bedrock")
        // Authentic dark weathered mountain granite/slate linear RGB reflectance (~10%).
        .param(Param::color("stone", [0.105, 0.100, 0.094]))
        .param(Param::float("fissures", 0.72).range(0.0, 1.0))
        .param(Param::float("veins", 0.28).range(0.0, 1.0))
        .param(Param::float("strata", 0.60).range(0.0, 1.0))
        .node("raw_u", Decompose::new(Uv::new(), crate::Channel::R))
        .node("raw_v", Decompose::new(Uv::new(), crate::Channel::G))
        .node("warp_x", Noise::perlin().period(4).octaves(3).seed(1401))
        .node("warp_y", Noise::perlin().period(4).octaves(3).seed(1407))
        .node("warp_vec", Combine::new("warp_x", "warp_y", 0.5))
        // Anisotropic elongated rock slabs (4 horizontal x 16 vertical bedding courses),
        // keeping slab interiors FLAT (narrow 0..0.045 edge bevel — zero bubbly cobblestones!).
        .node(
            "slab_edge_raw",
            Voronoi::new()
                .periods(4, 16)
                .jitter(0.78)
                .seed(1411)
                .output(VoronoiOutput::Edge),
        )
        .node(
            "slab_id_raw",
            Voronoi::new()
                .periods(4, 16)
                .jitter(0.78)
                .seed(1411)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "slab_edge",
            Warp::new("slab_edge_raw", "warp_vec").amount(0.045),
        )
        .node(
            "slab_id",
            Warp::new("slab_id_raw", "warp_vec").amount(0.045),
        )
        // Secondary larger angular cleavage blocks (4 x 4, flat interior, crisp edge step).
        .node(
            "block_edge_raw",
            Voronoi::new()
                .period(4)
                .jitter(0.90)
                .seed(1423)
                .output(VoronoiOutput::Edge),
        )
        .node(
            "block_id_raw",
            Voronoi::new()
                .period(4)
                .jitter(0.90)
                .seed(1423)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "block_edge",
            Warp::new("block_edge_raw", "warp_vec").amount(0.06),
        )
        .node(
            "block_id",
            Warp::new("block_id_raw", "warp_vec").amount(0.06),
        )
        // Sharp diagonal shear cracks via Perlin zero-crossing ridges.
        .node("shear_a", Noise::perlin().period(4).octaves(4).seed(1459))
        .node("shear_dist", Math::unary(Abs, m(Sub, "shear_a", 0.5)))
        .node(
            "shear_crack",
            Levels::new("shear_dist")
                .in_range(0.0, 0.016)
                .out_range(0.90, 0.0),
        )
        // Narrow crisp edge bevels so 92%+ of each slab stays genuinely planar.
        .node(
            "slab_bevel",
            Levels::new("slab_edge")
                .in_range(0.0, 0.055)
                .out_range(0.0, 0.14),
        )
        .node(
            "block_bevel",
            Levels::new("block_edge")
                .in_range(0.0, 0.045)
                .out_range(0.0, 0.18),
        )
        .node(
            "crack_slab",
            Levels::new("slab_edge")
                .in_range(0.0, 0.022)
                .out_range(0.85, 0.0),
        )
        .node(
            "crack_block",
            Levels::new("block_edge")
                .in_range(0.0, 0.020)
                .out_range(1.0, 0.0),
        )
        .node(
            "fissure_mask",
            m(
                Mul,
                m(Max, m(Max, "crack_block", "crack_slab"), "shear_crack"),
                p("fissures"),
            ),
        )
        // Stepped sedimentary / gneissic foliation terraces along V (period 8).
        .node(
            "v_strata",
            Math::unary(Fract, m(Add, m(Mul, "raw_v", 8.0), m(Mul, "warp_y", 0.55))),
        )
        .node(
            "strata_ledge",
            m(
                Mul,
                Levels::new("v_strata")
                    .in_range(0.0, 0.18)
                    .out_range(0.0, 1.0),
                p("strata"),
            ),
        )
        // Multi-scale mineral & crystalline granite grain.
        .node(
            "macro_mottle",
            Noise::perlin().period(4).octaves(3).seed(1429),
        )
        .node(
            "rough_rock",
            Noise::perlin().period(16).octaves(3).seed(1433),
        )
        .node("crystal", Noise::value().period(64).octaves(2).seed(1439))
        .node("micro_grit", Noise::value().period(256).seed(1447))
        // Hairline quartz veinlets.
        .node(
            "vein_field",
            Noise::perlin().period(4).octaves(4).seed(1451),
        )
        .node("vein_dist", Math::unary(Abs, m(Sub, "vein_field", 0.5)))
        .node(
            "vein_mask",
            m(
                Mul,
                Levels::new("vein_dist")
                    .in_range(0.0, 0.012)
                    .out_range(1.0, 0.0),
                m(
                    Mul,
                    Levels::new("macro_mottle").in_range(0.42, 0.78),
                    p("veins"),
                ),
            ),
        )
        .node(
            "plate_step",
            m(Add, m(Mul, "block_id", 0.18), m(Mul, "slab_id", 0.10)),
        )
        .node(
            "raw_height",
            m(
                Add,
                0.22,
                m(
                    Add,
                    m(Add, "block_bevel", "slab_bevel"),
                    m(
                        Add,
                        "plate_step",
                        m(
                            Add,
                            m(Mul, "strata_ledge", 0.12),
                            m(Add, m(Mul, "rough_rock", 0.10), m(Mul, "micro_grit", 0.04)),
                        ),
                    ),
                ),
            ),
        )
        .node(
            "carved_height",
            m(
                Add,
                m(Sub, "raw_height", m(Mul, "fissure_mask", 0.24)),
                m(Mul, "vein_mask", 0.02),
            ),
        )
        .node("height", Clamp::new("carved_height").range(0.05, 0.96))
        // Rich mineral variation: cool grey slate, warm iron-oxide bedding, dark crevices.
        .node(
            "tone_driver",
            Clamp::new(m(
                Add,
                m(Mul, "macro_mottle", 0.38),
                m(
                    Add,
                    m(Mul, "block_id", 0.24),
                    m(Add, m(Mul, "slab_id", 0.18), m(Mul, "crystal", 0.20)),
                ),
            ))
            .range(0.0, 1.0),
        )
        .node(
            "rock_albedo",
            Blend::new(
                BlendMode::Multiply,
                Colorize::new("tone_driver").gradient([
                    (0.0, [0.54, 0.55, 0.58]),
                    (0.45, [0.92, 0.90, 0.86]),
                    (0.78, [1.22, 1.12, 0.98]),
                    (1.0, [1.42, 1.32, 1.18]),
                ]),
                p("stone"),
            ),
        )
        .node(
            "with_veins",
            Mix::new("rock_albedo", [0.24, 0.23, 0.21], "vein_mask"),
        )
        .node(
            "base_color",
            Mix::new(
                "with_veins",
                [0.022, 0.021, 0.020],
                m(Mul, "fissure_mask", 0.90),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Sub,
                m(
                    Add,
                    remap("rough_rock", 0.74, 0.92),
                    m(Mul, "fissure_mask", 0.06),
                ),
                m(Mul, "vein_mask", 0.18),
            ))
            .range(0.48, 0.96),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0),
        2.4,
        0.042,
    )
}

/// Deeply furrowed vertical oak and pine trunk bark over an 0.8 m repeat, with
/// interlocking longitudinal bark ridges, dark inner cambium fissures, fibrous
/// striation, and optional pale crustose lichen.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "single botanical bark material graph in dependency order"
)]
pub fn tree_bark() -> MaterialGraph {
    use MathOp::{Add, Mul, Sub};
    let g = MaterialGraph::builder("library:tree-bark")
        .param(Param::color("bark", [0.105, 0.074, 0.050]))
        .param(Param::float("furrows", 0.82).range(0.0, 1.0))
        .param(Param::float("lichen", 0.22).range(0.0, 1.0))
        .node(
            "flow_u",
            Noise::perlin().periods(8, 4).octaves(3).seed(1501),
        )
        .node(
            "flow_v",
            Noise::perlin().periods(8, 4).octaves(2).seed(1507),
        )
        .node("flow", Combine::new("flow_u", "flow_v", 0.5))
        .node(
            "ridge_edge_raw",
            Voronoi::new()
                .periods(16, 4)
                .jitter(0.85)
                .seed(1511)
                .output(VoronoiOutput::Edge),
        )
        .node(
            "ridge_id_raw",
            Voronoi::new()
                .periods(16, 4)
                .jitter(0.85)
                .seed(1511)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "ridge_edge",
            Warp::new("ridge_edge_raw", "flow").amount(0.07),
        )
        .node("ridge_id", Warp::new("ridge_id_raw", "flow").amount(0.07))
        .node(
            "scale_edge_raw",
            Voronoi::new()
                .periods(32, 8)
                .jitter(0.90)
                .seed(1523)
                .output(VoronoiOutput::Edge),
        )
        .node(
            "scale_edge",
            Warp::new("scale_edge_raw", "flow").amount(0.04),
        )
        .node(
            "fibers",
            Noise::value().periods(128, 16).octaves(2).seed(1531),
        )
        .node(
            "lichen_noise",
            Noise::perlin().period(8).octaves(4).seed(1543),
        )
        .node(
            "plate_crown",
            Levels::new("ridge_edge")
                .in_range(0.0, 0.34)
                .gamma(0.58)
                .out_range(0.0, 0.62),
        )
        .node(
            "fissure",
            m(
                Mul,
                Invert::new(Levels::new("ridge_edge").in_range(0.02, 0.20)),
                p("furrows"),
            ),
        )
        .node(
            "scale_relief",
            Levels::new("scale_edge")
                .in_range(0.0, 0.22)
                .out_range(0.0, 0.14),
        )
        .node(
            "lichen_mask",
            m(
                Mul,
                Levels::new("lichen_noise").in_range(0.62, 0.80),
                m(
                    Mul,
                    Levels::new("plate_crown").in_range(0.25, 0.55),
                    p("lichen"),
                ),
            ),
        )
        .node(
            "raw_height",
            m(
                Add,
                0.16,
                m(
                    Sub,
                    m(
                        Add,
                        "plate_crown",
                        m(
                            Add,
                            "scale_relief",
                            m(Add, m(Mul, "ridge_id", 0.08), m(Mul, "fibers", 0.06)),
                        ),
                    ),
                    m(Mul, "fissure", 0.12),
                ),
            ),
        )
        .node("height", Clamp::new("raw_height").range(0.04, 0.96))
        .node(
            "bark_tone",
            Clamp::new(m(
                Add,
                m(Mul, "plate_crown", 0.65),
                m(Add, m(Mul, "ridge_id", 0.20), m(Mul, "fibers", 0.18)),
            ))
            .range(0.0, 1.0),
        )
        .node(
            "outer_bark",
            Blend::new(
                BlendMode::Multiply,
                Colorize::new("bark_tone").gradient([
                    (0.0, [0.42, 0.30, 0.22]),
                    (0.45, [0.88, 0.82, 0.76]),
                    (0.85, [1.18, 1.14, 1.08]),
                    (1.0, [1.34, 1.30, 1.25]),
                ]),
                p("bark"),
            ),
        )
        .node(
            "fissured_color",
            Mix::new("outer_bark", [0.025, 0.015, 0.010], m(Mul, "fissure", 0.88)),
        )
        .node(
            "base_color",
            Mix::new("fissured_color", [0.18, 0.21, 0.15], "lichen_mask"),
        )
        .node(
            "roughness",
            Clamp::new(m(Add, remap("fibers", 0.78, 0.94), m(Mul, "fissure", 0.05)))
                .range(0.72, 0.98),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0),
        0.8,
        0.036,
    )
}

/// Papery chalk-white silver birch bark (`Betula pendula`) over an `0.8 m` repeat,
/// with crisp dark horizontal lenticel dashes, curling amber/cinnamon inner-bark
/// strips where outer sheets peel, and rough diamond-fissured dark scars.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "single papery silver-birch bark material graph in dependency order"
)]
pub fn birch_bark() -> MaterialGraph {
    use MathOp::{Abs, Add, Max, Mul, Sub};
    let g = MaterialGraph::builder("library:birch-bark")
        .param(Param::color("bark", [0.35, 0.335, 0.305]))
        .param(Param::float("lenticels", 0.78).range(0.0, 1.0))
        .param(Param::float("scars", 0.42).range(0.0, 1.0))
        .node("warp_u", Noise::perlin().period(8).octaves(2).seed(1801))
        .node("warp_v", Noise::perlin().period(8).octaves(2).seed(1807))
        .node("warp_vec", Combine::new("warp_u", "warp_v", 0.5))
        // Horizontal papery bands and fine circumferential striation (`4 x 64`).
        .node(
            "paper_stripes",
            Noise::perlin().periods(4, 64).octaves(2).seed(1811),
        )
        .node(
            "peel_field",
            Noise::perlin().periods(4, 16).octaves(3).seed(1819),
        )
        // Horizontal lenticel eye/dash cells (`4` wide around trunk x `32` vertically).
        .node(
            "lent_cell",
            Voronoi::new()
                .periods(4, 32)
                .jitter(0.82)
                .seed(1823)
                .output(VoronoiOutput::Distance),
        )
        .node(
            "lent_id",
            Voronoi::new()
                .periods(4, 32)
                .jitter(0.82)
                .seed(1823)
                .output(VoronoiOutput::Cell),
        )
        // Dark diamond branch-knot scars (`4 x 8`).
        .node(
            "scar_edge_raw",
            Voronoi::new()
                .periods(4, 8)
                .jitter(0.92)
                .seed(1831)
                .output(VoronoiOutput::Edge),
        )
        .node(
            "scar_id_raw",
            Voronoi::new()
                .periods(4, 8)
                .jitter(0.92)
                .seed(1831)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "scar_edge",
            Warp::new("scar_edge_raw", "warp_vec").amount(0.06),
        )
        .node("scar_id", Warp::new("scar_id_raw", "warp_vec").amount(0.06))
        // Crisp horizontal lenticel dashes gated by cell hash so ~45% of cells form dashes.
        .node(
            "lent_gate",
            Levels::new("lent_id")
                .in_range(0.52, 0.62)
                .out_range(0.0, 1.0),
        )
        .node(
            "lent_dash",
            m(
                Mul,
                m(
                    Mul,
                    Levels::new("lent_cell")
                        .in_range(0.0, 0.24)
                        .out_range(1.0, 0.0),
                    "lent_gate",
                ),
                p("lenticels"),
            ),
        )
        // Fine horizontal hair-lines everywhere on birch bark.
        .node(
            "hair_line",
            m(
                Mul,
                Levels::new(Math::unary(Abs, m(Sub, "paper_stripes", 0.5)))
                    .in_range(0.0, 0.032)
                    .out_range(0.70, 0.0),
                p("lenticels"),
            ),
        )
        // Occasional rough dark diamond fissures (`scar_id > 0.78`).
        .node(
            "scar_mask",
            m(
                Mul,
                m(
                    Mul,
                    Levels::new("scar_id").in_range(0.76, 0.86),
                    Levels::new("scar_edge")
                        .in_range(0.05, 0.30)
                        .out_range(1.0, 0.0),
                ),
                p("scars"),
            ),
        )
        // Warm cinnamon/amber inner-bark bands where thin white outer skin curls away.
        .node(
            "peel_mask",
            Levels::new("peel_field")
                .in_range(0.68, 0.80)
                .out_range(0.0, 0.75),
        )
        .node(
            "raw_height",
            m(
                Sub,
                m(
                    Add,
                    0.62,
                    m(
                        Add,
                        m(Mul, "paper_stripes", 0.10),
                        m(Mul, "peel_mask", 0.08),
                    ),
                ),
                m(
                    Add,
                    m(Mul, "scar_mask", 0.34),
                    m(Mul, m(Max, "lent_dash", "hair_line"), 0.14),
                ),
            ),
        )
        .node("height", Clamp::new("raw_height").range(0.06, 0.94))
        .node(
            "paper_color",
            Blend::new(
                BlendMode::Multiply,
                Colorize::new(
                    Clamp::new(m(
                        Add,
                        m(Mul, "paper_stripes", 0.55),
                        m(Mul, "warp_u", 0.45),
                    ))
                    .range(0.0, 1.0),
                )
                .gradient([
                    (0.0, [0.80, 0.77, 0.72]),
                    (0.50, [0.98, 0.97, 0.95]),
                    (1.0, [1.14, 1.12, 1.08]),
                ]),
                p("bark"),
            ),
        )
        .node(
            "with_peel",
            Mix::new("paper_color", [0.22, 0.125, 0.065], "peel_mask"),
        )
        .node(
            "with_lenticels",
            Mix::new(
                "with_peel",
                [0.032, 0.026, 0.022],
                Clamp::new(m(Max, "lent_dash", "hair_line")).range(0.0, 0.92),
            ),
        )
        .node(
            "base_color",
            Mix::new("with_lenticels", [0.024, 0.020, 0.018], "scar_mask"),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                remap("paper_stripes", 0.58, 0.78),
                m(Mul, "scar_mask", 0.20),
            ))
            .range(0.52, 0.96),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0),
        0.8,
        0.024,
    )
}

/// Cross-bedded desert red sandstone (`"library:red-sandstone"`) over a `2.8 m`
/// repeat, with sweeping wind-carved Navajo iron-oxide laminae, differential
/// erosion ledges, pale buff/ochre cross-beds, and dark manganese desert varnish.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "single cross-bedded desert sandstone material graph in dependency order"
)]
pub fn red_sandstone() -> MaterialGraph {
    use MathOp::{Abs, Add, Fract, Mul, Sub};
    let g = MaterialGraph::builder("library:red-sandstone")
        .param(Param::color("stone", [0.205, 0.078, 0.040]))
        .param(Param::float("strata", 0.84).range(0.0, 1.0))
        .param(Param::float("varnish", 0.30).range(0.0, 1.0))
        .node("raw_u", Decompose::new(Uv::new(), crate::Channel::R))
        .node("raw_v", Decompose::new(Uv::new(), crate::Channel::G))
        .node(
            "dune_sweep",
            Noise::perlin().periods(4, 8).octaves(3).seed(1847),
        )
        .node(
            "fine_warp",
            Noise::perlin().periods(8, 16).octaves(2).seed(1853),
        )
        .node("sand_grain", Noise::value().period(256).seed(1861))
        .node(
            "varnish_streak",
            Noise::perlin().periods(32, 4).octaves(3).seed(1867),
        )
        // Sweeping cross-bedded sedimentary laminae (`period 8` major ledges + `period 32` fine laminae).
        .node(
            "major_bed",
            Math::unary(
                Fract,
                m(
                    Add,
                    m(Mul, "raw_v", 8.0),
                    m(
                        Add,
                        m(Mul, m(Sub, "dune_sweep", 0.5), 1.35),
                        m(Mul, m(Sub, "fine_warp", 0.5), 0.28),
                    ),
                ),
            ),
        )
        .node(
            "fine_lamina",
            Math::unary(
                Fract,
                m(
                    Add,
                    m(Mul, "raw_v", 32.0),
                    m(Mul, m(Sub, "dune_sweep", 0.5), 3.2),
                ),
            ),
        )
        // Vertical joint cracks dividing sandstone cliffs into monumental blocks.
        .node(
            "joint_edge",
            Voronoi::new()
                .periods(4, 8)
                .jitter(0.75)
                .seed(1871)
                .output(VoronoiOutput::Edge),
        )
        .node(
            "joint_crack",
            Levels::new("joint_edge")
                .in_range(0.0, 0.018)
                .out_range(0.88, 0.0),
        )
        // Differential wind erosion: hard ironstone ribs stand proud while softer siltstone recesses.
        .node(
            "major_step",
            Levels::new("major_bed")
                .in_range(0.0, 0.22)
                .gamma(0.55)
                .out_range(0.0, 0.42),
        )
        .node(
            "lamina_rib",
            Levels::new(Math::unary(Abs, m(Sub, "fine_lamina", 0.5)))
                .in_range(0.0, 0.42)
                .out_range(0.16, 0.0),
        )
        .node(
            "raw_height",
            m(
                Sub,
                m(
                    Add,
                    0.24,
                    m(
                        Add,
                        m(Mul, m(Add, "major_step", "lamina_rib"), p("strata")),
                        m(Add, m(Mul, "dune_sweep", 0.10), m(Mul, "sand_grain", 0.04)),
                    ),
                ),
                m(Mul, "joint_crack", 0.22),
            ),
        )
        .node("height", Clamp::new("raw_height").range(0.05, 0.95))
        // Rich polychrome canyon banding: deep terracotta, burnt sienna, warm ochre, pale cream sandstone!
        .node(
            "band_driver",
            Clamp::new(m(
                Add,
                m(Mul, "major_bed", 0.52),
                m(Add, m(Mul, "fine_lamina", 0.24), m(Mul, "dune_sweep", 0.24)),
            ))
            .range(0.0, 1.0),
        )
        .node(
            "strata_color",
            Blend::new(
                BlendMode::Multiply,
                Colorize::new("band_driver").gradient([
                    (0.0, [0.58, 0.44, 0.38]),
                    (0.32, [0.96, 0.88, 0.80]),
                    (0.68, [1.26, 1.38, 1.18]),
                    (0.88, [1.48, 1.78, 1.56]),
                    (1.0, [0.85, 0.72, 0.62]),
                ]),
                p("stone"),
            ),
        )
        // Dark manganese-iron desert varnish streaks running vertically across cliff faces.
        .node(
            "varnish_mask",
            m(
                Mul,
                Levels::new("varnish_streak").in_range(0.56, 0.82),
                p("varnish"),
            ),
        )
        .node(
            "varnished",
            Mix::new("strata_color", [0.048, 0.032, 0.028], "varnish_mask"),
        )
        .node(
            "base_color",
            Mix::new("varnished", [0.035, 0.018, 0.012], "joint_crack"),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Sub,
                remap("sand_grain", 0.76, 0.94),
                m(Mul, "varnish_mask", 0.26),
            ))
            .range(0.46, 0.96),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0),
        2.8,
        0.044,
    )
}

/// Dark charcoal/blue-black volcanic columnar basalt (`"library:basalt"`) over a
/// `1.6 m` repeat, with crisp polygonal cooling-joint fractures, horizontal
/// pinch-and-swell chisel striae, pale weathered arrises, and fine vesicles.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "single volcanic columnar basalt material graph in dependency order"
)]
pub fn basalt() -> MaterialGraph {
    use MathOp::{Abs, Add, Fract, Mul, Sub};
    let g = MaterialGraph::builder("library:basalt")
        .param(Param::color("stone", [0.042, 0.045, 0.050]))
        .param(Param::float("joints", 0.80).range(0.0, 1.0))
        .param(Param::float("vesicles", 0.45).range(0.0, 1.0))
        .node("raw_v", Decompose::new(Uv::new(), crate::Channel::G))
        .node("warp_u", Noise::perlin().period(4).octaves(2).seed(1877))
        .node("warp_v", Noise::perlin().period(4).octaves(2).seed(1879))
        .node("warp_vec", Combine::new("warp_u", "warp_v", 0.5))
        // Polygonal cooling joints (`4 x 4` large prism facets + `8 x 8` cross-fractures).
        .node(
            "hex_edge_raw",
            Voronoi::new()
                .period(4)
                .jitter(0.55)
                .seed(1889)
                .output(VoronoiOutput::Edge),
        )
        .node(
            "hex_id_raw",
            Voronoi::new()
                .period(4)
                .jitter(0.55)
                .seed(1889)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "hex_edge",
            Warp::new("hex_edge_raw", "warp_vec").amount(0.025),
        )
        .node("hex_id", Warp::new("hex_id_raw", "warp_vec").amount(0.025))
        // Horizontal cooling-band striae (pinch-and-swell chisel marks every ~20 cm).
        .node(
            "striae_phase",
            Math::unary(
                Fract,
                m(
                    Add,
                    m(Mul, "raw_v", 8.0),
                    m(Mul, m(Sub, "warp_v", 0.5), 0.18),
                ),
            ),
        )
        .node(
            "chisel_band",
            Levels::new(Math::unary(Abs, m(Sub, "striae_phase", 0.5)))
                .in_range(0.0, 0.5)
                .out_range(0.0, 0.12),
        )
        // Micro-vesicular gas pores & aphanitic mineral shimmer.
        .node(
            "vesicle_dist",
            Voronoi::new()
                .period(64)
                .jitter(0.95)
                .seed(1901)
                .output(VoronoiOutput::Distance),
        )
        .node(
            "fine_grain",
            Noise::value().period(128).octaves(2).seed(1907),
        )
        .node(
            "vesicle_pit",
            m(
                Mul,
                Levels::new("vesicle_dist")
                    .in_range(0.0, 0.18)
                    .out_range(1.0, 0.0),
                p("vesicles"),
            ),
        )
        .node(
            "joint_crack",
            m(
                Mul,
                Levels::new("hex_edge")
                    .in_range(0.0, 0.024)
                    .out_range(1.0, 0.0),
                p("joints"),
            ),
        )
        // Subtle pale mineral frosting along crisp polygonal joint arrises (`0.022..0.065`).
        .node(
            "arris_rim",
            m(
                Mul,
                Levels::new("hex_edge").in_range(0.018, 0.042),
                Levels::new("hex_edge")
                    .in_range(0.042, 0.085)
                    .out_range(1.0, 0.0),
            ),
        )
        .node(
            "facet_bevel",
            Levels::new("hex_edge")
                .in_range(0.0, 0.045)
                .out_range(0.0, 0.24),
        )
        .node(
            "raw_height",
            m(
                Sub,
                m(
                    Add,
                    0.34,
                    m(
                        Add,
                        "facet_bevel",
                        m(
                            Add,
                            m(Mul, "hex_id", 0.16),
                            m(Add, "chisel_band", m(Mul, "fine_grain", 0.05)),
                        ),
                    ),
                ),
                m(
                    Add,
                    m(Mul, "joint_crack", 0.26),
                    m(Mul, "vesicle_pit", 0.08),
                ),
            ),
        )
        .node("height", Clamp::new("raw_height").range(0.05, 0.95))
        .node(
            "basalt_body",
            Blend::new(
                BlendMode::Multiply,
                Colorize::new(
                    Clamp::new(m(
                        Add,
                        m(Mul, "hex_id", 0.50),
                        m(Add, m(Mul, "fine_grain", 0.30), m(Mul, "chisel_band", 1.5)),
                    ))
                    .range(0.0, 1.0),
                )
                .gradient([
                    (0.0, [0.72, 0.74, 0.78]),
                    (0.55, [1.00, 1.00, 1.02]),
                    (1.0, [1.28, 1.26, 1.22]),
                ]),
                p("stone"),
            ),
        )
        .node(
            "with_arris",
            Mix::new(
                "basalt_body",
                [0.095, 0.098, 0.102],
                m(Mul, "arris_rim", 0.55),
            ),
        )
        .node(
            "base_color",
            Mix::new("with_arris", [0.012, 0.013, 0.015], "joint_crack"),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                remap("fine_grain", 0.62, 0.84),
                m(Mul, "vesicle_pit", 0.12),
            ))
            .range(0.54, 0.95),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0),
        1.6,
        0.038,
    )
}

/// Wind-drifted alpine snowpack (`"library:snow"`) over a `2.4 m` repeat, with
/// sculpted sastrugi wind ripples, cool sky-tinted powder troughs, and micro-ice
/// crystal roughness variation.
#[must_use]
pub fn snow() -> MaterialGraph {
    use MathOp::{Abs, Add, Mul, Sub};
    let g = MaterialGraph::builder("library:snow")
        .param(Param::color("snow", [0.46, 0.49, 0.54]))
        .param(Param::float("drifts", 0.68).range(0.0, 1.0))
        .node(
            "wind_flow",
            Noise::perlin().periods(4, 8).octaves(3).seed(1913),
        )
        .node(
            "sastrugi_raw",
            Noise::perlin().periods(4, 16).octaves(3).seed(1931),
        )
        .node("powder", Noise::perlin().period(32).octaves(2).seed(1949))
        .node("sparkle", Noise::value().period(256).seed(1951))
        .node(
            "sastrugi_crest",
            Levels::new(Math::unary(Abs, m(Sub, "sastrugi_raw", 0.48)))
                .in_range(0.0, 0.36)
                .gamma(0.72)
                .out_range(0.32, 0.0),
        )
        .node(
            "raw_height",
            m(
                Add,
                0.28,
                m(
                    Add,
                    m(
                        Mul,
                        m(Add, m(Mul, "wind_flow", 0.34), "sastrugi_crest"),
                        p("drifts"),
                    ),
                    m(Add, m(Mul, "powder", 0.08), m(Mul, "sparkle", 0.03)),
                ),
            ),
        )
        .node("height", Clamp::new("raw_height").range(0.08, 0.94))
        // Cool ice-blue subsurface tint in hollows, warm sunlit white on windward crests.
        .node(
            "base_color",
            Blend::new(
                BlendMode::Multiply,
                Colorize::new(Levels::new("height").in_range(0.22, 0.78)).gradient([
                    (0.0, [0.82, 0.88, 0.98]),
                    (0.55, [0.98, 0.99, 1.00]),
                    (1.0, [1.08, 1.06, 1.02]),
                ]),
                p("snow"),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Sub,
                remap("powder", 0.52, 0.74),
                m(Mul, Levels::new("sparkle").in_range(0.82, 0.99), 0.24),
            ))
            .range(0.32, 0.78),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0),
        2.4,
        0.022,
    )
}
