//! The yard's, the kitchen's and the walls' surfaces: that each of the eight
//! graphs the populated settlement adds shows what its name promises,
//! measured on its bake at 512.
//!
//! The generic rules (tiling, lattice, lowering, WGSL) hold them in
//! `tests/stdlib.rs` with every other library graph. What is here is the
//! claim per graph a stranger would check by eye: a withy is round, straw
//! and rope run the way they are laid, a wall's voids are dark, five foods
//! are five colours, old wood goes grey, and the two atlases hold eight
//! pictures each that keep to their own cells.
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
    reason = "a bezel's glow is exactly zero by construction: a margin would pass a \
              neighbour bleeding faintly into it"
)]
#![allow(
    clippy::many_single_char_names,
    reason = "r, g, b and x, y, z are the colour science's own names"
)]

mod common;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use ashlar_material::{
    MaterialGraph, ParamValue, PbrOutput, SurfaceOutput,
    bake::{BakeRequest, Planes, rasterise},
    ir::Target,
    luminance,
    nodes::Subgraph,
    partition::partition,
    stdlib,
};

/// Texels per repeat: the resolution every library definition bakes at.
const RESOLUTION: u32 = 512;

/// The eight graphs this file is about.
const KEYS: [&str; 8] = [
    "library:wicker",
    "library:straw",
    "library:weathered-wood",
    "library:rope",
    "library:drystone",
    "library:produce",
    "library:screen",
    "library:painted-canvas",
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

/// One of a graph's extras, baked into the roughness of a probe so it can be
/// read, with the graph's parameters bound as given.
fn extra(key: &str, name: &str, params: &[(&str, f32)]) -> Vec<f32> {
    let mut instance = Subgraph::new(key).output(SurfaceOutput::Extra(name.into()));
    for (param, value) in params {
        instance = instance.param(*param, ParamValue::Float(*value));
    }
    let probe = MaterialGraph::builder("test:probe")
        .node("read", instance)
        .output(PbrOutput::new().roughness("read"))
        .into_graph();
    bake_at(&probe, &[], RESOLUTION).roughness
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

/// The summed differences between neighbouring texels along each axis:
/// `[along U, along V]`.
fn gradient(plane: &[f32]) -> [f32; 2] {
    let n = i64::from(RESOLUTION);
    let (mut along_u, mut along_v) = (0.0, 0.0);
    for y in 0..n {
        for x in 0..n {
            along_u += (at(plane, x + 1, y) - at(plane, x, y)).abs();
            along_v += (at(plane, x, y + 1) - at(plane, x, y)).abs();
        }
    }
    [along_u, along_v]
}

#[test]
fn each_new_graph_bakes_the_same_twice() {
    for key in KEYS {
        let graph = stdlib::graphs().get(key).unwrap().clone();
        let first = bake_at(&graph, &[], RESOLUTION);
        let second = bake_at(&graph, &[], RESOLUTION);
        let bits = |planes: &Planes| {
            let mut out: Vec<u32> = planes
                .base_color
                .iter()
                .flatten()
                .chain(&planes.roughness)
                .chain(&planes.metallic)
                .chain(&planes.occlusion)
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

/// Images a compiled material may bind.
const SHADER_IMAGES: usize = 8;

#[test]
fn each_new_graph_compiles_as_a_shader_with_every_parameter_live() {
    // The GPU conformance test compiles every shipped graph with every
    // parameter live and compares it with the bake; a graph that binds more
    // than a shader may is refused there before anything is compared. This is
    // that refusal, held without a GPU.
    let library = stdlib::graphs();
    let mut refused = Vec::new();
    for key in KEYS {
        let material = library.build(key).unwrap();
        let live = material
            .graph()
            .params
            .iter()
            .map(|param| param.name.clone())
            .collect();
        match partition(&material, &Target::Shader { live }, RESOLUTION) {
            Ok(split) if split.images() <= SHADER_IMAGES => {}
            Ok(split) => refused.push(format!("{key} binds {} images", split.images())),
            Err(error) => refused.push(format!("{key}: {error}")),
        }
    }
    assert!(refused.is_empty(), "with everything live: {refused:#?}");
}

/// How much larger the step across a repeat's seam may be than the mean step
/// between two neighbouring texels anywhere else.
const SEAM_ALLOWANCE: f32 = 3.0;

#[test]
fn each_new_graph_tiles_seamlessly() {
    let n = i64::from(RESOLUTION);
    for key in KEYS {
        // Every selector's setting, since each draws something else.
        let settings: &[&[(&str, f32)]] = match key {
            "library:wicker" => &[
                &[("pattern", 0.0)],
                &[("pattern", 1.0)],
                &[("pattern", 2.0)],
            ],
            "library:straw" => &[&[("form", 0.0)], &[("form", 1.0)], &[("form", 2.0)]],
            "library:weathered-wood" => {
                &[&[("finish", 0.0)], &[("finish", 1.0)], &[("finish", 2.0)]]
            }
            "library:produce" => &[
                &[("kind", 0.0)],
                &[("kind", 1.0)],
                &[("kind", 2.0)],
                &[("kind", 3.0)],
                &[("kind", 4.0)],
            ],
            _ => &[&[]],
        };
        for params in settings {
            let planes = bake(key, params);
            let mut fields: Vec<(&str, Vec<f32>)> = vec![
                (
                    "colour",
                    planes.base_color.iter().copied().map(luminance).collect(),
                ),
                ("roughness", planes.roughness.clone()),
            ];
            if let Some(height) = &planes.height {
                fields.push(("height", height.clone()));
            }
            if let Some(emissive) = &planes.emissive {
                fields.push((
                    "emissive",
                    emissive.iter().copied().map(luminance).collect(),
                ));
            }
            for (name, plane) in &fields {
                for along_u in [true, false] {
                    let step = |a: i64, b: i64| {
                        (0..n)
                            .map(|t| {
                                let (x0, y0, x1, y1) =
                                    if along_u { (a, t, b, t) } else { (t, a, t, b) };
                                (at(plane, x0, y0) - at(plane, x1, y1)).abs()
                            })
                            .sum::<f32>()
                            / n as f32
                    };
                    let seam = step(n - 1, 0);
                    let mean = (0..n - 1).map(|a| step(a, a + 1)).sum::<f32>() / (n - 1) as f32;
                    // The quarter lines are lattice lines too, so a pattern
                    // that breaks at every cell (a row of withies, an atlas's
                    // cell) steps there as it steps at the seam.
                    let inside = [n / 4, n / 2, 3 * n / 4]
                        .into_iter()
                        .map(|a| step(a - 1, a))
                        .fold(mean, f32::max);
                    assert!(
                        seam <= SEAM_ALLOWANCE * inside + 1e-4,
                        "{key} {params:?}: the {name} steps {seam} across the seam along {}, \
                         against {inside} between neighbours",
                        if along_u { "U" } else { "V" }
                    );
                }
            }
        }
    }
}

/// Checks one atlas: that its eight cells differ, that each keeps a margin
/// of its own where no neighbour reaches, and that each draws something.
fn atlas_cells(planes: &[f32], margin: [u32; 2], what: &str) -> Vec<Vec<f32>> {
    let (cw, ch) = (RESOLUTION / 4, RESOLUTION / 2);
    let mut cells = Vec::new();
    for i in 0..8 {
        let (x0, y0) = ((i % 4) * cw, (i / 4) * ch);
        let mut cell = Vec::with_capacity((cw * ch) as usize);
        for y in y0..y0 + ch {
            for x in x0..x0 + cw {
                cell.push(planes[(y * RESOLUTION + x) as usize]);
            }
        }
        // The margin: the outer texels on all four sides.
        for y in 0..ch {
            for x in 0..cw {
                let edge =
                    x < margin[0] || x >= cw - margin[0] || y < margin[1] || y >= ch - margin[1];
                if edge {
                    let value = cell[(y * cw + x) as usize];
                    assert!(
                        value == cell[0],
                        "{what}: cell {i}'s margin at ({x}, {y}) is {value}, not {}",
                        cell[0]
                    );
                }
            }
        }
        cells.push(cell);
    }
    // Every margin is the same, so a neighbour's edge never shows in a cell.
    for (i, cell) in cells.iter().enumerate() {
        assert!(
            cell[0] == cells[0][0],
            "{what}: cell {i}'s margin differs from cell 0's"
        );
    }
    for i in 0..8 {
        for j in i + 1..8 {
            let difference = cells[i]
                .iter()
                .zip(&cells[j])
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>()
                / cells[i].len() as f32;
            assert!(
                difference > 0.02,
                "{what}: cells {i} and {j} differ by only {difference} a texel"
            );
        }
    }
    cells
}

#[test]
fn the_screen_and_canvas_atlases_have_eight_distinct_cells_whose_corners_are_their_own() {
    assert_eq!(stdlib::SCREEN_CELLS, 8);
    assert_eq!(stdlib::CANVAS_CELLS, 8);

    // The screen: its bezel is one glyph of 32 and one line of 16, which at
    // 512 is four texels across a cell and sixteen up it; none of it glows.
    let screen = bake("library:screen", &[]);
    let glow: Vec<f32> = screen
        .emissive
        .unwrap()
        .iter()
        .copied()
        .map(luminance)
        .collect();
    let cells = atlas_cells(&glow, [3, 15], "screen");
    for (i, cell) in cells.iter().enumerate() {
        assert!(cell[0] == 0.0, "the screen's bezel glows in cell {i}");
        let lit = cell.iter().filter(|v| **v > 0.05).count() as f32 / cell.len() as f32;
        assert!(
            (0.02..0.6).contains(&lit),
            "cell {i} of the screen lights {lit} of itself"
        );
    }

    // The canvas: its tacking edge is a fiftieth of the cell, two and a half
    // texels across and five up.
    let canvas = bake("library:painted-canvas", &[]);
    let colour = &canvas.base_color;
    for channel in 0..3 {
        let plane: Vec<f32> = colour.iter().map(|c| c[channel]).collect();
        atlas_cells(&plane, [2, 4], "canvas");
    }
    let (cw, ch) = (RESOLUTION / 4, RESOLUTION / 2);
    let means: Vec<[f32; 3]> = (0..8)
        .map(|i| {
            let (x0, y0) = ((i % 4) * cw, (i / 4) * ch);
            mean_colour(colour, x0 + 4, x0 + cw - 4, y0 + 8, y0 + ch - 8)
        })
        .collect();
    for i in 0..8 {
        for j in i + 1..8 {
            let difference = common::delta_e(means[i], means[j]);
            assert!(
                difference > 6.0,
                "paintings {i} and {j} differ by only {difference} in CIELAB"
            );
        }
    }
}

/// Texels a withy takes at 512: 32 withies a repeat.
const WITHY: i64 = 16;

#[test]
fn wicker_withies_read_as_rounds_in_the_height() {
    // Stake-and-strand with eight stakes a repeat, and wattle with four:
    // columns a quarter of a spacing off a stake, where no stake shows.
    for (pattern, stakes) in [(0.0, 8), (2.0, 4)] {
        let height = bake("library:wicker", &[("pattern", pattern)])
            .height
            .unwrap();
        let spacing = i64::from(RESOLUTION) / stakes;
        let columns: Vec<i64> = (0..stakes)
            .flat_map(|k| [k * spacing + spacing / 4, k * spacing + 3 * spacing / 4])
            .collect();
        for row in 0..i64::from(RESOLUTION) / WITHY {
            let y0 = row * WITHY;
            // The column where this withy stands furthest forward.
            let x = *columns
                .iter()
                .max_by(|a, b| at(&height, **a, y0 + 8).total_cmp(&at(&height, **b, y0 + 8)))
                .unwrap();
            let profile: Vec<f32> = (0..WITHY).map(|t| at(&height, x, y0 + t)).collect();
            let crown = profile[6..10].iter().copied().fold(f32::MIN, f32::max);
            let peak = profile.iter().copied().fold(f32::MIN, f32::max);
            let edge = profile[0].min(profile[15]);
            assert!(
                crown >= peak - 0.02,
                "pattern {pattern}, withy {row}: the crown {crown} is not the top {peak}"
            );
            assert!(
                crown - edge > 0.3,
                "pattern {pattern}, withy {row} stands only {} over its gap",
                crown - edge
            );
            // A round section is well up its side a third of the way across;
            // a ridge or a flat band is not.
            for t in [5, 10] {
                let up = (profile[t] - edge) / (crown - edge);
                assert!(
                    (0.75..1.02).contains(&up),
                    "pattern {pattern}, withy {row} is {up} of the way up at texel {t}: \
                     not round {profile:?}"
                );
            }
        }
    }
}

#[test]
fn straw_runs_along_u() {
    for form in [0.0, 1.0, 2.0] {
        let planes = bake("library:straw", &[("form", form)]);
        let colour: Vec<f32> = planes.base_color.iter().copied().map(luminance).collect();
        for (name, plane) in [("height", planes.height.unwrap()), ("colour", colour)] {
            let [along_u, along_v] = gradient(&plane);
            assert!(
                along_v > 2.5 * along_u,
                "form {form}: the straw's {name} changes {along_u} along U against {along_v} \
                 along V, so it does not run along U"
            );
        }
    }
}

#[test]
fn rope_strands_follow_the_lay() {
    // Three strands round once, so at 512 a step of one texel along U moves
    // the strands `turns` texels round. `along` texels along, a strand laid
    // the other way round would be half a strand off.
    for (lay, turns, along) in [(0.04, 6, 7), (0.03, 8, 5), (0.08, 3, 14)] {
        let height = bake("library:rope", &[("lay", lay)]).height.unwrap();
        let with = autocorrelation(&height, along, -along * turns);
        let against = autocorrelation(&height, along, along * turns);
        assert!(
            with > 0.8,
            "at a lay of {lay} the strands do not run {turns} texels a texel: {with}"
        );
        assert!(
            with > against + 0.3,
            "at a lay of {lay} the strands run both ways alike: {with} with, {against} against"
        );
    }
}

#[test]
fn drystone_voids_are_darker_than_its_stones() {
    let planes = bake("library:drystone", &[]);
    let voids = extra("library:drystone", "voids", &[]);
    let (mut void_sum, mut void_n, mut stone_sum, mut stone_n) = (0.0, 0, 0.0, 0);
    for (colour, void) in planes.base_color.iter().zip(&voids) {
        if *void > 0.9 {
            void_sum += luminance(*colour);
            void_n += 1;
        } else if *void < 0.05 {
            stone_sum += luminance(*colour);
            stone_n += 1;
        }
    }
    let share = void_n as f32 / voids.len() as f32;
    assert!(
        (0.05..0.4).contains(&share),
        "the voids are {share} of the wall"
    );
    let (dark, light) = (void_sum / void_n as f32, stone_sum / stone_n as f32);
    assert!(
        dark < 0.2 * light,
        "the voids are {dark} bright against the stones' {light}"
    );
    // And the voids sit deep: under every stone face.
    let height = planes.height.unwrap();
    let mean_height = |want_void: bool| {
        let picked: Vec<f32> = height
            .iter()
            .zip(&voids)
            .filter(|(_, v)| if want_void { **v > 0.9 } else { **v < 0.05 })
            .map(|(h, _)| *h)
            .collect();
        picked.iter().sum::<f32>() / picked.len() as f32
    };
    assert!(
        mean_height(true) + 0.3 < mean_height(false),
        "the voids are not deep: {} against the stones' {}",
        mean_height(true),
        mean_height(false)
    );
    // `void` opens them further.
    let open = extra("library:drystone", "voids", &[("void", 1.0)]);
    let open_share = open.iter().filter(|v| **v > 0.9).count() as f32 / open.len() as f32;
    let tight = extra("library:drystone", "voids", &[("void", 0.0)]);
    let tight_share = tight.iter().filter(|v| **v > 0.9).count() as f32 / tight.len() as f32;
    assert!(
        open_share > 1.3 * tight_share,
        "a `void` of one opens {open_share} against {tight_share} at zero"
    );
}

#[test]
fn each_produce_kind_differs_in_mean_colour_by_at_least_ten_in_cielab() {
    let names = ["crust", "rind", "onion skin", "dried herb", "fresh leaf"];
    let means: Vec<[f32; 3]> = (0..5)
        .map(|kind| {
            let planes = bake("library:produce", &[("kind", kind as f32)]);
            mean_colour(&planes.base_color, 0, RESOLUTION, 0, RESOLUTION)
        })
        .collect();
    for i in 0..5 {
        for j in i + 1..5 {
            let difference = common::delta_e(means[i], means[j]);
            assert!(
                difference >= 10.0,
                "{} and {} differ by only {difference} in CIELAB: {:?} and {:?}",
                names[i],
                names[j],
                means[i],
                means[j]
            );
        }
    }
}

/// Lichen grows in colonies and not as a lattice. Whole cells of the repeat,
/// one in six, stood on every board as dots in rows that read from across a
/// yard; now a strip of the repeat along the grain is crusted and the next is
/// bare, and the crusts there are at all are of more than one size.
#[test]
fn weathered_wood_lichen_gathers_in_colonies() {
    let lichen = extra("library:weathered-wood", "lichen", &[("lichen", 0.3)]);
    let strips = 8;
    let width = RESOLUTION / strips;
    let cover: Vec<f32> = (0..strips)
        .map(|strip| {
            let mut sum = 0.0;
            for y in 0..RESOLUTION {
                for x in strip * width..(strip + 1) * width {
                    sum += lichen[(y * RESOLUTION + x) as usize];
                }
            }
            sum / (width * RESOLUTION) as f32
        })
        .collect();
    let most = cover.iter().copied().fold(0.0, f32::max);
    let least = cover.iter().copied().fold(1.0, f32::min);
    assert!(most > 0.02, "no lichen to speak of: {cover:?}");
    assert!(
        least < 0.25 * most,
        "the lichen is spread evenly along the grain: {cover:?}"
    );
    let crusted = lichen.iter().filter(|&&amount| amount > 0.5).count();
    let total = lichen.len();
    assert!(
        crusted * 8 < total,
        "a board is mostly lichen: {crusted} of {total}"
    );
}

#[test]
fn weathered_wood_silvers_with_its_parameter() {
    let mean_lab = |silver: f32| {
        let planes = bake(
            "library:weathered-wood",
            &[("silver", silver), ("lichen", 0.0)],
        );
        common::lab(mean_colour(
            &planes.base_color,
            0,
            RESOLUTION,
            0,
            RESOLUTION,
        ))
    };
    let chroma = |c: [f32; 3]| c[1].hypot(c[2]);
    let (fresh, half, silver) = (mean_lab(0.0), mean_lab(0.5), mean_lab(1.0));
    assert!(
        chroma(silver) < 0.4 * chroma(fresh),
        "silvered wood keeps its colour: chroma {} against {} fresh",
        chroma(silver),
        chroma(fresh)
    );
    assert!(
        chroma(half) < chroma(fresh) && chroma(silver) < chroma(half),
        "the colour does not fall steadily with silver: {} {} {}",
        chroma(fresh),
        chroma(half),
        chroma(silver)
    );
    assert!(
        silver[0] > fresh[0] + 3.0,
        "silvered wood is not paler: L {} against {} fresh",
        silver[0],
        fresh[0]
    );
}
