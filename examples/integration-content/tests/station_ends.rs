//! The station's ends, the dock and the bridge: their rooms are walkable
//! with nothing in anything else, sealed against the void with every built
//! section standing round them, the airlock's doors shut two doorways, no
//! seal is left between two built sections, no roof and no viewport lets a
//! walker out, and the dock is as full as a
//! store and the bridge's walls as lined as a study's.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "ray counts"
)]

use std::collections::BTreeSet;

use ashlar::glam::{DVec2, DVec3, Vec3};
use ashlar::occlusion::OccluderBvh;
use ashlar::{Building, CookedBuilding};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_things::{outside_rooms, overlaps, walkable};
use integration_content::populated;
use integration_content::station::{self, Section, bridge, crew, dock, hull};

fn sections() -> Vec<Section> {
    station::sections().expect("the station builds")
}

fn section(sections: &[Section], id: &str) -> Section {
    sections
        .iter()
        .find(|section| section.id == id)
        .unwrap_or_else(|| panic!("{id} is built"))
        .clone()
}

#[test]
fn the_ends_are_walkable_with_no_thing_in_another_or_in_a_wall() {
    let built = sections();
    let kit = crew::kit();
    for id in [dock::ID, bridge::ID] {
        let section = section(&built, id);
        let furnished =
            ashlar_showcase::parametric::hand_furnished(&section.building, &section.rooms);
        let parts = section.building.recipe().parts.clone();
        for (room, furnished_room) in section.rooms.iter().zip(&furnished) {
            walkable(
                room,
                furnished_room,
                &parts,
                &section.placements,
                &kit,
                crew::WALKER[0],
                crew::WALKER[1],
            )
            .unwrap_or_else(|error| panic!("{id}/{}: {error}", room.id));
        }
        let crossed = overlaps(
            &section.placements,
            &kit,
            ashlar_showcase::parametric::OVERLAP,
        );
        assert_eq!(crossed, Vec::new(), "{id}: things in each other");
        let walled = outside_rooms(
            &section.placements,
            &section.rooms,
            &kit,
            ashlar_showcase::parametric::INTO_WALL,
        );
        assert_eq!(walled, Vec::new(), "{id}: things in a wall");
    }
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

/// Whether a ray from `hub` at 1.5 m along `dir` leaves `room` through one
/// of its viewports: it crosses the wall's face inside the opening.
fn through_a_viewport(room: &ashlar::furnish::FurnishRoom, hub: DVec2, dir: Vec3) -> bool {
    through(room, hub, dir, |o| !o.door)
}

/// Whether a ray from `hub` at 1.5 m along `dir` leaves `room` through one
/// of its openings that `which` takes.
fn through(
    room: &ashlar::furnish::FurnishRoom,
    hub: DVec2,
    dir: Vec3,
    which: impl Fn(&ashlar::furnish::RoomOpening) -> bool,
) -> bool {
    room.openings.iter().filter(|o| which(o)).any(|o| {
        let normal = DVec2::from_array(o.inward);
        let flat = DVec2::new(f64::from(dir.x), f64::from(dir.z));
        let toward = flat.dot(normal);
        if toward >= 0.0 {
            return false;
        }
        let at = DVec2::from_array(o.at);
        let reach = (at - hub).dot(normal) / toward;
        let crossing = hub + flat * reach;
        let up = 1.5 + f64::from(dir.y) * reach;
        let along = (crossing - at).dot(normal.perp()).abs();
        along <= o.width * 0.5 + 0.02 && up >= o.sill - 0.02 && up <= o.head + 0.02
    })
}

/// Whether a ray from `origin` along `dir` leaves the arboretum's dome
/// through its glazing: where it last crosses the glazing's sphere, it is
/// over the drum's top. A ray that never meets the sphere, or leaves it
/// lower, where the drum, the well and the belly are, does not.
fn through_the_glazing(origin: Vec3, dir: Vec3) -> bool {
    let (radius, middle) = station::arboretum::sphere();
    let [cx, cz] = station::arboretum::CENTRE;
    let from = DVec3::new(
        f64::from(origin.x) - cx,
        f64::from(origin.y) - middle,
        f64::from(origin.z) - cz,
    );
    let dir = DVec3::new(f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)).normalize();
    let b = from.dot(dir);
    let c = from.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc <= 0.0 {
        return false;
    }
    let leaves = -b + disc.sqrt();
    leaves > 0.0 && from.y + dir.y * leaves + middle >= station::arboretum::DRUM_TOP
}

#[test]
fn every_room_is_sealed_with_every_built_section_round_it() {
    let built = sections();
    let hull = station::hull::build(&built).expect("the hull builds");
    let mesher = ManifoldMesher::default();
    let buildings: Vec<&Building> = built
        .iter()
        .map(|section| &section.building)
        .chain([&hull])
        .collect();
    let bvhs: Vec<OccluderBvh> = buildings
        .into_iter()
        .map(|building| {
            OccluderBvh::from_meshed(&mesh_building(building, &mesher).expect("meshes"))
        })
        .collect();
    let rays = fibonacci(1024);
    let mut leaks = Vec::new();
    let mut rooms = 0;
    for section in &built {
        for room in &section.rooms {
            rooms += 1;
            let hub = DVec2::from_array(ashlar::furnish::hub(&room.ring));
            let origin = Vec3::new(hub.x as f32, (room.floor + 1.5) as f32, hub.y as f32);
            // The arboretum's lobby opens onto the dome. A ray out through
            // that doorway is in the dome, and is excused only where it then
            // leaves through the glazing, which no occluder stands for: one
            // that leaves under the drum's top has found a hole in the drum,
            // the well or the belly.
            let onto_the_dome = |o: &ashlar::furnish::RoomOpening| {
                section.id == station::arboretum::ID
                    && o.door
                    && (DVec2::from_array(o.at) - DVec2::from_array(station::arboretum::DOORS[1].1))
                        .length()
                        < 0.1
            };
            let escaped = rays
                .iter()
                .filter(|dir| !bvhs.iter().any(|bvh| bvh.any_hit(origin, **dir, 40.0)))
                .filter(|dir| !through_a_viewport(room, hub, **dir))
                .filter(|dir| {
                    !(through(room, hub, **dir, onto_the_dome)
                        && through_the_glazing(origin, **dir))
                })
                .count();
            if escaped > 0 {
                leaks.push(format!(
                    "{}/{}: {escaped} of {} rays escape",
                    section.id,
                    room.id,
                    rays.len()
                ));
            }
        }
    }
    // The dome is no planned room, so nothing above starts in it. From the
    // walkway on four sides, from the garden's floor in the middle of the
    // well and from under the cliff, a ray leaves only through the glazing.
    let [cx, cz] = station::arboretum::CENTRE;
    let walk = f64::midpoint(station::arboretum::RING, station::arboretum::R_IN);
    let floor = station::garden::OFFSET[1] + 0.6;
    let stands = [
        ("walkway east", [walk, 0.0], 0.0),
        ("walkway south", [0.0, -walk], 0.0),
        ("walkway west", [-walk, 0.0], 0.0),
        ("walkway north-east", [walk * 0.7, walk * 0.7], 0.0),
        ("the well", [0.0, 3.0], floor),
        ("the well's west", [-7.0, 0.5], floor),
    ];
    for (name, [x, z], deck) in stands {
        let origin = Vec3::new((cx + x) as f32, (deck + 1.5) as f32, (cz + z) as f32);
        assert!(
            !through_the_glazing(origin, Vec3::NEG_Y) && through_the_glazing(origin, Vec3::Y),
            "{name} is not under the dome"
        );
        let escaped: Vec<Vec3> = rays
            .iter()
            .filter(|dir| !bvhs.iter().any(|bvh| bvh.any_hit(origin, **dir, 40.0)))
            .filter(|dir| !through_the_glazing(origin, **dir))
            .copied()
            .collect();
        if !escaped.is_empty() {
            leaks.push(format!(
                "{}/{name}: {} of {} rays escape under the glazing, the first along {:.3}",
                station::arboretum::ID,
                escaped.len(),
                rays.len(),
                escaped[0]
            ));
        }
    }
    assert!(rooms >= 11, "{rooms} rooms");
    assert!(leaks.is_empty(), "{leaks:#?}");
}

/// Whether one of `boxes` holds `point`.
fn held(boxes: &[[DVec3; 2]], point: DVec3) -> bool {
    boxes
        .iter()
        .any(|[min, max]| point.cmpge(*min).all() && point.cmple(*max).all())
}

#[test]
fn no_ceiling_and_no_viewport_lets_a_walker_out() {
    // A plan's ceiling is 2 cm with no proxy and a pane has none, so a
    // walker who jumps from a bunk goes up through the roof, and one who
    // jumps onto the bridge's 0.7 m sill walks out into space, unless the
    // roof and the viewport's reveal are solid to it.
    let built = sections();
    let hull = station::hull::build(&built).expect("the hull builds");
    let mesher = ManifoldMesher::default();
    let boxes: Vec<[DVec3; 2]> = built
        .iter()
        .map(|section| &section.building)
        .chain([&hull])
        .flat_map(|building| {
            mesh_building(building, &mesher)
                .expect("meshes")
                .colliders()
        })
        .filter_map(|collider| collider.solid.bounds())
        .collect();
    let mut open = Vec::new();
    for section in &built {
        for room in &section.rooms {
            let hub = DVec2::from_array(ashlar::furnish::hub(&room.ring));
            let up = room.floor + room.height + hull::CEILING + hull::PLATE * 0.5;
            let points = room
                .ring
                .iter()
                .map(|p| DVec2::from_array(*p).lerp(hub, 0.1))
                .chain([hub]);
            for p in points {
                if !held(&boxes, DVec3::new(p.x, up, p.y)) {
                    open.push(format!("{}/{}: no roof over {p}", section.id, room.id));
                }
            }
        }
        for opening in hull::openings(section) {
            let at = DVec3::from_array(opening.at);
            let out = DVec3::from_array(opening.normal);
            let along = DVec3::Y.cross(out);
            let [w, h] = opening.size;
            for (u, v) in [
                (0.0, 0.0),
                (-0.4, -0.4),
                (0.4, -0.4),
                (-0.4, 0.4),
                (0.4, 0.4),
            ] {
                let point = at - out * hull::EXTERIOR_WALL * 0.5 + along * u * w + DVec3::Y * v * h;
                if !held(&boxes, point) {
                    open.push(format!(
                        "{}: the viewport's reveal is open at {point}",
                        section.id
                    ));
                }
            }
            // A plan cuts its window a few centimetres wider than the liner;
            // the room side of that gap is closed too.
            let face = at - out * (hull::EXTERIOR_WALL + 0.02);
            for (u, v) in [(0.5 * w + 0.02, 0.0), (0.0, -0.5 * h - 0.02)] {
                let point = face + along * u + DVec3::Y * v;
                if !held(&boxes, point) {
                    open.push(format!("{}: the window cut is open at {point}", section.id));
                }
            }
        }
    }
    assert!(open.is_empty(), "{open:#?}");
}

#[test]
fn no_seal_is_left_between_two_built_sections() {
    let built = sections();
    // The spine's sections; the arboretum, across it, owns the bulkhead of
    // its junction with the mess and needs no seal.
    let keys: BTreeSet<&str> = built
        .iter()
        .map(|section| section.id)
        .filter(|id| station::SECTIONS.contains(id))
        .collect();
    let seals = |section: &Section| -> Vec<String> {
        section
            .building
            .recipe()
            .instances
            .iter()
            .filter(|instance| instance.id.starts_with("seal-"))
            .map(|instance| instance.id.clone())
            .collect()
    };
    if keys.len() == station::SECTIONS.len() {
        for section in &built {
            assert_eq!(seals(section), Vec::<String>::new(), "{}", section.id);
        }
        return;
    }
    // Until every section is built, a seal stands only where a neighbour is
    // missing: on a section's west doorway where the section to its west is
    // not built, and on its east doorway likewise.
    for section in built.iter().filter(|s| keys.contains(s.id)) {
        let at = station::SECTIONS
            .iter()
            .position(|key| *key == section.id)
            .expect("a section's key is listed");
        let west = at
            .checked_sub(1)
            .is_some_and(|k| keys.contains(station::SECTIONS[k]));
        let east = station::SECTIONS
            .get(at + 1)
            .is_some_and(|key| keys.contains(key));
        for seal in seals(section) {
            assert!(
                !(west && seal == "seal-bulkhead-west"),
                "{}: {seal} stands with its west neighbour built",
                section.id
            );
            assert!(
                !(east && seal == "seal-bulkhead-east"),
                "{}: {seal} stands with its east neighbour built",
                section.id
            );
        }
    }
    assert_eq!(seals(&section(&built, dock::ID)), Vec::<String>::new());
    assert!(
        !seals(&section(&built, station::hab::ID)).contains(&"seal-bulkhead-west".to_owned()),
        "the dock is built, so the hab's west doorway is open"
    );
}

#[test]
fn the_airlocks_two_doors_close_two_different_portals() {
    let dock = section(&sections(), dock::ID);
    let meshed = mesh_building(&dock.building, &ManifoldMesher::default()).expect("meshes");
    let bytes = ashlar::BakedBuilding::from_meshed(meshed)
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .expect("the cook resolves every joint's portals");
    let cooked = CookedBuilding::read(&bytes).expect("reads back");
    let shuts = |door: &str| -> BTreeSet<String> {
        let instance = cooked
            .instances
            .iter()
            .position(|instance| instance.id == door)
            .unwrap_or_else(|| panic!("no instance {door}"));
        let joints: Vec<_> = cooked
            .joints
            .iter()
            .filter(|joint| joint.instance as usize == instance)
            .collect();
        assert_eq!(joints.len(), 2, "{door} has two leaves");
        joints
            .iter()
            .flat_map(|joint| joint.closes.iter())
            .map(|portal| cooked.portals[*portal as usize].id.clone())
            .collect()
    };
    let outer = shuts("door-airlock-outer");
    let inner = shuts("door-airlock-inner");
    assert_eq!(outer.len(), 1, "{outer:?}");
    assert_eq!(inner.len(), 1, "{inner:?}");
    assert!(
        outer.iter().all(|id| id.contains("airlock-outer")),
        "{outer:?}"
    );
    assert!(
        inner.iter().all(|id| id.contains("airlock-inner")),
        "{inner:?}"
    );
    assert!(outer.is_disjoint(&inner));
    // A cycle panel by each door, so a player coming in from the collar finds
    // one without walking round the lockers.
    for panel in ["airlock-panel", "airlock-panel-outer"] {
        assert!(
            cooked.instances.iter().any(|instance| instance.id == panel),
            "the cooked dock has no {panel}"
        );
    }
}

#[test]
fn the_dock_is_full_and_the_bridge_lined() {
    let built = sections();
    let fills = populated::station(&section(&built, dock::ID));
    let hall = fills.iter().find(|fill| fill.room == "dock").expect("dock");
    let density = hall.density().unwrap_or(0.0);
    assert!(
        density >= 0.30,
        "the dock: {density:.2} things a square metre"
    );
    let fills = populated::station(&section(&built, bridge::ID));
    let room = fills
        .iter()
        .find(|fill| fill.room == "bridge")
        .expect("bridge");
    let share = room.wall_share().unwrap_or(0.0);
    assert!(
        share >= 0.5,
        "the bridge: {:.0} % of the wall carries something",
        share * 100.0
    );
}
