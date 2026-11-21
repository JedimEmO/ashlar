//! Piles, leans, hangs and fills: what rests on what, what touches the wall, what hangs from
//! which hook and what stays in its container, with the populate props of the test kit.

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

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{Pose, SocketSurface};
use ashlar_things::{
    Around, Arranged, Arrangement, Disposition, Kit, SplitMix64, ThingRequest, Value, apply,
    arrange, arrange_around, by_hand, fits, footprint_corners, plan_quad,
};

fn pile() -> Arrangement {
    Arrangement::Pile {
        roles: vec![("sack".into(), 2.0), ("crate".into(), 1.0)],
        count: [3, 7],
        layers: 3,
        support: 0.4,
        gap: [0.01, 0.04],
    }
}

fn floor() -> SocketSurface {
    SocketSurface::new([1.4, 0.9]).clear(2.0)
}

fn footprint(kit: &Kit, item: &Arranged) -> [f64; 3] {
    kit.get(&item.role)
        .expect("the kit has the role")
        .footprint(&item.request)
}

/// The plan rectangle of an unturned thing.
fn rect(kit: &Kit, item: &Arranged) -> [DVec2; 2] {
    let quad = plan_quad(footprint(kit, item), item.pose);
    let lo = quad
        .iter()
        .fold(DVec2::splat(f64::INFINITY), |a, b| a.min(*b));
    let hi = quad
        .iter()
        .fold(DVec2::splat(f64::NEG_INFINITY), |a, b| a.max(*b));
    [lo, hi]
}

fn shared(a: [DVec2; 2], b: [DVec2; 2]) -> f64 {
    let size = (a[1].min(b[1]) - a[0].max(b[0])).max(DVec2::ZERO);
    size.x * size.y
}

fn piles() -> Vec<Vec<Arranged>> {
    let kit = common::populate_kit();
    (0..40)
        .map(|seed| {
            arrange(&pile(), &floor(), &kit, 0.5, &mut SplitMix64::new(seed)).expect("piles")
        })
        .collect()
}

#[test]
fn a_pile_is_deterministic_per_stream() {
    let kit = common::populate_kit();
    let a = arrange(&pile(), &floor(), &kit, 0.5, &mut SplitMix64::new(4)).expect("piles");
    let b = arrange(&pile(), &floor(), &kit, 0.5, &mut SplitMix64::new(4)).expect("piles");
    let c = arrange(&pile(), &floor(), &kit, 0.5, &mut SplitMix64::new(5)).expect("piles");
    assert_eq!(a, b);
    assert_ne!(a, c, "another stream piles otherwise");
}

#[test]
fn every_piled_thing_rests_on_the_layer_below_within_two_millimetres() {
    let kit = common::populate_kit();
    let mut upper = 0;
    for (seed, things) in piles().into_iter().enumerate() {
        for item in &things {
            let y = item.pose.translation.y;
            if y.abs() < 1e-9 {
                continue;
            }
            upper += 1;
            let mine = rect(&kit, item);
            let resting = things.iter().any(|other| {
                let top = other.pose.translation.y + footprint(&kit, other)[1];
                (top - y).abs() <= 0.002 && shared(mine, rect(&kit, other)) > 0.0
            });
            assert!(
                resting,
                "seed {seed}: {} at {y} rests on nothing",
                item.role
            );
        }
        // And the bottom layer stands on the surface, packed along its back edge.
        for item in things.iter().filter(|i| i.pose.translation.y.abs() < 1e-9) {
            assert!((item.pose.translation.z + 0.45).abs() < 1e-9, "seed {seed}");
        }
    }
    assert!(
        upper > 10,
        "only {upper} things above a bottom layer in 40 piles"
    );
}

#[test]
fn no_piled_thing_overhangs_its_support_past_the_rule() {
    let kit = common::populate_kit();
    let Arrangement::Pile { support, .. } = pile() else {
        unreachable!()
    };
    for (seed, things) in piles().into_iter().enumerate() {
        for item in things.iter().filter(|i| i.pose.translation.y > 1e-9) {
            let y = item.pose.translation.y;
            let mine = rect(&kit, item);
            let area = (mine[1] - mine[0]).element_product();
            let under: f64 = things
                .iter()
                .filter(|other| {
                    (other.pose.translation.y + footprint(&kit, other)[1] - y).abs() <= 0.002
                })
                .map(|other| shared(mine, rect(&kit, other)))
                .sum();
            assert!(
                under >= support * area - 1e-9,
                "seed {seed}: {} rests {:.2} of itself on what is under it",
                item.role,
                under / area
            );
            assert!(
                fits(footprint(&kit, item), item.pose, &floor()),
                "seed {seed}"
            );
        }
    }
}

#[test]
fn a_lean_touches_the_back_plane_and_stays_under_its_clear() {
    let kit = common::populate_kit();
    let lean = Arrangement::Lean {
        roles: vec![("broom".into(), 1.0)],
        count: [2, 4],
        angle: [0.15, 0.3],
        gap: [0.02, 0.05],
    };
    let strip = SocketSurface::new([1.2, 0.5]).clear(1.5);
    let mut seen = 0;
    for seed in 0..20 {
        let things = arrange(&lean, &strip, &kit, 0.5, &mut SplitMix64::new(seed)).expect("leans");
        for item in &things {
            assert_eq!(
                item.request.state.get("rest").map(String::as_str),
                Some("lean"),
                "a leaning thing is asked to lean"
            );
            let corners = footprint_corners(footprint(&kit, item), item.pose);
            let back = corners.iter().map(|c| c.z).fold(f64::INFINITY, f64::min);
            let top = corners
                .iter()
                .map(|c| c.y)
                .fold(f64::NEG_INFINITY, f64::max);
            let bottom = corners.iter().map(|c| c.y).fold(f64::INFINITY, f64::min);
            assert!(
                (back + 0.25).abs() <= 0.002,
                "seed {seed}: its top is {back} off the wall"
            );
            assert!(
                top <= 1.5 + 1e-9,
                "seed {seed}: its top at {top} is over the clear"
            );
            assert!(bottom >= -1e-9, "seed {seed}: its foot is under the floor");
            // It leans back: the top's back edge is farther back than its foot.
            let foot = item.pose.translation.z;
            assert!(foot > back + 0.1, "seed {seed}: it does not lean");
            seen += 1;
        }
    }
    assert!(seen > 20, "{seen} leaning things");
}

fn hooks() -> Vec<Pose> {
    (0..5)
        .map(|k| {
            Pose::at([-0.6 + 0.3 * f64::from(k), 1.6, 0.05])
                .rotated(DQuat::from_rotation_y(0.1 * f64::from(k)))
        })
        .collect()
}

#[test]
fn a_hang_puts_each_hook_on_its_socket() {
    let kit = common::populate_kit();
    let hang = Arrangement::Hang {
        roles: vec![("cloak".into(), 1.0)],
        hooks: "peg-".into(),
        chance: 0.7,
    };
    let around = Around {
        hooks: hooks(),
        ..Around::default()
    };
    let mut hung = 0;
    let mut skipped = 0;
    for seed in 0..10 {
        let things = arrange_around(
            &hang,
            &SocketSurface::new([1.0, 1.0]),
            &around,
            &kit,
            0.5,
            &mut SplitMix64::new(seed),
        )
        .expect("hangs");
        skipped += 5 - things.len();
        for item in things {
            let family = kit.get(&item.role).expect("cloak");
            let point = family.hook(&item.request).expect("a cloak has a hook");
            let at = item.pose.transform_point(DVec3::from_array(point));
            let hook = hooks()
                .into_iter()
                .find(|hook| hook.translation.distance(at) < 1e-9)
                .unwrap_or_else(|| panic!("seed {seed}: a cloak hangs from no hook at {at}"));
            assert!(
                item.pose.rotation.abs_diff_eq(hook.rotation, 1e-12),
                "seed {seed}: its back is not to the hook's -Z"
            );
            assert_eq!(
                item.request.state.get("rest").map(String::as_str),
                Some("hung")
            );
            hung += 1;
        }
    }
    assert!(
        hung > 20 && skipped > 3,
        "{hung} hung, {skipped} hooks left bare"
    );
}

#[test]
fn a_family_without_a_hook_is_not_hung() {
    let kit = common::populate_kit();
    let hang = Arrangement::Hang {
        roles: vec![("sack".into(), 1.0), ("cloak".into(), 1.0)],
        hooks: "peg-".into(),
        chance: 1.0,
    };
    let around = Around {
        hooks: hooks(),
        ..Around::default()
    };
    let mut cloaks = 0;
    for seed in 0..10 {
        let things = arrange_around(
            &hang,
            &SocketSurface::new([1.0, 1.0]),
            &around,
            &kit,
            0.5,
            &mut SplitMix64::new(seed),
        )
        .expect("hangs");
        assert!(
            things.iter().all(|item| item.role == "cloak"),
            "seed {seed}: a sack hung"
        );
        cloaks += things.len();
    }
    assert!(cloaks > 10 && cloaks < 50, "{cloaks} cloaks on 50 hooks");
}

#[test]
fn a_fill_stays_inside_its_container_and_heaps_under_its_clear() {
    let kit = common::populate_kit();
    let fill = Arrangement::Fill {
        roles: vec![("loaf".into(), 1.0)],
        count: [3, 9],
        heap: true,
    };
    let basket = SocketSurface::new([0.5, 0.42]).clear(0.24);
    let mut heaped = 0;
    for seed in 0..30 {
        let things = arrange(&fill, &basket, &kit, 0.4, &mut SplitMix64::new(seed)).expect("fills");
        assert!(!things.is_empty(), "seed {seed}: an empty basket");
        for item in &things {
            assert!(
                fits(footprint(&kit, item), item.pose, &basket),
                "seed {seed}: a loaf at {:?} out of the basket or over its clear",
                item.pose.translation
            );
            if item.pose.translation.y > 1e-9 {
                heaped += 1;
                // A heaped loaf rests on the tops of two below it.
                let y = item.pose.translation.y;
                let quad = plan_quad(footprint(&kit, item), item.pose);
                let under = things
                    .iter()
                    .filter(|other| other.pose.translation.y.abs() < 1e-9)
                    .filter(|other| {
                        ashlar_things::quads_overlap(
                            &quad,
                            &plan_quad(footprint(&kit, other), other.pose),
                        )
                    })
                    .map(|other| footprint(&kit, other)[1])
                    .fold(0.0, f64::max);
                assert!(
                    (under - y).abs() < 1e-9,
                    "seed {seed}: a heaped loaf floats"
                );
            }
        }
    }
    assert!(heaped > 5, "only {heaped} loaves heaped in 30 baskets");
}

#[test]
fn role_params_reach_the_drawn_request_and_survive_the_fold() {
    let scale = BTreeMap::from([("scale".to_owned(), Value::Float(1.1))]);
    let kit = common::populate_kit().role_params("sack", scale.clone());
    assert_eq!(kit.params_of("sack"), Some(&scale));
    assert_eq!(kit.params_of("crate"), None);
    let things = arrange(&pile(), &floor(), &kit, 0.5, &mut SplitMix64::new(2)).expect("piles");
    let sacks: Vec<&Arranged> = things.iter().filter(|i| i.role == "sack").collect();
    assert!(!sacks.is_empty());
    for item in &things {
        let expected = (item.role == "sack").then_some(&Value::Float(1.1));
        assert_eq!(item.request.params.get("scale"), expected, "{}", item.role);
    }
    // Applied loose and instanced, the folded request still carries the param: the file's
    // thing is the size the pile packed.
    let house = common::house(ashlar::layout::HouseSize::ALL[0], 1);
    let sack = sacks[0];
    let placed = vec![by_hand(
        "hand/sack",
        "test:sack",
        ThingRequest {
            seed: sack.request.seed + 400,
            ..sack.request.clone()
        },
        Pose::default(),
        None,
    )];
    let dressed = apply(
        house.building.clone(),
        &placed,
        &kit,
        &house.rooms,
        "t",
        &|_, _| Disposition::Instanced,
    )
    .expect("applies");
    let [a, u, d] = footprint(&kit, sack);
    let bounds = dressed.files[0].meta.bounds;
    assert!(
        (bounds[1][0] - a * 0.5).abs() < 1e-9
            && (bounds[1][1] - u).abs() < 1e-9
            && (bounds[1][2] - d).abs() < 1e-9,
        "the file's sack is {bounds:?}, the pile's {:?}",
        [a, u, d]
    );
}
