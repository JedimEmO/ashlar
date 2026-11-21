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
/// How much of an item's declared size a rebuilt piece leaves for what stands on it, metres
/// `[across and deep, high]`: the worktable's top kept its bowls and loaf room, the
/// washstand its jug's, and a barrel is a cooper's barrel, smaller than the box it was given.
/// The piece still lies inside the declared box.
const SHORTFALL: [(&str, [f64; 2]); 4] = [
    ("worktable", [0.0, 0.11]),
    ("washstand", [0.0, 0.03]),
    ("bedroom-washstand", [0.0, 0.03]),
    ("barrels", [0.03, 0.11]),
];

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
        let [plan, high] = SHORTFALL
            .iter()
            .find(|(id, _)| *id == item.id)
            .map_or([0.0, 0.0], |(_, short)| *short);
        // Within 2 cm of the declared face, or inside it by at most the item's shortfall.
        let near = |a: f64, b: f64, short: f64, inward: f64| {
            let inside = (b - a) * inward;
            (a - b).abs() <= 0.02 || (inside >= 0.0 && inside <= short + 0.02)
        };
        let (y0, y1, z0, z1) = if item.mount == Mount::Ceiling {
            // Hung from its bulb: the top at the ceiling, centred on the bulb.
            (LAMP_DROP - h, LAMP_DROP, -d * 0.5, d * 0.5)
        } else {
            (0.0, h, 0.0, d)
        };
        if !(near(lo.x, -w * 0.5, plan, -1.0)
            && near(hi.x, w * 0.5, plan, 1.0)
            && near(lo.y, y0, 0.0, -1.0)
            && near(hi.y, y1, high, 1.0)
            && near(lo.z, z0, plan, -1.0)
            && near(hi.z, z1, plan, 1.0))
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
    // What lies on the table, the desk, the chest, the bed, the dresser, the worktable and
    // the pegs, and what hangs on the hearth's crane, is placed by the things' dress rules
    // now; the hearth's tongs and the range's pan stay the pieces' own.
    assert!(cluttered >= 2, "only {cluttered} clutter elements");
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

/// The sockets the populate rules dress: each item's, as `(item, socket, hook)`; a hook has
/// no surface.
const HOUSEHOLD_SOCKETS: [(&str, &str, bool); 15] = [
    ("dresser", "counter", false),
    ("hearth", "hook-0", true),
    ("hearth", "mantel", false),
    ("range", "top", false),
    ("worktable", "top", false),
    ("worktable", "under", false),
    ("bench-pegs", "peg-0", true),
    ("bench-pegs", "peg-1", true),
    ("bench-pegs", "peg-2", true),
    ("bench-pegs", "peg-3", true),
    ("bench-pegs", "peg-4", true),
    ("wardrobe", "top", false),
    ("washstand", "top", false),
    ("bedroom-washstand", "top", false),
    ("barrels", "top", false),
];

/// Every socket the populate rules dress is there, and lies on its part: a surface's
/// rectangle within the part's plan and level with a face of it (nothing of the part over it
/// within its headroom, something under it within 2 cm), a hook within 2 cm of the part.
#[test]
fn the_household_sockets_lie_on_their_parts() {
    use ashlar::GeometryMesher;
    let mesher = ManifoldMesher::default();
    let mut wrong = Vec::new();
    let parts = parts();
    for (item, socket, hook) in HOUSEHOLD_SOCKETS {
        let (_, part) = parts
            .iter()
            .find(|(it, _)| it.id == item)
            .unwrap_or_else(|| panic!("no item {item}"));
        let Some(found) = part.sockets.iter().find(|s| s.id == socket) else {
            wrong.push(format!("{item} has no socket {socket}"));
            continue;
        };
        let points: Vec<ashlar::glam::DVec3> = part
            .elements
            .iter()
            .flat_map(|element| {
                mesher
                    .mesh(&element.geometry)
                    .map(|mesh| mesh.positions)
                    .unwrap_or_default()
            })
            .collect();
        let at = found.pose.translation;
        if hook {
            let near = points
                .iter()
                .map(|p| p.distance(at))
                .fold(f64::INFINITY, f64::min);
            if found.surface.is_some() || near > 0.02 {
                wrong.push(format!("{item}.{socket}: a hook {near:.3} m off its part"));
            }
            continue;
        }
        let Some(surface) = &found.surface else {
            wrong.push(format!("{item}.{socket} has no surface"));
            continue;
        };
        let [sx, sz] = surface.size;
        let clear = surface.clear.unwrap_or(0.3).min(0.3);
        let over = |p: &&ashlar::glam::DVec3| {
            let local = found.pose.inverse().transform_point(**p);
            local.x.abs() < sx * 0.5 - 0.005 && local.z.abs() < sz * 0.5 - 0.005
        };
        let above = points
            .iter()
            .filter(over)
            .map(|p| found.pose.inverse().transform_point(*p).y)
            .filter(|y| *y > 0.002 && *y < clear)
            .count();
        // A face's corners lie at the edge of what it holds up, or past it.
        let around = |p: &&ashlar::glam::DVec3| {
            let local = found.pose.inverse().transform_point(**p);
            local.x.abs() < sx * 0.5 + 0.06 && local.z.abs() < sz * 0.5 + 0.06
        };
        let under = points
            .iter()
            .filter(around)
            .map(|p| found.pose.inverse().transform_point(*p).y)
            .any(|y| (-0.02..=0.002).contains(&y));
        let floor = item == "worktable" && socket == "under" && at.y.abs() < 1e-9;
        if above > 0 || !(under || floor) {
            wrong.push(format!(
                "{item}.{socket}: {above} points of the part in its headroom, a face under it: {under}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_slot_a_catalogue_part_wears_is_in_the_household_slots() {
    let mut wrong = Vec::new();
    for (item, part) in parts() {
        for slot in part.slots() {
            if !SLOTS.contains(&slot) {
                wrong.push(format!("{} wears {slot}", item.id));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The showcase seeds the furnisher's record covers: the four village houses and one more.
fn recorded_specs() -> Vec<ashlar::layout::LotSpec> {
    let mut specs: Vec<ashlar::layout::LotSpec> = VILLAGE
        .into_iter()
        .map(|(name, size, seed)| village_spec(name, size, seed))
        .collect();
    specs.push(village_spec(
        "house-extra",
        ashlar::layout::HouseSize::LHouse,
        9,
    ));
    specs
}

/// Every placement the furnisher makes in the recorded houses, one line each: room, item,
/// instance, part, pose and footprint to the micrometre.
fn furnished_record() -> String {
    let round = |v: f64| format!("{:.6}", (v * 1e6).round() / 1e6 + 0.0);
    let mut lines = Vec::new();
    for spec in recorded_specs() {
        let (_, furnished, _) = furnished_house(&spec)
            .unwrap_or_else(|e| panic!("{}: {}: {}", spec.id, e.path, e.reason));
        for room in &furnished.rooms {
            for placed in &room.placed {
                let t = placed.pose.translation;
                let q = placed.pose.rotation;
                let footprint: Vec<String> = placed
                    .footprint
                    .iter()
                    .map(|[x, z]| format!("{} {}", round(*x), round(*z)))
                    .collect();
                lines.push(format!(
                    "{} {} {} {} {} | at {} {} {} | turn {} {} {} {} | {}",
                    spec.id,
                    room.id,
                    placed.item,
                    placed.instance,
                    placed.part,
                    round(t.x),
                    round(t.y),
                    round(t.z),
                    round(q.x),
                    round(q.y),
                    round(q.z),
                    round(q.w),
                    footprint.join(", ")
                ));
            }
        }
    }
    lines.join("\n") + "\n"
}

/// The furnisher stands every piece where it stood before the household catalogue gained
/// sockets and its barrels, crates, candles and rug became families: the record was written
/// once, before that change, and a socket, an element or a family never moves a piece.
/// `RECORD_FURNISHED=1` writes the record again.
#[test]
fn the_furnisher_places_what_it_placed_before() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/furnished.txt");
    let now = furnished_record();
    if std::env::var_os("RECORD_FURNISHED").is_some() {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("the data directory");
        std::fs::write(&path, &now).expect("the record is written");
        return;
    }
    let before = std::fs::read_to_string(&path).expect("the record exists");
    let changed: Vec<String> = before
        .lines()
        .zip(now.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, b)| format!("was {a}\nnow {b}"))
        .take(8)
        .collect();
    assert_eq!(
        before.lines().count(),
        now.lines().count(),
        "the furnisher places {} pieces, {} before",
        now.lines().count(),
        before.lines().count()
    );
    assert!(changed.is_empty(), "{}", changed.join("\n"));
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
