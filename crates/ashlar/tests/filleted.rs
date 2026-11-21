//! A polyline with its corners rounded: every arc meets both legs tangent to them, a fillet
//! that would eat more than half a leg is refused by path, and a tube swept along one
//! closes.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::assert_is_empty,
    clippy::unnecessary_literal_bound,
    reason = "test counts and micrometre keys far inside every type's range, plan points named as \
              drawn, and a test style's literal names"
)]

use std::collections::BTreeMap;

use ashlar::glam::DVec3;
use ashlar::sweep::tessellate_sweep;
use ashlar::{Geometry, Profile2D, Spine3D};

/// A bail, a bracket and a conduit with a corner that runs on in one line.
fn spines() -> Vec<(Vec<[f64; 3]>, f64)> {
    vec![
        (
            vec![[0.0, 0.0, 0.0], [0.0, 0.2, 0.0], [0.0, 0.2, 0.15]],
            0.02,
        ),
        (
            vec![
                [-0.15, 0.0, 0.0],
                [-0.15, 0.18, 0.02],
                [0.15, 0.18, -0.02],
                [0.15, 0.0, 0.0],
            ],
            0.03,
        ),
        (
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 0.0, 1.0],
                [2.5, 0.7, 1.0],
            ],
            0.1,
        ),
    ]
}

fn points(spine: &Spine3D) -> Vec<DVec3> {
    spine
        .evaluate("spine")
        .expect("a filleted spine evaluates")
        .into_iter()
        .map(DVec3::from_array)
        .collect()
}

#[test]
fn a_filleted_spine_is_tangent_at_both_ends_of_every_arc() {
    let segments = 8;
    for (corners, radius) in spines() {
        let spine = Spine3D::filleted(corners.clone(), radius, segments).expect("fillets");
        let path = points(&spine);
        assert_eq!(path.first().copied(), Some(DVec3::from_array(corners[0])));
        assert_eq!(
            path.last().copied(),
            Some(DVec3::from_array(corners[corners.len() - 1]))
        );
        let mut arcs = 0;
        for k in 1..corners.len() - 1 {
            let at = DVec3::from_array(corners[k]);
            let (u, v) = (
                (DVec3::from_array(corners[k - 1]) - at).normalize(),
                (DVec3::from_array(corners[k + 1]) - at).normalize(),
            );
            if u.dot(v) < -1.0 + 1e-9 {
                // Runs on in one line: the corner itself is kept.
                assert!(path.iter().any(|p| p.distance(at) < 1e-12), "corner {k}");
                continue;
            }
            arcs += 1;
            let turn = std::f64::consts::PI - u.dot(v).acos();
            let tangent = radius * (turn * 0.5).tan();
            let (start, end) = (at + u * tangent, at + v * tangent);
            let s = path
                .iter()
                .position(|p| p.distance(start) < 1e-9)
                .unwrap_or_else(|| panic!("corner {k}: no arc starts on the incoming leg"));
            let e = s + segments as usize;
            assert!(
                path[e].distance(end) < 1e-9,
                "corner {k}: the arc ends off its leg"
            );
            // Each end's chord leans off the leg by half a segment's angle and no more: the
            // arc leaves the leg along it.
            let step = turn / f64::from(segments);
            let first = (path[s + 1] - path[s]).normalize();
            let last = (path[e] - path[e - 1]).normalize();
            assert!(
                (first.dot(-u).acos() - step * 0.5).abs() < 1e-9,
                "corner {k}: the arc leaves its incoming leg at an angle"
            );
            assert!(
                (last.dot(v).acos() - step * 0.5).abs() < 1e-9,
                "corner {k}: the arc meets its outgoing leg at an angle"
            );
            // And every point between is on the circle.
            let centre = at + (u + v).normalize() * (radius / (turn * 0.5).cos());
            for p in &path[s..=e] {
                assert!((p.distance(centre) - radius).abs() < 1e-9, "corner {k}");
            }
        }
        assert!(arcs > 0);
    }
}

#[test]
fn a_fillet_longer_than_half_a_leg_is_refused_by_path() {
    // The second corner's legs are 0.2 and 0.05 long; a 4 cm fillet needs 4 cm of each.
    let corners = [
        [0.0, 0.0, 0.0],
        [0.4, 0.0, 0.0],
        [0.4, 0.2, 0.0],
        [0.45, 0.2, 0.0],
    ];
    let error = Spine3D::filleted(corners, 0.04, 6).expect_err("too round for the short leg");
    assert_eq!(error.path, "spine.filleted[2]");
    // A fillet that takes exactly half of a shared leg is one point where the two arcs meet.
    let spine = Spine3D::filleted(corners, 0.025, 6).expect("half the short leg is allowed");
    let path = points(&spine);
    assert!(path.windows(2).all(|pair| pair[0].distance(pair[1]) > 1e-9));

    for (corners, radius, segments) in [
        (vec![[0.0; 3]], 0.1, 4),
        (vec![[0.0; 3], [1.0, 0.0, 0.0]], 0.0, 4),
        (vec![[0.0; 3], [1.0, 0.0, 0.0]], 0.1, 0),
        (vec![[0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]], 0.1, 4),
        (vec![[0.0; 3], [f64::NAN, 0.0, 0.0]], 0.1, 4),
    ] {
        let error = Spine3D::filleted(corners.clone(), radius, segments)
            .expect_err("a spine with nothing to fillet is refused");
        assert_eq!(
            error.path, "spine.filleted",
            "{corners:?} {radius} {segments}"
        );
    }
}

#[test]
fn a_filleted_spine_sweeps_closed() {
    let profile = Profile2D::circle(0.007, 12);
    let outline = profile.evaluate("profile").expect("a circle").outer;
    for (corners, radius) in spines() {
        let spine = Spine3D::filleted(corners, radius, 8).expect("fillets");
        Geometry::sweep_curve(profile.clone(), spine.clone())
            .check()
            .expect("the sweep validates");
        let path = spine.evaluate("spine").expect("evaluates");
        let mesh = tessellate_sweep(&outline, &path, false, 1.0, 0.0, 45.0)
            .expect("a tube along a filleted spine tessellates");
        // Every edge between two positions has exactly one twin running the other way.
        let key = |p: DVec3| p.to_array().map(|v| (v * 1e9).round() as i64);
        let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
        for corners in mesh.corners() {
            let at = corners.map(|index| key(mesh.positions[index]));
            for k in 0..3 {
                let (a, b) = (at[k], at[(k + 1) % 3]);
                if a != b {
                    *edges.entry((a, b)).or_default() += 1;
                }
            }
        }
        let open = edges
            .iter()
            .filter(|((a, b), count)| edges.get(&(*b, *a)).copied().unwrap_or(0) != **count)
            .count();
        assert_eq!(open, 0, "{open} edges of the tube have no twin");
        assert!(mesh.triangle_count() > 0);
    }
}
