//! The settlement holds the numbers the game is built on: how far it streams,
//! where its doors and its bridge stand, and that its road is walkable.
//!
//! Every test but the last generates the world and nothing else, so it needs
//! no kernel run and no bake. The last cooks the whole content step and is
//! ignored; run it in release.
use std::collections::BTreeSet;
use std::sync::OnceLock;

use ashlar::glam::DVec2;
use ashlar::{MaterialLibrary, Surface};
use ashlar_content::{Content, MaterialOutput, TextureEncoding};
use ashlar_showcase::hamlet::{BRIDGE_END, BRIDGE_WATER_DROP};
use ashlar_world::{GeneratedWorld, StructurePad, generate_world, parse_manifest_ron};
use integration_content::settlement::{
    self, BRIDGE, BRIDGE_DECK, CHUNK_SIZE, COTTAGE_DOOR, COTTAGE_DOORSTEP, COTTAGE_PLOT,
    FAR_DISTANCE, GREEN, GREEN_DOOR, KEEP, KEEP_DOORSTEP, KEEP_GATE, KEEP_PAD, KEEP_PLOT,
    LOAD_DISTANCE, SPAWN, UNLOAD_DISTANCE, WALK, bridge_along, green_doorstep_local, spec,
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

#[test]
fn every_door_opens_onto_the_road_at_its_pad_height() {
    let world = world();
    for (label, door, id) in [
        ("cottage", COTTAGE_DOOR, "cottage"),
        ("keep", KEEP_GATE, "keep"),
        ("green", GREEN_DOOR, "green"),
    ] {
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

/// Where the ignored test cooks: a directory of its own under the target
/// directory, emptied first.
fn scratch_root() -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("integration-settlement");
    if root.exists() {
        std::fs::remove_dir_all(&root).expect("clearing the scratch root");
    }
    root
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
