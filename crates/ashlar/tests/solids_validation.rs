//! Solids that cannot be built soundly are refused before any backend runs.
//!
//! Each case here was once accepted and then meshed into something other
//! than what the recipe asked for: an offset turned inside out, a crown
//! shaped like an M, a tube folded through itself on the inside of a bend, a
//! closed ring that unwound its twist in its last segment. The tests name the
//! path each refusal must carry, because that is how an author finds it.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{ArchStyle, Axis, CapBevel, Geometry, LoftStation, Pose, Profile2D, Shape, Spine3D};

/// The distance from `p` to the line through `a` and `b`.
fn line_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    (b - a).perp_dot(p - a).abs() / a.distance(b)
}

#[test]
fn an_inward_offset_past_the_half_width_is_refused_not_turned_inside_out() {
    // A 1 m square offset inwards by 0.8 m turns inside out twice and comes
    // back counter-clockwise as the ring a 0.2 m offset gives.
    let square = Profile2D::rect([1.0, 1.0]);
    for thickness in [0.5, 0.6, 0.8, 0.95] {
        assert!(
            square.clone().hollow(thickness).evaluate("p").is_err(),
            "hollow({thickness}) of a 1 m square must be refused"
        );
        assert!(
            square.clone().offset_by(-thickness).evaluate("p").is_err(),
            "offset_by(-{thickness}) of a 1 m square must be refused"
        );
    }
    assert!(
        Profile2D::rect([1.6, 1.0])
            .offset_by(-0.9)
            .evaluate("p")
            .is_err()
    );

    // An offset that fits leaves exactly the inset square.
    let wall = square.hollow(0.1).evaluate("p").unwrap();
    let hole = &wall.holes[0];
    assert_eq!(hole.len(), 4);
    for corner in [[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]] {
        assert!(
            hole.iter()
                .any(|p| DVec2::from_array(*p).distance(DVec2::from_array(corner)) < 1e-12),
            "inset corner {corner:?} missing from {hole:?}"
        );
    }
}

#[test]
fn an_inward_offset_keeps_its_distance_at_a_sharp_corner() {
    // The corner at (4, 0) is about 14 degrees. Every offset vertex must be
    // the offset distance from both edges that meet at its corner.
    let source = [[0.0, 0.0], [4.0, 0.0], [0.0, 1.0]];
    let inset = Profile2D::polygon(source)
        .offset_by(-0.05)
        .evaluate("p")
        .unwrap();
    assert_eq!(inset.outer.len(), 3);
    let src: Vec<DVec2> = source.iter().map(|p| DVec2::from_array(*p)).collect();
    for p in &inset.outer {
        let p = DVec2::from_array(*p);
        let near = (0..3)
            .min_by(|&a, &b| p.distance(src[a]).total_cmp(&p.distance(src[b])))
            .unwrap();
        for edge in [(near + 2) % 3, near] {
            let d = line_distance(p, src[edge], src[(edge + 1) % 3]);
            assert!((d - 0.05).abs() < 1e-9, "{p} is {d} from edge {edge}");
        }
    }
}

#[test]
fn a_pointed_arch_lower_than_half_its_width_is_refused() {
    // Width 2 and rise 0.6 put each haunch at 0.68, above the 0.6 apex.
    let low = Profile2D::arch(2.0, 0.0, 0.6, ArchStyle::Pointed, 16);
    let err = low.evaluate("arch").unwrap_err();
    assert_eq!(err.path, "arch");
    assert!(err.reason.contains("pointed"), "{}", err.reason);

    // At exactly half the width it is a semicircle, and above it a point.
    for rise in [1.0, 1.4, 2.5] {
        let arch = Profile2D::arch(2.0, 0.0, rise, ArchStyle::Pointed, 16)
            .evaluate("arch")
            .unwrap();
        let top = arch
            .outer
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            (top - rise).abs() < 1e-9,
            "rise {rise}: crown peaks at {top}"
        );
    }
}

#[test]
fn a_closed_sweep_refuses_a_taper_or_a_twist_it_cannot_close() {
    let profile = [[-0.05, -0.05], [0.05, -0.05], [0.05, 0.05], [-0.05, 0.05]];
    let ring = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 1.0],
        [2.0, 0.0, 2.0],
        [1.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
        [0.0, 0.0, 1.0],
    ];
    let closed_with = |twist: f64, scale: f64| {
        let mut geometry = Geometry::sweep_closed(profile, ring);
        if let Shape::Sweep {
            twist_degrees,
            scale_end,
            ..
        } = &mut geometry.shape
        {
            *twist_degrees = twist;
            *scale_end = scale;
        }
        geometry
    };
    // The last ring meets the first untwisted, so a 45 degree twist would
    // unwind across the final segment.
    let err = closed_with(45.0, 1.0).check().unwrap_err();
    assert_eq!(err.path, "geometry.twist_degrees");
    let err = closed_with(0.0, 0.5).check().unwrap_err();
    assert_eq!(err.path, "geometry.scale_end");
    closed_with(360.0, 1.0).check().unwrap();
}

#[test]
fn a_sweep_round_a_bend_tighter_than_its_profile_is_refused_by_validation() {
    // A 0.2 m tube round a centre line of radius 0.15 m folds on the inside.
    let tube = Profile2D::circle(0.2, 16);
    let bend = Spine3D::arc_3pt([0.15, 0.0, 0.0], [0.106, 0.0, 0.106], [0.0, 0.0, 0.15], 6);
    let err = Geometry::sweep_curve(tube.clone(), bend)
        .check()
        .unwrap_err();
    assert_eq!(err.path, "geometry.path");
    assert!(err.reason.contains("folds"), "{}", err.reason);

    let wide = Spine3D::arc_3pt([0.6, 0.0, 0.0], [0.424, 0.0, 0.424], [0.0, 0.0, 0.6], 6);
    Geometry::sweep_curve(tube, wide).check().unwrap();
}

#[test]
fn a_chain_whose_wire_is_thicker_than_its_bend_is_refused() {
    let spine = Spine3D::polyline([[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
    // Width 3 r leaves a centre-line bend radius of half the wire's radius.
    let err = Geometry::chain_along(&spine, 0.2, 0.09, 0.03, 10).unwrap_err();
    assert_eq!(err.path, "chain");
    let chain = Geometry::chain_along(&spine, 0.22, 0.13, 0.028, 10).unwrap();
    chain.check().unwrap();
}

#[test]
fn a_deform_without_refinement_is_accepted() {
    // `max_edge` documents 0 as "warp the solid's own vertices".
    let twisted = Geometry::cuboid([0.2, 2.0, 0.2]).twisted(Axis::Y, [0.0, 2.0], 30.0, 0.0);
    twisted.check().unwrap();

    let err = Geometry::cuboid([0.2, 2.0, 0.2])
        .twisted(Axis::Y, [0.0, 2.0], 30.0, 0.001)
        .check()
        .unwrap_err();
    assert_eq!(err.path, "geometry.max_edge");
}

#[test]
fn a_loft_between_different_vertex_counts_keeps_the_square_corners() {
    let stations = [
        LoftStation::at_y(0.0, Profile2D::centered_rect([0.8, 0.8])),
        LoftStation::at_y(1.0, Profile2D::circle(0.42, 36)),
    ];
    let (positions, _, _) = ashlar::loft::tessellate_loft(&stations, false, 45.0).unwrap();
    for [x, z] in [[-0.4, -0.4], [0.4, -0.4], [0.4, 0.4], [-0.4, 0.4]] {
        let corner = DVec3::new(x, 0.0, z);
        assert!(
            positions.iter().any(|p| p.distance(corner) < 1e-9),
            "the plinth corner {corner} was cut off"
        );
    }
}

#[test]
fn a_loft_whose_station_crosses_its_neighbours_plane_is_refused_at_that_station() {
    let wide = Profile2D::centered_rect([2.0, 0.2]);
    let tilted = Pose::at([0.0, 0.0, 0.1]).rotated(DQuat::from_rotation_y(0.6435));
    let loft = Geometry::loft([
        LoftStation::at_z(0.0, wide.clone()),
        LoftStation::new(tilted, wide),
    ]);
    let err = loft.check().unwrap_err();
    assert_eq!(err.path, "geometry.stations[1]");
}

#[test]
fn a_closed_sweep_rolled_into_itself_by_its_own_path_is_refused() {
    // No authored twist: the roll comes from the holonomy of this non-planar
    // loop, and it is enough to pass a thin ribbon through itself.
    let path = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 1.5, 1.0],
        [1.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
    ];
    let ribbon = [[-0.3, -0.02], [0.3, -0.02], [0.3, 0.02], [-0.3, 0.02]];
    let err = Geometry::sweep_closed(ribbon, path).check().unwrap_err();
    assert_eq!(err.path, "geometry.path");
    assert!(err.reason.contains("tangles"), "{}", err.reason);

    let bar = [[-0.3, -0.05], [0.3, -0.05], [0.3, 0.05], [-0.3, 0.05]];
    Geometry::sweep_closed(bar, path).check().unwrap();
}

#[test]
fn a_cap_bevel_on_a_corner_too_sharp_to_mitre_is_refused_by_validation() {
    // The star's tips are too sharp for the bevel's mitred cutter to follow.
    let star = Geometry::extrude_profile(Profile2D::star(1.0, 0.3, 5), 0.4)
        .with_cap_bevel(CapBevel::chamfer(0.03));
    let err = star.check().unwrap_err();
    assert_eq!(err.path, "geometry.bevel");
    assert!(err.reason.contains("outline corner"), "{}", err.reason);

    // So is a sharp corner of a hole.
    let sliver = vec![[0.2, 0.2], [0.8, 0.25], [0.2, 0.3]];
    let plate = Geometry::extrude_with_holes(
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        vec![sliver],
        0.2,
    )
    .with_cap_bevel(CapBevel::chamfer(0.02));
    let err = plate.check().unwrap_err();
    assert_eq!(err.path, "geometry.bevel");
    assert!(err.reason.contains("hole 0 corner"), "{}", err.reason);

    // Rounded corners tighter than the inset are fine: the cutter folds
    // there, but the mesher builds it from convex pieces.
    Geometry::extrude_profile(Profile2D::rounded_rect([1.0, 0.6], 0.01, 4), 0.2)
        .with_cap_bevel(CapBevel::chamfer(0.03))
        .check()
        .unwrap();
}
