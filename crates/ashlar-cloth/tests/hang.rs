//! Hanging cloth: each hold the same twice, a banner in front of its wall, a cloak below its
//! shoulders, washing between its pegs, an awning across its frame, the ladder stepping
//! down past a first try that crosses itself, and a hold with no points refused by path.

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

use ashlar::Pose;
use ashlar::glam::DVec3;
use ashlar_cloth::{Collider, HangSpec, Hold, Rumple, Weight, drape, hang, hang_ladder};

fn spec(size: [f64; 2], weight: Weight, hold: Hold) -> HangSpec {
    HangSpec {
        size,
        spacing: 0.04,
        thickness: 0.003,
        weight,
        hold,
        behind: None,
        colliders: Vec::new(),
        rumple: None,
        seed: 3,
    }
}

fn banner() -> HangSpec {
    HangSpec {
        behind: Some([[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]]),
        rumple: Some(Rumple {
            amplitude: 0.01,
            wavelength: 0.2,
        }),
        ..spec(
            [0.4, 0.6],
            Weight::Heavy,
            Hold::Rod {
                from: [-0.22, 1.8, 0.03],
                to: [0.22, 1.8, 0.03],
                gather: 0.9,
            },
        )
    }
}

fn cloak() -> HangSpec {
    HangSpec {
        behind: Some([[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]]),
        ..spec(
            [0.5, 0.8],
            Weight::Wool,
            Hold::Hook {
                at: [0.0, 1.6, 0.06],
                from: [0.25, 0.0],
                shoulders: Some(0.14),
            },
        )
    }
}

fn washing() -> HangSpec {
    spec(
        [0.5, 0.4],
        Weight::Linen,
        Hold::Line {
            from: [0.0, 1.8, 0.0],
            to: [0.5, 1.79, 0.0],
            sag: 0.02,
            pegs: vec![0.05, 0.5, 0.95],
        },
    )
}

fn awning() -> HangSpec {
    spec(
        [1.2, 0.9],
        Weight::Canvas,
        Hold::Frame {
            near: [[-0.6, 2.2, 0.0], [0.6, 2.2, 0.0]],
            far: [[-0.6, 2.0, 0.8], [0.6, 2.0, 0.8]],
        },
    )
}

fn cover() -> HangSpec {
    HangSpec {
        colliders: vec![Collider::RoundBox {
            pose: Pose::at([0.0, 0.15, 0.0]),
            half: [0.06, 0.15, 0.06],
            rounding: 0.02,
        }],
        ..spec(
            [0.2, 0.2],
            Weight::Linen,
            Hold::Hook {
                at: [0.0, 0.303, 0.0],
                from: [0.1, 0.1],
                shoulders: None,
            },
        )
    }
}

fn points(spec: &HangSpec) -> Vec<DVec3> {
    hang(spec)
        .unwrap_or_else(|error| panic!("{:?}: {error}", spec.hold))
        .points
        .into_iter()
        .map(DVec3::from_array)
        .collect()
}

#[test]
fn each_hold_hangs_the_same_twice() {
    for spec in [banner(), cloak(), washing(), awning(), cover()] {
        let (a, b) = (
            hang(&spec).expect("hangs"),
            hang(&spec).expect("hangs again"),
        );
        let bits = |d: &ashlar_cloth::Draped| {
            d.points
                .iter()
                .flatten()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>()
        };
        assert_eq!(bits(&a), bits(&b), "{:?}", spec.hold);
    }
}

#[test]
fn a_rod_hanging_stays_in_front_of_its_wall() {
    let spec = banner();
    let points = points(&spec);
    let lowest = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    for p in &points {
        // Its front surface keeps half a thickness off the plane, less the solver's slack.
        assert!(
            p.z >= spec.thickness * 0.25,
            "a point at {p} behind the wall"
        );
        assert!(p.y <= 1.8 + spec.thickness, "a point at {p} above the rod");
    }
    // It hangs its length, near enough: not caught up on the wall or bunched at the rod.
    assert!(lowest < 1.8 - 0.55, "the banner hangs only to {lowest}");
}

#[test]
fn a_cloak_on_a_hook_hangs_below_its_shoulders() {
    let points = points(&cloak());
    let shoulders = 1.6;
    let lowest = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    for p in &points {
        assert!(p.y <= shoulders + 0.01, "a point at {p} over the shoulders");
        assert!(p.z > 0.0, "a point at {p} behind the wall");
    }
    assert!(lowest < shoulders - 0.6, "the cloak hangs only to {lowest}");
    // The shoulders hold it wide: the top rows span the 0.28 between them, less a spacing for
    // where the particles fall.
    let top: Vec<&DVec3> = points.iter().filter(|p| p.y > shoulders - 0.05).collect();
    let span = top.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max)
        - top.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    assert!(span >= 0.28 - 0.04, "the cloak's top spans {span}");
}

#[test]
fn washing_on_a_line_hangs_between_its_pegs() {
    let points = points(&washing());
    for p in &points {
        assert!(
            p.x >= -0.05 && p.x <= 0.55,
            "a point at {p} past the pegs at 0 to 0.5"
        );
        assert!(p.y <= 1.81, "a point at {p} over the line");
    }
    let lowest = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    assert!(lowest < 1.8 - 0.3, "the washing hangs only to {lowest}");
}

#[test]
fn an_awning_spans_its_frame_and_sags() {
    let spec = awning();
    let draped = hang(&spec).expect("hangs");
    let points: Vec<DVec3> = draped
        .points
        .iter()
        .copied()
        .map(DVec3::from_array)
        .collect();
    let (columns, rows) = (draped.columns, draped.rows);
    let row = |r: usize| &points[r * columns..(r + 1) * columns];
    // The near row lies on the near bar and the far row on the far bar.
    for p in row(0) {
        assert!((p.y - 2.2).abs() < 0.01 && p.z.abs() < 0.01, "near {p}");
    }
    for p in row(rows - 1) {
        assert!(
            (p.y - 2.0).abs() < 0.01 && (p.z - 0.8).abs() < 0.01,
            "far {p}"
        );
    }
    // The middle row hangs under the straight line between the bars.
    let middle = row(rows / 2);
    let chord = 2.1;
    let dip = middle.iter().map(|p| chord - p.y).sum::<f64>() / middle.len() as f64;
    assert!(dip > 0.02, "the awning dips {dip} under its chord");
}

#[test]
fn the_ladder_steps_down_when_the_first_try_crosses_itself() {
    // A cover dropped over a mouth with a wild rumple: the first try folds through itself.
    let spec = HangSpec {
        size: [0.3, 0.3],
        spacing: 0.02,
        rumple: Some(Rumple {
            amplitude: 0.08,
            wavelength: 0.12,
        }),
        seed: 0,
        hold: Hold::Hook {
            at: [0.0, 0.303, 0.0],
            from: [0.15, 0.15],
            shoulders: None,
        },
        ..cover()
    };
    let rungs = hang_ladder(&spec).expect("a ladder");
    assert_eq!(rungs.len(), 4, "as given, halved, none, none and softer");
    let first = drape(&rungs[0]);
    let crossed = first.as_ref().map_or(true, |draped| {
        let mesh = ashlar::grid::tessellate(
            &draped.points,
            draped.columns,
            &draped.uvs,
            &ashlar::GridBack::Thickness(draped.thickness),
            45.0,
        )
        .expect("tessellates");
        ashlar::grid::crossing_triangles(&mesh.positions, &mesh.indices).is_some()
    });
    assert!(crossed, "the first rung was meant to fail");
    let answered = hang(&spec).expect("a later rung hangs");
    let later = rungs[1..]
        .iter()
        .filter_map(|rung| drape(rung).ok())
        .any(|draped| draped.points == answered.points);
    assert!(later, "the answer is a later rung's drape");
}

#[test]
fn a_hang_with_no_points_is_refused_by_path() {
    let holds = [
        Hold::Rod {
            from: [0.0, 1.0, 0.0],
            to: [0.0, 1.0, 0.0],
            gather: 1.0,
        },
        Hold::Line {
            from: [0.0, 1.8, 0.0],
            to: [0.5, 1.8, 0.0],
            sag: 0.02,
            pegs: Vec::new(),
        },
        Hold::Frame {
            near: [[0.0, 2.0, 0.0], [0.0, 2.0, 0.0]],
            far: [[0.0, 2.0, 1.0], [1.0, 2.0, 1.0]],
        },
        Hold::Hook {
            at: [0.0, 1.0, 0.0],
            from: [0.9, 0.0],
            shoulders: None,
        },
    ];
    for hold in holds {
        let error = hang(&spec([0.5, 0.5], Weight::Linen, hold.clone())).expect_err("no points");
        assert_eq!(error.path, "hang.hold", "{hold:?}: {error}");
    }
    let wide = HangSpec {
        spacing: 0.5,
        ..washing()
    };
    assert_eq!(hang(&wide).expect_err("too coarse").path, "hang.spacing");
}
