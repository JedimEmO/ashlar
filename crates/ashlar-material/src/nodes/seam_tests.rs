//! Continuity checks for the pointwise nodes the hero surfaces brought in.
//!
//! The crate's tiling property tests compare a field at `u = 0` with the same
//! field at `u = 1`. Every one of these generators begins by taking `fract` of
//! its coordinate, so those two reads are the same arithmetic on the same
//! number and agree whatever the lattice does. What a seam actually is in a
//! bake is two *neighbouring* texels, the last of one repeat and the first of
//! the next, and a lattice that does not close shows up as a step between
//! them. So the claim here is the one a viewer sees: across the seam, a
//! continuous field moves about as far as it does between the neighbours just
//! either side of the seam.
//!
//! The comparison is with the steps beside the seam, not with the steepest
//! step anywhere on the line. A wood grain with crisp rings steps half its
//! range between two texels somewhere on most lines, so a bound taken from the
//! whole line would let a seam jump almost as large as the field pass.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test; a failure is a test failure"
)]

use super::{
    AnisotropicStreak, HammeredMetal, HammeredOutput, Shape, ShapeKind, Splatter, SplatterOutput,
    StreakDirection, WoodGrain, WoodOutput,
};
use crate::{
    MaterialGraph, Node, PbrOutput,
    interp::{Inputs, Interpreter},
    ir::{Ir, Target, lower},
};

/// Samples along one line of a seam scan.
const STEPS: u16 = 1024;

/// Samples along one line of a scan for a step inside the repeat, fine enough
/// that a steep but continuous field moves a few hundredths between them and a
/// jump stays a jump.
const FINE_STEPS: u16 = 4096;

/// One node read through the roughness port, lowered for the bake.
fn roughness_of(node: impl Into<Node>, extra: &[(&str, Node)]) -> Ir {
    let mut builder = MaterialGraph::builder("test:seam");
    for (id, node) in extra {
        builder = builder.node(*id, node.clone());
    }
    let material = builder
        .node("n", node)
        .output(PbrOutput::new().roughness("n"))
        .build()
        .unwrap();
    lower(&material, Target::Bake).unwrap()
}

/// The field at one coordinate.
fn at(ir: &Ir, uv: [f32; 2]) -> f32 {
    let root = ir.root("roughness").unwrap();
    Interpreter::new(ir)
        .eval(uv, &Inputs::default(), root)
        .unwrap()[0]
}

/// The texel centre `index` of a line `steps` texels long.
fn centre(index: u16, steps: u16) -> f32 {
    (f32::from(index) + 0.5) / f32::from(steps)
}

/// How many neighbour steps on each side of the seam the seam step is held to.
const BESIDE: usize = 3;

/// The steps between neighbours along one line of `steps` samples.
struct Line {
    /// The largest step anywhere inside the repeat.
    inside: f32,
    /// The largest of the [`BESIDE`] steps on each side of the seam.
    beside: f32,
    /// The step across the seam, from the last sample to the first.
    across: f32,
}

/// Walk one line of `steps` samples through `ir`.
///
/// `across_v` picks the axis the line runs along: `false` walks `u` at a fixed
/// `v`, `true` walks `v` at a fixed `u`.
fn steps_along(ir: &Ir, fixed: f32, across_v: bool, steps: u16) -> Line {
    let read = |t: f32| {
        if across_v {
            at(ir, [fixed, t])
        } else {
            at(ir, [t, fixed])
        }
    };
    let line: Vec<f32> = (0..steps).map(|index| read(centre(index, steps))).collect();
    let step = |pair: &[f32]| (pair[1] - pair[0]).abs();
    let inside = line.windows(2).map(step).fold(0.0_f32, f32::max);
    let last = line.len() - 1;
    let beside = line[..=BESIDE]
        .windows(2)
        .chain(line[last - BESIDE..].windows(2))
        .map(step)
        .fold(0.0_f32, f32::max);
    let across = (line[0] - line[last]).abs();
    Line {
        inside,
        beside,
        across,
    }
}

/// Fail if any line across either seam of `ir`, walked in `steps` samples,
/// steps further over the seam than half again the steps beside it, plus
/// `slack`.
///
/// A continuous field's seam step is a neighbour step like the ones next to
/// it, so the half again only has to cover a field whose slope turns at the
/// seam, and `slack` a line where the field is flat on both sides.
fn assert_closes(name: &str, ir: &Ir, steps: u16, slack: f32) {
    for fixed in [0.071, 0.293, 0.517, 0.836] {
        for across_v in [false, true] {
            let line = steps_along(ir, fixed, across_v, steps);
            let axis = if across_v { "v" } else { "u" };
            assert!(
                line.across <= line.beside * 1.5 + slack,
                "{name}: across the {axis} seam at {fixed} the field steps {}, where the steps \
                 beside the seam are at most {}",
                line.across,
                line.beside
            );
        }
    }
}

#[test]
fn the_new_generators_are_continuous_across_both_seams() {
    let cases: [(&str, Node); 8] = [
        (
            "WoodGrain grain",
            WoodGrain::new()
                .periods(2, 3)
                .rings(8)
                .knot_count(2)
                .seed(5)
                .into(),
        ),
        (
            "WoodGrain rings",
            WoodGrain::new()
                .periods(3, 2)
                .knot_count(3)
                .knot_radius(0.3)
                .output(WoodOutput::Rings)
                .seed(9)
                .into(),
        ),
        (
            // Two soft rings bent round knots in both axes: the field moves a
            // few thousandths between samples everywhere, so a knot or wobble
            // that does not wrap stands out against any line.
            "WoodGrain soft rings",
            WoodGrain::new()
                .periods(2, 2)
                .rings(2)
                .ring_sharpness(0.0)
                .knot_count(2)
                .knot_radius(0.3)
                .output(WoodOutput::Rings)
                .seed(7)
                .into(),
        ),
        (
            "AnisotropicStreak along u",
            AnisotropicStreak::new()
                .periods(3, 2)
                .stretch(8)
                .direction(StreakDirection::AlongU)
                .into(),
        ),
        (
            "AnisotropicStreak along v",
            AnisotropicStreak::new()
                .periods(2, 5)
                .stretch(12)
                .direction(StreakDirection::AlongV)
                .seed(3)
                .into(),
        ),
        (
            "HammeredMetal height",
            HammeredMetal::new()
                .periods(6, 5)
                .bevel_smoothness(0.4)
                .seed(2)
                .into(),
        ),
        (
            "HammeredMetal ridges",
            HammeredMetal::new()
                .periods(5, 7)
                .bevel_smoothness(0.6)
                .output(HammeredOutput::RidgeMask)
                .into(),
        ),
        (
            "Splatter height, staggered",
            Splatter::new("disc")
                .height("disc")
                .counts(4, 6)
                .scales(1.4, 1.6)
                .row_offset(0.5)
                .position_variation(0.3)
                .output(SplatterOutput::Height)
                .seed(4)
                .into(),
        ),
    ];
    let disc: Node = Shape::new(ShapeKind::Circle).size(0.3).edge(0.2).into();
    for (name, node) in cases {
        let ir = roughness_of(node, &[("disc", disc.clone())]);
        assert_closes(name, &ir, STEPS, 0.005);
    }
}

/// A splatter's rows are staggered by the row's index, and the row above the
/// v seam is the last row: the stagger has to agree with the lattice hash on
/// which row that is, or the stamps reaching across the seam from below land a
/// third of a cell away from where the same stamps sit at the top.
///
/// Three rows is the smallest count where `floor(fract(-1 / 3) * 3)` comes out
/// as one rather than two in `f32`, so it is the count that showed the fault.
#[test]
fn a_splatter_stagger_closes_the_v_seam_over_three_rows() {
    let disc: Node = Shape::new(ShapeKind::Circle).size(0.3).edge(0.2).into();
    for (rows, offset) in [(3, 1.0 / 3.0), (6, 1.0 / 3.0), (5, 0.4), (7, 1.0 / 7.0)] {
        let splatter = Splatter::new("disc")
            .height("disc")
            .counts(4, rows)
            .scales(1.0, 1.8)
            .row_offset(offset)
            .output(SplatterOutput::Height);
        let ir = roughness_of(splatter, &[("disc", disc.clone())]);
        assert_closes(
            &format!("{rows} rows staggered {offset}"),
            &ir,
            STEPS,
            0.005,
        );
    }
}

/// A knot's rings bend by how far a texel is from the knot *in that knot's
/// own radius*, so the knot that bends a texel is the one it is nearest by
/// that measure. Choosing by raw distance and then dividing by the chosen
/// knot's radius makes the bend jump where two knots of different sizes are
/// equally far away, which is a step in the rings inside the plank. The same
/// scan holds the rings to their neighbours across both seams.
#[test]
fn wood_rings_bend_continuously_between_knots_of_different_sizes() {
    for seed in [1, 7, 41] {
        let wood = WoodGrain::new()
            .periods(1, 1)
            .rings(2)
            .ring_sharpness(0.0)
            .distortion(0.0)
            .knot_count(2)
            .knot_radius(0.45)
            .output(WoodOutput::Rings)
            .seed(seed);
        let ir = roughness_of(wood, &[]);
        let mut worst = 0.0_f32;
        for fixed in [0.11, 0.27, 0.43, 0.61, 0.79, 0.93] {
            for across_v in [false, true] {
                worst = worst.max(steps_along(&ir, fixed, across_v, FINE_STEPS).inside);
            }
        }
        assert_closes(&format!("seed {seed}"), &ir, FINE_STEPS, 0.002);
        // Two rings over the plank, soft-shouldered, bent by a few rings
        // about a knot: three hundredths a sample at worst at this scan, and
        // a jump in the bend is most of a ring.
        assert!(
            worst < 0.08,
            "seed {seed}: the rings step {worst} between neighbouring texels"
        );
    }
}
