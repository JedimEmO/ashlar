//! Cloth and hide: linen, wool, ticking, leather and ripstop.
//!
//! A cloth's weave is drawn at a pitch the 512 bake can hold, which is
//! coarser than the real thread. At a metre a screen pixel is about a
//! millimetre, so a two- to four-millimetre thread is the finest that still
//! reads as a weave under a raking light; anything finer averages to a flat
//! tone with noise in its normal map. Each builder says the pitch it chose.
//!
//! Every cloth is laid in rest-space metres, the UVs a draped grid carries,
//! so a stripe or a hem at a fixed `V` follows the cloth's edge however it
//! falls. A stripe repeats with the tile: a definition that wants a band only
//! at a blanket's ends needs a repeat as long as the blanket, which no bake
//! here can afford, so the stripes are a banded cloth.

use super::surfaces::{finish, m, p, remap};
use crate::{
    Channel, Input, MaterialGraph, MathOp, Param, PbrOutput, WeaveOutput, WeavePattern,
    nodes::{
        Clamp, Decompose, Invert, Levels, Math, Mix, Noise, Uv, Voronoi, VoronoiOutput, Weave,
    },
};

/// `input` taken from `low..high` to `0..1`, clamped.
fn ramp(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).in_range(low, high)
}

/// One where `along` lies in `low..high`, zero elsewhere.
fn band(along: &str, low: f32, high: f32) -> Math {
    m(
        MathOp::Mul,
        m(MathOp::Step, along, low),
        m(MathOp::Step, high, along),
    )
}

/// How far `along * count` is from its nearest whole number, in `0..=0.5`.
fn from_line(along: &str, count: f32) -> Math {
    Math::unary(
        MathOp::Abs,
        m(
            MathOp::Sub,
            Math::unary(
                MathOp::Fract,
                m(MathOp::Add, m(MathOp::Mul, along, count), 0.5),
            ),
            0.5,
        ),
    )
}

/// The repeat of [`linen_weave`], metres.
const LINEN_TILE: f32 = 0.25;

/// Plain-woven linen: a sheet, a pillowcase, a shirt (`library:linen-weave`).
///
/// A plain weave of 128 threads each way over a quarter-metre repeat, so a
/// thread is about two millimetres: a coarse homespun, and the finest weave
/// the 512 bake draws four texels a thread. One thread in eight or so runs
/// thick for a few centimetres, which is what linen's slubs are. The gaps
/// between threads and the hollows of the relief go a faint grey by `soil`,
/// the grey a folded sheet collects.
///
/// `hem` draws a row of running stitches across `U`, four centimetres from
/// the repeat's `V = 0` edge, in the cloth's own colour and a little proud.
/// It is zero by default; a hem band is one row, so a definition turns it on
/// only for a strip of cloth laid with its edge at `V = 0`.
///
/// Extras: `hem` (the stitch mask) and `slubs`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn linen_weave() -> MaterialGraph {
    use MathOp::{Add, Mul};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Plain)
        .width(0.86)
        .seed(211);
    let hem_row = 0.04 / LINEN_TILE;
    let g = MaterialGraph::builder("library:linen-weave")
        .param(Param::color("color", [0.80, 0.77, 0.70]))
        .param(Param::float("soil", 0.25).range(0.0, 1.0))
        .param(Param::float("hem", 0.0).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("on_thread", cloth.output(WeaveOutput::Mask))
        .node("warp", cloth.output(WeaveOutput::Warp))
        .node("thread_id", cloth.output(WeaveOutput::Id))
        // A slub is a thread that runs thick for a stretch: the thread's own
        // hash picks one in eight, and a coarse noise picks the stretch.
        .node(
            "slub_run",
            Noise::perlin().periods(16, 16).octaves(2).seed(213),
        )
        .node(
            "slubs",
            Clamp::new(m(
                Mul,
                ramp("thread_id", 0.86, 0.92),
                ramp("slub_run", 0.48, 0.6),
            )),
        )
        .node("yarn", Noise::perlin().period(64).octaves(2).seed(217))
        // The stitches: a band a millimetre and a half high, broken into
        // four-millimetre runs along U.
        .node("hem_band", band("v", hem_row - 0.003, hem_row + 0.003))
        .node(
            "stitch_run",
            m(
                MathOp::Step,
                0.6,
                Math::unary(MathOp::Fract, m(Mul, "u", 64.0)),
            ),
        )
        .node("hem", m(Mul, m(Mul, "hem_band", "stitch_run"), p("hem")))
        .node(
            "figure",
            m(
                Mul,
                m(
                    Mul,
                    remap("thread_id", 0.96, 1.03),
                    Mix::new(0.97, 1.02, "warp"),
                ),
                m(
                    Mul,
                    Mix::new(0.72, 1.0, "on_thread"),
                    m(Add, 1.0, m(Mul, "slubs", 0.06)),
                ),
            ),
        )
        .node("woven", m(Mul, p("color"), "figure"))
        // The grey a fold collects: in the gaps and down the hollows.
        .node(
            "hollow",
            Clamp::new(m(
                Add,
                Invert::new("on_thread"),
                m(Mul, Invert::new("weave_h"), 0.5),
            )),
        )
        .node(
            "soiled",
            Mix::new(
                "woven",
                Input::color([0.36, 0.35, 0.33]),
                m(Mul, m(Mul, "hollow", p("soil")), 0.35),
            ),
        )
        .node("albedo", Mix::new("soiled", m(Mul, "soiled", 0.9), "hem"))
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                remap("yarn", 0.76, 0.83),
                m(Mul, Invert::new("on_thread"), 0.03),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, m(Mul, "weave_h", 0.7), m(Mul, "slubs", 0.16)),
                m(Add, m(Mul, "yarn", 0.06), m(Mul, "hem", 0.06)),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("hem", "hem")
            .extra("slubs", "slubs"),
        LINEN_TILE,
        0.0006,
    )
}

/// Where [`wool_twill`]'s two stripes lie across the repeat's `V`, whole
/// threads of its 128: a three-centimetre band and a one-and-a-half.
const WOOL_STRIPES: [[f32; 2]; 2] = [[8.0 / 128.0, 15.0 / 128.0], [19.0 / 128.0, 22.0 / 128.0]];

/// A heavy 2/2 twill in wool: a blanket, a coat (`library:wool-twill`).
///
/// 128 threads each way over half a metre, four millimetres a thread, which
/// is a blanket yarn; the twill steps one thread a row, so its diagonal
/// rises every sixteen millimetres and reads from across a room. Fuzz is a
/// fine noise in the height and a felted mottle over a few centimetres.
///
/// `stripes` lays two bands of `stripe_color` across the repeat, eight and
/// nineteen threads up from `V = 0`, woven into the weft: where the warp is
/// on top a little of the ground shows through, as a woven stripe does. They
/// repeat with the tile, so at half a metre a blanket is banded down its
/// length.
///
/// Extras: `stripe_mask`.
#[must_use]
pub fn wool_twill() -> MaterialGraph {
    use MathOp::{Add, Mul};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Twill { step: 4 })
        .width(0.9)
        .seed(223);
    let [first, second] = WOOL_STRIPES;
    let g = MaterialGraph::builder("library:wool-twill")
        .param(Param::color("color", [0.34, 0.08, 0.05]))
        .param(Param::color("stripe_color", [0.62, 0.52, 0.34]))
        .param(Param::float("stripes", 1.0).range(0.0, 1.0))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("on_thread", cloth.output(WeaveOutput::Mask))
        .node("warp", cloth.output(WeaveOutput::Warp))
        .node("weft", cloth.output(WeaveOutput::Weft))
        .node("thread_id", cloth.output(WeaveOutput::Id))
        .node("fuzz", Noise::perlin().period(256).octaves(1).seed(227))
        .node(
            "felt",
            Noise::perlin()
                .period(32)
                .octaves(3)
                .persistence(0.5)
                .seed(229),
        )
        .node(
            "stripe_band",
            m(
                Add,
                band("v", first[0], first[1]),
                band("v", second[0], second[1]),
            ),
        )
        .node(
            "stripe_mask",
            m(Mul, "stripe_band", Mix::new(0.7, 1.0, "weft")),
        )
        .node(
            "dyed",
            Mix::new(
                p("color"),
                p("stripe_color"),
                m(Mul, "stripe_mask", p("stripes")),
            ),
        )
        .node(
            "figure",
            m(
                Mul,
                m(
                    Mul,
                    remap("thread_id", 0.9, 1.08),
                    Mix::new(0.88, 1.06, "warp"),
                ),
                m(
                    Mul,
                    remap("felt", 0.9, 1.07),
                    Mix::new(0.6, 1.0, "on_thread"),
                ),
            ),
        )
        .node("albedo", m(Mul, "dyed", "figure"))
        .node("roughness", Clamp::new(remap("fuzz", 0.86, 0.95)))
        // The warp floats stand a little proud of the weft, which is what
        // lines the floats up into the twill's diagonal wales: the thread
        // relief alone crests at every crossing alike.
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, m(Mul, "weave_h", 0.56), m(Mul, "warp", 0.2)),
                m(Add, m(Mul, "fuzz", 0.12), m(Mul, "felt", 0.08)),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("stripe_mask", "stripe_mask"),
        0.5,
        0.0015,
    )
}

/// Stripes across [`ticking`]'s repeat, along `U`.
const TICKING_STRIPES: f32 = 32.0;

/// Mattress ticking: a tight ground with woven stripes (`library:ticking`).
///
/// Thirty-two stripes across half a metre, a pitch of 15.6 mm: a wide
/// stripe of 4.7 mm and a hairline of 1.1 mm in each pitch, the classic
/// bed-tick layout. The ground is a plain weave of 128 threads, low in relief,
/// so it reads as a dense cloth rather than as a weave. `stripes` at zero
/// leaves the ground alone, which is a plain foam cover.
///
/// The stripes run along `V` and repeat across `U`, so a family lays `U`
/// across the mattress for the stripes to run head to foot.
///
/// Extras: `stripe_mask`.
#[must_use]
pub fn ticking() -> MaterialGraph {
    use MathOp::{Add, Mul};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Plain)
        .width(0.92)
        .seed(233);
    let g = MaterialGraph::builder("library:ticking")
        .param(Param::color("color", [0.74, 0.71, 0.63]))
        .param(Param::color("stripe", [0.08, 0.11, 0.22]))
        .param(Param::float("stripes", 1.0).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node(
            "pitch",
            Math::unary(MathOp::Fract, m(Mul, "u", TICKING_STRIPES)),
        )
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("on_thread", cloth.output(WeaveOutput::Mask))
        .node("thread_id", cloth.output(WeaveOutput::Id))
        .node("yarn", Noise::perlin().period(64).octaves(2).seed(239))
        .node(
            "stripe_mask",
            m(Add, band("pitch", 0.04, 0.34), band("pitch", 0.5, 0.57)),
        )
        .node(
            "dyed",
            Mix::new(p("color"), p("stripe"), m(Mul, "stripe_mask", p("stripes"))),
        )
        .node(
            "figure",
            m(
                Mul,
                remap("thread_id", 0.95, 1.04),
                m(
                    Mul,
                    Mix::new(0.8, 1.0, "on_thread"),
                    remap("yarn", 0.95, 1.04),
                ),
            ),
        )
        .node("albedo", m(Mul, "dyed", "figure"))
        .node("roughness", Clamp::new(remap("yarn", 0.7, 0.8)))
        .node(
            "height",
            Clamp::new(m(Add, m(Mul, "weave_h", 0.6), m(Mul, "yarn", 0.12))),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("stripe_mask", "stripe_mask"),
        0.5,
        0.0004,
    )
}

/// Dressed hide: a book's binding, a strap, a chair seat (`library:leather`).
///
/// A pebbled grain of cells four millimetres across over a quarter-metre
/// repeat, with grooves between them, and creases: thin lines where a coarse
/// noise crosses its middle, in a few patches of the repeat. `wear`
/// burnishes the crowns of the grain and a few rubbed patches, darker and
/// glossier, roughness falling from 0.7 to 0.35 where it is full. `oil`
/// darkens the whole hide and lowers its roughness, as a dressing does.
///
/// A real hide also burnishes on its worn edges. The definition's smart edge
/// wear lightens an edge toward a worn stone's grey, which is the wrong way
/// for leather, so the burnish lives here, by patch rather than by edge.
///
/// Extras: `burnish` and `creases`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn leather() -> MaterialGraph {
    use MathOp::{Add, Mul, Sub};
    let grain = Voronoi::new().period(64).jitter(0.9).seed(301);
    let g = MaterialGraph::builder("library:leather")
        .param(Param::color("color", [0.20, 0.09, 0.04]))
        .param(Param::float("wear", 0.4).range(0.0, 1.0))
        .param(Param::float("oil", 0.3).range(0.0, 1.0))
        .node("cell_id", grain.output(VoronoiOutput::Cell))
        .node("border", grain.output(VoronoiOutput::Edge))
        .node("pebble", ramp("border", 0.0, 0.32))
        .node("crown", ramp("border", 0.22, 0.6))
        .node("fine", Noise::perlin().period(128).octaves(2).seed(303))
        .node(
            "crease_field",
            Noise::perlin().periods(8, 16).octaves(3).seed(305),
        )
        .node(
            "crease_line",
            Invert::new(ramp(
                Math::unary(MathOp::Abs, m(Sub, "crease_field", 0.5)),
                0.004,
                0.024,
            )),
        )
        .node(
            "crease_gate",
            Noise::perlin().period(4).octaves(2).seed(307),
        )
        .node(
            "creases",
            m(Mul, "crease_line", ramp("crease_gate", 0.45, 0.65)),
        )
        .node("rub", Noise::perlin().period(8).octaves(3).seed(309))
        .node(
            "burnish",
            Clamp::new(m(
                Mul,
                p("wear"),
                m(
                    Add,
                    m(Mul, "crown", 0.55),
                    m(Mul, ramp("rub", 0.42, 0.78), 0.7),
                ),
            )),
        )
        .node(
            "figure",
            m(
                Mul,
                m(Mul, remap("cell_id", 0.9, 1.06), remap("fine", 0.92, 1.05)),
                m(
                    Mul,
                    Mix::new(0.62, 1.0, "pebble"),
                    Mix::new(1.0, 0.7, "creases"),
                ),
            ),
        )
        .node(
            "dressed",
            m(
                Mul,
                m(Mul, p("color"), "figure"),
                Mix::new(1.0, 0.78, p("oil")),
            ),
        )
        .node(
            "albedo",
            Mix::new("dressed", m(Mul, "dressed", 0.62), "burnish"),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(Sub, Mix::new(0.7, 0.35, "burnish"), m(Mul, p("oil"), 0.12)),
                m(
                    Add,
                    m(Mul, Invert::new("pebble"), 0.08),
                    m(Mul, "creases", 0.06),
                ),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(
                    Add,
                    m(Add, 0.2, m(Mul, "pebble", 0.55)),
                    m(Mul, "fine", 0.08),
                ),
                m(Mul, "creases", 0.15),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("burnish", "burnish")
            .extra("creases", "creases"),
        0.25,
        0.0005,
    )
}

/// The repeat of [`ripstop`], metres: 64 grid cells of five millimetres.
const RIPSTOP_TILE: f32 = 0.32;

/// Ripstop: a fine synthetic weave with a grid of heavier threads
/// (`library:ripstop`), for a thermal blanket, a tent or a curtain.
///
/// The grid is 64 cells over a 0.32 m repeat, five millimetres square, each
/// line a heavier thread a little more than a millimetre wide and slightly
/// lighter and smoother than the ground. The ground is a plain weave of 128
/// threads at low relief: the real thread is far finer than any bake, so it
/// stands for the cloth's texture rather than its count. `metallic` is for a
/// metallised thermal film.
///
/// Extras: `grid`.
#[must_use]
pub fn ripstop() -> MaterialGraph {
    use MathOp::{Add, Max, Mul, Sub};
    let cloth = Weave::new()
        .x(128)
        .y(128)
        .pattern(WeavePattern::Plain)
        .width(0.9)
        .seed(241);
    let g = MaterialGraph::builder("library:ripstop")
        .param(Param::color("color", [0.18, 0.22, 0.26]))
        .param(Param::float("metallic", 0.0).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("weave_h", cloth.output(WeaveOutput::Height))
        .node("on_thread", cloth.output(WeaveOutput::Mask))
        .node(
            "grid",
            m(
                Max,
                Invert::new(ramp(from_line("u", 64.0), 0.08, 0.18)),
                Invert::new(ramp(from_line("v", 64.0), 0.08, 0.18)),
            ),
        )
        .node("sheen", Noise::perlin().period(32).octaves(2).seed(247))
        .node(
            "figure",
            m(
                Mul,
                m(
                    Mul,
                    Mix::new(0.95, 1.0, "on_thread"),
                    Mix::new(1.0, 1.12, "grid"),
                ),
                remap("sheen", 0.95, 1.04),
            ),
        )
        .node("albedo", m(Mul, p("color"), "figure"))
        .node(
            "roughness",
            Clamp::new(m(Sub, remap("sheen", 0.52, 0.6), m(Mul, "grid", 0.08))),
        )
        // The grid stands well proud of a quiet ground: at a metre the
        // ground is a texture and the grid is what reads as ripstop.
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, 0.2, m(Mul, "weave_h", 0.15)),
                m(Add, m(Mul, "grid", 0.55), m(Mul, "sheen", 0.05)),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(p("metallic"))
            .extra("grid", "grid"),
        RIPSTOP_TILE,
        0.0003,
    )
}
