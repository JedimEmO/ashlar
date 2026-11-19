//! Furnishing by rule, without a kernel: the village houses furnished from a catalogue of
//! plain boxes the sizes of the showcase's household pieces, and what the placer promises.
//! Nothing stands outside its room or across the floor a door, a leaf or a way between doors
//! needs; every door's approach is free; required pieces go in; a candle stands on its host;
//! a rug lies under the table.
#![allow(clippy::cast_precision_loss, reason = "room counts are small")]
#![allow(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "plan geometry in its own letters, and the catalogue's items in one table"
)]

use std::collections::BTreeMap;

use ashlar::furnish::{
    Catalogue, FurnishRoom, Furnished, FurnitureItem, LAMP_DROP, Mount, RoomKind,
};
use ashlar::glam::DVec2;
use ashlar::layout::{HouseSize, furnish_rooms, generate, rooms_of, seeded_house, with_furniture};
use ashlar::{Element, Geometry, Part, Pose, ValidationError, ZoneId};

/// The household catalogue's items, as boxes.
struct Boxes(Vec<FurnitureItem>);

fn item(id: &str, size: [f64; 3], mount: Mount, kinds: &[RoomKind]) -> FurnitureItem {
    FurnitureItem {
        kinds: kinds.to_vec(),
        ..FurnitureItem::new(id, size, mount)
    }
}

impl Boxes {
    fn new() -> Self {
        use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store, Study};
        let mut items = vec![
            FurnitureItem {
                required: true,
                count: [1, 1],
                ..FurnitureItem::new("pendant", [0.40, 0.70, 0.40], Mount::Ceiling)
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                tall: true,
                ..item("bench-pegs", [1.20, 1.75, 0.40], Mount::Wall, &[Hall])
            },
            FurnitureItem {
                clearance: 0.5,
                ..item(
                    "chest",
                    [0.96, 0.49, 0.54],
                    Mount::Wall,
                    &[Hall, Bedroom, Store],
                )
            },
            FurnitureItem {
                count: [0, 2],
                tall: true,
                clearance: 0.6,
                ..item(
                    "bookshelf",
                    [1.42, 2.04, 0.38],
                    Mount::Wall,
                    &[Living, Study],
                )
            },
            FurnitureItem {
                min_area: 11.0,
                clearance: 0.3,
                weight: 2.0,
                ..item(
                    "table-set",
                    [1.92, 0.78, 1.60],
                    Mount::Centre,
                    &[Kitchen, Living],
                )
            },
            FurnitureItem {
                min_area: 6.0,
                flat: true,
                ..item(
                    "rug",
                    [1.80, 0.013, 1.20],
                    Mount::Centre,
                    &[Living, Bedroom, Hall],
                )
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                min_area: 12.0,
                to_ceiling: true,
                clearance: 0.4,
                ..item("hearth", [1.72, 2.68, 0.70], Mount::Wall, &[Living])
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                to_ceiling: true,
                clearance: 0.4,
                ..item("range", [1.40, 2.68, 0.67], Mount::Wall, &[Kitchen])
            },
            FurnitureItem {
                tall: true,
                clearance: 0.4,
                ..item("dresser", [1.40, 2.00, 0.51], Mount::Wall, &[Kitchen])
            },
            FurnitureItem {
                clearance: 0.4,
                ..item("worktable", [1.20, 0.95, 0.70], Mount::Wall, &[Kitchen])
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                clearance: 0.6,
                ..item("bed", [1.52, 1.06, 2.06], Mount::Wall, &[Bedroom])
            },
            FurnitureItem {
                tall: true,
                min_area: 9.0,
                clearance: 0.5,
                ..item("wardrobe", [1.10, 2.00, 0.60], Mount::Wall, &[Bedroom])
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                clearance: 0.3,
                ..item("washstand", [0.80, 0.85, 0.50], Mount::Wall, &[Bath])
            },
            FurnitureItem {
                min_area: 4.0,
                weight: 2.0,
                ..item("tub", [1.60, 0.60, 0.75], Mount::Corner, &[Bath])
            },
            FurnitureItem {
                count: [0, 3],
                ..item(
                    "barrels",
                    [0.60, 0.90, 0.60],
                    Mount::Corner,
                    &[Store, Kitchen],
                )
            },
            FurnitureItem {
                required: true,
                count: [1, 3],
                weight: 2.0,
                ..item("crates", [0.80, 0.70, 0.60], Mount::Wall, &[Store])
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                clearance: 0.3,
                ..item("desk", [1.10, 0.76, 0.60], Mount::Wall, &[Study])
            },
        ];
        for host in ["chest", "dresser", "washstand", "desk"] {
            items.push(FurnitureItem {
                weight: 1.5,
                ..FurnitureItem::new(
                    format!("candle-on-{host}"),
                    [0.12, 0.30, 0.12],
                    Mount::OnTop(host.into()),
                )
            });
        }
        Self(items)
    }

    fn size(&self, id: &str) -> [f64; 3] {
        self.0.iter().find(|i| i.id == id).expect("an item").size
    }
}

impl Catalogue for Boxes {
    fn items(&self) -> &[FurnitureItem] {
        &self.0
    }

    fn part(&self, item: &str, part_id: &str, room: &FurnishRoom) -> Result<Part, ValidationError> {
        let found = self
            .0
            .iter()
            .find(|i| i.id == item)
            .expect("the item is ours");
        let [w, mut h, d] = found.size;
        if found.to_ceiling {
            h = room.height - 0.025;
        }
        let geometry = if found.mount == Mount::Ceiling {
            Geometry::cuboid([w, h, d]).placed(Pose::at([-w * 0.5, LAMP_DROP - h, -d * 0.5]))
        } else {
            Geometry::cuboid([w, h, d]).placed(Pose::at([-w * 0.5, 0.0, 0.0]))
        };
        Part::builder(part_id)
            .element(
                Element::new("body", geometry, "furniture")
                    .zone(ZoneId::Room(room.id.clone()))
                    .interior(),
            )
            .build()
    }
}

/// Every size at seeds `0..48`, generated, its rooms and its furnishing.
fn furnished() -> Vec<(String, Vec<FurnishRoom>, Furnished)> {
    let catalogue = Boxes::new();
    let mut out = Vec::new();
    for size in HouseSize::ALL {
        for seed in 0..48 {
            let generated = generate(&seeded_house(size, seed)).expect("generates");
            let rooms = rooms_of(&generated);
            let furnished =
                furnish_rooms(&rooms, &catalogue, "furniture:", seed).expect("furnishes");
            out.push((format!("{size:?} seed {seed}"), rooms, furnished));
        }
    }
    out
}

/// A quad's corners as vectors.
fn quad(corners: &[[f64; 2]; 4]) -> [DVec2; 4] {
    corners.map(DVec2::from_array)
}

/// Whether two convex quads share area.
fn overlap(a: &[DVec2; 4], b: &[DVec2; 4]) -> bool {
    let axes = |q: &[DVec2; 4]| -> Vec<DVec2> {
        (0..4)
            .map(|k| {
                let e = q[(k + 1) % 4] - q[k];
                DVec2::new(-e.y, e.x).normalize()
            })
            .collect()
    };
    for axis in axes(a).into_iter().chain(axes(b)) {
        let span = |q: &[DVec2; 4]| {
            q.iter()
                .map(|p| p.dot(axis))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                    (lo.min(d), hi.max(d))
                })
        };
        let (x, y) = (span(a), span(b));
        if x.1 <= y.0 + 1e-6 || y.1 <= x.0 + 1e-6 {
            return false;
        }
    }
    true
}

/// Whether `p` is inside the ring, or on it.
fn inside(ring: &[DVec2], p: DVec2) -> bool {
    let n = ring.len();
    let mut winding = false;
    for k in 0..n {
        let (a, b) = (ring[k], ring[(k + 1) % n]);
        let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
        if p.distance(a + (b - a) * t) < 1e-6 {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            winding = !winding;
        }
    }
    winding
}

/// Distance from `p` to a convex quad, zero inside.
fn distance(q: &[DVec2; 4], p: DVec2) -> f64 {
    if inside(q, p) {
        return 0.0;
    }
    (0..4)
        .map(|k| {
            let (a, b) = (q[k], q[(k + 1) % 4]);
            let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The square each leaf swings through: from its hinge along the wall toward the door's
/// middle, and into the room, `width + 0.1` each way.
fn swings(room: &FurnishRoom) -> Vec<[DVec2; 4]> {
    room.openings
        .iter()
        .filter_map(|o| {
            let hinge = DVec2::from_array(o.swing?);
            let toward = (DVec2::from_array(o.at) - hinge).normalize();
            let inward = DVec2::from_array(o.inward);
            let side = o.width + 0.10;
            Some([
                hinge,
                hinge + toward * side,
                hinge + toward * side + inward * side,
                hinge + inward * side,
            ])
        })
        .collect()
}

/// A rectangle `half_across` either side of `at` along the wall and `deep` into the room.
fn in_front(at: DVec2, inward: DVec2, half_across: f64, deep: f64) -> [DVec2; 4] {
    let along = DVec2::new(inward.y, -inward.x);
    [
        at - along * half_across,
        at + along * half_across,
        at + along * half_across + inward * deep,
        at - along * half_across + inward * deep,
    ]
}

/// The floor in front of each door, `width + 0.1` across and 1.0 m deep, and a 0.9 m band
/// between every two doors' approach points, 0.9 m in: what a person needs to walk through.
fn door_ways(room: &FurnishRoom) -> Vec<[DVec2; 4]> {
    let doors: Vec<_> = room.openings.iter().filter(|o| o.door).collect();
    let mut ways: Vec<[DVec2; 4]> = doors
        .iter()
        .map(|d| {
            in_front(
                DVec2::from_array(d.at),
                DVec2::from_array(d.inward),
                d.width * 0.5 + 0.05,
                1.0,
            )
        })
        .collect();
    let approaches: Vec<DVec2> = doors
        .iter()
        .map(|d| DVec2::from_array(d.at) + DVec2::from_array(d.inward) * 0.9)
        .collect();
    for (k, a) in approaches.iter().enumerate() {
        for b in &approaches[k + 1..] {
            let length = a.distance(*b);
            if length > 1e-6 {
                let side = (*b - *a).perp() / length * 0.45;
                ways.push([*a - side, *b - side, *b + side, *a + side]);
            }
        }
    }
    ways
}

/// What each window's stool and curtains take of the room, with the window's sill: the
/// stool stands 0.14 m in and the curtain rod reaches 0.13 m past each jamb.
fn window_dress(room: &FurnishRoom) -> Vec<([DVec2; 4], f64)> {
    room.openings
        .iter()
        .filter(|o| !o.door)
        .map(|w| {
            let front = in_front(
                DVec2::from_array(w.at),
                DVec2::from_array(w.inward),
                w.width * 0.5 + 0.13,
                0.14,
            );
            (front, w.sill)
        })
        .collect()
}

/// How high a placed item reaches over its floor.
fn height(catalogue: &Boxes, item: &str, room: &FurnishRoom) -> f64 {
    let found = catalogue.0.iter().find(|i| i.id == item).expect("an item");
    if found.to_ceiling {
        room.height
    } else {
        found.size[1]
    }
}

/// Whether the placed item stands on the floor in the room's plan: not hung, not on another.
fn on_floor(catalogue: &Boxes, item: &str) -> bool {
    !matches!(
        catalogue.0.iter().find(|i| i.id == item).map(|i| &i.mount),
        Some(Mount::Ceiling | Mount::OnTop(_))
    )
}

#[test]
fn no_footprint_crosses_a_wall_a_swing_or_a_corridor() {
    let catalogue = Boxes::new();
    let mut checked = 0;
    let mut by_windows = 0;
    for (house, rooms, furnished) in furnished() {
        for (room, done) in rooms.iter().zip(&furnished.rooms) {
            let ring: Vec<DVec2> = room.ring.iter().copied().map(DVec2::from_array).collect();
            let swings = swings(room);
            let ways = door_ways(room);
            let dress = window_dress(room);
            for placed in done.placed.iter().filter(|p| on_floor(&catalogue, &p.item)) {
                let footprint = quad(&placed.footprint);
                let flat = placed.item == "rug";
                assert!(
                    footprint.iter().all(|c| inside(&ring, *c))
                        && !ring.iter().any(|v| {
                            let middle = footprint.iter().copied().sum::<DVec2>() / 4.0;
                            let shrunk = footprint.map(|c| middle + (c - middle) * 0.999);
                            inside(&shrunk, *v) && !footprint.iter().any(|c| c.distance(*v) < 1e-6)
                        }),
                    "{house}: {} in {} stands outside its walls at {:?}",
                    placed.item,
                    room.id,
                    placed.footprint
                );
                assert!(
                    !swings.iter().any(|s| overlap(s, &footprint)),
                    "{house}: {} in {} stands where a leaf swings",
                    placed.item,
                    room.id
                );
                if !flat {
                    assert!(
                        !done.keep_out.iter().any(|k| overlap(&quad(k), &footprint)),
                        "{house}: {} in {} stands in what the placer kept clear",
                        placed.item,
                        room.id
                    );
                    assert!(
                        !ways.iter().any(|w| overlap(w, &footprint)),
                        "{house}: {} in {} stands in a door's way",
                        placed.item,
                        room.id
                    );
                    let reach = height(&catalogue, &placed.item, room);
                    for (front, sill) in &dress {
                        let clash = reach > *sill && overlap(front, &footprint);
                        assert!(
                            !clash,
                            "{house}: {} in {}, {reach:.2} m high, stands through the stool or \
                             curtains of a window with its sill at {sill:.2} m",
                            placed.item, room.id
                        );
                        if overlap(front, &footprint) {
                            by_windows += 1;
                        }
                    }
                }
                checked += 1;
            }
        }
    }
    println!("{checked} pieces checked, {by_windows} low ones under a window");
    assert!(checked > 1000, "only {checked} pieces were placed");
}

#[test]
fn every_approach_point_is_free_floor() {
    let catalogue = Boxes::new();
    for (house, _, furnished) in furnished() {
        for room in &furnished.rooms {
            for approach in &room.approach {
                let p = DVec2::new(approach[0], approach[2]);
                for placed in room
                    .placed
                    .iter()
                    .filter(|p| on_floor(&catalogue, &p.item) && p.item != "rug")
                {
                    let gap = distance(&quad(&placed.footprint), p);
                    assert!(
                        gap >= 0.30,
                        "{house}: {} in {} is {gap:.3} m from the approach at {p}",
                        placed.item,
                        room.id
                    );
                }
            }
        }
    }
}

#[test]
fn required_items_go_in_when_the_room_is_big_enough() {
    let mut rooms = 0;
    let mut short: BTreeMap<String, usize> = BTreeMap::new();
    let mut short_rooms = 0;
    for (house, _, furnished) in furnished() {
        for room in &furnished.rooms {
            rooms += 1;
            if !room.missing.is_empty() {
                short_rooms += 1;
                println!("{house}: {} lacks {:?}", room.id, room.missing);
            }
            for item in &room.missing {
                *short.entry(item.clone()).or_default() += 1;
            }
        }
    }
    println!("{short_rooms} of {rooms} rooms lack a required piece: {short:?}");
    assert!(
        short_rooms * 20 <= rooms,
        "{short_rooms} of {rooms} rooms lack a required piece: {short:?}"
    );
    // The four houses the showcase's village draws lack nothing.
    let catalogue = Boxes::new();
    for (size, seed) in [
        (HouseSize::Farmhouse, 1),
        (HouseSize::LHouse, 5),
        (HouseSize::Cottage, 2),
        (HouseSize::Corner, 6),
    ] {
        let generated = generate(&seeded_house(size, seed)).expect("generates");
        let furnished =
            furnish_rooms(&rooms_of(&generated), &catalogue, "f:", seed).expect("furnishes");
        for room in &furnished.rooms {
            assert!(
                room.missing.is_empty(),
                "{size:?} seed {seed}: {} lacks {:?}",
                room.id,
                room.missing
            );
        }
    }
}

#[test]
fn on_top_items_rest_on_their_hosts() {
    let catalogue = Boxes::new();
    let mut candles = 0;
    for (house, _, furnished) in furnished() {
        for room in &furnished.rooms {
            for candle in room
                .placed
                .iter()
                .filter(|p| p.item.starts_with("candle-on-"))
            {
                let host_id = &candle.item["candle-on-".len()..];
                let rests = room
                    .placed
                    .iter()
                    .filter(|h| h.item == host_id)
                    .any(|host| {
                        let top = host.pose.translation.y + catalogue.size(host_id)[1];
                        let footprint = quad(&host.footprint);
                        (candle.pose.translation.y - top).abs() < 1e-9
                            && candle
                                .footprint
                                .iter()
                                .all(|c| distance(&footprint, DVec2::from_array(*c)) < 1e-9)
                    });
                assert!(
                    rests,
                    "{house}: {} in {} rests on no {host_id}",
                    candle.item, room.id
                );
                candles += 1;
            }
        }
    }
    println!("{candles} candles");
    assert!(candles > 50, "only {candles} candles were placed");
}

#[test]
fn a_rug_lies_under_the_table_and_off_the_swing() {
    let mut both = 0;
    for (house, rooms, furnished) in furnished() {
        for (room, done) in rooms.iter().zip(&furnished.rooms) {
            let middle = |p: &ashlar::furnish::Placed| {
                quad(&p.footprint).iter().copied().sum::<DVec2>() / 4.0
            };
            let rugs: Vec<_> = done.placed.iter().filter(|p| p.item == "rug").collect();
            let swings = swings(room);
            for rug in &rugs {
                assert!(
                    !swings.iter().any(|s| overlap(s, &quad(&rug.footprint))),
                    "{house}: the rug in {} lies where a leaf swings",
                    room.id
                );
            }
            if let (Some(table), Some(rug)) = (
                done.placed.iter().find(|p| p.item == "table-set"),
                rugs.first(),
            ) {
                assert!(
                    middle(table).distance(middle(rug)) < 1e-9,
                    "{house}: the rug in {} is not under its table",
                    room.id
                );
                both += 1;
            }
        }
    }
    println!("{both} rooms with a rug under a table");
    assert!(both > 20, "only {both} rooms have a rug under a table");
}

#[test]
fn furnishing_is_deterministic() {
    let catalogue = Boxes::new();
    for size in HouseSize::ALL {
        for seed in [0, 9, 33] {
            let run = || {
                let mut spec = seeded_house(size, seed);
                spec.materials
                    .insert("furniture".into(), "library:wood-floor".into());
                let generated = generate(&spec).expect("generates");
                let furnished = furnish_rooms(&rooms_of(&generated), &catalogue, "f:", seed)
                    .expect("furnishes");
                let building = with_furniture(generated.building.clone(), &furnished)
                    .expect("the furniture joins the building");
                (
                    furnished.rooms,
                    ron::to_string(building.recipe()).expect("serialises"),
                )
            };
            assert_eq!(run(), run(), "{size:?} seed {seed}");
        }
    }
}
