//! `Floorplan`: what it refuses, and where it puts cornices and floor
//! collision, checked on the compiled recipe without a kernel.

use ashlar::*;

const PARTITION: f64 = 0.14;

fn room(id: &str, min: [f64; 2], size: [f64; 2]) -> RoomSpec {
    RoomSpec::rect(id, min, size, "plaster", "floor", "ceiling")
}

fn floorplan(storeys: impl IntoIterator<Item = StoreyPlan>) -> Floorplan {
    let mut plan = Floorplan::new("fp").wall_thicknesses(0.28, PARTITION);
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

/// Two rooms side by side, `a` on `x 0..4` and `b` on `x 4..7`, both `z 0..3`.
fn pair(id: &str, index: i32, elevation: f64) -> StoreyPlan {
    StoreyPlan::new(id, index, elevation, 2.8)
        .room(room(&format!("{id}a"), [0.0, 0.0], [4.0, 3.0]))
        .room(room(&format!("{id}b"), [4.0, 0.0], [3.0, 3.0]))
}

fn refusal(plan: Floorplan) -> ValidationError {
    plan.build().expect_err("floorplan must be refused")
}

fn part<'a>(building: &'a Building, id: &str) -> &'a Part {
    building
        .recipe()
        .parts
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("no part {id}"))
}

fn find<'a>(part: &'a Part, id: &str) -> Option<&'a Element> {
    part.elements.iter().find(|e| e.id == id)
}

fn sweep_path(element: &Element) -> &[[f64; 3]] {
    match &element.geometry.shape {
        Shape::Sweep { path, .. } => path,
        other => panic!("{} is not a sweep: {other:?}", element.id),
    }
}

#[test]
fn rooms_must_be_simple_polygons() {
    // An L and a turned square are rooms now: their corners are closed and
    // their volumes are prisms. What is not a simple polygon is refused.
    let l_shape = RoomSpec::polygon(
        "l",
        [
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 2.0],
            [2.0, 2.0],
            [2.0, 4.0],
            [0.0, 4.0],
        ],
        "plaster",
        "floor",
        "ceiling",
    );
    let building = floorplan([StoreyPlan::new("g", 0, 0.0, 2.8).room(l_shape)])
        .build()
        .expect("an L is a room");
    assert_eq!(building.rooms()[0].outline.len(), 6);

    let diamond = RoomSpec::polygon(
        "d",
        [[2.0, 0.0], [4.0, 2.0], [2.0, 4.0], [0.0, 2.0]],
        "plaster",
        "floor",
        "ceiling",
    );
    floorplan([StoreyPlan::new("g", 0, 0.0, 2.8).room(diamond)])
        .build()
        .expect("a turned square is a room");

    for (id, polygon) in [
        (
            "bowtie",
            vec![[0.0, 0.0], [4.0, 4.0], [4.0, 0.0], [0.0, 4.0]],
        ),
        (
            "sliver",
            vec![[0.0, 0.0], [4.0, 0.0], [4.0, 0.1], [0.0, 0.1]],
        ),
        ("tiny", vec![[0.0, 0.0], [0.6, 0.0], [0.6, 0.6], [0.0, 0.6]]),
        (
            "short",
            vec![[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [3.9, 3.0], [0.0, 2.9]],
        ),
        ("line", vec![[0.0, 0.0], [2.0, 0.0], [4.0, 0.0]]),
    ] {
        let room = RoomSpec::polygon(id, polygon, "plaster", "floor", "ceiling");
        let error = refusal(floorplan([StoreyPlan::new("g", 0, 0.0, 2.8).room(room)]));
        assert_eq!(
            error.path,
            format!("storeys[g].rooms[{id}]"),
            "{}",
            error.reason
        );
    }

    // Clockwise input and any starting corner still make a rectangle.
    let clockwise = RoomSpec::polygon(
        "c",
        [[4.0, 3.0], [4.0, 0.0], [0.0, 0.0], [0.0, 3.0]],
        "plaster",
        "floor",
        "ceiling",
    );
    floorplan([StoreyPlan::new("g", 0, 0.0, 2.8).room(clockwise)])
        .build()
        .expect("a clockwise rectangle is a rectangle");
}

#[test]
fn exterior_walls_must_cover_half_a_partition() {
    // Two partitions meeting at a reflex corner of the building leave a
    // square that only the overlapping exterior walls there can fill.
    let plan = floorplan([pair("g", 0, 0.0)]).wall_thicknesses(0.07, 0.3);
    assert_eq!(refusal(plan).path, "floorplan.thicknesses");
    let endless = floorplan([pair("g", 0, 0.0)]).wall_thicknesses(f64::INFINITY, 0.14);
    assert_eq!(refusal(endless).path, "floorplan.thicknesses");
}

#[test]
fn overlapping_rooms_are_refused() {
    let storey = StoreyPlan::new("g", 0, 0.0, 2.8)
        .room(room("a", [0.0, 0.0], [4.0, 3.0]))
        .room(room("b", [3.0, 0.0], [3.0, 3.0]));
    assert_eq!(refusal(floorplan([storey])).path, "storeys[g].rooms[b]");
}

#[test]
fn a_storey_must_stand_on_the_one_below() {
    // The ground ceiling is at 2.8 and the upper slab is 0.2 thick, so the
    // upper floor can be no lower than 3.0.
    let error = refusal(floorplan([pair("g", 0, 0.0), pair("u", 1, 2.9)]));
    assert_eq!(error.path, "storeys[u].elevation");
    floorplan([pair("g", 0, 0.0), pair("u", 1, 3.0)])
        .build()
        .expect("a storey stacked exactly on the one below");
}

#[test]
fn openings_are_validated_on_their_own_path() {
    let negative = pair("g", 0, 0.0).door(DoorSpec::new("d", [2.0, 0.0]).size(-1.0, 2.0));
    assert_eq!(refusal(floorplan([negative])).path, "storeys[g].doors[d]");

    // A head 1 cm under the ceiling leaves a lintel nothing can be built from.
    let sliver = pair("g", 0, 0.0).door(DoorSpec::new("d", [2.0, 0.0]).size(1.0, 2.75));
    assert_eq!(refusal(floorplan([sliver])).path, "storeys[g].doors[d]");

    let window =
        pair("g", 0, 0.0).window(WindowSpec::new("w", [2.0, 0.0]).dimensions(f64::NAN, 1.2, 0.9));
    assert_eq!(refusal(floorplan([window])).path, "storeys[g].windows[w]");
}

#[test]
fn cutouts_must_lie_inside_one_room_above_and_below() {
    // Straddling the partition between the two upper rooms.
    let straddle = pair("u", 1, 3.0).cutout(Cutout::rect("well", [3.5, 1.0], [1.0, 1.0]));
    let error = refusal(floorplan([pair("g", 0, 0.0), straddle]));
    assert_eq!(error.path, "storeys[u].cutouts[well]");

    // Inside one upper room but across a partition of the storey below, whose
    // ceilings could not both be pierced.
    let below = StoreyPlan::new("g", 0, 0.0, 2.8)
        .room(room("ga", [0.0, 0.0], [2.0, 3.0]))
        .room(room("gb", [2.0, 0.0], [5.0, 3.0]));
    let above = pair("u", 1, 3.0).cutout(Cutout::rect("well", [1.5, 1.0], [1.0, 1.0]));
    let error = refusal(floorplan([below, above]));
    assert_eq!(error.path, "storeys[u].cutouts[well]");

    // Under the half of a partition wall that stands in the room.
    let under_wall = pair("u", 1, 3.0).cutout(Cutout::rect("well", [3.0, 1.0], [0.96, 1.0]));
    let error = refusal(floorplan([pair("g", 0, 0.0), under_wall]));
    assert_eq!(error.path, "storeys[u].cutouts[well]");

    let empty = pair("u", 1, 3.0).cutout(Cutout::rect("well", [1.0, 1.0], [0.0, 1.0]));
    let error = refusal(floorplan([pair("g", 0, 0.0), empty]));
    assert_eq!(error.path, "storeys[u].cutouts[well]");
}

#[test]
fn floor_collision_is_split_only_round_the_rooms_own_cutout() {
    let upper = pair("u", 1, 3.0).cutout(Cutout::rect("well", [1.0, 1.0], [1.0, 1.0]));
    let building = floorplan([pair("g", 0, 0.0), upper])
        .build()
        .expect("plan builds");

    let pierced = part(&building, "fp:floor_u_ua");
    assert_eq!(
        find(pierced, "floor_slab").expect("slab").collision,
        Collision::None,
        "a pierced slab cannot use its bounds"
    );
    let strips: Vec<_> = pierced
        .elements
        .iter()
        .filter(|e| e.id.starts_with("floor_col_"))
        .collect();
    assert_ne!(strips, [] as [&ashlar::Element; 0]);
    for strip in &strips {
        let [lo, hi] = strip.geometry.bounds().expect("bounds");
        let clear =
            hi.x <= 1.0 + 1e-9 || lo.x >= 2.0 - 1e-9 || hi.z <= 1.0 + 1e-9 || lo.z >= 2.0 - 1e-9;
        assert!(clear, "strip {} covers the cutout: {lo} .. {hi}", strip.id);
    }

    let whole = part(&building, "fp:floor_u_ub");
    assert_eq!(
        find(whole, "floor_slab").expect("slab").collision,
        Collision::Bounds,
        "a room without a hole keeps its slab as its collision"
    );
    assert!(
        whole
            .elements
            .iter()
            .all(|e| !e.id.starts_with("floor_col_"))
    );
}

#[test]
fn cornices_follow_the_face_of_a_partition_not_its_centre_line() {
    let building = floorplan([pair("g", 0, 0.0)]).build().expect("plan builds");
    let cornice = find(part(&building, "fp:floor_g_ga-ceiling"), "cornice").expect("cornice");
    let path = sweep_path(cornice);
    let min_x = path.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let max_x = path.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    // West is an exterior wall, standing outside the room line; east is the
    // partition, half of which stands inside the room.
    assert!(min_x.abs() < 1e-9, "west run at {min_x}");
    assert!(
        (max_x - (4.0 - PARTITION * 0.5)).abs() < 1e-9,
        "east run at {max_x}"
    );
}

#[test]
fn a_cornice_steps_where_a_wall_changes_from_partition_to_exterior() {
    // `a` spans x 0..6; `b` sits on the west half of its north side only.
    let storey = StoreyPlan::new("g", 0, 0.0, 2.8)
        .room(room("a", [0.0, 0.0], [6.0, 3.0]))
        .room(room("b", [0.0, 3.0], [3.0, 3.0]));
    let building = floorplan([storey]).build().expect("plan builds");
    let cornice = find(part(&building, "fp:floor_g_a-ceiling"), "cornice").expect("cornice");
    let mut north: Vec<f64> = sweep_path(cornice)
        .iter()
        .map(|p| p[2])
        .filter(|&z| z > 2.0)
        .collect();
    north.sort_by(f64::total_cmp);
    north.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    assert_eq!(north.len(), 2, "north run steps once: {north:?}");
    assert!((north[0] - (3.0 - PARTITION * 0.5)).abs() < 1e-9);
    assert!((north[1] - 3.0).abs() < 1e-9);
}

#[test]
fn a_cutout_above_drops_only_the_cornice_it_would_hang_over() {
    let upper = pair("u", 1, 3.0).cutout(Cutout::rect("well", [1.0, 1.0], [1.0, 1.0]));
    let building = floorplan([pair("g", 0, 0.0), upper])
        .build()
        .expect("plan builds");
    // The well is a metre clear of every wall of `ga`, and not over `gb` at all.
    for room in ["ga", "gb"] {
        let ceiling = part(&building, &format!("fp:floor_g_{room}-ceiling"));
        assert!(
            find(ceiling, "cornice").is_some(),
            "{room} keeps its cornice"
        );
    }

    // West of `ga` is an exterior wall, which stands outside the room line,
    // so a well may come this close to it.
    let tight = pair("u", 1, 3.0).cutout(Cutout::rect("well", [0.03, 1.0], [1.0, 1.0]));
    let building = floorplan([pair("g", 0, 0.0), tight])
        .build()
        .expect("plan builds");
    let ceiling = part(&building, "fp:floor_g_ga-ceiling");
    assert!(
        find(ceiling, "cornice").is_none(),
        "a cutout 3 cm from the wall would cut the cornice"
    );
    let ceiling = part(&building, "fp:floor_g_gb-ceiling");
    assert!(find(ceiling, "cornice").is_some());
}
