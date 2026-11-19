//! `ashlar::furnish`: room kinds by id, the hub of a room's outline, where
//! its lamp hangs, and what a furniture item refuses.
#![allow(
    clippy::unwrap_used,
    clippy::many_single_char_names,
    clippy::cast_precision_loss,
    reason = "fixtures built in the test; a generator's bits to a float; ring algebra in its \
              textbook letters"
)]

use ashlar::footprint::ring_contains;
use ashlar::furnish::{FurnitureItem, LAMP_DROP, Mount, RoomKind, hub, lamp_point};
use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{Pose, Room};

#[test]
fn room_kinds_come_from_ids() {
    let table = [
        ("hall", RoomKind::Hall),
        ("living", RoomKind::Living),
        ("kitchen", RoomKind::Kitchen),
        ("bed", RoomKind::Bedroom),
        ("bed-2", RoomKind::Bedroom),
        ("bath", RoomKind::Bath),
        ("wc", RoomKind::Bath),
        ("store", RoomKind::Store),
        ("study", RoomKind::Study),
        ("stair", RoomKind::Stair),
        ("stair-1", RoomKind::Stair),
        ("core", RoomKind::Other),
        ("bedroom", RoomKind::Other),
        ("", RoomKind::Other),
    ];
    for (id, kind) in table {
        assert_eq!(RoomKind::from_id(id), kind, "{id:?}");
        let storeyed = format!("s1-{id}");
        assert_eq!(RoomKind::from_id(&storeyed), kind, "{storeyed:?}");
    }
    // A prefix that is not a storey's is part of the name.
    assert_eq!(RoomKind::from_id("sx-hall"), RoomKind::Other);
    assert_eq!(RoomKind::from_id("s-hall"), RoomKind::Other);
    assert_eq!(RoomKind::default(), RoomKind::Other);
}

/// A small deterministic generator, so the rings are the same every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// One of five room shapes, counter-clockwise, at a random size and offset.
fn ring(rng: &mut Rng, shape: usize) -> Vec<[f64; 2]> {
    let (w, d) = (rng.range(1.2, 9.0), rng.range(1.2, 9.0));
    let (ox, oz) = (rng.range(-20.0, 20.0), rng.range(-20.0, 20.0));
    let a = rng.range(0.25, 0.75);
    let b = rng.range(0.25, 0.75);
    let local: Vec<[f64; 2]> = match shape {
        // A rectangle.
        0 => vec![[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]],
        // An L, its notch at the far corner.
        1 => vec![
            [0.0, 0.0],
            [w, 0.0],
            [w, d * b],
            [w * a, d * b],
            [w * a, d],
            [0.0, d],
        ],
        // A T: a bar along the back and a stem down the middle.
        2 => {
            let (s0, s1) = (w * (0.5 - a * 0.4), w * (0.5 + a * 0.4));
            let neck = d * b;
            vec![
                [s0, 0.0],
                [s1, 0.0],
                [s1, neck],
                [w, neck],
                [w, d],
                [0.0, d],
                [0.0, neck],
                [s0, neck],
            ]
        }
        // A U: two arms and a base.
        3 => {
            let arm = w * a * 0.45;
            let base = d * b * 0.8;
            vec![
                [0.0, 0.0],
                [w, 0.0],
                [w, d],
                [w - arm, d],
                [w - arm, base],
                [arm, base],
                [arm, d],
                [0.0, d],
            ]
        }
        // A rectangle with one corner chamfered off.
        _ => {
            let c = w.min(d) * a * 0.6;
            vec![[0.0, 0.0], [w, 0.0], [w, d - c], [w - c, d], [0.0, d]]
        }
    };
    local.into_iter().map(|[x, z]| [x + ox, z + oz]).collect()
}

fn edge_distance(ring: &[DVec2], p: DVec2) -> f64 {
    (0..ring.len())
        .map(|k| {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        })
        .fold(f64::INFINITY, f64::min)
}

fn centroid(ring: &[DVec2]) -> DVec2 {
    let (mut area, mut sum) = (0.0, DVec2::ZERO);
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        area += a.perp_dot(b);
        sum += (a + b) * a.perp_dot(b);
    }
    sum / (3.0 * area)
}

#[test]
fn the_hub_is_inside_every_ring() {
    let mut rng = Rng(0x0068_7562);
    let mut centroid_inside = 0;
    for k in 0..200 {
        let shape = k % 5;
        let points = ring(&mut rng, shape);
        let poly: Vec<DVec2> = points.iter().copied().map(DVec2::from_array).collect();
        let found = DVec2::from_array(hub(&points));
        let clear = edge_distance(&poly, found);
        assert!(
            ring_contains(&poly, found) && clear > 1e-6,
            "ring {k} (shape {shape}): the hub {found} is not inside {points:?}"
        );
        let middle = centroid(&poly);
        if ring_contains(&poly, middle) {
            centroid_inside += 1;
            assert!(
                clear >= edge_distance(&poly, middle) - 1e-9,
                "ring {k} (shape {shape}): the hub {found} is {clear} from the edges, the \
                 centroid {middle} {}",
                edge_distance(&poly, middle)
            );
        }
    }
    assert!(
        centroid_inside > 100,
        "the comparison ran on {centroid_inside} rings"
    );
    // The middle of a rectangle, and of a square.
    let rect = hub(&[[1.0, 2.0], [5.0, 2.0], [5.0, 5.0], [1.0, 5.0]]);
    assert!(
        (rect[0] - 3.0).abs() < 1e-9 && (rect[1] - 3.5).abs() < 1e-9,
        "{rect:?}"
    );
    // In an L the hub is in the fatter arm: here the 3 m deep arm along x,
    // not the 1 m wide one up z.
    let l = hub(&[
        [0.0, 0.0],
        [6.0, 0.0],
        [6.0, 3.0],
        [1.0, 3.0],
        [1.0, 8.0],
        [0.0, 8.0],
    ]);
    assert!(l[1] < 3.0 && l[0] > 1.0, "{l:?}");
    assert!(
        (l[1] - 1.5).abs() < 0.05,
        "midway across the fat arm: {l:?}"
    );
}

#[test]
fn the_lamp_hangs_under_the_hub() {
    let outline = [
        [0.0, 0.0],
        [5.0, 0.0],
        [5.0, 2.0],
        [2.0, 2.0],
        [2.0, 4.0],
        [0.0, 4.0],
    ];
    let pose = Pose::at([10.0, 3.1, -4.0]).rotated(DQuat::from_rotation_y(0.7));
    let room = Room::new("bed", [5.0, 2.6, 4.0])
        .with_outline(outline)
        .placed(pose);
    let [x, z] = hub(&outline);
    let expected = pose.transform_point(DVec3::new(x, 2.6 - LAMP_DROP, z));
    let lamp = lamp_point(&room);
    assert!(
        lamp.abs_diff_eq(expected, 1e-9),
        "{lamp} against {expected}"
    );
    assert!((LAMP_DROP - 0.55).abs() < 1e-12);
    // A box room hangs its lamp in the middle of its box.
    let boxed = Room::new("hall", [3.0, 2.7, 4.0]).placed(Pose::at([1.0, 0.0, 2.0]));
    assert!(lamp_point(&boxed).abs_diff_eq(DVec3::new(2.5, 2.15, 4.0), 1e-9));
}

#[test]
fn a_furniture_item_validates_by_path() {
    let good = FurnitureItem::new("bed", [1.52, 1.06, 2.06], Mount::Wall);
    good.check("furnish.items[bed]").unwrap();
    let cases: [(fn(&mut FurnitureItem), &str); 9] = [
        (|i| i.size = [1.0, 0.0, 1.0], "size"),
        (|i| i.size = [1.0, f64::NAN, 1.0], "size"),
        (|i| i.count = [2, 1], "count"),
        (|i| i.count = [0, 9], "count"),
        (|i| i.clearance = -0.1, "clearance"),
        (|i| i.weight = f64::INFINITY, "weight"),
        (|i| i.min_area = -1.0, "min_area"),
        (|i| i.id = " ".into(), "id"),
        (|i| i.mount = Mount::OnTop(String::new()), "mount"),
    ];
    for (spoil, field) in cases {
        let mut item = good.clone();
        spoil(&mut item);
        let error = item.check("furnish.items[bed]").expect_err(field);
        assert_eq!(error.path, format!("furnish.items[bed].{field}"), "{error}");
    }
    // Empty kinds is every room but the stair.
    assert!(good.goes_in(RoomKind::Living) && !good.goes_in(RoomKind::Stair));
}
