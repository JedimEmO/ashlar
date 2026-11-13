//! Reusable unit layouts. Every exported field reads the same partition.
use crate::{
    Channel, Input, MaterialGraph, MathOp, Param, PbrOutput,
    nodes::{Clamp, Decompose, Invert, Levels, Math, Noise, Uv},
};

fn m(op: MathOp, a: impl Into<Input>, b: impl Into<Input>) -> Math {
    Math::new(op, a, b)
}
fn p(name: &str) -> Input {
    Input::param(name)
}

/// A lattice line's index taken back into `0..n`, exactly.
///
/// `floor(fract((k + 0.5) / n) * n)`: the half keeps the product off the
/// integer it would otherwise land on to within a rounding, so a line and its
/// copy one repeat away hash the same and the layout closes at the seam.
fn wrapped(k: impl Into<Input>, n: &str) -> Math {
    use MathOp::{Add, Div, Floor, Fract, Mul};
    Math::unary(
        Floor,
        m(Mul, Math::unary(Fract, m(Div, m(Add, k, 0.5), n)), n),
    )
}

/// How far a lattice line moves off its place, in cells: a sine hash of the
/// line's wrapped index (and, for a head joint, its course's), centred on zero
/// and scaled by the jitter parameter `amount`.
fn displacement(seed: Math, amount: &str) -> Math {
    use MathOp::{Fract, Mul, Sin, Sub};
    m(
        Mul,
        m(
            Sub,
            Math::unary(Fract, m(Mul, Math::unary(Sin, seed), 4375.31)),
            0.5,
        ),
        p(amount),
    )
}

/// Rectangular slabs with stable identity, an edge distance and recessed joints.
///
/// Counts round down to whole units in 1..=64; the bond offset rounds down to
/// a multiple of 1/rows so its accumulated shift closes at the repeat seam.
/// Distances and joint width are in UV, keeping the same physical joint width
/// on both axes even for long rectangles. `irregularity` erodes an edge by at
/// most 3 mm over a two metre repeat, without changing the owning unit.
///
/// `course_jitter` moves every bed joint up or down by up to half that many
/// courses, and `head_jitter` every head joint along its course by up to half
/// that many units, each line by a hash of its own wrapped index, so courses
/// differ in height and blocks in length the way dressed stone does. Both are
/// at most 0.8, so a line never passes its neighbour's place, and both default
/// to zero, which is the regular grid of slabs and tiles.
///
/// This graph draws no substance. Its extras are `unit_id`, `mask`,
/// `edge_distance`, `joint_depth`, `local_u` and `local_v`. `mask` includes a
/// small bevel, and `joint_depth` is its complement, so a caller can blend
/// substrate, grout and height using the same ownership decision.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "the layout's one shared coordinate partition"
)]
pub fn slab_lattice() -> MaterialGraph {
    use MathOp::{Add, Div, Floor, Fract, Min, Mul, Sin, Step, Sub};
    // A bed joint's displacement, from the wrapped index of its line.
    let bed = |line: &str| displacement(m(Add, m(Mul, line, 1.9317), 0.613), "course_jitter");
    // A head joint's, from its own wrapped index and its course's.
    let head = |line: &str| {
        displacement(
            m(
                Add,
                m(Add, m(Mul, line, 0.5813), m(Mul, "row_id", 1.2779)),
                0.271,
            ),
            "head_jitter",
        )
    };
    MaterialGraph::builder("layouts:slab-lattice")
        .param(Param::int("columns", 4).range(1.0, 64.0))
        .param(Param::int("rows", 4).range(1.0, 64.0))
        .param(Param::float("offset", 0.0).range(0.0, 1.0))
        .param(Param::float("joint_width", 0.004).range(0.0, 0.03))
        .param(Param::float("bevel", 0.0015).range(0.0002, 0.01))
        .param(Param::float("irregularity", 0.3).range(0.0, 1.0))
        .param(Param::float("course_jitter", 0.0).range(0.0, 0.8))
        .param(Param::float("head_jitter", 0.0).range(0.0, 0.8))
        .node(
            "columns",
            Math::unary(Floor, Clamp::new(p("columns")).range(1.0, 64.0)),
        )
        .node(
            "rows",
            Math::unary(Floor, Clamp::new(p("rows")).range(1.0, 64.0)),
        )
        .node(
            "offset",
            m(Div, Math::unary(Floor, m(Mul, p("offset"), "rows")), "rows"),
        )
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        // Courses. The grid line below and above the point, each moved by its
        // own hash; the point belongs to the course below the lower one, or
        // above the upper one, when a line has moved past it.
        .node("row", m(Mul, "v", "rows"))
        .node("grid_row", Math::unary(Floor, "row"))
        .node("grid_row_id", wrapped("grid_row", "rows"))
        .node("grid_row_up", wrapped(m(Add, "grid_row", 1.0), "rows"))
        .node("bed_low", m(Add, "grid_row", bed("grid_row_id")))
        .node(
            "bed_high",
            m(Add, m(Add, "grid_row", 1.0), bed("grid_row_up")),
        )
        .node(
            "course",
            m(
                Sub,
                m(Add, "grid_row", m(Step, "row", "bed_high")),
                Invert::new(m(Step, "row", "bed_low")),
            ),
        )
        .node("row_id", wrapped("course", "rows"))
        .node("row_next", wrapped(m(Add, "course", 1.0), "rows"))
        .node("course_low", m(Add, "course", bed("row_id")))
        .node(
            "course_high",
            m(Add, m(Add, "course", 1.0), bed("row_next")),
        )
        .node(
            "local_v",
            m(
                Div,
                m(Sub, "row", "course_low"),
                m(Sub, "course_high", "course_low"),
            ),
        )
        // Units along the course, the same way, after the bond's offset.
        .node(
            "across",
            m(Add, m(Mul, "u", "columns"), m(Mul, "row_id", "offset")),
        )
        .node("grid_column", Math::unary(Floor, "across"))
        .node("grid_column_id", wrapped("grid_column", "columns"))
        .node(
            "grid_column_up",
            wrapped(m(Add, "grid_column", 1.0), "columns"),
        )
        .node("head_low", m(Add, "grid_column", head("grid_column_id")))
        .node(
            "head_high",
            m(Add, m(Add, "grid_column", 1.0), head("grid_column_up")),
        )
        .node(
            "unit",
            m(
                Sub,
                m(Add, "grid_column", m(Step, "across", "head_high")),
                Invert::new(m(Step, "across", "head_low")),
            ),
        )
        .node("column_id", wrapped("unit", "columns"))
        .node("column_next", wrapped(m(Add, "unit", 1.0), "columns"))
        .node("unit_low", m(Add, "unit", head("column_id")))
        .node(
            "unit_high",
            m(Add, m(Add, "unit", 1.0), head("column_next")),
        )
        .node(
            "local_u",
            m(
                Div,
                m(Sub, "across", "unit_low"),
                m(Sub, "unit_high", "unit_low"),
            ),
        )
        .node(
            "dx",
            m(
                Div,
                m(
                    Min,
                    m(Sub, "across", "unit_low"),
                    m(Sub, "unit_high", "across"),
                ),
                "columns",
            ),
        )
        .node(
            "dy",
            m(
                Div,
                m(
                    Min,
                    m(Sub, "row", "course_low"),
                    m(Sub, "course_high", "row"),
                ),
                "rows",
            ),
        )
        .node("edge_distance", m(Min, "dx", "dy"))
        .node(
            "unit_id",
            Math::unary(
                Fract,
                m(
                    Mul,
                    Math::unary(
                        Sin,
                        m(
                            Add,
                            m(Add, m(Mul, "column_id", 0.1731), m(Mul, "row_id", 0.7549)),
                            0.391,
                        ),
                    ),
                    4375.31,
                ),
            ),
        )
        .node("edge_grain", Noise::perlin().period(128).seed(67))
        .node(
            "chips",
            m(
                Mul,
                p("irregularity"),
                m(
                    Add,
                    Levels::new("edge_grain").out_range(0.0, 0.001),
                    m(Mul, "unit_id", 0.0005),
                ),
            ),
        )
        .node(
            "inside",
            m(
                Sub,
                "edge_distance",
                m(Add, m(Mul, p("joint_width"), 0.5), "chips"),
            ),
        )
        .node("mask", Clamp::new(m(Div, "inside", p("bevel"))))
        .node("joint_depth", Invert::new("mask"))
        .output(
            PbrOutput::new()
                .extra("unit_id", "unit_id")
                .extra("mask", "mask")
                .extra("edge_distance", "edge_distance")
                .extra("joint_depth", "joint_depth")
                .extra("local_u", "local_u")
                .extra("local_v", "local_v"),
        )
        .into_graph()
}
