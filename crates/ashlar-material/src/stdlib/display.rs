//! Pictures on a surface: a screen's eight displays and a gallery of eight
//! small oil paintings, each an atlas of four cells by two.
//!
//! A family picks a cell as it picks a book cover: cell `i` is column
//! `i % 4` and row `i / 4`, counted from the UV origin, so it maps a whole
//! screen or canvas into the cell with a `uv_scale` of a quarter across and a
//! half up its size, and a `uv_offset` of `[(i % 4) / 4, (i / 4) / 2]`.
//! Inside a cell `V` runs up the picture. Every cell has a margin of its own
//! (a screen's bezel, a canvas's tacking edge) so a neighbour never bleeds
//! into it, and an atlas's definition takes no anti-tiling, which would mix
//! cells.

use super::surfaces::{m, p, remap};
use crate::{
    Channel, Input, MaterialGraph, MaterialGraphBuilder, MathOp, Param, PbrOutput, WeaveOutput,
    WeavePattern,
    nodes::{
        Clamp, Colorize, Decompose, Invert, Levels, Math, Mix, Noise, OcclusionFromHeight, Uv,
        Voronoi, VoronoiOutput, Weave,
    },
};

/// Cells in [`screen`]'s atlas: four across, two up.
pub const SCREEN_CELLS: u32 = 8;

/// Cells in [`painted_canvas`]'s atlas: four across, two up.
pub const CANVAS_CELLS: u32 = 8;

/// The repeat of [`screen`], metres: four 24 by 18 cm screens across and two
/// up.
pub const SCREEN_TILE: [f32; 2] = [0.96, 0.36];

/// The repeat of [`painted_canvas`], metres: four 30 cm canvases across and
/// two up.
pub const CANVAS_TILE: [f32; 2] = [1.2, 0.6];

/// `input` taken from `low..high` to `0..1`, clamped.
fn ramp(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).in_range(low, high)
}

fn abs(x: impl Into<Input>) -> Math {
    Math::unary(MathOp::Abs, x)
}

/// One where `a` lies in `low..=high`.
fn within(a: &str, low: f32, high: f32) -> Math {
    m(
        MathOp::Mul,
        m(MathOp::Step, a, low),
        m(MathOp::Step, high, a),
    )
}

/// One inside the ellipse at `centre` with radii `radii` over the cell's
/// content coordinates `cu`, `cv`, softened over `soft` of its radius.
fn ellipse(centre: [f32; 2], radii: [f32; 2], soft: f32) -> Levels {
    use MathOp::{Add, Div, Mul, Sub};
    let du = m(Div, m(Sub, "cu", centre[0]), radii[0]);
    let dv = m(Div, m(Sub, "cv", centre[1]), radii[1]);
    Levels::new(m(Add, m(Mul, du.clone(), du), m(Mul, dv.clone(), dv)))
        .in_range(1.0 - soft, 1.0 + soft)
}

/// The atlas's cell coordinates: `column`, `row`, `index`, `cell` (the index
/// over eight at a cell's middle), `lu` and `lv` inside the cell, and `cu`,
/// `cv` inside its margin, with `inner` one there.
fn cells(g: MaterialGraphBuilder, margin: [f32; 2]) -> MaterialGraphBuilder {
    use MathOp::{Add, Div, Floor, Fract, Mul, Step, Sub};
    let [mu, mv] = margin;
    g.node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("column", Math::unary(Floor, m(Mul, "u", 4.0)))
        .node("row", Math::unary(Floor, m(Mul, "v", 2.0)))
        .node("lu", Math::unary(Fract, m(Mul, "u", 4.0)))
        .node("lv", Math::unary(Fract, m(Mul, "v", 2.0)))
        .node("index", m(Add, "column", m(Mul, "row", 4.0)))
        .node("cell", m(Div, m(Add, "index", 0.5), 8.0))
        .node(
            "inner",
            m(
                Mul,
                m(Mul, m(Step, "lu", mu), m(Step, 1.0 - mu, "lu")),
                m(Mul, m(Step, "lv", mv), m(Step, 1.0 - mv, "lv")),
            ),
        )
        .node("cu", m(Div, m(Sub, "lu", mu), 1.0 - 2.0 * mu))
        .node("cv", m(Div, m(Sub, "lv", mv), 1.0 - 2.0 * mv))
}

/// One in cell `k`, zero in every other.
fn cell_is(k: f32) -> Clamp {
    Clamp::new(m(MathOp::Sub, 1.0, abs(m(MathOp::Sub, "index", k))))
}

/// A colour per cell: `stops[i]` at cell `i`'s middle.
fn per_cell(stops: [[f32; 3]; 8]) -> Colorize {
    let mut gradient = Vec::with_capacity(8);
    for (index, colour) in stops.iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "an index under eight")]
        let at = (index as f32 + 0.5) / 8.0;
        gradient.push((at, *colour));
    }
    Colorize::new("cell").gradient(gradient)
}

/// The occlusion and output of an atlas, whose repeat is not square.
fn finish_atlas(
    g: MaterialGraphBuilder,
    output: PbrOutput,
    tile: [f32; 2],
    depth: f32,
) -> MaterialGraph {
    let strength = depth / tile[1];
    g.node("physical_height", m(MathOp::Mul, "height", strength))
        .node(
            "ao",
            OcclusionFromHeight::new("physical_height").radius(0.008),
        )
        .tile_metres(tile)
        .output(
            output
                .height("height")
                .occlusion("ao")
                .normal_strength(strength),
        )
        .into_graph()
}

/// A screen's displays, eight to an atlas (`library:screen`).
///
/// The cells, in order: a log of text-like lines; a waveform over a
/// graticule; a grid map with contours and a marker; a status table of
/// labels and bars; a schematic of boxes and their connections; a warning,
/// a triangle between hatched bands, in amber; a list with bullets and one
/// row selected; and a boot screen, a few lines and a progress bar.
///
/// Text is blocks of two by four lit pixels, 32 glyphs across a cell and 16
/// lines up it, with gaps between words and lines of their own lengths. The
/// outer glyph and line of every cell is the bezel, which never glows. `hue`
/// colours everything but the warning; `glow` scales the emissive map, which
/// the definition's `emissive` scales again; `scan` darkens every other
/// scanline, four texels apart at a 512 bake.
///
/// Extras: `lit` (the content, before scanlines and colour).
#[must_use]
#[expect(clippy::too_many_lines, reason = "eight layouts, in the atlas's order")]
pub fn screen() -> MaterialGraph {
    use MathOp::{Add, Floor, Fract, Max, Mul, Sin, Step, Sub};
    let glyph = |u: u32, v: u32, seed: u32| {
        Voronoi::new()
            .periods(u, v)
            .jitter(0.0)
            .seed(seed)
            .output(VoronoiOutput::Cell)
    };
    // A box's outline over the content coordinates.
    let outline = |centre: [f32; 2], half: [f32; 2], width: f32| {
        m(
            Step,
            width,
            abs(m(
                Max,
                m(Sub, abs(m(Sub, "cu", centre[0])), half[0]),
                m(Sub, abs(m(Sub, "cv", centre[1])), half[1]),
            )),
        )
    };
    let g = MaterialGraph::builder("library:screen")
        .param(Param::color("hue", [0.30, 0.85, 1.0]))
        .param(Param::float("glow", 1.0).range(0.0, 2.0))
        .param(Param::float("scan", 0.5).range(0.0, 1.0));
    let g = cells(g, [1.0 / 32.0, 1.0 / 16.0])
        // Glyphs and lines, on the cell's own grid.
        .node("gx", Math::unary(Fract, m(Mul, "u", 128.0)))
        .node("gy", Math::unary(Fract, m(Mul, "v", 32.0)))
        .node("gc", Math::unary(Floor, m(Mul, "lu", 32.0)))
        .node("lt", m(Sub, 15.0, Math::unary(Floor, m(Mul, "lv", 16.0))))
        .node("glyph_id", glyph(128, 32, 1701))
        .node("line_id", glyph(4, 32, 1703))
        .node("pixel", glyph(256, 128, 1705))
        .node(
            "block",
            m(
                Mul,
                m(Step, 0.75, "gx"),
                m(Mul, m(Step, "gy", 0.2), m(Step, 0.85, "gy")),
            ),
        )
        .node(
            "glyph",
            m(
                Mul,
                m(Mul, "block", m(Step, "pixel", 0.32)),
                m(Step, "glyph_id", 0.14),
            ),
        )
        // A line of text from glyph 2 to its own length, 29 glyphs at most.
        .node(
            "text",
            m(
                Mul,
                "glyph",
                m(Step, m(Add, 2.0, m(Mul, "line_id", 27.0)), "gc"),
            ),
        )
        .node("log", m(Mul, "text", m(Step, "line_id", 0.12)))
        // The waveform: a trace and a dimmer second, over a graticule.
        .node(
            "graticule",
            m(
                Max,
                m(
                    Step,
                    0.008,
                    abs(m(
                        Sub,
                        Math::unary(Fract, m(Add, m(Mul, "cu", 8.0), 0.5)),
                        0.5,
                    )),
                ),
                m(
                    Step,
                    0.008,
                    abs(m(
                        Sub,
                        Math::unary(Fract, m(Add, m(Mul, "cv", 8.0), 0.5)),
                        0.5,
                    )),
                ),
            ),
        )
        .node(
            "trace_y",
            m(
                Add,
                m(Add, 0.55, m(Mul, Math::unary(Sin, m(Mul, "cu", 2.6)), 0.22)),
                m(Mul, Math::unary(Sin, m(Add, m(Mul, "cu", 9.0), 0.3)), 0.06),
            ),
        )
        .node(
            "trace_slope",
            m(
                Mul,
                m(
                    Add,
                    m(
                        Mul,
                        Math::unary(MathOp::Cos, m(Mul, "cu", 2.6)),
                        0.22 * 2.6 * std::f32::consts::TAU,
                    ),
                    m(
                        Mul,
                        Math::unary(MathOp::Cos, m(Add, m(Mul, "cu", 9.0), 0.3)),
                        0.06 * 9.0 * std::f32::consts::TAU,
                    ),
                ),
                0.7,
            ),
        )
        .node(
            "trace2_y",
            m(Add, 0.22, m(Mul, Math::unary(Sin, m(Mul, "cu", 6.0)), 0.05)),
        )
        .node(
            "wave",
            m(
                Max,
                m(
                    Max,
                    // A constant width across the trace, however steep: the
                    // vertical distance over the slope's secant, with the
                    // cell's content 1.43 times as wide as it is high.
                    m(
                        Step,
                        m(
                            Mul,
                            0.012,
                            Math::unary(
                                MathOp::Sqrt,
                                m(Add, 1.0, m(Mul, "trace_slope", "trace_slope")),
                            ),
                        ),
                        abs(m(Sub, "cv", "trace_y")),
                    ),
                    m(Mul, m(Step, 0.01, abs(m(Sub, "cv", "trace2_y"))), 0.55),
                ),
                m(Mul, "graticule", 0.18),
            ),
        )
        // The grid map: a faint grid, contours and a marker.
        .node(
            "terrain",
            Noise::perlin().periods(16, 8).octaves(2).seed(1707),
        )
        .node(
            "contours",
            m(
                Step,
                abs(m(Sub, Math::unary(Fract, m(Mul, "terrain", 9.0)), 0.5)),
                0.43,
            ),
        )
        .node(
            "map_grid",
            m(
                Max,
                m(
                    Step,
                    0.006,
                    abs(m(Sub, Math::unary(Fract, m(Mul, "cu", 10.0)), 0.5)),
                ),
                m(
                    Step,
                    0.006,
                    abs(m(Sub, Math::unary(Fract, m(Mul, "cv", 10.0)), 0.5)),
                ),
            ),
        )
        .node(
            "marker",
            m(
                Max,
                m(
                    Step,
                    0.012,
                    abs(m(
                        Sub,
                        Math::unary(
                            MathOp::Sqrt,
                            m(
                                Add,
                                m(Mul, m(Sub, "cu", 0.62), m(Sub, "cu", 0.62)),
                                m(Mul, m(Sub, "cv", 0.45), m(Sub, "cv", 0.45)),
                            ),
                        ),
                        0.06,
                    )),
                ),
                m(Mul, within("cu", 0.6, 0.64), within("cv", 0.43, 0.47)),
            ),
        )
        .node(
            "map",
            m(
                Max,
                m(Max, m(Mul, "contours", 0.55), m(Mul, "map_grid", 0.2)),
                "marker",
            ),
        )
        // The status table: a header, labels and bars.
        .node("bar_line", m(Mul, m(Step, "gy", 0.2), m(Step, 0.85, "gy")))
        .node(
            "table",
            m(
                Add,
                m(
                    Add,
                    m(
                        Mul,
                        m(Step, 1.5, "lt"),
                        m(Mul, "glyph", m(Step, 29.0, "gc")),
                    ),
                    m(Mul, m(Mul, m(Step, "lt", 3.0), "glyph"), m(Step, 9.0, "gc")),
                ),
                m(
                    Mul,
                    m(Mul, m(Step, "lt", 3.0), "bar_line"),
                    m(
                        Mul,
                        m(Step, "gc", 11.0),
                        m(Step, m(Add, 12.0, m(Mul, "line_id", 17.0)), "gc"),
                    ),
                ),
            ),
        )
        // The schematic: three boxes and the lines between them.
        .node(
            "boxes",
            m(
                Max,
                m(
                    Max,
                    outline([0.22, 0.7], [0.12, 0.1], 0.008),
                    outline([0.75, 0.72], [0.14, 0.08], 0.008),
                ),
                outline([0.5, 0.28], [0.2, 0.1], 0.008),
            ),
        )
        .node(
            "wires",
            m(
                Max,
                m(
                    Max,
                    m(
                        Mul,
                        m(Step, 0.006, abs(m(Sub, "cv", 0.71))),
                        within("cu", 0.34, 0.61),
                    ),
                    m(
                        Mul,
                        m(Step, 0.006, abs(m(Sub, "cu", 0.22))),
                        within("cv", 0.38, 0.6),
                    ),
                ),
                m(
                    Max,
                    m(
                        Mul,
                        m(Step, 0.006, abs(m(Sub, "cv", 0.38))),
                        within("cu", 0.22, 0.3),
                    ),
                    m(
                        Mul,
                        m(Step, 0.006, abs(m(Sub, "cu", 0.75))),
                        within("cv", 0.38, 0.64),
                    ),
                ),
            ),
        )
        .node(
            "schematic",
            m(
                Max,
                m(Max, "boxes", "wires"),
                m(
                    Mul,
                    m(Mul, m(Step, "lt", 14.0), "glyph"),
                    m(Step, 12.0, "gc"),
                ),
            ),
        )
        // The warning: hatched bands, a triangle and its mark.
        .node(
            "hatch",
            m(
                Mul,
                m(
                    Step,
                    0.5,
                    Math::unary(Fract, m(Mul, m(Add, m(Mul, "cu", 1.3), "cv"), 6.0)),
                ),
                m(Max, m(Step, 0.13, "cv"), m(Step, "cv", 0.87)),
            ),
        )
        .node(
            "triangle_in",
            m(
                Mul,
                m(Step, "cv", 0.28),
                m(
                    Step,
                    m(Mul, m(Sub, 0.74, "cv"), 0.57),
                    abs(m(Sub, "cu", 0.5)),
                ),
            ),
        )
        .node(
            "triangle_core",
            m(
                Mul,
                m(Step, "cv", 0.32),
                m(
                    Step,
                    m(Mul, m(Sub, 0.66, "cv"), 0.57),
                    abs(m(Sub, "cu", 0.5)),
                ),
            ),
        )
        .node(
            "mark",
            m(
                Mul,
                m(Step, 0.022, abs(m(Sub, "cu", 0.5))),
                m(Max, within("cv", 0.42, 0.58), within("cv", 0.35, 0.38)),
            ),
        )
        .node(
            "warning",
            m(
                Max,
                m(Max, "hatch", m(Sub, "triangle_in", "triangle_core")),
                "mark",
            ),
        )
        // The list: bullets, lines and one row lit across, its text dark.
        .node(
            "selected",
            m(
                Mul,
                within("lt", 4.5, 5.5),
                m(Mul, "bar_line", within("gc", 1.0, 30.0)),
            ),
        )
        .node(
            "list_text",
            m(
                Mul,
                m(Mul, "glyph", m(Step, "gc", 4.0)),
                m(Step, m(Add, 6.0, m(Mul, "line_id", 22.0)), "gc"),
            ),
        )
        .node(
            "bullets",
            m(
                Mul,
                within("gc", 2.0, 2.0),
                m(
                    Mul,
                    m(Mul, m(Step, "gx", 0.15), m(Step, 0.6, "gx")),
                    m(Mul, m(Step, "gy", 0.35), m(Step, 0.7, "gy")),
                ),
            ),
        )
        .node(
            "list",
            m(
                Max,
                m(Mul, m(Max, "list_text", "bullets"), Invert::new("selected")),
                m(Mul, "selected", Invert::new("list_text")),
            ),
        )
        // The boot screen: a few short lines, a cursor and a progress bar.
        .node(
            "boot_text",
            m(
                Mul,
                m(Mul, "glyph", m(Step, 6.5, "lt")),
                m(Step, m(Add, 3.0, m(Mul, "line_id", 14.0)), "gc"),
            ),
        )
        .node(
            "cursor",
            m(
                Mul,
                within("lt", 6.5, 7.5),
                m(Mul, within("gc", 2.0, 2.0), "bar_line"),
            ),
        )
        .node(
            "progress",
            m(
                Max,
                m(
                    Mul,
                    m(
                        Step,
                        0.006,
                        abs(m(
                            Max,
                            m(Sub, abs(m(Sub, "cu", 0.5)), 0.4),
                            m(Sub, abs(m(Sub, "cv", 0.25)), 0.04),
                        )),
                    ),
                    1.0,
                ),
                m(Mul, within("cu", 0.12, 0.62), within("cv", 0.225, 0.275)),
            ),
        )
        .node("boot", m(Max, m(Max, "boot_text", "cursor"), "progress"))
        .node(
            "content",
            m(
                Add,
                m(
                    Add,
                    m(
                        Add,
                        m(Mul, "log", cell_is(0.0)),
                        m(Mul, "wave", cell_is(1.0)),
                    ),
                    m(
                        Add,
                        m(Mul, "map", cell_is(2.0)),
                        m(Mul, "table", cell_is(3.0)),
                    ),
                ),
                m(
                    Add,
                    m(
                        Add,
                        m(Mul, "schematic", cell_is(4.0)),
                        m(Mul, "warning", cell_is(5.0)),
                    ),
                    m(
                        Add,
                        m(Mul, "list", cell_is(6.0)),
                        m(Mul, "boot", cell_is(7.0)),
                    ),
                ),
            ),
        )
        .node("lit", m(Mul, Clamp::new("content"), "inner"))
        .node(
            "scanlines",
            m(
                Sub,
                1.0,
                m(
                    Mul,
                    m(Mul, p("scan"), 0.45),
                    m(Add, 0.5, m(Mul, Math::unary(Sin, m(Mul, "v", 128.0)), 0.5)),
                ),
            ),
        )
        .node(
            "ink",
            Mix::new(p("hue"), Input::color([1.0, 0.52, 0.08]), cell_is(5.0)),
        )
        .node(
            "emissive",
            m(Mul, "ink", m(Mul, m(Mul, "lit", "scanlines"), p("glow"))),
        )
        .node(
            "albedo",
            Mix::new(
                Input::color([0.025, 0.025, 0.028]),
                m(
                    Add,
                    Input::color([0.006, 0.008, 0.01]),
                    m(Mul, "ink", m(Mul, "lit", 0.04)),
                ),
                "inner",
            ),
        )
        .node("roughness", Mix::new(0.55, 0.08, "inner"))
        .node("height", Mix::new(0.7, 0.4, "inner"));
    finish_atlas(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .emissive("emissive")
            .extra("lit", "lit"),
        SCREEN_TILE,
        0.0015,
    )
}

/// Eight small oil paintings, to an atlas (`library:painted-canvas`).
///
/// The cells, in order: a summer landscape of sky, hills and trees; the
/// same country at evening; in autumn; a harbour with two boats under sail;
/// a still life of a jug and fruit on a table; a portrait, a dark silhouette
/// with a white collar; a flower piece in a vase; and a winter night with a
/// moon over snow.
///
/// Each is laid in brushstrokes that stand in the relief and vary the
/// colour, over a canvas weave, under a craquelure of fine cracks. `varnish`
/// yellows the colours and glosses the surface; `age` darkens them and
/// opens the cracks. Every cell's outer fiftieth is the canvas's dark tacking
/// edge, which a frame covers.
///
/// Extras: `cracks`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "eight paintings, in the atlas's order"
)]
pub fn painted_canvas() -> MaterialGraph {
    use MathOp::{Add, Max, Mul, Pow, Sin, Step, Sub};
    let layer = |base: Input, over: Input, mask: Input| Mix::new(base, over, mask);
    // A round thing lit from the upper left: its colour across its width
    // `2 * radius` about `centre`, full on the lit side and a third in shade.
    let shaded = |colour: [f32; 3], centre: f32, radius: f32| {
        m(
            Mul,
            Input::color(colour),
            remap(
                ramp(m(Sub, "cu", centre - radius * 0.6), 0.0, radius * 1.5),
                1.15,
                0.35,
            ),
        )
    };
    // One below a line at `height` over `cu`, softened by a few texels.
    let below = |line: &str| ramp(m(Sub, line, "cv"), -0.004, 0.004);
    let g = MaterialGraph::builder("library:painted-canvas")
        .param(Param::float("varnish", 0.6).range(0.0, 1.0))
        .param(Param::float("age", 0.4).range(0.0, 1.0));
    let g = cells(g, [0.02, 0.02])
        .node(
            "strokes",
            Noise::perlin().periods(32, 128).octaves(2).seed(1801),
        )
        .node(
            "dabs",
            Noise::perlin().periods(64, 64).octaves(2).seed(1803),
        )
        .node(
            "clouds",
            Noise::perlin().periods(16, 16).octaves(3).seed(1805),
        )
        .node(
            "blob_d",
            Voronoi::new()
                .periods(64, 32)
                .jitter(0.8)
                .seed(1807)
                .output(VoronoiOutput::Distance),
        )
        .node(
            "blob_id",
            Voronoi::new()
                .periods(64, 32)
                .jitter(0.8)
                .seed(1807)
                .output(VoronoiOutput::Cell),
        )
        // The landscapes, cells 0, 1, 2 and 7: one composition, four
        // palettes.
        .node(
            "sky_top",
            per_cell([
                [0.08, 0.18, 0.42],
                [0.22, 0.10, 0.18],
                [0.26, 0.28, 0.32],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.008, 0.012, 0.035],
            ]),
        )
        .node(
            "sky_low",
            per_cell([
                [0.52, 0.60, 0.64],
                [0.85, 0.40, 0.11],
                [0.52, 0.48, 0.40],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.035, 0.045, 0.085],
            ]),
        )
        .node(
            "far_hill",
            per_cell([
                [0.20, 0.28, 0.30],
                [0.16, 0.08, 0.15],
                [0.28, 0.20, 0.16],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.22, 0.25, 0.32],
            ]),
        )
        .node(
            "near_hill",
            per_cell([
                [0.10, 0.20, 0.05],
                [0.06, 0.04, 0.05],
                [0.34, 0.14, 0.04],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.42, 0.45, 0.50],
            ]),
        )
        .node(
            "field",
            per_cell([
                [0.30, 0.27, 0.09],
                [0.11, 0.065, 0.035],
                [0.44, 0.30, 0.07],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.55, 0.58, 0.64],
            ]),
        )
        .node(
            "tree",
            per_cell([
                [0.025, 0.06, 0.018],
                [0.018, 0.012, 0.016],
                [0.18, 0.07, 0.018],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.1; 3],
                [0.015, 0.02, 0.025],
            ]),
        )
        .node(
            "far_line",
            m(
                Add,
                m(
                    Add,
                    0.56,
                    m(
                        Mul,
                        Math::unary(Sin, m(Add, m(Mul, "cu", 1.1), m(Mul, "index", 0.13))),
                        0.06,
                    ),
                ),
                m(Mul, Math::unary(Sin, m(Add, m(Mul, "cu", 3.7), 0.4)), 0.025),
            ),
        )
        .node(
            "near_line",
            m(
                Add,
                m(
                    Add,
                    0.42,
                    m(
                        Mul,
                        Math::unary(
                            Sin,
                            m(Add, m(Mul, "cu", 0.8), m(Add, 0.6, m(Mul, "index", 0.21))),
                        ),
                        0.07,
                    ),
                ),
                m(Mul, Math::unary(Sin, m(Mul, "cu", 5.3)), 0.02),
            ),
        )
        .node(
            "field_line",
            m(
                Add,
                0.2,
                m(Mul, Math::unary(Sin, m(Add, m(Mul, "cu", 1.7), 0.2)), 0.03),
            ),
        )
        .node(
            "sky",
            Mix::new(
                Mix::new(
                    "sky_low",
                    "sky_top",
                    Math::new(Pow, ramp("cv", 0.45, 1.0), 0.8),
                ),
                m(Mul, "sky_low", 1.25),
                m(Mul, ramp("clouds", 0.55, 0.75), 0.45),
            ),
        )
        // Clumps of trees standing on the near hill's line: a crown line of
        // rounded bumps over it, broken at its edge by the brush.
        .node(
            "crown",
            m(
                Mul,
                m(
                    Add,
                    Clamp::new(m(
                        Sub,
                        m(
                            Mul,
                            Math::unary(Sin, m(Add, m(Mul, "cu", 4.3), m(Mul, "index", 0.37))),
                            1.6,
                        ),
                        0.5,
                    )),
                    m(
                        Mul,
                        Clamp::new(m(
                            Sub,
                            Math::unary(Sin, m(Add, m(Mul, "cu", 11.7), m(Mul, "index", 0.71))),
                            0.2,
                        )),
                        0.5,
                    ),
                ),
                0.07,
            ),
        )
        .node(
            "trees",
            m(
                Mul,
                m(Step, "crown", 0.004),
                m(
                    Mul,
                    m(Step, "cv", m(Sub, "near_line", 0.02)),
                    m(
                        Step,
                        m(
                            Add,
                            m(Add, "near_line", "crown"),
                            m(Mul, m(Sub, "dabs", 0.5), 0.03),
                        ),
                        "cv",
                    ),
                ),
            ),
        )
        .node(
            "moon",
            m(
                Mul,
                Invert::new(ellipse([0.72, 0.8], [0.05, 0.05], 0.1)),
                cell_is(7.0),
            ),
        )
        .node(
            "landscape",
            layer(
                layer(
                    layer(
                        layer(
                            layer(
                                "sky".into(),
                                Input::color([0.86, 0.85, 0.74]),
                                "moon".into(),
                            )
                            .into(),
                            "far_hill".into(),
                            below("far_line").into(),
                        )
                        .into(),
                        "near_hill".into(),
                        below("near_line").into(),
                    )
                    .into(),
                    "tree".into(),
                    "trees".into(),
                )
                .into(),
                "field".into(),
                below("field_line").into(),
            ),
        )
        // The harbour: a pale sky, the far shore, the sea, a quay and two
        // boats under sail.
        .node(
            "harbour_sky",
            Mix::new(
                // A hazy morning over the water, warm low down.
                Input::color([0.70, 0.56, 0.34]),
                Input::color([0.50, 0.48, 0.44]),
                ramp("cv", 0.5, 1.0),
            ),
        )
        .node(
            "sea",
            m(
                Mul,
                Input::color([0.12, 0.20, 0.24]),
                remap("strokes", 0.7, 1.35),
            ),
        )
        .node(
            "hulls",
            m(
                Max,
                m(
                    Mul,
                    within("cv", 0.40, 0.47),
                    m(
                        Step,
                        m(Add, 0.05, m(Mul, m(Sub, "cv", 0.40), 0.6)),
                        abs(m(Sub, "cu", 0.35)),
                    ),
                ),
                m(
                    Mul,
                    within("cv", 0.38, 0.44),
                    m(
                        Step,
                        m(Add, 0.07, m(Mul, m(Sub, "cv", 0.38), 0.6)),
                        abs(m(Sub, "cu", 0.7)),
                    ),
                ),
            ),
        )
        .node(
            "masts",
            m(
                Max,
                m(
                    Mul,
                    m(Step, 0.004, abs(m(Sub, "cu", 0.35))),
                    within("cv", 0.47, 0.76),
                ),
                m(
                    Mul,
                    m(Step, 0.004, abs(m(Sub, "cu", 0.7))),
                    within("cv", 0.44, 0.8),
                ),
            ),
        )
        .node(
            "sails",
            m(
                Max,
                m(
                    Mul,
                    within("cv", 0.5, 0.74),
                    m(
                        Mul,
                        m(Step, "cu", 0.356),
                        m(Step, m(Add, 0.356, m(Mul, m(Sub, 0.74, "cv"), 0.5)), "cu"),
                    ),
                ),
                m(
                    Mul,
                    within("cv", 0.47, 0.78),
                    m(
                        Mul,
                        m(Step, "cu", 0.706),
                        m(Step, m(Add, 0.706, m(Mul, m(Sub, 0.78, "cv"), 0.55)), "cu"),
                    ),
                ),
            ),
        )
        .node(
            "harbour",
            Mix::new(
                Mix::new(
                    Mix::new(
                        Mix::new(
                            Mix::new(
                                "harbour_sky",
                                Input::color([0.10, 0.11, 0.09]),
                                m(
                                    Mul,
                                    within("cv", 0.0, 0.5),
                                    Invert::new(within("cv", 0.0, 0.46)),
                                ),
                            ),
                            "sea",
                            m(Step, 0.46, "cv"),
                        ),
                        Input::color([0.15, 0.09, 0.05]),
                        m(Step, 0.15, "cv"),
                    ),
                    Input::color([0.04, 0.03, 0.025]),
                    m(Max, "hulls", "masts"),
                ),
                Input::color([0.78, 0.74, 0.64]),
                "sails",
            ),
        )
        // The still life: a lit wall, a table, a jug and three fruit.
        .node(
            "wall",
            Mix::new(
                Input::color([0.05, 0.035, 0.02]),
                Input::color([0.22, 0.15, 0.07]),
                Invert::new(ellipse([0.42, 0.62], [0.55, 0.45], 0.5)),
            ),
        )
        .node(
            "still_life",
            Mix::new(
                Mix::new(
                    Mix::new(
                        Mix::new(
                            Mix::new(
                                Mix::new(
                                    "wall",
                                    Input::color([0.16, 0.085, 0.04]),
                                    m(Step, 0.3, "cv"),
                                ),
                                shaded([0.56, 0.48, 0.35], 0.36, 0.11),
                                Invert::new(ellipse([0.36, 0.5], [0.11, 0.17], 0.08)),
                            ),
                            shaded([0.45, 0.05, 0.03], 0.6, 0.07),
                            Invert::new(ellipse([0.6, 0.36], [0.07, 0.07], 0.1)),
                        ),
                        shaded([0.58, 0.42, 0.07], 0.73, 0.06),
                        Invert::new(ellipse([0.73, 0.35], [0.06, 0.06], 0.1)),
                    ),
                    shaded([0.16, 0.26, 0.05], 0.5, 0.05),
                    Invert::new(ellipse([0.5, 0.33], [0.05, 0.05], 0.1)),
                ),
                Input::color([0.9, 0.86, 0.76]),
                m(
                    Max,
                    Invert::new(ellipse([0.33, 0.56], [0.015, 0.03], 0.3)),
                    Invert::new(ellipse([0.585, 0.39], [0.012, 0.012], 0.3)),
                ),
            ),
        )
        // The portrait: a dark figure against a lighter ground.
        .node(
            "portrait",
            Mix::new(
                Mix::new(
                    Mix::new(
                        Mix::new(
                            Input::color([0.07, 0.085, 0.07]),
                            Input::color([0.22, 0.23, 0.17]),
                            Invert::new(ellipse([0.5, 0.6], [0.45, 0.5], 0.6)),
                        ),
                        Input::color([0.03, 0.025, 0.02]),
                        Invert::new(ellipse([0.5, 0.0], [0.4, 0.36], 0.04)),
                    ),
                    Input::color([0.045, 0.032, 0.025]),
                    Invert::new(ellipse([0.5, 0.56], [0.13, 0.17], 0.04)),
                ),
                Input::color([0.68, 0.64, 0.56]),
                m(
                    Mul,
                    Invert::new(ellipse([0.5, 0.36], [0.13, 0.045], 0.1)),
                    ellipse([0.5, 0.385], [0.08, 0.035], 0.1),
                ),
            ),
        )
        // The flower piece: a bouquet over a vase on a ledge.
        .node(
            "petals",
            Colorize::new("blob_id").gradient(vec![
                (0.0, [0.05, 0.12, 0.035]),
                (0.3, [0.05, 0.12, 0.035]),
                (0.31, [0.55, 0.06, 0.05]),
                (0.55, [0.55, 0.06, 0.05]),
                (0.56, [0.74, 0.71, 0.63]),
                (0.75, [0.74, 0.71, 0.63]),
                (0.76, [0.70, 0.48, 0.07]),
                (1.0, [0.70, 0.48, 0.07]),
            ]),
        )
        .node(
            "flowers",
            Mix::new(
                Mix::new(
                    Mix::new(
                        Input::color([0.045, 0.045, 0.035]),
                        Input::color([0.12, 0.07, 0.04]),
                        m(Step, 0.18, "cv"),
                    ),
                    Input::color([0.18, 0.24, 0.30]),
                    Invert::new(ellipse([0.5, 0.3], [0.09, 0.13], 0.08)),
                ),
                "petals",
                m(
                    Mul,
                    Invert::new(ellipse([0.5, 0.64], [0.3, 0.26], 0.15)),
                    Invert::new(ramp("blob_d", 0.38, 0.5)),
                ),
            ),
        )
        .node(
            "painting",
            m(
                Add,
                m(
                    Add,
                    m(
                        Mul,
                        "landscape",
                        m(
                            Add,
                            m(Add, cell_is(0.0), cell_is(1.0)),
                            m(Add, cell_is(2.0), cell_is(7.0)),
                        ),
                    ),
                    m(Mul, "harbour", cell_is(3.0)),
                ),
                m(
                    Add,
                    m(Mul, "still_life", cell_is(4.0)),
                    m(
                        Add,
                        m(Mul, "portrait", cell_is(5.0)),
                        m(Mul, "flowers", cell_is(6.0)),
                    ),
                ),
            ),
        )
        .node(
            "brushed",
            m(
                Mul,
                "painting",
                m(Mul, remap("strokes", 0.88, 1.12), remap("dabs", 0.94, 1.06)),
            ),
        )
        .node(
            "crack_edge",
            Voronoi::new()
                .periods(64, 32)
                .jitter(0.9)
                .seed(1809)
                .output(VoronoiOutput::Edge),
        )
        .node(
            "cracks",
            m(
                Mul,
                Invert::new(ramp("crack_edge", 0.0, 0.03)),
                m(Add, 0.35, m(Mul, p("age"), 0.65)),
            ),
        )
        .node(
            "canvas_weave",
            Weave::new()
                .x(256)
                .y(256)
                .pattern(WeavePattern::Plain)
                .width(0.85)
                .seed(1811)
                .output(WeaveOutput::Height),
        )
        .node(
            "aged",
            m(
                Mul,
                m(
                    Mul,
                    "brushed",
                    Mix::new(
                        Input::color([1.0, 1.0, 1.0]),
                        Input::color([0.92, 0.80, 0.55]),
                        m(Mul, p("varnish"), 0.8),
                    ),
                ),
                Mix::new(1.0, 0.72, p("age")),
            ),
        )
        .node(
            "cracked",
            Mix::new("aged", m(Mul, "aged", 0.45), m(Mul, "cracks", 0.6)),
        )
        .node(
            "albedo",
            Mix::new(Input::color([0.09, 0.07, 0.045]), "cracked", "inner"),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                Mix::new(0.62, 0.24, p("varnish")),
                m(
                    Add,
                    m(Mul, "cracks", 0.12),
                    m(Mul, Invert::new("inner"), 0.25),
                ),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(
                    Add,
                    m(
                        Add,
                        m(Mul, "inner", 0.15),
                        m(Add, 0.3, m(Mul, m(Mul, "strokes", "inner"), 0.3)),
                    ),
                    m(Mul, "canvas_weave", 0.12),
                ),
                m(Mul, "cracks", 0.12),
            )),
        );
    finish_atlas(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("cracks", "cracks"),
        CANVAS_TILE,
        0.0008,
    )
}
