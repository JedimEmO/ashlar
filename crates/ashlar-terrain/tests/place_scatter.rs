//! Density-driven scatter placement is a pure function of the terrain, the strata and a seed.
//!
//! These tests hold [`TerrainSpec::place_scatter`] to the rules a cooked scatter
//! file and a save game rely on: chunks tile a world without a seam, a density
//! is a threshold and never a fade, and a point keeps its place, turn, scale and
//! seed whatever the densities around it do.

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use ashlar::glam::{DVec2, DVec3};
use ashlar_terrain::{
    BuildingPad, PathSpline, PlacedLayer, RiverSpline, ScatterClearing, ScatterDensity,
    ScatterLayer, ScatterPatch, ScatterPoint, ScatterStratum, TerrainSpec, closest_on_centreline,
    spline_centreline,
};

const SEED: u64 = 0x5CA7_7E12;

/// A level chunk of bare turf: every density term but `base` and `patch` is full on it.
fn flat(coords: [i32; 2], size: [f64; 2]) -> TerrainSpec {
    let mut spec = TerrainSpec::alpine("terrain:flat", 7).with_chunk_coords(coords);
    spec.size_xz = size;
    spec.height_amplitude = 0.0;
    spec
}

fn river() -> RiverSpline {
    RiverSpline::new(
        vec![[-45.0, -8.0], [-10.0, 4.0], [22.0, -3.0], [55.0, 6.0]],
        6.5,
        1.4,
        3.5,
        [1.6, 1.1],
        "showcase:riverbed",
        "showcase:river-water",
    )
}

fn road() -> PathSpline {
    PathSpline::new(
        vec![[-40.0, 14.0], [0.0, 12.0], [45.0, 15.0]],
        3.2,
        2.4,
        "library:soi-cobblestone",
    )
}

fn valley(coords: [i32; 2]) -> TerrainSpec {
    TerrainSpec::river_valley("terrain:valley", 91)
        .with_chunk_coords(coords)
        .with_river(river())
        .with_path(road())
}

/// A stratum of one layer, named so every test that passes the same `footprint`
/// tests the same candidates.
fn one_layer(footprint: f64, density: ScatterDensity) -> Vec<ScatterStratum> {
    vec![
        ScatterStratum::new("ground", footprint).with_layer(ScatterLayer::new(
            "only",
            "plants/only",
            density,
        )),
    ]
}

fn place(spec: &TerrainSpec, strata: &[ScatterStratum]) -> Vec<PlacedLayer> {
    spec.place_scatter(strata, SEED)
        .expect("the strata are valid")
}

/// The points of the single layer [`one_layer`] places.
fn points(spec: &TerrainSpec, footprint: f64, density: ScatterDensity) -> Vec<ScatterPoint> {
    let mut placed = place(spec, &one_layer(footprint, density));
    assert_eq!(placed.len(), 1);
    placed.remove(0).points
}

/// A point as bits, so sets compare exactly.
fn key(point: &ScatterPoint) -> [u64; 6] {
    [
        point.position[0].to_bits(),
        point.position[1].to_bits(),
        point.position[2].to_bits(),
        point.yaw.to_bits(),
        point.scale.to_bits(),
        (u64::from(point.seed) << 32) ^ point.rank.to_bits(),
    ]
}

fn keys(points: &[ScatterPoint]) -> BTreeSet<[u64; 6]> {
    let set: BTreeSet<_> = points.iter().map(key).collect();
    assert_eq!(set.len(), points.len(), "a point is listed twice");
    set
}

/// A point in world metres, rounded to a micrometre, with what its hash gave it.
/// Chunk-local positions of one world point differ in the last bit between chunks
/// of different size, and the turn and seed do not.
#[expect(
    clippy::cast_possible_truncation,
    reason = "world coordinates of a few hundred metres in micrometres fit an i64"
)]
fn world_key(spec: &TerrainSpec, point: &ScatterPoint) -> (i64, i64, u64, u32) {
    let [wx, wz] = spec.world_xz(point.position[0], point.position[2]);
    (
        (wx * 1.0e6).round() as i64,
        (wz * 1.0e6).round() as i64,
        point.yaw.to_bits(),
        point.seed,
    )
}

fn slope_degrees(spec: &TerrainSpec, point: &ScatterPoint) -> f64 {
    spec.sample_normal(point.position[0], point.position[2])
        .y
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

/// The distance the `shore` term documents: to the river's centreline, less half its width.
fn bank_distance(spec: &TerrainSpec, river: &RiverSpline, point: &ScatterPoint) -> f64 {
    let [wx, wz] = spec.world_xz(point.position[0], point.position[2]);
    let hit = closest_on_centreline(&spline_centreline(&river.points), DVec2::new(wx, wz));
    (hit.distance - river.width * 0.5).max(0.0)
}

// World lattice.

/// Three chunks in a row along `axis` place, together, what one chunk over the
/// same ground places.
fn row_matches_union(axis: usize) {
    let strata = vec![
        ScatterStratum::new("ground", 0.5)
            .with_layer(ScatterLayer::new(
                "fern",
                "plants/fern",
                ScatterDensity::new(0.35),
            ))
            .with_layer(ScatterLayer::new(
                "heath",
                "plants/heath",
                ScatterDensity::new(0.4),
            )),
        ScatterStratum::new("trees", 2.3).with_layer(ScatterLayer::new(
            "pine",
            "plants/pine",
            ScatterDensity::new(0.8),
        )),
    ];
    let mut union_size = [16.0, 16.0];
    union_size[axis] = 48.0;
    let union_spec = flat([0, 0], union_size);
    let union = place(&union_spec, &strata);

    let mut parts: Vec<BTreeSet<_>> = vec![BTreeSet::new(); union.len()];
    let mut counts = vec![0_usize; union.len()];
    for step in -1..=1 {
        let mut coords = [0, 0];
        coords[axis] = step;
        let chunk = flat(coords, [16.0, 16.0]);
        for (layer, placed) in place(&chunk, &strata).iter().enumerate() {
            assert_eq!(placed.layer, union[layer].layer);
            counts[layer] += placed.points.len();
            for point in &placed.points {
                let along = point.position[2 * axis];
                assert!(
                    (-8.0..8.0).contains(&along),
                    "a point at {along} m lies outside its chunk's square"
                );
                parts[layer].insert(world_key(&chunk, point));
            }
        }
    }

    for (layer, placed) in union.iter().enumerate() {
        let whole: BTreeSet<_> = placed
            .points
            .iter()
            .map(|point| world_key(&union_spec, point))
            .collect();
        assert!(!whole.is_empty());
        assert_eq!(
            counts[layer],
            parts[layer].len(),
            "two chunks placed the same point of layer {}",
            placed.layer
        );
        assert_eq!(
            parts[layer], whole,
            "the chunks' points of layer {} are not the union's",
            placed.layer
        );
    }
}

#[test]
fn chunks_in_a_row_along_x_place_the_points_of_their_union() {
    row_matches_union(0);
}

#[test]
fn chunks_in_a_row_along_z_place_the_points_of_their_union() {
    row_matches_union(1);
}

#[test]
fn scatter_reaches_a_border_two_chunks_share_and_neither_repeats_the_other() {
    let footprint = 0.5;
    let west = valley([0, 0]);
    let east = valley([1, 0]);
    let half = west.size_xz[0] * 0.5;
    let west_points = points(&west, footprint, ScatterDensity::new(1.0));
    let east_points = points(&east, footprint, ScatterDensity::new(1.0));

    let west_edge = west_points
        .iter()
        .filter(|p| p.position[0] >= half - footprint)
        .count();
    let east_edge = east_points
        .iter()
        .filter(|p| p.position[0] < -half + footprint)
        .count();
    // 112 cells line each side of the border; the river and the road take a few.
    assert!(
        west_edge > 80,
        "{west_edge} points in the west chunk's last column"
    );
    assert!(
        east_edge > 80,
        "{east_edge} points in the east chunk's first column"
    );
    assert!(west_points.iter().all(|p| p.position[0] < half));
    assert!(east_points.iter().all(|p| p.position[0] >= -half));

    let west_world: BTreeSet<_> = west_points.iter().map(|p| world_key(&west, p)).collect();
    assert!(
        east_points
            .iter()
            .all(|p| !west_world.contains(&world_key(&east, p))),
        "the two chunks share a point"
    );
}

#[test]
fn the_lattice_ignores_the_chunks_own_seed() {
    let mut other = flat([0, 0], [16.0, 16.0]);
    other.seed = 1234;
    other.id = "terrain:other".into();
    let density = ScatterDensity::new(0.5);
    assert_eq!(
        points(&flat([0, 0], [16.0, 16.0]), 0.5, density),
        points(&other, 0.5, density)
    );
}

// Threshold.

#[test]
fn full_density_on_open_level_ground_claims_every_candidate() {
    // Borders at ±8 m fall on lattice lines, so the chunk holds 32 × 32 whole cells.
    let all = points(&flat([0, 0], [16.0, 16.0]), 0.5, ScatterDensity::new(1.0));
    assert_eq!(all.len(), 32 * 32);
}

#[test]
fn zero_density_places_nothing_and_still_lists_the_layer() {
    let spec = valley([0, 0]);
    let placed = place(&spec, &one_layer(0.5, ScatterDensity::new(0.0)));
    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].stratum, "ground");
    assert_eq!(placed[0].layer, "only");
    assert_eq!(placed[0].species, "plants/only");
    assert_eq!(placed[0].points.len(), 0);

    let rock_only = ScatterDensity::new(1.0).with_splat([0.0, 1.0, 0.0, 0.0]);
    assert_eq!(points(&flat([0, 0], [16.0, 16.0]), 0.5, rock_only).len(), 0);
}

#[test]
fn raising_a_density_adds_points_and_moves_none() {
    let spec = valley([0, 0]);
    let rule = |base: f64| {
        ScatterDensity::new(base)
            .with_slope([12.0, 30.0])
            .with_splat([1.0, 0.1, 0.4, 0.0])
            .with_patch(ScatterPatch::new(9.0, 0.7))
    };
    let mut before = keys(&points(&spec, 0.5, rule(0.2)));
    for base in [0.45, 0.8, 1.0] {
        let after = keys(&points(&spec, 0.5, rule(base)));
        assert!(
            after.len() > before.len(),
            "base {base} added no points to {}",
            before.len()
        );
        assert!(
            before.is_subset(&after),
            "raising the base to {base} moved or removed a point"
        );
        before = after;
    }
}

#[test]
fn raising_the_last_layer_leaves_the_layers_before_it_alone() {
    let spec = valley([0, 0]);
    let strata = |last: f64| {
        vec![
            ScatterStratum::new("ground", 0.5)
                .with_layer(ScatterLayer::new(
                    "fern",
                    "plants/fern",
                    ScatterDensity::new(0.3).with_slope([10.0, 35.0]),
                ))
                .with_layer(ScatterLayer::new(
                    "heath",
                    "plants/heath",
                    ScatterDensity::new(last),
                )),
        ]
    };
    let low = place(&spec, &strata(0.2));
    let high = place(&spec, &strata(0.5));
    assert_eq!(low[0], high[0]);
    let (few, many) = (keys(&low[1].points), keys(&high[1].points));
    assert!(many.len() > few.len());
    assert!(few.is_subset(&many));
}

#[test]
fn layers_of_a_stratum_never_share_a_candidate() {
    let spec = flat([0, 0], [16.0, 16.0]);
    let layer =
        |id: &str, base: f64| ScatterLayer::new(id, "plants/any", ScatterDensity::new(base));
    let strata = vec![
        ScatterStratum::new("ground", 0.5)
            .with_layer(layer("first", 0.5))
            .with_layer(layer("second", 0.3))
            .with_layer(layer("third", 0.6))
            .with_layer(layer("fourth", 0.4)),
    ];
    let placed = place(&spec, &strata);
    let mut seen = BTreeSet::new();
    for layer in &placed {
        for point in &layer.points {
            let at = [point.position[0].to_bits(), point.position[2].to_bits()];
            assert!(seen.insert(at), "two layers claimed one candidate");
        }
    }
    // The densities sum past 1, so every candidate is claimed, the third layer
    // gets the fifth of them the first two left, and the fourth gets none.
    assert_eq!(seen.len(), 32 * 32);
    let counts: Vec<usize> = placed.iter().map(|layer| layer.points.len()).collect();
    assert!((440..=584).contains(&counts[0]), "{counts:?}");
    assert!((250..=365).contains(&counts[1]), "{counts:?}");
    assert!((150..=260).contains(&counts[2]), "{counts:?}");
    assert_eq!(counts[3], 0);

    // Two strata are two lattices and may stand in each other.
    let alone = points(&spec, 0.5, ScatterDensity::new(1.0));
    let other = place(
        &spec,
        &[ScatterStratum::new("canopy", 0.5).with_layer(layer("first", 1.0))],
    );
    assert!(keys(&alone).is_disjoint(&keys(&other[0].points)));
}

// Rank.

#[test]
fn a_prefix_of_a_layer_is_an_even_thinning_of_the_chunk() {
    let spec = flat([0, 0], [32.0, 32.0]);
    let all = points(&spec, 0.5, ScatterDensity::new(0.5));
    assert!(all.len() > 1800, "{} points", all.len());
    assert!(all.windows(2).all(|pair| pair[0].rank <= pair[1].rank));
    assert!(all.iter().all(|p| (0.0..1.0).contains(&p.rank)));
    // The rank is not the threshold: half the candidates were claimed, those
    // with a threshold below 0.5, and their ranks still span the whole range.
    assert!(all[0].rank < 0.01 && all[all.len() - 1].rank > 0.99);

    for keep in [all.len() / 2, all.len() / 10] {
        let mut quadrants = [0_usize; 4];
        for point in &all[..keep] {
            let quadrant =
                usize::from(point.position[0] >= 0.0) + 2 * usize::from(point.position[2] >= 0.0);
            quadrants[quadrant] += 1;
        }
        let fair = keep / 4;
        assert!(
            quadrants.iter().all(|&n| n * 4 >= fair * 3),
            "the first {keep} points are lopsided: {quadrants:?}"
        );
    }
    assert_eq!(all, points(&spec, 0.5, ScatterDensity::new(0.5)));
}

// Exclusions.

#[test]
fn nothing_stands_on_a_pad_or_in_a_road_or_river_corridor() {
    let pad = BuildingPad::new([-12.0, -16.0], [5.0, 4.0], 2.0, 4.0);
    let spec = valley([0, 0]).with_pad(pad);
    let all = points(&spec, 0.5, ScatterDensity::new(1.0));
    let river_line = spline_centreline(&river().points);
    let road_line = spline_centreline(&road().points);

    let mut near_pad = 0;
    for point in &all {
        let [wx, wz] = spec.world_xz(point.position[0], point.position[2]);
        let weight = pad.weight_at(wx, wz);
        assert!(weight <= 0.12, "a point stands on the pad, weight {weight}");
        near_pad += usize::from(weight > 0.0);
        let q = DVec2::new(wx, wz);
        let to_river = closest_on_centreline(&river_line, q).distance;
        assert!(
            to_river >= river().width * 0.5 + 0.75,
            "a point {to_river} m from the river's centreline"
        );
        let to_road = closest_on_centreline(&road_line, q).distance;
        assert!(
            to_road >= road().width * 0.5 + 0.40,
            "a point {to_road} m from the road's centreline"
        );
    }
    assert!(near_pad > 0, "no point on the pad's outer margin");
    // 112 × 112 cells, less the pad, the river and the road.
    assert!((8000..12_000).contains(&all.len()), "{} points", all.len());
}

#[test]
fn a_ground_cover_grows_on_a_pads_apron_and_stops_at_its_flat() {
    let pad = BuildingPad::new([4.0, -6.0], [5.0, 4.0], 0.0, 4.0);
    let spec = flat([0, 0], [48.0, 48.0]).with_pad(pad);
    let trees = one_layer(0.5, ScatterDensity::new(1.0));
    let mut cover = trees.clone();
    cover[0] = cover[0].clone().with_pad_weight(0.999);
    let weights = |strata: &[ScatterStratum]| -> Vec<f64> {
        place(&spec, strata)[0]
            .points
            .iter()
            .map(|point| {
                let [wx, wz] = spec.world_xz(point.position[0], point.position[2]);
                pad.weight_at(wx, wz)
            })
            .collect()
    };
    let (of_trees, of_cover) = (weights(&trees), weights(&cover));
    assert!(of_trees.iter().all(|&w| w <= 0.12));
    assert!(of_cover.iter().all(|&w| w <= 0.999), "a point on the flat");
    let on_apron = of_cover.iter().filter(|&&w| w > 0.12).count();
    // The apron between the two limits is about 3.2 m wide round an 18 m ring.
    assert!(on_apron > 400, "{on_apron} points on the apron");
    assert_eq!(of_cover.len(), of_trees.len() + on_apron);
}

#[test]
fn a_clearing_is_bare_inside_and_thins_the_field_across_its_margin() {
    let clearing = ScatterClearing::new([3.0, -2.0], [6.0, 3.0])
        .with_yaw(0.6)
        .with_margin(4.0);
    let open = flat([0, 0], [64.0, 64.0]);
    let cleared = open.clone().with_scatter_clearing(clearing);
    let density = ScatterDensity::new(0.8);
    let (before, after) = (points(&open, 0.5, density), points(&cleared, 0.5, density));

    // Nothing moves: what is left is a subset of the open field.
    let kept = keys(&after);
    assert!(kept.is_subset(&keys(&before)));
    let share = |point: &ScatterPoint| {
        let [wx, wz] = open.world_xz(point.position[0], point.position[2]);
        clearing.share_at(wx, wz)
    };
    let mut margin = [0_usize; 2];
    for point in &before {
        let (share, stands) = (share(point), kept.contains(&key(point)));
        if share <= 0.0 {
            assert!(!stands, "a point stands in the clearing");
        } else if share >= 1.0 {
            assert!(stands, "a point past the margin was dropped");
        } else {
            margin[0] += 1;
            margin[1] += usize::from(stands);
        }
    }
    // Across the margin the share averages a half, and so does what is kept.
    assert!(margin[0] > 400, "{} points in the margin", margin[0]);
    let (in_margin, kept_there) = (margin[0], margin[1]);
    assert!(
        kept_there * 100 > in_margin * 35 && kept_there * 100 < in_margin * 65,
        "{kept_there} of the margin's {in_margin} points are kept"
    );
}

#[test]
fn a_round_clearing_is_bare_to_its_radius_in_every_direction() {
    let centre = [5.0, -7.0];
    let disc = ScatterClearing::round(centre, 3.0).with_margin(2.0);
    let open = flat([0, 0], [64.0, 64.0]);
    let cleared = open.clone().with_scatter_clearing(disc);
    let density = ScatterDensity::new(1.0);
    let kept = keys(&points(&cleared, 0.5, density));
    let (mut bare, mut ramp, mut kept_ramp, mut whole) = (0, 0, 0, 0);
    for point in &points(&open, 0.5, density) {
        let [wx, wz] = open.world_xz(point.position[0], point.position[2]);
        let from = (wx - centre[0]).hypot(wz - centre[1]);
        let stands = kept.contains(&key(point));
        if from <= 3.0 {
            bare += 1;
            assert!(!stands, "a point {from} m from the centre stands");
        } else if from >= 5.0 {
            whole += 1;
            assert!(stands, "a point {from} m from the centre was dropped");
        } else {
            ramp += 1;
            kept_ramp += usize::from(stands);
        }
    }
    // The disc holds about 113 cells of a 0.5 m lattice and the ring about 201.
    assert!(
        bare > 90 && ramp > 160 && whole > 1000,
        "{bare} {ramp} {whole}"
    );
    assert!(kept_ramp > ramp / 4 && kept_ramp < ramp * 3 / 4);

    // The share is the distance's alone: the same along an axis and a diagonal.
    let along = disc.share_at(centre[0] + 4.0, centre[1]);
    let s = 4.0 * std::f64::consts::FRAC_1_SQRT_2;
    let diagonal = disc.share_at(centre[0] + s, centre[1] + s);
    assert!((along - diagonal).abs() < 1e-9 && (along - 0.5).abs() < 1e-9);
    assert!(disc.share_at(centre[0] + 3.0, centre[1]) <= 0.0);
    assert!((disc.reach() - 5.0).abs() < 1e-12);

    // A box keeps its bare ground past its sides, and thins past that.
    let boxed = ScatterClearing::new([0.0, 0.0], [2.0, 1.0])
        .with_bare(0.5)
        .with_margin(1.0);
    assert!(boxed.share_at(2.5, 0.0) <= 0.0 && boxed.share_at(0.0, 1.5) <= 0.0);
    assert!((boxed.share_at(3.0, 0.0) - 0.5).abs() < 1e-9);
    assert!(boxed.share_at(3.5, 0.0) >= 1.0);
}

#[test]
fn a_clearing_in_the_next_chunk_reaches_over_the_border() {
    // The box lies wholly in chunk [1, 0]; its margin reaches 3 m into [0, 0].
    let clearing = ScatterClearing::new([36.0, 0.0], [3.0, 8.0]).with_margin(4.0);
    let spec = flat([0, 0], [64.0, 64.0]).with_scatter_clearing(clearing);
    let open = flat([0, 0], [64.0, 64.0]);
    let density = ScatterDensity::new(1.0);
    let lost = points(&open, 0.5, density).len() - points(&spec, 0.5, density).len();
    assert!(lost > 20, "{lost} points lost to the neighbour's clearing");
    // A clearing far off costs nothing and changes nothing.
    let far = flat([0, 0], [64.0, 64.0])
        .with_scatter_clearing(ScatterClearing::new([400.0, 0.0], [3.0, 3.0]).with_margin(2.0));
    assert_eq!(points(&far, 0.5, density), points(&open, 0.5, density));
}

// Seating.

#[test]
fn points_sit_on_the_surface_with_a_turn_a_scale_and_a_seed_of_their_own() {
    let spec = valley([1, -1]);
    let strata = vec![
        ScatterStratum::new("ground", 0.5).with_layer(
            ScatterLayer::new("only", "plants/only", ScatterDensity::new(0.6))
                .with_scale_range([0.5, 2.0]),
        ),
    ];
    let all = place(&spec, &strata).remove(0).points;
    assert!(all.len() > 4000);

    let mut seeds = BTreeSet::new();
    let (mut yaw_sum, mut scale_sum) = (0.0, 0.0);
    for point in &all {
        let [x, y, z] = point.position;
        assert!((y - spec.sample_height(x, z)).abs() < 1e-9);
        // The point carries the terrain's own normal at its place.
        let normal = spec.sample_normal(x, z);
        assert!((normal - DVec3::from(point.normal)).length() < 1e-12);
        assert!((normal.length() - 1.0).abs() < 1e-9 && normal.y > 0.0);
        assert!((0.0..TAU).contains(&point.yaw));
        assert!((0.5..=2.0).contains(&point.scale));
        yaw_sum += point.yaw;
        scale_sum += point.scale;
        seeds.insert(point.seed);
    }
    let count = f64::from(u32::try_from(all.len()).expect("a few thousand points"));
    assert!((yaw_sum / count - TAU * 0.5).abs() < 0.15);
    assert!((scale_sum / count - 1.25).abs() < 0.04);
    assert!(seeds.len() * 1000 >= all.len() * 999, "seeds repeat");
    let quarter_turns: BTreeSet<u8> = all
        .iter()
        .map(|p| {
            [0.25, 0.5, 0.75]
                .iter()
                .map(|&f| u8::from(p.yaw >= TAU * f))
                .sum()
        })
        .collect();
    assert_eq!(quarter_turns.len(), 4);

    // A scale range of one value gives that value.
    let fixed = vec![
        ScatterStratum::new("ground", 0.5).with_layer(
            ScatterLayer::new("only", "plants/only", ScatterDensity::new(0.6))
                .with_scale_range([1.5, 1.5]),
        ),
    ];
    let fixed = place(&spec, &fixed).remove(0).points;
    assert_eq!(fixed.len(), all.len());
    assert!(fixed.iter().all(|p| p.scale.to_bits() == 1.5_f64.to_bits()));
}

// Determinism.

#[test]
fn a_stratum_places_the_same_points_whatever_stands_beside_it() {
    let spec = valley([0, 0]);
    let ground = ScatterStratum::new("ground", 0.6)
        .with_layer(ScatterLayer::new(
            "fern",
            "plants/fern",
            ScatterDensity::new(0.4).with_patch(ScatterPatch::new(7.0, 0.8)),
        ))
        .with_layer(ScatterLayer::new(
            "heath",
            "plants/heath",
            ScatterDensity::new(0.5).with_slope([15.0, 40.0]),
        ));
    let trees = ScatterStratum::new("trees", 3.0).with_layer(ScatterLayer::new(
        "pine",
        "plants/pine",
        ScatterDensity::new(0.7).with_shore([4.0, 20.0]),
    ));

    let forward = place(&spec, &[ground.clone(), trees.clone()]);
    assert_eq!(forward, place(&spec, &[ground.clone(), trees.clone()]));
    assert_eq!(forward.len(), 3);
    assert!(forward.iter().all(|layer| !layer.points.is_empty()));

    let backward = place(&spec, &[trees.clone(), ground.clone()]);
    assert_eq!(backward[0], forward[2]);
    assert_eq!(backward[1..], forward[..2]);
    assert_eq!(place(&spec, &[trees])[0], forward[2]);

    let reseeded = spec
        .place_scatter(std::slice::from_ref(&ground), SEED + 1)
        .expect("the strata are valid");
    assert!(keys(&reseeded[0].points).is_disjoint(&keys(&forward[0].points)));
    let mut renamed = ground;
    renamed.id = "floor".into();
    let renamed = place(&spec, &[renamed]);
    assert!(keys(&renamed[0].points).is_disjoint(&keys(&forward[0].points)));
}

// Density terms.

#[test]
fn the_slope_term_is_full_on_gentle_ground_and_cuts_steep_ground() {
    let spec = TerrainSpec::alpine("terrain:slopes", 11);
    let all = points(&spec, 0.5, ScatterDensity::new(1.0));
    let cut = points(&spec, 0.5, ScatterDensity::new(1.0).with_slope([8.0, 20.0]));
    let cut_keys = keys(&cut);
    assert!(cut_keys.is_subset(&keys(&all)));

    let (mut gentle, mut between, mut kept_between, mut steep) = (0, 0, 0, 0);
    for point in &all {
        let slope = slope_degrees(&spec, point);
        let kept = cut_keys.contains(&key(point));
        if slope <= 8.0 {
            gentle += 1;
            assert!(kept, "a point on a {slope} degree slope was cut");
        } else if slope >= 20.0 {
            steep += 1;
            assert!(!kept, "a point on a {slope} degree slope was kept");
        } else {
            between += 1;
            kept_between += usize::from(kept);
        }
    }
    assert!(
        gentle > 100 && steep > 100 && between > 100,
        "{gentle} {between} {steep}"
    );
    assert!(
        kept_between > between / 5 && kept_between < between * 4 / 5,
        "{kept_between} of {between} points kept between the edges"
    );
}

#[test]
fn the_splat_term_follows_the_weights_at_the_point() {
    let spec = TerrainSpec::alpine("terrain:splat", 11);
    let all = points(&spec, 0.5, ScatterDensity::new(1.0));
    let turf = points(
        &spec,
        0.5,
        ScatterDensity::new(1.0).with_splat([1.0, 0.0, 0.0, 0.0]),
    );
    let stone = points(
        &spec,
        0.5,
        ScatterDensity::new(1.0).with_splat([0.0, 1.0, 1.0, 0.0]),
    );
    let (turf_keys, stone_keys) = (keys(&turf), keys(&stone));
    assert!(turf_keys.len() > 100 && stone_keys.len() > 100);

    let (mut pure_turf, mut bare, mut bare_on_stone, mut bare_on_turf) = (0, 0, 0, 0);
    for point in &all {
        let weights = spec.sample_splat_weights(point.position[0], point.position[2]);
        let (on_turf, on_stone) = (
            turf_keys.contains(&key(point)),
            stone_keys.contains(&key(point)),
        );
        if weights[0] >= 1.0 {
            pure_turf += 1;
            assert!(on_turf && !on_stone);
        }
        if weights[0] < 0.1 {
            bare += 1;
            bare_on_stone += usize::from(on_stone);
            bare_on_turf += usize::from(on_turf);
        }
    }
    assert!(pure_turf > 100 && bare > 100, "{pure_turf} {bare}");
    // Where turf has under a tenth of the weight, stone claims over nine in ten.
    assert!(
        bare_on_stone * 10 >= bare * 9 && bare_on_turf * 10 <= bare,
        "of {bare} stony candidates {bare_on_stone} took stone and {bare_on_turf} turf"
    );

    // Half a weight claims half of what the whole weight claims, and the same half.
    let half = keys(&points(
        &spec,
        0.5,
        ScatterDensity::new(1.0).with_splat([0.5, 0.0, 0.0, 0.0]),
    ));
    assert!(half.is_subset(&turf_keys));
    assert!(half.len() * 5 > turf_keys.len() * 2 && half.len() * 5 < turf_keys.len() * 3);
}

#[test]
fn the_height_term_keeps_a_layer_to_its_band() {
    let spec = TerrainSpec::alpine("terrain:band", 11);
    let all = points(&spec, 0.5, ScatterDensity::new(1.0));
    let lowest = all
        .iter()
        .map(|p| p.position[1])
        .fold(f64::INFINITY, f64::min);
    let highest = all
        .iter()
        .map(|p| p.position[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let at = |f: f64| lowest + (highest - lowest) * f;
    let band = [at(0.3), at(0.4), at(0.6), at(0.7)];
    let banded = keys(&points(
        &spec,
        0.5,
        ScatterDensity::new(1.0).with_height(band),
    ));

    let (mut inside, mut outside, mut ramp, mut kept_ramp) = (0, 0, 0, 0);
    for point in &all {
        let y = point.position[1];
        let kept = banded.contains(&key(point));
        if (band[1]..=band[2]).contains(&y) {
            inside += 1;
            assert!(kept, "a point at {y} m in the full band was cut");
        } else if y <= band[0] || y >= band[3] {
            outside += 1;
            assert!(!kept, "a point at {y} m outside the band was kept");
        } else {
            ramp += 1;
            kept_ramp += usize::from(kept);
        }
    }
    assert!(
        inside > 100 && outside > 100 && ramp > 100,
        "{inside} {outside} {ramp}"
    );
    assert!(kept_ramp > ramp / 5 && kept_ramp < ramp * 4 / 5);
}

#[test]
fn the_shore_term_keeps_a_layer_to_the_riverside() {
    let spec = valley([0, 0]);
    let all = points(&spec, 0.5, ScatterDensity::new(1.0));
    let reeds = keys(&points(
        &spec,
        0.5,
        ScatterDensity::new(1.0).with_shore([2.0, 6.0]),
    ));

    let (mut near, mut far, mut ramp, mut kept_ramp) = (0, 0, 0, 0);
    for point in &all {
        let distance = bank_distance(&spec, &river(), point);
        let kept = reeds.contains(&key(point));
        if distance <= 2.0 {
            near += 1;
            assert!(kept, "a point {distance} m from the bank was cut");
        } else if distance >= 6.0 {
            far += 1;
            assert!(!kept, "a point {distance} m from the bank was kept");
        } else {
            ramp += 1;
            kept_ramp += usize::from(kept);
        }
    }
    assert!(near > 100 && far > 100 && ramp > 100, "{near} {far} {ramp}");
    assert!(kept_ramp > ramp / 5 && kept_ramp < ramp * 4 / 5);

    // A river that never enters the chunk still has a bank to be near.
    let north = valley([0, 1]);
    assert!(north.water_height(0.0, 0.0).is_none());
    let distant = points(
        &north,
        0.5,
        ScatterDensity::new(1.0).with_shore([2.0, 60.0]),
    );
    assert_ne!(distant.len(), 0);
    assert!(
        distant
            .iter()
            .all(|p| bank_distance(&north, &river(), p) < 60.0)
    );

    let dry = TerrainSpec::river_valley("terrain:dry", 91);
    assert_eq!(
        points(&dry, 0.5, ScatterDensity::new(1.0).with_shore([2.0, 6.0])).len(),
        0
    );
}

#[test]
fn a_layer_that_wades_stands_in_the_shallows_and_its_neighbour_keeps_off_the_water() {
    let spec = valley([0, 0]);
    let line = spline_centreline(&river().points);
    // Metres from the water's edge, negative over the water.
    let offset = |point: &ScatterPoint| {
        let [wx, wz] = spec.world_xz(point.position[0], point.position[2]);
        closest_on_centreline(&line, DVec2::new(wx, wz)).distance - river().width * 0.5
    };
    let strata = vec![
        ScatterStratum::new("bank", 0.4)
            .with_layer(ScatterLayer::new(
                "reeds",
                "plants/reeds",
                ScatterDensity::new(0.6)
                    .with_shore([0.5, 2.0])
                    .with_wade(0.8),
            ))
            .with_layer(ScatterLayer::new(
                "sedge",
                "plants/sedge",
                ScatterDensity::new(0.4).with_shore([0.5, 2.0]),
            )),
    ];
    let placed = place(&spec, &strata);
    let (reeds, sedge) = (&placed[0].points, &placed[1].points);

    let wet = reeds.iter().filter(|p| offset(p) < 0.0).count();
    let margin = reeds
        .iter()
        .filter(|p| (0.0..0.75).contains(&offset(p)))
        .count();
    assert!(
        wet > 60 && margin > 60,
        "{wet} in the water, {margin} on the margin"
    );
    for point in reeds {
        let at = offset(point);
        assert!(at >= -0.8, "a reed {at} m from the edge, past its reach");
        if at < -0.1 {
            // It stands on the bed, under the water's surface.
            let water = spec
                .water_height(point.position[0], point.position[2])
                .expect("over the water");
            assert!(point.position[1] < water, "a reed floats at {at} m");
        }
    }
    assert!(sedge.len() > 60, "{} sedge", sedge.len());
    for point in sedge {
        assert!(
            offset(point) >= 0.75,
            "sedge {} m from the water",
            offset(point)
        );
    }
    // Wading adds the corridor's points and moves none of the dry ones.
    let dry = points(&spec, 0.4, ScatterDensity::new(0.6).with_shore([0.5, 2.0]));
    let mut strata = one_layer(
        0.4,
        ScatterDensity::new(0.6)
            .with_shore([0.5, 2.0])
            .with_wade(0.8),
    );
    strata[0].id = "ground".into();
    let waded = place(&spec, &strata).remove(0).points;
    assert!(keys(&dry).is_subset(&keys(&waded)) && waded.len() > dry.len());
}

#[test]
fn the_road_term_keeps_a_layer_back_from_the_paving() {
    let spec = valley([0, 0]);
    let line = spline_centreline(&road().points);
    let from_edge = |point: &ScatterPoint| {
        let [wx, wz] = spec.world_xz(point.position[0], point.position[2]);
        closest_on_centreline(&line, DVec2::new(wx, wz)).distance - road().width * 0.5
    };
    let all = points(&spec, 0.5, ScatterDensity::new(1.0));
    let shrubs = keys(&points(
        &spec,
        0.5,
        ScatterDensity::new(1.0).with_road([1.5, 4.0]),
    ));

    let (mut near, mut far, mut ramp, mut kept_ramp) = (0, 0, 0, 0);
    for point in &all {
        let distance = from_edge(point);
        let kept = shrubs.contains(&key(point));
        if distance <= 1.5 {
            near += 1;
            assert!(!kept, "a point {distance} m from the road was kept");
        } else if distance >= 4.0 {
            far += 1;
            assert!(kept, "a point {distance} m from the road was cut");
        } else {
            ramp += 1;
            kept_ramp += usize::from(kept);
        }
    }
    // Without the term the verge is planted up to the corridor's 0.4 m.
    assert!(near > 100 && far > 100 && ramp > 100, "{near} {far} {ramp}");
    assert!(kept_ramp > ramp / 5 && kept_ramp < ramp * 4 / 5);

    // A chunk with no road is left as it was: the term is full, not zero.
    let open = flat([0, 0], [48.0, 48.0]);
    assert_eq!(
        points(&open, 0.5, ScatterDensity::new(1.0).with_road([1.5, 4.0])),
        points(&open, 0.5, ScatterDensity::new(1.0))
    );
}

#[test]
fn the_patch_term_gathers_a_layer_into_stands_and_clearings() {
    let spec = flat([0, 0], [64.0, 64.0]);
    let all = points(&spec, 0.5, ScatterDensity::new(1.0));
    assert_eq!(all.len(), 128 * 128);
    let patched = |strength: f64| {
        points(
            &spec,
            0.5,
            ScatterDensity::new(1.0).with_patch(ScatterPatch::new(8.0, strength)),
        )
    };
    assert_eq!(patched(0.0), all);

    // Count the points in each 4 m square: 64 candidates apiece.
    let squares = |points: &[ScatterPoint]| {
        let mut counts = vec![0_usize; 16 * 16];
        for point in points {
            let column = (0..16)
                .rev()
                .find(|&c| point.position[0] >= f64::from(c) * 4.0 - 32.0)
                .expect("the point is in the chunk");
            let row = (0..16)
                .rev()
                .find(|&r| point.position[2] >= f64::from(r) * 4.0 - 32.0)
                .expect("the point is in the chunk");
            counts[usize::try_from(row * 16 + column).expect("a small index")] += 1;
        }
        counts
    };
    let bare = patched(1.0);
    let counts = squares(&bare);
    let empty = counts.iter().filter(|&&n| n == 0).count();
    let full = counts.iter().filter(|&&n| n == 64).count();
    assert!(
        empty >= 16 && full >= 16,
        "{empty} empty and {full} full squares of 256"
    );
    assert!(bare.len() > all.len() / 4 && bare.len() < all.len() * 3 / 4);

    // At half strength a clearing keeps half its candidates and a stand all of them.
    let thinned = patched(0.5);
    assert!(keys(&bare).is_subset(&keys(&thinned)));
    let thin_counts = squares(&thinned);
    for (square, &count) in counts.iter().enumerate() {
        if count == 0 {
            assert!(
                (16..=48).contains(&thin_counts[square]),
                "a clearing kept {} of 64",
                thin_counts[square]
            );
        }
        if count == 64 {
            assert_eq!(thin_counts[square], 64);
        }
    }

    // Each layer has patches of its own.
    let mut renamed = one_layer(
        0.5,
        ScatterDensity::new(1.0).with_patch(ScatterPatch::new(8.0, 1.0)),
    );
    renamed[0].layers[0].id = "other".into();
    assert_ne!(squares(&place(&spec, &renamed)[0].points), counts);
}

// Validation.

#[test]
fn invalid_strata_are_refused_at_the_field_that_is_wrong() {
    let spec = flat([0, 0], [16.0, 16.0]);
    let good = || {
        ScatterStratum::new("ground", 0.5)
            .with_layer(ScatterLayer::new(
                "fern",
                "plants/fern",
                ScatterDensity::new(0.5),
            ))
            .with_layer(ScatterLayer::new(
                "heath",
                "plants/heath",
                ScatterDensity::new(0.5),
            ))
    };
    let refused = |edit: &dyn Fn(&mut Vec<ScatterStratum>)| {
        let mut strata = vec![good(), {
            let mut second = good();
            second.id = "trees".into();
            second
        }];
        edit(&mut strata);
        spec.place_scatter(&strata, SEED)
            .expect_err("the strata are invalid")
            .path
    };
    assert_eq!(spec.place_scatter(&[], SEED).expect("valid").len(), 0);

    assert_eq!(refused(&|s| s[1].id.clear()), "strata[1].id");
    assert_eq!(refused(&|s| s[1].id = "ground".into()), "strata[1].id");
    for footprint in [0.0, -1.0, f64::NAN, f64::INFINITY, 1.0e-4] {
        assert_eq!(
            refused(&|s| s[1].footprint = footprint),
            "strata[1].footprint",
            "footprint {footprint}"
        );
    }
    assert_eq!(
        refused(&|s| s[0].layers[1].id.clear()),
        "strata[0].layers[1].id"
    );
    assert_eq!(
        refused(&|s| s[0].layers[1].id = "fern".into()),
        "strata[0].layers[1].id"
    );
    assert_eq!(
        refused(&|s| s[0].layers[0].species.clear()),
        "strata[0].layers[0].species"
    );
    for range in [[1.2, 0.8], [0.0, 1.0], [1.0, f64::NAN]] {
        assert_eq!(
            refused(&|s| s[0].layers[1].scale_range = range),
            "strata[0].layers[1].scale_range"
        );
    }
    for base in [-0.1, 1.1, f64::NAN] {
        assert_eq!(
            refused(&|s| s[1].layers[0].density.base = base),
            "strata[1].layers[0].density.base"
        );
    }
    assert_eq!(
        refused(&|s| s[0].layers[0].density.splat[2] = 1.5),
        "strata[0].layers[0].density.splat[2]"
    );
    for slope in [[30.0, 10.0], [-1.0, 10.0], [10.0, 91.0], [f64::NAN, 10.0]] {
        assert_eq!(
            refused(&|s| s[0].layers[0].density.slope_degrees = slope),
            "strata[0].layers[0].density.slope_degrees"
        );
    }
    for height in [[0.0, 2.0, 1.0, 3.0], [0.0, 1.0, 2.0, f64::INFINITY]] {
        assert_eq!(
            refused(&|s| s[0].layers[0].density.height = Some(height)),
            "strata[0].layers[0].density.height"
        );
    }
    for shore in [[5.0, 1.0], [-1.0, 4.0]] {
        assert_eq!(
            refused(&|s| s[0].layers[0].density.shore = Some(shore)),
            "strata[0].layers[0].density.shore"
        );
    }
    assert_eq!(
        refused(&|s| s[0].layers[0].density.patch = Some(ScatterPatch::new(0.0, 0.5))),
        "strata[0].layers[0].density.patch.size"
    );
    assert_eq!(
        refused(&|s| s[0].layers[0].density.patch = Some(ScatterPatch::new(8.0, 1.5))),
        "strata[0].layers[0].density.patch.strength"
    );
}

/// A road band and a pad weight are refused at their own fields, as the other
/// terms of a density are.
#[test]
fn an_invalid_road_band_or_pad_weight_is_refused_at_its_field() {
    let spec = flat([0, 0], [16.0, 16.0]);
    let strata = |edit: &dyn Fn(&mut Vec<ScatterStratum>)| {
        let mut strata = vec![
            ScatterStratum::new("ground", 0.5).with_layer(ScatterLayer::new(
                "fern",
                "plants/fern",
                ScatterDensity::new(0.5),
            )),
            ScatterStratum::new("trees", 2.0).with_layer(ScatterLayer::new(
                "oak",
                "plants/oak",
                ScatterDensity::new(0.5),
            )),
        ];
        edit(&mut strata);
        spec.place_scatter(&strata, SEED)
    };
    let refused = |edit: &dyn Fn(&mut Vec<ScatterStratum>)| {
        strata(edit).expect_err("the strata are invalid").path
    };
    for wade in [-0.5, f64::INFINITY] {
        assert_eq!(
            refused(&|s| s[0].layers[0].density.wade = Some(wade)),
            "strata[0].layers[0].density.wade"
        );
    }
    for road in [[4.0, 1.5], [-1.0, 4.0], [0.0, f64::NAN]] {
        assert_eq!(
            refused(&|s| s[0].layers[0].density.road = Some(road)),
            "strata[0].layers[0].density.road"
        );
    }
    for weight in [-0.1, 1.5, f64::NAN] {
        assert_eq!(
            refused(&|s| s[1].pad_weight = weight),
            "strata[1].pad_weight"
        );
    }
    // The values a settlement uses are accepted: a band, and a weight at either end.
    assert!(strata(&|s| s[0].layers[0].density.road = Some([2.0, 5.0])).is_ok());
    assert!(strata(&|s| s[0].pad_weight = 0.999).is_ok());
    assert!(strata(&|s| s[1].pad_weight = 0.0).is_ok());
}

/// A clearing is the terrain's and not a stratum's, and is refused at its own field.
#[test]
fn an_invalid_clearing_is_refused_at_its_own_field() {
    let spec = flat([0, 0], [16.0, 16.0]);
    let stratum = ScatterStratum::new("ground", 0.5).with_layer(ScatterLayer::new(
        "fern",
        "plants/fern",
        ScatterDensity::new(0.5),
    ));
    let cleared = |clearing: ScatterClearing| {
        spec.clone()
            .with_scatter_clearing(ScatterClearing::new([0.0, 0.0], [1.0, 1.0]))
            .with_scatter_clearing(clearing)
            .place_scatter(std::slice::from_ref(&stratum), SEED)
            .expect_err("the clearing is invalid")
            .path
    };
    let sound = ScatterClearing::new([2.0, 2.0], [1.0, 1.0]);
    assert_eq!(
        cleared(sound.with_margin(-0.5)),
        "scatter_clearings[1].margin"
    );
    assert_eq!(cleared(sound.with_bare(-0.5)), "scatter_clearings[1].bare");
    assert_eq!(
        cleared(ScatterClearing::new([2.0, 2.0], [1.0, -1.0])),
        "scatter_clearings[1].half_extents_xz"
    );
    assert_eq!(
        cleared(sound.with_yaw(f64::INFINITY)),
        "scatter_clearings[1].yaw"
    );
    assert_eq!(
        cleared(ScatterClearing::new([f64::NAN, 2.0], [1.0, 1.0])),
        "scatter_clearings[1].center_xz"
    );
    // A sound clearing beside a sound stratum is accepted.
    assert!(
        spec.clone()
            .with_scatter_clearing(sound.with_bare(0.5).with_margin(1.0))
            .place_scatter(std::slice::from_ref(&stratum), SEED)
            .is_ok()
    );
}

// Cost.

/// A 64 m chunk at a quarter-metre footprint is 65,536 candidates. Every term is
/// on, so every candidate that reaches the layers samples the splat weights.
///
/// Run in release with `--ignored --nocapture` to read the time.
/// The bound is only held in release.
#[test]
#[ignore = "a timing; run it in release with --nocapture"]
fn a_chunk_of_65_536_candidates_places_in_well_under_a_second() {
    let mut spec = valley([0, 0]);
    spec.size_xz = [64.0, 64.0];
    let strata = vec![
        ScatterStratum::new("ground", 0.25)
            .with_layer(ScatterLayer::new(
                "reed",
                "plants/reed",
                ScatterDensity::new(0.6)
                    .with_shore([1.5, 5.0])
                    .with_splat([1.0, 0.0, 0.6, 0.0]),
            ))
            .with_layer(ScatterLayer::new(
                "grass",
                "plants/grass",
                ScatterDensity::new(1.0)
                    .with_splat([1.0, 0.05, 0.3, 0.0])
                    .with_slope([20.0, 42.0])
                    .with_height([-2.0, 0.0, 5.0, 7.0])
                    .with_patch(ScatterPatch::new(11.0, 0.6)),
            )),
    ];
    let started = std::time::Instant::now();
    let placed = place(&spec, &strata);
    let elapsed = started.elapsed();
    let count: usize = placed.iter().map(|layer| layer.points.len()).sum();
    println!("placed {count} of 65,536 candidates in {elapsed:?}");
    assert!(count > 30_000, "{count} points");
    if !cfg!(debug_assertions) {
        assert!(elapsed.as_secs_f64() < 0.75, "placement took {elapsed:?}");
    }
}

#[test]
fn a_point_keeps_its_cell_when_a_density_is_raised_and_no_two_points_share_one() {
    let place = |base: f64| {
        let strata = [
            ScatterStratum::new("trees", 2.0).with_layer(ScatterLayer::new(
                "oak",
                "prop:oak",
                ScatterDensity::new(base),
            )),
        ];
        TerrainSpec::alpine("cells", 11)
            .place_scatter(&strata, 5)
            .expect("valid strata")
            .remove(0)
            .points
    };
    let sparse = place(0.3);
    let dense = place(0.9);
    assert!(!sparse.is_empty() && dense.len() > sparse.len());
    let cells: BTreeSet<[i64; 2]> = dense.iter().map(|p| p.cell).collect();
    assert_eq!(cells.len(), dense.len(), "one point a cell");
    for point in &sparse {
        let same = dense
            .iter()
            .find(|p| p.cell == point.cell)
            .expect("a raised density keeps every point");
        assert_eq!(same.position, point.position);
    }
}

/// A ragged clearing keeps its bare ground bare and lets the edge of its
/// margin wander: at one distance from the centre the share differs with the
/// direction, and past the margin and the wander it is whole.
#[test]
fn a_ragged_clearing_wanders_at_its_margin_and_stays_bare_within() {
    let even = ScatterClearing::round([10.0, -4.0], 0.4).with_margin(1.2);
    let ragged = even.with_ragged(0.6);
    assert!((ragged.reach() - 2.2).abs() < 1e-12);
    let ring = |clearing: &ScatterClearing, radius: f64| -> Vec<f64> {
        (0..48_u8)
            .map(|k| {
                let turn = f64::from(k) * std::f64::consts::TAU / 48.0;
                clearing.share_at(10.0 + radius * turn.cos(), -4.0 + radius * turn.sin())
            })
            .collect()
    };
    let spread = |shares: &[f64]| {
        let low = shares.iter().copied().fold(f64::INFINITY, f64::min);
        let high = shares.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (low, high)
    };
    assert_eq!(spread(&ring(&ragged, 0.39)), (0.0, 0.0));
    let (low, high) = spread(&ring(&even, 1.0));
    assert!((high - low).abs() < 1e-9, "an even margin is a circle");
    let (low, high) = spread(&ring(&ragged, 1.0));
    assert!(high - low > 0.3, "the margin's edge is {low} to {high}");
    assert_eq!(spread(&ring(&ragged, 2.21)), (1.0, 1.0));

    let mut spec = valley([0, 0]);
    spec.scatter_clearings = vec![even.with_ragged(-0.1)];
    let refused = spec
        .place_scatter(&one_layer(0.5, ScatterDensity::new(1.0)), 3)
        .expect_err("a negative wander is refused");
    assert_eq!(refused.path, "scatter_clearings[0].ragged");
}
