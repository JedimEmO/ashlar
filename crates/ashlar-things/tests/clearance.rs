//! Clearances: overlapping boxes reported with their depth, a host and its contents never a
//! pair, and a thing through a room's wall reported.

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

use ashlar::Pose;
use ashlar::furnish::{FurnishRoom, RoomKind};
use ashlar::glam::DQuat;
use ashlar_things::{Placement, ThingRequest, by_hand, outside_rooms, overlaps};

/// A crate of the populate kit at seed 0, set down by hand.
fn crate_at(id: &str, at: [f64; 3], yaw: f64) -> Placement {
    by_hand(
        id,
        "test:crate",
        ThingRequest::seeded(0),
        Pose::at(at).rotated(DQuat::from_rotation_y(yaw)),
        Some("s0-store"),
    )
}

fn width() -> f64 {
    common::populate_kit()
        .get("test:crate")
        .expect("crate")
        .footprint(&ThingRequest::seeded(0))[0]
}

#[test]
fn overlapping_boxes_are_reported_with_their_depth() {
    let kit = common::populate_kit();
    let w = width();
    let placements = vec![
        crate_at("a", [0.0, 0.0, 0.0], 0.0),
        // 3 cm into `a` side by side.
        crate_at("b", [w - 0.03, 0.0, 0.0], 0.0),
        // 1 cm clear of `b`.
        crate_at("c", [2.0 * w - 0.02, 0.0, 0.0], 0.0),
        // Turned, well clear.
        crate_at("d", [5.0, 0.0, 5.0], 0.7),
    ];
    let found = overlaps(&placements, &kit, 0.002);
    assert_eq!(found.len(), 1, "{found:?}");
    let (a, b, depth) = &found[0];
    assert_eq!((a.as_str(), b.as_str()), ("a", "b"));
    assert!((depth - 0.03).abs() < 1e-9, "{depth}");
    // A pass under the tolerance is not one.
    assert!(overlaps(&placements, &kit, 0.05).is_empty());
    // A turned box is measured on its own axes: one turned through another is found.
    let turned = vec![
        crate_at("a", [0.0, 0.0, 0.0], 0.0),
        crate_at("e", [0.1, 0.0, 0.1], 0.6),
    ];
    assert_eq!(overlaps(&turned, &kit, 0.002).len(), 1);
}

#[test]
fn a_host_and_its_contents_are_not_a_pair() {
    let kit = common::populate_kit();
    let host = crate_at("host", [0.0, 0.0, 0.0], 0.0);
    let inside = Placement {
        host: Some("host".into()),
        socket: Some("inside".into()),
        ..by_hand(
            "host/inside/loaves#0",
            "test:loaf",
            ThingRequest::seeded(1),
            Pose::at([0.0, 0.02, 0.2]),
            Some("s0-store"),
        )
    };
    let deeper = Placement {
        host: Some("host/inside/loaves#0".into()),
        socket: Some("top".into()),
        ..by_hand(
            "host/inside/loaves#0/top/crumb#0",
            "test:loaf",
            ThingRequest::seeded(2),
            Pose::at([0.0, 0.05, 0.2]),
            Some("s0-store"),
        )
    };
    let sibling = Placement {
        host: Some("host".into()),
        socket: Some("inside".into()),
        ..by_hand(
            "host/inside/loaves#1",
            "test:loaf",
            ThingRequest::seeded(1),
            Pose::at([0.05, 0.02, 0.2]),
            Some("s0-store"),
        )
    };
    let found = overlaps(&[host, inside, deeper, sibling], &kit, 0.002);
    // Only the two loaves side by side in the crate: nothing against the crate, and not the
    // crumb on the loaf it sits on (two deep in the crate).
    let pairs: Vec<(String, String)> = found
        .iter()
        .map(|(a, b, _)| (a.as_str().to_owned(), b.as_str().to_owned()))
        .collect();
    assert!(
        pairs.iter().all(|(a, b)| a != "host"
            && b != "host"
            && !(a.ends_with("#0") && b.contains("/top/"))),
        "{pairs:?}"
    );
    assert!(
        pairs.contains(&("host/inside/loaves#0".into(), "host/inside/loaves#1".into())),
        "{pairs:?}"
    );
}

#[test]
fn a_thing_through_a_room_wall_is_reported() {
    let kit = common::populate_kit();
    let room = FurnishRoom {
        id: "s0-store".into(),
        kind: RoomKind::Store,
        group: None,
        ring: vec![[0.0, 0.0], [3.0, 0.0], [3.0, 2.5], [0.0, 2.5]],
        floor: 0.0,
        height: 2.6,
        openings: Vec::new(),
    };
    // Its back on the wall at z = 0, then 4 cm through it.
    let against = crate_at("against", [1.0, 0.0, 0.0], 0.0);
    let through = crate_at("through", [2.0, 0.0, -0.04], 0.0);
    let outdoors = Placement {
        room: None,
        ..crate_at("outdoors", [9.0, 0.0, 9.0], 0.0)
    };
    let found = outside_rooms(&[against, through, outdoors], &[room], &kit, 0.005);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0.as_str(), "through");
    assert!((found[0].1 - 0.04).abs() < 1e-9, "{}", found[0].1);
}
