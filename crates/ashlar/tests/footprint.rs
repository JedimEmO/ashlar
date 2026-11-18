//! Footprints and the ring operations the roof, plan and layout builders share: winding,
//! validation by path, mitred offsets, splits, overlap, chamfers and simplification.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::cast_precision_loss,
    reason = "fixtures with exact coordinates"
)]

use ashlar::footprint::{
    MAX_FOOTPRINT_VERTICES, clean_ring, ring_area, ring_contains, ring_is_simple, rings_overlap,
    split_ring,
};
use ashlar::glam::DVec2;
use ashlar::{Footprint, ValidationError};
use proptest::prelude::*;

fn ring(points: &[[f64; 2]]) -> Vec<DVec2> {
    points.iter().map(|&[x, z]| DVec2::new(x, z)).collect()
}

fn refused(result: Result<Footprint, ValidationError>) -> ValidationError {
    match result {
        Ok(footprint) => panic!("accepted {footprint:?}"),
        Err(error) => error,
    }
}

fn assert_ring_eq(actual: &[DVec2], expected: &[[f64; 2]], tolerance: f64) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{actual:?} against {expected:?}"
    );
    for (a, e) in actual.iter().zip(expected) {
        assert!(
            (a.x - e[0]).abs() <= tolerance && (a.y - e[1]).abs() <= tolerance,
            "{actual:?} against {expected:?}"
        );
    }
}

#[test]
fn a_footprint_winds_counter_clockwise_and_holes_clockwise() {
    // The outer ring given clockwise, the hole counter-clockwise: both the wrong way.
    let outer = [[0.0, 0.0], [0.0, 20.0], [20.0, 20.0], [20.0, 0.0]];
    let hole = vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]];
    let footprint = Footprint::with_holes(outer, [hole]).unwrap();

    assert!(ring_area(footprint.outer()) > 0.0);
    assert!(ring_area(&footprint.holes()[0]) < 0.0);
    // Reversed, keeping the first vertex first; nothing else moves.
    assert_ring_eq(
        footprint.outer(),
        &[[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
        0.0,
    );
    assert_ring_eq(
        &footprint.holes()[0],
        &[[5.0, 5.0], [5.0, 15.0], [15.0, 15.0], [15.0, 5.0]],
        0.0,
    );
    assert!((footprint.area() - 300.0).abs() < 1e-12);

    // A ring already the right way is kept exactly.
    let given = [[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]];
    assert_ring_eq(Footprint::new(given).unwrap().outer(), &given, 0.0);

    // The solid is on the left of every edge, so every inward normal points into it.
    for edge in footprint.edges() {
        let middle = (edge.a + edge.b) * 0.5;
        assert!(
            footprint.contains(middle + edge.inward() * 0.01),
            "{edge:?}"
        );
        assert!(
            !footprint.contains(middle - edge.inward() * 0.01),
            "{edge:?}"
        );
    }
    // The court is outside the solid, and its rim is on it.
    assert!(!footprint.contains(DVec2::new(10.0, 10.0)));
    assert!(footprint.contains(DVec2::new(5.0, 10.0)));
}

#[test]
fn refused_footprints_name_what_is_wrong() {
    let bowtie = refused(Footprint::new([
        [0.0, 0.0],
        [4.0, 4.0],
        [4.0, 0.0],
        [0.0, 4.0],
    ]));
    assert_eq!(bowtie.path, "footprint.outer", "{bowtie}");
    assert!(bowtie.reason.contains("crosses"), "{bowtie}");

    let two = refused(Footprint::new([[0.0, 0.0], [4.0, 0.0]]));
    assert_eq!(two.path, "footprint.outer", "{two}");

    let nan = refused(Footprint::new([[0.0, 0.0], [f64::NAN, 0.0], [4.0, 4.0]]));
    assert_eq!(nan.path, "footprint.outer[1]", "{nan}");

    let short = refused(Footprint::new([
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 5.0],
        [5.0, 5.0],
        [4.96, 5.0],
        [0.0, 5.0],
    ]));
    assert_eq!(short.path, "footprint.outer[3]", "{short}");
    assert!(short.reason.contains("shorter than"), "{short}");

    // A triangle whose corner at (10, 0) is 4 degrees.
    let height = 10.0 * 4.0_f64.to_radians().tan();
    let spike = refused(Footprint::new([[0.0, 0.0], [10.0, 0.0], [0.0, height]]));
    assert_eq!(spike.path, "footprint.outer[1]", "{spike}");
    assert!(spike.reason.contains("4.00 degrees"), "{spike}");
    // At 6 degrees it builds.
    let height = 10.0 * 6.0_f64.to_radians().tan();
    assert!(Footprint::new([[0.0, 0.0], [10.0, 0.0], [0.0, height]]).is_ok());

    let outer = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    let crossing = refused(Footprint::with_holes(
        outer,
        [vec![[8.0, 4.0], [12.0, 4.0], [12.0, 6.0], [8.0, 6.0]]],
    ));
    assert_eq!(crossing.path, "footprint.holes[0]", "{crossing}");
    let outside = refused(Footprint::with_holes(
        outer,
        [vec![[20.0, 4.0], [22.0, 4.0], [22.0, 6.0], [20.0, 6.0]]],
    ));
    assert_eq!(outside.path, "footprint.holes[0]", "{outside}");
    let touching = refused(Footprint::with_holes(
        outer,
        [vec![[0.0, 4.0], [2.0, 4.0], [2.0, 6.0], [0.0, 6.0]]],
    ));
    assert_eq!(touching.path, "footprint.holes[0]", "{touching}");
    let two_holes = refused(Footprint::with_holes(
        outer,
        [
            vec![[2.0, 2.0], [4.0, 2.0], [4.0, 4.0], [2.0, 4.0]],
            vec![[3.0, 3.0], [6.0, 3.0], [6.0, 6.0], [3.0, 6.0]],
        ],
    ));
    assert_eq!(two_holes.path, "footprint.holes[1]", "{two_holes}");

    // 257 vertices round a circle, every edge and angle fine on its own.
    let circle = |n: usize| {
        (0..n).map(move |i| {
            let angle = std::f64::consts::TAU * i as f64 / n as f64;
            [40.0 * angle.cos(), 40.0 * angle.sin()]
        })
    };
    assert!(Footprint::new(circle(MAX_FOOTPRINT_VERTICES)).is_ok());
    let many = refused(Footprint::new(circle(MAX_FOOTPRINT_VERTICES + 1)));
    assert_eq!(many.path, "footprint.outer", "{many}");
    assert!(many.reason.contains("256"), "{many}");
}

#[test]
fn offset_edges_moves_each_edge_by_its_own_distance() {
    let rect = Footprint::rect([0.0, 0.0], [10.0, 6.0]).unwrap();
    let moved = rect.offset_edges(&[vec![0.28, 0.5, 0.28, 0.0]]).unwrap();
    assert_ring_eq(
        moved.outer(),
        &[[0.0, 0.28], [9.5, 0.28], [9.5, 5.72], [0.0, 5.72]],
        1e-12,
    );

    // The long side split at its middle, its halves moved 0.28 and 0.14: a step square to them.
    let split =
        Footprint::new([[0.0, 0.0], [5.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]]).unwrap();
    let stepped = split
        .offset_edges(&[vec![0.28, 0.14, 0.28, 0.28, 0.28]])
        .unwrap();
    assert_ring_eq(
        stepped.outer(),
        &[
            [0.28, 0.28],
            [5.0, 0.28],
            [5.0, 0.14],
            [9.72, 0.14],
            [9.72, 5.72],
            [0.28, 5.72],
        ],
        1e-12,
    );
    // Moved alike, the collinear vertex stays a vertex.
    let alike = split.offset(0.28).unwrap();
    assert_eq!(alike.outer().len(), 5);
    assert!((alike.outer()[1] - DVec2::new(5.0, 0.28)).length() < 1e-12);

    // A courtyard's hole grows when its edges move into the solid.
    let court = Footprint::with_holes(
        [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
        [vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]]],
    )
    .unwrap();
    let rooms = court.offset(0.5).unwrap();
    assert!((rooms.area() - (19.0 * 19.0 - 11.0 * 11.0)).abs() < 1e-9);
}

#[test]
fn an_offset_that_swallows_an_edge_is_refused() {
    // A slot 1 m wide cut into the top: its floor runs between two reflex corners.
    let slot = Footprint::new([
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 6.0],
        [5.5, 6.0],
        [5.5, 4.0],
        [4.5, 4.0],
        [4.5, 6.0],
        [0.0, 6.0],
    ])
    .unwrap();
    assert!(slot.interior_angle(0, 4) > std::f64::consts::PI);
    assert!(slot.interior_angle(0, 5) > std::f64::consts::PI);
    // Out by 0.4 m the slot is 0.2 m wide and still a slot.
    assert!(slot.offset(-0.4).is_ok());
    let error = slot.offset(-0.6).unwrap_err();
    assert_eq!(error.path, "footprint.offset", "{error}");
    assert!(error.reason.contains("edge 4"), "{error}");
}

#[test]
fn split_ring_cuts_an_l_at_its_reflex_vertex() {
    let l = ring(&[
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
    ]);
    let (behind, front) = split_ring(&l, DVec2::new(4.0, 0.0), DVec2::X);
    assert_eq!(behind.len(), 1, "{behind:?}");
    assert_eq!(front.len(), 1, "{front:?}");
    assert_ring_eq(
        &behind[0],
        &[[0.0, 0.0], [4.0, 0.0], [4.0, 10.0], [0.0, 10.0]],
        0.0,
    );
    assert_ring_eq(
        &front[0],
        &[[4.0, 0.0], [10.0, 0.0], [10.0, 4.0], [4.0, 4.0]],
        0.0,
    );
}

#[test]
fn split_ring_through_a_u_gives_three_pieces() {
    let u = ring(&[
        [0.0, 0.0],
        [12.0, 0.0],
        [12.0, 10.0],
        [8.0, 10.0],
        [8.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
    ]);
    let (behind, front) = split_ring(&u, DVec2::new(0.0, 6.0), DVec2::Y);
    assert_eq!(behind.len(), 1, "{behind:?}");
    assert_eq!(front.len(), 2, "{front:?}");
    // The arms are 4 m by 4 m; what is behind is the U's 96 m² less them.
    let areas: Vec<f64> = front.iter().chain(&behind).map(|p| ring_area(p)).collect();
    for (area, expected) in areas.iter().zip([16.0, 16.0, 64.0]) {
        assert!((area - expected).abs() < 1e-12, "{areas:?}");
    }
    assert_ring_eq(
        &front[0],
        &[[0.0, 6.0], [4.0, 6.0], [4.0, 10.0], [0.0, 10.0]],
        0.0,
    );
    assert_ring_eq(
        &behind[0],
        &[
            [0.0, 0.0],
            [12.0, 0.0],
            [12.0, 6.0],
            [8.0, 6.0],
            [8.0, 4.0],
            [4.0, 4.0],
            [4.0, 6.0],
            [0.0, 6.0],
        ],
        0.0,
    );
    // The same cut the other way round swaps the sides.
    let (behind, front) = split_ring(&u, DVec2::new(0.0, 6.0), -DVec2::Y);
    assert_eq!((behind.len(), front.len()), (2, 1));
}

#[test]
fn split_ring_parts_pieces_that_only_touch_at_a_vertex() {
    // A square with a wedge cut in from the right whose tip is on the line: both edges at the tip
    // are in front, and the solid wraps round behind it, so the front is two pieces.
    let notched = ring(&[
        [-3.0, -3.0],
        [3.0, -3.0],
        [3.0, -1.0],
        [0.0, 0.0],
        [3.0, 1.0],
        [3.0, 3.0],
        [-3.0, 3.0],
    ]);
    let (behind, front) = split_ring(&notched, DVec2::ZERO, DVec2::X);
    assert_eq!(front.len(), 2, "{front:?}");
    assert_ring_eq(
        &front[0],
        &[[0.0, -3.0], [3.0, -3.0], [3.0, -1.0], [0.0, 0.0]],
        0.0,
    );
    assert_ring_eq(
        &front[1],
        &[[0.0, 0.0], [3.0, 1.0], [3.0, 3.0], [0.0, 3.0]],
        0.0,
    );
    assert_eq!(behind.len(), 1, "{behind:?}");
    assert!((ring_area(&behind[0]) - 18.0).abs() < 1e-12);
    // A convex corner that touches the line from in front parts nothing.
    let wedge = ring(&[[0.0, 0.0], [3.0, -2.0], [3.0, 2.0]]);
    let (behind, front) = split_ring(&wedge, DVec2::ZERO, DVec2::X);
    assert_eq!((behind.len(), front.len()), (0, 1));
    assert!((ring_area(&front[0]) - 6.0).abs() < 1e-12);
}

#[test]
fn rings_overlap_sees_area_not_touch() {
    let square = |x: f64, z: f64, side: f64| {
        ring(&[[x, z], [x + side, z], [x + side, z + side], [x, z + side]])
    };
    let unit = square(0.0, 0.0, 1.0);
    assert!(!rings_overlap(&unit, &square(1.0, 0.0, 1.0)), "shared edge");
    assert!(
        !rings_overlap(&unit, &square(1.0, 1.0, 1.0)),
        "shared corner"
    );
    assert!(rings_overlap(&unit, &unit), "identical");
    assert!(rings_overlap(&unit, &square(0.25, 0.25, 0.5)), "nested");
    assert!(
        rings_overlap(&square(0.25, 0.25, 0.5), &unit),
        "nested, the other way"
    );
    assert!(rings_overlap(&unit, &square(0.5, 0.5, 1.0)), "crossing");
    assert!(
        !rings_overlap(&unit, &square(1.0 + 1e-7, 0.0, 1.0)),
        "a 1e-7 m gap"
    );
    // An L and the square in its notch touch along two edges and share nothing.
    let l = ring(&[
        [0.0, 0.0],
        [2.0, 0.0],
        [2.0, 1.0],
        [1.0, 1.0],
        [1.0, 2.0],
        [0.0, 2.0],
    ]);
    assert!(!rings_overlap(&l, &square(1.0, 1.0, 1.0)), "the notch");
    assert!(
        rings_overlap(&l, &square(0.9, 0.9, 1.0)),
        "into the corner by 0.1 m"
    );
}

#[test]
fn chamfered_cuts_only_corners_sharper_than_the_limit() {
    // A wedge: 40 degrees at the origin, 90 at the two right-hand corners, 140 at the last.
    let top = 8.0 / 40.0_f64.to_radians().tan();
    let wedge = Footprint::new([[0.0, 0.0], [12.0, 0.0], [12.0, 8.0], [top, 8.0]]).unwrap();
    assert!((wedge.interior_angle(0, 0).to_degrees() - 40.0).abs() < 1e-9);
    let cut = wedge.chamfered(60.0_f64.to_radians(), 1.2).unwrap();
    let toward_top = DVec2::new(top, 8.0).normalize() * 1.2;
    assert_ring_eq(
        cut.outer(),
        &[
            [toward_top.x, toward_top.y],
            [1.2, 0.0],
            [12.0, 0.0],
            [12.0, 8.0],
            [top, 8.0],
        ],
        1e-12,
    );
    // Both new corners lie 1.2 m from the old one.
    for corner in &cut.outer()[..2] {
        assert!((corner.length() - 1.2).abs() < 1e-12);
    }
    // A limit under every corner leaves the ring as it was.
    assert_eq!(wedge.chamfered(30.0_f64.to_radians(), 1.2).unwrap(), wedge);
}

#[test]
fn simplified_drops_collinear_vertices_only() {
    let midpoints = Footprint::new([
        [0.0, 0.0],
        [5.0, 0.0],
        [10.0, 0.0],
        [10.0, 6.0],
        [5.0, 6.0],
        [0.0, 6.0],
    ])
    .unwrap();
    assert_ring_eq(
        midpoints.simplified().outer(),
        &[[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]],
        0.0,
    );
    let l = Footprint::new([
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
    ])
    .unwrap();
    assert_eq!(l.simplified(), l);
}

#[test]
fn a_footprint_round_trips_through_ron() {
    let court = Footprint::with_holes(
        [
            [0.0, 0.0],
            [18.0, 0.0],
            [18.0, 9.0],
            [14.0, 13.0],
            [0.0, 13.0],
        ],
        [vec![[4.0, 4.0], [4.0, 8.0], [8.0, 8.0], [8.0, 4.0]]],
    )
    .unwrap();
    let text = ron::to_string(&court).unwrap();
    let back: Footprint = ron::from_str(&text).unwrap();
    assert_eq!(back, court);
    // A box with no holes writes no `holes` key.
    let plain = Footprint::rect([0.0, 0.0], [4.0, 3.0]).unwrap();
    assert!(!ron::to_string(&plain).unwrap().contains("holes"));

    let bowtie =
        ron::from_str::<Footprint>("(outer: [(0.0, 0.0), (4.0, 4.0), (4.0, 0.0), (0.0, 4.0)])");
    let error = bowtie.unwrap_err().to_string();
    assert!(error.contains("footprint.outer"), "{error}");
    let unknown =
        ron::from_str::<Footprint>("(outer: [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0)], roof: 1)");
    assert!(unknown.is_err());
}

#[test]
fn transformed_and_principal_yaw_lay_the_longest_edge_on_an_axis() {
    let rect = Footprint::rect([0.0, 0.0], [12.0, 5.0]).unwrap();
    assert_eq!(rect.principal_yaw(), 0.0);
    let turned = rect.transformed(0.3, DVec2::new(100.0, -40.0));
    assert!((turned.area() - 60.0).abs() < 1e-9);
    let yaw = turned.principal_yaw();
    assert!((yaw - 0.3).abs() < 1e-12, "{yaw}");
    let back = turned.transformed(-yaw, DVec2::ZERO);
    let edge = back.edge(0, 0);
    assert!(edge.direction().y.abs() < 1e-12, "{edge:?}");
    // A turn past a quarter is read modulo one.
    let far = rect.transformed(1.2, DVec2::ZERO).principal_yaw();
    assert!(
        (far - (1.2 - std::f64::consts::FRAC_PI_2)).abs() < 1e-12,
        "{far}"
    );
    // The yaw poses a module along the edge.
    let edge = turned.edge(0, 0);
    let x = ashlar::glam::DQuat::from_rotation_y(edge.yaw()) * ashlar::glam::DVec3::X;
    assert!((x.x - edge.direction().x).abs() < 1e-12 && (x.z - edge.direction().y).abs() < 1e-12);
}

/// A star-shaped ring: `n` vertices at increasing angles, each at its own radius.
fn star(radii: &[f64], phase: f64) -> Vec<DVec2> {
    let n = radii.len();
    radii
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let angle = phase + std::f64::consts::TAU * i as f64 / n as f64;
            DVec2::new(r * angle.cos(), r * angle.sin())
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any straight cut of a star-shaped ring keeps every square metre, on the right side.
    #[test]
    fn split_ring_keeps_every_square_metre(
        radii in proptest::collection::vec(2.0..10.0_f64, 3..24),
        phase in 0.0..1.0_f64,
        angle in 0.0..std::f64::consts::TAU,
        offset in -6.0..6.0_f64,
        snap in any::<bool>(),
    ) {
        let shape = star(&radii, phase);
        prop_assume!(ring_is_simple(&shape));
        let normal = DVec2::new(angle.cos(), angle.sin());
        // Half the cases run the line through a vertex.
        let point = if snap { shape[0] } else { normal * offset };
        let (behind, front) = split_ring(&shape, point, normal);
        let total: f64 = behind.iter().chain(&front).map(|p| ring_area(p)).sum();
        prop_assert!((total - ring_area(&shape)).abs() < 1e-9, "{total} of {}", ring_area(&shape));
        for (pieces, sign) in [(&behind, -1.0), (&front, 1.0)] {
            for piece in pieces {
                prop_assert!(ring_area(piece) > 0.0);
                prop_assert!(ring_is_simple(piece));
                prop_assert_eq!(&clean_ring(piece, 1e-9), piece);
                for p in piece {
                    prop_assert!(sign * (*p - point).dot(normal) >= -1e-9);
                    prop_assert!(ring_contains(&shape, *p));
                }
            }
        }
    }
}

/// A histogram: bars one metre wide standing on `z = 0`, each `heights[i]` tall.
fn histogram(heights: &[u8]) -> Vec<DVec2> {
    let mut points = vec![DVec2::ZERO];
    for (i, h) in heights.iter().enumerate() {
        points.push(DVec2::new(i as f64, f64::from(*h)));
        points.push(DVec2::new(i as f64 + 1.0, f64::from(*h)));
    }
    points.push(DVec2::new(heights.len() as f64, 0.0));
    points.reverse();
    clean_ring(&points, 1e-9)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Cuts along the grid of an orthogonal ring run through its vertices and along its edges.
    #[test]
    fn split_ring_handles_cuts_along_edges_and_through_vertices(
        heights in proptest::collection::vec(1_u8..6, 1..10),
        across in any::<bool>(),
        at in 0_u8..7,
        flip in any::<bool>(),
    ) {
        let shape = histogram(&heights);
        prop_assume!(shape.len() >= 4);
        let normal = if across { DVec2::Y } else { DVec2::X } * if flip { -1.0 } else { 1.0 };
        let point = if across { DVec2::new(0.0, f64::from(at)) } else { DVec2::new(f64::from(at), 0.0) };
        let (behind, front) = split_ring(&shape, point, normal);
        let total: f64 = behind.iter().chain(&front).map(|p| ring_area(p)).sum();
        prop_assert!((total - ring_area(&shape)).abs() < 1e-9, "{total} of {}", ring_area(&shape));
        for (pieces, sign) in [(&behind, -1.0), (&front, 1.0)] {
            for piece in pieces {
                prop_assert!(ring_is_simple(piece), "{piece:?}");
                for p in piece {
                    prop_assert!(sign * (*p - point).dot(normal) >= -1e-9);
                }
            }
        }
        // No two pieces share area.
        let all: Vec<&Vec<DVec2>> = behind.iter().chain(&front).collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                prop_assert!(!rings_overlap(a, b), "{a:?} and {b:?}");
            }
        }
    }
}
