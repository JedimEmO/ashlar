//! Floors, walls and contents over the furnished box houses: deterministic, ids that are
//! room paths and stay put, clear of door keep-outs, walk ways, furniture and tall windows,
//! wall things off openings and over only low furniture, contents nested two deep, no stair
//! dressed, and a walk test that names what cuts a room in two.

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

use std::collections::{BTreeMap, BTreeSet};

use ashlar::Pose;
use ashlar::furnish::{FurnishRoom, RoomKind};
use ashlar::glam::{DQuat, DVec2};
use ashlar_things::{
    Anchor, Arrangement, ContentRule, Dressing, FloorRule, Kit, Over, Placement, Side2,
    ThingRequest, WAY_RADIUS, WallRule, by_hand, check, dress, dress_contents, dress_floors,
    dress_walls, footprint_corners, plan_quad, quads_overlap, walkable,
};

fn dressing(seed: u64) -> Dressing {
    Dressing {
        density: 0.9,
        tidiness: 0.4,
        seed,
    }
}

fn single(role: &str) -> Arrangement {
    Arrangement::Single {
        role: role.into(),
        state: BTreeMap::new(),
        turn: 0.2,
    }
}

fn floor_rules() -> Vec<FloorRule> {
    use RoomKind::{Hall, Kitchen, Living, Store};
    vec![
        FloorRule {
            id: "corner-sacks".into(),
            rooms: vec![Kitchen, Store],
            anchor: Anchor::Corner,
            depth: 0.85,
            arrangement: Arrangement::Pile {
                roles: vec![("sack".into(), 1.0)],
                count: [2, 5],
                layers: 2,
                support: 0.5,
                gap: [0.01, 0.03],
            },
            chance: 1.0,
        },
        FloorRule {
            id: "wall-crate".into(),
            rooms: Vec::new(),
            anchor: Anchor::Wall { min: 0.8 },
            depth: 0.6,
            arrangement: single("crate"),
            chance: 0.9,
        },
        FloorRule {
            id: "hearth-basket".into(),
            rooms: vec![Living],
            anchor: Anchor::Beside {
                item: "hearth".into(),
                side: Side2::Either,
                gap: 0.1,
            },
            depth: 0.55,
            arrangement: single("basket"),
            chance: 1.0,
        },
        FloorRule {
            id: "corner-broom".into(),
            rooms: vec![Kitchen, Hall, Store],
            anchor: Anchor::Corner,
            depth: 0.3,
            arrangement: Arrangement::Lean {
                roles: vec![("broom".into(), 1.0)],
                count: [1, 2],
                angle: [0.15, 0.3],
                gap: [0.02, 0.05],
            },
            chance: 1.0,
        },
    ]
}

fn wall_rules() -> Vec<WallRule> {
    use RoomKind::{Bedroom, Hall, Kitchen, Living, Store};
    vec![
        WallRule {
            id: "wall-shelf".into(),
            rooms: vec![Kitchen, Store, Living],
            base: [1.35, 1.6],
            band: 0.6,
            depth: 0.56,
            over: Over::Low(1.0),
            arrangement: single("shelf"),
            chance: 1.0,
        },
        WallRule {
            id: "wall-pegs".into(),
            rooms: vec![Hall, Bedroom],
            base: [1.5, 1.6],
            band: 0.5,
            depth: 0.1,
            over: Over::Bare,
            arrangement: single("peg-rail"),
            chance: 1.0,
        },
    ]
}

fn content_rules() -> Vec<ContentRule> {
    vec![
        ContentRule {
            id: "shelf-basket".into(),
            kind: "shelf".into(),
            socket: "top-".into(),
            rooms: Vec::new(),
            arrangement: single("basket"),
            chance: 1.0,
        },
        ContentRule {
            id: "basket-loaves".into(),
            kind: "basket".into(),
            socket: "inside".into(),
            rooms: Vec::new(),
            arrangement: Arrangement::Fill {
                roles: vec![("loaf".into(), 1.0)],
                count: [1, 4],
                heap: true,
            },
            chance: 1.0,
        },
        ContentRule {
            id: "pegs-cloaks".into(),
            kind: "peg-rail".into(),
            socket: "peg-".into(),
            rooms: Vec::new(),
            arrangement: Arrangement::Hang {
                roles: vec![("cloak".into(), 1.0)],
                hooks: "peg-".into(),
                chance: 0.7,
            },
            chance: 1.0,
        },
    ]
}

struct Dressed {
    floors: Vec<Placement>,
    walls: Vec<Placement>,
    contents: Vec<Placement>,
}

fn dressed(house: &common::House, kit: &Kit, seed: u64) -> Dressed {
    let floors = dress_floors(
        &house.rooms,
        &house.furnished,
        &floor_rules(),
        kit,
        &dressing(seed),
        &[],
    )
    .expect("dresses the floors");
    let walls = dress_walls(
        &house.rooms,
        &house.furnished,
        &wall_rules(),
        kit,
        &dressing(seed),
        &floors,
    )
    .expect("dresses the walls");
    let mut hosts = floors.clone();
    hosts.extend(walls.iter().cloned());
    let contents =
        dress_contents(&hosts, &content_rules(), kit, &dressing(seed)).expect("fills them");
    Dressed {
        floors,
        walls,
        contents,
    }
}

fn room<'a>(house: &'a common::House, placement: &Placement) -> &'a FurnishRoom {
    house
        .rooms
        .iter()
        .find(|r| Some(&r.id) == placement.room.as_ref())
        .expect("a placement's room is the house's")
}

fn quad(kit: &Kit, placement: &Placement) -> [DVec2; 4] {
    let family = kit.get(&placement.family).expect("family");
    plan_quad(family.footprint(&placement.request), placement.pose)
}

fn heights(kit: &Kit, placement: &Placement) -> [f64; 2] {
    let family = kit.get(&placement.family).expect("family");
    footprint_corners(family.footprint(&placement.request), placement.pose)
        .iter()
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], c| {
            [lo.min(c.y), hi.max(c.y)]
        })
}

#[test]
fn floor_dressing_is_deterministic_and_ids_are_room_paths() {
    let kit = common::populate_kit();
    let mut by_rule: BTreeMap<String, usize> = BTreeMap::new();
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let seed = k as u64;
        let a = dressed(&house, &kit, seed);
        let b = dressed(&house, &kit, seed);
        assert_eq!(a.floors, b.floors, "{name}");
        assert_eq!(a.walls, b.walls, "{name}");
        assert_eq!(a.contents, b.contents, "{name}");
        for (step, placements) in [("floor", &a.floors), ("wall", &a.walls)] {
            for placement in placements {
                let room = room(&house, placement);
                let rule = placement.id.as_str().split('/').nth(2).expect("a rule");
                let rule = rule.split('#').next().expect("a rule");
                assert!(
                    placement
                        .id
                        .as_str()
                        .starts_with(&format!("{}/{step}/{rule}#", room.id)),
                    "{name}: {}",
                    placement.id
                );
                assert_eq!((&placement.host, &placement.socket), (&None, &None));
                *by_rule.entry(rule.to_owned()).or_default() += 1;
                if step == "floor" {
                    // On the floor, or on a sack of the pile under it.
                    let [lo, _] = heights(&kit, placement);
                    let piled = rule == "corner-sacks" && lo > room.floor;
                    assert!(
                        (lo - room.floor).abs() < 1e-9 || piled,
                        "{name}: {} is off the floor",
                        placement.id
                    );
                }
            }
        }
    }
    for rule in floor_rules()
        .iter()
        .map(|r| &r.id)
        .chain(wall_rules().iter().map(|r| &r.id))
    {
        assert!(
            by_rule.get(rule).copied().unwrap_or(0) > 0,
            "{rule} placed nothing: {by_rule:?}"
        );
    }
}

#[test]
fn no_floor_thing_stands_in_a_keep_out_quad_or_within_the_way_radius() {
    let kit = common::populate_kit();
    let mut checked = 0;
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let d = dressed(&house, &kit, k as u64);
        for placement in &d.floors {
            let q = quad(&kit, placement);
            let fr = house
                .furnished
                .rooms
                .iter()
                .find(|r| Some(&r.id) == placement.room.as_ref())
                .expect("furnished");
            for keep_out in &fr.keep_out {
                assert!(
                    !quads_overlap(&q, &keep_out.map(DVec2::from_array)),
                    "{name}: {} in a keep-out quad",
                    placement.id
                );
            }
            for approach in &fr.approach {
                let p = DVec2::new(approach[0], approach[2]);
                let inside = (0..4).all(|k| (q[(k + 1) % 4] - q[k]).perp_dot(p - q[k]) >= 0.0)
                    || (0..4).all(|k| (q[(k + 1) % 4] - q[k]).perp_dot(p - q[k]) <= 0.0);
                let near = (0..4)
                    .map(|k| {
                        let (a, b) = (q[k], q[(k + 1) % 4]);
                        let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                        p.distance(a + (b - a) * t)
                    })
                    .fold(f64::INFINITY, f64::min);
                assert!(
                    !inside && near >= WAY_RADIUS - 1e-9,
                    "{name}: {} within {near:.3} m of a door's approach",
                    placement.id
                );
            }
            checked += 1;
        }
        // And the whole list checks: keep-outs, hosts, surfaces and hooks.
        let mut all = dress(
            &house.rooms,
            &house.furnished,
            &common::rules(),
            &kit,
            &dressing(3),
        )
        .expect("dresses");
        all.extend(d.floors);
        all.extend(d.walls);
        all.extend(d.contents);
        check(&all, &kit, &house.building, &house.furnished.rooms)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    assert!(checked > 20, "only {checked} floor things");
}

#[test]
fn floor_things_keep_off_furniture_footprints_and_tall_windows() {
    let kit = common::populate_kit();
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let d = dressed(&house, &kit, k as u64);
        for placement in &d.floors {
            let room = room(&house, placement);
            let q = quad(&kit, placement);
            let fr = house
                .furnished
                .rooms
                .iter()
                .find(|r| r.id == room.id)
                .expect("furnished");
            for piece in fr
                .placed
                .iter()
                .filter(|p| (p.pose.translation.y - room.floor).abs() < 0.05)
            {
                assert!(
                    !quads_overlap(&q, &piece.footprint.map(DVec2::from_array)),
                    "{name}: {} stands in the {}",
                    placement.id,
                    piece.item
                );
            }
            let [_, top] = heights(&kit, placement);
            for window in room.openings.iter().filter(|o| !o.door && o.sill < 0.9) {
                let inward = DVec2::from_array(window.inward);
                let along = DVec2::new(inward.y, -inward.x);
                let middle = DVec2::from_array(window.at) + inward * 0.25;
                let half = DVec2::new(window.width * 0.5 + 0.14, 0.25);
                let front = [
                    middle - along * half.x - inward * half.y,
                    middle + along * half.x - inward * half.y,
                    middle + along * half.x + inward * half.y,
                    middle - along * half.x + inward * half.y,
                ];
                assert!(
                    top - room.floor <= window.sill || !quads_overlap(&q, &front),
                    "{name}: {} stands before a tall window",
                    placement.id
                );
            }
        }
    }
}

/// The top of a catalogue piece over its base, from its part's bounds.
fn piece_top(house: &common::House, part: &str) -> f64 {
    house
        .furnished
        .parts
        .iter()
        .find(|p| p.id == part)
        .and_then(|part| {
            part.elements
                .iter()
                .filter_map(|e| e.geometry.bounds())
                .map(|[_, hi]| hi.y)
                .reduce(f64::max)
        })
        .expect("a part with bounds")
}

#[test]
fn a_wall_thing_keeps_off_windows_and_doors_and_over_only_low_furniture() {
    let kit = common::populate_kit();
    let mut checked = 0;
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let d = dressed(&house, &kit, k as u64);
        for placement in &d.walls {
            let rule = wall_rules()
                .into_iter()
                .find(|r| placement.id.as_str().contains(&format!("/wall/{}#", r.id)))
                .expect("its rule");
            let room = room(&house, placement);
            let [lo, hi] = heights(&kit, placement);
            assert!(
                lo - room.floor >= rule.base[0] - 1e-9 && lo - room.floor <= rule.base[1] + 1e-9,
                "{name}: {} at {:.3} off its band",
                placement.id,
                lo - room.floor
            );
            let q = quad(&kit, placement);
            for opening in &room.openings {
                let inward = DVec2::from_array(opening.inward);
                let along = DVec2::new(inward.y, -inward.x);
                let at = DVec2::from_array(opening.at);
                // Its reach along the opening's wall, and in from it.
                let (s0, s1) = q
                    .iter()
                    .map(|p| (*p - at).dot(along))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                        (a.min(v), b.max(v))
                    });
                let deep = q
                    .iter()
                    .map(|p| (*p - at).dot(inward))
                    .fold(f64::INFINITY, f64::min);
                let beside = s1 > -opening.width * 0.5 - 0.1 + 1e-6
                    && s0 < opening.width * 0.5 + 0.1 - 1e-6
                    && deep.abs() < 0.05;
                let bottom = if opening.door { 0.0 } else { opening.sill };
                let clear = hi - room.floor <= bottom - 0.1 + 1e-6
                    || lo - room.floor >= opening.head + 0.1 - 1e-6;
                assert!(!beside || clear, "{name}: {} over an opening", placement.id);
            }
            let fr = house
                .furnished
                .rooms
                .iter()
                .find(|r| r.id == room.id)
                .expect("furnished");
            for piece in fr
                .placed
                .iter()
                .filter(|p| (p.pose.translation.y - room.floor).abs() < 0.05)
            {
                if quads_overlap(&q, &piece.footprint.map(DVec2::from_array)) {
                    let top = piece_top(&house, &piece.part);
                    let low = match rule.over {
                        Over::Bare => false,
                        Over::Low(h) => top < h,
                    };
                    assert!(
                        low,
                        "{name}: {} hangs over the {} at {top:.2}",
                        placement.id, piece.item
                    );
                }
            }
            checked += 1;
        }
    }
    assert!(checked > 10, "only {checked} wall things");
}

#[test]
fn contents_name_their_host_and_nest_two_deep() {
    let kit = common::populate_kit();
    let (mut nested, mut hung) = (0, 0);
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let d = dressed(&house, &kit, k as u64);
        let mut all: BTreeMap<String, &Placement> = BTreeMap::new();
        for p in d.floors.iter().chain(&d.walls).chain(&d.contents) {
            assert!(
                all.insert(p.id.as_str().to_owned(), p).is_none(),
                "{name}: {} twice",
                p.id
            );
        }
        let contents: BTreeSet<&str> = d.contents.iter().map(|p| p.id.as_str()).collect();
        for placement in &d.contents {
            let host = placement.host.as_deref().expect("a content has a host");
            let socket = placement.socket.as_deref().expect("and a socket");
            let parent = all
                .get(host)
                .unwrap_or_else(|| panic!("{name}: {host} is no placement"));
            assert_eq!(placement.room, parent.room);
            assert!(
                placement.id.as_str().starts_with(&format!("{host}/")),
                "{}",
                placement.id
            );
            if contents.contains(host) {
                nested += 1;
                // Its own stream: the prefix is its own rule's, not its host's.
                assert!(placement.id.prefix().ends_with("/inside/basket-loaves"));
            }
            if socket.starts_with("peg-") {
                hung += 1;
                assert!(placement.id.as_str().contains("/peg/pegs-cloaks#"));
            }
        }
    }
    assert!(nested > 3 && hung > 3, "{nested} nested, {hung} hung");
}

#[test]
fn walkable_refuses_a_room_cut_in_two_and_names_the_thing_nearest_the_cut() {
    let kit = common::populate_kit();
    let mut cut = 0;
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let d = dressed(&house, &kit, k as u64);
        let mut things = d.floors.clone();
        things.extend(d.walls.iter().cloned());
        things.extend(d.contents.iter().cloned());
        for (room, fr) in house.rooms.iter().zip(&house.furnished.rooms) {
            walkable(room, fr, &house.furnished.parts, &things, &kit, 0.3, 0.4)
                .unwrap_or_else(|e| panic!("{name}: dressed, {e}"));
            if fr.approach.len() < 2 {
                continue;
            }
            // A wall of screens across the way between the first two doors.
            let (a, b) = (
                DVec2::new(fr.approach[0][0], fr.approach[0][2]),
                DVec2::new(fr.approach[1][0], fr.approach[1][2]),
            );
            let middle = (a + b) * 0.5;
            let across = (b - a).normalize().perp();
            let yaw = (-across.y).atan2(across.x);
            let mut cut_off = things.clone();
            for n in -12..=12 {
                let at = middle + across * (0.9 * f64::from(n));
                cut_off.push(by_hand(
                    &format!("hand/screen-{}", n + 12),
                    "test:screen",
                    ThingRequest::seeded(0),
                    Pose::at([at.x, room.floor, at.y]).rotated(DQuat::from_rotation_y(yaw)),
                    Some(&room.id),
                ));
            }
            let error = walkable(room, fr, &house.furnished.parts, &cut_off, &kit, 0.3, 0.4)
                .expect_err("a wall of screens cuts the room");
            assert_eq!(error.path, format!("rooms[{}].walk", room.id), "{name}");
            assert!(
                error.reason.contains("hand/screen-"),
                "{name}: {}",
                error.reason
            );
            cut += 1;
        }
    }
    assert!(cut > 3, "only {cut} rooms cut");
}

#[test]
fn a_wall_band_stops_under_the_ceiling() {
    let kit = common::populate_kit();
    // A band as tall as a hanging, from a base high enough to reach a low ceiling.
    let tall: Vec<WallRule> = wall_rules()
        .into_iter()
        .map(|rule| WallRule {
            rooms: Vec::new(),
            base: [0.9, 1.6],
            band: 1.4,
            ..rule
        })
        .collect();
    let (mut placed, mut lowered) = (0, 0);
    for (name, house) in common::houses() {
        for seed in 0..4 {
            let walls = dress_walls(
                &house.rooms,
                &house.furnished,
                &tall,
                &kit,
                &dressing(seed),
                &[],
            )
            .expect("dresses");
            for placement in &walls {
                let room = room(&house, placement);
                let base = placement.pose.translation.y - room.floor;
                assert!(
                    base + 1.4 <= room.height - 0.05 + 1e-9,
                    "{name}: {}'s band reaches {:.3} under a {:.3} ceiling",
                    placement.id,
                    base + 1.4,
                    room.height
                );
                placed += 1;
                if base + 1.4 > room.height - 0.06 {
                    lowered += 1;
                }
            }
        }
    }
    assert!(
        placed > 0 && lowered > 0,
        "{placed} placed, {lowered} lowered to the ceiling"
    );
}

#[test]
fn no_rule_dresses_a_stair_room() {
    let kit = common::populate_kit();
    let any: Vec<FloorRule> = floor_rules()
        .into_iter()
        .map(|rule| FloorRule {
            rooms: Vec::new(),
            ..rule
        })
        .collect();
    let any_wall: Vec<WallRule> = wall_rules()
        .into_iter()
        .map(|rule| WallRule {
            rooms: Vec::new(),
            ..rule
        })
        .collect();
    let mut stairs = 0;
    for (name, house) in common::houses() {
        let stair: BTreeSet<&str> = house
            .rooms
            .iter()
            .filter(|r| r.kind == RoomKind::Stair)
            .map(|r| r.id.as_str())
            .collect();
        stairs += stair.len();
        let floors = dress_floors(
            &house.rooms,
            &house.furnished,
            &any,
            &kit,
            &dressing(1),
            &[],
        )
        .expect("dresses");
        let walls = dress_walls(
            &house.rooms,
            &house.furnished,
            &any_wall,
            &kit,
            &dressing(1),
            &[],
        )
        .expect("dresses");
        for placement in floors.iter().chain(&walls) {
            assert!(
                !placement.room.as_deref().is_some_and(|r| stair.contains(r)),
                "{name}: {} dresses a stair",
                placement.id
            );
        }
    }
    assert!(stairs > 0, "no house has a stair");
}

#[test]
fn ids_stay_put_when_a_rule_for_another_room_is_added() {
    let kit = common::populate_kit();
    let bath = FloorRule {
        id: "bath-crate".into(),
        rooms: vec![RoomKind::Bath],
        anchor: Anchor::Wall { min: 0.5 },
        depth: 0.6,
        arrangement: single("crate"),
        chance: 1.0,
    };
    let kitchen: Vec<FloorRule> = floor_rules()
        .into_iter()
        .map(|rule| FloorRule {
            rooms: vec![RoomKind::Kitchen],
            ..rule
        })
        .collect();
    let mut kept = 0;
    let mut added = 0;
    for (name, house) in common::houses() {
        let before = dress_floors(
            &house.rooms,
            &house.furnished,
            &kitchen,
            &kit,
            &dressing(5),
            &[],
        )
        .expect("dresses");
        let mut rules = vec![bath.clone()];
        rules.extend(kitchen.iter().cloned());
        let after = dress_floors(
            &house.rooms,
            &house.furnished,
            &rules,
            &kit,
            &dressing(5),
            &[],
        )
        .expect("dresses");
        for placement in &before {
            assert!(after.contains(placement), "{name}: {} moved", placement.id);
            kept += 1;
        }
        added += after
            .iter()
            .filter(|p| p.id.as_str().contains("/floor/bath-crate#"))
            .count();
    }
    assert!(kept > 10 && added > 3, "{kept} kept, {added} added");
}

/// The populate kit with a rug and a crock.
fn rug_kit() -> Kit {
    common::populate_kit()
        .with(common::Prop::new(
            "test:rug",
            "rug",
            [[1.2, 1.5], [0.01, 0.02], [0.7, 0.9]],
        ))
        .with(common::Prop::new(
            "test:crock",
            "crock",
            [[0.08, 0.12], [0.12, 0.2], [0.08, 0.12]],
        ))
        .role("rug", "test:rug")
        .role("crock", "test:crock")
}

#[test]
fn a_rug_lies_at_its_beds_foot_clear_of_the_ways_and_the_other_furniture() {
    let kit = rug_kit();
    let rule = FloorRule {
        id: "bed-rug".into(),
        rooms: vec![RoomKind::Bedroom],
        anchor: Anchor::Under {
            item: "bed".into(),
            front: 1.0,
        },
        depth: 0.45,
        arrangement: single("rug"),
        chance: 1.0,
    };
    let mut laid = 0;
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let rugs = dress_floors(
            &house.rooms,
            &house.furnished,
            std::slice::from_ref(&rule),
            &kit,
            &dressing(k as u64),
            &[],
        )
        .expect("lays the rugs");
        for rug in &rugs {
            let room = room(&house, rug);
            let fr = house
                .furnished
                .rooms
                .iter()
                .find(|r| r.id == room.id)
                .expect("furnished");
            let q = quad(&kit, rug);
            let [lo, hi] = heights(&kit, rug);
            assert!(
                (lo - room.floor).abs() < 1e-9 && hi - lo < 0.05,
                "{name}: {} is not flat on the floor",
                rug.id
            );
            let bed = fr
                .placed
                .iter()
                .find(|p| p.item == "bed")
                .expect("a rug's room has its bed");
            assert!(
                quads_overlap(&q, &bed.footprint.map(DVec2::from_array)),
                "{name}: {} is not under its bed",
                rug.id
            );
            // The other pieces on the floor; a pendant hangs from the ceiling.
            for piece in fr
                .placed
                .iter()
                .filter(|p| p.item != "bed" && (p.pose.translation.y - room.floor).abs() < 0.05)
            {
                assert!(
                    !quads_overlap(&q, &piece.footprint.map(DVec2::from_array)),
                    "{name}: {} lies under the {}",
                    rug.id,
                    piece.item
                );
            }
            for keep_out in &fr.keep_out {
                assert!(
                    !quads_overlap(&q, &keep_out.map(DVec2::from_array)),
                    "{name}: {} in a keep-out quad",
                    rug.id
                );
            }
            laid += 1;
        }
    }
    assert!(laid > 0, "no rug was laid");
}

#[test]
fn a_thing_lower_than_a_sill_may_stand_under_its_window() {
    let kit = rug_kit();
    let rule = FloorRule {
        id: "baskets".into(),
        rooms: Vec::new(),
        anchor: Anchor::Wall { min: 0.4 },
        depth: 0.45,
        arrangement: Arrangement::Scatter {
            roles: vec![("basket".into(), 1.0)],
            count: [2, 4],
            spacing: 0.45,
        },
        chance: 1.0,
    };
    let mut under = 0;
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let baskets = dress_floors(
            &house.rooms,
            &house.furnished,
            std::slice::from_ref(&rule),
            &kit,
            &dressing(k as u64),
            &[],
        )
        .expect("stands the baskets");
        for basket in &baskets {
            let room = room(&house, basket);
            let q = quad(&kit, basket);
            let [_, top] = heights(&kit, basket);
            for window in room.openings.iter().filter(|o| !o.door) {
                let inward = DVec2::from_array(window.inward);
                let along = DVec2::new(inward.y, -inward.x);
                let middle = DVec2::from_array(window.at) + inward * 0.25;
                let half = DVec2::new(window.width * 0.5, 0.25);
                let front = [
                    middle - along * half.x - inward * half.y,
                    middle + along * half.x - inward * half.y,
                    middle + along * half.x + inward * half.y,
                    middle - along * half.x + inward * half.y,
                ];
                if quads_overlap(&q, &front) {
                    assert!(
                        top - room.floor <= window.sill - 0.03 + 1e-9,
                        "{name}: {} reaches over the sill",
                        basket.id
                    );
                    under += 1;
                }
            }
        }
    }
    assert!(under > 0, "no basket stood under a window");
}

#[test]
fn a_sills_things_stand_on_its_stool_inside_the_room_and_clear_of_the_jambs() {
    use ashlar_things::{STOOL_TOP, SillRule, dress_sills};
    let kit = rug_kit();
    let rule = SillRule {
        id: "sill".into(),
        rooms: Vec::new(),
        arrangement: Arrangement::Scatter {
            roles: vec![("crock".into(), 1.0)],
            count: [1, 3],
            spacing: 0.13,
        },
        chance: 1.0,
    };
    let mut stood = 0;
    for (k, (name, house)) in common::houses().into_iter().enumerate() {
        let things = dress_sills(
            &house.rooms,
            std::slice::from_ref(&rule),
            &kit,
            &dressing(k as u64),
        )
        .expect("dresses the sills");
        let again = dress_sills(
            &house.rooms,
            std::slice::from_ref(&rule),
            &kit,
            &dressing(k as u64),
        )
        .expect("dresses the sills");
        assert_eq!(things, again, "{name}");
        for thing in &things {
            let room = room(&house, thing);
            assert!(
                thing.id.as_str().starts_with(&format!("{}/sill-", room.id)),
                "{}",
                thing.id
            );
            let [lo, _] = heights(&kit, thing);
            let q = quad(&kit, thing);
            let on = room.openings.iter().filter(|o| !o.door).any(|window| {
                let inward = DVec2::from_array(window.inward);
                let along = DVec2::new(inward.y, -inward.x);
                (lo - (room.floor + window.sill + STOOL_TOP)).abs() < 1e-9
                    && q.iter().all(|p| {
                        let d = *p - DVec2::from_array(window.at);
                        let (s, t) = (d.dot(along), d.dot(inward));
                        s.abs() <= window.width * 0.5 - 0.15 + 1e-9 && t > 0.0 && t < 0.14
                    })
            });
            assert!(on, "{name}: {} is not on a window's stool", thing.id);
            stood += 1;
        }
    }
    assert!(stood > 0, "no sill was dressed");
}
