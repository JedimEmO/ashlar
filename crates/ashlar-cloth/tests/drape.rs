//! The drape is held to what a bed or a table needs of it: it settles on what
//! it falls on without going in, does not stretch, keeps its pins, keeps a
//! fold's two layers apart, thickens into a solid that does not cross itself,
//! gives the same bytes twice, and refuses a bad spec by path.

#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::cast_precision_loss)]

use std::time::Instant;

use ashlar::Pose;
use ashlar::glam::{DQuat, DVec3};
use ashlar::grid::{crossing_triangles, tessellate};
use ashlar_cloth::{ClothSpec, Collider, Draped, Edge, Fold, Pin, drape};

const THICKNESS: f64 = 0.004;

/// A 0.6 m sheet at 5 cm dropped from 5 cm over a 40 cm box with rounded
/// edges, 60 steps.
fn over_a_box() -> ClothSpec {
    ClothSpec {
        size: [0.6, 0.6],
        spacing: 0.05,
        start: Pose::at([-0.3, 0.45, -0.3]),
        colliders: vec![Collider::RoundBox {
            pose: Pose::at([0.0, 0.2, 0.0]),
            half: [0.2, 0.2, 0.2],
            rounding: 0.03,
        }],
        thickness: THICKNESS,
        steps: 60,
        ..ClothSpec::default()
    }
}

fn bits(draped: &Draped) -> Vec<u64> {
    draped
        .points
        .iter()
        .flatten()
        .map(|v| v.to_bits())
        .collect()
}

fn at(draped: &Draped, r: usize, c: usize) -> DVec3 {
    DVec3::from_array(draped.points[r * draped.columns + c])
}

/// The area of the sheet's front, triangle by triangle, leaving out the cells
/// that touch row `skip_row` when one is given.
fn area(draped: &Draped, skip_row: Option<usize>) -> f64 {
    let mut total = 0.0;
    for r in 0..draped.rows - 1 {
        if skip_row.is_some_and(|s| s == r || s == r + 1) {
            continue;
        }
        for c in 0..draped.columns - 1 {
            let (a, b) = (at(draped, r, c), at(draped, r, c + 1));
            let (d, e) = (at(draped, r + 1, c), at(draped, r + 1, c + 1));
            total += 0.5 * (d - a).cross(e - a).length() + 0.5 * (e - a).cross(b - a).length();
        }
    }
    total
}

#[test]
fn two_drapes_of_one_spec_are_the_same_bytes() {
    let spec = ClothSpec {
        rumple: Some(ashlar_cloth::Rumple {
            amplitude: 0.02,
            wavelength: 0.15,
        }),
        seed: 7,
        ..over_a_box()
    };
    let first = drape(&spec).unwrap();
    let second = drape(&spec).unwrap();
    assert_eq!(bits(&first), bits(&second));
    assert_eq!(first.uvs, second.uvs);
    // The seed reaches the rumple, so another seed is another drape.
    let other = drape(&ClothSpec { seed: 8, ..spec }).unwrap();
    assert_ne!(bits(&first), bits(&other));
}

#[test]
fn a_sheet_settles_on_a_box_without_going_in_or_stretching() {
    let draped = drape(&over_a_box()).unwrap();
    let report = draped.report;
    assert!(
        report.penetration <= THICKNESS / 4.0,
        "went {} m into the box",
        report.penetration
    );
    assert!(report.stretch <= 1.15, "stretched to {}", report.stretch);
    // It lies on the box: the middle of the sheet rests on the top face, a
    // thickness above it, and the corners hang down past the top.
    let middle = at(&draped, draped.rows / 2, draped.columns / 2);
    assert!(
        (middle.y - (0.4 + THICKNESS)).abs() < 2e-3,
        "middle of the sheet at {}",
        middle.y
    );
    let corner = at(&draped, 0, 0);
    assert!(corner.y < 0.35, "the corner did not fall: {}", corner.y);
}

#[test]
fn a_sheet_settles_on_a_field_and_on_a_capsule() {
    // A ball as a field, and a bolster as a capsule: the sheet rests on top
    // of each without going in.
    for collider in [
        Collider::Field(ashlar::Sdf::sphere([0.0, 0.2, 0.0], 0.2)),
        Collider::Capsule {
            a: [-0.4, 0.2, 0.0],
            b: [0.4, 0.2, 0.0],
            radius: 0.15,
        },
    ] {
        let top = match &collider {
            Collider::Field(_) => 0.4,
            _ => 0.35,
        };
        let draped = drape(&ClothSpec {
            colliders: vec![collider],
            ..over_a_box()
        })
        .unwrap();
        assert!(draped.report.penetration <= THICKNESS / 4.0);
        let middle = at(&draped, draped.rows / 2, draped.columns / 2);
        assert!(
            (middle.y - (top + THICKNESS)).abs() < 3e-3,
            "middle of the sheet at {} over a top at {top}",
            middle.y
        );
    }
}

#[test]
fn a_pinned_edge_ends_where_it_was_pinned() {
    // Hang a sheet from its far edge, held along a rail, and let it fall.
    let rail = [[-0.3, 1.0, 0.0], [0.3, 1.0, 0.0]];
    let spec = ClothSpec {
        size: [0.6, 0.6],
        start: Pose::at([-0.3, 0.4, 0.0])
            .rotated(DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2)),
        pins: vec![Pin::Edge {
            edge: Edge::Far,
            along: [0.0, 1.0],
            to: rail,
        }],
        thickness: THICKNESS,
        steps: 60,
        ..ClothSpec::default()
    };
    let draped = drape(&spec).unwrap();
    let last = draped.rows - 1;
    for c in 0..draped.columns {
        let t = c as f64 / (draped.columns - 1) as f64;
        let target = DVec3::new(-0.3 + 0.6 * t, 1.0, 0.0);
        // The front stands half the thickness out from the held particle.
        let off = at(&draped, last, c).distance(target);
        assert!(
            (off - THICKNESS / 2.0).abs() <= 1e-9,
            "column {c} ended {off} m from its pin"
        );
    }
    // The rest hangs below the rail.
    assert!(at(&draped, 0, draped.columns / 2).y < 0.5);
}

#[test]
fn a_gathered_edge_hangs_in_pleats_and_keeps_the_sheets_area() {
    // A curtain 0.6 m wide gathered onto a 0.42 m rail.
    let spec = ClothSpec {
        size: [0.6, 1.0],
        start: Pose::at([-0.3, 0.0, 0.0])
            .rotated(DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2)),
        pins: vec![Pin::Edge {
            edge: Edge::Far,
            along: [0.0, 1.0],
            to: [[-0.21, 1.0, 0.0], [0.21, 1.0, 0.0]],
        }],
        thickness: 0.002,
        bend: 4e-3,
        steps: 120,
        ..ClothSpec::default()
    };
    let draped = drape(&spec).unwrap();
    let last = draped.rows - 1;
    let gathered: f64 = (0..draped.columns - 1)
        .map(|c| at(&draped, last, c).distance(at(&draped, last, c + 1)))
        .sum();
    assert!(gathered < 0.6 * 0.75, "the held edge is {gathered} m");
    // The pleats stand out of the rail's plane.
    let depth = (0..draped.columns)
        .map(|c| at(&draped, last - 2, c).z.abs())
        .fold(0.0, f64::max);
    assert!(
        depth > 0.01,
        "no pleats: the sheet stays within {depth} m of the rail"
    );
    // The cells that touch the held edge are squeezed by the pins; the rest
    // of the sheet keeps its area.
    let kept = area(&draped, Some(last));
    let rest_without_strip = 0.6 * 1.0 * (draped.rows - 2) as f64 / (draped.rows - 1) as f64;
    assert!(
        (kept - rest_without_strip).abs() <= 0.02 * rest_without_strip,
        "area {kept} against {rest_without_strip}"
    );
    assert!(draped.report.stretch <= 1.15);
}

/// A sheet over a box with its far 0.25 m turned back over the rest.
fn folded() -> ClothSpec {
    ClothSpec {
        folds: vec![Fold {
            through: [0.0, 0.45],
            direction: [-1.0, 0.0],
            gap: 0.02,
        }],
        size: [0.6, 0.7],
        start: Pose::at([-0.3, 0.42, -0.35]),
        colliders: vec![Collider::RoundBox {
            pose: Pose::at([0.0, 0.2, 0.0]),
            half: [0.25, 0.2, 0.3],
            rounding: 0.03,
        }],
        thickness: THICKNESS,
        bend: 4e-3,
        steps: 60,
        ..ClothSpec::default()
    }
}

#[test]
fn a_folds_two_layers_keep_a_thickness_and_a_bit_apart() {
    let draped = drape(&folded()).unwrap();
    assert!(
        draped.report.closest >= 1.2 * THICKNESS - 1e-9,
        "two layers came {} m apart",
        draped.report.closest
    );
    // The turned part went over: the last row lies back past the fold line
    // (world z 0.10), on the sheet and not on the box.
    let top = at(&draped, draped.rows - 1, draped.columns / 2);
    assert!(top.z < 0.0, "the turned edge stayed at z {}", top.z);
    assert!(top.y > 0.4 + THICKNESS, "the turned edge is at y {}", top.y);
    assert!(draped.report.penetration <= THICKNESS / 4.0);
}

#[test]
fn the_thickened_sheet_does_not_cross_itself() {
    for spec in [over_a_box(), folded()] {
        let draped = drape(&spec).unwrap();
        let mesh = tessellate(
            &draped.points,
            draped.columns,
            &draped.uvs,
            &ashlar::GridBack::Thickness(draped.thickness),
            45.0,
        )
        .unwrap();
        assert_eq!(crossing_triangles(&mesh.positions, &mesh.indices), None);
        draped.geometry().check().unwrap();
    }
}

#[test]
fn a_fold_crossed_into_the_sheet_is_found_by_the_crossing_test() {
    // The test above must be able to fail: a sheet with a row pushed through
    // the layer below it crosses itself.
    let mut draped = drape(&folded()).unwrap();
    let r = draped.rows - 2;
    for c in 0..draped.columns {
        draped.points[r * draped.columns + c][1] -= 0.05;
    }
    let mesh = tessellate(
        &draped.points,
        draped.columns,
        &draped.uvs,
        &ashlar::GridBack::Thickness(draped.thickness),
        45.0,
    )
    .unwrap();
    assert!(crossing_triangles(&mesh.positions, &mesh.indices).is_some());
}

#[test]
#[expect(clippy::too_many_lines, reason = "one case a field, read as a table")]
fn every_refusal_names_its_field() {
    let base = over_a_box();
    let cases: Vec<(ClothSpec, &str)> = vec![
        (
            ClothSpec {
                size: [0.0, 1.0],
                ..base.clone()
            },
            "cloth.size",
        ),
        (
            ClothSpec {
                spacing: 0.5,
                ..base.clone()
            },
            "cloth.spacing",
        ),
        (
            ClothSpec {
                size: [3.0, 3.0],
                spacing: 0.01,
                ..base.clone()
            },
            "cloth.spacing",
        ),
        (
            ClothSpec {
                thickness: 0.2,
                ..base.clone()
            },
            "cloth.thickness",
        ),
        (
            ClothSpec {
                steps: 0,
                ..base.clone()
            },
            "cloth.steps",
        ),
        (
            ClothSpec {
                iterations: 65,
                ..base.clone()
            },
            "cloth.iterations",
        ),
        (
            ClothSpec {
                folds: vec![
                    Fold {
                        through: [0.0, 0.3],
                        direction: [1.0, 0.0],
                        gap: 0.01,
                    },
                    Fold {
                        through: [0.0, 5.0],
                        direction: [1.0, 0.0],
                        gap: 0.01,
                    },
                ],
                ..base.clone()
            },
            "cloth.folds[1]",
        ),
        (
            ClothSpec {
                pins: vec![Pin::Point {
                    at: [0.7, 0.1],
                    to: [0.0; 3],
                }],
                ..base.clone()
            },
            "cloth.pins[0]",
        ),
        (
            ClothSpec {
                pins: vec![
                    Pin::Edge {
                        edge: Edge::Near,
                        along: [0.0, 1.0],
                        to: [[0.0; 3], [0.6, 0.0, 0.0]],
                    },
                    Pin::Point {
                        at: [0.0, 0.0],
                        to: [0.0; 3],
                    },
                ],
                ..base.clone()
            },
            "cloth.pins[1]",
        ),
        (
            ClothSpec {
                colliders: vec![
                    base.colliders[0].clone(),
                    Collider::Capsule {
                        a: [0.0; 3],
                        b: [1.0, 0.0, 0.0],
                        radius: -1.0,
                    },
                ],
                ..base.clone()
            },
            "cloth.colliders[1]",
        ),
        // Pinned 2.4 m apart, a 0.6 m sheet cannot help stretching.
        (
            ClothSpec {
                pins: vec![
                    Pin::Edge {
                        edge: Edge::Near,
                        along: [0.0, 1.0],
                        to: [[0.0; 3], [0.6, 0.0, 0.0]],
                    },
                    Pin::Edge {
                        edge: Edge::Far,
                        along: [0.0, 1.0],
                        to: [[0.0, 0.0, 2.4], [0.6, 0.0, 2.4]],
                    },
                ],
                colliders: Vec::new(),
                ..base.clone()
            },
            "cloth",
        ),
        // A floor and a ceiling through one plane: the sheet cannot stand clear
        // of both.
        (
            ClothSpec {
                start: Pose::at([0.0, 0.0, 0.0]),
                colliders: vec![
                    Collider::Plane {
                        point: [0.0; 3],
                        normal: [0.0, 1.0, 0.0],
                    },
                    Collider::Plane {
                        point: [0.0; 3],
                        normal: [0.0, -1.0, 0.0],
                    },
                ],
                ..base.clone()
            },
            "cloth",
        ),
    ];
    for (spec, path) in cases {
        let err = drape(&spec).unwrap_err();
        assert_eq!(err.path, path, "{}", err.reason);
    }
}

#[test]
fn the_solver_loop_calls_nothing_that_rounds_differently_elsewhere() {
    let source = include_str!("../src/drape.rs");
    // Leave out the set-up, which lays a fold's crease out with a sine once.
    let (before, rest) = source.split_once("// set-up begins").unwrap();
    let (_, after) = rest.split_once("// set-up ends").unwrap();
    let checked = format!("{before}{after}");
    for word in [
        ".mul_add(",
        ".sin(",
        ".cos(",
        ".sin_cos(",
        ".tan(",
        ".powf(",
        ".powi(",
        ".exp(",
        ".ln(",
        ".atan2(",
        "HashMap",
        "HashSet",
        "rayon",
        "std::thread",
    ] {
        assert!(
            !checked.contains(word),
            "drape.rs uses `{word}` outside the set-up"
        );
    }
    assert!(checked.contains("// solver loop begins"));
}

/// The reference blanket of the design's first experiment: 1.6 x 2.2 m at
/// 5 cm, 240 steps of 12 passes, turned down 0.3 m at the head, over a
/// mattress-sized round box on a floor.
fn reference_blanket(fold: bool) -> ClothSpec {
    ClothSpec {
        size: [1.6, 2.2],
        spacing: 0.05,
        start: Pose::at([-0.8, 0.62, -1.1]),
        folds: if fold {
            vec![Fold {
                through: [0.0, 1.9],
                direction: [-1.0, 0.0],
                gap: 0.02,
            }]
        } else {
            Vec::new()
        },
        colliders: vec![
            Collider::RoundBox {
                pose: Pose::at([0.0, 0.5, 0.0]),
                half: [0.7, 0.1, 0.975],
                rounding: 0.04,
            },
            Collider::Plane {
                point: [0.0; 3],
                normal: [0.0, 1.0, 0.0],
            },
        ],
        thickness: 0.008,
        bend: 4e-3,
        steps: 240,
        iterations: 12,
        ..ClothSpec::default()
    }
}

#[test]
#[ignore = "times the reference blanket; run in release"]
fn the_reference_blanket_drapes_in_under_0_8_s() {
    for fold in [false, true] {
        let spec = reference_blanket(fold);
        let start = Instant::now();
        let first = drape(&spec).unwrap();
        let took = start.elapsed().as_secs_f64();
        let second = drape(&spec).unwrap();
        println!(
            "blanket fold={fold}: {} x {} particles, {took:.3} s, same bytes twice: {}, report {:?}",
            first.columns,
            first.rows,
            bits(&first) == bits(&second),
            first.report
        );
        assert_eq!(bits(&first), bits(&second));
        assert!(took < 0.8, "the blanket took {took:.3} s");
    }
}
