//! `FootprintRoof` refuses what it cannot build by path, before any mesher runs, and its ridge
//! stands where the skeleton puts it.

use ashlar::Footprint;
use ashlar::roof::{FootprintRoof, RoofSpec};

fn rect() -> Footprint {
    Footprint::rect([0.0, 0.0], [10.0, 6.0]).expect("a rectangle")
}

fn refused(roof: FootprintRoof) -> String {
    roof.build().expect_err("refused").path
}

#[test]
fn gables_need_a_triangular_hip_end() {
    let pitch = 40_f64.to_radians();
    // Edges 1 and 3 are the short ends, whose faces are triangles meeting the ridge.
    let part = FootprintRoof::hip("t:roof", rect(), pitch)
        .gable(1)
        .build()
        .expect("a gable");
    assert!(part.elements.iter().any(|e| e.id == "gable_1"));
    assert!(part.elements.iter().any(|e| e.id == "barge_1"));

    // A long side's face is a trapezoid.
    assert_eq!(
        refused(FootprintRoof::hip("t:roof", rect(), pitch).gable(0)),
        "parts[t:roof].gables[0]"
    );
    // A square's ends meet at one apex with four faces, so there is no ridge to carry out.
    let square = Footprint::rect([0.0, 0.0], [10.0, 10.0]).expect("a square");
    assert_eq!(
        refused(FootprintRoof::hip("t:roof", square, pitch).gable(1)),
        "parts[t:roof].gables[0]"
    );
    // Edge 4 of a courtyard is the court's first edge, not an outer one.
    let court = Footprint::with_holes(
        [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
        [vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]]],
    )
    .expect("a courtyard");
    assert_eq!(
        refused(FootprintRoof::hip("t:roof", court, pitch).gable(4)),
        "parts[t:roof].gables[0]"
    );
    // A mansard takes none.
    let mansard = FootprintRoof::mansard(
        "t:roof",
        rect(),
        65_f64.to_radians(),
        1.2,
        20_f64.to_radians(),
    );
    assert_eq!(refused(mansard.gable(1)), "parts[t:roof].gables[0]");
    // Two gables on one corner: the second is refused.
    let long = Footprint::rect([0.0, 0.0], [10.0, 6.0]).expect("a rectangle");
    assert_eq!(
        refused(FootprintRoof::hip("t:roof", long, pitch).gable(1).gable(2)),
        "parts[t:roof].gables[1]"
    );
    // Through the spec, both ends gabled.
    let spec = RoofSpec::Gable {
        pitch,
        ends: vec![1, 3],
    };
    let part = spec.roof("t:roof", rect()).build().expect("both ends");
    assert!(
        ["gable_1", "gable_3"]
            .iter()
            .all(|id| part.elements.iter().any(|e| e.id == *id))
    );
}

/// A lot counts its own edges, collinear vertices and all, and so does the spec: a 20 x 12
/// rectangle with a vertex at `[7, 0]` has its short ends at edges 2 and 4, which are edges 1
/// and 3 of the roof's simplified ring.
#[test]
fn spec_gable_ends_count_the_footprints_own_edges() {
    let pitch = 40_f64.to_radians();
    let footprint = Footprint::new([
        [0.0, 0.0],
        [7.0, 0.0],
        [20.0, 0.0],
        [20.0, 12.0],
        [0.0, 12.0],
    ])
    .expect("a rectangle with a collinear vertex");
    let spec = RoofSpec::Gable {
        pitch,
        ends: vec![2, 4],
    };
    let part = spec
        .roof("t:roof", footprint.clone())
        .build()
        .expect("both short ends");
    assert!(
        ["gable_1", "gable_3"]
            .iter()
            .all(|id| part.elements.iter().any(|e| e.id == *id))
    );
    // Edge 0 and edge 1 both lie on the simplified ring's edge 0, a long side.
    for end in [0, 1] {
        let spec = RoofSpec::Gable {
            pitch,
            ends: vec![end],
        };
        assert_eq!(
            refused(spec.roof("t:roof", footprint.clone())),
            "parts[t:roof].gables[0]",
            "edge {end}"
        );
    }
}

#[test]
fn out_of_range_roofs_are_refused_by_path() {
    let roof = |pitch: f64| FootprintRoof::hip("t:roof", rect(), pitch.to_radians());
    assert_eq!(refused(roof(80.0)), "parts[t:roof].tiers[0].pitch");
    assert_eq!(refused(roof(4.0)), "parts[t:roof].tiers[0].pitch");
    assert!(roof(75.0).build().is_ok());

    // The rectangle is 3 m deep, so a lower tier may run 2.4 m in and no further.
    let mansard = |run: f64| {
        FootprintRoof::mansard(
            "t:roof",
            rect(),
            65_f64.to_radians(),
            run,
            20_f64.to_radians(),
        )
    };
    assert!(mansard(2.4).build().is_ok());
    assert_eq!(refused(mansard(2.5)), "parts[t:roof].run");
    assert_eq!(refused(mansard(0.2)), "parts[t:roof].run");
    let steep_cap = FootprintRoof::mansard(
        "t:roof",
        rect(),
        65_f64.to_radians(),
        1.2,
        50_f64.to_radians(),
    );
    assert_eq!(refused(steep_cap), "parts[t:roof].tiers[1].pitch");

    // A 0.4 m notch floor between two reflex corners: pushed out 0.35 m, both walls of the notch
    // close in on it from either end and it would turn inside out.
    let notched = Footprint::new([
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 6.0],
        [5.2, 6.0],
        [5.2, 4.0],
        [4.8, 4.0],
        [4.8, 6.0],
        [0.0, 6.0],
    ])
    .expect("a notched rectangle");
    let pitch = 35_f64.to_radians();
    assert_eq!(
        refused(FootprintRoof::hip("t:roof", notched, pitch)),
        "parts[t:roof].overhang"
    );
    let wide = Footprint::new([
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 6.0],
        [5.5, 6.0],
        [5.5, 4.0],
        [4.5, 4.0],
        [4.5, 6.0],
        [0.0, 6.0],
    ])
    .expect("a wider notch");
    let built = FootprintRoof::hip("t:roof", wide, pitch).build();
    assert!(built.is_ok(), "{:?}", built.err());

    assert_eq!(
        refused(FootprintRoof::hip("t:roof", rect(), pitch).deck(0.6)),
        "parts[t:roof].deck"
    );
    assert_eq!(
        refused(FootprintRoof::hip("t:roof", rect(), pitch).overhang(1.6)),
        "parts[t:roof].overhang"
    );
}

#[test]
fn the_ridge_height_of_a_hip_is_its_depth_times_its_slope() {
    let pitch = 40_f64.to_radians();
    let roof = FootprintRoof::hip("t:roof", rect(), pitch);
    let height = roof.ridge_height().expect("a height");
    assert!((height - 3.0 * pitch.tan()).abs() < 1e-9, "{height}");
    // A mansard rises steeply for its run, then gently for the rest of the depth.
    let (lower, upper) = (65_f64.to_radians(), 20_f64.to_radians());
    let mansard = FootprintRoof::mansard("t:roof", rect(), lower, 1.2, upper);
    let height = mansard.ridge_height().expect("a height");
    assert!((height - (1.2 * lower.tan() + 1.8 * upper.tan())).abs() < 1e-9);
}

#[test]
fn a_mansard_has_a_curb_round_each_ring_of_its_break() {
    let (lower, upper) = (65_f64.to_radians(), 20_f64.to_radians());
    let ids = |part: &ashlar::Part| -> Vec<String> {
        part.elements
            .iter()
            .filter(|e| e.id.starts_with("curb_"))
            .map(|e| e.id.clone())
            .collect()
    };
    let part = FootprintRoof::mansard("t:roof", rect(), lower, 1.2, upper)
        .build()
        .expect("a mansard");
    assert_eq!(ids(&part), ["curb_0"]);
    // Upper and lower tier each give every face a slab; the rectangle has four.
    let slabs = part
        .elements
        .iter()
        .filter(|e| e.id.starts_with("slab_"))
        .count();
    assert_eq!(slabs, 8);
    let court = Footprint::with_holes(
        [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
        [vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]]],
    )
    .expect("a courtyard");
    let part = FootprintRoof::mansard("t:roof", court, lower, 1.2, upper)
        .build()
        .expect("a courtyard mansard");
    assert_eq!(ids(&part), ["curb_0", "curb_1"]);
    // A hip has none.
    let part = FootprintRoof::hip("t:roof", rect(), lower)
        .build()
        .expect("a hip");
    assert_eq!(ids(&part), Vec::<String>::new());
}
