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
            // A thing on the floor stands on it, so its origin may be at
            // the floor's height.
            assert!(
                p.y > room.floor - 1e-6 && p.y < room.floor + room.height,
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
#[expect(
    clippy::too_many_lines,
    reason = "one walk over every thing of the slice"
)]
fn the_slice_draws_each_thing_as_it_decided() {
    let mut journals = 0;
    let mut kinds: BTreeMap<(&str, &str), usize> = BTreeMap::new();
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
            // A bookcase's shelf, or a tier of a shelf the wall rules hung.
            let shelf = placement.socket.as_deref().is_some_and(|socket| {
                socket.starts_with("shelf-")
                    || (socket.starts_with("top-")
                        && placement
                            .host
                            .as_deref()
                            .is_some_and(|host| host.contains("/wall/")))
            });
            // A table, desk or worktable's top, by the host's catalogue item.
            let on_table = placement.socket.as_deref() == Some("top")
                && placement.host.as_deref().is_some_and(|host| {
                    ["-table-", "-desk-", "-worktable-"]
                        .iter()
                        .any(|item| host.contains(item))
                });
            let expected = match family {
                "village:book" if open => Disposition::Unique,
                "village:book" if shelf => Disposition::Merged,
                "village:book"
                | "village:cup"
                | "village:bowl"
                | "village:plate"
                | "village:jug"
                | "village:tankard"
                | "village:bucket"
                | "village:lantern"
                | "village:candlestick" => Disposition::Instanced,
                "village:kettle"
                    if !placement
                        .host
                        .as_deref()
                        .is_some_and(|host| host.contains("-range-")) =>
                {
                    Disposition::Instanced
                }
                "village:loaf" | "village:cheese" | "village:bottle" | "village:crock"
                    if on_table =>
                {
                    Disposition::Instanced
                }
                _ => Disposition::Merged,
            };
            *kinds
                .entry((
                    family,
                    if expected == Disposition::Merged {
                        "merged"
                    } else {
                        "loose"
                    },
                ))
                .or_default() += 1;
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
    println!("{kinds:#?}");
    // The new kinds the play layer takes are loose somewhere in the four
    // houses, and the set dressing is merged.
    for family in ["village:cheese", "village:bucket"] {
        assert!(
            kinds.contains_key(&(family, "loose")),
            "no loose {family}: {kinds:?}"
        );
    }
    for family in [
        "village:sack",
        "village:picture",
        "village:crock",
        "village:kettle",
    ] {
        assert!(
            kinds.contains_key(&(family, "merged")),
            "no merged {family}: {kinds:?}"
        );
    }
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

/// The most level-0 triangles one room may draw, merged and loose: 48,000,
/// the populate design's, up from 40,000 for the set dressing on floors and
/// walls. The brick house's living room, two full bookcases of row books, a
/// hearth with its crane and pot, a table laid for six and a picture, was the
/// most, at 44,223, with the catalogue's barrels, crates and candles asked
/// at `detail = merged`. Tuned, with lighter row books and a room dressed
/// on its floor, walls and sills, the baker's living room is the most, at
/// 42,224.
const ROOM_TRIANGLES: usize = 48_000;

/// The most merged batches one room may draw: 18 before the populate pass,
/// 24 after it, and 31 after its tuning. The set dressing wears materials the
/// furniture did not (stoneware, sacking, wicker, rope, painted canvas,
/// herbs, a rug's wool), and each is a batch of its own in the room's group;
/// tuned, rooms measured 15 to 30, the stone kitchen the most.
const ROOM_BATCHES: usize = 31;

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
                || cost.batches > ROOM_BATCHES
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

/// The yards, the common and the streets, built once over the world.
fn outdoors() -> &'static integration_content::Structures {
    static BUILT: OnceLock<integration_content::Structures> = OnceLock::new();
    BUILT.get_or_init(|| {
        let world = ashlar_world::generate_world(&integration_content::settlement::spec()).unwrap();
        integration_content::structures_of(built(), &world).unwrap()
    })
}

/// Every loose thing outdoors, as `(structure, its building, its files)`.
fn outdoor_sets() -> Vec<(
    String,
    &'static ashlar::Building,
    &'static [ashlar::ThingFile],
)> {
    let built = outdoors();
    built
        .yards
        .iter()
        .map(|yard| {
            (
                yard.plan.id.to_owned(),
                &yard.building,
                yard.things.as_slice(),
            )
        })
        .chain(
            built
                .streets
                .iter()
                .map(|each| (each.id.clone(), &each.building, each.things.as_slice())),
        )
        .collect()
}

#[test]
fn an_outdoor_loose_thing_is_baked_under_the_open_sky() {
    let mut outside = 0;
    for (id, building, files) in outdoor_sets() {
        let by_path: BTreeMap<&str, &ashlar::ThingFile> = files
            .iter()
            .map(|file| (file.path.as_str(), file))
            .collect();
        for thing in building.things() {
            let at = format!("{id}/{}", thing.id);
            assert!(thing.room.is_none(), "{at} is outdoors and names a room");
            assert_eq!(thing.class, "outdoor", "{at}");
            let file = by_path[thing.asset.as_str()];
            // The open sky: no element baked as standing indoors.
            for part in &file.building.recipe().parts {
                for element in &part.elements {
                    let sky = element.occlusion.map_or(1.0, |occlusion| occlusion.sky);
                    assert!(
                        sky > 10.0 * houses::INDOOR_SKY,
                        "{at}'s {} is baked under {sky} of the sky",
                        element.id
                    );
                }
            }
            // The outdoor class casts at its first level, where a room's
            // small things cast nothing.
            assert!(file.shadows[0], "{at}'s file casts nothing up close");
            outside += 1;
        }
    }
    assert!(outside >= 4, "only {outside} loose things outdoors");
    // Indoors, the same kinds are baked as a room's furniture is.
    for house in built() {
        for file in &house.things {
            let sky: Vec<f32> = file
                .building
                .recipe()
                .parts
                .iter()
                .flat_map(|part| &part.elements)
                .map(|element| element.occlusion.map_or(1.0, |occlusion| occlusion.sky))
                .collect();
            assert!(
                sky.iter().all(|s| *s <= houses::INDOOR_SKY + 1e-6),
                "{} is baked under the open sky indoors: {sky:?}",
                file.path
            );
        }
    }
}

#[test]
fn every_lantern_has_a_lit_twin() {
    let mut lanterns = 0;
    let mut sets: Vec<(&ashlar::Building, &[ashlar::ThingFile])> = built()
        .iter()
        .map(|house| (&house.building, house.things.as_slice()))
        .collect();
    sets.extend(
        outdoor_sets()
            .into_iter()
            .map(|(_, building, files)| (building, files)),
    );
    for (building, files) in sets {
        let paths: BTreeSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
        for thing in building
            .things()
            .iter()
            .filter(|thing| thing.kind == "lantern")
        {
            let twin = thing.asset.replace(".ashlar", "@lit.ashlar");
            assert!(paths.contains(twin.as_str()), "{} has no {twin}", thing.id);
            let file = files.iter().find(|file| file.path == twin).unwrap();
            // Lit, its panes wear the lamp's glow.
            let lamp = file
                .building
                .recipe()
                .parts
                .iter()
                .flat_map(|part| &part.elements)
                .any(|element| element.material_slot == "lamp");
            assert!(lamp, "{twin}'s panes are not lit");
            lanterns += 1;
        }
    }
    assert!(lanterns >= 3, "only {lanterns} loose lanterns");
}

#[test]
fn a_room_keeps_to_forty_loose_things_and_sixteen_files() {
    for house in built() {
        let mut rooms: BTreeMap<&str, (usize, BTreeSet<&str>)> = BTreeMap::new();
        for thing in house.building.things() {
            let room = rooms
                .entry(thing.room.as_deref().unwrap_or("-"))
                .or_default();
            room.0 += 1;
            room.1.insert(thing.asset.as_str());
        }
        for (room, (loose, files)) in &rooms {
            println!(
                "{}/{room}: {loose} loose over {} files",
                house.site.id,
                files.len()
            );
            assert!(
                *loose <= 40 && files.len() <= 16,
                "{}/{room}: {loose} loose things over {} files",
                house.site.id,
                files.len()
            );
        }
    }
}
