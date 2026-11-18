//! Signed distance fields as recipe data: their values, their bounds, their
//! validation, their serde form and what the level-of-detail ladder does to them.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "test fixtures; exact comparisons are on values the code copies unchanged"
)]

use ashlar::glam::{DQuat, DVec3};
use ashlar::sdf::{MAX_SDF_NODES, mesh_bounds};
use ashlar::{Axis, Element, Geometry, LodPolicy, Part, Pose, Sdf, Shape};

/// A hashed point in `[0, 1)³`, the same on every run.
fn hashed(i: u64) -> DVec3 {
    let mut state = i
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(0x2545_F491_4F6C_DD1D);
    let mut next = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        #[expect(clippy::cast_precision_loss, reason = "53 bits of a hash")]
        let unit = (z >> 11) as f64 / (1u64 << 53) as f64;
        unit
    };
    DVec3::new(next(), next(), next())
}

/// A hashed point in the box `[lo, hi]`.
fn hashed_in([lo, hi]: [DVec3; 2], i: u64) -> DVec3 {
    lo + (hi - lo) * hashed(i)
}

/// The gargoyle the showcase carves, as its design table gives it.
fn gargoyle() -> Sdf {
    Sdf::smooth_union(
        [
            Sdf::round_cone([0.0, 0.0, -0.05], [0.0, 0.04, 0.42], 0.15, 0.10),
            Sdf::ellipsoid([0.0, 0.10, 0.12], [0.17, 0.12, 0.16]),
            Sdf::ellipsoid([0.0, 0.10, 0.55], [0.09, 0.10, 0.11]),
            Sdf::round_cone([0.0, 0.07, 0.60], [0.0, 0.04, 0.74], 0.065, 0.045),
            Sdf::capsule([-0.06, 0.17, 0.58], [0.06, 0.17, 0.58], 0.03),
            Sdf::round_cone([0.05, 0.17, 0.52], [0.10, 0.28, 0.46], 0.028, 0.02)
                .folded(Axis::X, 0.0),
            Sdf::round_cone([0.09, 0.02, 0.30], [0.11, -0.12, 0.40], 0.05, 0.035)
                .folded(Axis::X, 0.0),
            Sdf::ellipsoid([0.11, -0.14, 0.42], [0.05, 0.03, 0.06]).folded(Axis::X, 0.0),
            Sdf::ellipsoid([0.0, 0.0, 0.0], [0.04, 0.14, 0.20])
                .posed(Pose::at([0.15, 0.16, 0.10]).rotated(DQuat::from_rotation_z(0.35)))
                .folded(Axis::X, 0.0),
        ],
        0.04,
    )
    .displaced(0.006, 0.05, 3, 7)
}

#[test]
fn every_primitive_is_negative_inside_zero_on_its_surface_and_positive_outside() {
    // Each primitive, its centre, a point a metre past its largest extent,
    // and points on its surface with the tolerance they are held to.
    let sphere = Sdf::sphere([0.1, 0.2, 0.3], 0.25);
    let ellipsoid = Sdf::ellipsoid([0.1, -0.2, 0.3], [0.3, 0.12, 0.2]);
    let capsule = Sdf::capsule([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.1);
    let round_box = Sdf::round_box([0.5, 0.5, 0.5], [0.4, 0.3, 0.2], 0.05);

    // The round cone's side is the line tangent to both end balls: its unit
    // normal `n` makes `n · (b - a) = radius_a - radius_b`, and the side runs
    // from `a + radius_a n` to `b + radius_b n`.
    let (a, b, ra, rb) = (DVec3::ZERO, DVec3::new(0.3, 0.4, 0.0), 0.15, 0.05);
    let round_cone = Sdf::round_cone(a.to_array(), b.to_array(), ra, rb);
    let axis = (b - a).normalize();
    let sin = (ra - rb) / (b - a).length();
    let across = DVec3::new(-0.8, 0.6, 0.0);
    let n = across * (1.0 - sin * sin).sqrt() + axis * sin;
    let side_middle = ((a + n * ra) + (b + n * rb)) * 0.5;

    let cases: [(&str, &Sdf, DVec3, f64, Vec<DVec3>, f64); 5] = [
        (
            "sphere",
            &sphere,
            DVec3::new(0.1, 0.2, 0.3),
            0.25,
            vec![DVec3::new(0.35, 0.2, 0.3), DVec3::new(0.1, 0.2, 0.05)],
            1e-9,
        ),
        (
            "ellipsoid",
            &ellipsoid,
            DVec3::new(0.1, -0.2, 0.3),
            0.3,
            vec![
                DVec3::new(0.4, -0.2, 0.3),
                DVec3::new(0.1, -0.08, 0.3),
                DVec3::new(0.1, -0.2, 0.1),
            ],
            1e-6,
        ),
        (
            "capsule",
            &capsule,
            DVec3::new(0.0, 0.5, 0.0),
            0.6,
            vec![
                DVec3::new(0.1, 0.5, 0.0),
                DVec3::new(0.0, 1.1, 0.0),
                DVec3::new(0.0, 0.3, -0.1),
            ],
            1e-9,
        ),
        (
            "round cone",
            &round_cone,
            DVec3::new(0.15, 0.2, 0.0),
            0.6,
            vec![side_middle, DVec3::new(0.0, 0.0, 0.15)],
            1e-9,
        ),
        (
            "round box",
            &round_box,
            DVec3::new(0.5, 0.5, 0.5),
            0.4,
            vec![
                DVec3::new(0.9, 0.5, 0.5),
                DVec3::new(0.5, 0.2, 0.5),
                DVec3::new(0.5, 0.5, 0.7),
            ],
            1e-9,
        ),
    ];
    for (name, field, centre, extent, surface, tolerance) in cases {
        assert!(
            field.eval(centre) < 0.0,
            "{name}: centre is {}",
            field.eval(centre)
        );
        let out = centre + DVec3::new(1.0 + extent, 0.0, 0.0);
        assert!(
            field.eval(out) > 0.0,
            "{name}: a metre out is {}",
            field.eval(out)
        );
        let up = centre + DVec3::new(0.0, 1.0 + extent, 0.0);
        assert!(
            field.eval(up) > 0.5,
            "{name}: a metre up is {}",
            field.eval(up)
        );
        for point in surface {
            let d = field.eval(point);
            assert!(d.abs() <= tolerance, "{name}: surface point {point} is {d}");
        }
    }
    // The cone's side is not one of its balls: the ball at `a` alone would put
    // the side's middle well inside.
    assert!((side_middle - a).length() - ra > 0.05);
}

#[test]
fn a_smooth_union_is_never_above_the_hard_union_and_equals_it_away_from_the_crease() {
    let blend = 0.12;
    let ball = Sdf::sphere([0.0, 0.0, 0.0], 0.3);
    let block = Sdf::round_box([0.35, 0.1, 0.0], [0.2, 0.25, 0.2], 0.04);
    let union = Sdf::smooth_union([ball.clone(), block.clone()], blend);
    let region = [DVec3::splat(-0.8), DVec3::splat(0.8)];
    let (mut in_crease, mut away) = (0, 0);
    for i in 0..2000 {
        let p = hashed_in(region, i);
        let (a, b) = (ball.eval(p), block.eval(p));
        let hard = a.min(b);
        let smooth = union.eval(p);
        assert!(
            smooth <= hard,
            "at {p} smooth {smooth} is above hard {hard}"
        );
        if (a - b).abs() > blend {
            away += 1;
            assert!(
                (smooth - hard).abs() <= 1e-12,
                "at {p} away from the crease: {smooth} vs {hard}"
            );
        } else {
            in_crease += 1;
            if (a - b).abs() < 0.5 * blend {
                assert!(
                    smooth < hard,
                    "at {p} in the crease the blend sinks below the hard union"
                );
            }
        }
    }
    assert!(
        in_crease > 50 && away > 500,
        "both sides sampled: {in_crease} in, {away} away"
    );
}

#[test]
fn bounds_hold_every_point_inside_the_field() {
    let fields = [
        ("gargoyle", gargoyle()),
        (
            "posed",
            Sdf::capsule([0.0, 0.0, 0.0], [0.8, 0.0, 0.0], 0.1).posed(
                Pose::at([0.2, 0.3, -0.1])
                    .rotated(DQuat::from_rotation_y(0.7) * DQuat::from_rotation_z(0.4)),
            ),
        ),
        (
            "fold",
            Sdf::ellipsoid([0.4, 0.1, 0.0], [0.3, 0.1, 0.15]).folded(Axis::X, 0.2),
        ),
        (
            "subtract",
            Sdf::round_box([0.0, 0.0, 0.0], [0.4, 0.3, 0.3], 0.05)
                .minus([Sdf::sphere([0.4, 0.3, 0.0], 0.3)], 0.05),
        ),
        (
            "intersect",
            Sdf::smooth_intersect(
                [
                    Sdf::sphere([0.0, 0.0, 0.0], 0.5),
                    Sdf::round_box([0.4, 0.0, 0.0], [0.4, 0.2, 0.6], 0.02),
                ],
                0.1,
            ),
        ),
        (
            "displace",
            Sdf::sphere([0.0, 0.0, 0.0], 0.3).displaced(0.1, 0.4, 2, 3),
        ),
        // Eight balls in a tight row, blended wide: every member pulls a point
        // beside the row down at once, so the union reaches out past its
        // members' boxes by more than half the blend.
        (
            "row",
            Sdf::smooth_union(
                (0..8).map(|i| Sdf::sphere([0.02 * f64::from(i), 0.0, 0.0], 0.06)),
                0.2,
            ),
        ),
    ];
    for (name, field) in fields {
        let [lo, hi] = field.bounds().unwrap();
        let (centre, half) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        let twice = [centre - half * 2.0, centre + half * 2.0];
        let mut inside = 0;
        for i in 0..20_000 {
            let p = hashed_in(twice, i);
            if field.eval(p) < 0.0 {
                inside += 1;
                assert!(
                    p.cmpge(lo).all() && p.cmple(hi).all(),
                    "{name}: {p} is inside the field but outside its bounds {lo}..{hi}"
                );
            }
        }
        assert!(inside > 50, "{name}: only {inside} points inside");
    }
    // An intersection of disjoint members holds nothing.
    let apart = Sdf::smooth_intersect(
        [
            Sdf::sphere([0.0; 3], 0.1),
            Sdf::sphere([1.0, 0.0, 0.0], 0.1),
        ],
        0.0,
    );
    assert_eq!(apart.bounds(), None);
}

#[test]
fn bounds_hold_thin_ellipsoids_under_a_wide_blend_and_a_displacement_metres_out() {
    // Radius ratios of 50 and 200. Off a thin ellipsoid's plane the usual
    // ellipsoid bound collapses toward zero a metre out, so a blend or a
    // displacement could take it below zero far past the box.
    let sheet = |y: f64| Sdf::ellipsoid([0.0, y, 0.0], [0.5, 0.01, 0.5]);
    let fields = [
        (
            "blended sheets",
            Sdf::smooth_union([sheet(0.0), sheet(0.02)], 0.3),
        ),
        (
            "displaced sheet",
            Sdf::ellipsoid([0.0; 3], [1.0, 0.005, 1.0]).displaced(0.02, 0.08, 6, 3),
        ),
        (
            "turned sheets",
            Sdf::smooth_union(
                [
                    sheet(0.0),
                    sheet(0.0).posed(Pose::default().rotated(DQuat::from_rotation_x(0.9))),
                ],
                0.4,
            ),
        ),
    ];
    for (name, field) in fields {
        let [lo, hi] = field.bounds().unwrap();
        let wide = [lo - DVec3::splat(3.0), hi + DVec3::splat(3.0)];
        let mut outside = 0;
        for i in 0..200_000 {
            let p = hashed_in(wide, i);
            if p.cmpge(lo).all() && p.cmple(hi).all() {
                continue;
            }
            outside += 1;
            let d = field.eval(p);
            assert!(
                d >= 0.0,
                "{name}: {p} is {d}, inside the field but outside its bounds {lo}..{hi}"
            );
        }
        assert!(
            outside > 100_000,
            "{name}: {outside} points outside the bounds"
        );
        // The field is still there to bound: a centre point is inside.
        assert!(
            field.eval(DVec3::ZERO) < 0.0,
            "{name}: no inside at the centre"
        );
    }
    // The far value is a true lower bound: a point 1.1 m off a thin ellipsoid
    // answers at least the 0.80 m it is from the ellipsoid's bounding ball.
    let far = DVec3::new(-1.3, -0.05, -1.3);
    let d = sheet(0.0).eval(far);
    assert!(d >= far.length() - 0.5 - 1e-12, "{far} answers {d}");
}

#[test]
fn a_fold_mirrors_its_field() {
    let offset = 0.15;
    let source = Sdf::smooth_union(
        [
            Sdf::capsule([0.3, 0.0, 0.0], [0.6, 0.4, 0.1], 0.08),
            Sdf::sphere([0.5, -0.1, 0.2], 0.12),
        ],
        0.05,
    );
    let folded = source.clone().folded(Axis::X, offset);
    let region = [DVec3::new(-1.0, -0.6, -0.6), DVec3::new(1.3, 0.6, 0.6)];
    let mut asymmetric = 0;
    for i in 0..2000 {
        let p = hashed_in(region, i);
        let mirror = DVec3::new(2.0 * offset - p.x, p.y, p.z);
        assert!(
            (folded.eval(p) - folded.eval(mirror)).abs() <= 1e-12,
            "at {p}: {} vs {}",
            folded.eval(p),
            folded.eval(mirror)
        );
        if p.x >= offset {
            assert!(
                (folded.eval(p) - source.eval(p)).abs() <= 1e-12,
                "the positive side is the field itself"
            );
        }
        if (source.eval(p) - source.eval(mirror)).abs() > 0.1 {
            asymmetric += 1;
        }
    }
    assert!(asymmetric > 100, "the source must not be symmetric already");
}

#[test]
fn out_of_range_fields_are_refused_by_path() {
    let ball = || Sdf::sphere([0.0; 3], 0.2);
    let refused = |geometry: Geometry| geometry.check().unwrap_err();

    let error = refused(Geometry::sdf(
        Sdf::smooth_union([ball(), Sdf::sphere([0.1, 0.0, 0.0], -0.1)], 0.02),
        0.01,
    ));
    assert_eq!(error.path, "geometry.field.members[1].radius");

    for edge in [0.001, 0.6, f64::NAN] {
        let error = refused(Geometry::sdf(ball(), edge));
        assert_eq!(error.path, "geometry.edge", "edge {edge}");
    }

    // Ten metres at four millimetres is about 2 * 2500³ lattice points.
    let error = refused(Geometry::sdf(Sdf::sphere([0.0; 3], 5.0), 0.004));
    assert_eq!(error.path, "geometry.edge");
    assert!(error.reason.contains("8000000"), "{}", error.reason);
    // The same field at a coarse edge is fine.
    Geometry::sdf(Sdf::sphere([0.0; 3], 5.0), 0.1)
        .check()
        .unwrap();

    let error = refused(Geometry::sdf(ball().displaced(0.02, 0.05, 3, 1), 0.01));
    assert_eq!(error.path, "geometry.field.amplitude");
    Geometry::sdf(ball().displaced(0.0125, 0.05, 3, 1), 0.01)
        .check()
        .unwrap();
    let error = refused(Geometry::sdf(ball().displaced(0.01, 0.05, 7, 1), 0.01));
    assert_eq!(error.path, "geometry.field.octaves");

    let error = refused(Geometry::sdf(Sdf::smooth_union([ball()], 0.02), 0.01));
    assert_eq!(error.path, "geometry.field.members");

    let error = refused(Geometry::sdf(ball().minus([], 0.0), 0.01));
    assert_eq!(error.path, "geometry.field.cutters");

    let error = refused(Geometry::sdf(
        Sdf::smooth_union([ball(), ball()], 2.5),
        0.01,
    ));
    assert_eq!(error.path, "geometry.field.blend");

    // A union of 256 balls is 257 nodes; 255 balls is the limit exactly.
    let many = |count: u32| {
        Sdf::smooth_union(
            (0..count).map(|i| Sdf::sphere([0.01 * f64::from(i), 0.0, 0.0], 0.1)),
            0.0,
        )
    };
    let error = refused(Geometry::sdf(many(256), 0.05));
    assert_eq!(error.path, "geometry.field");
    assert!(error.reason.contains("257"), "{}", error.reason);
    let limit = u32::try_from(MAX_SDF_NODES - 1).unwrap();
    assert_eq!(many(limit).node_count(), MAX_SDF_NODES);
    Geometry::sdf(many(limit), 0.05).check().unwrap();

    // Thirty-three levels of nesting is one too many.
    let deep = (0..32).fold(ball(), |field, _| field.posed(Pose::default()));
    let error = refused(Geometry::sdf(deep, 0.01));
    assert_eq!(error.path, "geometry.field");

    // An end ball of 0.3 m holds the other end 0.1 m away.
    let error = refused(Geometry::sdf(
        Sdf::round_cone([0.0; 3], [0.1, 0.0, 0.0], 0.3, 0.1),
        0.01,
    ));
    assert_eq!(error.path, "geometry.field");

    let error = refused(Geometry::sdf(
        Sdf::round_box([0.0; 3], [0.2, 0.05, 0.2], 0.06),
        0.01,
    ));
    assert_eq!(error.path, "geometry.field.rounding");

    let error = refused(Geometry::sdf(
        ball().posed(Pose::default().rotated(DQuat::from_xyzw(0.0, 0.0, 0.0, 2.0))),
        0.01,
    ));
    assert_eq!(error.path, "geometry.field.pose");

    // A fold of a field wholly on the plane's negative side has no inside.
    let error = refused(Geometry::sdf(
        Sdf::sphere([-1.0, 0.0, 0.0], 0.2).folded(Axis::X, 0.0),
        0.01,
    ));
    assert_eq!(error.path, "geometry.field");

    // Paths reach through every kind of node.
    let error = refused(Geometry::sdf(
        Sdf::smooth_union(
            [
                ball(),
                ball()
                    .minus(
                        [Sdf::capsule([0.0; 3], [f64::INFINITY, 0.0, 0.0], 0.05)],
                        0.0,
                    )
                    .folded(Axis::Z, 0.0),
            ],
            0.0,
        ),
        0.01,
    ));
    assert_eq!(error.path, "geometry.field.members[1].field.cutters[0].b");

    // And a sculpt nested in a boolean reports under its own node.
    let error = refused(Geometry::cuboid([1.0; 3]).subtract(Geometry::sdf(ball(), 0.7)));
    assert_eq!(error.path, "geometry.cutters[0].edge");
}

#[test]
fn a_field_round_trips_through_ron() {
    let field = Sdf::smooth_union(
        [
            Sdf::sphere([0.0, 0.1, 0.0], 0.2),
            Sdf::ellipsoid([0.1, 0.0, 0.0], [0.2, 0.1, 0.15])
                .posed(Pose::at([0.0, 0.2, 0.0]).rotated(DQuat::from_rotation_y(0.3))),
            Sdf::capsule([0.0; 3], [0.0, 0.3, 0.0], 0.05).folded(Axis::Z, 0.05),
            Sdf::smooth_intersect(
                [
                    Sdf::round_box([0.0; 3], [0.2, 0.2, 0.2], 0.03),
                    Sdf::round_cone([0.0, -0.2, 0.0], [0.0, 0.2, 0.0], 0.2, 0.1),
                ],
                0.02,
            )
            .minus([Sdf::sphere([0.2, 0.0, 0.0], 0.08)], 0.01),
        ],
        0.04,
    )
    .displaced(0.006, 0.05, 3, 7);
    let geometry = Geometry::sdf(field, 0.018).placed(Pose::at([1.0, 2.0, 3.0]));
    geometry.check().unwrap();
    let text = ron::to_string(&geometry).unwrap();
    let back: Geometry = ron::from_str(&text).unwrap();
    assert_eq!(back, geometry);
    let pretty = ron::ser::to_string_pretty(&geometry, ron::ser::PrettyConfig::default()).unwrap();
    assert_eq!(ron::from_str::<Geometry>(&pretty).unwrap(), geometry);

    // The form a recipe carries, as the documentation writes it.
    let shape: Shape = ron::from_str(
        "Sdf(
            field: Displace(
                field: Union(members: [
                    RoundCone(a: (0.0, 0.0, -0.05), b: (0.0, 0.04, 0.42), radius_a: 0.15, radius_b: 0.10),
                    Fold(axis: X, offset: 0.0, field: RoundCone(a: (0.05, 0.17, 0.52), b: (0.10, 0.28, 0.46), radius_a: 0.028, radius_b: 0.02)),
                ], blend: 0.04),
                amplitude: 0.006, wavelength: 0.05, octaves: 3, seed: 7,
            ),
            edge: 0.018,
        )",
    )
    .unwrap();
    let Shape::Sdf { edge, .. } = shape else {
        panic!("an Sdf shape");
    };
    assert_eq!(edge, 0.018);
    // An unknown field is refused, as everywhere in a recipe.
    assert!(
        ron::from_str::<Sdf>("Sphere(centre: (0.0, 0.0, 0.0), radius: 0.1, colour: 3)").is_err()
    );
}

/// Whether `field` holds a `Displace` node anywhere.
fn has_displace(field: &Sdf) -> bool {
    match field {
        Sdf::Displace { .. } => true,
        Sdf::Union { members, .. } | Sdf::Intersect { members, .. } => {
            members.iter().any(has_displace)
        }
        Sdf::Subtract { solid, cutters, .. } => {
            has_displace(solid) || cutters.iter().any(has_displace)
        }
        Sdf::Posed { field, .. } | Sdf::Fold { field, .. } => has_displace(field),
        _ => false,
    }
}

fn sculpt(geometry: &Geometry) -> (&Sdf, f64) {
    let Shape::Sdf { field, edge } = &geometry.shape else {
        panic!("a sculpt stays a sculpt: {:?}", geometry.shape);
    };
    (field, *edge)
}

#[test]
fn the_ladder_coarsens_an_sdf_and_drops_its_fine_tooling() {
    let ladder = LodPolicy::ladder();
    let carved = Geometry::sdf(gargoyle(), 0.018);
    carved.check().unwrap();
    let (field, edge) = sculpt(&carved);
    assert!(has_displace(field));
    assert_eq!(edge, 0.018);

    let near = carved.simplified(&ladder[1]).unwrap();
    let (field, edge) = sculpt(&near);
    assert!((edge - 0.036).abs() < 1e-12, "edge {edge}");
    assert!(
        !has_displace(field),
        "a 6 mm tooling is gone at a 35 cm feature size"
    );
    near.check().unwrap();

    // The coarse edge stops at the limit.
    let boulder = Geometry::sdf(Sdf::sphere([0.0; 3], 2.0), 0.3);
    let (_, edge) = sculpt(&boulder.simplified(&ladder[2]).unwrap());
    assert_eq!(edge, ashlar::sdf::MAX_SDF_EDGE);

    // A 0.6 m sculpt beside a 3 m wall: gone at a 1.5 m feature size...
    let beast = Sdf::smooth_union(
        [
            Sdf::ellipsoid([0.0, 0.0, 0.3], [0.15, 0.2, 0.3]),
            Sdf::sphere([0.0, 0.1, 0.5], 0.1),
        ],
        0.04,
    )
    .displaced(0.006, 0.05, 3, 7);
    let [lo, hi] = beast.bounds().unwrap();
    let across = (hi - lo).max_element();
    assert!(
        (0.6..0.7).contains(&across),
        "the sculpt is 0.6 m across: {across}"
    );
    let wall = Element::new("wall", Geometry::cuboid([3.0, 3.0, 0.4]), "stone");
    let part = |element: Element| {
        Part::builder("test:carved")
            .element(wall.clone())
            .element(element)
            .build()
            .unwrap()
    };
    let plain = part(Element::new(
        "beast",
        Geometry::sdf(beast.clone(), 0.018),
        "stone",
    ));
    let far = plain.simplified(&ladder[2]).unwrap();
    assert_eq!(far.elements.len(), 1);
    assert_eq!(far.elements[0].id, "wall");
    let middle = plain.simplified(&ladder[1]).unwrap();
    assert_eq!(
        middle.elements.len(),
        2,
        "a 0.6 m sculpt survives a 35 cm feature size"
    );

    // ...and kept whole, at a quarter of the segments, when it is sized.
    let sized =
        part(Element::new("beast", Geometry::sdf(beast.clone(), 0.018), "stone").lod_size(2.0));
    let far = sized.simplified(&ladder[2]).unwrap();
    assert_eq!(far.elements.len(), 2);
    let (field, edge) = sculpt(&far.elements[1].geometry);
    assert!((edge - 0.072).abs() < 1e-12, "edge {edge}");
    assert_eq!(
        field, &beast,
        "a sized element keeps every member and its tooling"
    );

    // A union member under the feature size goes, and a lone survivor is the field.
    let horned = Sdf::smooth_union(
        [
            Sdf::sphere([0.0; 3], 0.5),
            Sdf::capsule([0.0, 0.5, 0.0], [0.0, 0.8, 0.0], 0.03),
        ],
        0.02,
    );
    assert_eq!(horned.simplified(0.35), Some(Sdf::sphere([0.0; 3], 0.5)));
    assert_eq!(horned.simplified(0.0), Some(horned.clone()));
    assert_eq!(horned.simplified(2.0), None);
    let bored = Sdf::sphere([0.0; 3], 0.5).minus([Sdf::sphere([0.5, 0.0, 0.0], 0.05)], 0.0);
    assert_eq!(bored.simplified(0.35), Some(Sdf::sphere([0.0; 3], 0.5)));
}

#[test]
fn an_sdf_is_a_leaf_of_the_cutter_walk() {
    let ball = Sdf::sphere([0.0; 3], 0.3).minus([Sdf::sphere([0.3, 0.0, 0.0], 0.1)], 0.0);
    let block = Geometry::cuboid([0.2, 0.2, 0.2]);
    let cut = Geometry::sdf(ball.clone(), 0.02).subtract(block.clone());
    cut.check().unwrap();
    let roots = cut.cutters();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0], &block);

    let cutter = Geometry::sdf(ball.clone(), 0.02).placed(Pose::at([0.5, 0.5, 0.5]));
    let bored = Geometry::cuboid([1.0; 3]).subtract(cutter.clone());
    bored.check().unwrap();
    let roots = bored.cutters();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0], &cutter);

    // The field's own subtraction is inside the field, not a cutter.
    assert_eq!(Geometry::sdf(ball.clone(), 0.02).cutters().len(), 0);

    // Its bounds are the box the kernel meshes, under the geometry's pose.
    let [lo, hi] = mesh_bounds(&ball, 0.02).unwrap();
    let offset = DVec3::new(0.5, 0.5, 0.5);
    assert_eq!(cutter.bounds(), Some([lo + offset, hi + offset]));
}
