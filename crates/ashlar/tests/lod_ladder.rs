//! The default ladder over whole buildings: walls that stay closed, props that
//! change level with the building, sweeps bounded as they are meshed, an
//! element kept only down to a feature size, and occlusion baked per level.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::unnecessary_wraps,
    reason = "fixtures built by hand; a tangent generator with the signature the cook asks for"
)]
use std::collections::BTreeMap;

use ashlar::impostor::ImpostorLayout;
use ashlar::prop::{ImpostorRef, Prop, PropLevel, PropPiece};
use ashlar::{
    BakedBuilding, BakedLevel, Building, CookedBuilding, DoorSpec, Element, ElementMesh,
    FaceSource, Floorplan, Geometry, Instance, LodPolicy, MeshedBuilding, Part, Pose, RoomSpec,
    Shape, Side, StoreyPlan, TangentInput, TriangleMesh, WindowSpec, ZoneId,
};
use glam::DVec3;

// ---------------------------------------------------------------------------
// Floorplan walls at every level
// ---------------------------------------------------------------------------

/// One room, 7 x 4 m, with three windows in its front wall: two ordinary ones
/// whose piers are narrower than level 2's feature size, and one whose
/// opening is just over 1.5 m across while its pane is just under.
fn windowed_house() -> Building {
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
    plan.storey(
        StoreyPlan::new("g", 0, 0.0, 3.0)
            .room(RoomSpec::rect(
                "hall",
                [0.0, 0.0],
                [7.0, 4.0],
                "plaster",
                "floor",
                "ceiling",
            ))
            .window(WindowSpec::new("w1", [1.2, 0.0]).dimensions(1.0, 1.4, 0.9))
            .window(WindowSpec::new("w2", [2.9, 0.0]).dimensions(1.0, 1.4, 0.9))
            .window(WindowSpec::new("w3", [5.2, 0.0]).dimensions(1.52, 1.6, 0.8)),
    )
    .build()
    .unwrap()
}

fn wall_parts(building: &Building) -> impl Iterator<Item = &Part> {
    building
        .recipe()
        .parts
        .iter()
        .filter(|part| part.id.contains(":wall_"))
}

/// The face area of a wall part's own pieces: the sum of each piece's extent
/// along the wall times its height. The pieces do not overlap, so a wall with
/// a piece missing has less.
fn wall_face_area(part: &Part) -> f64 {
    part.elements
        .iter()
        .filter(|e| {
            ["shell", "pier", "lintel", "sill_wall", "collar"]
                .iter()
                .any(|piece| e.id.starts_with(piece))
        })
        .map(|e| {
            let [low, high] = e.geometry.bounds().unwrap();
            (high.x - low.x) * (high.y - low.y)
        })
        .sum()
}

#[test]
fn a_floorplan_wall_stays_closed_at_every_level_of_the_ladder() {
    let house = windowed_house();
    let full: BTreeMap<String, f64> = wall_parts(&house)
        .map(|p| (p.id.clone(), wall_face_area(p)))
        .collect();
    for (index, policy) in LodPolicy::ladder().iter().enumerate() {
        let simple = house.simplified(policy).unwrap().unwrap();
        for part in wall_parts(&simple) {
            let area = wall_face_area(part);
            assert!(
                (area - full[&part.id]).abs() < 1e-9,
                "level {index}: {} covers {area:.3} m2 of its {:.3}",
                part.id,
                full[&part.id]
            );
        }
        assert_eq!(
            wall_parts(&simple).count(),
            full.len(),
            "level {index} keeps every wall"
        );
    }
}

#[test]
fn an_opening_stays_cut_exactly_as_long_as_its_pane_stays() {
    let house = windowed_house();
    for (index, policy) in LodPolicy::ladder().iter().enumerate() {
        let simple = house.simplified(policy).unwrap().unwrap();
        for part in wall_parts(&simple) {
            for collar in part.elements.iter().filter(|e| e.id.starts_with("collar_")) {
                let idx = collar.id.trim_start_matches("collar_");
                let open = collar
                    .geometry
                    .cutters()
                    .iter()
                    .any(|cutter| cutter.portal.is_some());
                let glazed = part
                    .elements
                    .iter()
                    .any(|e| e.id == format!("win_glass_{idx}"));
                assert_eq!(
                    open, glazed,
                    "level {index}: {} opening {idx} is open {open} and glazed {glazed}",
                    part.id
                );
            }
        }
    }
    // The ordinary windows close at level 2, and the one just over 1.5 m
    // stays open and glazed there.
    let far = house.simplified(&LodPolicy::ladder()[2]).unwrap().unwrap();
    let front = wall_parts(&far)
        .find(|p| p.elements.iter().any(|e| e.id.starts_with("collar_")))
        .unwrap();
    let open: Vec<&str> = front
        .elements
        .iter()
        .filter(|e| e.id.starts_with("collar_") && !e.geometry.cutters().is_empty())
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(open, ["collar_2"]);
}

/// Every opening of `building`'s walls by its portal id, and whether its
/// collar still cuts it.
fn openings(building: &Building) -> BTreeMap<String, bool> {
    let mut open = BTreeMap::new();
    for part in wall_parts(building) {
        for element in &part.elements {
            for cutter in element.geometry.cutters() {
                if let Some(portal) = &cutter.portal {
                    open.insert(portal.clone(), true);
                }
            }
        }
    }
    open
}

/// Two storeys of two rooms each, 8 x 4 m, with the plan's default
/// thicknesses. The ground storey has a door, a bare window 1.6 m wide and a
/// glazed one; the upper storey one glazed window.
fn two_storey_house() -> Building {
    let mut plan = Floorplan::new("fp2");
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
    let rooms = |storey: StoreyPlan, prefix: &str| {
        storey
            .room(RoomSpec::rect(
                format!("{prefix}-west"),
                [0.0, 0.0],
                [4.0, 4.0],
                "plaster",
                "floor",
                "ceiling",
            ))
            .room(RoomSpec::rect(
                format!("{prefix}-east"),
                [4.0, 0.0],
                [4.0, 4.0],
                "plaster",
                "floor",
                "ceiling",
            ))
    };
    plan.storey(
        rooms(StoreyPlan::new("g", 0, 0.0, 3.0), "g")
            .door(DoorSpec::new("door", [1.2, 0.0]))
            .window(
                WindowSpec::new("bare", [5.8, 0.0])
                    .dimensions(1.6, 1.7, 0.8)
                    .with_glazing(false),
            )
            .window(WindowSpec::new("glazed", [2.0, 4.0])),
    )
    .storey(
        rooms(StoreyPlan::new("u", 1, 3.2, 2.8), "u").window(WindowSpec::new("upper", [2.0, 0.0])),
    )
    .build()
    .unwrap()
}

#[test]
fn a_two_storey_plan_keeps_its_slab_aprons_at_every_level() {
    let house = two_storey_house();
    let aprons = |building: &Building| -> Vec<String> {
        building
            .recipe()
            .parts
            .iter()
            .filter(|part| part.id.contains(":slab_apron_"))
            .flat_map(|part| {
                part.elements
                    .iter()
                    .map(|e| format!("{}/{}", part.id, e.id))
            })
            .collect()
    };
    let full = aprons(&house);
    assert!(
        full.len() >= 8,
        "both storeys have an apron per exterior wall: {full:?}"
    );
    for (index, policy) in LodPolicy::ladder().iter().enumerate() {
        let simple = house.simplified(policy).unwrap().unwrap();
        assert_eq!(aprons(&simple), full, "level {index}");
    }
}

#[test]
fn only_exterior_wall_pieces_are_far() {
    let house = two_storey_house();
    let mut partitions = 0;
    for part in wall_parts(&house) {
        for element in part.elements.iter().filter(|e| {
            ["shell", "pier", "lintel", "sill_wall", "collar"]
                .iter()
                .any(|piece| e.id.starts_with(piece))
        }) {
            let exterior = element.material_slot == "facade";
            partitions += usize::from(!exterior);
            assert_eq!(element.far, exterior, "{}/{}", part.id, element.id);
        }
    }
    assert!(partitions > 0, "the fixture has a partition");
}

/// Each exterior opening's cutter and the leaf that shuts it, by portal id:
/// the cutter's placed bounds, and the leaf's when the level draws one.
fn shut_openings(building: &Building) -> BTreeMap<String, ([DVec3; 2], Option<[DVec3; 2]>)> {
    let mut found = BTreeMap::new();
    for part in wall_parts(building) {
        for element in &part.elements {
            let Some(index) = element.id.strip_prefix("collar_") else {
                continue;
            };
            for cutter in element.geometry.cutters() {
                let Some(portal) = &cutter.portal else {
                    continue;
                };
                let shut = part
                    .elements
                    .iter()
                    .find(|e| e.id == format!("shut_{index}"))
                    .map(|e| e.geometry.bounds().unwrap());
                // A portal or a cut slot validates only in place.
                let mut bare = (*cutter).clone();
                bare.portal = None;
                bare.cut_slot = None;
                found.insert(portal.clone(), (bare.bounds().unwrap(), shut));
            }
        }
    }
    found
}

#[test]
fn a_door_and_a_bare_window_are_shut_from_level_one_until_they_close() {
    // Neither has a fill of its own. The opening follows the thin rule, a
    // 1.0 m door closing at level 2 and a 1.6 m bare window never, and from
    // level 1, where the interior is no longer drawn, a leaf shuts it for as
    // long as it stays open.
    let house = two_storey_house();
    let mut open: BTreeMap<String, Vec<bool>> = BTreeMap::new();
    let mut shut: BTreeMap<String, Vec<bool>> = BTreeMap::new();
    for policy in LodPolicy::ladder() {
        let simple = house.simplified(&policy).unwrap().unwrap();
        let openings = openings(&simple);
        let leaves = shut_openings(&simple);
        for id in ["door", "bare", "glazed", "upper"] {
            open.entry(id.into())
                .or_default()
                .push(openings.get(id).copied().unwrap_or(false));
            shut.entry(id.into())
                .or_default()
                .push(leaves.get(id).is_some_and(|(_, leaf)| leaf.is_some()));
        }
        for (id, (cutter, leaf)) in leaves {
            let Some([low, high]) = leaf else { continue };
            // The leaf spans the opening's width and height, inside the wall.
            let [cut_low, cut_high] = cutter;
            assert!(
                (low.x - cut_low.x).abs() < 1e-9 && (high.x - cut_high.x).abs() < 1e-9,
                "{id}"
            );
            assert!(
                low.y >= cut_low.y - 1e-9 && high.y <= cut_high.y + 1e-9,
                "{id}"
            );
            assert!(high.y - low.y > 1.5, "{id} is shut over its height");
            assert!(
                low.z > cut_low.z && high.z < cut_high.z,
                "{id} stands inside the wall"
            );
        }
    }
    assert_eq!(open["door"], [true, true, false]);
    assert_eq!(open["bare"], [true, true, true]);
    assert_eq!(open["glazed"], [true, true, false]);
    assert_eq!(open["upper"], [true, true, false]);
    assert_eq!(
        shut["door"],
        [false, true, false],
        "shut exactly while open with no room behind"
    );
    assert_eq!(shut["bare"], [false, true, true]);
    assert_eq!(
        shut["glazed"],
        [false, false, false],
        "a pane fills a glazed window"
    );
    assert_eq!(shut["upper"], [false, false, false]);
    // Level zero walks through: no leaf is meshed there, and none collides.
    assert!(
        house
            .recipe()
            .parts
            .iter()
            .flat_map(|part| &part.elements)
            .filter(|e| e.id.starts_with("shut_"))
            .all(|e| e.stand_in.is_some() && e.collision == ashlar::Collision::None)
    );
}

#[test]
fn a_window_exactly_a_feature_size_wide_is_open_exactly_while_glazed() {
    // A window 1.5 m wide is level 2's feature size to the metre. The opening
    // and its pane must be judged by one number wherever the window sits, or
    // rounding in the cutter's placed bounds closes one and keeps the other.
    let level2 = &LodPolicy::ladder()[2];
    for step in 0..200 {
        let centre = 1.0 + f64::from(step) * 0.025;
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
        let house = plan
            .storey(
                StoreyPlan::new("g", 0, 0.0, 3.0)
                    .room(RoomSpec::rect(
                        "hall",
                        [0.0, 0.0],
                        [7.0, 4.0],
                        "plaster",
                        "floor",
                        "ceiling",
                    ))
                    .window(WindowSpec::new("w", [centre, 0.0]).dimensions(1.5, 1.6, 0.8)),
            )
            .build()
            .unwrap();
        let simple = house.simplified(level2).unwrap().unwrap();
        let open = openings(&simple).contains_key("w");
        let glazed = wall_parts(&simple)
            .flat_map(|part| &part.elements)
            .any(|e| e.id.starts_with("win_glass_"));
        assert_eq!(open, glazed, "a window centred at {centre} m");
    }
}

#[test]
fn a_far_elements_opening_closes_inside_a_union_or_an_intersection() {
    let wall = || {
        Geometry::cuboid([4.0, 3.0, 0.4]).subtract(
            Geometry::cuboid([1.0, 2.1, 0.6])
                .placed(Pose::at([1.0, 0.0, -0.1]))
                .portal("door"),
        )
    };
    let pilaster = || Geometry::cuboid([0.3, 3.0, 0.6]).placed(Pose::at([3.7, 0.0, -0.1]));
    let envelope = || Geometry::cuboid([5.0, 4.0, 1.0]).placed(Pose::at([-0.5, -0.5, -0.3]));
    for (name, geometry) in [
        ("alone", wall()),
        ("union", Geometry::union_all([wall(), pilaster()])),
        ("intersection", wall().intersect(envelope())),
    ] {
        let part = Part::builder("test:front")
            .element(Element::new("wall", geometry, "stone").far())
            .build()
            .unwrap();
        let open: Vec<bool> = LodPolicy::ladder()
            .iter()
            .map(|policy| {
                let simple = part.simplified(policy).unwrap();
                simple.elements[0]
                    .geometry
                    .cutters()
                    .iter()
                    .any(|cutter| cutter.portal.is_some())
            })
            .collect();
        assert_eq!(open, [true, true, false], "{name}");
    }
}

// ---------------------------------------------------------------------------
// An element kept only down to a feature size
// ---------------------------------------------------------------------------

#[test]
fn an_element_with_a_level_of_detail_size_is_judged_by_it() {
    let ladder = LodPolicy::ladder();
    let part = Part::builder("test:bay")
        .element(Element::new(
            "wall",
            Geometry::cuboid([4.0, 3.0, 0.4]),
            "wall",
        ))
        // A quoin line ten centimetres wide, of two members, to be kept
        // through level 1 and dropped at level 2.
        .element(
            Element::new(
                "quoins",
                Geometry::union_all([
                    Geometry::cuboid([0.1, 0.2, 0.1]),
                    Geometry::cuboid([0.1, 0.2, 0.1]).placed(Pose::at([0.0, 0.4, 0.0])),
                ]),
                "stone",
            )
            .lod_size(1.0),
        )
        // A canopy three metres wide, to go at level 1 although it is large.
        .element(Element::new("canopy", Geometry::cuboid([3.0, 0.5, 1.2]), "canopy").lod_size(0.0))
        .build()
        .unwrap();
    let ids = |level: usize| -> Vec<String> {
        part.simplified(&ladder[level])
            .unwrap()
            .elements
            .iter()
            .map(|e| e.id.clone())
            .collect()
    };
    assert_eq!(ids(0), ["wall", "quoins", "canopy"]);
    assert_eq!(ids(1), ["wall", "quoins"]);
    assert_eq!(ids(2), ["wall"]);
    let level1 = part.simplified(&ladder[1]).unwrap();
    let Shape::Union { solids } = &level1.elements[1].geometry.shape else {
        panic!("a kept element keeps every member, as a far one does");
    };
    assert_eq!(solids.len(), 2);
}

#[test]
fn a_level_of_detail_size_is_validated_and_round_trips() {
    let element = |size: f64| Element::new("e", Geometry::cuboid([1.0; 3]), "s").lod_size(size);
    for bad in [-0.1, f64::NAN, f64::INFINITY] {
        let refused = Part::builder("test:p").element(element(bad)).build();
        let error = refused.expect_err("refused");
        assert!(
            error.path.ends_with("elements[e].lod_size"),
            "{}",
            error.path
        );
    }
    let both = Part::builder("test:p").element(element(1.0).far()).build();
    assert!(
        both.expect_err("far and a size disagree")
            .path
            .ends_with("elements[e].lod_size")
    );
    let kept = element(0.8);
    let text = ron::to_string(&kept).unwrap();
    assert!(text.contains("lod_size"), "{text}");
    assert_eq!(ron::from_str::<Element>(&text).unwrap(), kept);
    let plain = ron::to_string(&Element::new("e", Geometry::cuboid([1.0; 3]), "s")).unwrap();
    assert!(!plain.contains("lod_size"), "an unset size is not written");
}

#[test]
fn a_sized_element_keeps_its_vent_where_an_unsized_one_sheds_it() {
    // A size says how long an element exists and that it is kept whole while
    // it does, so a line of thin members given a size survives as a line.
    let panel = || {
        Geometry::cuboid([4.0, 3.0, 0.4])
            .subtract(Geometry::cuboid([0.2, 0.2, 0.6]).placed(Pose::at([1.0, 1.0, -0.1])))
    };
    let part = Part::builder("test:panels")
        .element(Element::new("plain", panel(), "stone"))
        .element(Element::new("sized", panel(), "stone").lod_size(2.0))
        .build()
        .unwrap();
    let level1 = part.simplified(&LodPolicy::ladder()[1]).unwrap();
    let vents: Vec<(&str, usize)> = level1
        .elements
        .iter()
        .map(|e| (e.id.as_str(), e.geometry.cutters().len()))
        .collect();
    assert_eq!(vents, [("plain", 0), ("sized", 1)]);
}

// ---------------------------------------------------------------------------
// Sweep bounds
// ---------------------------------------------------------------------------

fn sweeps() -> Vec<(&'static str, Geometry)> {
    let square = [[-0.05, -0.05], [0.05, -0.05], [0.05, 0.05], [-0.05, 0.05]];
    let offset = [[0.0, 0.0], [0.3, 0.0], [0.3, 0.12], [0.0, 0.12]];
    vec![
        (
            "straight",
            Geometry::sweep(square, [[0.0, 1.0, 0.0], [3.0, 1.0, 0.0]]),
        ),
        (
            "corner",
            Geometry::sweep(square, [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 2.0]]),
        ),
        (
            // A turn of 130 degrees, just inside the mitre limit.
            "sharp",
            Geometry::sweep(
                offset,
                [
                    [0.0, 0.0, 0.0],
                    [2.0, 0.0, 0.0],
                    [
                        2.0 - 2.0 * 130_f64.to_radians().cos(),
                        0.0,
                        2.0 * 130_f64.to_radians().sin(),
                    ],
                ],
            ),
        ),
        (
            "ring",
            Geometry::sweep_closed(
                offset,
                [
                    [0.0, 0.0, 0.0],
                    [2.0, 0.0, 0.0],
                    [2.0, 1.5, 0.0],
                    [0.0, 1.5, 0.0],
                ],
            ),
        ),
        (
            "tapered",
            Geometry::sweep_tapered(
                offset,
                [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.5, 3.0, 0.2]],
                1.8,
                40.0,
            ),
        ),
    ]
}

fn sweep_mesh(geometry: &Geometry) -> TriangleMesh {
    let Shape::Sweep {
        profile,
        path,
        closed,
        scale_end,
        twist_degrees,
        ..
    } = &geometry.shape
    else {
        panic!("a sweep");
    };
    ashlar::sweep::tessellate_sweep(profile, path, *closed, *scale_end, *twist_degrees, 30.0)
        .unwrap()
}

#[test]
fn a_sweep_is_bounded_by_what_it_meshes_to() {
    for (name, geometry) in sweeps() {
        let mesh = sweep_mesh(&geometry);
        let mut low = DVec3::splat(f64::INFINITY);
        let mut high = DVec3::splat(f64::NEG_INFINITY);
        for &p in &mesh.positions {
            low = low.min(p);
            high = high.max(p);
        }
        let [b_low, b_high] = geometry.bounds().unwrap();
        assert!(
            b_low.cmple(low + 1e-9).all() && b_high.cmpge(high - 1e-9).all(),
            "{name}: bounds {b_low}..{b_high} do not hold the mesh {low}..{high}"
        );
        assert!(
            (b_low - low).abs().max_element() < 1e-6 && (b_high - high).abs().max_element() < 1e-6,
            "{name}: bounds {b_low}..{b_high} are not the mesh's {low}..{high}"
        );
    }
}

#[test]
fn a_ten_centimetre_moulding_is_thin_at_level_one() {
    let square = [[-0.05, -0.05], [0.05, -0.05], [0.05, 0.05], [-0.05, 0.05]];
    let part = Part::builder("test:moulding")
        .element(Element::new(
            "wall",
            Geometry::cuboid([4.0, 3.0, 0.4]),
            "wall",
        ))
        .element(Element::new(
            "string_course",
            Geometry::sweep(square, [[0.0, 1.0, 0.0], [4.0, 1.0, 0.0]]),
            "stone",
        ))
        .build()
        .unwrap();
    let simple = part.simplified(&LodPolicy::ladder()[1]).unwrap();
    let ids: Vec<&str> = simple.elements.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["wall"]);
}

// ---------------------------------------------------------------------------
// Props follow the level
// ---------------------------------------------------------------------------

/// A quad of the given size lifted by `height`, facing +Z.
fn quad(size: f64, height: f64) -> TriangleMesh {
    let corners = [
        DVec3::new(0.0, height, 0.0),
        DVec3::new(size, height, 0.0),
        DVec3::new(size, height + size, 0.0),
        DVec3::new(0.0, height + size, 0.0),
    ];
    let mut mesh = TriangleMesh::default();
    for face in [[0, 1, 2], [0, 2, 3]] {
        let points = face.map(|i| corners[i]);
        mesh.push_triangle(
            points,
            [DVec3::Z; 3],
            points.map(|p| [p.x, p.y]),
            FaceSource::BODY,
        );
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

/// A tree whose three levels are told apart by their material: leaves to
/// 30 m, mass cards to 120 m, a trunk beyond.
fn tree() -> Prop {
    let level = |until: Option<f32>, material: &str, height: f64| PropLevel {
        until,
        pieces: vec![PropPiece {
            mesh: quad(1.0, height),
            material: material.into(),
        }],
        ..PropLevel::default()
    };
    Prop::new(
        "test:tree",
        vec![
            level(Some(30.0), "test:leaves", 0.0),
            level(Some(120.0), "test:mass-cards", 1.0),
            level(None, "test:trunk", 2.0),
        ],
        Vec::new(),
    )
}

fn materials(meshed: &MeshedBuilding) -> Vec<String> {
    let mut materials: Vec<String> = meshed
        .pieces()
        .map(|piece| piece.binding.material.clone())
        .collect();
    materials.sort();
    materials.dedup();
    materials
}

#[test]
fn props_are_appended_at_the_level_drawn_at_the_distance() {
    let placed = [
        (tree(), Pose::default(), 1.0),
        (tree(), Pose::at([4.0, 0.0, 0.0]), 1.5),
    ];
    for (distance, expected) in [
        (0.0, "test:leaves"),
        (15.0, "test:leaves"),
        (30.0, "test:mass-cards"),
        (100.0, "test:mass-cards"),
        (500.0, "test:trunk"),
    ] {
        let meshed = MeshedBuilding::from_props_at("test:grove", &placed, distance).unwrap();
        assert_eq!(materials(&meshed), [expected], "at {distance} m");
    }
    // The old entry point is the nearest level.
    let near = MeshedBuilding::from_props("test:grove", &placed).unwrap();
    assert_eq!(materials(&near), ["test:leaves"]);
}

#[test]
fn the_same_prop_appended_at_two_distances_draws_both_levels() {
    let near = || {
        MeshedBuilding::from_props_at("test:grove", &[(tree(), Pose::default(), 1.0)], 0.0).unwrap()
    };
    let far = [(tree(), Pose::at([5.0, 0.0, 0.0]), 1.0)];
    let both = near().with_props_at(&far, 200.0).unwrap();
    assert_eq!(materials(&both), ["test:leaves", "test:trunk"]);
    let reversed = MeshedBuilding::from_props_at("test:grove", &far, 200.0)
        .unwrap()
        .with_props_at(&[(tree(), Pose::default(), 1.0)], 0.0)
        .unwrap();
    assert_eq!(materials(&reversed), ["test:leaves", "test:trunk"]);
}

#[test]
fn props_seen_from_an_eye_each_take_the_level_of_their_own_distance() {
    let base = MeshedBuilding::from_props_at("test:grove", &[(tree(), Pose::default(), 1.0)], 0.0)
        .unwrap();
    let placed = [
        (tree(), Pose::at([0.0, 0.0, 10.0]), 1.0),
        (tree(), Pose::at([0.0, 0.0, 50.0]), 1.0),
        (tree(), Pose::at([0.0, 0.0, 200.0]), 1.0),
    ];
    let seen = base.with_props_seen_from(&placed, DVec3::ZERO).unwrap();
    assert_eq!(
        materials(&seen),
        ["test:leaves", "test:mass-cards", "test:trunk"]
    );
    // Each instance draws its own level, not the first one appended.
    let drawn: std::collections::BTreeSet<String> = seen
        .pieces()
        .map(|piece| format!("{} {}", piece.pose.translation.z, piece.binding.material))
        .collect();
    assert_eq!(
        drawn.into_iter().collect::<Vec<_>>(),
        [
            "0 test:leaves",
            "10 test:leaves",
            "200 test:trunk",
            "50 test:mass-cards"
        ]
    );
}

#[test]
fn a_placement_that_draws_nothing_leaves_every_later_scaled_prop_its_own_part() {
    // A shrub with one level, so past 30 m it draws nothing.
    let shrub = || {
        Prop::new(
            "test:shrub",
            vec![PropLevel {
                until: Some(30.0),
                pieces: vec![PropPiece {
                    mesh: quad(1.0, 0.0),
                    material: "test:shrub".into(),
                }],
                ..PropLevel::default()
            }],
            Vec::new(),
        )
    };
    let base = MeshedBuilding::from_props_at("test:garden", &[(tree(), Pose::default(), 1.0)], 0.0)
        .unwrap();
    // The first shrub is skipped, so this call adds one instance for two
    // placements.
    let first = [
        (shrub(), Pose::at([0.0, 0.0, 100.0]), 2.0),
        (shrub(), Pose::at([0.0, 0.0, 5.0]), 2.0),
    ];
    let second = [(shrub(), Pose::at([0.0, 0.0, 8.0]), 3.0)];
    let garden = base
        .with_props_seen_from(&first, DVec3::ZERO)
        .unwrap()
        .with_props_seen_from(&second, DVec3::ZERO)
        .unwrap();
    // Each shrub wears its own scale: the one at 8 m is three metres wide,
    // not the two of the part an earlier call made.
    let widths: BTreeMap<String, f64> = garden
        .pieces()
        .filter(|piece| piece.binding.material == "test:shrub")
        .map(|piece| {
            let (min, max) = piece
                .mesh
                .positions
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), p| {
                    (min.min(p.x), max.max(p.x))
                });
            (format!("{}", piece.pose.translation.z), max - min)
        })
        .collect();
    assert_eq!(
        widths,
        BTreeMap::from([("5".to_owned(), 2.0), ("8".to_owned(), 3.0)])
    );
}

fn impostor() -> ImpostorRef {
    ImpostorRef {
        albedo: "test:albedo".into(),
        normal_depth: "test:normal-depth".into(),
        layout: ImpostorLayout {
            frames: 8,
            frame_px: 64,
            radius: 1.0,
            centre: [0.0; 3],
            hemispherical: true,
        },
    }
}

#[test]
fn a_prop_answers_the_level_it_draws_meshes_at() {
    let tree = tree();
    assert_eq!(tree.level_at(0.0), Some(0));
    assert_eq!(tree.level_at(30.0), Some(1));
    assert_eq!(
        tree.level_at(1.0e6),
        Some(2),
        "the last level draws to any distance"
    );

    // A last level that is an impostor: the meshes drawn there are the
    // nearest finer level's.
    let mut card = tree.clone();
    card.levels[2] = PropLevel {
        until: None,
        impostor: Some(impostor()),
        ..PropLevel::default()
    };
    assert_eq!(card.level_at(500.0), Some(1));

    // An empty level that is not an impostor draws nothing.
    let mut gap = tree.clone();
    gap.levels[1].pieces.clear();
    assert_eq!(gap.level_at(50.0), None);

    // Past the last level's `until`, nothing draws.
    let mut shrub = tree;
    shrub.levels.truncate(2);
    assert_eq!(shrub.level_at(119.0), Some(1));
    assert_eq!(shrub.level_at(120.0), None);
}

fn slab_building() -> Building {
    Building::builder("test:yard")
        .part(
            Part::builder("test:slab")
                .element(Element::new(
                    "slab",
                    Geometry::cuboid([6.0, 0.2, 6.0]),
                    "stone",
                ))
                .build()
                .unwrap(),
        )
        .instance(Instance::new("slab", "test:slab"))
        .material("stone", "test:stone")
        .build()
        .unwrap()
}

fn slab_level(until: Option<f32>) -> BakedLevel {
    BakedLevel {
        until,
        parts: BTreeMap::from([(
            "test:slab".to_owned(),
            vec![ElementMesh {
                id: "slab".into(),
                material_slot: "stone".into(),
                is_cut: false,
                side: Side::Exterior,
                zone: ZoneId::Exterior,
                mesh: quad(6.0, 0.0),
            }],
        )]),
        groups: Vec::new(),
    }
}

#[test]
fn a_baked_building_takes_each_props_level_from_where_its_own_level_starts() {
    let baked = BakedBuilding::new(
        slab_building(),
        vec![
            slab_level(Some(60.0)),
            slab_level(Some(250.0)),
            slab_level(None),
        ],
        BTreeMap::new(),
        BTreeMap::new(),
    );
    let baked = baked
        .with_props(&[(tree(), Pose::at([1.0, 0.0, 1.0]), 1.0)])
        .unwrap();
    let props_at = |level: usize| -> Vec<String> {
        let meshed = baked.level(level).unwrap();
        materials(&meshed)
            .into_iter()
            .filter(|m| m != "test:stone")
            .collect()
    };
    assert_eq!(props_at(0), ["test:leaves"]);
    assert_eq!(props_at(1), ["test:mass-cards"]);
    assert_eq!(props_at(2), ["test:trunk"]);
    // The file holds what it was given.
    let back = BakedBuilding::read(&baked.write().unwrap()).unwrap();
    assert_eq!(back.triangles(), baked.triangles());
}

// ---------------------------------------------------------------------------
// Occlusion per level
// ---------------------------------------------------------------------------

/// A flat `size` x `size` grid of `n` x `n` quads on the XZ plane facing +Y.
fn floor(n: usize, size: f64) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let step = size / n as f64;
    let at = |i: usize, j: usize| DVec3::new(i as f64 * step, 0.0, j as f64 * step);
    for i in 0..n {
        for j in 0..n {
            let corners = [at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)];
            for face in [[0, 1, 2], [0, 2, 3]] {
                let points = face.map(|k| corners[k]);
                mesh.push_triangle(
                    points,
                    [DVec3::Y; 3],
                    points.map(|p| [p.x, p.z]),
                    FaceSource::BODY,
                );
            }
        }
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

fn courtyard() -> Building {
    Building::builder("test:court")
        .part(
            Part::builder("test:floor")
                .element(Element::new(
                    "floor",
                    Geometry::cuboid([4.0, 0.1, 4.0]),
                    "stone",
                ))
                .build()
                .unwrap(),
        )
        .part(
            Part::builder("test:tower")
                .element(Element::new(
                    "tower",
                    Geometry::cuboid([4.0, 8.0, 1.0]),
                    "stone",
                ))
                .build()
                .unwrap(),
        )
        .instance(Instance::new("floor", "test:floor"))
        .instance(Instance::new("tower", "test:tower"))
        .material("stone", "test:stone")
        .build()
        .unwrap()
}

fn element(id: &str, mesh: TriangleMesh) -> ElementMesh {
    ElementMesh {
        id: id.into(),
        material_slot: "stone".into(),
        is_cut: false,
        side: Side::Exterior,
        zone: ZoneId::Exterior,
        mesh,
    }
}

/// The sky visibility a cooked level gives the floor's vertices, in order.
fn floor_sky(cooked: &CookedBuilding, level: usize) -> Vec<u8> {
    let index = cooked.levels[level].parts["test:floor"][0].mesh as usize;
    let mesh = &cooked.meshes[index];
    let mut by_position: Vec<([u32; 3], u8)> = mesh
        .positions
        .iter()
        .zip(&mesh.surface_data)
        .map(|(p, s)| (p.map(f32::to_bits), s[1]))
        .collect();
    by_position.sort_unstable();
    by_position.into_iter().map(|(_, sky)| sky).collect()
}

/// An eight-metre tower along the floor's north edge.
fn tower() -> TriangleMesh {
    let mut tower = TriangleMesh::default();
    let [a, b, c, d] = [
        DVec3::new(0.0, 0.0, 4.0),
        DVec3::new(4.0, 0.0, 4.0),
        DVec3::new(4.0, 8.0, 4.0),
        DVec3::new(0.0, 8.0, 4.0),
    ];
    for face in [[a, c, b], [a, d, c]] {
        tower.push_triangle(
            face,
            [-DVec3::Z; 3],
            face.map(|p| [p.x, p.y]),
            FaceSource::BODY,
        );
    }
    tower
}

/// The courtyard with `near` as the floor beside the tower at level 0, and
/// `far` as the floor alone at level 1.
fn courtyard_levels(near: TriangleMesh, far: TriangleMesh) -> CookedBuilding {
    let levels = vec![
        BakedLevel {
            until: Some(60.0),
            parts: BTreeMap::from([
                ("test:floor".to_owned(), vec![element("floor", near)]),
                ("test:tower".to_owned(), vec![element("tower", tower())]),
            ]),
            groups: Vec::new(),
        },
        BakedLevel {
            until: None,
            parts: BTreeMap::from([("test:floor".to_owned(), vec![element("floor", far)])]),
            groups: Vec::new(),
        },
    ];
    let baked = BakedBuilding::new(courtyard(), levels, BTreeMap::new(), BTreeMap::new());
    CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap()
}

/// The floor `mesh` cooked with nothing else in the building.
fn floor_alone(mesh: TriangleMesh) -> CookedBuilding {
    let alone = BakedBuilding::new(
        courtyard(),
        vec![BakedLevel {
            until: None,
            parts: BTreeMap::from([("test:floor".to_owned(), vec![element("floor", mesh)])]),
            groups: Vec::new(),
        }],
        BTreeMap::new(),
        BTreeMap::new(),
    );
    CookedBuilding::read(&alone.write_cooked(&tangents).unwrap()).unwrap()
}

#[test]
fn a_far_only_mesh_is_not_shaded_by_what_the_near_level_drew() {
    // Level 1 draws a coarser floor than level 0 and no tower: its floor is
    // new at level 1, so it is baked against level 1's occluders alone.
    let cooked = courtyard_levels(floor(4, 4.0), floor(2, 4.0));
    let near_alone = floor_alone(floor(4, 4.0));
    assert!(
        floor_sky(&cooked, 0) < floor_sky(&near_alone, 0),
        "the tower shades the floor at level 0"
    );
    assert_eq!(
        floor_sky(&cooked, 1),
        floor_sky(&floor_alone(floor(2, 4.0)), 0),
        "level 1 has no tower to shade its own floor"
    );
}

#[test]
fn a_mesh_two_levels_share_keeps_the_record_of_the_nearer_one() {
    // The same floor at both levels: level 1 takes level 0's record, the
    // tower's shadow with it, rather than baking and storing the floor again.
    let cooked = courtyard_levels(floor(4, 4.0), floor(4, 4.0));
    assert_eq!(
        cooked.levels[0].parts["test:floor"][0].mesh, cooked.levels[1].parts["test:floor"][0].mesh,
        "one record serves both levels"
    );
    assert!(
        floor_sky(&cooked, 1) < floor_sky(&floor_alone(floor(4, 4.0)), 0),
        "the shared record carries level 0's contact shadow"
    );
}
