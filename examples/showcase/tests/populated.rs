//! The populated places: the gallery scenes, the rules and the hand-dressed buildings.
#![allow(
    clippy::cast_possible_truncation,
    reason = "positions on a micrometre grid"
)]

use std::collections::BTreeMap;

use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::things::{self, Style};
use ashlar_showcase::{Scene, building, scenes};

/// The elements of a meshed building whose triangles do not close: each directed edge between
/// two positions (to a micrometre) has one twin running the other way. An element split into an
/// outer and a cut batch is judged whole.
fn open_elements(meshed: &ashlar::MeshedBuilding) -> Vec<String> {
    let key = |p: ashlar::glam::DVec3| [p.x, p.y, p.z].map(|v| (v * 1e6).round() as i64);
    let mut open = Vec::new();
    for (part, elements) in &meshed.parts {
        let mut by_id: BTreeMap<&str, BTreeMap<([i64; 3], [i64; 3]), i32>> = BTreeMap::new();
        for element in elements {
            let edges = by_id.entry(element.id.as_str()).or_default();
            let mesh = &element.mesh;
            for corners in mesh.corners() {
                let points = corners.map(|index| key(mesh.positions[index]));
                for k in 0..3 {
                    let (a, b) = (points[k], points[(k + 1) % 3]);
                    if a != b {
                        *edges.entry((a, b)).or_default() += 1;
                    }
                }
            }
        }
        for (id, edges) in by_id {
            let unmatched = edges
                .iter()
                .filter(|((a, b), count)| edges.get(&(*b, *a)).copied().unwrap_or(0) != **count)
                .count();
            if unmatched > 0 {
                open.push(format!("{part}/{id}: {unmatched} edges without a twin"));
            }
        }
    }
    open
}

/// Each gallery scene's level-0 unique triangles may be this many: what it measured when it
/// was written (22,656, 38,888, 20,500 and 32,960), and a tenth over.
const SCENE_BUDGETS: [(&str, Scene, usize); 4] = [
    ("things-kitchen", Scene::ThingsKitchen, 24_900),
    ("things-yard", Scene::ThingsYard, 42_800),
    ("things-keep", Scene::ThingsKeep, 22_600),
    ("things-hab", Scene::ThingsHab, 36_300),
];

/// Each gallery scene builds, every element of it meshes to a closed solid (a cut batch, half
/// of a split element, aside), and its level-0 unique triangles stay within its budget.
#[test]
fn each_gallery_scene_meshes_closed_within_its_budget() {
    let mut wrong = Vec::new();
    for (name, scene, budget) in SCENE_BUDGETS {
        let built = building(scene).unwrap_or_else(|e| panic!("{name}: {}: {}", e.path, e.reason));
        let meshed = mesh_building(&built, &ManifoldMesher::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut unique = 0;
        for elements in meshed.parts.values() {
            unique += elements
                .iter()
                .map(|e| e.mesh.triangle_count())
                .sum::<usize>();
        }
        wrong.extend(
            open_elements(&meshed)
                .into_iter()
                .map(|open| format!("{name}: {open}")),
        );
        for group in &meshed.groups {
            for batch in &group.batches {
                unique += batch.mesh.triangle_count();
            }
        }
        println!("{name}: {unique} unique triangles at level 0, budget {budget}");
        if unique > budget {
            wrong.push(format!("{name}: {unique} triangles, over its {budget}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The roles an arrangement names.
fn roles(arrangement: &ashlar_things::Arrangement) -> Vec<String> {
    use ashlar_things::Arrangement;
    match arrangement {
        Arrangement::Row { role, .. }
        | Arrangement::Stack { role, .. }
        | Arrangement::Single { role, .. } => vec![role.clone()],
        Arrangement::Settings {
            setting, centre, ..
        } => setting
            .iter()
            .map(|item| item.role.clone())
            .chain(centre.iter().cloned())
            .collect(),
        Arrangement::Scatter { roles, .. }
        | Arrangement::Pile { roles, .. }
        | Arrangement::Lean { roles, .. }
        | Arrangement::Hang { roles, .. }
        | Arrangement::Fill { roles, .. } => roles.iter().map(|(role, _)| role.clone()).collect(),
    }
}

/// Every role a populate rule names, for every occupation at the ends and middle of the
/// wealth and tidiness ranges, is one the household's kit has a family for.
#[test]
fn every_rule_names_roles_the_kit_has() {
    use ashlar_showcase::things::rules::{
        OCCUPATIONS, content_rules, floor_rules, household_kit, surface_rules, wall_rules,
    };
    use ashlar_things::Household;
    let mut missing = std::collections::BTreeSet::new();
    let mut seen = 0;
    for style in [Style::Village, Style::Scifi] {
        for occupation in &OCCUPATIONS {
            for wealth in [0.05, 0.5, 0.95] {
                for tidiness in [0.05, 0.5, 0.95] {
                    let household = Household::new(occupation.id, wealth, tidiness, 1);
                    let kit = household_kit(style, &household);
                    let arrangements: Vec<ashlar_things::Arrangement> =
                        surface_rules(style, &household)
                            .into_iter()
                            .map(|r| r.arrangement)
                            .chain(
                                floor_rules(style, &household)
                                    .into_iter()
                                    .map(|r| r.arrangement),
                            )
                            .chain(
                                wall_rules(style, &household)
                                    .into_iter()
                                    .map(|r| r.arrangement),
                            )
                            .chain(
                                content_rules(style, &household)
                                    .into_iter()
                                    .map(|r| r.arrangement),
                            )
                            .collect();
                    for arrangement in &arrangements {
                        for role in roles(arrangement) {
                            seen += 1;
                            if kit.get(&role).is_none() {
                                missing.insert(format!("{style:?} {}: {role}", occupation.id));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(seen > 1000, "only {seen} roles were looked at");
    assert!(missing.is_empty(), "{missing:?}");
}

/// The keep yard keeps what the play layer acts on: its three breakable crates and its wall
/// breach, the keep's gate leaves and postern on their hinges, the yard's sliding gate, and the
/// keep's chests and shelf.
#[test]
fn the_keep_yard_keeps_its_breakables_and_gate() {
    let yard = building(Scene::KeepYard).expect("the keep yard builds");
    let mut wrong = Vec::new();
    for (instance, element, breaks) in [
        ("crate-1", "body", true),
        ("crate-2", "body", true),
        ("crate-3", "body", true),
        ("breach", "wall", true),
        ("armoury_chest_a", "chest_body", false),
        ("armoury_chest_b", "chest_body", false),
        ("chamber_chest", "chest_body", false),
        ("solar_shelf", "carcass", false),
    ] {
        let Some(found) = yard.instance(instance) else {
            wrong.push(format!("no instance {instance}"));
            continue;
        };
        let part = yard.part(&found.part).expect("an instance's part");
        match part.elements.iter().find(|e| e.id == element) {
            None => wrong.push(format!("{instance} has no {element}")),
            Some(e) if breaks && e.fracture.is_none() => {
                wrong.push(format!("{instance}.{element} does not break"));
            }
            Some(_) => {}
        }
    }
    for (instance, joint) in [
        ("gate", "leaf-west"),
        ("gate", "leaf-east"),
        ("postern", "leaf"),
        ("yard_gate", "slide"),
    ] {
        let Some(found) = yard.instance(instance) else {
            wrong.push(format!("no instance {instance}"));
            continue;
        };
        let part = yard.part(&found.part).expect("an instance's part");
        if !part.joints.iter().any(|j| j.id == joint) {
            wrong.push(format!("{instance} has no joint {joint}"));
        }
    }
    // And the yard is dressed: its brazier, woodpile, cart, barrels, trough and heaps.
    let dressed = ashlar_showcase::yard::things().expect("the yard's things");
    for id in [
        "yard-brazier",
        "yard-woodpile",
        "yard-handcart",
        "yard-trough",
    ] {
        if yard.instance(id).is_none() {
            wrong.push(format!("the yard has no {id}"));
        }
    }
    assert!(dressed.len() >= 10, "{} yard things", dressed.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Every hand-dressed place keeps its things out of each other (past 2 mm) and out of its
/// rooms' walls (past 5 mm): the cottage, the keep, the keep yard and the four gallery scenes.
#[test]
fn no_hand_placement_stands_in_a_wall_or_another() {
    use ashlar_showcase::{cottage, keep, yard};
    use ashlar_things::{outside_rooms, overlaps};
    let kit = things::kit(Style::Village);
    let mut places: Vec<(
        String,
        Vec<ashlar_things::Placement>,
        Vec<ashlar::furnish::FurnishRoom>,
        ashlar_things::Kit,
    )> = Vec::new();
    let built = cottage::building().expect("the cottage builds");
    places.push((
        "cottage".into(),
        cottage::things(&built).expect("its things"),
        cottage::rooms(),
        kit.clone(),
    ));
    let built = keep::building().expect("the keep builds");
    places.push((
        "keep".into(),
        keep::things(&built).expect("its things"),
        keep::rooms(),
        kit.clone(),
    ));
    places.push((
        "keep-yard".into(),
        yard::things().expect("its things"),
        Vec::new(),
        kit.clone(),
    ));
    for name in scenes::NAMES {
        let staged =
            scenes::staged(name).unwrap_or_else(|e| panic!("{name}: {}: {}", e.path, e.reason));
        places.push((name.into(), staged.placements, staged.rooms, staged.kit));
    }
    let mut wrong = Vec::new();
    for (name, placements, rooms, kit) in &places {
        for (a, b, depth) in overlaps(placements, kit, 0.002) {
            wrong.push(format!(
                "{name}: {a} and {b} pass {depth:.4} m into each other"
            ));
        }
        for (id, depth) in outside_rooms(placements, rooms, kit, 0.005) {
            wrong.push(format!("{name}: {id} is {depth:.4} m into a wall"));
        }
        println!("{name}: {} things", placements.len());
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// How far two convex plan quads pass into each other: the least overlap of their shadows on
/// the normals of their edges, or nothing when one of those parts them.
fn quad_depth(a: &[[f64; 2]; 4], b: &[[f64; 2]; 4]) -> f64 {
    use ashlar::glam::DVec2;
    let (a, b) = (a.map(DVec2::from_array), b.map(DVec2::from_array));
    let mut depth = f64::INFINITY;
    for quad in [&a, &b] {
        for k in 0..4 {
            let normal = (quad[(k + 1) % 4] - quad[k]).perp().normalize_or_zero();
            if normal == DVec2::ZERO {
                continue;
            }
            let span = |q: &[DVec2; 4]| {
                q.iter()
                    .map(|p| p.dot(normal))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                        (lo.min(d), hi.max(d))
                    })
            };
            let ((a0, a1), (b0, b1)) = (span(&a), span(&b));
            depth = depth.min(a1.min(b1) - a0.max(b0));
        }
    }
    depth.max(0.0)
}

/// The cottage's, the keep's and the keep yard's hand dressing keeps clear of their doors and
/// their furniture. Their rooms are read back from the buildings as a furnisher would have left
/// them (the yard as one open room round the keep): no thing on a floor stands in a door's
/// swing or approach (`check`), every room but the yard is still walkable by the walker, and no
/// thing on a floor passes more than 5 mm into a piece of furniture or, in the yard, into a wall
/// or the gate. The post mill stands on its trestle's feet, which carry no collider, so a thing
/// under its body is not seen.
#[test]
fn the_hand_dressing_keeps_clear_of_doors_and_furniture() {
    use ashlar_showcase::{cottage, keep, parametric, yard};
    use ashlar_things::{check, plan_quad, walkable};
    let kit = things::kit(Style::Village);
    let mut wrong = Vec::new();
    let cottage = cottage::building().expect("the cottage builds");
    let keep = keep::building().expect("the keep builds");
    // The keep yard is one open room round the keep, turned with it as its things are: its
    // walls, mill, gate and the keep itself are what its things keep out of.
    let yard = yard::building().expect("the yard builds");
    let turn = yard::keep_pose();
    let mut yard_things = yard::things().expect("its things");
    for placement in &mut yard_things {
        placement.pose = turn.compose(placement.pose);
        placement.room = Some("yard".into());
    }
    let yard_room = ashlar::furnish::FurnishRoom {
        id: "yard".into(),
        kind: ashlar::furnish::RoomKind::Hall,
        group: None,
        ring: [[-16.0, -10.0], [12.0, -10.0], [12.0, 8.0], [-16.0, 8.0]]
            .map(|[x, z]| {
                let p = turn.transform_point(ashlar::glam::DVec3::new(x, 0.0, z));
                [p.x, p.z]
            })
            .to_vec(),
        floor: 0.0,
        height: 20.0,
        openings: Vec::new(),
    };
    let places = [
        (
            "cottage",
            &cottage,
            cottage::things(&cottage).expect("its things"),
            cottage::rooms(),
        ),
        (
            "keep",
            &keep,
            keep::things(&keep).expect("its things"),
            keep::rooms(),
        ),
        ("keep-yard", &yard, yard_things, vec![yard_room]),
    ];
    for (name, building, placements, rooms) in &places {
        let furnished = parametric::hand_furnished(building, rooms);
        let doors: usize = furnished.iter().map(|room| room.approach.len()).sum();
        let pieces: usize = furnished.iter().map(|room| room.placed.len()).sum();
        println!("{name}: {doors} door approaches, {pieces} pieces");
        if let Err(error) = check(placements, &kit, building, &furnished) {
            wrong.push(format!("{name}: {}: {}", error.path, error.reason));
        }
        for (room, furnished) in rooms.iter().zip(&furnished) {
            // The yard is open ground round the keep: its approaches are the keep's doors, which
            // the keep's own rooms are walked to.
            let walk = if *name == "keep-yard" {
                Ok(())
            } else {
                walkable(
                    room,
                    furnished,
                    &building.recipe().parts,
                    placements,
                    &kit,
                    parametric::WALKER[0],
                    parametric::WALKER[1],
                )
            };
            if let Err(error) = walk {
                wrong.push(format!("{name}: {}: {}", error.path, error.reason));
            }
            for placement in placements
                .iter()
                .filter(|p| p.host.is_none() && p.room.as_deref() == Some(room.id.as_str()))
            {
                if (placement.pose.translation.y - room.floor).abs() > 0.05 {
                    continue;
                }
                let family = kit.get(&placement.family).expect("a family of the kit");
                let quad = plan_quad(family.footprint(&placement.request), placement.pose)
                    .map(|p| p.to_array());
                for piece in &furnished.placed {
                    let depth = quad_depth(&quad, &piece.footprint);
                    if depth > 0.005 {
                        wrong.push(format!(
                            "{name}: {} stands {depth:.3} m into {}",
                            placement.id, piece.instance
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
