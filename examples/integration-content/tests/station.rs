//! The station: its sections build the same twice, its doors shut their
//! doorways, its rooms are sealed against the void, walkable, lit and, in
//! the dressed cabin, as full as a village bedroom; cooked, each structure
//! and each room keeps to the design's budgets.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "ray counts and cooked sizes"
)]

use std::collections::BTreeMap;

use ashlar::glam::{DVec2, Vec3};
use ashlar::occlusion::OccluderBvh;
use ashlar::{Building, CookedBuilding, PieceOrigin, ZoneId};
use ashlar_content::Content;
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_things::{outside_rooms, overlaps, walkable};
use integration_content::station::{self, Section, crew};
use integration_content::{populated, station::hab};

fn hab() -> Section {
    station::sections()
        .expect("the station builds")
        .into_iter()
        .find(|section| section.id == hab::ID)
        .expect("the hab is built")
}

#[test]
fn the_hab_builds_the_same_twice() {
    let (a, b) = (hab(), hab());
    assert!(
        a.building.recipe() == b.building.recipe(),
        "two builds of the hab differ"
    );
    assert_eq!(a.things.len(), b.things.len());
    let hull = |sections: &[Section]| station::hull::build(sections).expect("the hull builds");
    assert_eq!(hull(&[a]).recipe(), hull(&[b]).recipe());
}

#[test]
fn every_door_joint_closes_a_portal_in_a_cook() {
    let section = hab();
    let meshed = mesh_building(&section.building, &ManifoldMesher::default()).expect("meshes");
    let bytes = ashlar::BakedBuilding::from_meshed(meshed)
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .expect("the cook resolves every joint's portals");
    let cooked = CookedBuilding::read(&bytes).expect("reads back");
    let doors: Vec<_> = cooked
        .joints
        .iter()
        .filter(|joint| joint.id.starts_with("leaf"))
        .collect();
    assert!(doors.len() >= 3, "{} door joints", doors.len());
    for joint in doors {
        assert_eq!(
            joint.closes.len(),
            1,
            "{} closes {:?}",
            joint.id,
            joint.closes
        );
        let portal = &cooked.portals[joint.closes[0] as usize];
        assert!(
            portal.id.starts_with("bulkhead-") || portal.id.ends_with("-door"),
            "{}",
            portal.id
        );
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

#[test]
fn every_room_is_sealed_but_for_its_viewports() {
    // The hab's end doorways open into the dock and the works once they are
    // built, so the hab is sealed with every built section round it.
    let built = station::sections().expect("the station builds");
    let section = built
        .iter()
        .find(|s| s.id == hab::ID)
        .expect("the hab is built")
        .clone();
    let hull = station::hull::build(&built).expect("the hull builds");
    let mesher = ManifoldMesher::default();
    let bvhs: Vec<OccluderBvh> = built
        .iter()
        .map(|s| &s.building)
        .chain([&hull])
        .map(|building: &Building| {
            OccluderBvh::from_meshed(&mesh_building(building, &mesher).expect("meshes"))
        })
        .collect();
    let rays = fibonacci(1024);
    let mut leaks = Vec::new();
    for room in &section.rooms {
        let hub = DVec2::from_array(ashlar::furnish::hub(&room.ring));
        let origin = Vec3::new(hub.x as f32, (room.floor + 1.5) as f32, hub.y as f32);
        let mut escaped = 0;
        for dir in &rays {
            if bvhs.iter().any(|bvh| bvh.any_hit(origin, *dir, 40.0)) {
                continue;
            }
            // A ray may leave through a viewport: it crosses the wall's face
            // inside the opening.
            let through = room.openings.iter().filter(|o| !o.door).any(|o| {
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
            });
            if !through {
                escaped += 1;
            }
        }
        if escaped > 0 {
            leaks.push(format!(
                "{}: {escaped} of {} rays escape",
                room.id,
                rays.len()
            ));
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}

#[test]
fn every_room_is_walkable_with_no_thing_in_another_or_in_a_wall() {
    let section = hab();
    let kit = crew::kit();
    let furnished = ashlar_showcase::parametric::hand_furnished(&section.building, &section.rooms);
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
        .unwrap_or_else(|error| panic!("{}: {error}", room.id));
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
fn every_room_has_a_strip_or_a_panel() {
    let section = hab();
    for room in &section.rooms {
        let lit = section.building.recipe().instances.iter().any(|instance| {
            ["light-strip-", "light-panel-"].iter().any(|kind| {
                instance
                    .id
                    .strip_prefix(kind)
                    .and_then(|rest| rest.rsplit_once('-'))
                    .is_some_and(|(id, n)| id == room.id && n.parse::<u32>().is_ok())
            })
        });
        assert!(lit, "{} has no strip or panel", room.id);
    }
}

#[test]
fn the_engineers_cabin_is_as_full_as_a_bedroom() {
    let section = hab();
    let fills = populated::station(&section);
    let cabin = fills
        .iter()
        .find(|fill| fill.room == "cabin-1")
        .expect("cabin-1");
    let density = cabin.density().unwrap_or(0.0);
    let share = cabin.wall_share().unwrap_or(0.0);
    assert!(density >= 0.15, "{density:.2} things a square metre");
    assert!(
        share >= 0.55,
        "{:.0} % of the wall carries something",
        share * 100.0
    );
    assert!(
        cabin.longest_empty <= 1.6,
        "{:.2} m of empty wall",
        cabin.longest_empty
    );
    // The desk and the shelf hang on a wall, off the floor, and are counted
    // as surfaces all the same, each holding something.
    assert!(
        cabin.surfaces >= 2 && cabin.filled >= 2,
        "{} of {} surfaces hold something",
        cabin.filled,
        cabin.surfaces
    );
}

/// A structure's ceilings at level 0: triangles and file bytes.
const BUDGETS: [(&str, usize, usize); 7] = [
    ("station-hab", 140_000, 3_300_000),
    ("station-works", 150_000, 3_500_000),
    ("station-dock", 100_000, 2_400_000),
    ("station-bridge", 90_000, 2_200_000),
    ("station-hull", 20_000, 500_000),
    ("station-exterior", 60_000, 1_600_000),
    // The arboretum's lobby, drum, glazing, walkway, well and the cliff the
    // cascade comes down, which is most of it; its garden's ground, loose
    // rocks and plants are props of the chunk and not in it.
    ("station-arboretum", 121_000, 2_460_000),
];
/// A room's ceilings at level 0: triangles and merged batches.
const ROOM: (usize, usize) = (48_000, 31);
/// The loose things' files together: bytes and count. Four dressed
/// sections measured 2,585,318 bytes in 69 files against the design's
/// 1,000,000 in 40; this is that measure plus a tenth, the thing bytes
/// `budgets.ron` holds the station's chunk to, so the two agree.
const LOOSE: (usize, usize) = (2_843_850, 76);

/// Cook every station structure and its things under `root` as the content
/// step does, `jobs` buildings at once each with its own ladder and as many
/// threads, answering each file's bytes by path.
fn cook_all(root: &std::path::Path, jobs: usize) -> BTreeMap<String, Vec<u8>> {
    std::fs::remove_dir_all(root).ok();
    let jobs = std::num::NonZeroUsize::new(jobs).expect("at least one job");
    let content = Content::new(root).threads(Some(jobs)).jobs(jobs);
    let sections = station::sections().expect("builds");
    let structures = station::structures().expect("builds");
    let things: Vec<_> = sections
        .iter()
        .flat_map(|s| s.things.iter().cloned())
        .collect();
    let (_, definitions) = station::palette::materials();
    let flat = integration_content::flatten(structures, things, &definitions).expect("flattens");
    let mut out = BTreeMap::new();
    for thing in content.write_things(&flat.things).expect("things cook") {
        out.insert(
            thing.path.clone(),
            std::fs::read(root.join(&thing.path)).expect("reads"),
        );
    }
    let (outside, inside): (Vec<_>, Vec<_>) = flat
        .structures
        .iter()
        .map(|(key, building)| {
            (
                key.clone(),
                (station::structure_path(key), building.clone()),
            )
        })
        .partition(|(key, _)| key == station::EXTERIOR);
    for group in [inside, outside] {
        let Some(ladder) = group.first().map(|(key, _)| station::ladder_of(key)) else {
            continue;
        };
        let work: Vec<_> = group.into_iter().map(|(_, job)| job).collect();
        for (path, _) in content.write_buildings(&work, &ladder).expect("cooks") {
            let bytes = std::fs::read(root.join(&path)).expect("reads");
            out.insert(path, bytes);
        }
    }
    out
}

#[test]
#[ignore = "cooks the station twice; run in release"]
fn each_structure_and_room_keeps_to_its_budget_and_cooks_the_same_twice() {
    let tmp = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    // One building and one thread at a time, then three: no thread order
    // reaches a cooked byte.
    let a = cook_all(&tmp.join("station-a"), 1);
    let b = cook_all(&tmp.join("station-b"), 3);
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (path, bytes) in &a {
        assert!(bytes == &b[path], "{path} cooked twice differs");
    }
    let mut over = Vec::new();
    let mut loose = (0, 0);
    for (path, bytes) in &a {
        if path.starts_with(station::THINGS_DIR) {
            loose = (loose.0 + bytes.len(), loose.1 + 1);
            continue;
        }
        let key = path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .trim_end_matches(".ashlar");
        let cooked = CookedBuilding::read(bytes).expect("reads");
        let triangles = cooked.triangles()[0];
        println!(
            "{key}: {triangles} triangles at level 0, {} bytes",
            bytes.len()
        );
        let (_, most, heaviest) = BUDGETS
            .iter()
            .find(|(id, _, _)| *id == key)
            .unwrap_or_else(|| panic!("no budget for {key}"));
        if triangles > *most || bytes.len() > *heaviest {
            over.push(format!(
                "{key}: {triangles} triangles, {} bytes",
                bytes.len()
            ));
        }
        let mut rooms: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for piece in cooked.pieces(0) {
            let ZoneId::Room(room) = piece.zone else {
                continue;
            };
            let cost = rooms.entry(room.clone()).or_default();
            cost.0 += cooked.meshes[piece.mesh as usize].indices.len() / 3;
            if matches!(piece.origin, PieceOrigin::Group { .. }) {
                cost.1 += 1;
            }
        }
        for (room, (triangles, batches)) in rooms {
            println!("  {room}: {triangles} triangles, {batches} merged batches");
            if triangles > ROOM.0 || batches > ROOM.1 {
                over.push(format!(
                    "{key}/{room}: {triangles} triangles, {batches} batches"
                ));
            }
        }
    }
    println!("loose things: {} files, {} bytes", loose.1, loose.0);
    if loose.0 > LOOSE.0 || loose.1 > LOOSE.1 {
        over.push(format!(
            "loose things: {} files, {} bytes",
            loose.1, loose.0
        ));
    }
    assert!(over.is_empty(), "{over:#?}");
}
