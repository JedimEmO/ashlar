//! Cut-out materials: a graph's opacity, baked into the base colour's alpha,
//! with a mip chain that keeps the coverage a card was drawn with (ADR 0007).
//!
//! The graphs here are leaves: a capsule of opacity over the repeat, which is
//! the shape a leaf card is cut to. What is checked is what a renderer testing
//! the alpha against a cutoff will see: nothing outside the leaf and all of it
//! inside at level 0, the same share of it at every level below, and no colour
//! from the transparent texels bleeding into the leaf's edge.
#![allow(
    clippy::float_cmp,
    reason = "a coverage of nothing is exactly zero, and a share is compared with a margin"
)]
#![allow(
    clippy::cast_precision_loss,
    reason = "a texel count is bounded by the resolution these tests bake at"
)]
use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use ashlar_material::{
    Input, MaterialGraph, MaterialGraphLibrary, PbrOutput,
    bake::{BakeRequest, Planes, bake, rasterise},
    ir::Target,
    mips::{COVERAGE_CUTOFF, coverage},
    nodes::{Mix, Noise, Shape, ShapeKind, Subgraph, SurfaceOutput, Transform},
    partition::partition,
};

/// The smallest bake a request allows: nine levels, which is an honest chain.
const N: u32 = 256;

/// A fixed division of the rows, so every machine rasterises the same way.
const THREADS: usize = 3;

/// The colour inside the leaf.
const LEAF: [f32; 3] = [0.1, 0.4, 0.05];

/// The colour the graph computes outside it, which no cut-out ever shows and
/// which a chain that averaged it into the leaf would show as a fringe.
const OUTSIDE: [f32; 3] = [1.0, 0.0, 1.0];

/// A leaf of `width` across: a capsule along u with a hard edge, green inside
/// and magenta out.
fn leaf(width: f32) -> MaterialGraph {
    soft_leaf(width, 0.0)
}

/// A leaf whose opacity ramps inward over `edge`, as a painted or filtered
/// mask does, so that a level's means are a continuum rather than the five
/// values a hard edge averages to.
fn soft_leaf(width: f32, edge: f32) -> MaterialGraph {
    MaterialGraph::builder("test:leaf")
        .node(
            "blade",
            Shape::new(ShapeKind::Capsule)
                .size(width / 2.0)
                .length(0.5)
                .edge(edge),
        )
        .node(
            "colour",
            Mix::new(Input::color(OUTSIDE), Input::color(LEAF), "blade"),
        )
        .output(PbrOutput::new().base_color("colour").opacity("blade"))
        .into_graph()
}

fn request<'a>(
    graph: &'a MaterialGraph,
    library: &'a MaterialGraphLibrary,
    params: &'a BTreeMap<String, ashlar_material::ParamValue>,
    mips: bool,
) -> BakeRequest<'a> {
    BakeRequest {
        graph,
        library,
        params,
        resolution: N,
        mips,
        threads: NonZeroUsize::new(THREADS),
    }
}

fn planes(graph: &MaterialGraph) -> Planes {
    let (library, params) = (MaterialGraphLibrary::default(), BTreeMap::new());
    rasterise(&request(graph, &library, &params, false))
        .expect("a leaf rasterises")
        .0
}

/// The alpha byte of texel `(x, y)` in one level of an encoded base colour.
fn alpha(level: &[u8], size: u32, x: u32, y: u32) -> u8 {
    level[((y * size + x) * 4 + 3) as usize]
}

#[test]
fn a_leaf_is_cut_out_of_the_base_colours_alpha() {
    let graph = leaf(0.24);
    let (library, params) = (MaterialGraphLibrary::default(), BTreeMap::new());
    let set = bake(&request(&graph, &library, &params, true)).expect("a leaf bakes");
    let level0 = &set.base_color.mips[0];

    // The middle of the repeat is the middle of the leaf, and a corner is as
    // far from it as the repeat allows.
    assert_eq!(alpha(level0, N, N / 2, N / 2), 255, "the leaf is all there");
    assert_eq!(alpha(level0, N, 0, 0), 0, "and nothing outside it is");
    // Across the leaf's width, past the rounded ends: a row through the middle
    // is solid for most of the repeat and empty at both seams.
    assert_eq!(alpha(level0, N, N / 4, N / 2), 255);
    assert_eq!(alpha(level0, N, N / 2, N / 2 - N / 5), 0);
    // A hard edge is two codes and nothing between, so the alpha is a mask
    // and not a picture of one.
    assert!(
        level0
            .as_chunks::<4>()
            .0
            .iter()
            .all(|texel| texel[3] == 0 || texel[3] == 255),
        "a hard-edged opacity writes only 0 and 255"
    );
}

#[test]
fn a_graph_without_opacity_is_as_opaque_as_it_ever_was() {
    let graph = MaterialGraph::builder("test:solid")
        .node("blade", Shape::new(ShapeKind::Circle).edge(0.0))
        .output(PbrOutput::new().base_color("blade"))
        .into_graph();
    let (library, params) = (MaterialGraphLibrary::default(), BTreeMap::new());
    let set = bake(&request(&graph, &library, &params, true)).expect("a disc bakes");
    for level in &set.base_color.mips {
        assert!(level.as_chunks::<4>().0.iter().all(|texel| texel[3] == 255));
    }
    assert!(planes(&graph).opacity.is_none());
}

/// A graph whose only output is `shape` as opacity.
fn cut(shape: Shape) -> MaterialGraph {
    MaterialGraph::builder("test:cut")
        .node("blade", shape)
        .output(PbrOutput::new().opacity("blade"))
        .into_graph()
}

/// `level`'s opacity box filtered `times` over, the way a chain with no
/// coverage pass would make it.
fn box_filtered(level: &[f32], resolution: u32, times: u32) -> Vec<f32> {
    let mut plain = level.to_vec();
    let mut size = resolution as usize;
    for _ in 0..times {
        let half = size / 2;
        plain = (0..half * half)
            .map(|index| {
                let (x, y) = (index % half, index / half);
                let at = |dx: usize, dy: usize| plain[(2 * y + dy) * size + 2 * x + dx];
                (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) * 0.25
            })
            .collect();
        size = half;
    }
    plain
}

#[test]
fn the_chain_keeps_the_coverage_level_zero_had() {
    // A broad leaf, a five-pointed one whose tips a filter rounds away, and a
    // round one, each with a soft edge as a painted or filtered mask has.
    let broad = soft_leaf(0.24, 0.02);
    let star = cut(Shape::new(ShapeKind::Star).sides(5).size(0.45).edge(0.01));
    let disc = cut(Shape::new(ShapeKind::Circle).size(0.3).edge(0.02));
    for (name, graph) in [("broad", broad), ("star", star), ("disc", disc)] {
        let level0 = planes(&graph);
        let target = coverage(level0.opacity.as_deref().expect("a leaf binds opacity"));
        assert!(target > 0.0 && target < 1.0, "{name}: {target}");
        for level in level0.mips().iter().filter(|level| level.resolution >= 16) {
            let opacity = level.opacity.as_deref().expect("every level carries it");
            let got = coverage(opacity);
            let texels = (level.resolution * level.resolution) as f32;
            // A level can only cover whole texels, and a shape laid square to
            // the grid ties whole rows of them, so the budget is a few percent
            // of the coverage and two texels beside it.
            let budget = target * 0.05 + 2.0 / texels;
            assert!(
                (got - target).abs() <= budget,
                "{name} at {} texels: coverage {got} against {target} at level 0",
                level.resolution
            );
        }
    }
}

#[test]
fn a_narrow_leaf_does_not_thin_away_with_distance() {
    // Eight texels across at level 0 with a soft edge: by 32 texels it is a
    // quarter of a texel of mean opacity wide, which a box filter puts under
    // the line everywhere.
    let level0 = planes(&soft_leaf(0.03, 0.012));
    let opacity0 = level0.opacity.as_deref().expect("a leaf binds opacity");
    assert_eq!(
        coverage(&box_filtered(opacity0, N, 3)),
        0.0,
        "a plain box filter loses the leaf, which is what this test is about"
    );
    for level in level0.mips().iter().filter(|level| level.resolution >= 8) {
        let opacity = level.opacity.as_deref().expect("every level carries it");
        assert!(
            coverage(opacity) > 0.0,
            "{} texels drew none of the leaf",
            level.resolution
        );
    }

    // And the bytes a renderer samples say the same: every level's alpha
    // reaches the line somewhere.
    let (library, params) = (MaterialGraphLibrary::default(), BTreeMap::new());
    let set =
        bake(&request(&soft_leaf(0.03, 0.012), &library, &params, true)).expect("a leaf bakes");
    assert_eq!(set.base_color.mips.len(), 9);
    // The first eight-bit code at or over one half, which is 127.5 codes.
    let line = 128_u8;
    assert!(f32::from(line) / 255.0 >= COVERAGE_CUTOFF);
    for (index, level) in set.base_color.mips.iter().enumerate().take(6) {
        assert!(
            level
                .as_chunks::<4>()
                .0
                .iter()
                .any(|texel| texel[3] >= line),
            "level {index} encodes none of the leaf"
        );
    }
}

#[test]
fn transparent_texels_do_not_bleed_into_the_leaf() {
    let chain = planes(&leaf(0.02)).mips();
    for level in chain.iter().skip(1) {
        let opacity = level.opacity.as_deref().expect("every level carries it");
        for (colour, alpha) in level.base_color.iter().zip(opacity) {
            if *alpha > 0.0 {
                // Weighted by opacity, so a texel any of the leaf reached is
                // the leaf's colour and none of the magenta beside it.
                for (got, want) in colour.iter().zip(LEAF) {
                    assert!(
                        (got - want).abs() < 1e-5,
                        "{} texels: {colour:?} at alpha {alpha}",
                        level.resolution
                    );
                }
            } else {
                // A footprint with nothing in it takes the plain mean, which is
                // the outside colour, and which the cut discards anyway.
                for (got, want) in colour.iter().zip(OUTSIDE) {
                    assert!((got - want).abs() < 1e-5, "{colour:?}");
                }
            }
        }
    }
}

#[test]
fn a_level_covered_nowhere_stays_covered_nowhere() {
    // Opacity everywhere under the line: level 0 draws nothing, and a chain
    // that scaled its way to coverage would draw what was never there.
    let graph = MaterialGraph::builder("test:mist")
        .output(PbrOutput::new().opacity(Input::float(COVERAGE_CUTOFF * 0.5)))
        .into_graph();
    for level in planes(&graph).mips() {
        let opacity = level.opacity.as_deref().expect("every level carries it");
        assert_eq!(coverage(opacity), 0.0, "{} texels", level.resolution);
    }
}

#[test]
fn opacity_is_a_channel_a_subgraph_can_read() {
    let mut library = MaterialGraphLibrary::default();
    library.insert(leaf(0.24));
    let reader = MaterialGraph::builder("test:reads-leaf")
        .node(
            "mask",
            Subgraph::new("test:leaf").output(SurfaceOutput::Opacity),
        )
        .output(PbrOutput::new().roughness("mask"))
        .into_graph();
    let params = BTreeMap::new();
    let (read, _) = rasterise(&request(&reader, &library, &params, false))
        .expect("a graph reading another's opacity bakes");
    let own = planes(&leaf(0.24));
    assert_eq!(Some(read.roughness), own.opacity);

    // And one with nothing to read is refused, as a missing height is.
    library.insert(
        MaterialGraph::builder("test:solid")
            .output(PbrOutput::new())
            .into_graph(),
    );
    let refused = MaterialGraph::builder("test:reads-solid")
        .node(
            "mask",
            Subgraph::new("test:solid").output(SurfaceOutput::Opacity),
        )
        .output(PbrOutput::new().roughness("mask"))
        .into_graph();
    let error = refused
        .build_in(&library)
        .expect_err("a graph with no opacity has none to read");
    assert!(error.to_string().contains("opacity"), "{error}");
}

#[test]
fn opacity_tiles_like_every_other_output() {
    // A noise turned by less than a quarter does not meet itself at the seam,
    // and an output that does not tile is refused by name wherever it is bound.
    let graph = MaterialGraph::builder("test:seamed")
        .node("grain", Noise::value().period(4))
        .node("turned", Transform::new("grain").rotate(30.0))
        .output(PbrOutput::new().opacity("turned"))
        .into_graph();
    let error = graph.build().expect_err("a seamed opacity is refused");
    assert_eq!(error.path, "nodes[turned]");
    assert!(error.reason.contains("output must tile"), "{error}");
}

#[test]
fn a_compiled_shader_refuses_opacity_by_path() {
    let material = leaf(0.24).build().expect("a leaf builds");
    let error = partition(&material, &Target::shader_for(&material), N)
        .expect_err("a compiled cut-out is not written yet");
    assert_eq!(error.path, "output.opacity");
}

#[test]
fn a_graph_without_opacity_writes_none_into_its_interchange() {
    let text = ron::to_string(&leaf(0.24).output).expect("an output serialises");
    assert!(text.contains("opacity"), "{text}");
    let plain = ron::to_string(&PbrOutput::new()).expect("an output serialises");
    assert!(!plain.contains("opacity"), "{plain}");
    let back: PbrOutput = ron::from_str(&text).expect("and reads back");
    assert_eq!(back, leaf(0.24).output);
}
