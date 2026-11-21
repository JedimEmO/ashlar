//! Runs: laid the same twice, bays equal within each leg and within their range, corner and
//! end posts where they belong, an opening that becomes two gate posts and a gate, ground
//! read at every sample, one part with its gate joints, and an opening across a corner
//! refused by path.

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

use ashlar::glam::{DQuat, DVec2};
use ashlar::{Axis, Element, Geometry, Joint, Pose, ValidationError};
use ashlar_things::{
    Bay, Gate, GateKind, Opening, RunSpec, RunStyle, SplitMix64, Station, StationKind, build_run,
    lay_run,
};

/// Rolling ground: a slope and a swell.
fn ground(x: f64, z: f64) -> f64 {
    0.08 * x + 0.3 * (z * 0.7).sin()
}

/// An open run of three legs: 7.0, 4.5 and 9.3 m.
fn open() -> RunSpec {
    RunSpec {
        id: "yard".into(),
        path: vec![[0.0, 0.0], [7.0, 0.0], [7.0, 4.5], [-2.3, 4.5]],
        closed: false,
        bay: [1.8, 2.4],
        openings: Vec::new(),
        seed: 11,
    }
}

/// A closed 8 by 6 parcel with a gate on its first side.
fn closed() -> RunSpec {
    RunSpec {
        id: "lot".into(),
        path: vec![[0.0, 0.0], [8.0, 0.0], [8.0, 6.0], [0.0, 6.0]],
        closed: true,
        bay: [1.8, 2.4],
        openings: vec![Opening {
            id: "front".into(),
            at: 3.0,
            width: 1.0,
            gate: Some(GateKind::Single {
                hinge_at_start: true,
            }),
        }],
        seed: 5,
    }
}

/// A post a box, a bay a rail, a gate a leaf on a hinge.
struct Plain;

impl RunStyle for Plain {
    fn id(&self) -> &str {
        "test:plain"
    }
    fn slots(&self) -> &[&str] {
        &["wood"]
    }
    fn max_grade(&self) -> f64 {
        0.3
    }
    fn post(&self, station: &Station, rng: &mut SplitMix64) -> Vec<Element> {
        let height = 1.0 + rng.range(0.0, 0.05);
        vec![Element::new(
            "post",
            Geometry::cuboid([0.1, height, 0.1]).placed(Pose::at([
                station.at.x - 0.05,
                station.low,
                station.at.z - 0.05,
            ])),
            "wood",
        )]
    }
    fn bay(&self, bay: &Bay, _: &mut SplitMix64) -> Vec<Element> {
        let direction = DVec2::new(bay.to.x - bay.from.x, bay.to.z - bay.from.z).normalize();
        let yaw = (-direction.y).atan2(direction.x);
        vec![Element::new(
            "rail",
            Geometry::cuboid([bay.length, 0.08, 0.04]).placed(
                Pose::at([bay.from.x, bay.from.y + 0.8, bay.from.z])
                    .rotated(DQuat::from_rotation_y(yaw)),
            ),
            "wood",
        )]
    }
    fn gate(
        &self,
        gate: &Gate,
        _: &mut SplitMix64,
    ) -> Result<(Vec<Element>, Vec<Joint>), ValidationError> {
        let width = DVec2::new(gate.to.x - gate.from.x, gate.to.z - gate.from.z).length();
        let joint = format!("gate-{}", gate.id);
        Ok((
            vec![
                Element::new(
                    "leaf",
                    Geometry::cuboid([width - 0.02, 1.0, 0.04]).placed(Pose::at([
                        gate.from.x + 0.01,
                        gate.from.y,
                        gate.from.z,
                    ])),
                    "wood",
                )
                .on_joint(&joint),
            ],
            vec![Joint::hinge(
                joint,
                Pose::at([gate.from.x, gate.from.y, gate.from.z]),
                Axis::Y,
                [0.0, 1.6],
            )],
        ))
    }
}

#[test]
fn a_run_is_laid_the_same_twice() {
    for spec in [open(), closed()] {
        let a = lay_run(&spec, &ground).expect("lays");
        assert_eq!(a, lay_run(&spec, &ground).expect("lays again"));
        let part = build_run(&spec, &a, &Plain).expect("builds");
        assert_eq!(part, build_run(&spec, &a, &Plain).expect("builds again"));
    }
    // A bay added at the end moves no post before it.
    let mut longer = open();
    longer.path.push([-2.3, 9.0]);
    let (a, b) = (
        build_run(&open(), &lay_run(&open(), &ground).expect("lays"), &Plain).expect("builds"),
        build_run(&longer, &lay_run(&longer, &ground).expect("lays"), &Plain).expect("builds"),
    );
    for element in &a.elements {
        if element.id.starts_with("post-")
            && element.id
                != format!(
                    "post-{}-post",
                    a.elements
                        .iter()
                        .filter(|e| e.id.starts_with("post-"))
                        .count()
                        - 1
                )
        {
            let same = b
                .elements
                .iter()
                .find(|other| other.id == element.id)
                .expect("the post is still there");
            assert_eq!(same, element, "{} moved", element.id);
        }
    }
}

#[test]
fn bays_are_equal_within_each_leg_and_within_the_range() {
    let spec = open();
    let run = lay_run(&spec, &ground).expect("lays");
    // The legs are 7.0, 4.5 and 9.3 m: 3, 2 and 4 bays.
    let mut by_leg: Vec<Vec<f64>> = vec![Vec::new()];
    for (k, bay) in run.bays.iter().enumerate() {
        by_leg.last_mut().expect("a leg").push(bay.length);
        if run.stations[k + 1].kind == StationKind::Corner {
            by_leg.push(Vec::new());
        }
    }
    let counts: Vec<usize> = by_leg.iter().map(Vec::len).collect();
    assert_eq!(counts, [3, 2, 4]);
    for leg in &by_leg {
        for length in leg {
            assert!((length - leg[0]).abs() < 1e-9, "{leg:?}");
            assert!((1.8 - 1e-9..=2.4 + 1e-9).contains(length), "{leg:?}");
        }
    }
    // Indexed in order.
    for (k, bay) in run.bays.iter().enumerate() {
        assert_eq!(bay.index as usize, k);
    }
}

#[test]
fn corners_get_corner_posts_and_ends_end_posts() {
    let run = lay_run(&open(), &ground).expect("lays");
    let kinds: Vec<StationKind> = run.stations.iter().map(|s| s.kind).collect();
    assert_eq!(kinds.first(), Some(&StationKind::End));
    assert_eq!(kinds.last(), Some(&StationKind::End));
    let corners: Vec<[f64; 2]> = run
        .stations
        .iter()
        .filter(|s| s.kind == StationKind::Corner)
        .map(|s| [s.at.x, s.at.z])
        .collect();
    assert_eq!(corners, [[7.0, 0.0], [7.0, 4.5]]);
    // A corner post faces the bisector of its two legs: east then north here.
    let corner = run
        .stations
        .iter()
        .find(|s| s.kind == StationKind::Corner)
        .expect("a corner");
    let bisector = DVec2::new(1.0, 1.0).normalize();
    assert!((corner.heading - (-bisector.y).atan2(bisector.x)).abs() < 1e-9);
    for station in &run.stations {
        assert!((station.at.y - ground(station.at.x, station.at.z)).abs() < 1e-12);
        assert!(station.low <= station.at.y);
    }

    let run = lay_run(&closed(), &ground).expect("lays");
    assert!(run.stations.iter().all(|s| s.kind != StationKind::End));
    let corners = run
        .stations
        .iter()
        .filter(|s| s.kind == StationKind::Corner)
        .count();
    assert_eq!(
        corners, 4,
        "every vertex of a closed run is a corner, the first once"
    );
    // The last bay closes on the first post.
    let last = run.bays.last().expect("bays");
    assert_eq!(last.to, run.stations[0].at);
}

#[test]
fn an_opening_becomes_two_gate_posts_and_a_gate() {
    let run = lay_run(&closed(), &ground).expect("lays");
    let posts: Vec<&Station> = run
        .stations
        .iter()
        .filter(|s| s.kind == StationKind::GatePost)
        .collect();
    assert_eq!(posts.len(), 2);
    assert!((posts[0].along - 2.5).abs() < 1e-9 && (posts[1].along - 3.5).abs() < 1e-9);
    assert_eq!(run.gates.len(), 1);
    let gate = &run.gates[0];
    assert_eq!(gate.id, "front");
    assert_eq!((gate.from, gate.to), (posts[0].at, posts[1].at));
    // No bay spans the opening.
    for bay in &run.bays {
        let (a, b) = (bay.from.x.min(bay.to.x), bay.from.x.max(bay.to.x));
        let on_first_side = bay.from.z.abs() < 1e-9 && bay.to.z.abs() < 1e-9;
        assert!(
            !(on_first_side && a < 3.0 && b > 3.0),
            "a bay runs through the gate"
        );
    }
    // The 2.5 m before it is one bay of 2.5, over the longest: no count of equal bays fits a
    // range of 1.8 to 2.4.
    assert!((run.bays[0].length - 2.5).abs() < 1e-9);
}

#[test]
fn a_bay_reads_the_ground_at_every_sample() {
    let run = lay_run(&open(), &ground).expect("lays");
    for bay in &run.bays {
        assert!(bay.ground.len() >= 5);
        let n = bay.ground.len() - 1;
        for (k, height) in bay.ground.iter().enumerate() {
            let t = k as f64 / n as f64;
            let x = bay.from.x + (bay.to.x - bay.from.x) * t;
            let z = bay.from.z + (bay.to.z - bay.from.z) * t;
            assert!(
                (height - ground(x, z)).abs() < 1e-12,
                "bay {} sample {k}",
                bay.index
            );
        }
        assert!((bay.grade - (bay.to.y - bay.from.y) / bay.length).abs() < 1e-12);
        assert!((bay.from.y - ground(bay.from.x, bay.from.z)).abs() < 1e-12);
    }
}

#[test]
fn a_run_built_by_a_test_style_is_one_part_with_its_gate_joints() {
    let spec = closed();
    let run = lay_run(&spec, &ground).expect("lays");
    let part = build_run(&spec, &run, &Plain).expect("builds");
    assert_eq!(part.id, "run:lot");
    assert_eq!(part.joints.len(), 1);
    assert_eq!(part.joints[0].id, "gate-front");
    let leaf = part
        .elements
        .iter()
        .find(|e| e.id == "gate-front-leaf")
        .expect("the gate's leaf");
    assert_eq!(leaf.joint.as_deref(), Some("gate-front"));
    let posts = part
        .elements
        .iter()
        .filter(|e| e.id.starts_with("post-"))
        .count();
    let bays = part
        .elements
        .iter()
        .filter(|e| e.id.starts_with("bay-"))
        .count();
    assert_eq!((posts, bays), (run.stations.len(), run.bays.len()));
    assert!(part.elements.iter().any(|e| e.id == "post-0-post"));
    assert!(part.elements.iter().any(|e| e.id == "bay-0-rail"));
}

#[test]
fn an_opening_across_a_corner_is_refused_by_path() {
    let mut spec = closed();
    spec.openings[0].at = 7.8;
    let error = lay_run(&spec, &ground).expect_err("across the corner at 8 m");
    assert_eq!(error.path, "runs[lot].openings[front]");
    spec.openings[0].at = 27.9;
    let error = lay_run(&spec, &ground).expect_err("past the end of 28 m");
    assert_eq!(error.path, "runs[lot].openings[front]");
    let short = RunSpec {
        path: vec![[0.0, 0.0], [1.0, 0.0]],
        ..open()
    };
    assert_eq!(
        lay_run(&short, &ground)
            .expect_err("a leg under a bay")
            .path,
        "runs[yard]"
    );
}
