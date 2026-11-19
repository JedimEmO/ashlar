//! `Floorplan` dress: door leaves on hinges, glazing bars, stools, curtains,
//! shutters, far panes and room trim slots, checked on the compiled recipe
//! without a kernel. The meshed side is in `ashlar-manifold`'s test of the
//! same name.
#![allow(
    clippy::unwrap_used,
    clippy::many_single_char_names,
    reason = "fixtures built in the test; ray-crossing algebra in its textbook letters"
)]

use ashlar::glam::{DVec2, DVec3};
use ashlar::*;

const SLOTS: [&str; 13] = [
    "facade",
    "structure",
    "trim",
    "sill",
    "reveal",
    "glass",
    "plaster",
    "floor",
    "ceiling",
    "door",
    "metal",
    "curtain",
    "glass_far",
];

fn rect(id: &str, min: [f64; 2], size: [f64; 2]) -> RoomSpec {
    RoomSpec::rect(id, min, size, "plaster", "floor", "ceiling")
}

fn bound(mut plan: Floorplan, slots: &[&str]) -> Floorplan {
    for slot in slots {
        plan = plan.material(*slot, format!("test:{slot}"));
    }
    plan
}

/// Two rooms side by side, `a` on `x 0..4` and `b` on `x 4..7`, both `z 0..3`,
/// with whatever doors and windows the test adds.
fn pair() -> StoreyPlan {
    StoreyPlan::new("g", 0, 0.0, 2.7)
        .room(rect("a", [0.0, 0.0], [4.0, 3.0]))
        .room(rect("b", [4.0, 0.0], [3.0, 3.0]))
}

fn plan_of(storey: StoreyPlan) -> Floorplan {
    bound(
        Floorplan::new("fp")
            .wall_thicknesses(0.28, 0.14)
            .door_slot("door"),
        &SLOTS,
    )
    .storey(storey)
}

fn refusal(plan: Floorplan) -> ValidationError {
    plan.build().expect_err("the plan must be refused")
}

/// The wall part that hangs a joint of `id`, and the pose of its instance.
fn jointed<'a>(building: &'a Building, id: &str) -> (&'a Part, &'a Joint, Pose) {
    let part = building
        .recipe()
        .parts
        .iter()
        .find(|part| part.joints.iter().any(|joint| joint.id == id))
        .unwrap_or_else(|| panic!("no part hangs a joint {id:?}"));
    let joint = part.joints.iter().find(|joint| joint.id == id).unwrap();
    let instance = building
        .recipe()
        .instances
        .iter()
        .find(|instance| instance.part == part.id)
        .unwrap();
    let pose = building.instance(&instance.id).unwrap().pose;
    (part, joint, pose)
}

fn inside(polygon: &[[f64; 2]], p: DVec2) -> bool {
    let n = polygon.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        if (a[1] > p.y) != (b[1] > p.y) {
            let x = a[0] + (p.y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

const A: [[f64; 2]; 4] = [[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 3.0]];
const B: [[f64; 2]; 4] = [[4.0, 0.0], [7.0, 0.0], [7.0, 3.0], [4.0, 3.0]];

/// Where the free edge of the leaf of door `id`, centred at `at`, stands in
/// the building at joint position `position`, 1 m up.
fn free_edge(building: &Building, id: &str, at: [f64; 2], position: f64) -> DVec2 {
    let (_, joint, pose) = jointed(building, id);
    let hinge = pose.transform_point(joint.frame.translation);
    let centre = DVec3::new(at[0], 1.0, at[1]);
    // The free edge, shut, is the hinge mirrored through the doorway's
    // centre along the wall.
    let shut = DVec3::new(2.0 * centre.x - hinge.x, 1.0, 2.0 * centre.z - hinge.z);
    let local = pose.inverse().transform_point(shut);
    let moved = joint
        .pose_at(position)
        .compose(joint.frame.inverse())
        .transform_point(local);
    let world = pose.transform_point(moved);
    DVec2::new(world.x, world.z)
}

fn open_limit(joint: &Joint) -> f64 {
    let [low, high] = joint.kind.limits().unwrap();
    if high > 0.0 { high } else { low }
}

#[test]
fn a_leaf_hangs_on_a_hinge_that_closes_its_doorway() {
    for (into, room, other) in [("a", A, B), ("b", B, A)] {
        let building = plan_of(
            pair().door(
                DoorSpec::new("d", [4.0, 1.5])
                    .size(0.9, 2.05)
                    .with_leaf(DoorLeaf::boarded().into_room(into).standing_open(0.5)),
            ),
        )
        .build()
        .unwrap();
        let (part, joint, _) = jointed(&building, "d");
        assert_eq!(joint.closes, ["d"], "the leaf shuts its own doorway");
        assert!(matches!(joint.kind, JointKind::Hinge { axis: Axis::Y, .. }));
        let leaf = part
            .elements
            .iter()
            .find(|e| e.id.starts_with("leaf_") && !e.id.starts_with("leaf_iron"))
            .unwrap();
        assert_eq!(leaf.joint.as_deref(), Some("d"));
        assert_eq!(leaf.collision, Collision::Bounds);
        assert_eq!(leaf.material_slot, "door");
        let open = open_limit(joint);
        assert!(
            (open.abs() - 1.6).abs() < 1e-12,
            "the default leaf opens 1.6 rad"
        );
        assert!(
            (joint.initial - 0.5 * open.signum()).abs() < 1e-12,
            "the spawned position has the open limit's sign"
        );
        // Opened to its limit, the free edge stands well into the named room.
        let edge = free_edge(&building, "d", [4.0, 1.5], open);
        assert!(
            inside(&room, edge) && !inside(&other, edge),
            "opening into {into:?} carries the free edge to {edge}"
        );
        let shut = free_edge(&building, "d", [4.0, 1.5], 0.0);
        assert!(
            (shut.x - 4.0).abs() < 0.1,
            "shut, the free edge is in the wall: {shut}"
        );
    }
}

#[test]
fn a_leaf_swings_into_the_room_it_names() {
    for (into, side) in [("a", -1.0), ("b", 1.0)] {
        let building = plan_of(
            pair().door(
                DoorSpec::new("d", [4.0, 1.5])
                    .size(0.9, 2.05)
                    .with_leaf(DoorLeaf::panelled().into_room(into)),
            ),
        )
        .build()
        .unwrap();
        let (_, joint, pose) = jointed(&building, "d");
        let hinge = pose.transform_point(joint.frame.translation);
        assert!(
            (hinge.x - (4.0 + side * 0.07)).abs() < 1e-9,
            "a leaf swinging into {into:?} hangs on that room's face of the partition, not at \
             x = {}",
            hinge.x
        );
    }
    let error = refusal(plan_of(
        pair().room(rect("c", [0.0, 3.0], [7.0, 2.0])).door(
            DoorSpec::new("d", [4.0, 1.5])
                .size(0.9, 2.05)
                .with_leaf(DoorLeaf::boarded().into_room("c")),
        ),
    ));
    assert_eq!(error.path, "storeys[g].doors[d].leaf.into", "{error}");

    // A leafed door is a door a person walks through.
    let error = refusal(plan_of(
        pair().door(
            DoorSpec::new("d", [4.0, 1.5])
                .size(0.5, 2.05)
                .with_leaf(DoorLeaf::boarded()),
        ),
    ));
    assert_eq!(error.path, "storeys[g].doors[d].size", "{error}");
    let error = refusal(plan_of(
        pair().door(
            DoorSpec::new("d", [4.0, 1.5])
                .size(0.9, 2.05)
                .with_leaf(DoorLeaf::boarded().opening(1.2).standing_open(1.3)),
        ),
    ));
    assert_eq!(error.path, "storeys[g].doors[d].leaf.initial", "{error}");
}

#[test]
fn an_open_leaf_that_would_meet_the_next_wall_is_refused() {
    // A street door 0.9 m wide in room a's front, its east jamb 0.2 m of
    // room line short of the partition at x = 4: the partition's face is
    // 7 cm nearer, so the leaf has 0.13 m to swing past square into.
    let door = |hinge: Hinge, open: f64| {
        plan_of(
            pair().door(
                DoorSpec::new("front", [4.0 - 0.2 - 0.45, 0.0])
                    .size(0.9, 2.1)
                    .with_leaf(DoorLeaf::boarded().hinged(hinge).opening(open)),
            ),
        )
    };
    for hinge in [Hinge::Auto, Hinge::Right] {
        let error = refusal(door(hinge, 1.75));
        assert_eq!(error.path, "storeys[g].doors[front].leaf.open", "{error}");
        door(hinge, 1.6).build().unwrap();
    }
    // Hung on the other jamb it has the whole room to open into.
    door(Hinge::Left, 1.75).build().unwrap();
    // At a corner of exterior walls the room line is the wall's face, so
    // the same 0.2 m is all spare.
    plan_of(
        pair().door(
            DoorSpec::new("front", [0.2 + 0.45, 0.0])
                .size(0.9, 2.1)
                .with_leaf(DoorLeaf::boarded().opening(1.75)),
        ),
    )
    .build()
    .unwrap();
    let error = refusal(plan_of(
        pair().door(
            DoorSpec::new("front", [0.06 + 0.45, 0.0])
                .size(0.9, 2.1)
                .with_leaf(DoorLeaf::boarded().opening(1.75)),
        ),
    ));
    assert_eq!(error.path, "storeys[g].doors[front].leaf.open", "{error}");
}

/// The fixture house: two storeys, an L-shaped kitchen, a street door and
/// two inner doors, windows on three sides, an unglazed hall light and a
/// stair well.
fn house(dressed: bool) -> Floorplan {
    let leaf = |leaf: DoorLeaf| if dressed { Some(leaf) } else { None };
    let door = |spec: DoorSpec, with: Option<DoorLeaf>| match with {
        Some(leaf) => spec.with_leaf(leaf),
        None => spec,
    };
    let window = |spec: WindowSpec, bars: [u32; 2], shutters: bool| {
        if dressed {
            spec.dressed(WindowDress {
                bars,
                shutters,
                stool: true,
                curtains: true,
            })
        } else {
            spec
        }
    };
    let mut plan = Floorplan::new("fp").wall_thicknesses(0.28, 0.14);
    let mut slots: Vec<&str> = SLOTS[..9].to_vec();
    if dressed {
        plan = plan.door_slot("door").far_glass_slot("glass_far");
        slots.extend(&SLOTS[9..]);
    }
    let ground = StoreyPlan::new("g", 0, 0.0, 2.7)
        .room(rect("hall", [0.0, 0.0], [3.0, 4.0]))
        .room(rect("living", [3.0, 0.0], [5.0, 4.0]))
        .room(RoomSpec::polygon(
            "kitchen",
            [
                [0.0, 4.0],
                [8.0, 4.0],
                [8.0, 6.0],
                [4.0, 6.0],
                [4.0, 7.5],
                [0.0, 7.5],
            ],
            "plaster",
            "floor",
            "ceiling",
        ))
        .door(door(
            DoorSpec::new("front", [1.5, 0.0]).size(1.0, 2.1),
            leaf(DoorLeaf::boarded()),
        ))
        .door(door(
            DoorSpec::new("hall-living", [3.0, 2.0]).size(0.9, 2.05),
            leaf(DoorLeaf::panelled().into_room("living").standing_open(1.45)),
        ))
        .door(door(
            DoorSpec::new("hall-kitchen", [1.5, 4.0]).size(0.9, 2.05),
            leaf(DoorLeaf::panelled().into_room("kitchen")),
        ))
        .window(window(
            WindowSpec::new("living-front", [5.5, 0.0]).dimensions(1.2, 1.3, 0.9),
            [3, 3],
            true,
        ))
        .window(window(
            WindowSpec::new("living-east", [8.0, 2.0]).dimensions(1.0, 1.3, 0.9),
            [2, 3],
            true,
        ))
        .window(window(
            WindowSpec::new("kitchen-back", [2.0, 7.5]).dimensions(1.0, 1.2, 0.9),
            [3, 3],
            true,
        ))
        .window(window(
            WindowSpec::new("kitchen-east", [8.0, 5.0]).dimensions(1.0, 1.2, 0.9),
            [2, 2],
            false,
        ))
        .window(
            WindowSpec::new("hall-west", [0.0, 2.0])
                .dimensions(0.6, 0.8, 1.2)
                .with_glazing(false),
        );
    let upper = StoreyPlan::new("u", 1, 2.9, 2.5)
        .room(rect("bed1", [0.0, 0.0], [4.0, 4.0]))
        .room(rect("bed2", [4.0, 0.0], [4.0, 4.0]))
        .door(door(
            DoorSpec::new("beds", [4.0, 2.0]).size(0.85, 2.0),
            leaf(DoorLeaf::panelled().into_room("bed2").standing_open(1.45)),
        ))
        .window(window(
            WindowSpec::new("bed1-front", [2.0, 0.0]).dimensions(1.0, 1.2, 0.8),
            [2, 3],
            true,
        ))
        .window(window(
            WindowSpec::new("bed2-front", [6.0, 0.0]).dimensions(1.0, 1.2, 0.8),
            [2, 3],
            true,
        ))
        .cutout(Cutout::rect("well", [0.5, 1.0], [1.0, 2.0]));
    bound(plan, &slots).storey(ground).storey(upper)
}

fn ids(building: &Building) -> Vec<String> {
    building
        .recipe()
        .parts
        .iter()
        .flat_map(|part| part.elements.iter().map(|element| element.id.clone()))
        .collect()
}

const DRESS_IDS: [&str; 6] = [
    "leaf_",
    "win_far_",
    "win_stool_",
    "curtains_",
    "shutters_",
    "win_frame_far_",
];

#[test]
fn leaves_bars_curtains_and_stools_go_at_level_one() {
    let building = house(true).build().unwrap();
    let near = ids(&building);
    for prefix in [
        "leaf_",
        "leaf_iron_",
        "win_stool_",
        "curtains_",
        "shutters_",
    ] {
        assert!(
            near.iter().any(|id| id.starts_with(prefix)),
            "level 0 has a {prefix} element"
        );
    }
    let ladder = LodPolicy::ladder();
    let far = building.simplified(&ladder[1]).unwrap().unwrap();
    for part in &far.recipe().parts {
        for element in &part.elements {
            for prefix in ["leaf_", "curtains_", "win_stool_"] {
                assert!(
                    !element.id.starts_with(prefix),
                    "level 1 keeps {} in {}",
                    element.id,
                    part.id
                );
            }
            if element.id.starts_with("win_frame") {
                assert!(
                    matches!(element.geometry.shape, Shape::Sweep { .. }),
                    "level 1's frame {} in {} keeps its bars",
                    element.id,
                    part.id
                );
            }
        }
        assert!(
            part.joints.is_empty() || part.elements.iter().all(|e| e.joint.is_none()),
            "no leaf hangs at level 1"
        );
    }
    assert!(
        ids(&far).iter().any(|id| id.starts_with("shutters_")),
        "shutters stay with their opening"
    );
}

#[test]
fn the_far_pane_replaces_the_clear_one_from_level_one() {
    let ladder = LodPolicy::ladder();
    let recipe = house(true).build().unwrap();
    let near = recipe.simplified(&ladder[0]).unwrap().unwrap();
    let far = recipe.simplified(&ladder[1]).unwrap().unwrap();
    let part_of = |building: &Building, id: &str| -> Part {
        building
            .recipe()
            .parts
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .clone()
    };
    let has = |part: &Part, id: &str| part.elements.iter().any(|e| e.id == id);
    let mut panes = 0;
    for part in &recipe.recipe().parts {
        for glass in part
            .elements
            .iter()
            .filter(|e| e.id.starts_with("win_glass_"))
        {
            panes += 1;
            let far_id = format!("win_far_{}", &glass.id["win_glass_".len()..]);
            let (level0, level1) = (part_of(&near, &part.id), part_of(&far, &part.id));
            assert!(
                has(&level0, &glass.id) && !has(&level0, &far_id),
                "level 0 of {}",
                part.id
            );
            assert!(
                !has(&level1, &glass.id) && has(&level1, &far_id),
                "level 1 of {}",
                part.id
            );
            let pane = part.elements.iter().find(|e| e.id == far_id).unwrap();
            assert_eq!(
                pane.geometry, glass.geometry,
                "the far pane is the clear one's twin"
            );
            assert_eq!(pane.material_slot, "glass_far");
            assert_eq!(pane.collision, Collision::None);
        }
    }
    assert_eq!(panes, 6, "every glazed window has its far pane");
    // Without a far slot the clear pane stays to the opening's level.
    let plain = house(false).build().unwrap();
    let plain_far = plain.simplified(&ladder[1]).unwrap().unwrap();
    let all = ids(&plain_far);
    assert_eq!(
        all.iter().filter(|id| id.starts_with("win_glass_")).count(),
        6
    );
    assert!(!all.iter().any(|id| id.starts_with("win_far_")));
}

fn wall_part<'a>(building: &'a Building, element: &str) -> &'a Part {
    building
        .recipe()
        .parts
        .iter()
        .find(|part| part.elements.iter().any(|e| e.id == element))
        .unwrap_or_else(|| panic!("no part has {element}"))
}

#[test]
fn bars_split_the_pane_into_the_cells_asked_for() {
    let barred = |bars: [u32; 2]| {
        plan_of(
            pair().window(
                WindowSpec::new("w", [2.0, 0.0])
                    .dimensions(1.0, 1.3, 0.9)
                    .dressed(WindowDress {
                        bars,
                        ..WindowDress::default()
                    }),
            ),
        )
    };
    let building = barred([2, 3]).build().unwrap();
    let part = wall_part(&building, "win_frame_0");
    let frame = part
        .elements
        .iter()
        .find(|e| e.id == "win_frame_0")
        .unwrap();
    let Shape::Union { solids } = &frame.geometry.shape else {
        panic!("a barred frame is the union of the frame and its bars");
    };
    assert!(matches!(solids[0].shape, Shape::Sweep { .. }));
    let (mut upright, mut across) = (0, 0);
    for bar in &solids[1..] {
        let Shape::Cuboid { size } = bar.shape else {
            panic!("a bar is a box")
        };
        let low = bar.pose.translation;
        let high = low + DVec3::from(size);
        // Inside the frame's outer bounds: the opening, 5 mm round.
        assert!(low.x >= 2.0 - 0.5 - 0.005 - 1e-9 && high.x <= 2.0 + 0.5 + 0.005 + 1e-9);
        assert!(low.y >= 0.9 - 0.005 - 1e-9 && high.y <= 0.9 + 1.3 + 0.005 + 1e-9);
        assert!((size[0] - 0.025).abs() < 1e-9 || (size[1] - 0.025).abs() < 1e-9);
        if size[1] > size[0] {
            upright += 1;
        } else {
            across += 1;
        }
    }
    assert_eq!(
        (upright, across),
        (1, 2),
        "[2, 3] is one upright and two cross bars"
    );
    // The far frame is the frame alone.
    let far = part
        .elements
        .iter()
        .find(|e| e.id == "win_frame_far_0")
        .unwrap();
    assert_eq!(far.geometry, solids[0]);

    for bars in [[7, 1], [6, 1], [1, 0]] {
        let error = refusal(barred(bars));
        assert_eq!(
            error.path, "storeys[g].windows[w].dress.bars",
            "{bars:?}: {error}"
        );
    }
    // [1, 1] and [0, 0] are no bars at all.
    for bars in [[0, 0], [1, 1]] {
        let building = barred(bars).build().unwrap();
        let frame = wall_part(&building, "win_frame_0")
            .elements
            .iter()
            .find(|e| e.id == "win_frame_0")
            .unwrap()
            .clone();
        assert!(matches!(frame.geometry.shape, Shape::Sweep { .. }));
    }
}

#[test]
fn shutters_need_facade_beside_the_jambs() {
    let shuttered = |centre: f64| {
        plan_of(
            pair().window(
                WindowSpec::new("w", [centre, 0.0])
                    .dimensions(1.0, 1.3, 0.9)
                    .dressed(WindowDress {
                        shutters: true,
                        ..WindowDress::default()
                    }),
            ),
        )
    };
    // 0.3 m from the corner: an open shutter needs 0.56.
    let error = refusal(shuttered(0.3 + 0.5));
    assert_eq!(
        error.path, "storeys[g].windows[w].dress.shutters",
        "{error}"
    );
    let building = shuttered(2.0).build().unwrap();
    assert!(ids(&building).iter().any(|id| id == "shutters_0"));
    // The facade runs on past the partition at x = 4 into room b's wall.
    shuttered(4.0 - 0.5 - 0.3).build().unwrap();
    // Two shuttered windows too close for both pairs to open.
    let error = refusal(plan_of(
        pair()
            .window(
                WindowSpec::new("w1", [1.5, 0.0])
                    .dimensions(1.0, 1.3, 0.9)
                    .dressed(WindowDress {
                        shutters: true,
                        ..WindowDress::default()
                    }),
            )
            .window(
                WindowSpec::new("w2", [2.7, 0.0])
                    .dimensions(1.0, 1.3, 0.9)
                    .dressed(WindowDress {
                        shutters: true,
                        ..WindowDress::default()
                    }),
            ),
    ));
    assert_eq!(
        error.path, "storeys[g].windows[w2].dress.shutters",
        "{error}"
    );
    // Curtains under a low ceiling, and too near a corner.
    let curtained = |centre: f64, sill: f64| {
        plan_of(
            pair().window(
                WindowSpec::new("w", [centre, 0.0])
                    .dimensions(1.0, 1.3, sill)
                    .dressed(WindowDress {
                        curtains: true,
                        ..WindowDress::default()
                    }),
            ),
        )
    };
    curtained(2.0, 0.9).build().unwrap();
    assert_eq!(
        refusal(curtained(2.0, 1.25)).path,
        "storeys[g].windows[w].dress.curtains"
    );
    assert_eq!(
        refusal(curtained(0.6, 0.9)).path,
        "storeys[g].windows[w].dress.curtains"
    );
}

#[test]
fn a_room_trim_slot_dresses_its_baseboard_cornice_and_casing() {
    let building = bound(
        Floorplan::new("fp").wall_thicknesses(0.28, 0.14),
        &[SLOTS[..9].to_vec(), vec!["trim-a"]].concat(),
    )
    .storey(
        StoreyPlan::new("g", 0, 0.0, 2.7)
            .room(rect("a", [0.0, 0.0], [4.0, 3.0]).with_trim("trim-a"))
            .room(rect("b", [4.0, 0.0], [3.0, 3.0]))
            .door(DoorSpec::new("d", [4.0, 1.5]).size(0.9, 2.05))
            .window(
                WindowSpec::new("w", [2.0, 0.0])
                    .dimensions(1.0, 1.3, 0.9)
                    .dressed(WindowDress {
                        stool: true,
                        ..WindowDress::default()
                    }),
            ),
    )
    .build()
    .unwrap();
    let recipe = building.recipe();
    let mut seen = 0;
    for part in &recipe.parts {
        for element in &part.elements {
            let ZoneId::Room(room) = &element.zone else {
                continue;
            };
            let trims = element.id.starts_with("baseboard_")
                || element.id == "cornice"
                || element.id.starts_with("door_casing_")
                || element.id.starts_with("win_stool_");
            if !trims {
                continue;
            }
            seen += 1;
            let expected = if room == "a" { "trim-a" } else { "trim" };
            assert_eq!(
                element.material_slot, expected,
                "{} in room {room} of {}",
                element.id, part.id
            );
        }
    }
    assert!(
        seen >= 8,
        "baseboards, cornices, casings and a stool: {seen}"
    );
}

/// FNV-1a over a recipe's RON, the fingerprint the golden below was taken
/// with.
fn fingerprint(building: &Building) -> u64 {
    let text = ron::to_string(building.recipe()).unwrap();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[test]
fn an_undressed_plan_builds_what_it_built() {
    let first = house(false).build().unwrap();
    for id in ids(&first) {
        for prefix in DRESS_IDS {
            assert!(!id.starts_with(prefix), "an undressed plan has {id}");
        }
    }
    assert!(
        first
            .recipe()
            .parts
            .iter()
            .all(|part| part.joints.is_empty())
    );
    let second = house(false).build().unwrap();
    assert_eq!(
        ron::to_string(first.recipe()).unwrap(),
        ron::to_string(second.recipe()).unwrap()
    );
    // Taken from this fixture before the dress existed: an undressed plan
    // is the recipe it was, byte for byte.
    assert_eq!(
        fingerprint(&first),
        0x5a71_b7b9_2414_6178,
        "the undressed fixture's recipe changed"
    );
    // The same plan dressed differs, and builds the same twice.
    let dressed = house(true).build().unwrap();
    assert_ne!(fingerprint(&dressed), fingerprint(&first));
    assert_eq!(
        fingerprint(&dressed),
        fingerprint(&house(true).build().unwrap())
    );
}
