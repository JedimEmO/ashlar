//! The household catalogue: every part is the size its item says, stands where the catalogue's
//! convention puts its origin, is interior and zoned to its room, and wears only the
//! catalogue's slots. And the four village houses furnished from it mesh with no two faces
//! fighting for depth.
use ashlar::furnish::{Catalogue, FurnishRoom, LAMP_DROP, Mount, RoomKind};
use ashlar::{LodPolicy, Side, ZoneId};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::household::{Household, SLOTS};
use ashlar_showcase::parametric::{VILLAGE, furnished_house, village_spec};

/// A 4 x 3 m room with a 2.7 m clear height.
fn room() -> FurnishRoom {
    FurnishRoom {
        id: "s0-test".into(),
        kind: RoomKind::Living,
        group: Some("s0".into()),
        ring: vec![[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 3.0]],
        floor: 0.0,
        height: 2.7,
        openings: Vec::new(),
    }
}

/// Every part of the catalogue, with its item.
fn parts() -> Vec<(ashlar::furnish::FurnitureItem, ashlar::Part)> {
    let room = room();
    Household
        .items()
        .iter()
        .map(|item| {
            let part = Household
                .part(&item.id, &format!("test:{}", item.id), &room)
                .unwrap_or_else(|e| panic!("{}: {}: {}", item.id, e.path, e.reason));
            (item.clone(), part)
        })
        .collect()
}

#[test]
fn every_catalogue_part_fits_its_declared_size() {
    let level = &LodPolicy::ladder()[0];
    let mut wrong = Vec::new();
    for (item, part) in parts() {
        let part = part.simplified(level).expect("level 0 keeps the part");
        let [lo, hi] = part
            .elements
            .iter()
            .filter_map(|e| e.geometry.bounds())
            .reduce(|[a, b], [c, d]| [a.min(c), b.max(d)])
            .expect("the part has bounds");
        let [w, mut h, d] = item.size;
        if item.to_ceiling {
            h = 2.7 - 0.025;
        }
        let near = |a: f64, b: f64| (a - b).abs() <= 0.02;
        let (y0, y1, z0, z1) = if item.mount == Mount::Ceiling {
            // Hung from its bulb: the top at the ceiling, centred on the bulb.
            (LAMP_DROP - h, LAMP_DROP, -d * 0.5, d * 0.5)
        } else {
            (0.0, h, 0.0, d)
        };
        if !(near(lo.x, -w * 0.5)
            && near(hi.x, w * 0.5)
            && near(lo.y, y0)
            && near(hi.y, y1)
            && near(lo.z, z0)
            && near(hi.z, z1))
        {
            wrong.push(format!(
                "{}: bounds {lo} to {hi}, for a size of {:?}",
                item.id,
                [w, h, d]
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_catalogue_part_is_interior_and_zoned() {
    for (item, part) in parts() {
        assert!(part.collated, "{} is collated", item.id);
        for element in &part.elements {
            assert_eq!(element.side, Side::Interior, "{}.{}", item.id, element.id);
            assert_eq!(
                element.zone,
                ZoneId::Room("s0-test".into()),
                "{}.{}",
                item.id,
                element.id
            );
        }
    }
}

#[test]
fn every_slot_a_catalogue_part_wears_is_in_the_household_slots() {
    for (item, part) in parts() {
        for element in &part.elements {
            assert!(
                SLOTS.contains(&element.material_slot.as_str()),
                "{}.{} wears {}",
                item.id,
                element.id,
                element.material_slot
            );
        }
    }
}

#[test]
fn the_village_houses_mesh_with_no_coplanar_overlap() {
    let kernel = ManifoldMesher::default();
    for (name, size, seed) in VILLAGE {
        let (generated, furnished, building) = furnished_house(&village_spec(name, size, seed))
            .unwrap_or_else(|e| panic!("{name}: {}: {}", e.path, e.reason));
        for room in &furnished.rooms {
            assert!(
                room.missing.is_empty(),
                "{name}: {} lacks {:?}",
                room.id,
                room.missing
            );
        }
        assert_eq!(generated.report.rooms.len(), furnished.rooms.len());
        let meshed = mesh_building(&building, &kernel).expect("the house meshes");
        let overlaps: Vec<String> = meshed
            .coplanar_overlaps()
            .iter()
            .map(|o| format!("{} and {} at {:.3}", o.first, o.second, o.point))
            .collect();
        assert!(overlaps.is_empty(), "{name}:\n{}", overlaps.join("\n"));
    }
}
