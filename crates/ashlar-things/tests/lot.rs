//! Lots: dressed the same twice, nothing on a way or in a keep-out, each thing on its own
//! ground within the slack, nothing tall under an eave within reach, a gate wherever a way
//! crosses the boundary, and poses spaced along a path by arc length.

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

mod common;

use std::collections::BTreeMap;

use ashlar::glam::{DVec2, DVec3};
use ashlar_things::{
    Arrangement, Dressing, Ground, Kit, Lot, LotDoor, Placement, Way, YardAnchor, YardRule,
    YardZone, along, boundary_run, dress_lot, footprint_corners, lay_run, plan_quad,
};

/// Ground that falls toward +Z and rises toward +X, with a swell.
fn height(x: f64, z: f64) -> f64 {
    0.04 * x - 0.05 * z + 0.05 * (x * 0.9).sin() * (z * 0.7).cos()
}

/// A 6 by 5 house in a 14 by 20 parcel: a street door at the front (-Z) on a spur, a back
/// door, a tree, and `eaves` over every house edge.
fn lot(eaves: f64) -> Lot {
    Lot {
        id: "stone".into(),
        parcel: vec![[-4.0, -6.0], [10.0, -6.0], [10.0, 14.0], [-4.0, 14.0]],
        house: vec![[0.0, 0.0], [6.0, 0.0], [6.0, 5.0], [0.0, 5.0]],
        eaves: vec![eaves; 4],
        doors: vec![
            LotDoor {
                at: [3.0, 0.0],
                facing: [0.0, -1.0],
                width: 1.0,
                street: true,
            },
            LotDoor {
                at: [2.0, 5.0],
                facing: [0.0, 1.0],
                width: 0.9,
                street: false,
            },
        ],
        ways: vec![
            Way {
                points: vec![[3.0, 0.0], [3.0, -8.0]],
                width: 1.2,
            },
            Way {
                points: vec![[2.0, 5.0], [2.0, 9.0], [-6.0, 9.0]],
                width: 0.8,
            },
        ],
        keep_out: vec![vec![[7.5, 9.5], [8.5, 9.5], [8.5, 10.5], [7.5, 10.5]]],
        reach: 1.45,
    }
}

fn rules() -> Vec<YardRule> {
    let single = |role: &str| Arrangement::Single {
        role: role.into(),
        state: BTreeMap::new(),
        turn: 0.2,
    };
    vec![
        YardRule {
            id: "back-pile".into(),
            zone: YardZone::Back,
            anchor: YardAnchor::HouseWall { min: 1.5 },
            depth: 0.6,
            arrangement: Arrangement::Pile {
                roles: vec![("crate".into(), 1.0)],
                count: [3, 6],
                layers: 2,
                support: 0.5,
                gap: [0.02, 0.05],
            },
            chance: 1.0,
        },
        YardRule {
            id: "wall-brooms".into(),
            zone: YardZone::Any,
            anchor: YardAnchor::HouseWall { min: 0.6 },
            depth: 0.4,
            arrangement: Arrangement::Lean {
                roles: vec![("broom".into(), 1.0)],
                count: [1, 3],
                angle: [0.15, 0.3],
                gap: [0.02, 0.05],
            },
            chance: 1.0,
        },
        YardRule {
            id: "fence-crate".into(),
            zone: YardZone::Any,
            anchor: YardAnchor::Boundary { min: 1.0 },
            depth: 0.6,
            arrangement: single("crate"),
            chance: 1.0,
        },
        YardRule {
            id: "corner-sacks".into(),
            zone: YardZone::Any,
            anchor: YardAnchor::Corner,
            depth: 0.85,
            arrangement: Arrangement::Pile {
                roles: vec![("sack".into(), 1.0)],
                count: [2, 4],
                layers: 2,
                support: 0.5,
                gap: [0.01, 0.03],
            },
            chance: 1.0,
        },
        YardRule {
            id: "open-baskets".into(),
            zone: YardZone::Side,
            anchor: YardAnchor::Open { clear: 0.8 },
            depth: 1.2,
            arrangement: Arrangement::Scatter {
                roles: vec![("basket".into(), 1.0)],
                count: [1, 3],
                spacing: 0.5,
            },
            chance: 1.0,
        },
    ]
}

fn dressing(seed: u64) -> Dressing {
    Dressing {
        density: 1.0,
        tidiness: 0.5,
        seed,
    }
}

fn dressed(lot: &Lot, seed: u64) -> Vec<Placement> {
    let ground = Ground {
        height: &height,
        slack: 0.08,
    };
    dress_lot(
        lot,
        &rules(),
        &common::populate_kit(),
        &dressing(seed),
        &ground,
    )
    .expect("dresses")
}

fn corners(kit: &Kit, placement: &Placement) -> [DVec3; 8] {
    let family = kit.get(&placement.family).expect("family");
    footprint_corners(family.footprint(&placement.request), placement.pose)
}

fn segment_distance(a: DVec2, b: DVec2, p: DVec2) -> f64 {
    let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
    p.distance(a + (b - a) * t)
}

fn inside(ring: &[DVec2], p: DVec2) -> bool {
    let mut inside = false;
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

#[test]
fn a_lot_is_dressed_the_same_twice() {
    let mut by_rule: BTreeMap<String, usize> = BTreeMap::new();
    for seed in 0..12 {
        let a = dressed(&lot(3.0), seed);
        assert_eq!(a, dressed(&lot(3.0), seed), "seed {seed}");
        for placement in &a {
            assert!(
                placement.id.as_str().starts_with("stone/yard/"),
                "{}",
                placement.id
            );
            assert_eq!(placement.room, None);
            let rule = placement.id.as_str()["stone/yard/".len()..]
                .split('#')
                .next()
                .expect("a rule")
                .to_owned();
            *by_rule.entry(rule).or_default() += 1;
        }
    }
    for rule in rules() {
        assert!(
            by_rule.get(&rule.id).copied().unwrap_or(0) > 0,
            "{} placed nothing: {by_rule:?}",
            rule.id
        );
    }
}

#[test]
fn no_yard_thing_stands_on_a_way_or_in_a_keep_out() {
    let kit = common::populate_kit();
    let lot = lot(3.0);
    let parcel: Vec<DVec2> = lot.parcel.iter().copied().map(DVec2::from_array).collect();
    let house: Vec<DVec2> = lot.house.iter().copied().map(DVec2::from_array).collect();
    for seed in 0..12 {
        for placement in dressed(&lot, seed) {
            let family = kit.get(&placement.family).expect("family");
            let quad = plan_quad(family.footprint(&placement.request), placement.pose);
            for way in &lot.ways {
                for pair in way.points.windows(2) {
                    let (a, b) = (DVec2::from_array(pair[0]), DVec2::from_array(pair[1]));
                    // Every corner and the middle off the way's band.
                    let middle = quad.iter().sum::<DVec2>() * 0.25;
                    for p in quad.iter().chain(std::iter::once(&middle)) {
                        assert!(
                            segment_distance(a, b, *p) >= way.width * 0.5 - 1e-6,
                            "seed {seed}: {} on a way",
                            placement.id
                        );
                    }
                }
            }
            for area in &lot.keep_out {
                let area: Vec<DVec2> = area.iter().copied().map(DVec2::from_array).collect();
                assert!(
                    quad.iter().all(|p| !inside(&area, *p)),
                    "seed {seed}: {} in a keep-out",
                    placement.id
                );
            }
            let middle = quad.iter().sum::<DVec2>() * 0.25;
            assert!(
                !inside(&house, middle),
                "seed {seed}: {} in the house",
                placement.id
            );
            // On the boundary, its back to the fence, is in.
            let on_edge = |p: DVec2| {
                (0..parcel.len()).any(|k| {
                    segment_distance(parcel[k], parcel[(k + 1) % parcel.len()], p) <= 0.005
                })
            };
            assert!(
                quad.iter().all(|p| inside(&parcel, *p) || on_edge(*p)),
                "seed {seed}: {} past the parcel",
                placement.id
            );
        }
    }
}

#[test]
fn a_yard_thing_stands_on_its_ground_within_the_slack() {
    let kit = common::populate_kit();
    let slack = 0.08;
    // The rules whose things stack: a pile's upper layers stand on the layer under them.
    let stacking: Vec<String> = rules()
        .into_iter()
        .filter(|rule| {
            matches!(
                rule.arrangement,
                Arrangement::Pile { .. } | Arrangement::Stack { .. }
            )
        })
        .map(|rule| rule.id)
        .collect();
    let (mut on_ground, mut stacked) = (0, 0);
    for seed in 0..12 {
        let placed = dressed(&lot(3.0), seed);
        // Each thing's base and the ground under the corners of its plan.
        let feet = |placement: &Placement| {
            let family = kit.get(&placement.family).expect("family");
            let quad = plan_quad(family.footprint(&placement.request), placement.pose);
            let base = placement.pose.translation.y;
            let under: Vec<f64> = quad.iter().map(|c| height(c.x, c.y)).collect();
            let lo = under.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = under.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (base, lo, hi)
        };
        // A thing on its own ground stands 2 cm under its lowest corner: none floats.
        let own = |base: f64, lo: f64| base >= lo - 0.02 - 1e-9 && base <= lo - 0.02 + 0.005;
        let rule_of = |placement: &Placement| match &placement.source {
            ashlar_things::Source::Rule(id) => id.clone(),
            other => panic!("seed {seed}: {} comes from {other:?}", placement.id),
        };
        for placement in &placed {
            let (base, lo, hi) = feet(placement);
            let rule = rule_of(placement);
            if !stacking.contains(&rule) {
                assert!(
                    hi - lo <= slack + 1e-9,
                    "seed {seed}: {} on a slope",
                    placement.id
                );
                assert!(
                    own(base, lo),
                    "seed {seed}: {} stands at {base:.3} on ground from {lo:.3} to {hi:.3}",
                    placement.id
                );
                on_ground += 1;
                continue;
            }
            // A pile stands on one base, 2 cm under the lowest corner of its bottom layer.
            let pile: Vec<&Placement> = placed.iter().filter(|p| rule_of(p) == rule).collect();
            let bottom = pile.iter().map(|p| feet(p).0).fold(f64::INFINITY, f64::min);
            let (low, high) = pile
                .iter()
                .map(|p| feet(p))
                .filter(|(b, ..)| (b - bottom).abs() < 1e-9)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), (_, lo, hi)| {
                    (l.min(lo), h.max(hi))
                });
            assert!(
                high - low <= slack + 1e-9,
                "seed {seed}: {rule}'s pile on a slope"
            );
            assert!(
                own(bottom, low),
                "seed {seed}: {rule}'s pile stands at {bottom:.3} on ground from {low:.3}"
            );
            assert!(
                own(base, lo) || (base - bottom).abs() < 1e-9 || base >= bottom + 0.05,
                "seed {seed}: {} of a pile stands at {base:.3}, its pile at {bottom:.3}",
                placement.id
            );
            stacked += 1;
        }
    }
    assert!(on_ground > 30, "{on_ground} things on the ground");
    assert!(stacked > 10, "{stacked} things in piles");
}

#[test]
fn nothing_tall_stands_under_an_eave_within_reach() {
    let kit = common::populate_kit();
    let (low, high) = (2.0, 9.0);
    let house: Vec<DVec2> = lot(low)
        .house
        .iter()
        .copied()
        .map(DVec2::from_array)
        .collect();
    let (mut under_low, mut under_high) = (0, 0);
    for seed in 0..12 {
        let placed = dressed(&lot(low), seed);
        for placement in &placed {
            let corners = corners(&kit, placement);
            let top = corners
                .iter()
                .map(|c| c.y)
                .fold(f64::NEG_INFINITY, f64::max);
            for k in 0..4 {
                let (a, b) = (house[k], house[(k + 1) % 4]);
                let near = corners
                    .iter()
                    .map(|c| segment_distance(a, b, DVec2::new(c.x, c.z)))
                    .fold(f64::INFINITY, f64::min);
                if near <= 1.2 {
                    assert!(
                        top <= low - 1.45 + 1e-9,
                        "seed {seed}: {} tops out at {top:.2} under an eave at {low}",
                        placement.id
                    );
                }
            }
        }
        under_low += placed
            .iter()
            .filter(|p| p.id.as_str().contains("wall-brooms"))
            .count();
        under_high += dressed(&lot(high), seed)
            .iter()
            .filter(|p| p.id.as_str().contains("wall-brooms"))
            .count();
    }
    assert!(
        under_high > under_low,
        "the low eaves turned away {under_low} of {under_high} brooms"
    );
}

#[test]
fn the_boundary_run_has_a_gate_where_each_way_crosses() {
    let lot = lot(3.0);
    let run = boundary_run(&lot, "stone-fence", [1.8, 2.4], 1.0, 7);
    assert!(run.closed);
    assert_eq!(run.path, lot.parcel);
    // The spur crosses the front edge at x 3, 7 m along; the back path the west edge at z 9,
    // 14 + 20 + 14 + 5 m along.
    let at: Vec<f64> = run.openings.iter().map(|o| o.at).collect();
    assert_eq!(at.len(), 2, "{at:?}");
    assert!(
        (at[0] - 7.0).abs() < 1e-9 && (at[1] - 53.0).abs() < 1e-9,
        "{at:?}"
    );
    for (k, opening) in run.openings.iter().enumerate() {
        assert_eq!(opening.id, k.to_string());
        assert!(opening.gate.is_some() && (opening.width - 1.0).abs() < 1e-12);
    }
    let laid = lay_run(&run, &height).expect("the boundary lays");
    assert_eq!(laid.gates.len(), 2);
}

#[test]
fn along_spaces_its_poses_by_arc_length() {
    let path = [[0.0, 0.0], [10.0, 0.0], [10.0, 7.0]];
    let poses = along(&path, 2.0, 1.5, 0.5);
    // 17 m of path from 0.5 every 2 m: 0.5, 2.5, ... 16.5.
    assert_eq!(poses.len(), 9);
    for (k, pose) in poses.iter().enumerate() {
        let s = 0.5 + 2.0 * k as f64;
        let (on, left) = if s <= 10.0 {
            (DVec2::new(s, 0.0), DVec2::new(0.0, -1.0))
        } else {
            (DVec2::new(10.0, s - 10.0), DVec2::new(1.0, 0.0))
        };
        let at = DVec2::new(pose.translation.x, pose.translation.z);
        assert!(
            at.distance(on + left * 1.5) < 1e-9,
            "pose {k} at {at}, not {}",
            on + left * 1.5
        );
        let front = pose.rotation * DVec3::Z;
        assert!(
            DVec2::new(front.x, front.z).distance(-left) < 1e-9,
            "pose {k} does not face the path"
        );
    }
    // To the right, facing back to the path.
    let right = along(&path, 2.0, -1.5, 0.5);
    let front = right[0].rotation * DVec3::Z;
    assert!((right[0].translation.z - 1.5).abs() < 1e-9 && (front.z + 1.0).abs() < 1e-9);
    assert!(along(&path, 0.0, 1.0, 0.0).is_empty());
}
