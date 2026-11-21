//! Arrangements on one surface: deterministic per stream, inside the surface and under its
//! headroom, a millimetre between neighbours, a lean that rests on its neighbour, no jitter
//! when tidy, and a scatter that keeps its spacing.
#![allow(
    clippy::float_cmp,
    clippy::many_single_char_names,
    reason = "a tidy arrangement places exactly, and plane geometry in its own letters"
)]

mod common;

use std::collections::BTreeMap;
use std::f64::consts::PI;

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{Pose, SocketSurface};
use ashlar_things::{
    Around, Arranged, Arrangement, Kit, SettingItem, SplitMix64, arrange, arrange_around, fits,
    footprint_corners, plan_quad, quads_overlap,
};

fn shelf() -> SocketSurface {
    SocketSurface::new([1.36, 0.34]).clear(0.40)
}

fn table() -> SocketSurface {
    SocketSurface::new([1.8, 1.4])
}

fn row(lean: f64, lying: f64) -> Arrangement {
    Arrangement::Row {
        role: "book".into(),
        fill: [0.6, 0.95],
        gap: [0.0, 0.004],
        lean,
        lying,
    }
}

fn stack() -> Arrangement {
    Arrangement::Stack {
        role: "book".into(),
        count: [2, 5],
        skew: 0.4,
    }
}

fn single() -> Arrangement {
    Arrangement::Single {
        role: "book".into(),
        state: BTreeMap::from([("state".to_owned(), "open".to_owned())]),
        turn: 0.3,
    }
}

fn settings() -> Arrangement {
    let item = |role: &str, at: [f64; 2], turn: f64| SettingItem {
        role: role.into(),
        at,
        turn,
    };
    Arrangement::Settings {
        seat: "seat".into(),
        setting: vec![
            item("plate", [0.0, 0.2], 0.0),
            item("knife", [-0.16, 0.2], 0.0),
            item("fork", [0.16, 0.2], 0.1),
        ],
        centre: vec!["jug".into(), "bowl".into()],
    }
}

fn scatter() -> Arrangement {
    Arrangement::Scatter {
        roles: vec![
            ("bowl".into(), 2.0),
            ("jug".into(), 1.0),
            ("cup".into(), 1.0),
        ],
        count: [6, 10],
        spacing: 0.2,
    }
}

/// Seats at the two long edges of the table surface, +Z into it.
fn seats() -> Around {
    Around {
        seats: vec![
            Pose::at([0.0, 0.0, 0.7]).rotated(DQuat::from_rotation_y(PI)),
            Pose::at([0.0, 0.0, -0.7]),
        ],
        taken: Vec::new(),
        hooks: Vec::new(),
    }
}

/// Every arrangement with the surface it goes on and what is around it.
fn all() -> Vec<(&'static str, Arrangement, SocketSurface, Around)> {
    vec![
        ("row", row(0.5, 0.15), shelf(), Around::default()),
        ("stack", stack(), shelf(), Around::default()),
        ("single", single(), table(), Around::default()),
        ("settings", settings(), table(), seats()),
        ("scatter", scatter(), table(), Around::default()),
    ]
}

fn footprint(kit: &Kit, item: &Arranged) -> [f64; 3] {
    kit.get(&item.role)
        .expect("a family")
        .footprint(&item.request)
}

fn run(
    arrangement: &Arrangement,
    surface: &SocketSurface,
    around: &Around,
    tidiness: f64,
    seed: u64,
) -> Vec<Arranged> {
    arrange_around(
        arrangement,
        surface,
        around,
        &common::kit(),
        tidiness,
        &mut SplitMix64::new(seed),
    )
    .expect("arranges")
}

#[test]
fn each_arrangement_is_deterministic_per_stream() {
    for (name, arrangement, surface, around) in all() {
        let mut differs = false;
        for seed in 0..8 {
            let first = run(&arrangement, &surface, &around, 0.3, seed);
            assert!(!first.is_empty(), "{name} seed {seed} placed nothing");
            assert_eq!(
                first,
                run(&arrangement, &surface, &around, 0.3, seed),
                "{name} seed {seed}"
            );
            differs |= first != run(&arrangement, &surface, &around, 0.3, seed + 100);
        }
        assert!(differs, "{name}: another stream arranges differently");
    }
}

#[test]
fn every_arranged_footprint_lies_inside_its_surface_and_under_its_clear() {
    let kit = common::kit();
    for (name, arrangement, surface, around) in all() {
        for tidiness in [0.0, 0.5, 1.0] {
            for seed in 0..40 {
                for item in run(&arrangement, &surface, &around, tidiness, seed) {
                    let footprint = footprint(&kit, &item);
                    assert!(
                        fits(footprint, item.pose, &surface),
                        "{name} seed {seed}: {item:?} with {footprint:?} is off {surface:?}"
                    );
                }
            }
        }
    }
    // A shelf too low for any book takes none.
    let low = SocketSurface::new([1.36, 0.34]).clear(0.1);
    assert_eq!(run(&row(0.5, 0.0), &low, &Around::default(), 0.0, 3), []);
}

/// The `[min, max]` X extent of a thing standing at `pose`.
fn span(footprint: [f64; 3], pose: Pose) -> [f64; 2] {
    let corners = footprint_corners(footprint, pose);
    corners
        .iter()
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], c| {
            [lo.min(c.x), hi.max(c.x)]
        })
}

fn upright(pose: Pose) -> bool {
    pose.rotation == DQuat::IDENTITY
}

#[test]
fn a_rows_neighbours_stand_at_least_a_millimetre_apart() {
    let kit = common::kit();
    let mut pairs = 0;
    for seed in 0..60 {
        let placed = run(&row(0.5, 0.15), &shelf(), &Around::default(), 0.0, seed);
        // Everything standing on the shelf itself and not leaning: uprights and the bottom
        // of each lying stack.
        let mut spans: Vec<[f64; 2]> = placed
            .iter()
            .filter(|item| item.pose.translation.y == 0.0 && upright(item.pose))
            .map(|item| span(footprint(&kit, item), item.pose))
            .collect();
        spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for pair in spans.windows(2) {
            assert!(
                pair[1][0] - pair[0][1] >= 0.001 - 1e-9,
                "seed {seed}: {pair:?} closer than a millimetre"
            );
            pairs += 1;
        }
    }
    assert!(pairs > 300, "rows of books: {pairs} neighbours");
}

/// The four XY corners of a thing's side seen down +Z.
fn side(footprint: [f64; 3], pose: Pose) -> [DVec2; 4] {
    let corners = footprint_corners(footprint, pose);
    [0, 1, 3, 2].map(|k| DVec2::new(corners[k].x, corners[k].y))
}

/// Distance from `p` to the segment `a`-`b`.
fn to_segment(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
    p.distance(a + (b - a) * t)
}

/// Whether two convex quads share area, by separating axes.
fn overlap(a: &[DVec2; 4], b: &[DVec2; 4]) -> bool {
    for quad in [a, b] {
        for k in 0..4 {
            let e = quad[(k + 1) % 4] - quad[k];
            let axis = DVec2::new(-e.y, e.x).normalize();
            let lo_hi = |q: &[DVec2; 4]| {
                q.iter()
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], p| {
                        [lo.min(p.dot(axis)), hi.max(p.dot(axis))]
                    })
            };
            let (x, y) = (lo_hi(a), lo_hi(b));
            if x[1] <= y[0] + 1e-9 || y[1] <= x[0] + 1e-9 {
                return false;
            }
        }
    }
    true
}

#[test]
fn a_leaning_book_rests_on_its_neighbour() {
    let kit = common::kit();
    let mut leans = 0;
    for seed in 0..60 {
        let placed = run(&row(1.0, 0.0), &shelf(), &Around::default(), 0.0, seed);
        let Some(leaning) = placed.iter().find(|item| !upright(item.pose)) else {
            continue;
        };
        leans += 1;
        assert_eq!(
            leaning,
            placed.last().expect("a row"),
            "the lean ends the row"
        );
        let neighbour = &placed[placed.len() - 2];
        let ours = side(footprint(&kit, leaning), leaning.pose);
        let theirs = side(footprint(&kit, neighbour), neighbour.pose);
        assert!(
            !overlap(&ours, &theirs),
            "seed {seed}: the lean passes through its neighbour"
        );
        let gap = (0..4)
            .flat_map(|k| {
                let (ours, theirs) = (&ours, &theirs);
                (0..4).flat_map(move |j| {
                    [
                        to_segment(ours[k], theirs[j], theirs[(j + 1) % 4]),
                        to_segment(theirs[k], ours[j], ours[(j + 1) % 4]),
                    ]
                })
            })
            .fold(f64::INFINITY, f64::min);
        assert!(
            gap <= 0.002,
            "seed {seed}: the lean stands {gap} m off its neighbour"
        );
        // And it stands on the shelf: its lowest corner is on it.
        let lowest = ours.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        assert!(
            lowest.abs() < 1e-9,
            "seed {seed}: lowest corner at {lowest}"
        );
    }
    assert!(leans >= 20, "{leans} of 60 rows end in a lean");
}

#[test]
fn tidiness_one_gives_zero_jitter() {
    let kit = common::kit();
    let back = -shelf().size[1] * 0.5;
    for seed in 0..20 {
        // A row: every book square, its back on the back edge, a millimetre apart, no lean.
        let placed = run(&row(1.0, 0.0), &shelf(), &Around::default(), 1.0, seed);
        assert!(placed.len() > 3);
        let mut right: Option<f64> = None;
        for item in &placed {
            assert!(upright(item.pose), "seed {seed}: {item:?}");
            assert_eq!(item.pose.translation.z, back);
            let [lo, hi] = span(footprint(&kit, item), item.pose);
            if let Some(right) = right {
                assert!(
                    (lo - right - 0.001_f64).abs() < 1e-9,
                    "seed {seed}: gap {}",
                    lo - right
                );
            }
            right = Some(hi);
        }

        // A stack: square, one above another about one middle.
        let placed = run(&stack(), &shelf(), &Around::default(), 1.0, seed);
        let middles: Vec<DVec3> = placed
            .iter()
            .map(|item| {
                let [_, _, d] = footprint(&kit, item);
                item.pose.transform_point(DVec3::new(0.0, 0.0, d * 0.5))
            })
            .collect();
        for (item, middle) in placed.iter().zip(&middles) {
            assert!(upright(item.pose), "seed {seed}: {item:?}");
            assert!(
                middle.x.abs() < 1e-12 && middle.z.abs() < 1e-12,
                "seed {seed}: {middle}"
            );
        }
        // Largest at the bottom, each on the one below.
        for pair in placed.windows(2) {
            let ([a0, u0, d0], [a1, _, d1]) =
                (footprint(&kit, &pair[0]), footprint(&kit, &pair[1]));
            assert!(a0 * d0 >= a1 * d1);
            assert!((pair[1].pose.translation.y - pair[0].pose.translation.y - u0).abs() < 1e-12);
        }

        // A single thing and a setting: as authored.
        let placed = run(&single(), &table(), &Around::default(), 1.0, seed);
        assert!(placed.iter().all(|item| upright(item.pose)));
        let placed = run(&settings(), &table(), &seats(), 1.0, seed);
        assert_eq!(
            placed.len(),
            3 * 2 + 2,
            "a setting at each seat and the centrepieces"
        );
        let forks: Vec<&Arranged> = placed.iter().filter(|item| item.role == "fork").collect();
        let yaw = |pose: Pose| {
            let z = pose.rotation * DVec3::Z;
            z.x.atan2(z.z)
        };
        // The far seat faces -Z, so its fork turns PI + PI + 0.1 off true; the near one PI + 0.1.
        let turn = |a: f64, b: f64| {
            let d = (a - b).rem_euclid(2.0 * PI);
            d.min(2.0 * PI - d)
        };
        assert!(
            turn(yaw(forks[0].pose), 0.1) < 1e-9,
            "{}",
            yaw(forks[0].pose)
        );
        assert!(
            turn(yaw(forks[1].pose), PI + 0.1) < 1e-9,
            "{}",
            yaw(forks[1].pose)
        );
    }
}

#[test]
fn a_centrepiece_slides_along_the_middle_past_what_is_in_its_way() {
    // The middle of the table taken, as a laid table's cups take it: the jug and the bowl
    // still go down, on the middle line, clear of the quad.
    let kit = common::kit();
    let mut around = seats();
    around
        .taken
        .push([[-0.4, -0.3], [0.4, -0.3], [0.4, 0.3], [-0.4, 0.3]]);
    for seed in 0..20 {
        let placed = run(&settings(), &table(), &around, 1.0, seed);
        let centre: Vec<&Arranged> = placed
            .iter()
            .filter(|item| item.role == "jug" || item.role == "bowl")
            .collect();
        assert_eq!(centre.len(), 2, "seed {seed}: {centre:?}");
        for item in centre {
            let quad = plan_quad(footprint(&kit, item), item.pose);
            let taken = around.taken[0].map(DVec2::from_array);
            assert!(
                !quads_overlap(&quad, &taken),
                "seed {seed}: {item:?} on the taken middle"
            );
        }
    }
}

#[test]
fn a_scatter_keeps_its_spacing() {
    let kit = common::kit();
    let mut spread = 0;
    for seed in 0..40 {
        let placed = run(&scatter(), &table(), &Around::default(), 0.0, seed);
        let middles: Vec<DVec2> = placed
            .iter()
            .map(|item| {
                let [_, _, d] = footprint(&kit, item);
                let m = item.pose.transform_point(DVec3::new(0.0, 0.0, d * 0.5));
                DVec2::new(m.x, m.z)
            })
            .collect();
        for (k, a) in middles.iter().enumerate() {
            for b in &middles[k + 1..] {
                assert!(a.distance(*b) >= 0.2 - 1e-9, "seed {seed}: {a} and {b}");
            }
        }
        spread += placed.len();
    }
    assert!(
        spread >= 40 * 5,
        "a scatter puts most of what it draws down: {spread}"
    );
}

#[test]
fn a_taken_spot_is_kept_clear() {
    // A candle in the middle of a desk: the single book goes to one side of it.
    let desk = SocketSurface::new([1.06, 0.56]);
    let candle = [[-0.06, -0.06], [0.06, -0.06], [0.06, 0.06], [-0.06, 0.06]];
    let around = Around {
        seats: Vec::new(),
        taken: vec![candle],
        hooks: Vec::new(),
    };
    let kit = common::kit();
    for seed in 0..20 {
        let free = run(&single(), &desk, &Around::default(), 1.0, seed);
        let beside = run(&single(), &desk, &around, 1.0, seed);
        assert_eq!(free.len(), 1);
        for item in beside {
            let quad = ashlar_things::plan_quad(footprint(&kit, &item), item.pose);
            assert!(!ashlar_things::quads_overlap(
                &quad,
                &candle.map(DVec2::from_array)
            ));
        }
    }
    let _ = arrange(&single(), &desk, &kit, 1.0, &mut SplitMix64::new(1)).expect("arranges");
}
