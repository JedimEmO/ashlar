//! The hab dressed whole: both cabins, the head, the stores, the mess and
//! the galley are walkable, nothing stands in anything else, each room is as
//! full as the floor it is held to, and the service rooms' kit meshes
//! closed.
use std::collections::BTreeMap;

use ashlar::{Building, Instance, Part, TriangleMesh};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_things::{outside_rooms, overlaps, walkable};
use integration_content::populated::{self, Fill};
use integration_content::station::{self, Section, crew, hab};

fn hab() -> Section {
    station::sections()
        .expect("the station builds")
        .into_iter()
        .find(|section| section.id == hab::ID)
        .expect("the hab is built")
}

/// Each room's floor: things a square metre, share of its wall that
/// carries something, and share of its surfaces that hold something.
const FLOORS: [(&str, f64, f64, f64); 7] = [
    ("cabin-1", 0.15, 0.55, 0.0),
    ("cabin-2", 0.15, 0.55, 0.0),
    ("mess", 0.20, 0.50, 0.8),
    ("galley", 0.30, 0.65, 0.0),
    ("head", 0.15, 0.0, 0.0),
    ("stores", 0.40, 0.0, 0.0),
    ("corridor", 0.0, 0.0, 0.0),
];

/// The rooms short of their floors, each with what it measured.
fn short_of_floors(fills: &[Fill]) -> Vec<String> {
    let mut short = Vec::new();
    for (room, density, wall, surfaces) in FLOORS {
        let Some(fill) = fills.iter().find(|fill| fill.room == room) else {
            short.push(format!("{room}: not measured"));
            continue;
        };
        let measured = (
            fill.density().unwrap_or(0.0),
            fill.wall_share().unwrap_or(0.0),
            fill.surface_share().unwrap_or(0.0),
        );
        println!(
            "{room}: {:.2} things a square metre, {:.0} % wall, {}/{} surfaces, {:.2} m empty",
            measured.0,
            measured.1 * 100.0,
            fill.filled,
            fill.surfaces,
            fill.longest_empty
        );
        if measured.0 < density || measured.1 < wall || measured.2 < surfaces {
            short.push(format!(
                "{room}: {:.2} a square metre (floor {density}), {:.2} wall (floor {wall}), \
                 {:.2} surfaces (floor {surfaces})",
                measured.0, measured.1, measured.2
            ));
        }
    }
    short
}

#[test]
fn every_hab_room_is_walkable_and_nothing_stands_in_anything() {
    let section = hab();
    let kit = crew::kit();
    let furnished = ashlar_showcase::parametric::hand_furnished(&section.building, &section.rooms);
    let parts = section.building.recipe().parts.clone();
    assert_eq!(section.rooms.len(), 7, "the hab has its seven rooms");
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
        .unwrap_or_else(|error| panic!("{}: {error}", room.id));
        let things = section
            .placements
            .iter()
            .filter(|p| p.room.as_deref() == Some(room.id.as_str()))
            .count();
        assert!(things > 0, "{} is dressed with nothing", room.id);
    }
    let crossed = overlaps(
        &section.placements,
        &kit,
        ashlar_showcase::parametric::OVERLAP,
    );
    assert_eq!(crossed, Vec::new(), "things in each other");
    let walled = outside_rooms(
        &section.placements,
        &section.rooms,
        &kit,
        ashlar_showcase::parametric::INTO_WALL,
    );
    assert_eq!(walled, Vec::new(), "things in a wall");
}

#[test]
fn each_hab_room_is_as_full_as_its_floor() {
    let section = hab();
    let short = short_of_floors(&populated::station(&section));
    assert!(short.is_empty(), "{short:#?}");
}

#[test]
fn an_emptied_room_falls_short_of_its_floor() {
    // The floors bite: the mess with its benches, lockers and crates taken
    // out, and the galley with its things gone, are short.
    let mut section = hab();
    section
        .placements
        .retain(|p| !matches!(p.room.as_deref(), Some("mess" | "galley")));
    let short = short_of_floors(&populated::station(&section));
    assert!(
        short.iter().any(|s| s.starts_with("mess:"))
            && short.iter().any(|s| s.starts_with("galley:")),
        "{short:#?}"
    );
}

#[test]
fn every_room_has_its_crew_and_every_hatch_slides() {
    let section = hab();
    for room in ["cabin-1", "cabin-2", "stores", "galley", "mess"] {
        assert!(
            section.crew.iter().any(|(id, _)| id == room),
            "no one keeps {room}"
        );
    }
    let recipe = section.building.recipe();
    for door in [
        "cabin-1-door",
        "cabin-2-door",
        "head-door",
        "stores-door",
        "galley-door",
    ] {
        let instance = recipe
            .instances
            .iter()
            .find(|i| i.id == format!("door-{door}"))
            .unwrap_or_else(|| panic!("no door-{door}"));
        let part = section.building.part(&instance.part).expect("its part");
        let leaf = part
            .joint("leaf")
            .unwrap_or_else(|| panic!("{door} has no leaf"));
        assert_eq!(leaf.closes, vec![door.to_owned()]);
    }
    assert!(
        recipe
            .instances
            .iter()
            .all(|i| !i.id.starts_with("seal-") || i.id.starts_with("seal-bulkhead")),
        "a room is still sealed"
    );
}

#[test]
fn the_service_rooms_kit_and_the_seats_mesh_closed() {
    let mut parts: Vec<Part> =
        ashlar_showcase::scifi::station::galley::parts().expect("the kit validates");
    parts.extend(ashlar_showcase::scifi::station::cabin::parts().expect("the fittings validate"));
    let mut open = Vec::new();
    for part in &parts {
        let mut builder = Building::builder(format!("test:{}", part.id))
            .part(part.clone())
            .instance(Instance::new("it", &part.id));
        for (slot, key) in station::palette::bindings() {
            builder = builder.material(slot, key);
        }
        let building = builder.build().expect("builds alone");
        let meshed = mesh_building(&building, &ManifoldMesher::default())
            .unwrap_or_else(|error| panic!("{} does not mesh: {error}", part.id));
        // An element's cut faces are a mesh of their own, so its meshes are
        // closed together.
        let mut by_id: BTreeMap<&str, Vec<&TriangleMesh>> = BTreeMap::new();
        for element in meshed.parts.values().flatten() {
            by_id
                .entry(element.id.as_str())
                .or_default()
                .push(&element.mesh);
        }
        for (id, meshes) in by_id {
            let unmatched = open_edges(&meshes);
            if unmatched > 0 {
                open.push(format!("{}/{id}: {unmatched} open edges", part.id));
            }
        }
    }
    assert_eq!(open, Vec::<String>::new(), "open elements");
}

/// The edges of `meshes` not matched by one running the other way, on
/// positions quantised to a micrometre: none on a closed solid.
fn open_edges(meshes: &[&TriangleMesh]) -> usize {
    #[expect(clippy::cast_possible_truncation, reason = "quantised positions")]
    let key = |p: ashlar::glam::DVec3| [p.x, p.y, p.z].map(|v| (v * 1e6).round() as i64);
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for corners in meshes.iter().flat_map(|mesh| {
        mesh.corners()
            .map(move |c| c.map(|index| mesh.positions[index]))
    }) {
        let points = corners.map(key);
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (from, to) = (points[a], points[b]);
            if from < to {
                *edges.entry((from, to)).or_default() += 1;
            } else if to < from {
                *edges.entry((to, from)).or_default() -= 1;
            }
        }
    }
    edges.values().filter(|count| **count != 0).count()
}

/// The most loose thing files the hab writes: its share of the forty the
/// station's chunk holds, with the works, the dock and the bridge to come.
const LOOSE_FILES: usize = 25;

#[test]
fn the_habs_loose_things_keep_to_its_share_of_the_chunks_files() {
    let section = hab();
    let mut paths: Vec<&str> = section.things.iter().map(|t| t.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    assert!(
        paths.len() <= LOOSE_FILES,
        "{} loose files: {paths:#?}",
        paths.len()
    );
}
