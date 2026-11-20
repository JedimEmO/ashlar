//! The houses' things: where the rules and the game's own hand put them, how
//! the slice draws each, and what a room costs once they are in.
//!
//! The first tests read the generated houses. The cost test cooks the four
//! houses and every loose thing file, and is ignored, so run it in release
//! (`just slice-check` does).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a test over the settlement's own buildings, where a failure is the test failing"
)]
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use ashlar::{CookedBuilding, LodPolicy, PieceOrigin, ZoneId};
use ashlar_content::Content;
use ashlar_things::Disposition;
use integration_content::houses::{self, FOOT_CHESTS, House, THINGS_DIR};

/// The four houses, generated, furnished and dressed once for every test here.
fn built() -> &'static [House] {
    static HOUSES: OnceLock<Vec<House>> = OnceLock::new();
    HOUSES.get_or_init(|| houses::houses().expect("the houses generate"))
}

/// Whether `point` lies inside the ring `ring`, by crossings.
fn in_ring(ring: &[[f64; 2]], [x, z]: [f64; 2]) -> bool {
    let mut inside = false;
    for k in 0..ring.len() {
        let [a, b] = [ring[k], ring[(k + 1) % ring.len()]];
        if (a[1] > z) != (b[1] > z) && x < a[0] + (z - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            inside = !inside;
        }
    }
    inside
}

#[test]
fn every_loose_thing_stands_in_the_room_it_names_and_ids_are_unique() {
    for house in built() {
        let refs = house.building.things();
        assert!(!refs.is_empty(), "{} has no loose things", house.site.id);
        let ids: BTreeSet<&str> = refs.iter().map(|thing| thing.id.as_str()).collect();
        assert_eq!(ids.len(), refs.len(), "{}: an id twice", house.site.id);
        let placements: BTreeSet<&str> = house.placements.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(placements.len(), house.placements.len());
        for thing in refs {
            let at = format!("{}/{}", house.site.id, thing.id);
            let room_id = thing
                .room
                .as_deref()
                .unwrap_or_else(|| panic!("{at} has no room"));
            let room = house
                .generated
                .report
                .rooms
                .iter()
                .find(|room| room.id == room_id)
                .unwrap_or_else(|| panic!("{at} names no room of the house: {room_id}"));
            let p = thing.pose.translation;
            assert!(
                in_ring(&room.ring, [p.x, p.z]),
                "{at} stands at [{:.2}, {:.2}], outside {room_id}",
                p.x,
                p.z
            );
            assert!(
                p.y > room.floor && p.y < room.floor + room.height,
                "{at} stands at {:.2} m, not between {room_id}'s floor and ceiling",
                p.y
            );
            assert!(
                thing.asset.starts_with(&format!("{THINGS_DIR}/")),
                "{at} names {}",
                thing.asset
            );
        }
    }
}

#[test]
fn the_slice_draws_each_thing_as_it_decided() {
    let mut journals = 0;
    for house in built() {
        let loose: BTreeMap<&str, &ashlar::ThingRef> = house
            .building
            .things()
            .iter()
            .map(|thing| (thing.id.as_str(), thing))
            .collect();
        let recipe = house.building.recipe();
        let instances: BTreeSet<&str> = recipe.instances.iter().map(|i| i.id.as_str()).collect();
        for placement in &house.placements {
            let id = placement.id.as_str();
            let family = placement.family.as_str();
            let open = placement.request.state.get("state").map(String::as_str) == Some("open");
            let shelf = placement
                .socket
                .as_deref()
                .is_some_and(|socket| socket.starts_with("shelf-"));
            let expected = match family {
                "village:book" if open => Disposition::Unique,
                "village:book" if shelf => Disposition::Merged,
                "village:book" | "village:cup" | "village:bowl" | "village:plate"
                | "village:jug" | "village:tankard" => Disposition::Instanced,
                _ => Disposition::Merged,
            };
            if family == "village:book" && shelf {
                assert_eq!(
                    placement.request.params.get("detail"),
                    Some(&ashlar_things::Value::Choice("row".into())),
                    "{id} is a shelf book at full detail"
                );
            }
            if expected == Disposition::Merged {
                assert!(!loose.contains_key(id), "{id} is loose");
                assert!(instances.contains(id), "{id} is not an instance");
            } else {
                let thing = loose.get(id).unwrap_or_else(|| panic!("{id} is not loose"));
                assert!(!instances.contains(id), "{id} is merged too");
                if expected == Disposition::Unique {
                    journals += 1;
                    assert!(
                        thing.tags.iter().any(|tag| tag == "readable"),
                        "{id}: {:?}",
                        thing.tags
                    );
                }
            }
        }
    }
    assert!(journals >= 1, "no open journal is unique and loose");
}

#[test]
fn every_stacked_thing_rests_on_the_one_below_and_the_largest_lies_at_the_bottom() {
    // Measured on what is drawn: each loose thing's pose and the bounds of the file it
    // names, so a stack packed for one variant and drawn as another is caught.
    let mut pairs = 0;
    for house in built() {
        let bounds: BTreeMap<&str, [[f64; 3]; 2]> = house
            .things
            .iter()
            .map(|file| (file.path.as_str(), file.meta.bounds))
            .collect();
        let mut stacks: BTreeMap<&str, BTreeMap<u32, (f64, f64, f64)>> = BTreeMap::new();
        for thing in house.building.things() {
            let Some((stack, k)) = thing.id.split_once('#') else {
                continue;
            };
            if !(stack.ends_with("/desk-stack") || stack.ends_with("/chest-top")) {
                continue;
            }
            let [lo, hi] = bounds[thing.asset.as_str()];
            let y = thing.pose.translation.y;
            let area = (hi[0] - lo[0]) * (hi[2] - lo[2]);
            stacks
                .entry(stack)
                .or_default()
                .insert(k.parse().unwrap(), (y + lo[1], y + hi[1], area));
        }
        for (stack, things) in &stacks {
            for (k, (bottom, _, area)) in things {
                let Some((_, top, below)) = k.checked_sub(1).and_then(|j| things.get(&j)) else {
                    continue;
                };
                let at = format!("{}/{stack}#{k}", house.site.id);
                assert!(
                    (bottom - top).abs() <= 0.002,
                    "{at} rests {:+.4} m off the top of the one below",
                    bottom - top
                );
                assert!(
                    area <= below,
                    "{at} covers {area:.4} m2, more than the {below:.4} below"
                );
                pairs += 1;
            }
        }
    }
    assert!(pairs >= 3, "only {pairs} stacked pairs in the four houses");
}

#[test]
fn a_laid_table_has_its_jug_and_bowl() {
    // The settings rule's centrepiece: on a table laid for six the cups take the middle, and
    // a centrepiece that cannot slide past them never goes down.
    let mut centre = BTreeMap::<&str, usize>::new();
    for house in built() {
        for placement in &house.placements {
            if placement.id.as_str().contains("/table-settings#") {
                *centre.entry(placement.family.as_str()).or_default() += 1;
            }
        }
    }
    for family in ["village:jug", "village:bowl"] {
        assert!(
            centre.get(family).copied().unwrap_or(0) >= 1,
            "no {family} on any table: {centre:?}"
        );
    }
}

#[test]
fn every_chest_with_a_candle_is_fixed_and_the_foot_chest_opens() {
    for house in built() {
        let recipe = house.building.recipe();
        for room in &house.furnished.rooms {
            for chest in room.placed.iter().filter(|placed| placed.item == "chest") {
                let part = recipe
                    .parts
                    .iter()
                    .find(|part| part.id == chest.part)
                    .expect("the chest's part");
                let lit = room.placed.iter().any(|candle| {
                    candle.item == "candle-on-chest" && {
                        let at = candle.pose.translation;
                        let (lo, hi) = chest.footprint.iter().fold(
                            ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
                            |(lo, hi), c| {
                                (
                                    [lo[0].min(c[0]), lo[1].min(c[1])],
                                    [hi[0].max(c[0]), hi[1].max(c[1])],
                                )
                            },
                        );
                        (lo[0]..=hi[0]).contains(&at.x) && (lo[1]..=hi[1]).contains(&at.z)
                    }
                });
                assert_eq!(
                    part.joints.is_empty(),
                    lit,
                    "{}'s {}: a candle on it is {lit}, and it has {} joints",
                    house.site.id,
                    chest.instance,
                    part.joints.len()
                );
                assert!(
                    lit == part.sockets.iter().any(|socket| socket.id == "lid-top"),
                    "{}'s {}: a fixed lid has a surface on top",
                    house.site.id,
                    chest.instance
                );
            }
        }
        for (name, room) in FOOT_CHESTS
            .iter()
            .filter(|(name, _)| *name == house.site.id)
        {
            let id = format!("{room}-foot-chest");
            let instance = recipe
                .instances
                .iter()
                .find(|instance| instance.id == id)
                .unwrap_or_else(|| panic!("{name} has no {id}"));
            let part = recipe
                .parts
                .iter()
                .find(|part| part.id == instance.part)
                .expect("the foot chest's part");
            assert!(
                part.joints.iter().any(|joint| joint.id == "lid"),
                "{name}'s {id} has no lid on a hinge"
            );
            assert!(
                part.elements
                    .iter()
                    .any(|element| element.id == "chest_body")
            );
        }
    }
}

/// The most level-0 triangles one room may draw, merged and loose: the design's
/// 40,000. The brick house's living room, two full bookcases of row books, a
/// hearth and a table laid for six, is the most, at 39,675.
const ROOM_TRIANGLES: usize = 40_000;

/// What one room of a cooked house costs at level 0.
#[derive(Debug, Default)]
struct RoomCost {
    loose: usize,
    files: BTreeSet<String>,
    /// The distinct (file, mesh, material) of the loose things' level 0: the draws a
    /// browser makes for them, which a book's cover, pages and bands make three of.
    pairs: BTreeSet<String>,
    batches: usize,
    triangles: usize,
}

#[test]
#[ignore = "cooks the four houses and their things; run in release"]
#[expect(
    clippy::too_many_lines,
    reason = "one walk over the houses holds every ceiling"
)]
fn each_room_costs_what_the_design_allows_and_cooks_the_same_twice() {
    let cache = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/integration-content/cache");
    let roots = [
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("integration-things-a"),
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("integration-things-b"),
    ];
    let ladder = LodPolicy::ladder();
    let mut bytes: Vec<BTreeMap<String, Vec<u8>>> = Vec::new();
    for (k, root) in roots.iter().enumerate() {
        std::fs::remove_dir_all(root).ok();
        // The first cooks through the content cache, the second from cold, so
        // the two agree only if a cold cook gives the bytes the cache holds.
        let content = Content::new(root)
            .threads(std::num::NonZeroUsize::new(3))
            .cache((k == 0).then(|| cache.clone()));
        let houses = if k == 0 {
            built().to_vec()
        } else {
            houses::houses().unwrap()
        };
        let mut written = BTreeMap::new();
        let things = integration_content::thing_files(&houses);
        for thing in content.write_things(&things).unwrap() {
            written.insert(
                thing.path.clone(),
                std::fs::read(root.join(&thing.path)).unwrap(),
            );
        }
        for house in &houses {
            let path = format!("{}.ashlar", house.site.id);
            content
                .write_building_with_props(&path, &house.building, &ladder, &house.props().unwrap())
                .unwrap();
            written.insert(path.clone(), std::fs::read(root.join(&path)).unwrap());
        }
        bytes.push(written);
    }
    assert_eq!(
        bytes[0].keys().collect::<Vec<_>>(),
        bytes[1].keys().collect::<Vec<_>>()
    );
    for (path, first) in &bytes[0] {
        assert!(first == &bytes[1][path], "{path} cooked twice differs");
    }

    let files = &bytes[0];
    let mut over = Vec::new();
    for house in built() {
        let cooked = CookedBuilding::read(&files[&format!("{}.ashlar", house.site.id)]).unwrap();
        let mut costs: BTreeMap<String, RoomCost> = BTreeMap::new();
        for piece in cooked.pieces(0) {
            let ZoneId::Room(room) = piece.zone else {
                continue;
            };
            let cost = costs.entry(room.clone()).or_default();
            if matches!(piece.origin, PieceOrigin::Group { .. }) {
                cost.batches += 1;
            }
            cost.triangles += cooked.meshes[piece.mesh as usize].indices.len() / 3;
        }
        for thing in &cooked.things {
            let file = files.get(&thing.asset).unwrap_or_else(|| {
                panic!("{} names {}, which was not written", thing.id, thing.asset)
            });
            let level = CookedBuilding::read(file).unwrap();
            assert!(level.thing.is_some(), "{} is not a thing file", thing.asset);
            let room = thing.room.clone().expect("a room");
            let cost = costs.entry(room).or_default();
            cost.loose += 1;
            cost.files.insert(thing.asset.clone());
            for piece in level.pieces(0) {
                cost.pairs.insert(format!(
                    "{}|{}|{:?}",
                    thing.asset, piece.mesh, piece.binding
                ));
            }
            cost.triangles += level.triangles()[0];
        }
        for (room, cost) in &costs {
            println!(
                "{}/{room}: {} loose over {} files and {} (mesh, material) pairs, {} merged batches, {} triangles at level 0",
                house.site.id,
                cost.loose,
                cost.files.len(),
                cost.pairs.len(),
                cost.batches,
                cost.triangles
            );
            if cost.loose > 40
                || cost.pairs.len() > 16
                || cost.batches > 18
                || cost.triangles > ROOM_TRIANGLES
            {
                over.push(format!("{}/{room}: {cost:?}", house.site.id));
            }
        }
    }
    for root in &roots {
        std::fs::remove_dir_all(root).ok();
    }
    assert!(
        over.is_empty(),
        "over the design's ceilings:\n{}",
        over.join("\n")
    );
}
