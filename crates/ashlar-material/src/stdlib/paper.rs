//! Paper and the covers round it: a book's page block and its binding.

use super::surfaces::{finish, m, p, remap};
use crate::{
    Channel, Input, MaterialGraph, MathOp, Param, PbrOutput, WeaveOutput, WeavePattern,
    nodes::{
        Clamp, Colorize, Decompose, Invert, Levels, Math, Mix, Noise, Uv, Voronoi, VoronoiOutput,
        Weave,
    },
};

/// `input` taken from `low..high` to `0..1`, clamped.
fn ramp(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).in_range(low, high)
}

/// The edges of a page block: leaves seen edge on (`library:paper-block`).
///
/// Leaves stack along `U` and run along `V`, so a block's fore-edge wants
/// `U` across the book's thickness and `V` up its height, which is how an
/// extrusion up the spine lays them. The striation is a noise stretched
/// along `V`, 256 cells across a ten-centimetre repeat, a leaf about every
/// 0.4 mm, with darker gaps where groups of leaves part.
///
/// `age` yellows the paper, most at the repeat's two `U` edges and in a few
/// broad patches: a family that lays one repeat across a block's thickness
/// gets outer leaves older than inner ones, as a shelf's dust leaves them.
/// `foxing` scatters small brown spots.
///
/// Extras: `yellowing` and `foxing`.
#[must_use]
pub fn paper_block() -> MaterialGraph {
    use MathOp::{Abs, Add, Mul, Pow, Sub};
    let spots = Voronoi::new().period(16).jitter(0.9).seed(405);
    let g = MaterialGraph::builder("library:paper-block")
        .param(Param::color("color", [0.80, 0.76, 0.66]))
        .param(Param::float("age", 0.6).range(0.0, 1.0))
        .param(Param::float("foxing", 0.4).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node(
            "leaves",
            Noise::perlin().periods(256, 4).octaves(1).seed(401),
        )
        .node(
            "groups",
            Noise::perlin().periods(64, 2).octaves(2).seed(402),
        )
        .node(
            "streak",
            m(Add, m(Mul, "leaves", 0.6), m(Mul, "groups", 0.4)),
        )
        .node("gaps", Invert::new(ramp("streak", 0.26, 0.46)))
        .node("dust", Noise::perlin().period(4).octaves(3).seed(403))
        // One at both U edges, zero in the middle: continuous across the seam.
        .node(
            "outer",
            Math::new(Pow, Math::unary(Abs, m(Sub, m(Mul, "u", 2.0), 1.0)), 3.0),
        )
        .node(
            "yellowing",
            Clamp::new(m(
                Mul,
                p("age"),
                m(
                    Add,
                    m(Mul, "outer", 0.85),
                    m(Mul, ramp("dust", 0.4, 0.8), 0.35),
                ),
            )),
        )
        .node("spot_d", spots.output(VoronoiOutput::Distance))
        .node("spot_id", spots.output(VoronoiOutput::Cell))
        .node(
            "foxing",
            m(
                Mul,
                m(
                    Mul,
                    m(MathOp::Step, "spot_id", 0.8),
                    Invert::new(ramp("spot_d", 0.04, 0.2)),
                ),
                p("foxing"),
            ),
        )
        .node(
            "paper",
            Mix::new(p("color"), Input::color([0.60, 0.47, 0.26]), "yellowing"),
        )
        .node(
            "lined",
            m(
                Mul,
                "paper",
                m(Mul, remap("streak", 0.8, 1.08), Mix::new(1.0, 0.5, "gaps")),
            ),
        )
        .node(
            "albedo",
            Mix::new(
                "lined",
                Input::color([0.36, 0.22, 0.10]),
                m(Mul, "foxing", 0.7),
            ),
        )
        .node("roughness", Clamp::new(remap("streak", 0.82, 0.9)))
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(Add, 0.5, m(Mul, "streak", 0.3)),
                m(Mul, "gaps", 0.25),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("yellowing", "yellowing")
            .extra("foxing", "foxing"),
        0.1,
        0.0006,
    )
}

/// The sixteen grounds of [`book_cloth`]'s atlas, linear RGB, by cell.
///
/// Cells 0 to 7 are cloth in madder, navy, bottle green, ochre, plum, black,
/// tan buckram and slate; 8 to 15 are leather: russet, blue, green and tan
/// calf, then four browns and a grey-black. They are the dull, dark colours
/// of a shelf of old books, none brighter than the tan. Any two differ by at
/// least 9 in CIELAB, so no two covers on a shelf read as one colour.
pub const BOOK_CLOTH_GROUNDS: [[f32; 3]; 16] = [
    [0.16, 0.026, 0.03],
    [0.025, 0.04, 0.11],
    [0.035, 0.10, 0.06],
    [0.27, 0.15, 0.035],
    [0.085, 0.016, 0.045],
    [0.032, 0.032, 0.035],
    [0.30, 0.21, 0.12],
    [0.09, 0.115, 0.14],
    [0.15, 0.05, 0.022],
    [0.04, 0.05, 0.085],
    [0.022, 0.055, 0.03],
    [0.21, 0.10, 0.035],
    [0.06, 0.014, 0.012],
    [0.08, 0.045, 0.022],
    [0.14, 0.085, 0.05],
    [0.09, 0.082, 0.078],
];

/// Cells across and up [`book_cloth`]'s atlas.
pub const BOOK_CLOTH_CELLS: u32 = 4;

/// Book covers, sixteen to an atlas (`library:book-cloth`).
///
/// The repeat is a metre split four by four. Cell `i` is column `i % 4` and
/// row `i / 4`, counted from the UV origin, so a family maps a whole cover
/// into it with a `uv_scale` of a quarter over the cover's developed size and
/// a `uv_offset` of `[(i % 4) / 4, (i / 4) / 4]`. Inside a cell `U` runs
/// across the developed cover, back board, spine, front board, with the
/// spine on the cell's middle, and `V` runs up it.
///
/// Every cell has its own ground ([`BOOK_CLOTH_GROUNDS`]) and one of four
/// spine layouts, in turn along each row and shifted one a row: none, two
/// raised blind bands, gilt rules, and a red label block between gilt rules.
/// The spine decoration takes the middle quarter of the cell's width, the
/// widest spine a family makes; on a thin book it runs a little onto the
/// boards, as a quarter binding's tooling does. Each board has a blind-tooled
/// frame six hundredths in from the cell's edge, and `wear` rubs the cell's
/// corners and edges through to a grey-brown board.
///
/// `leather` is the share of cells, counted from the last, whose ground is a
/// pebbled hide rather than a cloth: a half by default, so cells 8 to 15.
///
/// At a 512 bake a cell is 128 texels, a texel about two millimetres of a
/// quarto's cover. The cloth is a plain weave of two texels a thread, the
/// coarsest thing that still reads as cloth and not as sacking, and the hide
/// a grain of four-texel pebbles: both are drawn into the height at a third
/// of a millimetre and into the roughness, because a cover with a flat
/// normal and one roughness reads as moulded plastic at a metre. A cloth
/// spine is sunned paler than its boards; a hide's rubbed edges go darker
/// and glossier where a cloth's rub through to the board.
///
/// Extras: `gilt`, `cell` (the index over sixteen, at a cell's middle).
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn book_cloth() -> MaterialGraph {
    use MathOp::{Abs, Add, Floor, Fract, Max, Min, Mul, Step, Sub};
    let cells = 16.0;
    let across = 4.0;
    let mut stops = Vec::with_capacity(16);
    for (index, ground) in BOOK_CLOTH_GROUNDS.iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "an index under sixteen")]
        let at = (index as f32 + 0.5) / cells;
        stops.push((at, *ground));
    }
    // A line `width` wide at `at` across a local coordinate, softened over a
    // texel of the bake.
    let rule = |along: &str, at: f32, width: f32| {
        Invert::new(ramp(
            Math::unary(Abs, m(Sub, along, at)),
            width * 0.5,
            width * 0.5 + 0.004,
        ))
    };
    let cloth = Weave::new()
        .x(256)
        .y(256)
        .width(0.82)
        .pattern(WeavePattern::Plain)
        .seed(423);
    // One where the layout index is exactly `k`.
    let layout_is = |k: f32| Clamp::new(m(Sub, 1.0, Math::unary(Abs, m(Sub, "layout", k))));
    let g = MaterialGraph::builder("library:book-cloth")
        .param(Param::float("leather", 0.5).range(0.0, 1.0))
        .param(Param::float("wear", 0.5).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("column", Math::unary(Floor, m(Mul, "u", across)))
        .node("row", Math::unary(Floor, m(Mul, "v", across)))
        .node("lu", Math::unary(Fract, m(Mul, "u", across)))
        .node("lv", Math::unary(Fract, m(Mul, "v", across)))
        .node("index", m(Add, "column", m(Mul, "row", across)))
        .node("cell", m(MathOp::Div, m(Add, "index", 0.5), cells))
        .node("ground", Colorize::new("cell").gradient(stops))
        .node(
            "is_leather",
            m(Step, "index", m(Mul, Invert::new(p("leather")), cells)),
        )
        .node(
            "layout",
            m(
                Mul,
                Math::unary(Fract, m(Mul, m(Add, "column", "row"), 0.25)),
                across,
            ),
        )
        .node(
            "spine",
            Invert::new(ramp(Math::unary(Abs, m(Sub, "lu", 0.5)), 0.12, 0.125)),
        )
        .node(
            "raised",
            m(
                Mul,
                m(Mul, "spine", layout_is(1.0)),
                m(Max, rule("lv", 0.35, 0.03), rule("lv", 0.65, 0.03)),
            ),
        )
        .node(
            "label",
            m(
                Mul,
                layout_is(3.0),
                m(
                    Mul,
                    Invert::new(ramp(Math::unary(Abs, m(Sub, "lu", 0.5)), 0.085, 0.09)),
                    Invert::new(ramp(Math::unary(Abs, m(Sub, "lv", 0.68)), 0.055, 0.06)),
                ),
            ),
        )
        .node(
            "gilt_rules",
            m(
                Mul,
                layout_is(2.0),
                m(
                    Max,
                    m(Max, rule("lv", 0.13, 0.012), rule("lv", 0.18, 0.012)),
                    m(Max, rule("lv", 0.82, 0.012), rule("lv", 0.87, 0.012)),
                ),
            ),
        )
        .node(
            "label_rules",
            m(
                Mul,
                layout_is(3.0),
                m(Max, rule("lv", 0.595, 0.02), rule("lv", 0.765, 0.02)),
            ),
        )
        .node(
            "gilt",
            m(
                Mul,
                "spine",
                Clamp::new(m(Add, "gilt_rules", "label_rules")),
            ),
        )
        // The boards' blind-tooled frame, kept off the spine.
        .node(
            "frame_d",
            m(
                Min,
                m(
                    Min,
                    Math::unary(Abs, m(Sub, "lu", 0.06)),
                    Math::unary(Abs, m(Sub, "lu", 0.94)),
                ),
                m(
                    Min,
                    Math::unary(Abs, m(Sub, "lv", 0.06)),
                    Math::unary(Abs, m(Sub, "lv", 0.94)),
                ),
            ),
        )
        .node(
            "inside_frame",
            m(
                Step,
                0.445,
                m(
                    Max,
                    Math::unary(Abs, m(Sub, "lu", 0.5)),
                    Math::unary(Abs, m(Sub, "lv", 0.5)),
                ),
            ),
        )
        .node(
            "frame",
            m(
                Mul,
                m(
                    Mul,
                    Invert::new(ramp("frame_d", 0.002, 0.006)),
                    "inside_frame",
                ),
                Invert::new("spine"),
            ),
        )
        // Rubbed corners and edges: the distance to the cell's nearest
        // corner and edge, broken by a noise.
        .node("edge_u", m(Min, "lu", m(Sub, 1.0, "lu")))
        .node("edge_v", m(Min, "lv", m(Sub, 1.0, "lv")))
        .node(
            "corner_d",
            Math::unary(
                MathOp::Sqrt,
                m(Add, m(Mul, "edge_u", "edge_u"), m(Mul, "edge_v", "edge_v")),
            ),
        )
        .node("scuff", Noise::perlin().period(64).octaves(2).seed(421))
        .node(
            "worn",
            Clamp::new(m(
                Mul,
                m(Mul, p("wear"), ramp("scuff", 0.3, 0.7)),
                m(
                    Add,
                    Invert::new(ramp("corner_d", 0.01, 0.05)),
                    m(
                        Mul,
                        Invert::new(ramp(m(Min, "edge_u", "edge_v"), 0.0, 0.012)),
                        0.5,
                    ),
                ),
            )),
        )
        // A plain weave, two texels a thread at a 512 bake, and each thread its
        // own shade.
        .node("weave", cloth.output(WeaveOutput::Height))
        .node("thread", cloth.output(WeaveOutput::Id))
        .node(
            "pebbles",
            Voronoi::new()
                .period(128)
                .jitter(0.9)
                .seed(425)
                .output(VoronoiOutput::Edge),
        )
        // One on a pebble's crown, zero in the crease round it.
        .node("pebble", ramp("pebbles", 0.0, 0.22))
        .node("mottle", Noise::perlin().period(16).octaves(3).seed(427))
        .node("relief", Mix::new("weave", "pebble", "is_leather"))
        .node(
            "grain",
            Mix::new(
                m(Mul, remap("weave", 0.74, 1.08), remap("thread", 0.9, 1.1)),
                remap("pebble", 0.62, 1.06),
                "is_leather",
            ),
        )
        // A cloth spine faces the room and fades; a hide's does not.
        .node(
            "sunned",
            Mix::new(1.0, 1.22, m(Mul, "spine", Invert::new("is_leather"))),
        )
        .node(
            "covered",
            m(
                Mul,
                m(Mul, m(Mul, "ground", "grain"), "sunned"),
                m(
                    Mul,
                    Mix::new(
                        remap("mottle", 0.86, 1.12),
                        remap("mottle", 0.7, 1.2),
                        "is_leather",
                    ),
                    Mix::new(1.0, 0.7, "frame"),
                ),
            ),
        )
        .node(
            "banded",
            Mix::new("covered", m(Mul, "covered", 1.12), "raised"),
        )
        .node(
            "labelled",
            Mix::new(
                "banded",
                m(
                    Mul,
                    Input::color([0.16, 0.02, 0.015]),
                    remap("mottle", 0.88, 1.1),
                ),
                "label",
            ),
        )
        .node(
            "gilded",
            Mix::new("labelled", Input::color([0.84, 0.6, 0.22]), "gilt"),
        )
        // Rubbed, a cloth shows its grey board and a hide goes dark with
        // handling.
        .node(
            "rubbed",
            Mix::new(
                Input::color([0.30, 0.27, 0.22]),
                m(Mul, "gilded", 0.45),
                "is_leather",
            ),
        )
        .node(
            "albedo",
            Mix::new(
                "gilded",
                "rubbed",
                m(Mul, "worn", Mix::new(0.4, 0.6, "is_leather")),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                Mix::new(
                    Mix::new(
                        remap("weave", 0.97, 0.84),
                        remap("pebble", 0.7, 0.46),
                        "is_leather",
                    ),
                    0.34,
                    "gilt",
                ),
                m(Mul, "worn", Mix::new(0.06, -0.2, "is_leather")),
            )),
        )
        .node("metallic", m(Mul, "gilt", 0.6))
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(
                    Add,
                    m(Add, 0.3, m(Mul, "relief", 0.2)),
                    m(Add, m(Mul, "raised", 0.3), m(Mul, "label", 0.03)),
                ),
                m(Add, m(Mul, "frame", 0.15), m(Mul, "gilt", 0.04)),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic("metallic")
            .extra("gilt", "gilt")
            .extra("cell", "cell"),
        1.0,
        0.003,
    )
}
