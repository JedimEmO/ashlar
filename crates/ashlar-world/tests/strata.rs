//! A world's strata are placed chunk by chunk and tile the world.
//!
//! [`generate_world`] places every [`ScatterStratum`] on every chunk with the
//! world's seed. These tests hold the result to what a cooked world relies on: the
//! manifest names each chunk's scatter file and each species' prop, no point is in
//! two chunks and none is missing at a border, and a world without strata has a
//! manifest that does not mention scatter at all.

use std::collections::BTreeSet;

use ashlar::{
    FaceSource, TriangleMesh,
    glam::DVec3,
    prop::{Prop, PropLevel, PropPiece},
    scatter::{ScatterFile, ScatterId},
};
use ashlar_world::{
    BiomeScatterRule, GeneratedWorld, ScatterClearing, ScatterDensity, ScatterLayer, ScatterPatch,
    ScatterStratum, WorldBiome, WorldError, WorldPropArchetype, WorldPropSource, WorldSpec,
    WorldStructure, WorldTerrainConfig, generate_world, parse_manifest_ron,
};

/// One triangle, so a species costs nothing to build.
fn marker(key: &str) -> WorldPropArchetype {
    let mut mesh = TriangleMesh::default();
    let points = [DVec3::ZERO, DVec3::X, DVec3::Y];
    mesh.push_triangle(
        points,
        [DVec3::Z; 3],
        points.map(|p| [p.x, p.y]),
        FaceSource::BODY,
    );
    let prop = Prop::new(
        format!("test:{key}"),
        vec![PropLevel {
            pieces: vec![PropPiece {
                mesh,
                material: "library:glass".into(),
            }],
            ..PropLevel::default()
        }],
        Vec::new(),
    );
    WorldPropArchetype {
        key: key.into(),
        source: WorldPropSource::Custom(prop),
        footprint_radius: 0.3,
        sink: 0.0,
        slope_align: 0.0,
        seat_at_water_surface: false,
        ground_clearing: None,
        settle: false,
    }
}

/// Four 32 m chunks, the square from -48 m to 16 m on both axes, with a rule that
/// places `stone` as ordinary props.
fn meadow() -> WorldSpec {
    WorldSpec::new("test:meadow", 11, 32.0, WorldBiome::RiverValley)
        .with_rect_chunks(-1..=0, -1..=0)
        .with_terrain_config(WorldTerrainConfig {
            grid_resolution: [9, 9],
            ..WorldTerrainConfig::default()
        })
        .with_archetype(marker("stone"))
        .with_archetype(marker("moss"))
        .with_archetype(marker("pine"))
        .with_scatter(BiomeScatterRule::new("s", vec!["stone".into()], 4.0, 24))
}

/// Moss on every candidate of a 0.5 m lattice, and pines in stands on a 2.5 m one.
fn strata() -> [ScatterStratum; 2] {
    [
        ScatterStratum::new("floor", 0.5).with_layer(ScatterLayer::new(
            "moss",
            "moss",
            ScatterDensity::new(1.0),
        )),
        ScatterStratum::new("trees", 2.5)
            .with_layer(ScatterLayer::new(
                "pine",
                "pine",
                ScatterDensity::new(0.7).with_patch(ScatterPatch::new(9.0, 0.9)),
            ))
            .with_layer(ScatterLayer::new("none", "pine", ScatterDensity::new(0.0))),
    ]
}

fn stratified() -> WorldSpec {
    let [floor, trees] = strata();
    meadow().with_stratum(floor).with_stratum(trees)
}

#[test]
fn the_manifest_names_each_chunks_scatter_and_each_species_prop() {
    let world = generate_world(&stratified()).expect("generates");
    assert_eq!(world.manifest.chunks.len(), 4);
    for chunk in &world.manifest.chunks {
        let [cx, cz] = chunk.coords;
        assert_eq!(
            chunk.scatter_asset.as_deref(),
            Some(format!("scatter_{cx}_{cz}").as_str())
        );
        // Three layers a chunk, the one without points included.
        assert_eq!(world.scatter[&chunk.coords].len(), 3);
        assert_eq!(world.scatter[&chunk.coords][2].points.len(), 0);
    }
    let species: Vec<(&str, &str)> = world
        .manifest
        .scatter_species
        .iter()
        .map(|(species, asset)| (species.as_str(), asset.as_str()))
        .collect();
    assert_eq!(species, [("moss", "moss"), ("pine", "pine")]);
    // Nothing but the strata uses moss or pine, and the catalog holds them.
    let placed_as_props: BTreeSet<&str> = world
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| chunk.props.iter().map(|prop| prop.asset.as_str()))
        .collect();
    assert_eq!(placed_as_props, BTreeSet::from(["stone"]));
    assert!(world.prop_catalog.contains_key("moss"));
    assert!(world.prop_catalog.contains_key("pine"));

    let text = world.manifest_ron().expect("serializes");
    assert_eq!(parse_manifest_ron(&text).expect("parses"), world.manifest);
}

#[test]
fn four_chunks_hold_the_union_once_and_whole() {
    let world = generate_world(&stratified()).expect("generates");
    let mut moss: Vec<[i64; 2]> = Vec::new();
    let mut pines: Vec<ScatterId> = Vec::new();
    let mut by_file: BTreeSet<ScatterId> = BTreeSet::new();
    for (&coords, placed) in &world.scatter {
        let file = world
            .scatter_file(coords)
            .expect("gathers")
            .expect("the chunk has strata");
        let decoded = ScatterFile::decode(&file.encode().expect("encodes")).expect("decodes");
        for (l, layer) in placed.iter().enumerate() {
            for (p, point) in layer.points.iter().enumerate() {
                // A point is on its own chunk's square.
                assert!(point.position[0] >= -16.0 && point.position[0] < 16.0);
                assert!(point.position[2] >= -16.0 && point.position[2] < 16.0);
                let id = ScatterId::new(&layer.stratum, point.cell);
                assert_eq!(decoded.id(l, p), Some(id));
                assert!(by_file.insert(id), "{id:?} is in two chunks");
                if layer.stratum == "floor" {
                    moss.push(point.cell);
                } else {
                    pines.push(id);
                }
            }
        }
    }
    // The union is -48 m to 16 m, which is cells -96 to 31 of a 0.5 m lattice. Every
    // cell's candidate lies in the union and moss claims every candidate, so the
    // four chunks together hold each of the 128 x 128 cells exactly once.
    moss.sort_unstable();
    let every_cell: Vec<[i64; 2]> = (-96..32)
        .flat_map(|ix| (-96..32).map(move |iz| [ix, iz]))
        .collect();
    assert_eq!(moss, every_cell);
    // Pines stand in patches: some of the 26 x 26 cells, none twice.
    assert!(pines.len() > 40 && pines.len() < 26 * 26, "{}", pines.len());
}

#[test]
fn placement_is_what_each_chunks_terrain_places_with_the_worlds_seed() {
    let spec = stratified();
    let world = generate_world(&spec).expect("generates");
    assert_eq!(world.scatter_strata, spec.strata);
    for (coords, placed) in &world.scatter {
        let direct = world.chunk_specs[coords]
            .place_scatter(&spec.strata, spec.seed)
            .expect("places");
        assert_eq!(placed, &direct);
    }
}

#[test]
fn a_species_the_catalog_does_not_hold_is_named_by_its_path() {
    let spec = meadow().with_stratum(
        ScatterStratum::new("floor", 0.5)
            .with_layer(ScatterLayer::new("moss", "moss", ScatterDensity::new(0.5)))
            .with_layer(ScatterLayer::new("fern", "fern", ScatterDensity::new(0.2))),
    );
    match generate_world(&spec) {
        Err(WorldError::Validation(err)) => {
            assert_eq!(err.path, "world.strata[0].layers[1].species");
            assert!(err.reason.contains("\"fern\""), "{}", err.reason);
        }
        other => panic!("expected a validation error, got {:?}", other.map(|_| ())),
    }

    // What `place_scatter` refuses comes back under the world's path as well.
    let spec = meadow().with_stratum(ScatterStratum::new("floor", -1.0));
    match generate_world(&spec) {
        Err(WorldError::Validation(err)) => assert_eq!(err.path, "world.strata[0].footprint"),
        other => panic!("expected a validation error, got {:?}", other.map(|_| ())),
    }
}

#[test]
fn strata_leave_the_rest_of_the_world_as_it_was() {
    let plain = generate_world(&meadow()).expect("generates");
    let with_strata = generate_world(&stratified()).expect("generates");

    // A world without strata does not mention scatter anywhere.
    let text = plain.manifest_ron().expect("serializes");
    assert!(!text.contains("scatter"), "{text}");
    assert!(plain.scatter.is_empty() && plain.scatter_strata.is_empty());
    assert_eq!(plain.scatter_file([0, 0]).expect("answers"), None);
    assert_eq!(parse_manifest_ron(&text).expect("parses"), plain.manifest);

    // Strata add their two fields and change nothing else: props, terrain, catalog.
    let mut stripped = with_strata.manifest.clone();
    stripped.scatter_species.clear();
    for chunk in &mut stripped.chunks {
        chunk.scatter_asset = None;
    }
    assert_eq!(stripped, plain.manifest);
    assert_eq!(
        format!("{:?}", with_strata.chunk_specs),
        format!("{:?}", plain.chunk_specs)
    );
    assert_eq!(
        with_strata.prop_catalog.keys().collect::<Vec<_>>(),
        plain.prop_catalog.keys().collect::<Vec<_>>()
    );
}

/// A grass tuft is a species the catalogue cooks, and a ground-cover stratum
/// places it on turf.
#[test]
fn a_grass_archetype_is_cooked_as_the_species_of_a_ground_cover_stratum() {
    use ashlar_organic::GrassSpec;

    let turf = ScatterDensity::new(0.7)
        .with_splat([1.0, 0.0, 0.0, 0.0])
        .with_slope([28.0, 40.0]);
    let spec = meadow()
        .with_archetype(WorldPropArchetype::grass(
            "tuft",
            GrassSpec::meadow("test:tuft", 5),
        ))
        .with_stratum(
            ScatterStratum::new("ground-cover", 0.4)
                .with_layer(ScatterLayer::new("meadow", "tuft", turf)),
        );
    let world = generate_world(&spec).expect("generates");
    let tuft = &world.prop_catalog["tuft"];
    assert_eq!(tuft.levels.len(), 3);
    assert_eq!(tuft.triangles(), vec![160, 48, 8]);
    assert_eq!(world.manifest.scatter_species["tuft"], "tuft");
    let placed: usize = world
        .scatter
        .values()
        .map(|layers| layers[0].points.len())
        .sum();
    // 25,600 candidates on four 32 m chunks, less the river, the rock and
    // the steep ground.
    assert!(
        (4_000..=17_920).contains(&placed),
        "{placed} tufts on four chunks"
    );
}

/// The world `[x, z]` of every point of the stratum `stratum`.
fn points_of(world: &GeneratedWorld, stratum: &str) -> Vec<[f64; 2]> {
    let size = world.manifest.chunk_size;
    world
        .scatter
        .iter()
        .flat_map(|(coords, layers)| {
            let origin = [f64::from(coords[0]) * size, f64::from(coords[1]) * size];
            layers
                .iter()
                .filter(move |layer| layer.stratum == stratum)
                .flat_map(move |layer| {
                    layer
                        .points
                        .iter()
                        .map(move |p| [p.position[0] + origin[0], p.position[2] + origin[1]])
                })
        })
        .collect()
}

/// A yard with no pad, a structure's own exclusion and the foot of a placed
/// prop are all ground the strata keep off, across chunk borders too.
#[test]
fn strata_keep_off_clearings_structure_exclusions_and_the_feet_of_props() {
    // The yard straddles the corner the four chunks share.
    let yard = ScatterClearing::new([-14.0, -15.0], [5.0, 3.0])
        .with_yaw(0.5)
        .with_margin(1.5);
    let bridge = WorldStructure::new("bridge", "bridge", [9.0, -20.0], 0.3)
        .with_scatter_exclusion([4.0, 1.5]);
    let [floor, trees] = strata();
    let spec = WorldSpec::new("test:meadow", 11, 32.0, WorldBiome::RiverValley)
        .with_rect_chunks(-1..=0, -1..=0)
        .with_terrain_config(WorldTerrainConfig {
            grid_resolution: [9, 9],
            ..WorldTerrainConfig::default()
        })
        .with_archetype(marker("stone").with_ground_clearing(0.5, 1.0))
        .with_archetype(marker("moss"))
        .with_archetype(marker("pine"))
        .with_scatter(BiomeScatterRule::new("s", vec!["stone".into()], 4.0, 24))
        .with_stratum(floor)
        .with_stratum(trees);
    let open = generate_world(&spec).expect("generates");
    let cleared = generate_world(
        &spec
            .clone()
            .with_scatter_clearing(yard)
            .with_structure(bridge.clone()),
    )
    .expect("generates");

    let stones: Vec<(f64, f64, f64)> = cleared
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.props)
        .map(|prop| (prop.translation[0], prop.translation[2], prop.scale))
        .collect();
    assert!(stones.len() > 20, "{} stones", stones.len());
    let deck = ScatterClearing::new(bridge.world_xz, [4.0, 1.5]).with_yaw(bridge.yaw);
    let moss = points_of(&cleared, "floor");
    for [x, z] in &moss {
        assert!(yard.share_at(*x, *z) > 0.0, "moss in the yard at {x}, {z}");
        assert!(
            deck.share_at(*x, *z) > 0.0,
            "moss under the bridge at {x}, {z}"
        );
        for (sx, sz, scale) in &stones {
            // Nothing within the stone's radius, which grows with the stone.
            assert!(
                (x - sx).hypot(z - sz) > 0.5 * scale,
                "moss under the stone at {sx}, {sz}"
            );
        }
    }
    // The open world's moss stands on all of that ground, and the two differ nowhere else.
    let lost = points_of(&open, "floor").len() - moss.len();
    assert!(lost > 200, "{lost} points lost to the yard and the bridge");
    // The bridge's exclusion moves a few stones, since the seeded rule reads it.
    // Away from the yard, the bridge and every stone of either world, nothing changed.
    let all_stones: Vec<[f64; 2]> = open
        .manifest
        .chunks
        .iter()
        .chain(&cleared.manifest.chunks)
        .flat_map(|chunk| &chunk.props)
        .map(|prop| [prop.translation[0], prop.translation[2]])
        .collect();
    let far = |[x, z]: &[f64; 2]| {
        yard.share_at(*x, *z) >= 1.0
            && deck.share_at(*x, *z) >= 1.0
            && all_stones
                .iter()
                .all(|[sx, sz]| (x - sx).hypot(z - sz) > 2.5)
    };
    assert_eq!(
        points_of(&open, "floor").into_iter().filter(far).count(),
        moss.iter().filter(|p| far(p)).count()
    );
}

/// A rule with a stream of its own keeps its placements when a rule before it
/// is taken away.
#[test]
fn a_rule_with_a_stream_keeps_its_placements_when_an_earlier_rule_goes() {
    let stones = |world: &GeneratedWorld| -> Vec<[f64; 3]> {
        world
            .manifest
            .chunks
            .iter()
            .flat_map(|chunk| &chunk.props)
            .filter(|prop| prop.asset == "stone")
            .map(|prop| prop.translation)
            .collect()
    };
    let base = || {
        WorldSpec::new("test:meadow", 11, 32.0, WorldBiome::RiverValley)
            .with_rect_chunks(-1..=0, -1..=0)
            .with_terrain_config(WorldTerrainConfig {
                grid_resolution: [9, 9],
                ..WorldTerrainConfig::default()
            })
            .with_archetype(marker("stone"))
            .with_archetype(marker("moss"))
    };
    let moss = BiomeScatterRule::new("m", vec!["moss".into()], 3.0, 24);
    let rule = BiomeScatterRule::new("s", vec!["stone".into()], 4.0, 24);
    let both = generate_world(&base().with_scatter(moss.clone()).with_scatter(rule.clone()))
        .expect("generates");
    let alone = generate_world(&base().with_scatter(rule.clone())).expect("generates");
    assert_ne!(stones(&both), stones(&alone), "the index is the stream");
    let held = generate_world(&base().with_scatter(rule.with_stream(1))).expect("generates");
    assert_eq!(stones(&both), stones(&held));
}

/// A rule planted as a stratum writes its placements into the scatter files:
/// each where the rule placed it as a prop or within a tenth of a cell of
/// that, with the prop's turn and scale, named by its cell, and no prop.
#[test]
fn a_rule_planted_as_a_stratum_stands_its_plants_where_its_props_stood() {
    let as_props = generate_world(&meadow()).expect("the meadow generates");
    let mut spec = meadow();
    spec.scatter_rules[0] = spec.scatter_rules[0].clone().as_stratum("stones", 0.5);
    let world = generate_world(&spec).expect("the planted meadow generates");

    let props: Vec<_> = as_props
        .manifest
        .chunks
        .iter()
        .flat_map(|chunk| &chunk.props)
        .collect();
    assert!(props.len() > 40, "{} stones", props.len());
    assert!(
        world
            .manifest
            .chunks
            .iter()
            .all(|chunk| chunk.props.is_empty())
    );
    assert_eq!(world.manifest.scatter_species["stone"], "stone");
    assert_eq!(
        world.scatter_strata.last().expect("the stratum").id,
        "stones"
    );

    let planting = &world.plantings[0];
    assert_eq!(planting.planted + planting.dropped, props.len());
    assert_eq!(planting.dropped, 0);
    assert!(planting.moved > 0 && planting.moved < planting.planted);
    assert!(planting.furthest <= 0.05 * std::f64::consts::SQRT_2 + 1e-9);

    let mut ids = BTreeSet::new();
    let mut found = 0;
    for chunk in &world.manifest.chunks {
        let file = world
            .scatter_file(chunk.coords)
            .expect("the file encodes")
            .expect("every chunk has one");
        file.encode().expect("the points suit the format");
        for (l, layer) in file.layers.iter().enumerate() {
            for (p, point) in layer.points.iter().enumerate() {
                let [x, z] = file.world_xz(point);
                let prop = props
                    .iter()
                    .find(|prop| (prop.translation[0] - x).hypot(prop.translation[2] - z) < 0.08)
                    .expect("a prop stood here");
                assert!((prop.scale - f64::from(point.scale)).abs() < 1e-3);
                assert!((prop.translation[1] - f64::from(point.position[1])).abs() < 1e-3);
                let turned = ashlar::glam::DQuat::from_array(prop.rotation) * DVec3::X;
                let yaw = f64::from(point.yaw);
                assert!((turned.x - yaw.cos()).abs() < 0.02 && (turned.z + yaw.sin()).abs() < 0.02);
                assert!(ids.insert(file.id(l, p).expect("a point has an id")));
                found += 1;
            }
        }
    }
    assert_eq!(found, props.len());

    // The stratum's id is its own.
    let mut twice = stratified();
    twice.scatter_rules[0] = twice.scatter_rules[0].clone().as_stratum("floor", 0.5);
    let Err(WorldError::Validation(error)) = generate_world(&twice) else {
        panic!("a shared stratum id is refused");
    };
    assert_eq!(error.path, "world.scatter_rules(s).stratum");
}

/// A lake is carved into every chunk it reaches, each draws its share of the
/// surface, no rule places a prop in it, and the strata keep to its shore.
#[test]
fn a_lake_across_chunks_is_carved_drawn_and_kept_clear() {
    use ashlar_world::Lake;
    // On the corner the four chunks share, at [-16, -16].
    let lake = Lake::pond([-16.0, -16.0], 7.0, 0.15, 2, 1.0, 1.0, "library:glass");
    let spec = stratified().with_lake(lake.clone());
    let world = generate_world(&spec).expect("the meadow with a pond generates");
    let dry = generate_world(&stratified()).expect("the meadow generates");

    assert!((world.sample_height(-16.0, -16.0) - 0.0).abs() < 1e-9);
    for (coords, chunk) in &world.terrain_chunks {
        let water = chunk.levels[0]
            .pieces
            .iter()
            .filter(|piece| piece.material == "library:glass")
            .count();
        assert_eq!(water, 1, "chunk {coords:?} draws its share");
        let local = [
            -16.0 - f64::from(coords[0]) * 32.0,
            -16.0 - f64::from(coords[1]) * 32.0,
        ];
        assert_eq!(
            world.chunk_specs[coords].water_height(local[0], local[1]),
            Some(1.0)
        );
    }
    let shore = |x: f64, z: f64| lake.shore_distance(ashlar::glam::DVec2::new(x, z));
    let stones = |world: &GeneratedWorld| -> Vec<[f64; 2]> {
        world
            .manifest
            .chunks
            .iter()
            .flat_map(|chunk| &chunk.props)
            .map(|prop| [prop.translation[0], prop.translation[2]])
            .collect()
    };
    let (before, after) = (stones(&dry), stones(&world));
    assert!(before.iter().any(|at| shore(at[0], at[1]) < 1.2));
    assert!(after.iter().all(|at| shore(at[0], at[1]) >= 1.2));
    // A stone clear of the lake and its bank stands where it stood. The
    // rule's cap may let another in for one the lake took.
    for at in before.iter().filter(|at| shore(at[0], at[1]) >= 4.5) {
        assert!(after.contains(at), "the stone at {at:?} went");
    }
    for [x, z] in points_of(&world, "floor") {
        assert!(shore(x, z) >= 0.75, "moss {} m from the shore", shore(x, z));
    }
}

/// A scatter file holds a scale as a share of its layer's range, so a rule
/// planted as a stratum is refused a range that is reversed, and says so by
/// the rule's path.
#[test]
fn a_planted_rule_with_a_reversed_scale_range_is_refused() {
    let mut spec = meadow();
    spec.scatter_rules[0] = spec.scatter_rules[0]
        .clone()
        .with_scale_range(1.2, 0.8)
        .as_stratum("stones", 0.5);
    let Err(WorldError::Validation(error)) = generate_world(&spec) else {
        panic!("a reversed scale range is refused");
    };
    assert_eq!(error.path, "world.scatter_rules(s).scale_range");
}

/// A plant is moved into the middle of its cell and never out of its chunk,
/// and a cell two chunks share names one plant.
///
/// The border at `x = -16` lies in the outer tenth of the cells from -30 to
/// -15 on a 15 m lattice, so chunk 0 has only a part of that tenth: a stone it
/// placed there was moved to -16.5, in chunk -1's square, and the file would
/// not encode.
#[test]
fn a_planted_rule_keeps_each_plant_in_its_chunk_and_one_to_a_cell() {
    let dense = BiomeScatterRule::new("s", vec!["stone".into()], 0.9, 4000).with_occupancy(1.0);
    let mut as_props = meadow();
    as_props.scatter_rules[0] = dense.clone();
    let in_the_tenth = generate_world(&as_props)
        .expect("the meadow generates")
        .manifest
        .chunks
        .iter()
        .filter(|chunk| chunk.coords[0] == 0)
        .flat_map(|chunk| &chunk.props)
        .filter(|prop| prop.translation[0] < -15.0)
        .count();
    assert!(
        in_the_tenth > 0,
        "the rule places stones in the outer tenth"
    );

    let mut spec = meadow();
    spec.scatter_rules[0] = dense.as_stratum("stones", 15.0);
    let world = generate_world(&spec).expect("the planted meadow generates");
    let mut ids = BTreeSet::new();
    for chunk in &world.manifest.chunks {
        let file = world
            .scatter_file(chunk.coords)
            .expect("the file is made")
            .expect("every chunk has one");
        file.encode().expect("every plant is in its chunk's square");
        for (l, layer) in file.layers.iter().enumerate() {
            for p in 0..layer.points.len() {
                let id = file.id(l, p).expect("a point has an id");
                assert!(ids.insert(id), "{id:?} names two plants");
            }
        }
    }
    let planting = &world.plantings[0];
    assert_eq!(planting.planted, ids.len());
    assert!(planting.planted >= 9 && planting.dropped > 100);
}

/// A bad clearing is named by its place in the world's own list, not in a
/// chunk's list of the clearings that reach it, which also holds structures'
/// exclusions and props' feet; and an archetype's foot clearing is checked
/// as its own field.
#[test]
fn a_bad_clearing_is_named_where_the_author_wrote_it() {
    let far = ScatterClearing::new([1000.0, 1000.0], [2.0, 2.0]);
    let bad = ScatterClearing {
        margin: -1.0,
        ..ScatterClearing::new([-16.0, -16.0], [2.0, 2.0])
    };
    let spec = stratified()
        .with_scatter_clearing(far)
        .with_scatter_clearing(bad);
    let Err(WorldError::Validation(error)) = generate_world(&spec) else {
        panic!("a negative margin is refused");
    };
    assert_eq!(error.path, "world.scatter_clearings[1].margin");

    // A clearing no chunk reaches is checked all the same.
    let lost = ScatterClearing {
        center_xz: [f64::NAN, 0.0],
        ..far
    };
    let Err(WorldError::Validation(error)) =
        generate_world(&stratified().with_scatter_clearing(lost))
    else {
        panic!("a centre that is not finite is refused");
    };
    assert_eq!(error.path, "world.scatter_clearings[0].center_xz");

    let mut spec = stratified();
    spec.archetypes[0] = marker("stone").with_ground_clearing(-0.5, 1.0);
    let Err(WorldError::Validation(error)) = generate_world(&spec) else {
        panic!("a negative foot radius is refused");
    };
    assert_eq!(error.path, "world.archetypes(stone).ground_clearing");
}
