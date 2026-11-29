//! The ways `ashlar-people-nav` derives from cooked buildings, held against the template
//! game's own collision world: the baker's house, two storeys and a stair, and the
//! station's sections, cooked here from their recipes with their loose things, with no
//! content step.
//!
//! In the house every room is reached from the street door but the one its own open door
//! shuts in, no way meets a wall or a fitting, and the way from the street to a bedroom
//! goes in by the door and up the stair. On the station every room the crew go into is
//! reached and no way meets a wall or a fitting. A plan of each floor's walls, doorways
//! and ways is written to `target/review/nav/` for a person to look at.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    reason = "a test over cooked buildings, where a failure is the test failing, drawing a \
              plan a few floors high"
)]

use std::{collections::BTreeMap, fmt::Write as _, sync::OnceLock};

use ashlar::{CookedBuilding, glam::DVec3};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_people_nav::{BuildingNav, End, NavPortal, NavSolid, Navigator, RoomNavBuilder, Walker};
use bevy::math::{Affine3A, Vec2, Vec3, Vec3Swizzles};
use integration_content::houses::{self, House};
use integration_game::walk::{CollisionWorld, WalkerSettings};

/// A person's half width at the hips and shoulders: the walk tests' own.
const HALF_WIDTH: f32 = 0.2;

/// How far to the right of a way the hamlet's people keep.
const LANE: f32 = 0.3;

fn cook(building: &ashlar::Building) -> CookedBuilding {
    let meshed = mesh_building(building, &ManifoldMesher::default()).expect("meshes");
    let bytes = ashlar::BakedBuilding::from_meshed(meshed)
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .expect("cooks");
    CookedBuilding::read(&bytes).expect("reads back")
}

/// The baker's house, cooked, and each of its loose things' files by path.
struct Cooked {
    house: House,
    building: CookedBuilding,
    things: BTreeMap<String, CookedBuilding>,
}

fn baker() -> &'static Cooked {
    static BAKER: OnceLock<Cooked> = OnceLock::new();
    BAKER.get_or_init(|| {
        let site = houses::site("house-baker").expect("the baker's site");
        let house = House::new(site).expect("the baker's house");
        let building = cook(&house.building);
        let things = house
            .things
            .iter()
            .map(|file| (file.path.clone(), cook(&file.building)))
            .collect();
        Cooked {
            house,
            building,
            things,
        }
    })
}

/// The ways of the baker's house, its loose things in the way.
fn nav() -> &'static BuildingNav {
    static NAV: OnceLock<BuildingNav> = OnceLock::new();
    NAV.get_or_init(|| {
        let cooked = baker();
        let mut builder = RoomNavBuilder::from_cooked(&cooked.building).lane(LANE);
        for thing in &cooked.building.things {
            builder = builder.thing(thing.pose, &cooked.things[&thing.asset]);
        }
        builder.build().expect("the ways")
    })
}

/// The ways of the baker's house as they would be with every door's leaf out of the way.
fn leafless() -> BuildingNav {
    let cooked = baker();
    let building = &cooked.building;
    let portals: Vec<NavPortal> = building
        .portals
        .iter()
        .map(NavPortal::from_cooked)
        .collect();
    let mut builder = RoomNavBuilder::new(&building.rooms, &portals).lane(LANE);
    for group in &building.levels[0].groups {
        if let Some(storey) = group.storey {
            builder = builder.group_storey(group.id.clone(), storey);
        }
    }
    let solids = building
        .colliders()
        .into_iter()
        .map(|c| (ashlar::Pose::default(), c));
    let things = building.things.iter().flat_map(|thing| {
        cooked.things[&thing.asset]
            .colliders()
            .into_iter()
            .map(move |c| (thing.pose, c))
    });
    for (pose, collider) in solids.chain(things) {
        builder = builder.solid(NavSolid {
            points: collider
                .solid
                .vertices
                .iter()
                .map(|p| pose.transform_point(*p).as_vec3())
                .collect(),
        });
    }
    builder.build().expect("the ways")
}

/// The house as the game's walker meets it, every door open and every other joint where
/// the house puts it.
fn world() -> &'static CollisionWorld {
    static WORLD: OnceLock<CollisionWorld> = OnceLock::new();
    WORLD.get_or_init(|| {
        let cooked = baker();
        let soft = WalkerSettings::default().soft_sphere;
        let mut world = CollisionWorld::new();
        let open = |cooked: &CookedBuilding, joint: usize| {
            let joint = &cooked.joints[joint];
            match joint.kind.limits() {
                Some([low, high]) if !joint.closes.is_empty() => {
                    if high.abs() >= low.abs() {
                        high
                    } else {
                        low
                    }
                }
                _ => joint.initial,
            }
        };
        world.add_cooked(
            1,
            &cooked.building,
            Affine3A::IDENTITY,
            |joint| open(&cooked.building, joint),
            soft,
        );
        for (owner, thing) in cooked.building.things.iter().enumerate() {
            let file = &cooked.things[&thing.asset];
            world.add_cooked(
                owner as u64 + 2,
                file,
                Affine3A::from_rotation_translation(
                    thing.pose.rotation.as_quat(),
                    thing.pose.translation.as_vec3(),
                ),
                |joint| file.joints[joint].initial,
                soft,
            );
        }
        world
    })
}

/// Where a person walking the line from `a` to `b` meets something that stands still:
/// rays along it at the walk tests' heights over the line, down its middle and at either
/// side.
fn blocked(world: &CollisionWorld, a: Vec3, b: Vec3) -> Option<(f32, f32)> {
    let along = b - a;
    let length = along.length();
    if length < 1e-3 {
        return None;
    }
    let flat = Vec2::new(along.x, along.z).normalize_or(Vec2::X);
    let side = Vec3::new(-flat.y, 0.0, flat.x);
    // Up a flight the shin's ray would meet the treads it climbs.
    let heights: &[f32] = if along.y.abs() > 0.05 {
        &[0.6, 0.9, 1.45]
    } else {
        &[0.25, 0.9, 1.45]
    };
    for &height in heights {
        for offset in [-HALF_WIDTH, 0.0, HALF_WIDTH] {
            let start = a + side * offset + Vec3::Y * height;
            if let Some(hit) = world.cast_ray(start, along / length, length) {
                return Some((height, hit.distance));
            }
        }
    }
    None
}

/// The convex outline of `points`, for drawing a proxy's cut.
fn outline(mut points: Vec<Vec2>) -> Vec<Vec2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup_by(|a, b| a.distance(*b) < 1e-5);
    if points.len() < 3 {
        return points;
    }
    let turn = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let mut hull: Vec<Vec2> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        let order: Vec<Vec2> = if pass == 0 {
            points.clone()
        } else {
            points.iter().rev().copied().collect()
        };
        for p in order {
            while hull.len() >= start + 2
                && turn(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

fn node(nav: &BuildingNav, n: u16) -> Vec3 {
    nav.ways.nodes_3d()[usize::from(n)]
}

/// The street door's node outside: the one a step out from the doorway the report names
/// first.
fn street_end() -> Vec3 {
    let [x, z] = baker().house.doorstep_plan();
    Vec3::new(x as f32, 0.0, z as f32)
}

#[test]
fn every_room_of_the_house_is_reached_from_the_street_door() {
    let nav = nav();
    let door = baker().house.street_door().id.clone();
    let (_, entrance) = nav
        .portal_nodes
        .iter()
        .find(|(id, _)| *id == door)
        .unwrap_or_else(|| {
            panic!(
                "the street door {door} is no doorway: {:?}",
                nav.portal_nodes
            )
        });
    let mut faults = Vec::new();
    let shut_in: Vec<&str> = nav
        .room_nodes
        .iter()
        .filter(|(_, hub)| !nav.ways.nodes_joined(*entrance, **hub))
        .map(|(room, _)| room.as_str())
        .collect();
    // The living room's door opens into it, and stood open as far as it goes its leaf
    // ends 0.42 m short of the table there: too little for a body and a hand's breadth.
    // With every door's leaf out of the way, it is reached as the rest are.
    assert_eq!(
        shut_in,
        ["s0-living"],
        "the rooms the street door does not reach"
    );
    let leafless = leafless();
    let (_, entrance) = leafless
        .portal_nodes
        .iter()
        .find(|(id, _)| *id == door)
        .expect("the street door");
    for (room, hub) in &leafless.room_nodes {
        if !leafless.ways.nodes_joined(*entrance, *hub) {
            faults.push(format!("{room} is not reached from the street door"));
        }
    }
    // Every door the generator hung or left open is a doorway; no window is.
    let report = &baker().house.generated.report;
    for door in &report.doors {
        if !nav.portal_nodes.iter().any(|(id, _)| *id == door.id) {
            faults.push(format!("the door {} is no doorway", door.id));
        }
    }
    for window in &report.windows {
        if nav.portal_nodes.iter().any(|(id, _)| *id == window.id) {
            faults.push(format!("the window {} is a doorway", window.id));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn no_way_of_the_house_meets_a_wall_or_a_fitting() {
    let nav = nav();
    let world = world();
    let mut faults = Vec::new();
    for [a, b] in nav.ways.ways() {
        if let Some((height, along)) = blocked(world, node(nav, a), node(nav, b)) {
            faults.push(format!(
                "the way {a}-{b} from {} to {} meets something {along:.2} m along at {height} m",
                node(nav, a),
                node(nav, b)
            ));
        }
    }
    // The walk a person keeps to, right of the ways, between every hub and every other.
    let hubs: Vec<(&String, u16)> = nav.room_nodes.iter().map(|(k, v)| (k, *v)).collect();
    for (from, a) in &hubs {
        for (to, b) in &hubs {
            if a >= b || !nav.ways.nodes_joined(*a, *b) {
                continue;
            }
            let walk = nav.ways.walk(
                End::by_3d(node(nav, *a), *a),
                End::by_3d(node(nav, *b), *b),
                LANE,
            );
            let points = walk.points_3d();
            for pair in points.windows(2) {
                if let Some((height, along)) = blocked(world, pair[0], pair[1]) {
                    faults.push(format!(
                        "the walk from {from} to {to} goes from {} to {} through something {along:.2} m along at {height} m",
                        pair[0], pair[1]
                    ));
                }
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn the_way_upstairs_goes_in_by_the_door_and_up_the_stair() {
    let nav = nav();
    let house = &baker().house;
    let door = &house.street_door().id;
    let (_, entrance) = nav.portal_nodes.iter().find(|(id, _)| id == door).unwrap();
    let link = &house.generated.report.stair_links[0];
    let upper = house
        .generated
        .report
        .rooms
        .iter()
        .find(|room| room.storey == 1 && !room.id.starts_with("stair"))
        .map(|room| room.id.clone())
        .expect("a room upstairs");
    let goal = nav.room_nodes[&upper];
    let walk = nav.ways.walk(
        End::at_3d(street_end()),
        End::by_3d(node(nav, goal), goal),
        LANE,
    );
    let points = walk.points_3d();
    let passes = |at: Vec3, within: f32| points.iter().any(|p| p.distance(at) < within);
    assert!(
        passes(node(nav, *entrance), 0.05),
        "in by the street door: {points:?}"
    );
    assert!(
        (walk.height_at(walk.length()) - node(nav, goal).y).abs() < 1e-3,
        "up to the floor of {upper}"
    );
    // The flights the ways found are the generator's: the foot of the first and the head
    // of the last within a stride of where it says.
    let foot = link.foot.as_vec3();
    let head = link.head.as_vec3();
    assert!(
        passes(foot, 0.6),
        "by the stair's foot at {foot}: {points:?}"
    );
    assert!(passes(head, 0.6), "and its head at {head}: {points:?}");
    let landing = link.landing.as_vec3();
    assert!(
        points
            .iter()
            .any(|p| (p.y - (landing.y - 0.05)).abs() < 0.1),
        "by the half landing at {landing}: {points:?}"
    );
}

#[test]
fn a_plan_of_the_house_and_its_ways_is_written() {
    let cooked = baker();
    let mut drawn = vec![(&cooked.building, ashlar::Pose::default())];
    for thing in &cooked.building.things {
        drawn.push((&cooked.things[&thing.asset], thing.pose));
    }
    plan("house-baker", nav(), &drawn, Some(street_end()));
}

/// The cut of each proxy of `drawn` at a body's heights over `floor`, door leaves where
/// they stand open, with the colour each is drawn in.
fn cuts(drawn: &[(&CookedBuilding, ashlar::Pose)], floor: f32) -> Vec<(Vec<Vec2>, &'static str)> {
    let mut out = Vec::new();
    for (index, (thing, pose)) in drawn.iter().enumerate() {
        let colour = if index == 0 { "#555555" } else { "#a0522d" };
        let mut solids: Vec<(Vec<Vec3>, &str)> = thing
            .colliders()
            .iter()
            .map(|collider| {
                let points = collider
                    .solid
                    .vertices
                    .iter()
                    .map(|p| pose.transform_point(*p).as_vec3())
                    .collect();
                (points, colour)
            })
            .collect();
        for (k, joint) in thing.joints.iter().enumerate() {
            let position = match joint.kind.limits() {
                Some([low, high]) if !joint.closes.is_empty() => {
                    if high.abs() >= low.abs() {
                        high
                    } else {
                        low
                    }
                }
                _ => joint.initial,
            };
            let at = pose.compose(thing.joint_pose(k, position));
            for collider in thing.joint_colliders(k) {
                let points = collider
                    .solid
                    .vertices
                    .iter()
                    .map(|p| at.transform_point(*p).as_vec3())
                    .collect();
                solids.push((points, "#d4a017"));
            }
        }
        for (points, colour) in solids {
            for rise in Walker::PERSON.heights {
                let at = floor + rise;
                let mut cut: Vec<Vec2> = Vec::new();
                for (i, a) in points.iter().enumerate() {
                    for b in &points[i + 1..] {
                        if (a.y - at) * (b.y - at) < 0.0 {
                            let p = a.lerp(*b, (at - a.y) / (b.y - a.y));
                            cut.push(Vec2::new(p.x, p.z));
                        }
                    }
                }
                let cut = outline(cut);
                if cut.len() >= 3 {
                    out.push((cut, colour));
                }
            }
        }
    }
    out
}

/// Writes `target/review/nav/<name>.svg`: a plan of each floor of `drawn`, the first its
/// building and the rest its loose things, with its rooms, what stands in the way, its
/// portals (doorways green) and `nav`'s ways, hubs red and narrows black.
fn plan(
    name: &str,
    nav: &BuildingNav,
    drawn: &[(&CookedBuilding, ashlar::Pose)],
    street: Option<Vec3>,
) {
    let building = drawn[0].0;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/review/nav");
    std::fs::create_dir_all(&dir).unwrap();
    let mut floors: Vec<f32> = building
        .rooms
        .iter()
        .map(|room| room.pose.translation.y as f32)
        .collect();
    floors.sort_by(f32::total_cmp);
    floors.dedup_by(|a, b| (*a - *b).abs() < 0.02);
    let [low, high] = building.bounds;
    let (low, high) = (low.as_vec3(), high.as_vec3());
    let scale = 60.0;
    let pad = 1.5;
    let width = (high.x - low.x + 2.0 * pad) * scale;
    let depth = (high.z - low.z + 2.0 * pad) * scale;
    let mut svg = String::new();
    write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.0}\" height=\"{:.0}\">\
         <rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>",
        width,
        depth * floors.len() as f32
    )
    .unwrap();
    let ring_of = |points: &[Vec2], map: &dyn Fn(Vec2) -> (f32, f32)| -> String {
        points
            .iter()
            .map(|p| {
                let (u, v) = map(*p);
                format!("{u:.1},{v:.1}")
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    for (panel, floor) in floors.iter().enumerate() {
        let y0 = panel as f32 * depth;
        let map = |p: Vec2| {
            (
                (p.x - low.x + pad) * scale,
                y0 + (p.y - low.z + pad) * scale,
            )
        };
        for room in building
            .rooms
            .iter()
            .filter(|room| (room.pose.translation.y as f32 - floor).abs() < 0.02)
        {
            let ring: Vec<[f64; 2]> = if room.outline.len() >= 3 {
                room.outline.clone()
            } else {
                vec![
                    [0.0, 0.0],
                    [room.size[0], 0.0],
                    [room.size[0], room.size[2]],
                    [0.0, room.size[2]],
                ]
            };
            let points: Vec<Vec2> = ring
                .iter()
                .map(|&[x, z]| {
                    room.pose
                        .transform_point(DVec3::new(x, 0.0, z))
                        .as_vec3()
                        .xz()
                })
                .collect();
            write!(
                svg,
                "<polygon points=\"{}\" fill=\"#f3efe4\" stroke=\"#c9bfa6\" stroke-width=\"1\"/>",
                ring_of(&points, &map)
            )
            .unwrap();
        }
        for (cut, colour) in cuts(drawn, *floor) {
            write!(
                svg,
                "<polygon points=\"{}\" fill=\"{colour}\" fill-opacity=\"0.35\" stroke=\"{colour}\" stroke-width=\"1\"/>",
                ring_of(&cut, &map)
            )
            .unwrap();
        }
        for portal in &building.portals {
            let bottom = portal
                .corners
                .iter()
                .map(|c| c[1] as f32)
                .fold(f32::INFINITY, f32::min);
            if bottom < floor - 0.3 || bottom > floor + 2.0 {
                continue;
            }
            let (a, b) = (
                map(Vec2::new(
                    portal.corners[0][0] as f32,
                    portal.corners[0][2] as f32,
                )),
                map(Vec2::new(
                    portal.corners[1][0] as f32,
                    portal.corners[1][2] as f32,
                )),
            );
            let way = nav
                .portal_nodes
                .iter()
                .any(|(id, _)| id.ends_with(&portal.id));
            write!(
                svg,
                "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{}\" stroke-width=\"5\"/>",
                a.0,
                a.1,
                b.0,
                b.1,
                if way { "#2e8b57" } else { "#9aa0a6" }
            )
            .unwrap();
        }
        let on = |p: Vec3| (p.y - floor).abs() < 0.3;
        for [a, b] in nav.ways.ways() {
            let (pa, pb) = (node(nav, a), node(nav, b));
            if !on(pa) && !on(pb) {
                continue;
            }
            let (u, v) = (map(pa.xz()), map(pb.xz()));
            let colour = if (pa.y - pb.y).abs() > 0.3 {
                "#d2691e"
            } else {
                "#1e5bd2"
            };
            write!(
                svg,
                "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{colour}\" stroke-width=\"2\"/>",
                u.0, u.1, v.0, v.1
            )
            .unwrap();
        }
        for (k, p) in nav.ways.nodes_3d().iter().enumerate() {
            if !on(*p) {
                continue;
            }
            let (u, v) = map(p.xz());
            let hub = nav.room_nodes.values().any(|hub| usize::from(*hub) == k);
            let (r, colour) = if hub {
                (6.0, "#c2185b")
            } else if nav.ways.is_narrow(k as u16) {
                (4.0, "#000000")
            } else {
                (4.0, "#1e5bd2")
            };
            write!(
                svg,
                "<circle cx=\"{u:.1}\" cy=\"{v:.1}\" r=\"{r}\" fill=\"{colour}\"/>"
            )
            .unwrap();
        }
        if let Some(street) = street {
            let (sx, sy) = map(street.xz());
            write!(
                svg,
                "<circle cx=\"{sx:.1}\" cy=\"{sy:.1}\" r=\"7\" fill=\"none\" stroke=\"#2e8b57\" stroke-width=\"2\"/>"
            )
            .unwrap();
        }
        write!(
            svg,
            "<text x=\"10\" y=\"{:.0}\" font-size=\"16\" font-family=\"sans-serif\">floor at {floor:.2} m</text>",
            y0 + 20.0
        )
        .unwrap();
    }
    svg.push_str("</svg>");
    std::fs::write(dir.join(format!("{name}.svg")), svg).unwrap();
}

/// The station's sections cooked from their recipes, each with its loose things' files.
fn station() -> &'static Vec<(String, CookedBuilding, BTreeMap<String, CookedBuilding>)> {
    static STATION: OnceLock<Vec<(String, CookedBuilding, BTreeMap<String, CookedBuilding>)>> =
        OnceLock::new();
    STATION.get_or_init(|| {
        integration_content::station::sections()
            .expect("the station builds")
            .iter()
            .map(|section| {
                let things = section
                    .things
                    .iter()
                    .map(|file| (file.path.clone(), cook(&file.building)))
                    .collect();
                (section.id.to_owned(), cook(&section.building), things)
            })
            .collect()
    })
}

/// The ways of the station's sections, the rooms the crew do not go into left out.
fn station_nav() -> &'static BuildingNav {
    static NAV: OnceLock<BuildingNav> = OnceLock::new();
    NAV.get_or_init(|| {
        let mut builder = RoomNavBuilder::new(&[], &[]).lane(0.35);
        for (id, building, things) in station() {
            builder = builder.building(building, ashlar::Pose::default(), &format!("{id}/"));
            for thing in &building.things {
                builder = builder.thing(thing.pose, &things[&thing.asset]);
            }
            for room in ["collar", "airlock", "head"] {
                builder = builder.without_room(format!("{id}/{room}"));
            }
        }
        builder.build().expect("the ways")
    })
}

#[test]
#[ignore = "cooks the station's sections, two minutes in a debug build"]
fn the_station_s_ways_reach_every_room_and_meet_no_wall_or_fitting() {
    let nav = station_nav();
    let soft = WalkerSettings::default().soft_sphere;
    let mut world = CollisionWorld::new();
    let mut owner = 0;
    for (_, building, things) in station() {
        owner += 1;
        let open = |joint: usize| {
            let joint = &building.joints[joint];
            match joint.kind.limits() {
                Some([low, high]) if !joint.closes.is_empty() => {
                    if high.abs() >= low.abs() {
                        high
                    } else {
                        low
                    }
                }
                _ => joint.initial,
            }
        };
        world.add_cooked(owner, building, Affine3A::IDENTITY, open, soft);
        for thing in &building.things {
            owner += 1;
            let file = &things[&thing.asset];
            world.add_cooked(
                owner,
                file,
                Affine3A::from_rotation_translation(
                    thing.pose.rotation.as_quat(),
                    thing.pose.translation.as_vec3(),
                ),
                |joint| file.joints[joint].initial,
                soft,
            );
        }
    }
    let mut faults = Vec::new();
    let hab = nav.room_nodes["station-hab/corridor"];
    for (room, hub) in &nav.room_nodes {
        if !nav.ways.nodes_joined(hab, *hub) {
            faults.push(format!("{room} is not reached from the hab's corridor"));
        }
    }
    for [a, b] in nav.ways.ways() {
        if let Some((height, along)) = blocked(&world, node(nav, a), node(nav, b)) {
            faults.push(format!(
                "the way {a}-{b} from {} to {} meets something {along:.2} m along at {height} m",
                node(nav, a),
                node(nav, b)
            ));
        }
    }
    eprintln!(
        "{} nodes, {} ways, {} doorways",
        nav.ways.node_count(),
        nav.ways.ways().len(),
        nav.portal_nodes.len(),
    );
    for (id, building, things) in station() {
        let mut drawn = vec![(building, ashlar::Pose::default())];
        for thing in &building.things {
            drawn.push((&things[&thing.asset], thing.pose));
        }
        plan(&format!("station-{id}"), nav, &drawn, None);
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
