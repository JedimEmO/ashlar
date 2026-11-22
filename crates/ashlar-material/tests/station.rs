//! The station's surfaces: each bakes, tiles, and draws the layout its
//! documentation promises at the size it promises.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test fixtures over texel indices"
)]
use ashlar_material::{
    MaterialGraph, ParamValue,
    bake::{BakeRequest, Planes, rasterise},
    luminance, stdlib,
};
use std::num::NonZeroUsize;

const RESOLUTION: u32 = 256;

fn bake(graph: &MaterialGraph, overrides: &[(&str, ParamValue)]) -> Planes {
    let library = stdlib::graphs();
    library.check().unwrap();
    let params = overrides.iter().map(|(k, v)| ((*k).into(), *v)).collect();
    rasterise(&BakeRequest {
        graph,
        library: &library,
        params: &params,
        resolution: RESOLUTION,
        mips: false,
        threads: NonZeroUsize::new(4),
    })
    .unwrap()
    .0
}

fn graphs() -> [MaterialGraph; 3] {
    [
        stdlib::station_panel(),
        stdlib::deck_grating(),
        stdlib::hazard_paint(),
    ]
}

fn code(value: f32) -> i32 {
    (value.clamp(0.0, 1.0) * 255.0).round() as i32
}

/// The largest step, in 8-bit codes, between a texel on one edge of the
/// repeat and its neighbour across the seam, against the largest step
/// between two neighbours inside it.
fn seam_step(plane: &[f32]) -> (i32, i32) {
    let n = RESOLUTION as usize;
    let at = |x: usize, y: usize| code(plane[y * n + x]);
    let mut across = 0;
    let mut inside = 0;
    // Inside: steps along U on a column an eighth of the way in, and along V
    // on a row a fifth of the way up, both clear of the panel's seams.
    let (column, row) = (n / 8, n / 5);
    for k in 0..n {
        across = across.max((at(n - 1, k) - at(0, k)).abs());
        across = across.max((at(k, n - 1) - at(k, 0)).abs());
        inside = inside.max((at(column + 1, k) - at(column, k)).abs());
        inside = inside.max((at(k, row + 1) - at(k, row)).abs());
    }
    (across, inside)
}

#[test]
fn each_station_graph_validates_and_bakes_at_256() {
    let library = stdlib::graphs();
    for graph in graphs() {
        let built = library.build(&graph.id).unwrap();
        assert!(built.period().is_tiled(), "{}", graph.id);
        let planes = bake(&graph, &[]);
        assert_eq!(planes.base_color.len(), (RESOLUTION * RESOLUTION) as usize);
        assert!(planes.height.is_some(), "{} binds a height", graph.id);
        assert!(planes.normal_strength > 0.0, "{}", graph.id);
        assert!(
            planes
                .base_color
                .iter()
                .flatten()
                .all(|c| c.is_finite() && *c >= 0.0),
            "{}",
            graph.id
        );
    }
}

/// A seam across the repeat steps no more than a step inside it: the field
/// at one edge continues from the other. Hard features (a seam, a bar) step
/// by many codes inside the tile, so the ceiling is the edge texels'
/// continuity, measured against the largest neighbour step in a column well
/// inside, plus one code.
#[test]
fn each_station_graph_tiles_across_its_repeat() {
    for graph in graphs() {
        let planes = bake(&graph, &[]);
        let height = planes.height.clone().unwrap();
        let red: Vec<f32> = planes.base_color.iter().map(|c| c[0]).collect();
        for (name, plane) in [
            ("height", &height),
            ("red", &red),
            ("roughness", &planes.roughness),
        ] {
            // A bake samples texel centres, so the last texel and the first
            // are one texel apart across the seam, as two neighbours inside are.
            let (across, inside) = seam_step(plane);
            assert!(
                across <= inside + 1,
                "{} {name}: steps {across} codes across the seam and at most {inside} inside",
                graph.id
            );
        }
    }
}

#[test]
fn panel_seams_fall_on_multiples_of_point_six_metres() {
    let planes = bake(&stdlib::station_panel(), &[]);
    let height = planes.height.unwrap();
    let n = RESOLUTION as usize;
    let [tile_u, tile_v] = stdlib::PANEL_TILE;
    // Rows inside the lower and the upper panels, clear of horizontal seams
    // and fastener rows.
    for metres in [0.55_f32, 1.55, 1.95] {
        let row = ((metres / tile_v) * n as f32) as usize;
        let line = &height[row * n..(row + 1) * n];
        let face = {
            let mut sorted = line.to_vec();
            sorted.sort_by(f32::total_cmp);
            sorted[n / 2]
        };
        let mut seams = Vec::new();
        for (x, h) in line.iter().enumerate() {
            if *h < face - 0.2 {
                seams.push((x as f32 + 0.5) / n as f32 * tile_u);
            }
        }
        assert!(!seams.is_empty(), "no seam on the row at {metres} m");
        for u in &seams {
            let off = (u / 0.6 - (u / 0.6).round()).abs() * 0.6;
            assert!(off < 0.02, "a seam at {u:.3} m on the row at {metres} m");
        }
        // Every 1.2 m holds a seam on both panel rows.
        for at in [0.0_f32, 1.2] {
            assert!(
                seams
                    .iter()
                    .any(|u| (u - at).abs() < 0.02 || (u - at - tile_u).abs() < 0.02),
                "no seam at {at} m on the row at {metres} m: {seams:?}"
            );
        }
    }
}

#[test]
fn panel_grime_darkens_the_floor_line_and_wear_bares_metal() {
    let graph = stdlib::station_panel();
    let clean = bake(
        &graph,
        &[
            ("grime", ParamValue::Float(0.0)),
            ("wear", ParamValue::Float(0.0)),
        ],
    );
    let dirty = bake(
        &graph,
        &[
            ("grime", ParamValue::Float(1.0)),
            ("wear", ParamValue::Float(1.0)),
        ],
    );
    let n = RESOLUTION as usize;
    let row = |planes: &Planes, metres: f32| {
        let r = ((metres / stdlib::PANEL_TILE[1]) * n as f32) as usize;
        planes.base_color[r * n..(r + 1) * n]
            .iter()
            .map(|c| luminance(*c))
            .sum::<f32>()
            / n as f32
    };
    // Just over the kick band the dirty wall is darker than the clean one by
    // more than it is at head height.
    let low = row(&dirty, 0.25) / row(&clean, 0.25);
    let high = row(&dirty, 1.9) / row(&clean, 1.9);
    assert!(low < high - 0.05, "{low} {high}");
    assert!(clean.metallic.iter().all(|m| *m < 0.01));
    let bared = dirty.metallic.iter().filter(|m| **m > 0.5).count();
    assert!(bared > dirty.metallic.len() / 200, "{bared}");
}

#[test]
fn grating_height_is_bimodal() {
    let planes = bake(&stdlib::deck_grating(), &[]);
    let height = planes.height.unwrap();
    let total = height.len() as f32;
    let high = height.iter().filter(|h| **h > 0.8).count() as f32 / total;
    let low = height.iter().filter(|h| **h < 0.1).count() as f32 / total;
    assert!(high >= 0.3, "{high} of texels are steel tops");
    assert!(low >= 0.3, "{low} of texels are voids");
    // The voids are dark: what shows through is under 0.05 albedo.
    let voids: Vec<f32> = height
        .iter()
        .zip(&planes.base_color)
        .filter(|(h, _)| **h < 0.02)
        .map(|(_, c)| luminance(*c))
        .collect();
    assert!(
        voids.iter().all(|l| *l < 0.06),
        "{:?}",
        voids.iter().copied().fold(0.0, f32::max)
    );
}

#[test]
fn hazard_stripes_alternate_at_the_stripe_width() {
    let graph = stdlib::hazard_paint();
    let planes = bake(&graph, &[("wear", ParamValue::Float(0.0))]);
    let n = RESOLUTION as usize;
    let metres = stdlib::HAZARD_TILE / n as f32;
    // Along the first row a 45-degree stripe is crossed in its width times
    // the square root of two.
    let yellow: Vec<bool> = planes.base_color[..n]
        .iter()
        .map(|c| c[0] > c[2] * 3.0 && c[0] > 0.2)
        .collect();
    let mut runs = Vec::new();
    let mut start = 0;
    for x in 1..n {
        if yellow[x] != yellow[x - 1] {
            runs.push((x - start) as f32 * metres / std::f32::consts::SQRT_2);
            start = x;
        }
    }
    // The first and the last run are cut by the tile's edge.
    let whole = &runs[1..];
    assert!(whole.len() >= 4, "{runs:?}");
    for width in whole {
        assert!(
            (width - 0.1).abs() < 0.01,
            "a stripe {width:.3} m wide: {runs:?}"
        );
    }
    // Solid paint has no black.
    let solid = bake(
        &graph,
        &[
            ("stripes", ParamValue::Float(0.0)),
            ("wear", ParamValue::Float(0.0)),
        ],
    );
    assert!(
        solid.base_color.iter().all(|c| c[0] > 0.2),
        "solid paint has dark texels"
    );
}

/// The viewport glass is clear over most of the pane and glows only where a
/// print or the streak lies, so the room's light caught in it is not an even
/// veil; prints cover more of the view than clean glass; and it tiles.
#[test]
fn viewport_glass_glows_in_its_streak_and_prints_and_not_all_over() {
    let graph = stdlib::viewport_glass();
    let library = stdlib::graphs();
    assert!(library.build(&graph.id).unwrap().period().is_tiled());
    let planes = bake(&graph, &[]);
    let glow: Vec<f32> = planes
        .emissive
        .clone()
        .expect("an emissive map")
        .iter()
        .map(|c| luminance(*c))
        .collect();
    let total = glow.len() as f32;
    let dark = glow.iter().filter(|g| **g < 0.05).count() as f32 / total;
    let bright = glow.iter().filter(|g| **g > 0.2).count() as f32 / total;
    assert!(dark >= 0.4, "{dark} of the pane is clear");
    assert!(bright >= 0.04, "{bright} of the pane catches the light");
    // The streak runs along the diagonal: the texels of a diagonal through
    // its middle glow more than those a quarter of the repeat across.
    let n = RESOLUTION as usize;
    let line = |offset: usize| {
        (0..n)
            .map(|k| glow[k * n + (n + offset - k) % n])
            .sum::<f32>()
            / n as f32
    };
    let (middle, beside) = (line(n / 2), line(n / 2 + n / 4));
    assert!(
        middle > beside + 0.15,
        "{middle} on the streak, {beside} beside"
    );
    // A print darkens the cover map; clean glass stays near white.
    let lum: Vec<f32> = planes.base_color.iter().map(|c| luminance(*c)).collect();
    let low = lum.iter().copied().fold(1.0, f32::min);
    let high = lum.iter().copied().fold(0.0, f32::max);
    assert!(high > 0.95 && low < 0.85, "cover map from {low} to {high}");
    // The prints are sharp, so a seam step is held to the largest step
    // between neighbours anywhere inside, not on one column.
    let (across, _) = seam_step(&glow);
    let at = |x: usize, y: usize| code(glow[y * n + x]);
    let inside = (0..n - 1)
        .flat_map(|y| (0..n - 1).map(move |x| (x, y)))
        .map(|(x, y)| {
            (at(x + 1, y) - at(x, y))
                .abs()
                .max((at(x, y + 1) - at(x, y)).abs())
        })
        .max()
        .unwrap();
    assert!(
        across <= inside + 1,
        "glow steps {across} across, {inside} inside"
    );
    let clean = bake(
        &graph,
        &[
            ("smudge", ParamValue::Float(0.0)),
            ("streak", ParamValue::Float(0.0)),
        ],
    );
    assert!(
        clean.emissive.unwrap().iter().all(|c| luminance(*c) < 1e-3),
        "clean glass glows"
    );
}
