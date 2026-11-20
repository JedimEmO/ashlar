//! Boards share one partition and one timber substance, with an optional coat.
//!
//! The board lattice lays courses of boards with random butt joints and hands
//! each board its own coordinate frame. The timber substance draws the grain
//! in that frame, as a log cut by a plane: every board has its own pith, depth
//! and taper, so ring lines run along the board, arch into cathedrals where
//! the cut crosses them and bend round knots, and no two boards agree.
use super::surfaces::{finish, m, p, remap};
use crate::MaterialGraphBuilder;
use crate::{
    Channel, Input, MaterialGraph, MathOp, Param, ParamValue, PbrOutput, SurfaceOutput,
    nodes::{
        Clamp, Decompose, GraphInput, Invert, Levels, Math, Mix, Noise, OcclusionFromHeight,
        Scratches, Subgraph, Uv, Voronoi, VoronoiOutput,
    },
};

/// The layout fields a board material reads.
const FIELDS: [&str; 8] = [
    "unit_id",
    "mask",
    "edge_distance",
    "joint_depth",
    "local_u",
    "local_v",
    "length",
    "end_mask",
];

fn fields() -> [SurfaceOutput; 8] {
    FIELDS.map(|s| SurfaceOutput::Extra(s.into()))
}

/// The timber channels and the grain fields a board material reads.
fn grain() -> [SurfaceOutput; 8] {
    [
        SurfaceOutput::BaseColor,
        SurfaceOutput::Roughness,
        SurfaceOutput::Metallic,
        SurfaceOutput::Height,
        SurfaceOutput::Extra("knots".into()),
        SurfaceOutput::Extra("knot_rims".into()),
        SurfaceOutput::Extra("late".into()),
        SurfaceOutput::Extra("fibre".into()),
    ]
}

/// Timber in the frame of the board the layout named `layout` drew.
fn timber_on_boards(layout: &str) -> Subgraph {
    Subgraph::new("substances:timber")
        .input("unit_id", format!("{layout}.unit_id"))
        .input("local_u", format!("{layout}.local_u"))
        .input("local_v", format!("{layout}.local_v"))
        .input("length", format!("{layout}.length"))
}

/// A fresh value in `0..1` from a stable one, by the lattice's sine hash.
fn hash(x: impl Into<Input>, scale: f32, bias: f32) -> Math {
    Math::unary(
        MathOp::Fract,
        m(
            MathOp::Mul,
            Math::unary(MathOp::Sin, m(MathOp::Add, m(MathOp::Mul, x, scale), bias)),
            4375.31,
        ),
    )
}

fn ramp(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).in_range(low, high)
}

/// Courses of boards with random butt joints, eight courses over a 1.3 m repeat.
///
/// Every course is cut twice across the repeat, at a place and a split hashed
/// from the course, so boards run from 0.3 to 0.7 of the repeat when `split` is
/// one; a course is one board with a single butt joint when it is zero. Joints
/// close at the repeat seam because the cut positions are taken modulo one.
///
/// Extras: `unit_id` per board; `local_u` along the board and `local_v`
/// across it, both `0..1`; `length`, the board's length in UV; `mask`, the
/// board face inside its joints and bevel; `end_mask`, the same for the butt
/// joints alone, for a lapped course whose long edges are not joints;
/// `edge_distance` in UV and `joint_depth`, the complement of `mask`.
#[must_use]
pub fn board_lattice() -> MaterialGraph {
    use MathOp::{Add, Div, Floor, Fract, Min, Mul, Step, Sub};
    MaterialGraph::builder("layouts:board-lattice")
        .param(Param::int("rows", 8).range(1.0, 64.0))
        .param(Param::float("split", 1.0).range(0.0, 1.0))
        .param(Param::float("joint_width", 0.0012).range(0.0, 0.03))
        .param(Param::float("bevel", 0.0008).range(0.0002, 0.01))
        .param(Param::float("irregularity", 0.3).range(0.0, 1.0))
        .node(
            "rows",
            Math::unary(Floor, Clamp::new(p("rows")).range(1.0, 64.0)),
        )
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("row", m(Mul, "v", "rows"))
        .node("row_id", Math::unary(Floor, "row"))
        .node("local_v", Math::unary(Fract, "row"))
        .node("shift", hash("row_id", 0.1731, 0.391))
        // One board a course when `split` is zero, otherwise a cut between
        // three and seven tenths of the course.
        .node(
            "cut",
            Mix::new(
                1.0,
                m(Add, 0.3, m(Mul, hash("row_id", 0.7131, 0.113), 0.4)),
                Clamp::new(p("split")),
            ),
        )
        .node("along", Math::unary(Fract, m(Sub, "u", "shift")))
        .node("second", Math::new(Step, "along", "cut"))
        .node("length", Mix::new("cut", m(Sub, 1.0, "cut"), "second"))
        .node("from_start", m(Sub, "along", m(Mul, "second", "cut")))
        .node("local_u", m(Div, "from_start", "length"))
        .node("du", m(Min, "from_start", m(Sub, "length", "from_start")))
        .node(
            "dv",
            m(Div, m(Min, "local_v", Invert::new("local_v")), "rows"),
        )
        .node("edge_distance", m(Min, "du", "dv"))
        .node(
            "unit_id",
            hash(m(Add, m(Mul, "row_id", 2.0), "second"), 0.3713, 0.2271),
        )
        .node("edge_grain", Noise::perlin().period(128).seed(71))
        .node(
            "chips",
            m(
                Mul,
                p("irregularity"),
                m(
                    Add,
                    Levels::new("edge_grain").out_range(0.0, 0.0008),
                    m(Mul, "unit_id", 0.0004),
                ),
            ),
        )
        .node("gap", m(Add, m(Mul, p("joint_width"), 0.5), "chips"))
        .node(
            "mask",
            Clamp::new(m(Div, m(Sub, "edge_distance", "gap"), p("bevel"))),
        )
        .node(
            "end_mask",
            Clamp::new(m(Div, m(Sub, "du", "gap"), p("bevel"))),
        )
        .node("joint_depth", Invert::new("mask"))
        .output(
            FIELDS
                .iter()
                .fold(PbrOutput::new(), |out, name| out.extra(*name, *name)),
        )
        .into_graph()
}

/// A knot slot's frame: its offset from the board point in metres, along the
/// board (`kx_{slot}`) and across it (`ky_{slot}`), and the oval distance
/// (`knot_{slot}`), drawn out along the board as a flat-sawn knot is. The
/// centre is hashed from the board and the slot's salt.
fn knot_slot(g: MaterialGraphBuilder, slot: &str, salt: f32, bias: f32) -> MaterialGraphBuilder {
    use MathOp::{Add, Div, Mul, Sqrt, Sub};
    let centre_u = m(Add, 0.1, m(Mul, hash("unit", salt, bias), 0.8));
    let centre_v = m(
        Add,
        0.18,
        m(Mul, hash("unit", salt * 1.37, bias + 0.21), 0.64),
    );
    let kx = format!("kx_{slot}");
    let ky = format!("ky_{slot}");
    g.node(&kx, m(Mul, m(Sub, "lu", centre_u), "board_len"))
        .node(&ky, m(Mul, m(Sub, "lv", centre_v), p("board_width")))
        .node(
            format!("knot_{slot}"),
            Math::unary(
                Sqrt,
                m(
                    Add,
                    m(Mul, m(Div, &kx, 2.1), m(Div, &kx, 2.1)),
                    m(Mul, &ky, &ky),
                ),
            ),
        )
}

/// Timber cut from a log: per-board rings, cathedrals, knots, pores and fibre.
///
/// The board frame comes from the caller's layout: `local_u` along the board,
/// `local_v` across it and `length` in UV. The rings are the distance from a
/// per-board pith, whose offset, depth and taper are hashed from `unit_id`, so
/// a board near the pith shows cathedral arches and one far from it straight
/// lines. Three scales of noise bend that distance and a fourth moves the
/// ring phase, so rings wander, pinch together and spread; the late-wood
/// contrast fades in and out along the board and breaks into streaks. Three
/// knot slots a board — a large knot, a small one and a pin knot — bend the
/// rings round an oval core with a dark rim, and a large knot may carry a
/// check along the grain. Height is in the 20 mm range: late wood stands
/// proud of the early by a quarter millimetre, as on a brushed board.
///
/// Fine streaks are laid no finer than 256 cells across the repeat, so a
/// 512 bake still has two texels a cell and does not alias them into dashes.
///
/// Extras: `knots` (the knot cores), `knot_rims` (the dark ring round
/// them), `late` (the late-wood field) and `fibre` (the fine along-grain
/// streaking).
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn timber() -> MaterialGraph {
    use MathOp::{Abs, Add, Div, Exp2, Fract, Mul, Pow, Sin, Sqrt, Step, Sub};
    let g = MaterialGraph::builder("substances:timber")
        .param(Param::float("repeat", 1.3).range(0.1, 8.0))
        .param(Param::float("board_width", 0.1625).range(0.02, 1.0))
        .param(Param::color("early_color", [0.2, 0.1, 0.027]))
        .param(Param::color("late_color", [0.066, 0.028, 0.0075]))
        .param(Param::color("knot_color", [0.024, 0.01, 0.003]))
        .param(Param::float("knots", 0.75).range(0.0, 1.0))
        .param(Param::float("tone", 0.4).range(0.0, 0.5))
        .node("unit", GraphInput::float("unit_id", 0.5))
        .node("lu", GraphInput::float("local_u", 0.5))
        .node("lv", GraphInput::float("local_v", 0.5))
        .node("len", GraphInput::float("length", 0.5))
        // The board frame in metres.
        .node("board_len", m(Mul, "len", p("repeat")))
        .node("x", m(Mul, "lu", "board_len"))
        .node("y", m(Mul, m(Sub, "lv", 0.5), p("board_width")))
        // The log: where its pith runs relative to this board.
        .node(
            "pith_y",
            m(Mul, m(Sub, hash("unit", 17.13, 0.31), 0.5), 0.4),
        )
        .node(
            "pith_z",
            m(Add, 0.045, m(Mul, hash("unit", 29.71, 0.57), 0.16)),
        )
        .node("taper", m(Mul, m(Sub, hash("unit", 41.37, 0.19), 0.5), 0.1))
        .node(
            "spacing",
            m(Add, 0.0026, m(Mul, hash("unit", 53.19, 0.77), 0.0028)),
        )
        // The rings wander at three scales: the log's sweep, a mid-scale
        // lean, and a wobble a few centimetres long.
        .node(
            "wander",
            Noise::perlin()
                .periods(4, 16)
                .octaves(3)
                .persistence(0.55)
                .seed(611),
        )
        .node("lean", Noise::perlin().periods(8, 32).octaves(2).seed(612))
        .node(
            "wiggle",
            Noise::perlin().periods(16, 64).octaves(2).seed(613),
        )
        .node(
            "across",
            m(
                Add,
                m(Sub, "y", "pith_y"),
                m(
                    Add,
                    m(Mul, m(Sub, "wander", 0.5), 0.014),
                    m(
                        Add,
                        m(Mul, m(Sub, "lean", 0.5), 0.0035),
                        m(Mul, m(Sub, "wiggle", 0.5), 0.0012),
                    ),
                ),
            ),
        )
        .node(
            "depth",
            m(Add, "pith_z", m(Mul, "taper", m(Sub, "x", 0.35))),
        )
        .node(
            "radius",
            Math::unary(
                Sqrt,
                m(Add, m(Mul, "across", "across"), m(Mul, "depth", "depth")),
            ),
        );
    let g = knot_slot(g, "a", 61.3, 0.41);
    let g = knot_slot(g, "b", 83.9, 0.67);
    let g = knot_slot(g, "c", 37.1, 0.29);
    let g = g
        // A large knot at `knots` odds, a small one at half, and a pin knot
        // at most boards.
        .node(
            "present_a",
            Math::new(Step, p("knots"), hash("unit", 71.9, 0.23)),
        )
        .node(
            "present_b",
            Math::new(Step, m(Mul, p("knots"), 0.6), hash("unit", 97.3, 0.83)),
        )
        .node(
            "present_c",
            Math::new(Step, m(Mul, p("knots"), 1.1), hash("unit", 23.9, 0.61)),
        )
        .node(
            "size_a",
            m(Add, 0.006, m(Mul, hash("unit", 13.7, 0.5), 0.009)),
        )
        .node(
            "size_b",
            m(Add, 0.0035, m(Mul, hash("unit", 19.3, 0.9), 0.0035)),
        )
        .node(
            "size_c",
            m(Add, 0.0012, m(Mul, hash("unit", 11.3, 0.4), 0.0012)),
        )
        .node("rel_a", m(Div, "knot_a", "size_a"))
        .node("rel_b", m(Div, "knot_b", "size_b"))
        .node("rel_c", m(Div, "knot_c", "size_c"))
        // The grain bends round a knot: a bump in the ring radius a few knot
        // radii wide and tall enough to close the rings on themselves.
        .node(
            "halo_a",
            m(
                Mul,
                "present_a",
                Math::unary(Exp2, m(Mul, m(Mul, "rel_a", "rel_a"), -0.22)),
            ),
        )
        .node(
            "halo_b",
            m(
                Mul,
                "present_b",
                Math::unary(Exp2, m(Mul, m(Mul, "rel_b", "rel_b"), -0.22)),
            ),
        )
        .node(
            "halo_c",
            m(
                Mul,
                "present_c",
                Math::unary(Exp2, m(Mul, m(Mul, "rel_c", "rel_c"), -0.3)),
            ),
        )
        .node(
            "swirl",
            m(
                Add,
                m(
                    Add,
                    m(Mul, "halo_a", m(Mul, "size_a", 1.4)),
                    m(Mul, "halo_b", m(Mul, "size_b", 1.4)),
                ),
                m(Mul, "halo_c", m(Mul, "size_c", 1.2)),
            ),
        )
        // Rings pinch and spread: a noise in the phase itself moves a line
        // up to a ring either way, so neighbours crowd and part.
        .node("pinch", Noise::perlin().periods(8, 32).octaves(2).seed(617))
        .node(
            "phase",
            m(
                Add,
                m(Div, m(Add, "radius", "swirl"), "spacing"),
                m(
                    Add,
                    m(
                        Add,
                        m(Mul, hash("unit", 7.77, 0.13), 9.0),
                        m(Mul, m(Sub, "pinch", 0.5), 2.4),
                    ),
                    // Uneven growth: some years wide, some narrow.
                    m(
                        Mul,
                        Math::unary(Sin, m(Div, "radius", m(Mul, "spacing", 5.3))),
                        0.3,
                    ),
                ),
            ),
        )
        .node("ring", Math::unary(Fract, "phase"))
        // Early wood darkens gradually into the late band, which falls off
        // over an eighth of the ring: a soft edge rather than a ruled one.
        .node(
            "late_band",
            m(
                Mul,
                Math::new(Pow, ramp("ring", 0.5, 0.86), 1.6),
                Invert::new(ramp("ring", 0.88, 1.0)),
            ),
        )
        // The figure fades in and out along the board, and a line breaks into
        // streaks rather than running ruled from end to end.
        .node("fade", Noise::perlin().periods(4, 16).octaves(2).seed(621))
        .node(
            "breakup",
            Noise::perlin().periods(16, 128).octaves(2).seed(623),
        )
        .node(
            "contrast",
            m(
                Mul,
                remap(ramp("fade", 0.25, 0.75), 0.35, 1.0),
                remap(ramp("breakup", 0.25, 0.7), 0.45, 1.0),
            ),
        )
        .node("late", m(Mul, "late_band", "contrast"))
        .node(
            "core_a",
            m(Mul, "present_a", Invert::new(ramp("rel_a", 0.75, 1.0))),
        )
        .node(
            "core_b",
            m(Mul, "present_b", Invert::new(ramp("rel_b", 0.75, 1.0))),
        )
        .node(
            "core_c",
            m(Mul, "present_c", Invert::new(ramp("rel_c", 0.6, 1.0))),
        )
        .node(
            "rim_a",
            m(
                Mul,
                "present_a",
                m(
                    Mul,
                    ramp("rel_a", 0.55, 0.9),
                    Invert::new(ramp("rel_a", 1.0, 1.35)),
                ),
            ),
        )
        .node(
            "rim_b",
            m(
                Mul,
                "present_b",
                m(
                    Mul,
                    ramp("rel_b", 0.55, 0.9),
                    Invert::new(ramp("rel_b", 1.0, 1.35)),
                ),
            ),
        )
        // A check: a hairline split along the grain out of a large knot, on
        // about half of them.
        .node(
            "check",
            m(
                Mul,
                m(
                    Mul,
                    "present_a",
                    Math::new(Step, 0.5, hash("unit", 44.1, 0.37)),
                ),
                m(
                    Mul,
                    Invert::new(ramp(Math::unary(Abs, "ky_a"), 0.0002, 0.0007)),
                    m(
                        Mul,
                        Invert::new(Clamp::new(m(
                            Div,
                            m(Sub, Math::unary(Abs, "kx_a"), m(Mul, "size_a", 1.5)),
                            m(Mul, "size_a", 3.5),
                        ))),
                        ramp("rel_a", 0.9, 1.3),
                    ),
                ),
            ),
        )
        .node(
            "core",
            Clamp::new(m(Add, m(Add, "core_a", "core_b"), "core_c")),
        )
        .node("rim", Clamp::new(m(Add, "rim_a", "rim_b")))
        .node(
            "halo",
            Clamp::new(m(Add, m(Add, "halo_a", "halo_b"), "halo_c")),
        )
        // Fine streaks along the grain and open pores, no finer than 256
        // cells so a 512 bake still resolves them.
        .node(
            "fibre_noise",
            Noise::perlin().periods(32, 128).octaves(2).seed(619),
        )
        .node("fibre", ramp("fibre_noise", 0.2, 0.8))
        .node("tracheid", Noise::perlin().periods(64, 256).seed(627))
        .node("pore_noise", Noise::perlin().periods(64, 256).seed(631))
        .node("pores", ramp("pore_noise", 0.8, 0.92))
        .node(
            "mottle",
            Noise::perlin().periods(4, 32).octaves(3).seed(641),
        )
        // Per-board tone and hue: some boards much lighter or darker, a few
        // orange.
        .node(
            "board_tone",
            m(
                Add,
                1.0,
                m(
                    Mul,
                    m(Sub, hash("unit", 3.17, 0.71), 0.5),
                    m(Mul, p("tone"), 2.0),
                ),
            ),
        )
        .node("orange", hash("unit", 5.31, 0.37))
        .node(
            "board_hue",
            Mix::new(
                [1.0, 1.0, 1.0],
                [1.12, 1.0, 0.66],
                m(Mul, "orange", "orange"),
            ),
        )
        .node(
            "grain_color",
            Mix::new(p("early_color"), p("late_color"), "late"),
        )
        .node(
            "toned",
            m(
                Mul,
                m(Mul, "grain_color", m(Mul, "board_tone", "board_hue")),
                m(
                    Mul,
                    remap("mottle", 0.8, 1.15),
                    m(
                        Mul,
                        remap("fibre", 0.86, 1.08),
                        remap("tracheid", 0.93, 1.05),
                    ),
                ),
            ),
        )
        .node(
            "knotted",
            m(Mul, "toned", Invert::new(m(Mul, "halo", 0.18))),
        )
        .node(
            "rimmed",
            Mix::new("knotted", p("knot_color"), m(Mul, "rim", 0.85)),
        )
        .node(
            "cored",
            Mix::new("rimmed", m(Mul, p("late_color"), 0.7), m(Mul, "core", 0.92)),
        )
        .node(
            "checked",
            Mix::new("cored", p("knot_color"), m(Mul, "check", 0.9)),
        )
        .node(
            "color",
            Mix::new(
                "checked",
                m(Mul, p("late_color"), 0.5),
                m(Mul, "pores", 0.35),
            ),
        )
        .node(
            "height",
            m(
                Sub,
                m(
                    Add,
                    m(Add, 0.5, m(Mul, "late", 0.012)),
                    m(
                        Add,
                        m(Mul, m(Add, "fibre", "tracheid"), 0.003),
                        m(Mul, "core", 0.006),
                    ),
                ),
                m(
                    Add,
                    m(Add, m(Mul, "pores", 0.006), m(Mul, "rim", 0.004)),
                    m(Mul, "check", 0.03),
                ),
            ),
        )
        .node(
            "roughness",
            m(
                Add,
                m(Sub, 0.66, m(Mul, "late", 0.06)),
                m(
                    Add,
                    m(Sub, m(Mul, "pores", 0.12), m(Mul, "core", 0.08)),
                    m(Mul, "check", 0.2),
                ),
            ),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("color")
            .roughness("roughness")
            .metallic(0.0)
            .extra("knots", "core")
            .extra("knot_rims", "rim")
            .extra("late", "late")
            .extra("fibre", "fibre"),
        1.3,
        0.02,
    )
}

/// Varnished pine boards in random lengths with narrow dark joints.
///
/// Boards darken toward their edges where grime has worked in, are face
/// nailed near both ends, and carry a fine dent and scratch texture in the
/// roughness under broad worn traffic lanes.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn wood_floor() -> MaterialGraph {
    use MathOp::{Abs, Add, Min, Mul, Sqrt, Step, Sub};
    let g = MaterialGraph::builder("library:wood-floor")
        .param(Param::float("varnish", 0.8).range(0.0, 1.0))
        .param(Param::float("wear", 0.5).range(0.0, 1.0))
        .layer("layout", Subgraph::new("layouts:board-lattice"), &fields())
        .layer("timber", timber_on_boards("layout"), &grain())
        // A board is not quite flat: a little cupping across it and a
        // per-board setting, each a fraction of a millimetre.
        .node(
            "cup",
            m(
                Mul,
                m(
                    Mul,
                    m(Sub, "layout.local_v", 0.5),
                    m(Sub, "layout.local_v", 0.5),
                ),
                -0.04,
            ),
        )
        // Face nails, two a board end, 22 mm in from the end and 45 mm either
        // side of the centre line, on four boards in five.
        .node("board_m", m(Mul, "layout.length", 1.3))
        .node("along_m", m(Mul, "layout.local_u", "board_m"))
        .node("from_end", m(Min, "along_m", m(Sub, "board_m", "along_m")))
        .node(
            "nail_y",
            m(
                Sub,
                Math::unary(Abs, m(Mul, m(Sub, "layout.local_v", 0.5), 0.1625)),
                0.045,
            ),
        )
        .node("nail_x", m(Sub, "from_end", 0.022))
        .node(
            "nail_d",
            Math::unary(
                Sqrt,
                m(Add, m(Mul, "nail_x", "nail_x"), m(Mul, "nail_y", "nail_y")),
            ),
        )
        .node(
            "nailed",
            Math::new(Step, 0.8, hash("layout.unit_id", 9.13, 0.47)),
        )
        .node(
            "nail",
            m(
                Mul,
                Invert::new("nailed"),
                Invert::new(ramp("nail_d", 0.0011, 0.0017)),
            ),
        )
        .node(
            "nail_stain",
            m(
                Mul,
                Invert::new("nailed"),
                Invert::new(ramp("nail_d", 0.0015, 0.0045)),
            ),
        )
        // Small dents from dropped things, which dull the varnish and dip
        // the face a fraction of a millimetre.
        .node(
            "dent_noise",
            Noise::perlin().periods(64, 64).octaves(2).seed(667),
        )
        .node("dents", m(Mul, p("wear"), ramp("dent_noise", 0.66, 0.74)))
        .node(
            "face",
            m(
                Sub,
                m(
                    Add,
                    m(Add, 0.62, "cup"),
                    m(
                        Add,
                        m(Sub, "timber.height", 0.5),
                        remap("layout.unit_id", -0.012, 0.012),
                    ),
                ),
                m(Add, m(Mul, "nail", 0.03), m(Mul, "dents", 0.006)),
            ),
        )
        .node("dust", Noise::value().periods(64, 256).octaves(2).seed(653))
        .node("joint_height", m(Add, 0.28, m(Mul, "dust", 0.08)))
        .node("height", Mix::new("joint_height", "face", "layout.mask"))
        // Foot traffic: broad worn lanes where the varnish has dulled, and
        // scuffs and fine scratches across them.
        .node(
            "traffic",
            Noise::perlin().periods(2, 4).octaves(3).seed(659),
        )
        .node(
            "worn",
            Clamp::new(m(Mul, p("wear"), ramp("traffic", 0.35, 0.8))),
        )
        .node(
            "scuffs",
            Scratches::new()
                .count(96)
                .length(0.08)
                .width(0.0007)
                .angle(0.0)
                .angle_spread(40.0)
                .seed(661),
        )
        .node(
            "fine_scratches",
            Scratches::new()
                .count(256)
                .length(0.025)
                .width(0.0004)
                .angle(0.0)
                .angle_spread(180.0)
                .seed(663),
        )
        .node("scuffed", m(Mul, "scuffs", m(Mul, p("wear"), 0.8)))
        .node(
            "joint_color",
            Mix::new(
                [0.012, 0.007, 0.003],
                [0.045, 0.04, 0.034],
                ramp("dust", 0.6, 0.92),
            ),
        )
        // Grime worked in toward every board edge: darker brown within the
        // last centimetre and a half.
        .node(
            "edge_grime",
            remap(
                ramp(m(Mul, "layout.edge_distance", 1.3), 0.0, 0.016),
                0.6,
                1.0,
            ),
        )
        .node(
            "face_color",
            m(
                Mul,
                "timber.base_color",
                m(
                    Mul,
                    "edge_grime",
                    m(
                        Add,
                        1.0,
                        m(Add, m(Mul, "worn", 0.1), m(Mul, "scuffed", 0.25)),
                    ),
                ),
            ),
        )
        .node(
            "stained",
            m(Mul, "face_color", Invert::new(m(Mul, "nail_stain", 0.45))),
        )
        .node(
            "nailed_color",
            Mix::new("stained", [0.022, 0.02, 0.018], "nail"),
        )
        .node(
            "edged",
            m(Mul, "nailed_color", remap("layout.mask", 0.55, 1.0)),
        )
        .node("color", Mix::new("joint_color", "edged", "layout.mask"))
        .node(
            "varnished",
            Mix::new("timber.roughness", 0.24, p("varnish")),
        )
        .node(
            "dulled",
            m(
                Add,
                "varnished",
                m(
                    Add,
                    m(Add, m(Mul, "worn", 0.16), m(Mul, "scuffed", 0.3)),
                    m(
                        Add,
                        m(Mul, "dents", 0.1),
                        m(Mul, "fine_scratches", m(Mul, p("wear"), 0.24)),
                    ),
                ),
            ),
        )
        .node(
            "roughness",
            Mix::new(0.85, Mix::new("dulled", 0.45, "nail"), "layout.mask"),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("color")
            .roughness("roughness")
            .metallic(0.0),
        1.3,
        0.02,
    )
}

/// Painted lap siding, sharing the paint film with metal. Each course is a
/// wedge, thick at its lower edge where it laps the course below; the paint
/// weathers off along the grain and the drip edge first, exposing silvered
/// timber, and a peel lifts the film where it has let go.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn painted_boards() -> MaterialGraph {
    use MathOp::{Add, Mul, Pow, Sub};
    let g = MaterialGraph::builder("library:painted-boards")
        .param(Param::float("age", 0.45).range(0.0, 1.0))
        .param(Param::color("color", [0.6, 0.52, 0.29]))
        .layer(
            "layout",
            Subgraph::new("layouts:board-lattice").param("split", ParamValue::Float(0.0)),
            &fields(),
        )
        .layer(
            "timber",
            timber_on_boards("layout")
                .param("knots", ParamValue::Float(0.55))
                .param("tone", ParamValue::Float(0.1))
                .param("early_color", ParamValue::Color([0.71, 0.67, 0.48]))
                .param("late_color", ParamValue::Color([0.56, 0.51, 0.34]))
                .param("knot_color", ParamValue::Color([0.24, 0.17, 0.07])),
            &grain(),
        )
        // The lap: thin under the course above, thick at the butt, a 17 mm
        // step with only a small roundover on the drip edge.
        .node(
            "wedge",
            m(
                Sub,
                m(Add, 0.04, m(Mul, "layout.local_v", 0.92)),
                m(
                    Mul,
                    Math::new(Pow, ramp("layout.local_v", 0.97, 1.0), 2.0),
                    0.07,
                ),
            ),
        )
        // The shadow the butt above casts on the top of each course, and the
        // grime that collects there because the rain does not reach it.
        .node(
            "under_lap",
            Math::new(Pow, Invert::new(ramp("layout.local_v", 0.0, 0.075)), 1.3),
        )
        // Rough-sawn face: fine cross-fibre tear.
        .node("sawn", Noise::perlin().periods(128, 256).seed(673))
        .node(
            "board_face",
            m(
                Add,
                "wedge",
                m(
                    Add,
                    m(Mul, m(Sub, "timber.height", 0.5), 0.7),
                    m(Mul, m(Sub, "sawn", 0.5), 0.008),
                ),
            ),
        )
        .node(
            "board_height",
            Mix::new(0.06, "board_face", "layout.end_mask"),
        )
        // Paint lets go along the early wood and the fibre first, in broad
        // weathered patches, and at the drip edge.
        .node(
            "weather",
            Noise::perlin().periods(4, 16).octaves(3).seed(677),
        )
        .node(
            "failure",
            m(
                Add,
                m(
                    Add,
                    m(Mul, Invert::new("timber.late"), 0.45),
                    m(Mul, "timber.fibre", 0.14),
                ),
                m(
                    Sub,
                    m(Mul, "weather", 0.4),
                    m(Mul, ramp("layout.local_v", 0.8, 1.0), 0.14),
                ),
            ),
        )
        .node(
            "loss",
            Clamp::new(m(Mul, m(Sub, m(Mul, p("age"), 1.3), "failure"), 25.0)),
        )
        .node(
            "wood_color",
            m(
                Mul,
                "timber.base_color",
                m(
                    Mul,
                    m(
                        Mul,
                        remap("layout.end_mask", 0.3, 1.0),
                        Invert::new(m(Mul, "under_lap", 0.55)),
                    ),
                    remap("sawn", 0.94, 1.05),
                ),
            ),
        )
        // Paint picks up the grain beneath it and a resin bleed over knots.
        // Every field the paint reads that does not move with `color` or
        // `age` is folded into one shade and one weight here, so a compiled
        // variant with both live samples two planes for them rather than
        // one for each ingredient.
        .node(
            "bleed",
            Clamp::new(m(Add, "timber.knot_rims", m(Mul, "timber.knots", 0.4))),
        )
        .node(
            "shade",
            m(
                Mul,
                m(
                    Mul,
                    m(
                        Mul,
                        remap("timber.late", 1.02, 0.95),
                        remap("weather", 0.92, 1.05),
                    ),
                    m(
                        Mul,
                        remap("layout.end_mask", 0.45, 1.0),
                        remap("sawn", 0.94, 1.05),
                    ),
                ),
                // Grime under the lap, where the rain does not wash.
                Invert::new(m(Mul, "under_lap", 0.72)),
            ),
        )
        .node(
            "paint_color",
            m(
                Mul,
                Mix::new(p("color"), [0.4, 0.28, 0.09], "bleed"),
                "shade",
            ),
        )
        // Weathered film: in broad patches along the grain the coat has
        // chalked thin and the silvered early wood shows through it.
        .node("chalk", Noise::perlin().periods(8, 32).octaves(4).seed(683))
        .node(
            "chalky",
            m(
                Mul,
                ramp("chalk", 0.35, 0.8),
                m(Add, 0.25, m(Mul, Invert::new("timber.late"), 0.5)),
            ),
        )
        .node("thin", Clamp::new(m(Mul, m(Mul, p("age"), 1.4), "chalky")))
        .node(
            "thinned",
            Mix::new("paint_color", "wood_color", m(Mul, "thin", 0.8)),
        )
        .layer(
            "film",
            Subgraph::new("weathering:paint_film")
                .input("base_color", "wood_color")
                .input("roughness", 0.82)
                .input("metallic", 0.0)
                .input("height", "board_height")
                .input("paint_color", "thinned")
                .input("loss_mask", "loss")
                .param("paint_roughness", ParamValue::Float(0.68)),
            &[
                SurfaceOutput::BaseColor,
                SurfaceOutput::Roughness,
                SurfaceOutput::Metallic,
                SurfaceOutput::Height,
            ],
        )
        .layer(
            "peel",
            Subgraph::new("weathering:peeling_paint")
                .input("height", "film.height")
                .input("paint_color", "film.base_color")
                .input("paint_roughness", "film.roughness")
                .input("substrate_color", "wood_color")
                .input("substrate_roughness", 0.82)
                .input("peel_mask", "loss")
                .param("lip", ParamValue::Float(0.006))
                .param("curl_width", ParamValue::Float(0.0012)),
            &[
                SurfaceOutput::BaseColor,
                SurfaceOutput::Roughness,
                SurfaceOutput::Height,
            ],
        )
        .node("height", Clamp::new("peel.height"))
        // The grain reads through the film mostly as relief and sheen: the
        // coat is a touch glossier over late wood and rougher over torn fibre.
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                "peel.roughness",
                m(
                    Add,
                    m(Mul, m(Sub, 0.5, "timber.late"), 0.1),
                    m(Mul, m(Sub, "sawn", 0.5), 0.08),
                ),
            )),
        )
        .node("physical_height", m(Mul, "height", 0.02 / 1.3))
        .node(
            "relief_ao",
            OcclusionFromHeight::new("physical_height").radius(0.016),
        )
        .node(
            "ao",
            m(Mul, "relief_ao", Invert::new(m(Mul, "under_lap", 0.75))),
        );
    g.tile_metres([1.3; 2])
        .output(
            PbrOutput::new()
                .base_color("peel.base_color")
                .roughness("roughness")
                .metallic(0.0)
                .height("height")
                .occlusion("ao")
                .normal_strength(0.02 / 1.3)
                .extra("loss", "loss"),
        )
        .into_graph()
}

/// The share of the beam oak's knot cells, a quarter by an eighth of a metre
/// each, that hold a knot: about one knot to every third of a square metre.
/// A constant rather than a parameter, because the knots bend the grain, and a
/// live knot count would put the whole figure in the fragment.
const KNOT_ODDS: f32 = 0.1;

/// Hewn and sawn green oak for a frame's posts, rails, braces and rafters:
/// one timber the length of the member, with no board joints.
///
/// Laid with the grain along `U`, over a repeat 4 m along the member and
/// 0.5 m across it, for UVs that run along each member in metres: a member swept
/// along its axis and mapped with `UvMode::Intrinsic`, with its V scaled by
/// its section's perimeter so that it is metres too. Across the member the
/// figure is straight-grained heartwood: late-wood lines 7.8 mm apart on
/// average that drift, pinch and part along the length, fine fibre streaks,
/// and the silver flecks of the medullary rays in patches where the face runs
/// near the radius. Along it the hewing left shallow scallops a few
/// centimetres apart. Drying checks, the long splits every green oak frame
/// opens as it seasons, run with the grain for 0.3 to 0.6 m at a time and
/// are 2 to 3 mm deep; `checks` sets how many, and zero leaves none. Small
/// knots, ovals drawn out along the grain with a dark rim that the grain
/// bends round, come about one to every third of a square metre.
/// `silvering` greys the wood where it has weathered, in broad patches, and
/// `color` is the seasoned heartwood.
///
/// The repeat is long along the grain so that a beam's knots do not come
/// round again within a member, and narrow across it so that a 256 bake
/// still gives each late-wood line four texels: the figure across the grain
/// is what a frame seen from a few metres shows, and along it the lines run
/// unbroken.
///
/// Height is in a 10 mm range. The normal strength is the relief across the
/// grain over the 0.5 m repeat; along it the repeat is eight times as long,
/// so slopes along the member are drawn eight times as steep, and the
/// scallops, the only relief that runs along it, are drawn shallower to
/// match.
///
/// Extras: `checks` (the split mask) and `rays` (the fleck mask).
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn beam_oak() -> MaterialGraph {
    use MathOp::{Abs, Add, Fract, Mul, Pow, Sin, Step, Sub};
    let g = MaterialGraph::builder("library:beam-oak")
        .param(Param::color("color", [0.13, 0.08, 0.045]))
        .param(Param::float("silvering", 0.15).range(0.0, 1.0))
        .param(Param::float("checks", 0.6).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        // Knots: ovals twice as long as wide, at `KNOT_ODDS` a cell.
        .node(
            "knot_cells",
            Voronoi::new().periods(16, 4).seed(823).jitter(0.8),
        )
        .node(
            "knot_id",
            Voronoi::new()
                .periods(16, 4)
                .seed(823)
                .jitter(0.8)
                .output(VoronoiOutput::Cell),
        )
        .node("knot_present", Math::new(Step, "knot_id", 1.0 - KNOT_ODDS))
        .node(
            "knot_core",
            m(
                Mul,
                "knot_present",
                Invert::new(ramp("knot_cells", 0.07, 0.16)),
            ),
        )
        .node(
            "knot_rim",
            m(
                Mul,
                "knot_present",
                m(
                    Mul,
                    ramp("knot_cells", 0.12, 0.17),
                    Invert::new(ramp("knot_cells", 0.2, 0.3)),
                ),
            ),
        )
        // The grain bends round a knot over a few of its radii.
        .node(
            "knot_halo",
            m(
                Mul,
                "knot_present",
                Invert::new(ramp("knot_cells", 0.14, 0.45)),
            ),
        )
        // Late-wood lines along U: 64 across the half metre, bent at the log's
        // sweep, a mid-scale lean and a short wobble.
        .node(
            "sweep",
            Noise::perlin()
                .periods(4, 4)
                .octaves(3)
                .persistence(0.55)
                .seed(801),
        )
        .node("lean", Noise::perlin().periods(16, 8).octaves(2).seed(803))
        .node("pinch", Noise::perlin().periods(8, 16).octaves(2).seed(805))
        .node(
            "phase",
            m(
                Add,
                m(Add, m(Mul, "v", 64.0), m(Mul, "knot_halo", 2.5)),
                m(
                    Add,
                    m(Mul, m(Sub, "sweep", 0.5), 9.0),
                    m(
                        Add,
                        m(Mul, m(Sub, "lean", 0.5), 2.5),
                        m(Mul, m(Sub, "pinch", 0.5), 1.2),
                    ),
                ),
            ),
        )
        .node("ring", Math::unary(Fract, "phase"))
        .node(
            "late_band",
            m(
                Mul,
                Math::new(Pow, ramp("ring", 0.5, 0.84), 1.6),
                Invert::new(ramp("ring", 0.86, 1.0)),
            ),
        )
        .node("fade", Noise::perlin().periods(8, 8).octaves(2).seed(807))
        .node("contrast", remap(ramp("fade", 0.25, 0.75), 0.35, 1.0))
        .node("late", m(Mul, "late_band", "contrast"))
        .node(
            "fibre_noise",
            Noise::perlin().periods(32, 128).octaves(1).seed(809),
        )
        .node("fibre", ramp("fibre_noise", 0.2, 0.8))
        // Long tonal streaks with the grain, heartwood darker and lighter
        // over a few centimetres across.
        .node(
            "streaks",
            Noise::perlin().periods(4, 16).octaves(2).seed(827),
        )
        .node("mottle", Noise::perlin().periods(4, 2).octaves(3).seed(811))
        // Medullary rays: short lenses along the grain, in patches.
        .node(
            "ray_cells",
            Voronoi::new().periods(64, 64).seed(813).jitter(0.9),
        )
        .node(
            "ray_id",
            Voronoi::new()
                .periods(64, 64)
                .seed(813)
                .jitter(0.9)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "ray_zone",
            Noise::perlin().periods(8, 4).octaves(2).seed(815),
        )
        .node(
            "rays",
            m(
                Mul,
                m(
                    Mul,
                    Invert::new(ramp("ray_cells", 0.08, 0.32)),
                    Math::new(Step, 0.55, "ray_id"),
                ),
                ramp("ray_zone", 0.5, 0.7),
            ),
        )
        // Hewing: shallow scallops across the face every 62 mm, about a
        // millimetre deep, broken up. Their height is an eighth of that,
        // because along `U` the normal is drawn eight times as steep (see the
        // doc comment).
        .node(
            "hew_break",
            Noise::perlin().periods(16, 2).octaves(2).seed(817),
        )
        .node(
            "hewing",
            m(
                Mul,
                m(
                    Add,
                    0.5,
                    m(
                        Mul,
                        Math::unary(
                            Sin,
                            m(
                                Add,
                                m(Mul, "u", 64.0),
                                m(Mul, m(Sub, "hew_break", 0.5), 1.5),
                            ),
                        ),
                        0.5,
                    ),
                ),
                ramp("hew_break", 0.35, 0.75),
            ),
        )
        // Drying checks: one line every 125 mm across, wandering, open for
        // a few tenths of a metre where the gate is high.
        .node(
            "check_wander",
            Noise::perlin().periods(8, 4).octaves(2).seed(819),
        )
        .node(
            "check_line",
            Math::unary(
                Abs,
                m(
                    Sub,
                    Math::unary(
                        Fract,
                        m(
                            Add,
                            m(Mul, "v", 4.0),
                            m(Mul, m(Sub, "check_wander", 0.5), 0.6),
                        ),
                    ),
                    0.5,
                ),
            ),
        )
        .node(
            "check_gate",
            Noise::perlin().periods(16, 4).octaves(2).seed(821),
        )
        .node(
            "check_open",
            ramp(m(Add, "check_gate", m(Mul, p("checks"), 0.25)), 0.72, 0.8),
        )
        // None at all when `checks` is zero.
        .node(
            "check_mask",
            m(
                Mul,
                Clamp::new(m(
                    MathOp::Div,
                    m(Sub, m(Mul, "check_open", 0.008), "check_line"),
                    0.003,
                )),
                Clamp::new(m(Mul, p("checks"), 5.0)),
            ),
        )
        // The figure as a multiplier on `color`, so a live colour costs one
        // sampled plane rather than every field the figure is drawn from.
        .node(
            "grain",
            m(
                Mul,
                Mix::new(1.0, Input::color([0.4, 0.34, 0.28]), "late"),
                m(
                    Mul,
                    m(
                        Mul,
                        remap("mottle", 0.82, 1.12),
                        remap("streaks", 0.78, 1.16),
                    ),
                    remap("fibre", 0.88, 1.08),
                ),
            ),
        )
        .node(
            "rayed",
            Mix::new(
                "grain",
                Input::color([1.45, 1.4, 1.35]),
                m(Mul, "rays", 0.55),
            ),
        )
        .node(
            "figure",
            Mix::new(
                Mix::new("rayed", 0.32, m(Mul, "knot_rim", 0.65)),
                Input::color([0.56, 0.42, 0.32]),
                m(Mul, "knot_core", 0.75),
            ),
        )
        .node("knotted", m(Mul, p("color"), "figure"))
        .node(
            "weather",
            Noise::perlin().periods(4, 2).octaves(3).seed(825),
        )
        .node(
            "silver",
            Clamp::new(m(
                Mul,
                p("silvering"),
                remap(ramp("weather", 0.4, 0.75), 0.4, 1.8),
            )),
        )
        .node(
            "weathered",
            Mix::new(
                "knotted",
                m(
                    Mul,
                    Input::color([0.25, 0.235, 0.21]),
                    m(Mul, remap("fibre", 0.85, 1.1), remap("late", 1.04, 0.82)),
                ),
                "silver",
            ),
        )
        .node(
            "color",
            Mix::new(
                "weathered",
                Input::color([0.012, 0.009, 0.007]),
                "check_mask",
            ),
        )
        .node(
            "face",
            m(
                Sub,
                m(
                    Add,
                    m(Add, 0.62, m(Mul, "late", 0.03)),
                    m(
                        Add,
                        m(Mul, "fibre", 0.012),
                        m(Mul, m(Sub, "hewing", 0.5), 0.0125),
                    ),
                ),
                m(Mul, "knot_rim", 0.02),
            ),
        )
        .node("height", m(Sub, "face", m(Mul, "check_mask", 0.3)))
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(
                    Add,
                    m(Sub, 0.74, m(Mul, "late", 0.05)),
                    m(Sub, m(Mul, "fibre", 0.06), m(Mul, "rays", 0.12)),
                ),
                m(Add, m(Mul, "check_mask", 0.2), m(Mul, "silver", 0.08)),
            )),
        )
        .node("physical_height", m(Mul, "height", 0.02))
        .node(
            "ao",
            OcclusionFromHeight::new("physical_height").radius(0.016),
        );
    g.tile_metres([4.0, 0.5])
        .output(
            PbrOutput::new()
                .base_color("color")
                .roughness("roughness")
                .metallic(0.0)
                .height("height")
                .occlusion("ao")
                .normal_strength(0.02)
                .extra("checks", "check_mask")
                .extra("rays", "rays"),
        )
        .into_graph()
}

/// Late-wood lines across [`joinery_oak`]'s repeat, along `V`.
const JOINERY_LINES: f32 = 96.0;

/// Growth rings across [`joinery_oak`]'s end grain, forty from its pith to
/// the repeat's edge.
const JOINERY_RINGS: f32 = 80.0;

/// Oak for furniture: one continuous board with no joints
/// (`library:joinery-oak`).
///
/// Side grain runs along `U`: 96 late-wood lines across a one-metre repeat,
/// six to fifty millimetres apart by the year, bent by a slow sweep and a
/// shorter lean,
/// with fibre streaks, tonal streaks and medullary rays as short lenses
/// along the grain. There is no board lattice, so a chest, a bed or a shelf
/// reads as solid timber rather than as a floor laid on its side.
///
/// `end_grain` turns the same graph to the end of a member: growth rings
/// round one pith in the middle of the repeat, forty from the pith to the
/// edge, wider and narrower by the year and bent off round, earlywood pores,
/// rays fanning out from the pith and radial drying `checks` toward the
/// outside. At the graph's own metre a ring is about twelve millimetres, a
/// fast-grown oak; a definition for end faces lays the repeat smaller
/// (`tile_scale`) for tighter rings. The rings of one repeat meet the next
/// repeat's in a crease along the repeat's edge, which a post's end, a few
/// centimetres across, rarely shows.
///
/// Extras: `rays`, `checks` and `rings` (the end grain's late-wood band).
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn joinery_oak() -> MaterialGraph {
    use MathOp::{Abs, Add, Atan2, Fract, Mul, Pow, Sqrt, Step, Sub};
    let g = MaterialGraph::builder("library:joinery-oak")
        .param(Param::color("color", [0.36, 0.22, 0.11]))
        .param(Param::float("end_grain", 0.0).range(0.0, 1.0))
        .param(Param::float("checks", 0.5).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        // Side grain.
        // A slow sweep along the board and a shorter lean: enough that the
        // lines wander and now and then arch, little enough that they stay a
        // straight-grained board rather than contour lines.
        .node(
            "sweep",
            Noise::perlin()
                .periods(1, 4)
                .octaves(2)
                .persistence(0.5)
                .seed(701),
        )
        .node("lean", Noise::perlin().periods(4, 16).octaves(2).seed(703))
        .node(
            "phase",
            m(
                Add,
                m(
                    Add,
                    m(Mul, "v", JOINERY_LINES),
                    // Good years and bad: the lines stand from six to fifty
                    // millimetres apart across the board. Ruled at one pitch
                    // they read as corduroy on a wardrobe's side, and beat
                    // against the screen's pixels at a few metres.
                    m(
                        Add,
                        m(Mul, Math::unary(MathOp::Sin, m(Mul, "v", 7.0)), 1.0),
                        m(Mul, Math::unary(MathOp::Sin, m(Mul, "v", 17.0)), 0.3),
                    ),
                ),
                m(
                    Add,
                    m(Mul, m(Sub, "sweep", 0.5), 6.0),
                    m(Mul, m(Sub, "lean", 0.5), 1.5),
                ),
            ),
        )
        .node("line", Math::unary(Fract, "phase"))
        .node(
            "late_band",
            m(
                Mul,
                Math::new(Pow, ramp("line", 0.5, 0.84), 1.6),
                Invert::new(ramp("line", 0.86, 1.0)),
            ),
        )
        .node("fade", Noise::perlin().periods(8, 8).octaves(2).seed(707))
        .node(
            "late",
            m(Mul, "late_band", remap(ramp("fade", 0.25, 0.75), 0.4, 1.0)),
        )
        .node(
            "fibre",
            ramp(
                Noise::perlin().periods(32, 256).octaves(1).seed(709),
                0.2,
                0.8,
            ),
        )
        .node(
            "streaks",
            Noise::perlin().periods(4, 32).octaves(2).seed(711),
        )
        .node("mottle", Noise::perlin().periods(4, 4).octaves(3).seed(713))
        .node(
            "ray_cells",
            Voronoi::new().periods(64, 256).seed(715).jitter(0.9),
        )
        .node(
            "ray_id",
            Voronoi::new()
                .periods(64, 256)
                .seed(715)
                .jitter(0.9)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "ray_zone",
            Noise::perlin().periods(16, 8).octaves(2).seed(717),
        )
        .node(
            "rays",
            m(
                Mul,
                m(
                    Mul,
                    Invert::new(ramp("ray_cells", 0.08, 0.32)),
                    Math::new(Step, 0.5, "ray_id"),
                ),
                ramp("ray_zone", 0.45, 0.65),
            ),
        )
        .node(
            "side_figure",
            Mix::new(
                m(
                    Mul,
                    Mix::new(1.0, Input::color([0.56, 0.49, 0.41]), "late"),
                    m(
                        Mul,
                        m(
                            Mul,
                            remap("mottle", 0.84, 1.1),
                            remap("streaks", 0.82, 1.14),
                        ),
                        remap("fibre", 0.9, 1.06),
                    ),
                ),
                Input::color([1.4, 1.35, 1.3]),
                m(Mul, "rays", 0.45),
            ),
        )
        .node(
            "side_rough",
            m(
                Add,
                m(Sub, 0.62, m(Mul, "late", 0.05)),
                m(Sub, m(Mul, "fibre", 0.05), m(Mul, "rays", 0.1)),
            ),
        )
        .node(
            "side_height",
            m(
                Add,
                m(Add, 0.55, m(Mul, "late", 0.028)),
                m(Mul, "fibre", 0.02),
            ),
        )
        // End grain: one pith in the middle of the repeat. The distance from
        // it is continuous across the repeat's edge; the angle is not, which
        // is the crease.
        .node("dx", m(Sub, "u", 0.5))
        .node("dy", m(Sub, "v", 0.5))
        .node(
            "radius",
            Math::unary(Sqrt, m(Add, m(Mul, "dx", "dx"), m(Mul, "dy", "dy"))),
        )
        .node("wobble", Noise::perlin().periods(8, 8).octaves(2).seed(721))
        .node(
            "ring",
            Math::unary(
                Fract,
                m(
                    Add,
                    m(
                        Add,
                        m(Mul, "radius", JOINERY_RINGS),
                        // Good years and bad: ring widths swing a sixth
                        // either way over a few rings.
                        m(Mul, Math::unary(MathOp::Sin, m(Mul, "radius", 6.0)), 0.35),
                    ),
                    m(Mul, m(Sub, "wobble", 0.5), 2.0),
                ),
            ),
        )
        .node(
            "rings",
            m(
                Mul,
                Math::new(Pow, ramp("ring", 0.55, 0.85), 1.4),
                Invert::new(ramp("ring", 0.88, 1.0)),
            ),
        )
        .node(
            "pore_noise",
            Noise::perlin().period(256).octaves(1).seed(723),
        )
        .node(
            "pores",
            m(
                Mul,
                ramp("pore_noise", 0.6, 0.8),
                Invert::new(ramp("ring", 0.25, 0.5)),
            ),
        )
        .node("angle", m(Atan2, "dy", "dx"))
        .node(
            "fan",
            Invert::new(ramp(
                Math::unary(
                    Abs,
                    m(
                        Sub,
                        Math::unary(Fract, m(Add, m(Mul, "angle", 90.0), m(Mul, "wobble", 0.6))),
                        0.5,
                    ),
                ),
                0.0,
                0.08,
            )),
        )
        .node("check_gate", Noise::perlin().period(4).octaves(2).seed(725))
        .node(
            "check_line",
            Math::unary(
                Abs,
                m(
                    Sub,
                    Math::unary(
                        Fract,
                        m(
                            Add,
                            m(Mul, "angle", 7.0),
                            m(Mul, m(Sub, "wobble", 0.5), 0.3),
                        ),
                    ),
                    0.5,
                ),
            ),
        )
        .node(
            "checks",
            m(
                Mul,
                m(
                    Mul,
                    Invert::new(ramp("check_line", 0.0, 0.012)),
                    ramp("radius", 0.25, 0.45),
                ),
                m(Mul, ramp("check_gate", 0.45, 0.65), p("checks")),
            ),
        )
        .node(
            "end_figure",
            m(
                Mul,
                m(
                    Mul,
                    Mix::new(0.78, Input::color([0.36, 0.30, 0.23]), "rings"),
                    remap("mottle", 0.86, 1.08),
                ),
                m(
                    Mul,
                    Mix::new(1.0, 0.7, "pores"),
                    Mix::new(1.0, 1.25, m(Mul, "fan", 0.5)),
                ),
            ),
        )
        .node(
            "end_rough",
            m(
                Add,
                m(Add, 0.78, m(Mul, "pores", 0.08)),
                m(Mul, "checks", 0.15),
            ),
        )
        .node(
            "end_height",
            m(
                Sub,
                m(Add, 0.55, m(Mul, "rings", 0.05)),
                m(Add, m(Mul, "pores", 0.08), m(Mul, "checks", 0.3)),
            ),
        )
        .node(
            "figure",
            Mix::new("side_figure", "end_figure", p("end_grain")),
        )
        .node(
            "color",
            Mix::new(
                m(Mul, p("color"), "figure"),
                Input::color([0.012, 0.009, 0.007]),
                m(Mul, "checks", p("end_grain")),
            ),
        )
        .node(
            "roughness",
            Clamp::new(Mix::new("side_rough", "end_rough", p("end_grain"))),
        )
        .node(
            "height",
            Clamp::new(Mix::new("side_height", "end_height", p("end_grain"))),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("color")
            .roughness("roughness")
            .metallic(0.0)
            .extra("rays", "rays")
            .extra("checks", "checks")
            .extra("rings", "rings"),
        1.0,
        0.0015,
    )
}
