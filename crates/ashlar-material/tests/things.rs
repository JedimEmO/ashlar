//! The props' surfaces: that each of the eleven graphs the things wear shows
//! what its name promises, measured on its bake at 512.
//!
//! The generic rules (tiling, lattice, lowering, WGSL) hold every library
//! graph in `tests/stdlib.rs` and `tests/wgsl.rs`. What is here is the one
//! claim per graph a stranger would check by eye: a weave repeats at its
//! thread, a twill runs on a diagonal, a stripe has its pitch, a page block
//! is striated and yellow at its edges, an atlas has sixteen distinct cells,
//! a strip lights the cells it says, and an end grain has rings.
#![allow(clippy::unwrap_used, reason = "fixtures built in the test")]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    reason = "texel counts and indices at a 512 bake, exact in an f32 and an i64"
)]
#![allow(
    clippy::float_cmp,
    reason = "a dark lens and a metal map are exactly zero and one by construction: \
              a margin would pass a strip that glows faintly where it should not"
)]
#![allow(
    clippy::many_single_char_names,
    reason = "r, g, b and x, y, z are the colour science's own names"
)]

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use ashlar_material::{
    MaterialGraph, ParamValue,
    bake::{BakeRequest, Planes, rasterise},
    stdlib,
};

/// Texels per repeat: the resolution every library definition bakes at.
const RESOLUTION: u32 = 512;

/// The eleven graphs this file is about.
const KEYS: [&str; 11] = [
    "library:linen-weave",
    "library:wool-twill",
    "library:ticking",
    "library:leather",
    "library:ripstop",
    "library:paper-block",
    "library:book-cloth",
    "library:joinery-oak",
    "library:moulded-polymer",
    "library:anodised-metal",
    "library:status-strip",
];

fn bake_at(graph: &MaterialGraph, params: &[(&str, f32)], resolution: u32) -> Planes {
    let library = stdlib::graphs();
    let params: BTreeMap<String, ParamValue> = params
        .iter()
        .map(|(name, value)| ((*name).to_owned(), ParamValue::Float(*value)))
        .collect();
    rasterise(&BakeRequest {
        graph,
        library: &library,
        params: &params,
        resolution,
        mips: false,
        threads: NonZeroUsize::new(4),
    })
    .unwrap()
    .0
}

fn bake(key: &str, params: &[(&str, f32)]) -> Planes {
    let graph = stdlib::graphs().get(key).unwrap().clone();
    bake_at(&graph, params, RESOLUTION)
}

/// A plane read at `(x, y)`, wrapped.
fn at(plane: &[f32], x: i64, y: i64) -> f32 {
    let n = i64::from(RESOLUTION);
    plane[(y.rem_euclid(n) * n + x.rem_euclid(n)) as usize]
}

/// The normalised autocorrelation of a wrapped plane at a shift of
/// `(dx, dy)` texels: one for a shift the plane repeats at.
fn autocorrelation(plane: &[f32], dx: i64, dy: i64) -> f32 {
    let mean = plane.iter().sum::<f32>() / plane.len() as f32;
    let variance = plane.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / plane.len() as f32;
    let n = i64::from(RESOLUTION);
    let mut sum = 0.0;
    for y in 0..n {
        for x in 0..n {
            sum += (at(plane, x, y) - mean) * (at(plane, x + dx, y + dy) - mean);
        }
    }
    sum / (n * n) as f32 / variance
}

/// The shortest shift in `lags`, along one axis, at which the plane
/// correlates with itself within a fiftieth of the best: its period, rather
/// than a multiple of it that rounding happened to favour.
fn dominant_lag(plane: &[f32], along_u: bool, lags: std::ops::RangeInclusive<i64>) -> (i64, f32) {
    let scores: Vec<(i64, f32)> = lags
        .map(|lag| {
            let (dx, dy) = if along_u { (lag, 0) } else { (0, lag) };
            (lag, autocorrelation(plane, dx, dy))
        })
        .collect();
    let best = scores.iter().map(|s| s.1).fold(f32::MIN, f32::max);
    scores.into_iter().find(|s| s.1 >= best - 0.02).unwrap()
}

fn luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// CIELAB of a linear RGB colour, D65.
fn lab(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.950_47;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.088_83;
    let f = |t: f32| {
        if t > 0.008_856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    [
        116.0 * f(y) - 16.0,
        500.0 * (f(x) - f(y)),
        200.0 * (f(y) - f(z)),
    ]
}

fn delta_e(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (a, b) = (lab(a), lab(b));
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The mean colour of the texels `x0..x1` by `y0..y1`.
fn mean_colour(plane: &[[f32; 3]], x0: u32, x1: u32, y0: u32, y1: u32) -> [f32; 3] {
    let mut sum = [0.0; 3];
    for y in y0..y1 {
        for x in x0..x1 {
            let texel = plane[(y * RESOLUTION + x) as usize];
            for c in 0..3 {
                sum[c] += texel[c];
            }
        }
    }
    let count = ((x1 - x0) * (y1 - y0)) as f32;
    sum.map(|s| s / count)
}

#[test]
fn every_props_graph_bakes_the_same_bytes_twice() {
    for key in KEYS {
        let graph = stdlib::graphs().get(key).unwrap().clone();
        let first = bake_at(&graph, &[], 256);
        let second = bake_at(&graph, &[], 256);
        let bits = |planes: &Planes| {
            let mut out: Vec<u32> = planes
                .base_color
                .iter()
                .flatten()
                .chain(&planes.roughness)
                .chain(&planes.metallic)
                .chain(planes.height.iter().flatten())
                .map(|v| v.to_bits())
                .collect();
            out.extend(
                planes
                    .emissive
                    .iter()
                    .flatten()
                    .flatten()
                    .map(|v| v.to_bits()),
            );
            out
        };
        assert_eq!(bits(&first), bits(&second), "{key} bakes differently twice");
    }
}

/// Texels a thread of the linen and the wool takes at 512: 128 threads a
/// repeat.
const THREAD: i64 = 4;

#[test]
fn linen_weave_relief_repeats_at_its_thread_pitch_both_ways() {
    let height = bake("library:linen-weave", &[]).height.unwrap();
    for along_u in [true, false] {
        let (lag, strength) = dominant_lag(&height, along_u, 2..=12);
        assert!(
            lag % THREAD == 0,
            "the weave repeats every {lag} texels along {}, not at a {THREAD}-texel thread",
            if along_u { "U" } else { "V" }
        );
        assert!(strength > 0.3, "the weave barely repeats: {strength}");
    }
}

#[test]
fn wool_twill_runs_on_a_diagonal_and_linen_does_not() {
    let skew = |key: &str| {
        let height = bake(key, &[]).height.unwrap();
        autocorrelation(&height, THREAD, THREAD) - autocorrelation(&height, THREAD, -THREAD)
    };
    let twill = skew("library:wool-twill");
    assert!(
        twill.abs() > 0.2,
        "the twill correlates alike along both diagonals: {twill}"
    );
    let plain = skew("library:linen-weave");
    assert!(
        plain.abs() < 0.05,
        "a plain weave should have no diagonal, and the measure finds {plain}"
    );
}

#[test]
fn ticking_stripes_repeat_at_their_pitch_across_u_and_not_along_v() {
    let planes = bake("library:ticking", &[]);
    let n = RESOLUTION as usize;
    let lum: Vec<f32> = planes.base_color.iter().copied().map(luminance).collect();
    // The mean of each column, as one row repeated, and of each row, as one
    // column repeated, so the autocorrelation reads one axis alone.
    let mut columns = vec![0.0; n * n];
    let mut rows = vec![0.0; n * n];
    for x in 0..n {
        let mean = (0..n).map(|y| lum[y * n + x]).sum::<f32>() / n as f32;
        for y in 0..n {
            columns[y * n + x] = mean;
        }
    }
    for y in 0..n {
        let mean = lum[y * n..(y + 1) * n].iter().sum::<f32>() / n as f32;
        for x in 0..n {
            rows[y * n + x] = mean;
        }
    }
    // Thirty-two stripes a repeat: sixteen texels.
    let (lag, strength) = dominant_lag(&columns, true, 6..=40);
    assert_eq!(lag, 16, "the stripes repeat every {lag} texels across U");
    assert!(strength > 0.8, "the stripe pitch is weak: {strength}");
    let spread = |plane: &[f32]| {
        let mean = plane.iter().sum::<f32>() / plane.len() as f32;
        plane.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / plane.len() as f32
    };
    assert!(
        spread(&columns) > 20.0 * spread(&rows),
        "the stripes vary along V as much as across U"
    );

    let plain = bake("library:ticking", &[("stripes", 0.0)]);
    let lum: Vec<f32> = plain.base_color.iter().copied().map(luminance).collect();
    let mut flat = vec![0.0; n * n];
    for x in 0..n {
        let mean = (0..n).map(|y| lum[y * n + x]).sum::<f32>() / n as f32;
        for y in 0..n {
            flat[y * n + x] = mean;
        }
    }
    assert!(
        spread(&flat) * 20.0 < spread(&columns),
        "with no stripes the ground still stripes"
    );
}

#[test]
fn paper_block_is_striated_along_u_and_yellower_at_its_u_edges() {
    let planes = bake("library:paper-block", &[]);
    let height = planes.height.unwrap();
    let n = i64::from(RESOLUTION);
    let (mut along_u, mut along_v) = (0.0, 0.0);
    for y in 0..n {
        for x in 0..n {
            along_u += (at(&height, x + 1, y) - at(&height, x, y)).abs();
            along_v += (at(&height, x, y + 1) - at(&height, x, y)).abs();
        }
    }
    assert!(
        along_u > 3.0 * along_v,
        "the leaves are not striated along U: {along_u} against {along_v} along V"
    );

    let yellowness = |x0: u32, x1: u32| {
        let [r, g, b] = mean_colour(&planes.base_color, x0, x1, 0, RESOLUTION);
        f32::midpoint(r, g) - b
    };
    let edges = f32::midpoint(yellowness(0, 32), yellowness(RESOLUTION - 32, RESOLUTION));
    let middle = yellowness(RESOLUTION / 2 - 32, RESOLUTION / 2 + 32);
    assert!(
        edges > middle + 0.03,
        "the outer leaves are not yellower: {edges} at the edges, {middle} in the middle"
    );
}

#[test]
fn book_cloth_has_sixteen_distinct_cells_whose_corners_are_their_own() {
    let planes = bake("library:book-cloth", &[]);
    let cell = RESOLUTION / 4;
    let means: Vec<[f32; 3]> = (0..16)
        .map(|i| {
            let (x0, y0) = ((i % 4) * cell, (i / 4) * cell);
            mean_colour(&planes.base_color, x0, x0 + cell, y0, y0 + cell)
        })
        .collect();
    for i in 0..16 {
        for j in i + 1..16 {
            let difference = delta_e(means[i], means[j]);
            assert!(
                difference > 6.0,
                "cells {i} and {j} differ by only {difference} in CIELAB"
            );
        }
    }
    // A patch just inside each corner, clear of the rubbed corner, the tooled
    // frame and the spine: the colour a cover shows at its corner, which must
    // be its own cell's and not a neighbour's bleeding across.
    let (near, far) = (cell / 10, cell / 4);
    for (i, mean) in means.iter().enumerate() {
        let (x0, y0) = ((i as u32 % 4) * cell, (i as u32 / 4) * cell);
        for (cx, cy) in [(false, false), (true, false), (false, true), (true, true)] {
            let span = |origin: u32, flip: bool| {
                if flip {
                    (origin + cell - far, origin + cell - near)
                } else {
                    (origin + near, origin + far)
                }
            };
            let (xa, xb) = span(x0, cx);
            let (ya, yb) = span(y0, cy);
            let corner = mean_colour(&planes.base_color, xa, xb, ya, yb);
            let own = delta_e(corner, *mean);
            assert!(
                own < 6.0,
                "cell {i}'s corner is {own} from the cell's own mean"
            );
            for (j, other) in means.iter().enumerate() {
                if j != i {
                    assert!(
                        delta_e(corner, *other) > own,
                        "cell {i}'s corner reads as cell {j}"
                    );
                }
            }
        }
    }
}

#[test]
fn status_strip_lights_exactly_its_lit_columns() {
    let lit = 5;
    let planes = bake("library:status-strip", &[("lit", lit as f32)]);
    let emissive = planes.emissive.unwrap();
    let cell = RESOLUTION / 16;
    for row in [0, 7, 15] {
        let y = row * cell + cell / 2;
        for column in 0..16 {
            let x = column * cell + cell / 2;
            let glow = luminance(emissive[(y * RESOLUTION + x) as usize]);
            if column < lit {
                assert!(glow > 0.3, "cell {column} of row {row} is dark: {glow}");
            } else {
                assert!(glow == 0.0, "cell {column} of row {row} glows: {glow}");
            }
        }
        // And the gap between two lit lenses is dark.
        let gap = luminance(emissive[(y * RESOLUTION + cell) as usize]);
        assert!(gap == 0.0, "the housing between lenses glows: {gap}");
    }
}

#[test]
fn anodised_metal_is_a_metal_with_its_highlight_along_u() {
    let definitions = stdlib::materials();
    let metal = &definitions.materials["library:anodised-metal"];
    let anisotropy = metal.anisotropy.expect("anodised metal sets anisotropy");
    assert!(anisotropy.strength > 0.5, "{anisotropy:?}");
    assert!(
        anisotropy.rotation.abs() < 1e-6,
        "{anisotropy:?} is not along U"
    );
    let planes = bake("library:anodised-metal", &[]);
    assert!(planes.metallic.iter().all(|m| *m == 1.0));
}

/// Texels from one growth ring to the next along a ray from the pith: eighty
/// rings across the repeat, which the graph swings a sixth either way by the
/// year, so a ray's period is within a texel and a half of it.
const RING: f32 = 512.0 / 80.0;
const RING_SWING: f32 = 1.5;

#[test]
fn joinery_oak_end_grain_has_rings_round_its_pith() {
    let ray_period = |end_grain: f32| {
        let planes = bake(
            "library:joinery-oak",
            &[("end_grain", end_grain), ("checks", 0.0)],
        );
        let height = planes.height.unwrap();
        // The pith sits in the middle of the repeat.
        let pith = i64::from(RESOLUTION) / 2;
        let mut best = Vec::new();
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let profile: Vec<f32> = (16..120)
                .map(|step| at(&height, pith + dx * step, pith + dy * step))
                .collect();
            let mean = profile.iter().sum::<f32>() / profile.len() as f32;
            let variance =
                profile.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / profile.len() as f32;
            let correlation = |lag: usize| {
                profile
                    .iter()
                    .zip(&profile[lag..])
                    .map(|(a, b)| (a - mean) * (b - mean))
                    .sum::<f32>()
                    / (profile.len() - lag) as f32
                    / variance
            };
            best.push(
                (3..=12)
                    .map(|lag| (lag, correlation(lag)))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap(),
            );
        }
        best
    };
    for (lag, strength) in ray_period(1.0) {
        assert!(
            (lag as f32 - RING).abs() <= RING_SWING,
            "the rings repeat every {lag} texels along a ray, not every {RING}"
        );
        assert!(strength > 0.3, "the rings are faint: {strength}");
    }
    // Side grain has no rings round that point: whatever repeats along a ray
    // there is not a ring.
    let side = ray_period(0.0);
    assert!(
        side.iter()
            .any(|(lag, strength)| (*lag as f32 - RING).abs() > RING_SWING || *strength < 0.3),
        "side grain shows the end grain's rings: {side:?}"
    );
}
