//! The sci-fi kit's small surfaces: moulded plastic, anodised metal and the
//! LED strip that says a case is locked.

use super::surfaces::{finish, m, p, remap};
use crate::{
    Channel, Input, MaterialGraph, MathOp, Param, PbrOutput, StreakDirection,
    nodes::{
        AnisotropicStreak, Clamp, Decompose, Invert, Levels, Math, Mix, Noise, Scratches, Uv,
        Voronoi, VoronoiOutput,
    },
};

/// `input` taken from `low..high` to `0..1`, clamped.
fn ramp(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).in_range(low, high)
}

/// Injection-moulded plastic: a case, a slate's body, a bumper
/// (`library:moulded-polymer`).
///
/// A mould's stipple, dimples two millimetres across over a quarter-metre
/// repeat, under a soft specular at `roughness`. `scuff` lays short pale
/// scratches in a few patches, smoother than the ground; `grime` darkens the
/// dimples and a few broad patches, rougher.
///
/// Extras: `scuffs` and `grime`.
#[must_use]
pub fn moulded_polymer() -> MaterialGraph {
    use MathOp::{Add, Mul, Sub};
    let g = MaterialGraph::builder("library:moulded-polymer")
        .param(Param::color("color", [0.30, 0.31, 0.29]))
        .param(Param::float("roughness", 0.55).range(0.1, 1.0))
        .param(Param::float("scuff", 0.5).range(0.0, 1.0))
        .param(Param::float("grime", 0.3).range(0.0, 1.0))
        .node(
            "dimples",
            Voronoi::new()
                .period(128)
                .jitter(1.0)
                .seed(501)
                .output(VoronoiOutput::Distance),
        )
        .node("stipple", ramp("dimples", 0.0, 0.6))
        .node("fine", Noise::perlin().period(256).octaves(1).seed(503))
        .node(
            "scratches",
            Scratches::new()
                .count(64)
                .length(0.06)
                .width(0.003)
                .angle(20.0)
                .angle_spread(70.0)
                .seed(505),
        )
        .node("scuff_gate", Noise::perlin().period(4).octaves(2).seed(507))
        .node(
            "scuffs",
            Clamp::new(m(
                Mul,
                m(Mul, "scratches", ramp("scuff_gate", 0.5, 0.72)),
                p("scuff"),
            )),
        )
        .node("soil", Noise::perlin().period(8).octaves(3).seed(509))
        .node(
            "grime",
            Clamp::new(m(
                Mul,
                p("grime"),
                m(
                    Add,
                    m(Mul, ramp("soil", 0.45, 0.8), 0.8),
                    m(Mul, Invert::new("stipple"), 0.25),
                ),
            )),
        )
        .node(
            "ground",
            m(
                Mul,
                m(Mul, p("color"), remap("fine", 0.96, 1.03)),
                Mix::new(1.0, 0.55, "grime"),
            ),
        )
        .node(
            "albedo",
            Mix::new("ground", m(Add, m(Mul, "ground", 1.35), 0.04), "scuffs"),
        )
        .node(
            "rough",
            Clamp::new(m(
                Add,
                m(Add, p("roughness"), remap("fine", -0.03, 0.03)),
                m(Sub, m(Mul, "grime", 0.15), m(Mul, "scuffs", 0.15)),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(
                    Add,
                    m(Add, 0.5, m(Mul, "stipple", 0.25)),
                    m(Mul, "fine", 0.05),
                ),
                m(Mul, "scuffs", 0.15),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("rough")
            .metallic(0.0)
            .extra("scuffs", "scuffs")
            .extra("grime", "grime"),
        0.25,
        0.0004,
    )
}

/// Dyed anodised aluminium, brushed along `U` (`library:anodised-metal`).
///
/// Two brushed streak fields along `U` over half a metre, the dye a little
/// uneven over a few centimetres, metal everywhere. The definition sets an
/// anisotropic highlight along `U`; its smart edge wear is what wears an arris
/// through the dye to bright metal, which a tiling map cannot place.
///
/// Extras: `streaks`.
#[must_use]
pub fn anodised_metal() -> MaterialGraph {
    use MathOp::{Add, Mul};
    let fine = AnisotropicStreak::new()
        .periods(2, 2)
        .stretch(32)
        .octaves(3)
        .sharpness(0.45)
        .direction(StreakDirection::AlongU)
        .seed(601);
    let coarse = AnisotropicStreak::new()
        .periods(4, 2)
        .stretch(16)
        .octaves(2)
        .sharpness(0.25)
        .direction(StreakDirection::AlongU)
        .seed(603);
    let g = MaterialGraph::builder("library:anodised-metal")
        .param(Param::color("color", [0.14, 0.24, 0.42]))
        .param(Param::float("roughness", 0.32).range(0.06, 0.8))
        .node("fine", fine)
        .node("coarse", coarse)
        .node("streaks", Mix::new("coarse", "fine", 0.68))
        .node("dye", Noise::perlin().period(4).octaves(2).seed(605))
        .node(
            "albedo",
            m(
                Mul,
                p("color"),
                m(Mul, remap("streaks", 0.9, 1.05), remap("dye", 0.92, 1.06)),
            ),
        )
        .node(
            "rough",
            Clamp::new(m(Add, p("roughness"), remap("streaks", -0.06, 0.06))),
        )
        .node("height", Clamp::new(remap("streaks", 0.3, 0.7)));
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("rough")
            .metallic(1.0)
            .extra("streaks", "streaks"),
        0.5,
        0.0006,
    )
}

/// Cells across and up [`status_strip`]'s repeat.
pub const STATUS_CELLS: u32 = 16;

/// The repeat of [`status_strip`], metres: sixteen cells of eight millimetres.
pub const STATUS_TILE: f32 = 0.128;

/// A grid of LED cells behind a dark bezel (`library:status-strip`): a
/// case's lock light, a panel's level meter, a slate's screen.
///
/// Sixteen by sixteen cells of eight millimetres over the repeat, each lens
/// six millimetres square with two of dark housing between. A strip laid one
/// cell high reads as a row. The first `lit` columns of every row glow in
/// `color`, brightest at a lens's middle; `scatter` lights that share of the
/// other cells at random, the same cells at every size, which is a screen of
/// text-like blocks. The emissive map is the glow; the definition's
/// `emissive` scales it.
///
/// Extras: `lit_mask` (one on a glowing lens).
#[must_use]
pub fn status_strip() -> MaterialGraph {
    use MathOp::{Abs, Add, Floor, Fract, Max, Mul, Step, Sub};
    let cells = 16.0;
    let g = MaterialGraph::builder("library:status-strip")
        .param(Param::color("color", [0.2, 1.0, 0.35]))
        .param(Param::float("lit", 8.0).range(0.0, 16.0))
        .param(Param::float("scatter", 0.0).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("column", Math::unary(Floor, m(Mul, "u", cells)))
        .node("lu", Math::unary(Fract, m(Mul, "u", cells)))
        .node("lv", Math::unary(Fract, m(Mul, "v", cells)))
        .node(
            "from_middle",
            m(
                Max,
                Math::unary(Abs, m(Sub, "lu", 0.5)),
                Math::unary(Abs, m(Sub, "lv", 0.5)),
            ),
        )
        .node("lens", Invert::new(ramp("from_middle", 0.355, 0.375)))
        .node("core", Invert::new(ramp("from_middle", 0.1, 0.375)))
        // A square Voronoi lattice with no jitter is the cell grid itself,
        // and its cell output a number per cell.
        .node(
            "cell_hash",
            Voronoi::new()
                .period(STATUS_CELLS)
                .jitter(0.0)
                .seed(611)
                .output(VoronoiOutput::Cell),
        )
        .node("in_row", m(Step, p("lit"), m(Add, "column", 1.0)))
        .node(
            "scattered",
            m(
                Mul,
                m(Step, p("scatter"), "cell_hash"),
                m(Step, p("scatter"), 0.001),
            ),
        )
        .node("on", Clamp::new(m(Add, "in_row", "scattered")))
        .node("lit_mask", m(Mul, "on", "lens"))
        .node(
            "emissive",
            m(
                Mul,
                p("color"),
                m(Mul, "lit_mask", Mix::new(0.55, 1.0, "core")),
            ),
        )
        .node(
            "lens_color",
            Mix::new(
                Input::color([0.06, 0.065, 0.07]),
                m(Mul, p("color"), 0.6),
                "on",
            ),
        )
        .node(
            "albedo",
            Mix::new(Input::color([0.03, 0.032, 0.035]), "lens_color", "lens"),
        )
        .node("roughness", Mix::new(0.6, 0.12, "lens"))
        .node(
            "height",
            m(
                Add,
                m(Add, 0.4, m(Mul, "lens", 0.25)),
                m(Mul, m(Mul, "core", "lens"), 0.1),
            ),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .emissive("emissive")
            .extra("lit_mask", "lit_mask"),
        STATUS_TILE,
        0.0015,
    )
}
