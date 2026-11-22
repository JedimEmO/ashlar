//! `Floorplan::furnishing_rooms` reads a hand-written plan the way
//! `layout::rooms_of` reads a generated house.

use ashlar::furnish::{FurnishRoom, RoomKind, RoomOpening};
use ashlar::layout::{HouseSize, generate, rooms_of, seeded_house};
use ashlar::{DoorLeaf, DoorSpec, Floorplan, RoomSpec, StoreyPlan, WindowSpec};

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

fn same_opening(a: &RoomOpening, b: &RoomOpening) -> bool {
    a.door == b.door
        && near(a.at, b.at)
        && (a.width - b.width).abs() < 1e-9
        && near(a.inward, b.inward)
        && (a.sill - b.sill).abs() < 1e-9
        && (a.head - b.head).abs() < 1e-9
        && match (a.swing, b.swing) {
            (Some(p), Some(q)) => near(p, q),
            (None, None) => true,
            _ => false,
        }
}

fn same_room(ours: &FurnishRoom, theirs: &FurnishRoom) -> Result<(), String> {
    let id = &theirs.id;
    if ours.id != theirs.id || ours.group != theirs.group {
        return Err(format!(
            "{id}: id or group {:?} {:?}",
            ours.group, theirs.group
        ));
    }
    if (ours.floor - theirs.floor).abs() > 1e-9 || (ours.height - theirs.height).abs() > 1e-9 {
        return Err(format!("{id}: floor or height"));
    }
    if ours.ring.len() != theirs.ring.len()
        || ours
            .ring
            .iter()
            .zip(&theirs.ring)
            .any(|(a, b)| !near(*a, *b))
    {
        return Err(format!(
            "{id}: ring {:?} against {:?}",
            ours.ring, theirs.ring
        ));
    }
    if ours.openings.len() != theirs.openings.len() {
        return Err(format!(
            "{id}: {} openings against {}",
            ours.openings.len(),
            theirs.openings.len()
        ));
    }
    for (a, b) in ours.openings.iter().zip(&theirs.openings) {
        if !same_opening(a, b) {
            return Err(format!("{id}: opening {a:?} against {b:?}"));
        }
    }
    Ok(())
}

#[test]
fn a_generated_house_plan_gives_the_rooms_its_report_gives() {
    let mut swung = 0;
    for size in HouseSize::ALL {
        for seed in 0..4 {
            let generated = generate(&seeded_house(size, seed)).expect("generates");
            let theirs = rooms_of(&generated);
            let ours = generated.plan.furnishing_rooms().expect("the plan builds");
            assert_eq!(ours.len(), theirs.len(), "{size:?} {seed}: room count");
            for (a, b) in ours.iter().zip(&theirs) {
                if let Err(why) = same_room(a, b) {
                    panic!("{size:?} {seed}: {why}");
                }
            }
            swung += ours
                .iter()
                .flat_map(|room| &room.openings)
                .filter(|o| o.swing.is_some())
                .count();
        }
    }
    // The village dress hangs leaves, so the hinges were compared and not skipped.
    assert!(swung > 20, "only {swung} swung leaves were compared");
}

#[test]
fn a_hand_plan_gives_doors_a_zero_sill_and_windows_their_own() {
    let mut plan = Floorplan::new("cabins").wall_thicknesses(0.3, 0.15);
    for slot in [
        "facade",
        "structure",
        "trim",
        "sill",
        "reveal",
        "glass",
        "metal",
        "w",
        "f",
        "c",
    ] {
        plan = plan.material(slot, "k");
    }
    let plan = plan.storey(
        StoreyPlan::new("deck", 0, 0.0, 2.8)
            .room(RoomSpec::rect(
                "hall",
                [0.0, -1.2],
                [6.0, 2.4],
                "w",
                "f",
                "c",
            ))
            .room(RoomSpec::rect(
                "bed-1",
                [0.0, 1.2],
                [3.6, 4.0],
                "w",
                "f",
                "c",
            ))
            .door(
                DoorSpec::new("bed-door", [1.2, 1.2])
                    .size(1.0, 2.1)
                    .with_leaf(DoorLeaf::boarded().into_room("bed-1")),
            )
            .window(WindowSpec::new("view", [1.8, 5.2]).dimensions(1.4, 0.8, 1.05)),
    );
    let rooms = plan.furnishing_rooms().expect("builds");
    let bed = rooms.iter().find(|r| r.id == "bed-1").expect("the cabin");
    assert_eq!(bed.kind, RoomKind::Bedroom);
    assert_eq!(bed.group.as_deref(), Some("deck"));
    let door = bed.openings.iter().find(|o| o.door).expect("a door");
    assert!(door.sill.abs() < 1e-12 && (door.head - 2.1).abs() < 1e-9);
    // Into the cabin, half a partition in from the room line, and hung into it.
    assert!(near(door.inward, [0.0, 1.0]) && near(door.at, [1.2, 1.275]));
    assert!(door.swing.is_some_and(|p| p[1] > 1.2));
    let window = bed.openings.iter().find(|o| !o.door).expect("a window");
    assert!((window.sill - 1.05).abs() < 1e-9 && (window.head - 1.85).abs() < 1e-9);
    assert!(near(window.inward, [0.0, -1.0]));
    let hall = rooms.iter().find(|r| r.id == "hall").expect("the hall");
    let door = hall
        .openings
        .iter()
        .find(|o| o.door)
        .expect("the same door");
    assert!(near(door.inward, [0.0, -1.0]) && door.swing.is_none());
    assert!(hall.openings.iter().all(|o| o.door));
    // The cabin's ring is its wall faces: the partition's face is 7.5 cm in.
    let min_z = bed.ring.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    assert!((min_z - 1.275).abs() < 1e-9, "{min_z}");
}
