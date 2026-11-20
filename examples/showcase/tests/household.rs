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

/// The bounds of `elements`, at level 0.
fn bounds<'a>(
    elements: impl Iterator<Item = &'a ashlar::Element>,
) -> Option<[ashlar::glam::DVec3; 2]> {
    elements
        .filter_map(|e| e.geometry.bounds())
        .reduce(|[a, b], [c, d]| [a.min(c), b.max(d)])
}

/// Every part but its clutter is the size its item declares, within 2 cm. The clutter, the
/// `clutter-*` elements that lie on or hang from a piece, stays inside the piece's footprint
/// and rises no more than 0.15 m over its declared height, so it never reaches past where the
/// furnisher put the piece.
#[test]
fn every_catalogue_part_fits_its_declared_size_but_its_clutter() {
    let level = &LodPolicy::ladder()[0];
    let mut wrong = Vec::new();
    let mut cluttered = 0;
    for (item, part) in parts() {
        let part = part.simplified(level).expect("level 0 keeps the part");
        let is_clutter = |e: &&ashlar::Element| e.id.starts_with("clutter-");
        let [lo, hi] =
            bounds(part.elements.iter().filter(|e| !is_clutter(e))).expect("the part has bounds");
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
        for element in part.elements.iter().filter(is_clutter) {
            cluttered += 1;
            let Some([lo, hi]) = element.geometry.bounds() else {
                continue;
            };
            let inside = lo.x >= -w * 0.5 - 1e-6
                && hi.x <= w * 0.5 + 1e-6
                && lo.z >= z0 - 1e-6
                && hi.z <= z1 + 1e-6
                && lo.y >= y0 - 1e-6
                && hi.y <= y1 + 0.15;
            if !inside {
                wrong.push(format!(
                    "{}.{}: bounds {lo} to {hi}, outside {:?} by more than its 0.15 m",
                    item.id,
                    element.id,
                    [w, h, d]
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // What lies on the table, the desk, the chest, the bed and the dresser is placed by the
    // things' dress rules now; the hearth's pot, the range's pan and the hat stay the
    // pieces' own.
    assert!(cluttered >= 3, "only {cluttered} clutter elements");
}

/// The table and the bookcase wear the furniture oak the bed and chest wear, not the frame's
/// timber, which a house binds to its beams' board pattern: a table in it reads as a floor.
#[test]
fn the_table_and_bookcase_wear_the_furniture_oak() {
    for item in ["table-set", "bookshelf", "dresser", "desk"] {
        let part = Household
            .part(item, &format!("test:{item}"), &room())
            .expect("the piece builds");
        for element in &part.elements {
            assert_ne!(
                element.material_slot, "timber_frame",
                "{item}.{}",
                element.id
            );
        }
        assert!(
            part.elements.iter().any(|e| e.material_slot == "furniture"),
            "{item} wears no furniture oak"
        );
    }
}

/// The pendant's shade wears a slot of its own, which the village binds to a warm parchment
/// that glows, and not the ceramic of the bowls, which lit from inside read as cold glass.
#[test]
fn the_pendant_wears_its_own_shade() {
    let pendant = Household
        .part("pendant", "test:pendant", &room())
        .expect("the pendant builds");
    let shade = pendant
        .elements
        .iter()
        .find(|e| e.id == "shade")
        .expect("the pendant has a shade");
    assert_eq!(shade.material_slot, "shade");
    assert!(SLOTS.contains(&"shade"));
    for (name, size, seed) in VILLAGE {
        let spec = village_spec(name, size, seed);
        assert_eq!(
            spec.materials.get("shade").map(String::as_str),
            Some("showcase:lamp-shade"),
            "{name}"
        );
        assert_eq!(
            spec.materials.get("ceramic").map(String::as_str),
            Some("showcase:earthenware"),
            "{name}"
        );
    }
}

/// The bulbs, flames and shades glow the colour of a flame, about 2500 K, and not a cold
/// white: blue at most 0.3 of red and green at most half of it.
#[test]
fn the_lamps_glow_warm() {
    let library = ashlar_showcase::library::materials();
    for key in ["showcase:lamp-glow", "showcase:lamp-shade"] {
        let [r, g, b] = library.materials[key].emissive;
        assert!(
            r > 0.0 && b / r <= 0.3 && g / r <= 0.5,
            "{key} glows {:?}",
            [r, g, b]
        );
    }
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
