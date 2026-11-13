//! The helpers the reference reproductions share: the brick, the cobblestone
//! and the grass were reviewed against their references built on exactly
//! these, so they stay as they are rather than follow `surfaces`' own.
use crate::{
    Channel, Input, MaterialGraph, MaterialGraphBuilder,
    MathOp::{self, Add, Div, Floor, Fract, Min, Mul},
    PbrOutput,
    nodes::{Decompose, Invert, Levels, Math, OcclusionFromHeight, Uv},
};

pub(super) const TILE_METRES: f32 = 2.0;

/// The repeat the reference brick is laid at, in metres.
///
/// The brick was drawn and reviewed against its scan over the same two metres
/// as the others, and its relief and `*_mm` parameters are written in that
/// frame. Two metres made its sixteen courses 125 mm each, a brick and a half
/// tall, so the wall is laid at seven tenths of that instead: 87.5 mm courses
/// (a 65 mm brick and a 22 mm lime joint), bricks 0.1 to 0.35 m long and 0.17 m
/// on average, which is a Flemish wall's mix of headers and stretchers. The
/// bake is the reviewed one bit for bit; only its size in the world changes, so
/// every millimetre the graph names is 0.7 of one on a wall, the 40 mm height
/// range included.
pub const BRICK_TILE_METRES: f32 = 1.4;
pub(super) fn p(name: &str) -> Input {
    Input::param(name)
}
pub(super) fn m(op: MathOp, a: impl Into<Input>, b: impl Into<Input>) -> Math {
    Math::new(op, a, b)
}
pub(super) fn remap(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).out_range(low, high)
}
pub(super) fn finish(g: MaterialGraphBuilder, output: PbrOutput, scale: f32) -> MaterialGraph {
    finish_at(g, output, scale, TILE_METRES)
}

/// [`finish`] for a graph laid at `tile` metres rather than the [`TILE_METRES`]
/// it was drawn at: the same bake, declared at another size.
pub(super) fn finish_at(
    g: MaterialGraphBuilder,
    output: PbrOutput,
    scale: f32,
    tile: f32,
) -> MaterialGraph {
    g.node("physical_height", m(Mul, "height", scale / TILE_METRES))
        .node(
            "ao",
            OcclusionFromHeight::new("physical_height").radius(0.015),
        )
        .output(output.height("height").normal_strength(scale / TILE_METRES))
        // The same two metres the relief just above was divided by, said in the
        // graph rather than only in this file: `scale / TILE_METRES` is metres
        // of relief per repeat and is only that at this repeat size.
        .tile_metres([tile; 2])
        .build()
        .expect("reference graph is valid")
        .into_graph()
}

// Distances to rectangular cell edges in UV, so joints have the same world
// width on both axes. IDs come from the identical running-bond partition.
pub(super) fn rectangles(
    g: MaterialGraphBuilder,
    columns: f32,
    rows: f32,
    offset: f32,
) -> MaterialGraphBuilder {
    g.node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("row", m(Mul, "v", rows))
        .node("shift", m(Mul, Math::unary(Floor, "row"), offset))
        .node(
            "x",
            Math::unary(Fract, m(Add, m(Mul, "u", columns), "shift")),
        )
        .node("y", Math::unary(Fract, "row"))
        .node("dx", m(Div, m(Min, "x", Invert::new("x")), columns))
        .node("dy", m(Div, m(Min, "y", Invert::new("y")), rows))
        .node("edge_distance", m(Min, "dx", "dy"))
}
