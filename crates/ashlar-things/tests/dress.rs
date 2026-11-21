//! Dressing a furnishing by rule, with a test kit of box families: deterministic, ids that
//! stay put when something unrelated changes, nothing on a floor, and a check that refuses a
//! thing on a door's floor or off its socket. Overrides by id.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use ashlar::Pose;
use ashlar::furnish::RoomKind;
use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar_things::{
    Arrangement, DressRule, Dressing, Overrides, Placement, Source, SurfaceRequest, ThingId,
    ThingRequest, by_hand, check, dress, on_surface,
};

fn dressing(seed: u64) -> Dressing {
    Dressing {
        density: 0.8,
        tidiness: 0.55,
        seed,
    }
}

fn dressed(house: &common::House, rules: &[DressRule], seed: u64) -> Vec<Placement> {
    dress(
        &house.rooms,
        &house.furnished,
        rules,
        &common::kit(),
        &dressing(seed),
    )
    .expect("dresses")
}

#[test]
fn dressing_is_deterministic_and_puts_things_on_every_rule() {
    let mut by_rule: BTreeMap<String, usize> = BTreeMap::new();
    // A rule's stream is its socket's path and the seed, and every house here has a study
    // desk at the same path, so the seed varies with the house.
    for (seed, (name, house)) in common::houses().into_iter().enumerate() {
        let seed = seed as u64;
        let first = dressed(&house, &common::rules(), seed);
        assert_eq!(first, dressed(&house, &common::rules(), seed), "{name}");
        for placement in &first {
            let Source::Rule(rule) = &placement.source else {
                panic!("{name}: {placement:?} came from no rule");
            };
            *by_rule.entry(rule.clone()).or_default() += 1;
        }
    }
    for rule in common::rules() {
        assert!(
            by_rule.get(&rule.id).copied().unwrap_or(0) > 0,
            "{} placed nothing: {by_rule:?}",
            rule.id
        );
    }
}

#[test]
fn ids_stay_put_under_unrelated_changes() {
    let extra = DressRule {
        id: "bed-books".into(),
        host: "bed".into(),
        socket: "mattress".into(),
        rooms: vec![RoomKind::Bedroom],
        arrangement: Arrangement::Scatter {
            roles: vec![("book".into(), 1.0), ("jug".into(), 1.0)],
            count: [1, 3],
            spacing: 0.3,
        },
        chance: 1.0,
    };
    let mut checked = 0;
    let mut added = 0;
    for (name, house) in common::houses() {
        let before = dressed(&house, &common::rules(), 11);
        // The new rule first, so it runs before every other.
        let mut rules = vec![extra.clone()];
        rules.extend(common::rules());
        let mut after = dressed(&house, &rules, 11);
        // And a cup put down by hand in another room.
        let elsewhere = house
            .furnished
            .rooms
            .iter()
            .find(|room| room.id.contains("bath"))
            .map_or_else(
                || house.furnished.rooms[0].id.clone(),
                |room| room.id.clone(),
            );
        after.push(by_hand(
            "hand/cup#0",
            "test:cup",
            ThingRequest::seeded(3),
            Pose::at([0.0, 0.9, 0.0]),
            Some(&elsewhere),
        ));
        let after: BTreeMap<&ThingId, &Placement> = after.iter().map(|p| (&p.id, p)).collect();
        for placement in &before {
            let same = after
                .get(&placement.id)
                .unwrap_or_else(|| panic!("{name}: {} went missing", placement.id));
            assert_eq!(*same, placement, "{name}");
            checked += 1;
        }
        added += after
            .keys()
            .filter(|id| id.as_str().contains("/bed-books#"))
            .count();
    }
    assert!(
        checked > 100 && added > 3,
        "{checked} kept, {added} added by the new rule"
    );
}

#[test]
fn ids_are_unique_and_valid_and_the_dressing_checks() {
    let kit = common::kit();
    for (name, house) in common::houses() {
        let placements = dressed(&house, &common::rules(), 2);
        let mut ids = BTreeSet::new();
        for placement in &placements {
            placement.id.check("id").expect("a valid id");
            assert!(ids.insert(&placement.id), "{name}: {} twice", placement.id);
            assert!(placement.id.as_str().contains('#'));
            assert!(
                !placement.id.as_str().contains("f:"),
                "{name}: the prefix leaked into {}",
                placement.id
            );
        }
        check(&placements, &kit, &house.building, &house.furnished.rooms)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}

#[test]
fn nothing_is_placed_on_a_floor() {
    for (name, house) in common::houses() {
        for placement in dressed(&house, &common::rules(), 9) {
            assert!(
                placement.host.is_some() && placement.socket.is_some(),
                "{name}: {placement:?}"
            );
            let room = placement.room.as_deref().expect("in a room");
            let floor = house
                .rooms
                .iter()
                .find(|r| r.id == room)
                .map(|r| r.floor)
                .expect("a furnished room");
            assert!(
                placement.pose.translation.y > floor + 0.05,
                "{name}: {} stands at {} over a floor at {floor}",
                placement.id,
                placement.pose.translation.y
            );
        }
    }
}

/// A cup of the test kit set down at a plan point on a floor.
fn cup_at(id: &str, at: DVec2, floor: f64, room: &str) -> Placement {
    by_hand(
        id,
        "test:cup",
        ThingRequest::seeded(1),
        Pose::at([at.x, floor, at.y - 0.04]),
        Some(room),
    )
}

#[test]
fn check_refuses_a_thing_on_a_door_approach_a_swing_and_a_band() {
    let kit = common::kit();
    let mut seen = [0; 3];
    for (name, house) in common::houses() {
        for (room, furnished) in house.rooms.iter().zip(&house.furnished.rooms) {
            assert_eq!(room.id, furnished.id);
            let doors: Vec<_> = room.openings.iter().filter(|o| o.door).collect();
            let swings = doors.iter().filter(|d| d.swing.is_some()).count();
            for (k, quad) in furnished.keep_out.iter().enumerate() {
                let kind = if k < swings {
                    0
                } else if k < swings + doors.len() {
                    1
                } else {
                    2
                };
                let middle = quad.iter().map(|p| DVec2::from_array(*p)).sum::<DVec2>() * 0.25;
                let id = format!("hand/cup-{k}");
                let cup = cup_at(&id, middle, room.floor, &room.id);
                let error = check(&[cup], &kit, &house.building, &house.furnished.rooms)
                    .expect_err("on the floor a door keeps clear");
                assert_eq!(error.path, format!("things[{id}].pose"), "{name}: {error}");
                seen[kind] += 1;
                // The same cup a metre up is on no floor.
                let lifted = cup_at(&id, middle, room.floor + 1.0, &room.id);
                assert!(check(&[lifted], &kit, &house.building, &house.furnished.rooms).is_ok());
            }
        }
    }
    let [swings, approaches, bands] = seen;
    assert!(swings > 0 && approaches > 0 && bands > 0, "{seen:?}");
}

#[test]
fn check_refuses_a_thing_off_its_socket_and_a_kit_without_its_family() {
    let kit = common::kit();
    let house = common::house(ashlar::layout::HouseSize::ALL[1], 7);
    let mut placements = dressed(&house, &common::rules(), 4);
    let first = placements.first().expect("something placed").clone();
    let moved = Pose {
        translation: first.pose.translation + DVec3::new(0.0, 0.0, 1.0),
        ..first.pose
    };
    Overrides::moved(&mut placements, &first.id, moved).expect("moves");
    let error = check(&placements, &kit, &house.building, &house.furnished.rooms)
        .expect_err("off its shelf");
    assert_eq!(error.path, format!("things[{}].socket", first.id));

    // Over its headroom is off it too.
    let raised = Pose {
        translation: first.pose.translation + DVec3::new(0.0, 0.5, 0.0),
        ..first.pose
    };
    Overrides::moved(&mut placements, &first.id, raised).expect("moves");
    let error = check(&placements, &kit, &house.building, &house.furnished.rooms)
        .expect_err("through the shelf above");
    assert_eq!(error.path, format!("things[{}].socket", first.id));
    Overrides::moved(&mut placements, &first.id, first.pose).expect("moves back");
    check(&placements, &kit, &house.building, &house.furnished.rooms).expect("checks again");

    let bare = ashlar_things::Kit::new();
    let error = check(&placements, &bare, &house.building, &house.furnished.rooms)
        .expect_err("no families");
    assert_eq!(error.path, format!("things[{}].family", first.id));

    let mut twice = placements.clone();
    twice.push(first.clone());
    let error = check(&twice, &kit, &house.building, &house.furnished.rooms).expect_err("twice");
    assert_eq!(error.path, format!("things[{}].id", first.id));
}

#[test]
fn overrides_remove_replace_and_move_by_id() {
    let house = common::house(ashlar::layout::HouseSize::ALL[0], 1);
    let mut placements = dressed(&house, &common::rules(), 3);
    let count = placements.len();
    assert!(count >= 3);
    let (a, b) = (placements[0].id.clone(), placements[1].id.clone());

    let removed = Overrides::remove(&mut placements, &a).expect("removed");
    assert_eq!(removed.id, a);
    assert_eq!(placements.len(), count - 1);
    assert!(Overrides::remove(&mut placements, &a).is_none());

    let swapped = Placement {
        family: "test:jug".into(),
        ..placements[0].clone()
    };
    Overrides::replace(&mut placements, &b, swapped.clone()).expect("replaced");
    assert_eq!(placements[0], swapped);
    let error = Overrides::replace(&mut placements, &a, swapped).expect_err("gone");
    assert_eq!(error.path, format!("things[{a}]"));
    let clash = Placement {
        id: placements[1].id.clone(),
        ..placements[0].clone()
    };
    let error = Overrides::replace(&mut placements, &b, clash).expect_err("an id in use");
    assert_eq!(error.path, format!("things[{}]", placements[1].id));

    let pose = Pose::at([1.0, 2.0, 3.0]).rotated(DQuat::from_rotation_y(0.3));
    Overrides::moved(&mut placements, &b, pose).expect("moved");
    assert_eq!(placements[0].pose, pose);
    assert!(Overrides::moved(&mut placements, &a, pose).is_err());
}

#[test]
fn a_surface_placement_names_its_things_by_the_request() {
    let house = common::house(ashlar::layout::HouseSize::ALL[2], 21);
    let shelf = house
        .furnished
        .rooms
        .iter()
        .flat_map(|room| &room.placed)
        .find(|placed| placed.item == "bookshelf")
        .expect("a bookshelf");
    let request = SurfaceRequest {
        id: "collection".into(),
        host: shelf.instance.clone(),
        socket: "shelf-3".into(),
        arrangement: Arrangement::Row {
            role: "book".into(),
            fill: [0.9, 0.9],
            gap: [0.002, 0.002],
            lean: 0.0,
            lying: 0.0,
        },
        tidiness: 1.0,
        seed: 8,
    };
    let kit = common::kit();
    let placed = on_surface(&house.building, &request, &kit).expect("placed");
    assert!(placed.len() > 3);
    for (k, placement) in placed.iter().enumerate() {
        assert_eq!(
            placement.id.as_str(),
            format!("{}/shelf-3/collection#{k}", shelf.instance)
        );
        assert_eq!(placement.room.as_deref(), Some(shelf.room.as_str()));
        assert_eq!(placement.source, Source::Surface("collection".into()));
    }
    check(&placed, &kit, &house.building, &house.furnished.rooms).expect("checks");
    let missing = SurfaceRequest {
        socket: "shelf-9".into(),
        ..request
    };
    let error = on_surface(&house.building, &missing, &kit).expect_err("no shelf 9");
    assert_eq!(error.path, "surface[collection].socket");
}

#[test]
fn an_id_with_one_hash_keeps_its_prefix() {
    let id = ThingId::new("s1-bed-1-chest-0/lid-top/chest-top#3");
    assert_eq!(id.prefix(), "s1-bed-1-chest-0/lid-top/chest-top");
    assert_eq!(ThingId::new("hand/cup").prefix(), "hand/cup");
    // Every id the dressing gives keeps the prefix it had when the split was at the first `#`.
    for (name, house) in common::houses() {
        for placement in dressed(&house, &common::rules(), 2) {
            let first = placement
                .id
                .as_str()
                .split_once('#')
                .map_or(placement.id.as_str(), |(head, _)| head);
            assert_eq!(placement.id.prefix(), first, "{name}");
        }
    }
}

#[test]
fn a_nested_id_draws_from_its_own_stream() {
    let host = ThingId::new("s0-kitchen/wall/kitchen-shelf#0");
    let nested = ThingId::new("s0-kitchen/wall/kitchen-shelf#0/top-0/shelf-ware#2");
    assert_eq!(
        nested.prefix(),
        "s0-kitchen/wall/kitchen-shelf#0/top-0/shelf-ware"
    );
    let draw = |id: &ThingId| id.stream(7).next_u64();
    assert_ne!(draw(&nested), draw(&host));
    assert_eq!(
        draw(&nested),
        ashlar_things::SplitMix64::new(7 ^ ashlar_things::fnv1a(nested.prefix())).next_u64()
    );
    // Two things of one rule on one host share the stream, as two books of one shelf do.
    let sibling = ThingId::new("s0-kitchen/wall/kitchen-shelf#0/top-0/shelf-ware#0");
    assert_eq!(draw(&nested), draw(&sibling));
}

#[test]
fn check_accepts_a_thing_as_a_host() {
    let kit = common::populate_kit();
    let house = common::house(ashlar::layout::HouseSize::ALL[1], 7);
    // A basket and a peg rail put down by hand outside, with loaves in the one and cloaks on
    // the other.
    let basket = by_hand(
        "hand/basket",
        "test:basket",
        ThingRequest::seeded(1),
        Pose::at([40.0, 0.0, 40.0]),
        None,
    );
    let rail = by_hand(
        "hand/rail",
        "test:peg-rail",
        ThingRequest::seeded(2),
        Pose::at([45.0, 1.6, 40.0]).rotated(DQuat::from_rotation_y(0.4)),
        None,
    );
    let rules = [
        ashlar_things::ContentRule {
            id: "loaves".into(),
            kind: "basket".into(),
            socket: "inside".into(),
            rooms: Vec::new(),
            arrangement: Arrangement::Fill {
                roles: vec![("loaf".into(), 1.0)],
                count: [2, 3],
                heap: false,
            },
            chance: 1.0,
        },
        ashlar_things::ContentRule {
            id: "cloaks".into(),
            kind: "peg-rail".into(),
            socket: "peg-".into(),
            rooms: Vec::new(),
            arrangement: Arrangement::Hang {
                roles: vec![("cloak".into(), 1.0)],
                hooks: "peg-".into(),
                chance: 1.0,
            },
            chance: 1.0,
        },
    ];
    let hosts = vec![basket, rail];
    let contents =
        ashlar_things::dress_contents(&hosts, &rules, &kit, &dressing(1)).expect("fills");
    let loaves = contents.iter().filter(|p| p.family == "test:loaf").count();
    let cloaks = contents.iter().filter(|p| p.family == "test:cloak").count();
    assert!(
        loaves >= 1 && cloaks == 4,
        "{loaves} loaves, {cloaks} cloaks"
    );
    let mut all = hosts.clone();
    all.extend(contents.iter().cloned());
    check(&all, &kit, &house.building, &house.furnished.rooms).expect("things on things check");

    // A loaf moved out of its basket, and a cloak off its peg, are refused at their sockets.
    for family in ["test:loaf", "test:cloak"] {
        let mut moved = all.clone();
        let thing = moved
            .iter_mut()
            .find(|p| p.family == family)
            .expect("one of them");
        thing.pose.translation += DVec3::new(0.0, 0.0, 0.3);
        let id = thing.id.clone();
        let error =
            check(&moved, &kit, &house.building, &house.furnished.rooms).expect_err("off its host");
        assert_eq!(error.path, format!("things[{id}].socket"), "{family}");
    }
    // A host that is neither an instance nor a placement is refused at `.host`.
    let error = check(&all[2..], &kit, &house.building, &house.furnished.rooms)
        .expect_err("the hosts are gone");
    assert_eq!(
        error.path.rsplit('.').next(),
        Some("host"),
        "{}",
        error.path
    );
}
