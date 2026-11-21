//! The settlement holds the numbers the game is built on: how far it streams,
//! where its doors and its bridge stand, and that its road is walkable.
//!
//! Every test but two generates the world and nothing else, so it needs no
//! kernel run and no bake. The keep's chimney test meshes the keep yard. The
//! last cooks the whole content step and is ignored; run it in release.
use std::collections::BTreeSet;
use std::sync::OnceLock;

use ashlar::glam::DVec2;
use ashlar::{MaterialLibrary, Surface};
use ashlar_content::{Content, MaterialOutput, TextureEncoding};
use ashlar_showcase::hamlet::{BRIDGE_END, BRIDGE_WATER_DROP};
use ashlar_world::{GeneratedWorld, StructurePad, generate_world, parse_manifest_ron};
use integration_content::houses::{self, HOUSE_DOORS, SITES};
use integration_content::settlement::{
    self, BRIDGE, BRIDGE_DECK, CHUNK_SIZE, COTTAGE_DOOR, COTTAGE_DOORSTEP, COTTAGE_PLOT,
    FAR_DISTANCE, GREEN, GREEN_DOOR, KEEP, KEEP_CHIMNEY, KEEP_DOORSTEP, KEEP_GATE, KEEP_PAD,
    KEEP_PLOT, LOAD_DISTANCE, SPAWN, UNLOAD_DISTANCE, WALK, bridge_along, green_doorstep_local,
    spec,
};
use integration_content::{
    CookOptions, IMPOSTOR_TREES, ROCK_REACH, ROCKS, SMALL_PROPS, SMALL_REACH, TREE_REACH,
    WORLD_DIR, cook, manifest_files, shape_props,
};

/// The settlement, generated once for every test in this file that only
/// reads it.
fn world() -> &'static GeneratedWorld {
    static WORLD: OnceLock<GeneratedWorld> = OnceLock::new();
    WORLD.get_or_init(|| generate_world(&spec()).expect("the settlement generates"))
}

/// The chunk holding a world point, and the point in that chunk's frame.
fn chunk_of(world: &GeneratedWorld, [x, z]: [f64; 2]) -> ([i32; 2], [f64; 2]) {
    let size = world.manifest.chunk_size;
    #[expect(clippy::cast_possible_truncation, reason = "a chunk index")]
    let coords = [
        (x / size + 0.5).floor() as i32,
        (z / size + 0.5).floor() as i32,
    ];
    (
        coords,
        [
            x - f64::from(coords[0]) * size,
            z - f64::from(coords[1]) * size,
        ],
    )
}

/// The road layer's weight under a world point.
fn paved(world: &GeneratedWorld, point: [f64; 2]) -> f32 {
    let (coords, [x, z]) = chunk_of(world, point);
    world.chunk_specs[&coords].sample_splat_weights(x, z)[3]
}

/// Metres from a point to the nearest point of a chunk's square, as the
/// streaming plugin measures it.
fn to_square(point: [f64; 2], coords: [i32; 2]) -> f64 {
    let half = CHUNK_SIZE * 0.5;
    let gap = |p: f64, c: i32| ((p - f64::from(c) * CHUNK_SIZE).abs() - half).max(0.0);
    DVec2::new(gap(point[0], coords[0]), gap(point[1], coords[1])).length()
}

/// The points of [`WALK`], at most a metre apart.
fn walk_points() -> Vec<[f64; 2]> {
    let mut points = vec![WALK[0]];
    for pair in WALK.windows(2) {
        let (a, b) = (DVec2::from(pair[0]), DVec2::from(pair[1]));
        let mut steps = 1_u32;
        while f64::from(steps) < a.distance(b) {
            steps += 1;
        }
        for step in 1..=steps {
            points.push(a.lerp(b, f64::from(step) / f64::from(steps)).to_array());
        }
    }
    points
}

/// The world's own record of a placed structure.
fn placed(world: &GeneratedWorld, id: &str) -> [f64; 3] {
    world
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.structures)
        .find(|structure| structure.id == id)
        .unwrap_or_else(|| panic!("the world places no {id}"))
        .translation
}

#[test]
fn the_settlement_is_fifteen_chunks_that_stream_out_of_reach() {
    let world = world();
    assert_eq!(world.manifest.chunks.len(), 15);
    assert!((world.manifest.chunk_size - 64.0).abs() < 1e-12);
    let coords: BTreeSet<[i32; 2]> = world.manifest.chunks.iter().map(|c| c.coords).collect();
    let wanted: BTreeSet<[i32; 2]> = (0..=4).flat_map(|x| (0..=2).map(move |z| [x, z])).collect();
    assert_eq!(coords, wanted);
    assert!((world.manifest.stream_load_distance - LOAD_DISTANCE).abs() < 1e-6);
    assert!((world.manifest.stream_unload_distance - UNLOAD_DISTANCE).abs() < 1e-6);
    assert!((LOAD_DISTANCE - 100.0).abs() < 1e-6 && (UNLOAD_DISTANCE - 122.0).abs() < 1e-6);

    let (keep_chunk, _) = chunk_of(world, KEEP);
    let (green_chunk, _) = chunk_of(world, GREEN);
    let unload = f64::from(UNLOAD_DISTANCE);
    assert!(
        to_square(SPAWN, keep_chunk) > unload,
        "the keep's chunk is {:.1} m from the spawn",
        to_square(SPAWN, keep_chunk)
    );
    assert!(
        to_square(KEEP_GATE, green_chunk) > unload,
        "the green's chunk is {:.1} m from the keep gate",
        to_square(KEEP_GATE, green_chunk)
    );
    for point in walk_points() {
        for chunk in &coords {
            let distance = to_square(point, *chunk);
            assert!(
                distance <= f64::from(FAR_DISTANCE),
                "chunk {chunk:?} is {distance:.1} m from {point:?} on the walk"
            );
        }
    }
}

#[test]
fn the_settlement_generates_the_same_world_twice() {
    let first = world();
    let second = generate_world(&spec()).expect("the settlement generates");
    assert_eq!(
        first.manifest_ron().expect("a manifest"),
        second.manifest_ron().expect("a manifest")
    );
    assert_eq!(
        first.terrain_chunks.keys().collect::<Vec<_>>(),
        second.terrain_chunks.keys().collect::<Vec<_>>()
    );
    for (coords, prop) in &first.terrain_chunks {
        assert!(
            prop.write().expect("a terrain chunk writes")
                == second.terrain_chunks[coords]
                    .write()
                    .expect("a terrain chunk writes"),
            "terrain chunk {coords:?} differs between two generations"
        );
    }
    for (key, prop) in &first.prop_catalog {
        assert!(
            prop.write().expect("a prop writes")
                == second.prop_catalog[key].write().expect("a prop writes"),
            "prop {key} differs between two generations"
        );
    }
}

#[test]
fn the_doorsteps_are_where_the_plans_put_them() {
    let close = |a: [f64; 2], b: [f64; 2]| DVec2::from(a).distance(DVec2::from(b)) < 1e-3;
    let cottage = COTTAGE_PLOT.plan_point(COTTAGE_DOORSTEP[0], COTTAGE_DOORSTEP[1]);
    assert!(close(cottage, COTTAGE_DOOR), "{cottage:?}");
    let keep = KEEP_PLOT.plan_point(KEEP_DOORSTEP[0], KEEP_DOORSTEP[1]);
    assert!(close(keep, KEEP_GATE), "{keep:?}");
    let local = green_doorstep_local();
    let green = [GREEN[0] + local[0], GREEN[1] + local[1]];
    assert!(close(green, GREEN_DOOR), "{green:?}");
    // Each house's doorstep is 1.2 m out from its street door, where its
    // plan put the door.
    for (house, door) in houses::houses()
        .expect("the houses generate")
        .iter()
        .zip(HOUSE_DOORS)
    {
        let at = house.doorstep();
        assert!(
            close(at, door),
            "{}: {at:?}, written {door:?}",
            house.site.id
        );
    }
    // The keep's gate faces west: the doorstep is west of the keep.
    const { assert!(KEEP_GATE[0] < KEEP[0] - 2.0) };
}

#[test]
fn the_keep_stands_two_metres_above_its_natural_ground() {
    let mut natural = spec();
    for structure in &mut natural.structures {
        if structure.id == "keep" {
            let pad = structure.pad.as_ref().expect("the keep has a pad");
            structure.pad = Some(StructurePad::auto(pad.half_extents_xz, pad.blend_margin));
        }
    }
    let natural = generate_world(&natural).expect("the settlement generates");
    let ground = placed(&natural, "keep")[1];
    assert!(
        (KEEP_PAD - ground - 2.0).abs() < 0.01,
        "the keep's pad at {KEEP_PAD} stands {:.3} m above its ground",
        KEEP_PAD - ground
    );
    assert!((placed(world(), "keep")[1] - KEEP_PAD).abs() < 1e-9);
}

/// The game hangs the keep's smoke at [`KEEP_CHIMNEY`] without reading the
/// keep, so the number has to be where the chimney is. A ray straight down
/// through the middle of the chimney stack's proxy meets the top of the
/// chimney; placed as the world places the keep, that is the constant.
#[test]
fn the_keeps_chimney_top_is_where_the_settlement_says() {
    use ashlar::glam::{DQuat, DVec3};
    use ashlar_manifold::{ManifoldMesher, mesh_building};

    let yard = ashlar_showcase::yard::building().expect("the keep yard builds");
    let meshed = mesh_building(&yard, &ManifoldMesher::default()).expect("the keep yard meshes");
    let colliders = meshed.colliders();
    let stack = colliders
        .iter()
        .find(|collider| collider.element == "chimney_stack")
        .expect("the keep's chimney stack has a proxy");
    let low = stack
        .solid
        .vertices
        .iter()
        .copied()
        .fold(DVec3::INFINITY, DVec3::min);
    let high = stack
        .solid
        .vertices
        .iter()
        .copied()
        .fold(DVec3::NEG_INFINITY, DVec3::max);
    let middle = 0.5 * (low + high);
    let hit = meshed
        .pick_ray(DVec3::new(middle.x, high.y + 10.0, middle.z), DVec3::NEG_Y)
        .expect("the ray meets the keep");
    assert!(
        hit.picked.element.starts_with("chimney_"),
        "the ray down the chimney meets {} first",
        hit.picked.element
    );
    let keep = world()
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.structures)
        .find(|structure| structure.id == "keep")
        .expect("the world places the keep");
    let [x, y, z, w] = keep.rotation;
    let top = DVec3::from(keep.translation) + DQuat::from_xyzw(x, y, z, w) * hit.point;
    let off = top.distance(DVec3::from(KEEP_CHIMNEY));
    assert!(
        off < 0.05,
        "the chimney's top is at {top:.3}, {off:.3} m from KEEP_CHIMNEY {KEEP_CHIMNEY:?}"
    );
}

#[test]
fn every_door_opens_onto_the_road_at_its_pad_height() {
    let world = world();
    let houses = SITES
        .iter()
        .zip(HOUSE_DOORS)
        .map(|(site, door)| (site.id, door, site.id));
    for (label, door, id) in [
        ("cottage", COTTAGE_DOOR, "cottage"),
        ("keep", KEEP_GATE, "keep"),
        ("green", GREEN_DOOR, "green"),
    ]
    .into_iter()
    .chain(houses)
    {
        let pad = placed(world, id)[1];
        let height = world.sample_height(door[0], door[1]);
        assert!(
            (height - pad).abs() < 0.1,
            "the {label}'s doorstep is at {height:.3}, its pad at {pad:.3}"
        );
        let road = paved(world, door);
        assert!(road > 0.5, "the {label}'s doorstep is paved {road:.3}");
    }
}

#[test]
fn the_bridge_stands_its_drop_above_the_river_and_meets_the_road_at_both_ends() {
    let world = world();
    let (coords, [x, z]) = chunk_of(world, BRIDGE);
    let water = world.chunk_specs[&coords]
        .water_height(x, z)
        .expect("the bridge crosses water");
    assert!(
        (BRIDGE_DECK - water - BRIDGE_WATER_DROP).abs() < 0.03,
        "deck {BRIDGE_DECK} over water {water:.3}"
    );
    assert!((placed(world, "bridge")[1] - BRIDGE_DECK).abs() < 1e-9);
    for side in [-1.0, 1.0] {
        let point = bridge_along(side * (BRIDGE_END + 0.5));
        let height = world.sample_height(point[0], point[1]);
        assert!(
            (height - BRIDGE_DECK).abs() < 0.04,
            "the ground at {point:?} is {height:.3}, the deck {BRIDGE_DECK}"
        );
        let road = paved(world, point);
        assert!(road > 0.98, "the road at {point:?} is paved {road:.3}");
    }
}

#[test]
fn the_walk_runs_on_paved_ground() {
    let world = world();
    let span = BRIDGE_END;
    let points: Vec<[f64; 2]> = walk_points()
        .into_iter()
        .filter(|p| (p[0] - BRIDGE[0]).abs() > span)
        .collect();
    assert!(points.len() > 200, "{} points", points.len());
    for point in &points {
        let road = paved(world, *point);
        assert!(road > 0.5, "the walk at {point:?} is paved {road:.3}");
    }
    let mut steepest = (0.0_f64, [0.0; 2]);
    for pair in points.windows(2) {
        let run = DVec2::from(pair[0]).distance(DVec2::from(pair[1]));
        if run > 1.5 {
            // The gap where the bridge was left out.
            continue;
        }
        let rise = (world.sample_height(pair[1][0], pair[1][1])
            - world.sample_height(pair[0][0], pair[0][1]))
        .abs()
            / run;
        if rise > steepest.0 {
            steepest = (rise, pair[1]);
        }
    }
    assert!(
        steepest.0 <= 0.36,
        "the walk rises {:.3} m in a metre at {:?}",
        steepest.0,
        steepest.1
    );
}

#[test]
fn trees_end_in_impostors_and_small_props_before_the_far_ring() {
    let before = world().clone();
    let mut after = before.clone();
    shape_props(&mut after);
    let reach = |key: &str| after.prop_catalog[key].levels.last().and_then(|l| l.until);
    for key in IMPOSTOR_TREES {
        assert_eq!(reach(key), Some(TREE_REACH), "{key}");
    }
    assert!((TREE_REACH - 150.0).abs() < 1e-6);
    for key in SMALL_PROPS {
        assert_eq!(reach(key), Some(SMALL_REACH), "{key}");
    }
    assert!((SMALL_REACH - 70.0).abs() < 1e-6);
    for key in ROCKS {
        assert_eq!(reach(key), Some(ROCK_REACH), "{key}");
    }
    assert!((ROCK_REACH - 200.0).abs() < 1e-6);
    assert_eq!(reach("bluff"), None, "the bluff is drawn at every distance");

    // Nothing but those last distances changed.
    assert_eq!(before.terrain_chunks, after.terrain_chunks);
    assert_eq!(before.manifest, after.manifest);
    assert_eq!(
        before.prop_catalog.keys().collect::<Vec<_>>(),
        after.prop_catalog.keys().collect::<Vec<_>>()
    );
    for (key, shaped) in &after.prop_catalog {
        let mut restored = shaped.clone();
        let original = &before.prop_catalog[key];
        if let (Some(level), Some(was)) = (restored.levels.last_mut(), original.levels.last()) {
            level.until = was.until;
        }
        assert!(
            restored == *original,
            "{key} changed past its last distance"
        );
    }
}

#[test]
fn terrain_level_zero_ends_before_a_far_chunk_begins() {
    // A far chunk spawns what is drawn past `LOAD_DISTANCE` less the far
    // ring's 20 m overhang, and the plugin fades a level out over a tenth of
    // its distance beyond it.
    let far_filter = f64::from(LOAD_DISTANCE) - 20.0;
    let world = world();
    assert!(!world.terrain_chunks.is_empty());
    for (coords, terrain) in &world.terrain_chunks {
        let until = terrain.levels[0]
            .until
            .unwrap_or_else(|| panic!("chunk {coords:?}: terrain level 0 has no end"));
        let faded = f64::from(until) * 1.1;
        assert!(
            faded < far_filter,
            "chunk {coords:?}: terrain level 0 fades out by {faded} m, past the far filter's {far_filter} m"
        );
    }
}

/// The distance from `p` to the segment `a`–`b`.
fn to_segment(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = if ab.length_squared() > 0.0 {
        ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// Whether `p` is inside the ring.
fn in_ring(p: DVec2, ring: &[DVec2]) -> bool {
    let mut inside = false;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

/// The least distance between two closed rings, zero where they overlap.
fn between(a: &[DVec2], b: &[DVec2]) -> f64 {
    if a.iter().any(|p| in_ring(*p, b)) || b.iter().any(|p| in_ring(*p, a)) {
        return 0.0;
    }
    let edges = |ring: &[DVec2]| -> Vec<(DVec2, DVec2)> {
        (0..ring.len())
            .map(|i| (ring[i], ring[(i + 1) % ring.len()]))
            .collect()
    };
    let mut least = f64::INFINITY;
    for (a0, a1) in edges(a) {
        for (b0, b1) in edges(b) {
            least = least
                .min(to_segment(a0, b0, b1))
                .min(to_segment(a1, b0, b1))
                .min(to_segment(b0, a0, a1))
                .min(to_segment(b1, a0, a1));
        }
    }
    least
}

/// A plan rectangle from `min` to `max`, placed by `plot`.
fn placed_rect(plot: settlement::Plot, min: [f64; 2], max: [f64; 2]) -> Vec<DVec2> {
    [
        [min[0], min[1]],
        [max[0], min[1]],
        [max[0], max[1]],
        [min[0], max[1]],
    ]
    .map(|[x, z]| DVec2::from(plot.plan_point(x, z)))
    .to_vec()
}

#[test]
fn the_houses_stand_clear_of_the_road_and_each_other() {
    let spec = spec();
    let rings: Vec<(&str, Vec<DVec2>)> = SITES
        .iter()
        .map(|site| {
            let ring = houses::footprint(site).expect("a village house");
            (site.id, ring.into_iter().map(DVec2::from).collect())
        })
        .collect();
    // The other structures near the houses: the green's cottage, by its
    // walls and its eaves' overhang of 0.4 m, its lamp, and the timber
    // cottage with its porch.
    let (x, z, turn, _) = integration_content::kit::COTTAGE;
    let green_cottage = placed_rect(
        settlement::Plot {
            centre: [GREEN[0] + x, GREEN[1] + z],
            yaw: turn,
            offset: [0.0, 0.0],
        },
        [-0.4, 0.0],
        [6.4, 5.0],
    );
    let lamp = vec![DVec2::from(GREEN); 3];
    let timber = placed_rect(COTTAGE_PLOT, [-0.3, -2.2], [9.9, 7.3]);
    let mut others: Vec<(&str, Vec<DVec2>)> = vec![
        ("the green's cottage", green_cottage),
        ("the green's lamp", lamp),
        ("the timber cottage", timber),
    ];
    others.extend(rings.iter().cloned());

    for (index, (id, ring)) in rings.iter().enumerate() {
        for (other, theirs) in &others {
            if other == id {
                continue;
            }
            let gap = between(ring, theirs);
            assert!(gap >= 4.0, "{id} stands {gap:.2} m from {other}");
        }
        // Every road but the house's own spur, which starts at its doorstep.
        for road in &spec.roads {
            if DVec2::from(road.points[0]).distance(DVec2::from(HOUSE_DOORS[index])) < 1e-9 {
                continue;
            }
            let line: Vec<DVec2> = road.points.iter().copied().map(DVec2::from).collect();
            let mut least = f64::INFINITY;
            for pair in line.windows(2) {
                for corner in ring {
                    least = least.min(to_segment(*corner, pair[0], pair[1]));
                }
                for (i, a) in ring.iter().enumerate() {
                    let b = ring[(i + 1) % ring.len()];
                    least = least
                        .min(to_segment(pair[0], *a, b))
                        .min(to_segment(pair[1], *a, b));
                }
            }
            let edge = least - road.width * 0.5;
            assert!(
                edge >= 3.0,
                "{id} stands {edge:.2} m from the paved edge of the road through {:?}",
                road.points[0]
            );
        }
    }
}

/// Where the ignored test cooks: a directory of its own under the target
/// directory, emptied first.
fn scratch_root() -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("integration-settlement");
    if root.exists() {
        std::fs::remove_dir_all(&root).expect("clearing the scratch root");
    }
    root
}

/// Every loose thing a structure of `cooked` names is a thing file the step
/// wrote under `root`, binding only baked materials, and the houses name some.
fn every_named_thing_is_written(root: &std::path::Path, cooked: &integration_content::Cooked) {
    // Every loose thing a structure names is a thing file the step wrote,
    // and the houses name some.
    let written: std::collections::BTreeSet<&str> = cooked
        .things
        .iter()
        .map(|thing| thing.path.as_str())
        .collect();
    assert_eq!(
        written.len(),
        cooked.things.len(),
        "a thing file listed twice"
    );
    let mut named = 0;
    for file in manifest_files(&cooked.world) {
        let bytes = std::fs::read(root.join(&file)).expect("a structure is written");
        let structure = ashlar::CookedBuilding::read(&bytes).expect("a structure reads");
        for thing in &structure.things {
            named += 1;
            assert!(
                written.contains(thing.asset.as_str()),
                "{file} names {}, which the step did not write",
                thing.asset
            );
        }
    }
    assert!(named > 40, "the houses name {named} loose things");
    for path in &written {
        let bytes = std::fs::read(root.join(path)).expect("a thing file is written");
        let thing = ashlar::CookedBuilding::read(&bytes).expect("a thing file reads");
        assert!(thing.thing.is_some(), "{path} is not a thing file");
        for binding in &thing.bindings {
            assert!(
                cooked.bound.contains(&binding.material),
                "{path} binds {}, which was not baked",
                binding.material
            );
        }
    }
}

#[test]
#[ignore = "cooks the whole settlement; run in release"]
fn the_content_step_writes_a_world_the_game_can_read() {
    let root = scratch_root();
    let cache = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/integration-content/cache");
    let content = Content::new(&root)
        .resolution(Some(512))
        .threads(std::num::NonZeroUsize::new(3))
        .cache(Some(cache));
    let outputs = [MaterialOutput {
        directory: "materials",
        encoding: TextureEncoding::Raw,
    }];
    let cooked = cook(
        &content,
        &CookOptions {
            outputs: &outputs,
            impostors: true,
        },
    )
    .expect("the content step runs");

    let manifest_text = std::fs::read_to_string(root.join(&cooked.world.manifest_path))
        .expect("the manifest is written");
    assert_eq!(
        cooked.world.manifest_path,
        format!("{WORLD_DIR}/manifest.world.ron")
    );
    let manifest = parse_manifest_ron(&manifest_text).expect("the manifest parses");
    assert_eq!(manifest, cooked.world.manifest);
    assert_eq!(manifest.chunks.len(), 15);
    assert_eq!(manifest.id, settlement::WORLD_ID);
    for file in manifest_files(&cooked.world) {
        assert!(
            root.join(&file).is_file(),
            "{file} is named but not written"
        );
    }

    every_named_thing_is_written(&root, &cooked);

    for key in IMPOSTOR_TREES {
        let path = root
            .join(WORLD_DIR)
            .join("props")
            .join(format!("{key}.ashlar"));
        let prop =
            ashlar::CookedBuilding::read(&std::fs::read(&path).expect("the tree is written"))
                .expect("the tree reads");
        let last = prop.levels.last().expect("a level");
        let impostor = last
            .impostor
            .as_ref()
            .unwrap_or_else(|| panic!("the {key} has no impostor"));
        assert!(last.until.is_none());
        let before = &prop.levels[prop.levels.len() - 2];
        assert_eq!(before.until, Some(TREE_REACH), "{key}");
        for map in [&impostor.albedo, &impostor.normal_depth] {
            assert!(
                root.join(map).is_file(),
                "{key}'s impostor map {map} is missing"
            );
        }
    }

    assert_eq!(
        cooked.libraries,
        vec!["materials/library.materials.ron".to_owned()]
    );
    let library: MaterialLibrary = ron::from_str(
        &std::fs::read_to_string(root.join(&cooked.libraries[0])).expect("the library is written"),
    )
    .expect("the library parses");
    assert!(cooked.bound.len() > 10, "{:?}", cooked.bound);
    for key in &cooked.bound {
        assert!(
            library.materials.contains_key(key),
            "the library lacks bound {key}"
        );
    }
    let splat_layers: Vec<&String> = library
        .materials
        .values()
        .filter_map(|definition| definition.terrain_splat.as_ref())
        .flat_map(|splat| &splat.layers)
        .collect();
    assert!(!splat_layers.is_empty(), "no terrain splat is bound");
    for layer in splat_layers {
        assert!(
            library.materials.contains_key(layer),
            "the library lacks splat layer {layer}"
        );
    }
    for (key, definition) in &library.materials {
        assert!(
            !matches!(
                definition.surface,
                Surface::Graph(_) | Surface::Shader { .. }
            ),
            "{key} is not baked to files: {:?}",
            definition.surface
        );
    }
    std::fs::remove_dir_all(&root).expect("clearing the scratch root");
}

/// No house's ground floor lies in the plane of the ground graded under it,
/// where the two would fight for depth and the grass would show through the
/// boards: the terrain under every ground-floor room is at least 1.5 cm under
/// the finished floor.
#[test]
fn every_house_floor_stands_clear_of_the_ground_under_it() {
    let world = world();
    for house in houses::houses().expect("the houses generate") {
        let floor_y = placed(world, house.site.id)[1];
        let mut highest = f64::NEG_INFINITY;
        for room in house
            .generated
            .report
            .rooms
            .iter()
            .filter(|r| r.storey == 0)
        {
            let (lo, hi) = room.ring.iter().fold(
                ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
                |(lo, hi), p| {
                    (
                        [lo[0].min(p[0]), lo[1].min(p[1])],
                        [hi[0].max(p[0]), hi[1].max(p[1])],
                    )
                },
            );
            let mut x = lo[0];
            while x <= hi[0] {
                let mut z = lo[1];
                while z <= hi[1] {
                    let [wx, wz] = house.plot.plan_point(x, z);
                    let ground = world.sample_height(wx, wz);
                    highest = highest.max(ground - (floor_y + room.floor));
                    z += 0.25;
                }
                x += 0.25;
            }
        }
        assert!(
            highest <= -0.015,
            "{}: the ground stands {highest:.3} m from its floor",
            house.site.id
        );
    }
}

/// HSV saturation and value of a linear colour.
fn saturation_value([r, g, b]: [f32; 3]) -> (f32, f32) {
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    (if high > 0.0 { (high - low) / high } else { 0.0 }, high)
}

/// The settlement's palette is muted against the showcase's: every colour it
/// tunes is darker than the showcase's, no more than 0.6 saturated and no
/// brighter than 0.92. Darker, and not less saturated: an old wash or an
/// unbleached cloth is a dimmer and slightly yellower white, which measures a
/// little more saturated than the clean one. The interior plaster shows its
/// thrown coat and is damp at the floor.
#[test]
fn the_slice_palette_is_muted() {
    use integration_content::palette::{COLOURS, PAINTS, WALLS};
    let showcase = ashlar_showcase::library::materials();
    let (_, tuned) = integration_content::materials();
    for (key, _) in COLOURS.iter().chain(&PAINTS).chain(&WALLS) {
        let (sat, value) = saturation_value(tuned.materials[*key].base_color);
        let (_, was) = saturation_value(showcase.materials[*key].base_color);
        assert!(
            sat <= 0.6 + 1e-6 && value <= 0.92 + 1e-6 && value < was,
            "{key}: saturation {sat:.3}, value {value:.3}, the showcase's value {was:.3}"
        );
    }
    let plaster = &tuned.materials["showcase:interior-plaster"];
    let Surface::Graph(bake) = &plaster.surface else {
        panic!("the interior plaster bakes its graph");
    };
    assert_eq!(
        bake.params.get("smoothness"),
        Some(&ashlar::ParamValue::Float(0.55))
    );
    assert!(plaster.smart.is_some_and(|s| s.rising_damp > 0.0));
}

#[test]
fn every_structure_the_spec_names_is_built() {
    let houses = houses::houses().expect("the houses generate");
    let built = integration_content::structures_of(&houses, world()).expect("the structures build");
    let spec = spec();
    let named: BTreeSet<&str> = spec
        .structures
        .iter()
        .map(|structure| structure.asset_key.as_str())
        .collect();
    let have: BTreeSet<&str> = built.buildings.keys().map(String::as_str).collect();
    assert_eq!(
        named, have,
        "the spec names and the structures built differ"
    );
    // The yards, the common and the streets have no pad.
    for structure in &spec.structures {
        let added = structure.id.ends_with("-yard")
            || structure.id == integration_content::streets::COMMON
            || structure.id.starts_with("street-");
        if added {
            assert!(structure.pad.is_none(), "{} has a pad", structure.id);
        }
    }
    assert!(have.len() >= 8 + 5 + 1 + 2, "{have:?}");
}
