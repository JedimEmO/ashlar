//! Generated buildings, without a kernel: the lots the seeded generator draws, how the solver
//! cuts a storey into rooms, where it puts the stair, the doors and the windows, and what it
//! refuses.
//!
//! The kernel's half, that every generated building meshes without a fight for depth and that
//! every room can be walked to, is `ashlar-manifold`'s `generated_buildings` test.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "seed and storey counts are small"
)]

use std::collections::BTreeMap;

use ashlar::floorplan::{RoomSpec, WallRun, wall_runs};
use ashlar::footprint::{Footprint, rings_overlap};
use ashlar::glam::{DVec2, DVec3};
use ashlar::layout::{
    GeneratedBuilding, LotFamily, LotSpec, OpeningSizes, RoomRequest, StoreyProgram, generate,
    seeded_lot, seeded_spec,
};
use ashlar::roof::RoofSpec;
use ashlar::{Building, Room};

/// A room's plan in the building frame.
fn plan_of(room: &Room) -> Vec<DVec2> {
    let local: Vec<[f64; 2]> = if room.outline.is_empty() {
        vec![
            [0.0, 0.0],
            [room.size[0], 0.0],
            [room.size[0], room.size[2]],
            [0.0, room.size[2]],
        ]
    } else {
        room.outline.clone()
    };
    local
        .iter()
        .map(|&[x, z]| {
            let p = room.pose.transform_point(DVec3::new(x, 0.0, z));
            DVec2::new(p.x, p.z)
        })
        .collect()
}

/// The rooms of storey `s`.
fn storey_rooms(building: &Building, s: usize) -> Vec<&Room> {
    let group = format!("s{s}");
    building
        .rooms()
        .iter()
        .filter(|r| r.group.as_deref() == Some(group.as_str()))
        .collect()
}

/// The wall runs of storey `s`, from the rooms the building declares.
fn runs(building: &Building, s: usize) -> Vec<WallRun> {
    let specs: Vec<RoomSpec> = storey_rooms(building, s)
        .into_iter()
        .map(|r| {
            RoomSpec::polygon(
                &r.id,
                plan_of(r).iter().map(DVec2::to_array),
                "plaster",
                "floor",
                "ceiling",
            )
        })
        .collect();
    wall_runs(&specs).expect("the building's own rooms decompose")
}

fn area(ring: &[DVec2]) -> f64 {
    ashlar::footprint::ring_area(ring)
}

fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Generate every seed in `seeds`, returning what built and what was refused.
fn sweep(
    seeds: impl IntoIterator<Item = u64>,
) -> (Vec<(LotSpec, GeneratedBuilding)>, Vec<(u64, String)>) {
    let mut built = Vec::new();
    let mut refused = Vec::new();
    for seed in seeds {
        let spec = seeded_spec(seed);
        match generate(&spec) {
            Ok(generated) => built.push((spec, generated)),
            Err(e) => refused.push((seed, format!("{}: {}", e.path, e.reason))),
        }
    }
    for (seed, why) in &refused {
        println!("seed {seed} refused: {why}");
    }
    (built, refused)
}

/// The footprint turned so the edge that leaves most edges along an axis lies along one, and
/// the size of its bounds: a family's dimensions, whichever way the lot was turned.
fn squared_size(lot: &Footprint) -> (Footprint, DVec2) {
    let mut best: Option<(usize, Footprint)> = None;
    for edge in lot.edges() {
        let turned = lot.transformed(-edge.yaw(), DVec2::ZERO);
        let square = turned
            .edges()
            .iter()
            .filter(|e| {
                let d = e.direction();
                d.x.abs() < 1e-9 || d.y.abs() < 1e-9
            })
            .count();
        if best.as_ref().is_none_or(|(n, _)| square > *n) {
            best = Some((square, turned));
        }
    }
    let turned = best.expect("a lot has edges").1;
    let [lo, hi] = turned.bounds();
    (turned, hi - lo)
}

/// Whether `[a, b]` is `[x, y]` in either order, each inside its range (5 mm slack for the turn).
fn sized(size: DVec2, x: [f64; 2], y: [f64; 2]) -> bool {
    let inside = |v: f64, [lo, hi]: [f64; 2]| v >= lo - 5e-3 && v <= hi + 5e-3;
    (inside(size.x, x) && inside(size.y, y)) || (inside(size.y, x) && inside(size.x, y))
}

#[test]
fn seeded_lots_stay_in_their_families() {
    let mut drawn = BTreeMap::new();
    for seed in 0..600 {
        let family = LotFamily::ALL[(seed % 6) as usize];
        let lot = seeded_lot(family, seed);
        *drawn.entry(format!("{family:?}")).or_insert(0) += 1;
        let data: ashlar::footprint::FootprintData = lot.clone().into();
        Footprint::new(data.outer)
            .unwrap_or_else(|e| panic!("seed {seed}: {}: {}", e.path, e.reason));
        let n = lot.outer().len() as u32;
        for v in 0..n {
            let angle = lot.interior_angle(0, v).to_degrees();
            assert!(
                (60.0 - 1e-6..=300.0 + 1e-6).contains(&angle),
                "seed {seed} ({family:?}): a corner of {angle:.2} degrees"
            );
        }
        let (squared, size) = squared_size(&lot);
        let ok = match family {
            LotFamily::Rectangle => n == 4 && sized(size, [8.0, 24.0], [7.0, 16.0]),
            LotFamily::L => n == 6 && sized(size, [12.0, 24.0], [10.0, 20.0]),
            LotFamily::T => n == 8 && sized(size, [14.0, 26.0], [11.0, 21.0]),
            LotFamily::U => n == 8 && sized(size, [16.0, 26.0], [12.0, 20.0]),
            LotFamily::ChamferedCorner => {
                // The one edge off the axes is the cut, at 45 degrees.
                let cut = squared
                    .edges()
                    .iter()
                    .filter(|e| e.direction().x.abs() > 1e-9 && e.direction().y.abs() > 1e-9)
                    .map(ashlar::FootprintEdge::length)
                    .fold(f64::INFINITY, f64::min);
                n == 5
                    && sized(size, [8.0, 24.0], [7.0, 16.0])
                    && (2.0 * 2_f64.sqrt() - 5e-3..=5.0 * 2_f64.sqrt() + 5e-3).contains(&cut)
            }
            LotFamily::Wedge => {
                // A slanted end 15 to 35 degrees off square: one corner of 105 to 125
                // degrees, and either a 55 to 75 degree corner or that corner cut.
                let obtuse = (0..n)
                    .map(|v| lot.interior_angle(0, v).to_degrees())
                    .filter(|a| (105.0 - 1e-6..=125.0 + 1e-6).contains(a))
                    .count();
                // A chamfer of 1.2 m at the acute corner takes up to that off its length.
                (n == 4 || n == 5) && obtuse >= 1 && sized(size, [12.0 - 1.2, 22.0], [8.0, 14.0])
            }
        };
        assert!(ok, "seed {seed} ({family:?}): {n} corners, bounds {size}");
    }
    assert_eq!(drawn.len(), 6, "every family is drawn: {drawn:?}");
}

/// The share of a sweep that must build for its checks to mean anything.
fn most_built(built: usize, lots: usize) {
    assert!(built * 20 >= lots * 19, "only {built} of {lots} lots built");
}

#[test]
fn rooms_tile_the_room_line() {
    let (built, refused) = sweep(0..120);
    most_built(built.len(), built.len() + refused.len());
    for (spec, generated) in &built {
        let line = spec.footprint.offset(0.28).expect("the room line").area();
        for s in 0..spec.storeys.len() {
            let rooms: Vec<Vec<DVec2>> = storey_rooms(&generated.building, s)
                .iter()
                .map(|r| plan_of(r))
                .collect();
            let total: f64 = rooms.iter().map(|r| area(r)).sum();
            assert!(
                (total - line).abs() < 1e-6,
                "{} storey {s}: rooms cover {total} m² of a {line} m² room line",
                spec.id
            );
            for i in 0..rooms.len() {
                for j in 0..i {
                    assert!(
                        !rings_overlap(&rooms[i], &rooms[j]),
                        "{} storey {s}: rooms {i} and {j} overlap",
                        spec.id
                    );
                }
            }
        }
    }
}

#[test]
fn the_stair_core_is_one_rectangle_on_every_storey() {
    let (built, _) = sweep(0..60);
    let mut checked = 0;
    for (spec, generated) in built.iter().filter(|(spec, _)| spec.storeys.len() > 1) {
        let cores: Vec<&Room> = (0..spec.storeys.len())
            .map(|s| {
                generated
                    .building
                    .rooms()
                    .iter()
                    .find(|r| r.id == format!("stair-{s}"))
                    .unwrap_or_else(|| panic!("{}: a stair room on storey {s}", spec.id))
            })
            .collect();
        for core in &cores {
            assert!(
                core.outline.is_empty(),
                "{}: {} is a rectangle",
                spec.id,
                core.id
            );
            let mut plan = [core.size[0], core.size[2]];
            plan.sort_by(f64::total_cmp);
            assert!(
                (plan[0] - 2.34).abs() < 1e-9 && (plan[1] - 4.57).abs() < 1e-9,
                "{}: {} is {plan:?}, not 2.34 x 4.57 m",
                spec.id,
                core.id
            );
            let (a, b) = (core.pose.translation, cores[0].pose.translation);
            assert!(
                (a.x - b.x).abs() < 1e-12
                    && (a.z - b.z).abs() < 1e-12
                    && (core.size[0] - cores[0].size[0]).abs() < 1e-12,
                "{}: {} stands where stair-0 does",
                spec.id,
                core.id
            );
        }
        checked += 1;
    }
    assert!(checked > 20, "only {checked} lots with a stair");
}

/// The run a centred opening of half width `half` lies on with `spare` to either side.
fn fits(runs: &[WallRun], at: [f64; 2], half: f64, spare: f64) -> Vec<&WallRun> {
    let p = DVec2::from_array(at);
    runs.iter()
        .filter(|run| {
            let (a, b) = (DVec2::from_array(run.a), DVec2::from_array(run.b));
            let t = (p - a).dot((b - a).normalize());
            segment_distance(p, a, b) < 1e-6
                && t - half - spare >= -1e-9
                && t + half + spare <= a.distance(b) + 1e-9
        })
        .collect()
}

#[test]
fn every_door_sits_on_a_wall_its_two_rooms_share() {
    let (built, refused) = sweep(0..60);
    most_built(built.len(), built.len() + refused.len());
    for (spec, generated) in &built {
        let storey_runs: Vec<Vec<WallRun>> = (0..spec.storeys.len())
            .map(|s| runs(&generated.building, s))
            .collect();
        for door in &generated.report.doors {
            let half = if door.rooms[1].is_none() { 0.6 } else { 0.45 };
            let ok = fits(&storey_runs[door.storey as usize], door.at, half, 0.14)
                .into_iter()
                .any(|run| {
                    let sides = [Some(run.front.clone()), run.back.clone()];
                    sides == door.rooms || [sides[1].clone(), sides[0].clone()] == door.rooms
                });
            assert!(
                ok,
                "{}: door {} between {:?} at {:?} is not on a run they share",
                spec.id, door.id, door.rooms, door.at
            );
            if door.rooms[1].is_none() {
                assert_eq!(
                    door.id, "entrance",
                    "{}: only the street door opens outside",
                    spec.id
                );
            }
        }
    }
}

/// The report's windows agree with the building: each lies inside one exterior run of the room
/// it names. `Floorplan` already refuses a window whose collar leaves its run, so this catches a
/// report that disagrees with what was built, not a window across a partition.
#[test]
fn reported_windows_lie_inside_one_exterior_run_of_their_room() {
    let (built, _) = sweep(0..60);
    let mut windows = 0;
    for (spec, generated) in &built {
        let storey_runs: Vec<Vec<WallRun>> = (0..spec.storeys.len())
            .map(|s| runs(&generated.building, s))
            .collect();
        for window in &generated.report.windows {
            let exterior: Vec<&WallRun> = fits(
                &storey_runs[window.storey as usize],
                window.at,
                0.6 + 0.04,
                0.0,
            )
            .into_iter()
            .filter(|run| run.back.is_none() && Some(&run.front) == window.rooms[0].as_ref())
            .collect();
            assert_eq!(
                exterior.len(),
                1,
                "{}: window {} at {:?} is not inside one exterior run",
                spec.id,
                window.id,
                window.at
            );
            windows += 1;
        }
    }
    assert!(windows > 500, "only {windows} windows");
}

#[test]
fn the_entrance_is_on_the_street_edge() {
    let (built, _) = sweep(0..60);
    for (spec, generated) in &built {
        let outside: Vec<_> = generated
            .report
            .doors
            .iter()
            .filter(|d| d.rooms[1].is_none())
            .collect();
        assert_eq!(outside.len(), 1, "{}: one street door", spec.id);
        let door = outside[0];
        assert_eq!(door.storey, 0, "{}: on the ground", spec.id);
        // The street edge is the longest, in the building frame as in the lot's.
        let edges = spec.footprint.edges();
        let street = edges
            .iter()
            .fold(
                None::<&ashlar::footprint::FootprintEdge>,
                |best, e| match best {
                    Some(b) if b.length() + 1e-9 >= e.length() => Some(b),
                    _ => Some(e),
                },
            )
            .expect("edges");
        let inverse = generated.frame.inverse();
        let local = |p: DVec2| {
            let q = inverse.transform_point(DVec3::new(p.x, 0.0, p.y));
            DVec2::new(q.x, q.z)
        };
        let (a, b) = (local(street.a), local(street.b));
        let at = DVec2::from_array(door.at);
        let d = (b - a).normalize();
        let inward = DVec2::new(-d.y, d.x);
        let t = (at - a).dot(d);
        assert!(
            ((at - a).dot(inward) - 0.28).abs() < 1e-6 && t > 0.0 && t < a.distance(b),
            "{}: the street door at {at} is not on the street edge {a} -> {b}",
            spec.id
        );
        let hall = generated
            .report
            .rooms
            .iter()
            .find(|r| Some(&r.id) == door.rooms[0].as_ref())
            .expect("the door's room");
        assert!(
            hall.id == "s0-hall" || hall.merged_from.iter().any(|m| m == "hall"),
            "{}: the street door opens into {}, not the hall",
            spec.id,
            hall.id
        );
    }
}

#[test]
fn rectangular_lots_keep_room_areas_near_their_targets() {
    let (built, refused) = sweep((0..240).step_by(6));
    most_built(built.len(), built.len() + refused.len());
    let mut rooms = 0;
    for (spec, generated) in &built {
        // The stair core's target is its own area, so it would always pass.
        let rooms_asked = generated
            .report
            .rooms
            .iter()
            .filter(|r| r.merged_from.is_empty() && !r.id.starts_with("stair-"));
        for room in rooms_asked {
            let ratio = room.area / room.target_area;
            // The entrance is cut to be a room you stand in before it is cut to its share, so
            // a hall takes more than its weight asks. The cut may take twice; the sweep's
            // largest is 1.67 (lot-216), and the pin sits just above it, under the cap, so a
            // drift toward the cap fails here.
            let most = if room.id == "s0-hall" { 1.75 } else { 1.5 };
            assert!(
                (0.65..=most).contains(&ratio),
                "{}: {} is {:.1} m² for a target of {:.1} ({ratio:.2})",
                spec.id,
                room.id,
                room.area,
                room.target_area
            );
            rooms += 1;
        }
    }
    assert!(rooms > 100, "only {rooms} rooms checked");
}

#[test]
fn the_same_seed_generates_the_same_recipe() {
    for seed in 0..12 {
        let once = generate(&seeded_spec(seed)).expect("generates");
        let twice = generate(&seeded_spec(seed)).expect("generates");
        let ron = |g: &GeneratedBuilding| ron::to_string(g.building.recipe()).expect("serialises");
        assert_eq!(ron(&once), ron(&twice), "seed {seed}");
        assert_eq!(once.frame, twice.frame, "seed {seed}");
    }
}

/// Seed 3's lot, a 323 m² L, with two storeys of `rooms` equal rooms each.
fn crowded(rooms: usize) -> LotSpec {
    let storey = |entrance: bool| StoreyProgram {
        rooms: (0..rooms)
            .map(|i| RoomRequest {
                id: format!("r{i}"),
                weight: 1.0,
                entrance: entrance && i == 0,
                kind: None,
            })
            .collect(),
    };
    LotSpec {
        storeys: vec![storey(true), storey(false)],
        ..seeded_spec(3)
    }
}

/// Sharing requests among pieces once tried every assignment, four to the power of the room
/// count: 14 rooms took 21 s at full optimisation. Thirty rooms a storey now take well under a
/// second, even unoptimised, and every request lands in a room near its share of the floor.
#[test]
fn a_storey_of_thirty_rooms_generates_in_under_a_second() {
    let spec = crowded(30);
    let start = std::time::Instant::now();
    let generated = generate(&spec).expect("thirty rooms a storey generate");
    let took = start.elapsed();
    assert!(
        took.as_secs_f64() < 1.0,
        "thirty rooms a storey took {took:?}"
    );
    for s in 0..2 {
        let held: usize = generated
            .report
            .rooms
            .iter()
            .filter(|r| r.storey == s && !r.id.starts_with("stair-"))
            .map(|r| r.merged_from.len().max(1))
            .sum();
        assert_eq!(held, 30, "storey {s} holds every request");
    }
    let ratios: Vec<f64> = generated
        .report
        .rooms
        .iter()
        .filter(|r| r.merged_from.is_empty() && !r.id.starts_with("stair-"))
        .map(|r| r.area / r.target_area)
        .collect();
    let near = ratios.iter().filter(|r| (0.5..=2.0).contains(*r)).count();
    assert!(
        near * 10 >= ratios.len() * 9,
        "{near} of {} rooms are within half to twice their share: {ratios:.2?}",
        ratios.len()
    );
}

#[test]
fn a_storey_of_more_than_32_rooms_is_refused() {
    assert!(generate(&crowded(32)).is_ok());
    let refused = generate(&crowded(33)).expect_err("33 rooms a storey are refused");
    assert_eq!(refused.path, "lot.storeys[0]");
}

#[test]
fn impossible_lots_are_refused_by_path() {
    let program = |entrances: usize| StoreyProgram {
        rooms: (0..3)
            .map(|i| RoomRequest {
                id: format!("r{i}"),
                weight: 1.0,
                entrance: i < entrances,
                kind: None,
            })
            .collect(),
    };
    let lot = |footprint: Footprint, storeys: Vec<StoreyProgram>| LotSpec {
        id: "impossible".into(),
        footprint,
        street_edge: None,
        storey_height: 3.0,
        storeys,
        adjacent: Vec::new(),
        roof: RoofSpec::Hip { pitch: 0.6 },
        facade: None,
        materials: BTreeMap::new(),
        seed: 1,
        openings: OpeningSizes::default(),
        dress: None,
    };
    let refused = |spec: &LotSpec| generate(spec).err().map(|e| e.path);
    let small = Footprint::rect([0.0, 0.0], [6.0, 5.0]).expect("a 6 x 5 lot");
    assert_eq!(
        refused(&lot(small, vec![program(1), program(0)])).as_deref(),
        Some("lot.core")
    );
    let holed = Footprint::with_holes(
        [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
        [vec![[8.0, 8.0], [12.0, 8.0], [12.0, 12.0], [8.0, 12.0]]],
    )
    .expect("a courtyard lot");
    assert_eq!(
        refused(&lot(holed, vec![program(1)])).as_deref(),
        Some("lot.footprint")
    );
    let plain = Footprint::rect([0.0, 0.0], [12.0, 9.0]).expect("a 12 x 9 lot");
    assert_eq!(
        refused(&lot(plain.clone(), vec![program(2)])).as_deref(),
        Some("lot.storeys")
    );
    // And the same lot with one entrance builds.
    assert!(generate(&lot(plain, vec![program(1)])).is_ok());
}

/// Over seeds `0..48` of `seeded_spec` before windows slid and cuts met bay joints, 388 of
/// 1,749 bays got no window (22.2 %).
const HEAD_WINDOWLESS: (usize, usize) = (388, 1749);

/// Over the same seeds then, 93 of 613 rooms other than the hall and the cores had a bounding
/// box more than three times as long as it is wide (15.2 %).
const HEAD_SLENDER: (u32, u32) = (93, 613);

#[test]
fn seeded_specs_lose_fewer_windows_than_at_head() {
    let (built, refused) = sweep(0..48);
    assert!(refused.is_empty(), "{refused:?}");
    let (mut bays, mut lost) = (0, 0);
    for (_, generated) in &built {
        bays += generated.report.windows.len() + generated.report.dropped_windows.len();
        lost += generated.report.dropped_windows.len();
    }
    println!("{lost} of {bays} bays without a window");
    assert!(
        (lost as f64) / (bays as f64) < (HEAD_WINDOWLESS.0 as f64) / (HEAD_WINDOWLESS.1 as f64),
        "{lost} of {bays} bays have no window, against {} of {} before",
        HEAD_WINDOWLESS.0,
        HEAD_WINDOWLESS.1
    );
}

#[test]
fn slender_rooms_are_fewer_than_at_head() {
    let (built, refused) = sweep(0..48);
    assert!(refused.is_empty(), "{refused:?}");
    let (mut rooms, mut slender) = (0_usize, 0_usize);
    for (_, generated) in &built {
        for room in generated.building.rooms() {
            if room.id == "s0-hall" || room.id.starts_with("stair-") {
                continue;
            }
            let (a, b) = (room.size[0], room.size[2]);
            rooms += 1;
            slender += usize::from(a.max(b) / a.min(b) > 3.0);
        }
    }
    println!("{slender} of {rooms} rooms slender");
    assert!(
        (slender as f64) / (rooms as f64) <= f64::from(HEAD_SLENDER.0) / f64::from(HEAD_SLENDER.1),
        "{slender} of {rooms} rooms are over three times as long as wide, against {} of {} before",
        HEAD_SLENDER.0,
        HEAD_SLENDER.1
    );
}
