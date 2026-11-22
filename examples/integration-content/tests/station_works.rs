//! The station's works: it builds the same twice, its kit meshes closed, its
//! doors shut their doorways, its rooms are sealed against the void, a
//! walker reaches every door and waypoint, its things keep apart and out of
//! the walls, hydroponics and engineering are as full as the design asks,
//! and nothing a walker could stand on in either stands above a jump.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "ray counts and metres in renderer floats"
)]

use std::collections::BTreeMap;

use ashlar::glam::{DVec3, Vec3};
use ashlar::occlusion::OccluderBvh;
use ashlar::{Building, CookedBuilding, Instance, Part, TriangleMesh};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::scifi::station::{self as kit, engineering, hydro};
use ashlar_things::{Disposition, outside_rooms, overlaps, walkable};
use integration_content::populated;
use integration_content::station::{self, Section, crew, works};

fn sections() -> Vec<Section> {
    station::sections().expect("the station builds")
}

fn works_of(sections: &[Section]) -> &Section {
    sections
        .iter()
        .find(|section| section.id == works::ID)
        .expect("the works is built")
}

fn room<'a>(section: &'a Section, id: &str) -> &'a ashlar::furnish::FurnishRoom {
    section
        .rooms
        .iter()
        .find(|room| room.id == id)
        .unwrap_or_else(|| panic!("no room {id}"))
}

#[test]
fn the_works_builds_the_same_twice() {
    let a = works::build().expect("builds").expect("built");
    let b = works::build().expect("builds").expect("built");
    assert!(
        a.building.recipe() == b.building.recipe(),
        "two builds of the works differ"
    );
    assert_eq!(a.placements, b.placements);
    assert_eq!(a.things.len(), b.things.len());
}

/// `part` alone in a building with every slot the station binds.
fn alone(part: &Part) -> Building {
    let mut builder = Building::builder(format!("test:{}", part.id))
        .part(part.clone())
        .instance(Instance::new("it", &part.id));
    for (slot, key) in works::bindings() {
        builder = builder.material(slot, key);
    }
    builder.build().expect("the part builds alone")
}

/// The edges `meshes` leave open at a micrometre: an edge is open unless as
/// many triangles run it one way as the other.
fn open_edges(meshes: &[&TriangleMesh]) -> usize {
    let key = |p: DVec3| [p.x, p.y, p.z].map(|v| (v * 1e6).round() as i64);
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for mesh in meshes {
        for corners in mesh.corners() {
            let points = corners.map(|index| key(mesh.positions[index]));
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (from, to) = (points[a], points[b]);
                if from < to {
                    *edges.entry((from, to)).or_default() += 1;
                } else if to < from {
                    *edges.entry((to, from)).or_default() -= 1;
                }
            }
        }
    }
    edges.values().filter(|count| **count != 0).count()
}

#[test]
fn every_works_kit_piece_meshes_closed() {
    let mut pieces = hydro::pieces().expect("hydroponics' kit validates");
    pieces.extend(engineering::pieces().expect("engineering's kit validates"));
    assert!(pieces.len() >= 13, "{} pieces", pieces.len());
    let mut open = Vec::new();
    for part in &pieces {
        let meshed = mesh_building(&alone(part), &ManifoldMesher::default())
            .unwrap_or_else(|error| panic!("{} does not mesh: {error}", part.id));
        for elements in meshed.parts.values() {
            let mut by_id: BTreeMap<&str, Vec<&TriangleMesh>> = BTreeMap::new();
            for element in elements {
                assert!(
                    element.mesh.triangle_count() > 0,
                    "{}/{} meshes empty",
                    part.id,
                    element.id
                );
                by_id
                    .entry(element.id.as_str())
                    .or_default()
                    .push(&element.mesh);
            }
            for (id, meshes) in by_id {
                let edges = open_edges(&meshes);
                if edges > 0 {
                    open.push(format!("{}/{id}: {edges} open edges", part.id));
                }
            }
        }
    }
    assert_eq!(open, Vec::<String>::new(), "open elements");
    // What wears the kit's palette alone is what the kit's own tests mesh.
    let on_palette =
        hydro::parts().expect("validates").len() + engineering::parts().expect("validates").len();
    assert!(on_palette >= 6, "{on_palette} pieces on the palette alone");
    let all = kit::parts().expect("the kit validates");
    assert!(all.iter().any(|part| part.id == "station:breaker"));
}

#[test]
fn each_tool_is_a_hand_tool_of_three_to_nine_hundred_triangles_with_a_hook() {
    let kit = crew::kit();
    let family = kit.get("tool").expect("the kit plays a tool");
    assert_eq!(family.id(), "scifi:tool");
    for tool in ashlar_showcase::things::scifi_tools::TOOLS {
        for rest in ["flat", "hung"] {
            let request = ashlar_things::ThingRequest::seeded(3)
                .with_param("tool", ashlar_things::Value::Choice((*tool).into()))
                .with_state("rest", rest);
            let thing = family.make(&request).expect("made");
            let meshed =
                mesh_building(&alone(&thing.part), &ManifoldMesher::default()).expect("meshes");
            let triangles: usize = meshed
                .parts
                .values()
                .flatten()
                .filter(|element| element.id != "tool-light" && element.id != "tool-far")
                .map(|element| element.mesh.triangle_count())
                .sum();
            assert!(
                (300..=900).contains(&triangles),
                "{tool} {rest}: {triangles} triangles"
            );
            let [w, h, d] = family.footprint(&request);
            assert!(w.max(h).max(d) < 0.3, "{tool} {rest}: {w} x {h} x {d}");
            let hook = family.hook(&request).expect("a tool hangs from its eye");
            if rest == "hung" {
                // Hung, its eye is at the top of it.
                assert!(hook[1] > h * 0.85, "{tool}: its eye at {hook:?} of {h}");
            }
        }
    }
}

#[test]
fn every_works_door_slides_shut_over_its_own_doorway_in_a_cook() {
    let sections = sections();
    let works = works_of(&sections);
    let meshed = mesh_building(&works.building, &ManifoldMesher::default()).expect("meshes");
    let bytes = ashlar::BakedBuilding::from_meshed(meshed)
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .expect("the cook resolves every joint's portals");
    let cooked = CookedBuilding::read(&bytes).expect("reads back");
    let mut closed: BTreeMap<String, usize> = BTreeMap::new();
    for joint in cooked
        .joints
        .iter()
        .filter(|joint| joint.id.starts_with("leaf"))
    {
        assert_eq!(
            joint.closes.len(),
            1,
            "{} closes {:?}",
            joint.id,
            joint.closes
        );
        let portal = &cooked.portals[joint.closes[0] as usize];
        *closed.entry(portal.id.clone()).or_default() += 1;
    }
    for door in ["bulkhead-east", "hydro-door", "engineering-door"] {
        assert_eq!(closed.get(door), Some(&2), "{door}: {closed:?}");
    }
    let breaker = cooked
        .joints
        .iter()
        .find(|joint| joint.id == engineering::BREAKER.0)
        .expect("the breaker has its hinge");
    assert_eq!(
        breaker.closes,
        Vec::<u32>::new(),
        "the breaker shuts no doorway"
    );
}

/// `count` unit directions spread evenly over the sphere.
fn fibonacci(count: usize) -> Vec<Vec3> {
    let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    (0..count)
        .map(|k| {
            let y = 1.0 - 2.0 * (k as f32 + 0.5) / count as f32;
            let r = (1.0 - y * y).sqrt();
            let a = golden * k as f32;
            Vec3::new(r * a.cos(), y, r * a.sin())
        })
        .collect()
}

/// Where the sealed test stands an eye in each room, 1.5 m over the deck:
/// the tour's eyes and the far corners.
const EYES: [(&str, [f64; 2]); 13] = [
    ("corridor", [14.9, 0.0]),
    ("corridor", [21.0, 0.0]),
    ("corridor", [27.4, 0.0]),
    ("hydro", [21.0, 1.7]),
    ("hydro", [21.0, 7.3]),
    ("hydro", [16.0, 6.6]),
    ("hydro", [26.6, 6.6]),
    ("hydro", [24.0, 2.4]),
    ("engineering", [17.6, -1.7]),
    ("engineering", [23.5, -3.0]),
    ("engineering", [21.0, -7.6]),
    ("engineering", [15.6, -7.8]),
    ("engineering", [26.0, -5.25]),
];

#[test]
fn every_works_room_is_sealed_but_for_its_viewports() {
    let sections = sections();
    let works = works_of(&sections);
    let hull = station::hull::build(&sections).expect("the hull builds");
    let mesher = ManifoldMesher::default();
    let mut buildings: Vec<&Building> = sections.iter().map(|s| &s.building).collect();
    buildings.push(&hull);
    let bvhs: Vec<OccluderBvh> = buildings
        .into_iter()
        .map(|building| {
            OccluderBvh::from_meshed(&mesh_building(building, &mesher).expect("meshes"))
        })
        .collect();
    let rays = fibonacci(1024);
    let mut leaks = Vec::new();
    for (id, at) in EYES {
        let room = room(works, id);
        let eye = ashlar::glam::DVec2::from_array(at);
        let origin = Vec3::new(at[0] as f32, (room.floor + 1.5) as f32, at[1] as f32);
        let mut escaped = 0;
        for dir in &rays {
            if bvhs.iter().any(|bvh| bvh.any_hit(origin, *dir, 40.0)) {
                continue;
            }
            let through = room.openings.iter().filter(|o| !o.door).any(|o| {
                let normal = ashlar::glam::DVec2::from_array(o.inward);
                let flat = ashlar::glam::DVec2::new(f64::from(dir.x), f64::from(dir.z));
                let toward = flat.dot(normal);
                if toward >= 0.0 {
                    return false;
                }
                let centre = ashlar::glam::DVec2::from_array(o.at);
                let reach = (centre - eye).dot(normal) / toward;
                let crossing = eye + flat * reach;
                let up = 1.5 + f64::from(dir.y) * reach;
                let along = (crossing - centre).dot(normal.perp()).abs();
                along <= o.width * 0.5 + 0.02 && up >= o.sill - 0.02 && up <= o.head + 0.02
            });
            if !through {
                escaped += 1;
            }
        }
        if escaped > 0 {
            leaks.push(format!(
                "{id} at {at:?}: {escaped} of {} rays escape",
                rays.len()
            ));
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}

#[test]
fn a_walker_reaches_every_door_and_waypoint_and_no_thing_is_in_another_or_a_wall() {
    let sections = sections();
    let works = works_of(&sections);
    let kit = crew::kit();
    let furnished = works::furnished(&works.building, &works.rooms);
    let mut waypoints = 0;
    for (room, furnished_room) in works.rooms.iter().zip(&furnished.rooms) {
        waypoints += furnished_room.approach.len();
        walkable(
            room,
            furnished_room,
            &furnished.parts,
            &works.placements,
            &kit,
            crew::WALKER[0],
            crew::WALKER[1],
        )
        .unwrap_or_else(|error| panic!("{}: {error}", room.id));
    }
    // Four doors seen from the corridor, one from each side room, and the
    // waypoints.
    assert!(
        waypoints >= works::waypoints().len() + 6,
        "{waypoints} approach points"
    );
    let crossed = overlaps(
        &works.placements,
        &kit,
        ashlar_showcase::parametric::OVERLAP,
    );
    assert_eq!(crossed, Vec::new(), "things in each other");
    let walled = outside_rooms(
        &works.placements,
        &works.rooms,
        &kit,
        ashlar_showcase::parametric::INTO_WALL,
    );
    assert_eq!(walled, Vec::new(), "things in a wall");
}

#[test]
fn hydroponics_and_engineering_are_as_full_as_the_design_asks() {
    let sections = sections();
    let fills = populated::station(works_of(&sections));
    let fill = |id: &str| {
        fills
            .iter()
            .find(|fill| fill.room == id)
            .unwrap_or_else(|| panic!("no row for {id}"))
    };
    for (id, density, wall) in [("hydro", 0.35, 0.55), ("engineering", 0.25, 0.55)] {
        let row = fill(id);
        let found = row.density().unwrap_or(0.0);
        let share = row.wall_share().unwrap_or(0.0);
        println!(
            "{id}: {:.1} m2, {} floor things, {found:.2} a m2, {:.0} % wall, {:.2} m longest empty, {} of {} surfaces",
            row.area,
            row.floor_things,
            share * 100.0,
            row.longest_empty,
            row.filled,
            row.surfaces
        );
        assert!(found >= density, "{id}: {found:.3} things a square metre");
        assert!(
            share >= wall,
            "{id}: {:.0} % of the wall carries something",
            share * 100.0
        );
        assert!(row.filled >= 1, "{id}: no surface holds anything");
    }
}

/// A box's least and greatest corners.
type Box3 = [DVec3; 2];

/// Every solid a walker meets in the works: the cooked building's static
/// proxies, and each loose thing as its footprint's box.
fn solids(section: &Section) -> Vec<(String, Box3)> {
    let meshed = mesh_building(&section.building, &ManifoldMesher::default()).expect("meshes");
    let mut out: Vec<(String, Box3)> = meshed
        .colliders()
        .into_iter()
        .filter_map(|c| Some((format!("{}/{}", c.instance, c.element), c.solid.bounds()?)))
        .collect();
    let kit = crew::kit();
    for placement in &section.placements {
        let Some(family) = kit.get(&placement.family) else {
            continue;
        };
        let meta = ashlar::ThingMeta {
            kind: family.kind().to_owned(),
            ..ashlar::ThingMeta::default()
        };
        if works::disposition(placement, &meta) == Disposition::Merged {
            continue;
        }
        let corners =
            ashlar_things::footprint_corners(family.footprint(&placement.request), placement.pose);
        let lo = corners
            .iter()
            .copied()
            .reduce(DVec3::min)
            .expect("eight corners");
        let hi = corners
            .iter()
            .copied()
            .reduce(DVec3::max)
            .expect("eight corners");
        out.push((placement.id.as_str().to_owned(), [lo, hi]));
    }
    out
}

/// The highest a walker's jump and one riser carry it over the deck is
/// 1.35 m; the design keeps every top it could stand on to this.
const JUMP_LINE: f64 = 1.25;
/// The least a top measures across both ways for a foot to stand on it: a
/// tool on a peg or a pipe's flange is no top.
const FOOTHOLD: f64 = 0.15;
/// A walker's height, for whether a top has room over it.
const WALKER_HEIGHT: f64 = 1.8;

#[test]
fn nothing_a_walker_could_stand_on_in_hydroponics_or_engineering_is_above_a_jump() {
    let sections = sections();
    let works = works_of(&sections);
    let solids = solids(works);
    let mut high = Vec::new();
    for id in ["hydro", "engineering"] {
        let room = room(works, id);
        let ceiling = room.floor + room.height;
        for (name, [lo, hi]) in &solids {
            let top = hi.y;
            let middle = (*lo + *hi) * 0.5;
            if top <= room.floor + JUMP_LINE
                || top + WALKER_HEIGHT > ceiling
                || (hi.x - lo.x).min(hi.z - lo.z) < FOOTHOLD
                || !inside(&room.ring, [middle.x, middle.z])
            {
                continue;
            }
            // A top has a walker's room over it unless something stands in
            // the column over its middle.
            let covered = solids.iter().any(|(other, [a, b])| {
                other != name
                    && a.x <= middle.x
                    && middle.x <= b.x
                    && a.z <= middle.z
                    && middle.z <= b.z
                    && b.y > top + 0.01
                    && a.y < top + WALKER_HEIGHT
            });
            if !covered {
                high.push(format!("{id}: {name} tops out at {top:.2} m"));
            }
        }
    }
    assert!(high.is_empty(), "{high:#?}");
}

/// Whether `point` lies inside `ring`.
fn inside(ring: &[[f64; 2]], point: [f64; 2]) -> bool {
    let mut odd = false;
    for (k, a) in ring.iter().enumerate() {
        let b = ring[(k + 1) % ring.len()];
        if (a[1] > point[1]) != (b[1] > point[1])
            && point[0] < a[0] + (point[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            odd = !odd;
        }
    }
    odd
}

#[test]
fn every_works_room_is_lit_and_its_devices_are_where_the_game_reads_them() {
    let sections = sections();
    let works = works_of(&sections);
    let ids: Vec<&str> = works
        .building
        .recipe()
        .instances
        .iter()
        .map(|instance| instance.id.as_str())
        .collect();
    for room in &works.rooms {
        let lit = ids.iter().any(|id| {
            ["light-strip-", "light-panel-"].iter().any(|kind| {
                id.strip_prefix(kind)
                    .and_then(|rest| rest.rsplit_once('-'))
                    .is_some_and(|(at, n)| at == room.id && n.parse::<u32>().is_ok())
            })
        });
        assert!(lit, "{} has no strip or panel", room.id);
    }
    let grow = ids
        .iter()
        .filter(|id| id.starts_with("light-glow-hydro-"))
        .count();
    assert_eq!(grow, 6, "a grow light over each half row");
    for id in [
        "mist-hydro-1",
        "vent-engineering-1",
        "breaker-works",
        "door-bulkhead-east",
        "door-hydro-door",
        "door-engineering-door",
    ] {
        assert!(ids.contains(&id), "no {id}");
    }
    // The bridge is not built, so its doorway is sealed; once it is, the
    // seal goes.
    let sealed = ids.contains(&"seal-bulkhead-east");
    let bridge = sections.iter().any(|s| s.id == "station-bridge");
    assert_eq!(sealed, !bridge);
    // Nor does the hab seal its doorway onto the works.
    let hab = sections
        .iter()
        .find(|s| s.id == "station-hab")
        .expect("the hab");
    assert!(hab.building.instance("seal-bulkhead-east").is_none());
    // Each console reads a text, so it is its own thing.
    for console in ["console-hydro-1", "console-engineering-1"] {
        let placed = works
            .placements
            .iter()
            .find(|p| p.id.as_str() == console)
            .unwrap_or_else(|| panic!("no {console}"));
        let meta = ashlar::ThingMeta::default();
        assert_eq!(station::disposition(placed, &meta), Disposition::Unique);
    }
}
