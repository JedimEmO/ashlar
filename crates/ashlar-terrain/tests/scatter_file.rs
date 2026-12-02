//! A chunk's placement survives the cooked `.scatter` file.
//!
//! The file quantises a point and drops its lattice cell. These tests hold it to
//! what a game relies on: every value comes back within half a step, the order is
//! kept, and the cell worked out from a decoded position is the cell placement gave.

use ashlar::scatter::{HEADER_BYTES, ScatterFile, ScatterId};
use ashlar_terrain::{
    PlacedLayer, RiverSpline, ScatterDensity, ScatterLayer, ScatterPatch, ScatterStratum,
    TerrainSpec,
};

const SEED: u64 = 0x5CA7_7E12;

fn valley(coords: [i32; 2], size: f64) -> TerrainSpec {
    let mut spec = TerrainSpec::river_valley("terrain:valley", 91)
        .with_chunk_coords(coords)
        .with_river(RiverSpline::new(
            vec![[-45.0, -8.0], [-10.0, 4.0], [22.0, -3.0], [55.0, 6.0]],
            6.5,
            1.4,
            3.5,
            [1.6, 1.1],
            "showcase:riverbed",
            "showcase:river-water",
        ));
    spec.size_xz = [size, size];
    spec
}

/// A forest floor at 0.25 m in two layers and one bare one, under trees at 2.3 m.
fn strata() -> Vec<ScatterStratum> {
    vec![
        ScatterStratum::new("floor", 0.25)
            .with_layer(
                ScatterLayer::new(
                    "fern",
                    "plants/fern",
                    ScatterDensity::new(0.5).with_patch(ScatterPatch::new(6.0, 0.8)),
                )
                .with_scale_range([0.5, 1.5]),
            )
            .with_layer(ScatterLayer::new(
                "bare",
                "plants/none",
                ScatterDensity::new(0.0),
            ))
            .with_layer(ScatterLayer::new(
                "heath",
                "plants/heath",
                ScatterDensity::new(0.5).with_slope([20.0, 35.0]),
            )),
        ScatterStratum::new("trees", 2.3).with_layer(
            ScatterLayer::new("pine", "plants/pine", ScatterDensity::new(0.8))
                .with_scale_range([1.0, 1.0]),
        ),
    ]
}

fn placed(spec: &TerrainSpec, strata: &[ScatterStratum]) -> Vec<PlacedLayer> {
    spec.place_scatter(strata, SEED)
        .expect("the strata are valid")
}

/// Round-trip `spec`'s placement and compare every point with what was placed.
#[expect(
    clippy::cast_possible_truncation,
    reason = "placed values narrow to f32 to compare with a decoded point"
)]
fn round_trip(spec: &TerrainSpec, strata: &[ScatterStratum]) -> usize {
    let placed = placed(spec, strata);
    let file = spec.scatter_file(strata, &placed).expect("gathers");
    let bytes = file.encode().expect("encodes");
    let decoded = ScatterFile::decode(&bytes).expect("decodes");

    assert_eq!(decoded.coords, spec.chunk_coords);
    assert_eq!(decoded.layers.len(), placed.len());
    let step = (spec.size_xz[0] / 65_535.0) as f32;
    let (mut points, mut tilted) = (0, 0);
    for (l, (from, layer)) in placed.iter().zip(&decoded.layers).enumerate() {
        let stratum = &decoded.strata[layer.stratum as usize];
        assert_eq!(
            (&from.stratum, &from.layer, &from.species),
            (&stratum.id, &layer.id, &layer.species)
        );
        assert_eq!(from.points.len(), layer.points.len());
        let scale_step = ((layer.scale_range[1] - layer.scale_range[0]) / 65_535.0) as f32;
        for (p, (point, got)) in from.points.iter().zip(&layer.points).enumerate() {
            // The cell placement gave, from the quantised position alone, and from
            // the unquantised file as well.
            assert_eq!(decoded.cell(l, p), Some(point.cell), "layer {l} point {p}");
            assert_eq!(file.cell(l, p), Some(point.cell));
            assert_eq!(
                decoded.id(l, p),
                Some(ScatterId::new(&from.stratum, point.cell))
            );

            let [x, y, z] = point.position.map(|v| v as f32);
            assert!((got.position[0] - x).abs() <= step * 0.51);
            assert!((got.position[2] - z).abs() <= step * 0.51);
            assert!(
                (got.position[1] - y).abs() <= 0.000_51,
                "height moved {} m",
                (got.position[1] - y).abs()
            );
            let turn = (got.yaw - point.yaw as f32).abs();
            assert!(turn.min(std::f32::consts::TAU - turn) <= 0.000_05);
            assert!((got.scale - point.scale as f32).abs() <= scale_step * 0.51 + 1.0e-6);
            assert!((got.rank - point.rank as f32).abs() <= 1.0 / 65_536.0);
            assert_eq!(u32::from(got.seed), point.seed >> 16);
            // The ground's normal, within the half degree two bytes hold.
            let dot: f64 = (0..3)
                .map(|i| point.normal[i] * f64::from(got.normal[i]))
                .sum();
            let off = dot.clamp(-1.0, 1.0).acos().to_degrees();
            assert!(off <= 0.6, "layer {l} point {p}: normal {off} degrees off");
            tilted += usize::from(point.normal[1] < 0.999);
        }
        assert!(
            layer
                .points
                .windows(2)
                .all(|pair| pair[0].rank <= pair[1].rank)
        );
        points += layer.points.len();
    }

    // The same placement gives the same bytes.
    let again = spec
        .scatter_file(strata, &self::placed(spec, strata))
        .expect("gathers")
        .encode()
        .expect("encodes");
    assert_eq!(bytes, again);
    assert!(tilted > 0, "none of {points} points stands on a slope");
    points
}

#[test]
fn every_decoded_point_names_the_cell_it_was_placed_in() {
    // Chunks either side of the origin and far on the negative side, where a
    // truncating division would name the wrong cell.
    for coords in [[0, 0], [-1, -1], [-7, 3], [2, -5]] {
        let points = round_trip(&valley(coords, 32.0), &strata());
        assert!(points > 4_000, "chunk {coords:?} placed {points} points");
    }
}

#[test]
fn a_64_m_chunk_at_a_quarter_metre_keeps_its_cells() {
    // 65,536 candidates, every one claimed, on a chunk at negative coordinates.
    let full = vec![
        ScatterStratum::new("floor", 0.25).with_layer(ScatterLayer::new(
            "moss",
            "plants/moss",
            ScatterDensity::new(1.0),
        )),
    ];
    let mut spec = TerrainSpec::alpine("terrain:alp", 7).with_chunk_coords([-3, -2]);
    spec.size_xz = [64.0, 64.0];
    let points = round_trip(&spec, &full);
    assert_eq!(points, 65_536);
}

#[test]
fn a_point_is_sixteen_bytes_before_compression() {
    let spec = valley([0, 0], 32.0);
    let strata = strata();
    let placed = placed(&spec, &strata);
    let file = spec.scatter_file(&strata, &placed).expect("gathers");
    let bytes = file.encode().expect("encodes");
    let directory: usize = strata
        .iter()
        .map(|s| {
            10 + s.id.len()
                + s.layers
                    .iter()
                    .map(|l| 40 + l.id.len() + l.species.len())
                    .sum::<usize>()
        })
        .sum();
    assert_eq!(bytes.len(), HEADER_BYTES + directory + file.points() * 16);
}

#[test]
fn layers_that_are_not_the_stratas_are_refused() {
    let spec = valley([0, 0], 32.0);
    let strata = strata();
    let mut placed = placed(&spec, &strata);
    placed.swap(0, 2);
    let err = spec
        .scatter_file(&strata, &placed)
        .expect_err("out of order");
    assert_eq!(err.path, "placed[0]");
    placed.pop();
    let err = spec.scatter_file(&strata, &placed).expect_err("one short");
    assert_eq!(err.path, "placed");

    let mut oblong = spec;
    oblong.size_xz = [32.0, 48.0];
    let err = oblong.scatter_file(&strata, &[]).expect_err("not square");
    assert_eq!(err.path, "size_xz");
}
