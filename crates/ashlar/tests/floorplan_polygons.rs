//! `Floorplan` over polygon rooms, checked on the compiled recipe without a
//! kernel: which walls are mitred, what is refused, the runs a plan
//! decomposes into, and how a non-convex floor collides.
#![allow(
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::cast_precision_loss,
    reason = "a hull foot picked by its exact height, plan geometry in p q r, and vertex averages"
)]

use ashlar::floorplan::{WallRun, wall_runs};
use ashlar::glam::DVec2;
use ashlar::*;

fn room(id: &str, polygon: &[[f64; 2]]) -> RoomSpec {
    RoomSpec::polygon(id, polygon.iter().copied(), "plaster", "floor", "ceiling")
}

fn rect(id: &str, min: [f64; 2], size: [f64; 2]) -> RoomSpec {
    RoomSpec::rect(id, min, size, "plaster", "floor", "ceiling")
}

fn floorplan(storeys: impl IntoIterator<Item = StoreyPlan>) -> Floorplan {
    let mut plan = Floorplan::new("fp").wall_thicknesses(0.28, 0.14);
    for slot in [
        "facade",
        "structure",
        "trim",
        "sill",
        "reveal",
        "glass",
        "plaster",
        "floor",
        "ceiling",
    ] {
        plan = plan.material(slot, format!("test:{slot}"));
    }
    for storey in storeys {
        plan = plan.storey(storey);
    }
    plan
}

fn ground(rooms: impl IntoIterator<Item = RoomSpec>) -> StoreyPlan {
    let mut storey = StoreyPlan::new("g", 0, 0.0, 2.8);
    for room in rooms {
        storey = storey.room(room);
    }
    storey
}

fn part<'a>(building: &'a Building, id: &str) -> &'a Part {
    building
        .recipe()
        .parts
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("no part {id}"))
}

fn element<'a>(part: &'a Part, id: &str) -> &'a Element {
    part.elements
        .iter()
        .find(|e| e.id == id)
        .unwrap_or_else(|| panic!("no element {id} in {}", part.id))
}

/// The plan of a prism stood as a hull of its corners: the corners at its
/// foot, in the order given.
fn profile(element: &Element) -> Vec<[f64; 2]> {
    match &element.geometry.shape {
        Shape::Hull { points } => {
            let foot = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
            points
                .iter()
                .filter(|p| p[1] == foot)
                .map(|p| [p[0], p[2]])
                .collect()
        }
        other => panic!("{} is not a hull: {other:?}", element.id),
    }
}

fn area(ring: &[[f64; 2]]) -> f64 {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let ([ax, az], [bx, bz]) = (ring[i], ring[(i + 1) % n]);
            ax * bz - bx * az
        })
        .sum::<f64>()
        * 0.5
}

fn is_wall_body(id: &str) -> bool {
    ["shell", "pier_", "lintel_", "sill_wall_", "collar_"]
        .iter()
        .any(|prefix| id.starts_with(prefix))
}

#[test]
fn rectangular_plans_keep_their_boxes() {
    let storey = ground([
        rect("a", [0.0, 0.0], [4.0, 3.0]),
        rect("b", [4.0, 0.0], [3.0, 3.0]),
    ])
    .door(DoorSpec::new("front", [2.0, 0.0]))
    .door(DoorSpec::new("through", [4.0, 1.5]).size(0.9, 2.1))
    .window(WindowSpec::new("east", [7.0, 1.5]));
    let building = floorplan([storey]).build().expect("plan builds");
    let mut bodies = 0;
    for part in &building.recipe().parts {
        let walls = part.id.starts_with("fp:wall_") || part.id.starts_with("fp:slab_apron_");
        for element in part
            .elements
            .iter()
            .filter(|e| walls && (is_wall_body(&e.id) || e.id.starts_with("apron_")))
        {
            bodies += 1;
            let boxed = match &element.geometry.shape {
                Shape::Cuboid { .. } => true,
                Shape::Difference { solid, cutters } => {
                    matches!(solid.shape, Shape::Cuboid { .. })
                        && cutters
                            .iter()
                            .all(|c| matches!(c.shape, Shape::Cuboid { .. }))
                }
                _ => false,
            };
            assert!(
                boxed,
                "{}.{} is not a box: {:?}",
                part.id, element.id, element.geometry.shape
            );
        }
    }
    assert!(bodies > 12, "only {bodies} wall pieces looked at");
    assert!(building.rooms().iter().all(|r| r.outline.is_empty()));
}

#[test]
fn a_chamfered_room_gets_mitred_walls_and_an_outline() {
    let pentagon = [[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [7.0, 8.0], [0.0, 8.0]];
    let chamfer_mid = [8.5, 6.5];
    let storey = ground([room("hall", &pentagon)]).window(WindowSpec::new("bay", chamfer_mid));
    let building = floorplan([storey])
        .build()
        .expect("a chamfered room builds");

    // Runs in polygon order: the chamfer is wall 2, its neighbours 1 and 3.
    let chamfer = part(&building, "fp:wall_g_2");
    for id in ["pier_0", "pier_end"] {
        assert_eq!(
            profile(element(chamfer, id)).len(),
            4,
            "{id} is a trapezoid"
        );
    }
    // A 135 degree corner turns 45, so each far face meets its neighbour's
    // 0.28 tan(22.5) short of the room line's corner.
    let overhang = 0.28 * 22.5_f64.to_radians().tan();
    let start = profile(element(chamfer, "pier_0"));
    assert!(
        start
            .iter()
            .any(|&[x, z]| (x + overhang).abs() < 1e-9 && (z + 0.28).abs() < 1e-9),
        "chamfer far face starts at -{overhang}: {start:?}"
    );
    let before = profile(element(part(&building, "fp:wall_g_1"), "shell"));
    assert!(
        before
            .iter()
            .any(|&[x, z]| (x - (5.0 + overhang)).abs() < 1e-9 && (z + 0.28).abs() < 1e-9),
        "the wall before it ends {overhang} past its 5 m: {before:?}"
    );
    profile(element(part(&building, "fp:wall_g_3"), "shell"));
    assert!(
        matches!(
            element(part(&building, "fp:wall_g_0"), "shell")
                .geometry
                .shape,
            Shape::Cuboid { .. }
        ),
        "the wall between two right angles stays a box"
    );
    assert_eq!(element(chamfer, "pier_0").collision, Collision::Hull);

    let hall = &building.rooms()[0];
    assert_eq!(hall.outline, pentagon.to_vec());
    assert_eq!(hall.size, [10.0, 2.8, 8.0]);
    assert!(
        !hall.contains([9.5, 1.0, 7.5].into()),
        "the cut-off corner is outside"
    );
    assert!(hall.contains([5.0, 1.0, 7.5].into()));
}

#[test]
fn odd_angles_are_refused() {
    // Three rooms round (5, 5): partitions up, down, and off at 60 degrees
    // to the one going up.
    let s = 5.0 / 60_f64.to_radians().tan();
    let p = [10.0, 5.0 + s];
    let plan = ground([
        room(
            "west",
            &[[0.0, 0.0], [5.0, 0.0], [5.0, 5.0], [5.0, 10.0], [0.0, 10.0]],
        ),
        room("north", &[[5.0, 5.0], p, [10.0, 10.0], [5.0, 10.0]]),
        room("south", &[[5.0, 0.0], [10.0, 0.0], p, [5.0, 5.0]]),
    ]);
    let error = floorplan([plan])
        .build()
        .expect_err("partitions at 60 degrees");
    // Found first from the west room's partition going down, which the slanted
    // one leaves at 120 degrees.
    assert_eq!(error.path, "storeys[g].rooms[west]");
    assert!(
        error
            .reason
            .contains("right angles; two meet at 120.0 degrees at [5.000, 5.000]"),
        "{}",
        error.reason
    );

    // A wedge whose corner at the origin is 50 degrees.
    let wedge = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 6.0],
        [6.0 / 50_f64.to_radians().tan(), 6.0],
    ];
    let error = floorplan([ground([room("wedge", &wedge)])])
        .build()
        .expect_err("a 50 degree corner");
    assert_eq!(error.path, "storeys[g].rooms[wedge]");
    assert!(
        error.reason.contains("exterior corner of 50.0 degrees"),
        "{}",
        error.reason
    );

    // A partition leaving the south wall at 15 degrees.
    let rise = 8.0 * 15_f64.to_radians().tan();
    let plan = ground([
        room(
            "big",
            &[
                [0.0, 0.0],
                [2.0, 0.0],
                [10.0, rise],
                [10.0, 6.0],
                [0.0, 6.0],
            ],
        ),
        room("thin", &[[2.0, 0.0], [10.0, 0.0], [10.0, rise]]),
    ]);
    let error = floorplan([plan])
        .build()
        .expect_err("a partition at 15 degrees");
    assert_eq!(error.path, "storeys[g].rooms[big]");
    assert!(
        error
            .reason
            .contains("meets an exterior wall at 15.0 degrees at [2.000, 0.000]"),
        "{}",
        error.reason
    );
}

#[test]
fn polygon_rooms_that_overlap_are_refused() {
    let a = [[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [2.0, 4.0], [0.0, 3.0]];
    let b = [[4.0, 0.0], [8.0, 0.0], [8.0, 3.0], [6.0, 4.0], [4.0, 3.0]];
    let building = floorplan([ground([room("a", &a), room("b", &b)])])
        .build()
        .expect("two pentagons sharing a side build");
    let partitions = building
        .recipe()
        .parts
        .iter()
        .filter(|p| p.id.starts_with("fp:wall_"))
        .filter(|p| {
            element(p, "shell")
                .face_slots
                .as_ref()
                .and_then(|f| f.back.as_deref())
                == Some("plaster")
        })
        .count();
    assert_eq!(partitions, 1, "the shared side is one partition");

    // Moved a thirtieth of a metre west, `b` takes 0.1 m² of `a`.
    let shift = 1.0 / 30.0;
    let moved: Vec<[f64; 2]> = b.iter().map(|&[x, z]| [x - shift, z]).collect();
    let error = floorplan([ground([room("a", &a), room("b", &moved)])])
        .build()
        .expect_err("overlapping pentagons");
    assert_eq!(error.path, "storeys[g].rooms[b]");
    assert!(
        error.reason.contains("overlaps room \"a\""),
        "{}",
        error.reason
    );
}

#[test]
fn a_cutout_needs_a_rectangular_room() {
    let pentagon = [[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [3.0, 6.0], [0.0, 4.0]];
    let storey =
        ground([room("hall", &pentagon)]).cutout(Cutout::rect("well", [1.0, 1.0], [1.0, 1.0]));
    let error = floorplan([storey])
        .build()
        .expect_err("a cutout in a pentagon");
    assert_eq!(error.path, "storeys[g].cutouts[well]");
    assert!(
        error.reason.contains("rectangular room"),
        "{}",
        error.reason
    );

    // The ceiling under a cutout is pierced too, so the room below it must
    // be a rectangle as well.
    let upper = StoreyPlan::new("u", 1, 3.0, 2.8)
        .room(rect("loft", [0.0, 0.0], [6.0, 4.0]))
        .cutout(Cutout::rect("well", [1.0, 1.0], [1.0, 1.0]));
    let lower = ground([room("hall", &pentagon)]);
    let error = floorplan([lower, upper])
        .build()
        .expect_err("a cutout over a pentagon");
    assert_eq!(error.path, "storeys[u].cutouts[well]");
    assert!(error.reason.contains("\"hall\""), "{}", error.reason);
}

#[test]
fn wall_runs_split_at_every_junction() {
    let rooms = [
        rect("a", [0.0, 0.0], [4.0, 3.0]),
        rect("b", [4.0, 0.0], [4.0, 3.0]),
        rect("c", [0.0, 3.0], [8.0, 3.0]),
    ];
    let run = |a: [f64; 2], b: [f64; 2], front: &str, back: Option<&str>| WallRun {
        a,
        b,
        front: front.into(),
        back: back.map(Into::into),
    };
    let expected = vec![
        run([0.0, 0.0], [4.0, 0.0], "a", None),
        run([4.0, 0.0], [4.0, 3.0], "a", Some("b")),
        run([4.0, 3.0], [0.0, 3.0], "a", Some("c")),
        run([0.0, 3.0], [0.0, 0.0], "a", None),
        run([4.0, 0.0], [8.0, 0.0], "b", None),
        run([8.0, 0.0], [8.0, 3.0], "b", None),
        run([8.0, 3.0], [4.0, 3.0], "b", Some("c")),
        run([8.0, 3.0], [8.0, 6.0], "c", None),
        run([8.0, 6.0], [0.0, 6.0], "c", None),
        run([0.0, 6.0], [0.0, 3.0], "c", None),
    ];
    assert_eq!(wall_runs(&rooms).expect("runs"), expected);

    // The runs are the walls the plan builds, one part each, in this order.
    let building = floorplan([ground(rooms.clone())]).build().expect("builds");
    let walls = building
        .recipe()
        .parts
        .iter()
        .filter(|p| p.id.starts_with("fp:wall_"))
        .count();
    assert_eq!(walls, expected.len());

    let bad = [
        rect("a", [0.0, 0.0], [4.0, 3.0]),
        rect("b", [3.0, 0.0], [4.0, 3.0]),
    ];
    assert_eq!(wall_runs(&bad).expect_err("overlap").path, "rooms[b]");
}

#[test]
fn non_convex_floors_collide_as_convex_pieces() {
    let l = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
    ];
    let building = floorplan([ground([room("ell", &l)])])
        .build()
        .expect("an L builds");
    let floor = part(&building, "fp:floor_g_ell");
    assert_eq!(element(floor, "floor_slab").collision, Collision::None);
    let pieces: Vec<&Element> = floor
        .elements
        .iter()
        .filter(|e| e.id.starts_with("floor_col_"))
        .collect();
    assert!((2..=3).contains(&pieces.len()), "{} pieces", pieces.len());
    let mut total = 0.0;
    for piece in &pieces {
        assert_eq!(piece.collision, Collision::Hull);
        let ring = &profile(piece);
        let a = area(ring);
        assert!(a > 0.0, "{} winds counter-clockwise", piece.id);
        total += a;
        let n = ring.len();
        for i in 0..n {
            let p = DVec2::from_array(ring[i]);
            let q = DVec2::from_array(ring[(i + 1) % n]);
            let r = DVec2::from_array(ring[(i + 2) % n]);
            assert!((q - p).perp_dot(r - q) >= -1e-12, "{} is convex", piece.id);
        }
        let centre = ring
            .iter()
            .fold(DVec2::ZERO, |s, &v| s + DVec2::from_array(v))
            / n as f64;
        assert!(
            !(centre.x > 4.0 && centre.y > 4.0),
            "{} is in the notch",
            piece.id
        );
        let [lo, hi] = piece.geometry.bounds().expect("bounds");
        assert!(
            (lo.y + 0.2).abs() < 1e-9 && (hi.y + 0.01).abs() < 1e-9,
            "a centimetre under the floor"
        );
    }
    assert!(
        (total - 64.0).abs() < 1e-9,
        "pieces cover {total} m², the L is 64"
    );

    // A convex polygon keeps its slab as a hull.
    let pentagon = [[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [7.0, 8.0], [0.0, 8.0]];
    let building = floorplan([ground([room("hall", &pentagon)])])
        .build()
        .expect("builds");
    let floor = part(&building, "fp:floor_g_hall");
    assert_eq!(element(floor, "floor_slab").collision, Collision::Hull);
    assert!(
        floor
            .elements
            .iter()
            .all(|e| !e.id.starts_with("floor_col_"))
    );
}
