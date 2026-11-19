//! The hall of a two-storey village house is a room you stand in, not a strip between the
//! street wall and the stair: the core is put at least 3 m back from the street wall where it
//! fits there, and a cut that leaves the entrance on its own side is tried first where that
//! side is 2.4 m across and no more than 2.2 times as long as it is wide.
#![allow(clippy::cast_precision_loss, reason = "seed and room counts are small")]

use std::fmt::Write as _;

use ashlar::layout::{GeneratedBuilding, HouseSize, generate, seeded_house};

/// Least width across a hall's bounding box, in metres.
const HALL_ACROSS: f64 = 2.4;
/// Most a hall's bounding box may be longer than it is wide.
const HALL_ASPECT: f64 = 2.2;
/// The two-storey sizes.
const SIZES: [HouseSize; 3] = [HouseSize::Farmhouse, HouseSize::LHouse, HouseSize::Corner];

/// The entrance room's width across and its aspect, from its room line's bounds.
fn hall(generated: &GeneratedBuilding) -> (f64, f64) {
    let hall = generated
        .report
        .rooms
        .iter()
        .find(|r| r.storey == 0 && r.id == "s0-hall")
        .expect("the ground storey has a hall");
    let (lo, hi) = hall
        .ring
        .iter()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        });
    let (w, d) = (hi[0] - lo[0], hi[1] - lo[1]);
    (w.min(d), w.max(d) / w.min(d))
}

fn is_a_room((across, aspect): (f64, f64)) -> bool {
    across >= HALL_ACROSS - 1e-9 && aspect <= HALL_ASPECT + 1e-9
}

#[test]
fn two_storey_halls_are_rooms() {
    let (mut halls, mut rooms) = (0, 0);
    for size in SIZES {
        for seed in 0..48 {
            let generated = generate(&seeded_house(size, seed)).unwrap_or_else(|e| {
                panic!(
                    "{size:?} seed {seed} is refused at {}: {}",
                    e.path, e.reason
                )
            });
            let (across, aspect) = hall(&generated);
            halls += 1;
            rooms += usize::from(is_a_room((across, aspect)));
            if !is_a_room((across, aspect)) {
                println!("{size:?} seed {seed}: hall {across:.2} m across, aspect {aspect:.2}");
            }
        }
    }
    println!("{rooms} of {halls} halls are rooms");
    assert!(
        rooms * 100 >= halls * 85,
        "only {rooms} of {halls} halls are {HALL_ACROSS} m across with an aspect of at most \
         {HALL_ASPECT}"
    );
    // The slice's two-storey houses.
    for (size, seed) in [
        (HouseSize::Farmhouse, 1),
        (HouseSize::LHouse, 5),
        (HouseSize::Corner, 6),
    ] {
        let generated = generate(&seeded_house(size, seed)).expect("generates");
        let (across, aspect) = hall(&generated);
        assert!(
            is_a_room((across, aspect)),
            "{size:?} seed {seed}: the hall is {across:.2} m across with an aspect of {aspect:.2}"
        );
    }
}

/// The stair core's sides lie on the room line's own coordinates where they meet it: two rooms
/// of one storey never stand a rounding apart. A core flush with the far end of a wall once had
/// its far side at `(end - width) + width`, an ulp off the room line beside it, and the wall
/// and apron along it fought the plinth's and the neighbour's for depth.
#[test]
fn rooms_of_a_storey_share_their_coordinates_exactly() {
    let mut wrong = String::new();
    for size in SIZES {
        for seed in 0..48 {
            let generated = generate(&seeded_house(size, seed)).expect("generates");
            let rooms = &generated.report.rooms;
            for axis in 0..2 {
                let mut keys: Vec<(u32, f64)> = rooms
                    .iter()
                    .flat_map(|r| r.ring.iter().map(move |p| (r.storey, p[axis])))
                    .collect();
                keys.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
                keys.dedup();
                for pair in keys.windows(2) {
                    let ((s, a), (t, b)) = (pair[0], pair[1]);
                    if s == t && (b - a).abs() < 1e-6 {
                        let _ = writeln!(
                            wrong,
                            "{size:?} seed {seed} storey {s}: {a:?} and {b:?} on axis {axis}"
                        );
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
