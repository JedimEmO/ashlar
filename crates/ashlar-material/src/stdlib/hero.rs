//! Hero asset surfaces: varnished oak joinery, hand-forged iron, brushed steel,
//! overlapping roof/armour scales, woven tapestry banner cloth, craquelure
//! glazed ceramic and leaded cathedral stained glass.

use crate::{
    BlendMode, BrickOutput, CellEdgeProfile, Channel, HammeredOutput, MaterialGraph, MathOp, Param,
    PbrOutput, ShapeKind, SplatterOutput, StreakDirection, WeaveOutput, WeavePattern, WoodOutput,
    nodes::{
        AnisotropicStreak, Blend, Bricks, CellEdge, CellTilt, CellUv, Clamp, Colorize, Decompose,
        HammeredMetal, Invert, Mix, Noise, Shape, Splatter, Uv, Voronoi, VoronoiOutput, Warp,
        Weave, WoodGrain,
    },
    stdlib::surfaces::{finish, m, p, remap},
};

/// Quarter-sawn and cathedral-grained oak joinery under a glossy clearcoat
/// varnish (`library:varnished-oak`).
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "complete multi-stage varnished oak PBR material recipe"
)]
pub fn varnished_oak() -> MaterialGraph {
    use MathOp::{Add, Mul, Sub};
    let planks = Bricks::new()
        .rows(4)
        .columns(2)
        .offset(0.5)
        .mortar(0.012)
        .bevel(0.035)
        .seed(23);
    let wood = WoodGrain::new()
        .periods(2, 2)
        .rings(8)
        .ring_sharpness(0.52)
        .distortion(0.38)
        .fibre_strength(0.35)
        .knot_count(2)
        .knot_radius(0.16)
        .seed(41);

    let g = MaterialGraph::builder("library:varnished-oak")
        .param(Param::color("color", [0.44, 0.24, 0.10]))
        .param(Param::float("gloss", 0.82).range(0.0, 1.0))
        .node("plank_id", planks.output(BrickOutput::Id))
        .node("plank_bevel", planks.output(BrickOutput::Bevel))
        .node("plank_mask", planks.output(BrickOutput::Mask))
        .node("masked_id", m(Mul, "plank_id", "plank_mask"))
        .node(
            "plank_uv",
            CellUv::new("masked_id").variation(0.65).seed(71),
        )
        .node(
            "plank_tilt",
            CellTilt::new("masked_id").amount(0.14).seed(73),
        )
        .node(
            "grain",
            Warp::new(wood.output(WoodOutput::Grain), "plank_uv").amount(0.55),
        )
        .node(
            "pores",
            Warp::new(wood.output(WoodOutput::Pores), "plank_uv").amount(0.55),
        )
        .node(
            "knots",
            Warp::new(wood.output(WoodOutput::KnotMask), "plank_uv").amount(0.55),
        )
        .node(
            "tone",
            Colorize::new("grain").gradient([
                (0.0, [0.36, 0.20, 0.10]),
                (0.45, [0.72, 0.48, 0.26]),
                (0.82, [0.92, 0.68, 0.40]),
                (1.0, [1.0, 0.80, 0.52]),
            ]),
        )
        .node("plank_tint", remap("plank_id", 0.84, 1.12))
        .node("tinted_plank", m(Mul, "tone", "plank_tint"))
        .node(
            "colored",
            Blend::new(BlendMode::Multiply, "tinted_plank", p("color")),
        )
        .node(
            "joint_dark",
            Mix::new([0.05, 0.03, 0.018], "colored", "plank_bevel"),
        )
        .node(
            "base_rough",
            m(
                Add,
                m(Sub, 0.46, m(Mul, p("gloss"), 0.34)),
                m(Mul, "pores", 0.24),
            ),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new(
                0.68,
                m(Sub, "base_rough", m(Mul, "knots", 0.05)),
                "plank_mask",
            )),
        )
        .node(
            "wood_relief",
            m(
                Sub,
                m(Add, m(Mul, "grain", 0.16), m(Mul, "plank_tilt", 0.14)),
                m(Mul, "pores", 0.12),
            ),
        )
        .node(
            "height",
            Clamp::new(m(Mul, "plank_bevel", m(Add, 0.68, "wood_relief"))),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("joint_dark")
            .roughness("roughness")
            .metallic(0.0)
            .extra("knot_mask", "knots"),
        0.8,
        0.004,
    )
}

/// Hand-forged hammered iron with dark mill-scale bowls and bright polished
/// strike ridges (`library:forged-iron`).
#[must_use]
pub fn forged_iron() -> MaterialGraph {
    use MathOp::{Add, Mul};
    let blows = HammeredMetal::new()
        .period(16)
        .jitter(0.85)
        .bevel_smoothness(0.30)
        .depth_variation(0.45)
        .seed(53);

    let g = MaterialGraph::builder("library:forged-iron")
        .param(Param::color("tint", [0.62, 0.63, 0.66]))
        .param(Param::float("polish", 0.65).range(0.0, 1.0))
        .node("blow_h", blows.output(HammeredOutput::Height))
        .node("ridges", blows.output(HammeredOutput::RidgeMask))
        .node("blow_id", blows.output(HammeredOutput::CellId))
        .node("facet_tilt", CellTilt::new("blow_id").amount(0.24).seed(59))
        .node(
            "scale_noise",
            Noise::perlin().period(64).octaves(2).seed(61),
        )
        .node(
            "wear",
            Clamp::new(m(
                Mul,
                p("polish"),
                m(Add, m(Mul, "ridges", 0.82), m(Mul, "scale_noise", 0.25)),
            )),
        )
        .node(
            "mill_scale",
            Colorize::new("scale_noise")
                .gradient([(0.0, [0.09, 0.092, 0.10]), (1.0, [0.18, 0.185, 0.20])]),
        )
        .node("bright_iron", m(Mul, p("tint"), 1.15))
        .node("albedo", Mix::new("mill_scale", "bright_iron", "wear"))
        .node(
            "roughness",
            Clamp::new(Mix::new(
                remap("scale_noise", 0.44, 0.62),
                remap("scale_noise", 0.16, 0.26),
                "wear",
            )),
        )
        .node("metallic", Clamp::new(Mix::new(0.80, 0.99, "wear")))
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Mul, "blow_h", 0.72),
                m(Add, m(Mul, "facet_tilt", 0.18), m(Mul, "scale_noise", 0.10)),
            )),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic")
            .extra("ridge_mask", "ridges"),
        0.35,
        0.003,
    )
}

/// Honed directional brushed steel for blades, armour rims and machined fittings
/// (`library:brushed-steel`).
#[must_use]
pub fn brushed_steel() -> MaterialGraph {
    use MathOp::{Add, Mul};
    let fine = AnisotropicStreak::new()
        .periods(2, 2)
        .stretch(32)
        .octaves(3)
        .sharpness(0.45)
        .direction(StreakDirection::AlongV)
        .seed(83);
    let coarse = AnisotropicStreak::new()
        .periods(2, 4)
        .stretch(16)
        .octaves(2)
        .sharpness(0.25)
        .direction(StreakDirection::AlongV)
        .seed(89);

    let g = MaterialGraph::builder("library:brushed-steel")
        .param(Param::color("color", [0.76, 0.78, 0.81]))
        .param(Param::float("roughness", 0.26).range(0.06, 0.65))
        .node("fine", fine)
        .node("coarse", coarse)
        .node("streaks", Mix::new("coarse", "fine", 0.68))
        .node("band", remap("streaks", 0.88, 1.06))
        .node("albedo", m(Mul, p("color"), "band"))
        .node(
            "rough",
            Clamp::new(m(Add, p("roughness"), remap("streaks", -0.07, 0.09))),
        )
        .node("height", Clamp::new(remap("streaks", 0.25, 0.85)));

    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("rough")
            .metallic(1.0)
            .extra("streak_mask", "streaks"),
        0.25,
        0.0008,
    )
}

/// Overlapping fish-scale slate / armour scales laid with Z-priority [`Splatter`]
/// (`library:roof-scales`), 0.2 m wide in 0.2 m courses.
#[must_use]
pub fn roof_scales() -> MaterialGraph {
    use MathOp::{Add, Mul};
    let g = MaterialGraph::builder("library:roof-scales")
        .param(Param::color("color", [0.22, 0.25, 0.29]))
        .param(Param::float("roughness", 0.52).range(0.15, 0.90))
        .node("uv", Uv::new())
        .node("v", Decompose::new("uv", Channel::G))
        .node("disc", Shape::new(ShapeKind::Circle).size(0.46).edge(0.03))
        // Lower lip (larger v) stands proud over the upper tail of the course below.
        .node("ramp", remap("v", 0.35, 1.0))
        .node("scale_shape", m(Mul, "disc", "ramp"))
        .node(
            "splat_h",
            Splatter::new("scale_shape")
                .height("scale_shape")
                .counts(8, 8)
                .scales(1.26, 1.32)
                .row_offset(0.5)
                .position_variation(0.06)
                .rotation_variation(0.03)
                .height_variation(0.16)
                .output(SplatterOutput::Height)
                .seed(101),
        )
        .node(
            "splat_id",
            Splatter::new("scale_shape")
                .height("scale_shape")
                .counts(8, 8)
                .scales(1.26, 1.32)
                .row_offset(0.5)
                .position_variation(0.06)
                .rotation_variation(0.03)
                .height_variation(0.16)
                .output(SplatterOutput::CellId)
                .seed(101),
        )
        .node(
            "edge",
            CellEdge::new("splat_id")
                .width(0.022)
                .profile(CellEdgeProfile::Round),
        )
        .node("tilt", CellTilt::new("splat_id").amount(0.18).seed(107))
        .node("grain", Noise::perlin().period(32).octaves(2).seed(109))
        .node("id_tint", remap("splat_id", 0.82, 1.16))
        .node("grain_tint", remap("grain", 0.90, 1.08))
        .node(
            "lit_color",
            m(Mul, m(Mul, p("color"), "id_tint"), "grain_tint"),
        )
        .node(
            "albedo",
            Mix::new(m(Mul, p("color"), 0.32), "lit_color", "edge"),
        )
        .node(
            "rough",
            Clamp::new(m(
                Add,
                p("roughness"),
                m(
                    Add,
                    remap("grain", -0.06, 0.08),
                    m(Mul, Invert::new("edge"), 0.14),
                ),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Mul,
                "edge",
                m(
                    Add,
                    m(Mul, "splat_h", 0.74),
                    m(Add, m(Mul, "tilt", 0.16), m(Mul, "grain", 0.10)),
                ),
            )),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("rough")
            .metallic(0.0)
            .extra("scale_id", "splat_id"),
        // Eight scales across a 1.6 m repeat: 0.2 m wide slates in 0.2 m
        // courses, a cut slate's size, with 25 mm of lap and tilt.
        1.6,
        0.025,
    )
}

/// Heavy twill tapestry / velvet banner cloth with gold brocade threads
/// (`library:woven-banner`).
#[must_use]
pub fn woven_banner() -> MaterialGraph {
    use MathOp::{Add, Mul, Step};
    let cloth = Weave::new()
        .x(64)
        .y(64)
        .pattern(WeavePattern::Twill { step: 4 })
        .width(0.88)
        .seed(113);

    let g = MaterialGraph::builder("library:woven-banner")
        .param(Param::color("color", [0.46, 0.07, 0.09]))
        .param(Param::color("brocade_color", [0.78, 0.58, 0.18]))
        .param(Param::float("brocade", 0.28).range(0.0, 1.0))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("warp", cloth.output(WeaveOutput::Warp))
        .node("thread_id", cloth.output(WeaveOutput::Id))
        .node("yarn", Noise::perlin().period(64).octaves(2).seed(127))
        .node("motif", Noise::perlin().period(4).octaves(2).seed(131))
        .node(
            "gold_gate",
            m(Step, m(Mul, "motif", "warp"), Invert::new(p("brocade"))),
        )
        .node("dye_var", remap("thread_id", 0.84, 1.14))
        .node("warp_shade", Mix::new(0.88, 1.06, "warp"))
        .node("wool", m(Mul, m(Mul, p("color"), "dye_var"), "warp_shade"))
        .node(
            "gold",
            m(Mul, p("brocade_color"), remap("yarn", 0.88, 1.12)),
        )
        .node("albedo", Mix::new("wool", "gold", "gold_gate"))
        .node(
            "roughness",
            Clamp::new(Mix::new(
                remap("yarn", 0.78, 0.92),
                remap("yarn", 0.26, 0.38),
                "gold_gate",
            )),
        )
        .node("metallic", Clamp::new(Mix::new(0.0, 0.88, "gold_gate")))
        .node(
            "height",
            Clamp::new(m(Add, m(Mul, "weave_h", 0.82), m(Mul, "yarn", 0.18))),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic")
            .extra("brocade_mask", "gold_gate"),
        0.4,
        0.002,
    )
}

/// Kiln-fired glazed ceramic / amphora glaze with hairline craquelure crazing
/// (`library:glazed-ceramic`).
#[must_use]
pub fn glazed_ceramic() -> MaterialGraph {
    use MathOp::{Add, Mul};
    let craze = Voronoi::new().period(16).jitter(0.82).seed(139);

    let g = MaterialGraph::builder("library:glazed-ceramic")
        .param(Param::color("color", [0.10, 0.30, 0.38]))
        .param(Param::float("crazing", 0.65).range(0.0, 1.0))
        .node("cell_id", craze.output(VoronoiOutput::Cell))
        .node(
            "edge",
            CellEdge::new("cell_id")
                .width(0.018)
                .profile(CellEdgeProfile::Smooth),
        )
        .node("tilt", CellTilt::new("cell_id").amount(0.08).seed(149))
        .node("pool", Noise::perlin().period(4).octaves(2).seed(151))
        .node("speck", Noise::perlin().period(64).octaves(2).seed(157))
        .node("crack", m(Mul, Invert::new("edge"), p("crazing")))
        .node("glaze_depth", Mix::new("pool", "edge", 0.35))
        .node(
            "glaze_tone",
            m(Mul, p("color"), remap("glaze_depth", 0.68, 1.24)),
        )
        .node(
            "speckled",
            Blend::new(
                BlendMode::Multiply,
                "glaze_tone",
                remap("speck", 0.90, 1.04),
            ),
        )
        .node(
            "albedo",
            Mix::new([0.16, 0.13, 0.10], "speckled", Invert::new("crack")),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new(remap("speck", 0.06, 0.13), 0.58, "crack")),
        )
        .node(
            "height",
            Clamp::new(m(
                Mul,
                Invert::new(m(Mul, "crack", 0.35)),
                m(
                    Add,
                    0.72,
                    m(Add, m(Mul, "tilt", 0.16), m(Mul, "pool", 0.12)),
                ),
            )),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("craze_mask", "crack"),
        0.35,
        0.0015,
    )
}

/// Leaded cathedral stained glass with soldered pewter cames and wavy
/// mouth-blown jewel glass panes (`library:stained-glass`).
#[must_use]
pub fn stained_glass() -> MaterialGraph {
    use MathOp::{Add, Mul, Step};
    let panes = Voronoi::new().period(8).jitter(0.78).seed(163);

    let g = MaterialGraph::builder("library:stained-glass")
        .param(Param::float("glow", 0.55).range(0.0, 1.0))
        .node("pane_id", panes.output(VoronoiOutput::Cell))
        .node(
            "came_bevel",
            CellEdge::new("pane_id")
                .width(0.028)
                .profile(CellEdgeProfile::Smooth),
        )
        .node("is_glass", m(Step, "came_bevel", 0.32))
        .node("pane_tilt", CellTilt::new("pane_id").amount(0.20).seed(167))
        .node("ream", Noise::perlin().period(32).octaves(2).seed(173))
        .node(
            "jewel",
            Colorize::new("pane_id").gradient([
                (0.0, [0.54, 0.025, 0.035]),
                (0.28, [0.03, 0.11, 0.56]),
                (0.56, [0.60, 0.30, 0.02]),
                (0.80, [0.03, 0.36, 0.12]),
                (1.0, [0.40, 0.04, 0.38]),
            ]),
        )
        .node(
            "mottled_glass",
            m(
                Mul,
                "jewel",
                m(Add, remap("ream", 0.72, 1.12), m(Mul, "came_bevel", 0.08)),
            ),
        )
        .node("lead_color", remap("ream", 0.035, 0.075))
        .node(
            "albedo",
            Mix::new("lead_color", "mottled_glass", "is_glass"),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new(0.56, remap("ream", 0.05, 0.11), "is_glass")),
        )
        .node("metallic", Mix::new(0.78, 0.0, "is_glass"))
        // Lead cames stand proud as rounded solder beads around sunken glass panes.
        .node("lead_bead", Invert::new("came_bevel"))
        .node(
            "glass_h",
            m(
                Add,
                0.30,
                m(Add, m(Mul, "pane_tilt", 0.22), m(Mul, "ream", 0.08)),
            ),
        )
        .node(
            "height",
            Clamp::new(Mix::new(
                m(Add, 0.62, m(Mul, "lead_bead", 0.36)),
                "glass_h",
                "is_glass",
            )),
        )
        .node(
            "emissive",
            m(Mul, m(Mul, "mottled_glass", "is_glass"), p("glow")),
        );

    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic")
            .emissive("emissive")
            .extra("glass_mask", "is_glass"),
        0.8,
        0.005,
    )
}
