//! A world with strata cooks a `.scatter` file a chunk, and a game reads it back.

use std::collections::BTreeMap;

use ashlar::{
    CookedBuilding, FaceSource, LodPolicy, TriangleMesh,
    glam::DVec3,
    prop::{Prop, PropLevel, PropPiece},
    scatter::{ScatterFile, ScatterId},
};
use ashlar_content::{Content, WORLD_FILE};
use ashlar_world::{
    BiomeScatterRule, GeneratedWorld, ScatterDensity, ScatterLayer, ScatterPatch, ScatterStratum,
    WorldBiome, WorldPropArchetype, WorldPropSource, WorldSpec, WorldTerrainConfig, generate_world,
    parse_manifest_ron,
};

/// One triangle, so cooking a species is no bake.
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

/// Four chunks of `chunk_size` metres around a corner at negative coordinates.
fn meadow(chunk_size: f64) -> WorldSpec {
    WorldSpec::new("test:meadow", 11, chunk_size, WorldBiome::RiverValley)
        .with_rect_chunks(-1..=0, -1..=0)
        .with_terrain_config(WorldTerrainConfig {
            grid_resolution: [9, 9],
            ..WorldTerrainConfig::default()
        })
        .with_archetype(marker("stone"))
        .with_archetype(marker("moss"))
        .with_archetype(marker("pine tall"))
        .with_scatter(BiomeScatterRule::new("s", vec!["stone".into()], 4.0, 24))
}

fn stratified() -> WorldSpec {
    meadow(32.0)
        .with_stratum(
            ScatterStratum::new("floor", 0.5).with_layer(ScatterLayer::new(
                "moss",
                "moss",
                ScatterDensity::new(0.6).with_patch(ScatterPatch::new(7.0, 0.8)),
            )),
        )
        .with_stratum(
            ScatterStratum::new("trees", 2.5).with_layer(
                ScatterLayer::new("pine", "pine tall", ScatterDensity::new(0.7))
                    .with_scale_range([0.7, 1.6]),
            ),
        )
}

fn files(root: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &std::path::Path, dir: &std::path::Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("a readable directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let relative = path.strip_prefix(root).expect("under the root");
                out.insert(
                    relative.to_string_lossy().into_owned(),
                    std::fs::read(&path).expect("a readable file"),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn write(world: &GeneratedWorld) -> (ashlar_content::WorldWritten, BTreeMap<String, Vec<u8>>) {
    let root = tempfile::tempdir().expect("a temp dir");
    let written = Content::new(root.path())
        .write_world("world", world, &BTreeMap::new(), &LodPolicy::ladder())
        .expect("the world writes");
    (written, files(root.path()))
}

#[test]
#[expect(
    clippy::cast_possible_truncation,
    reason = "placed values narrow to f32 to compare with a decoded point"
)]
fn a_world_with_strata_writes_a_scatter_file_a_chunk_that_decodes_to_its_points() {
    let world = generate_world(&stratified()).expect("the world generates");
    let (written, files) = write(&world);

    assert_eq!(written.chunks_written, 4);
    assert_eq!(written.scatter_written, 4);
    // Stone, moss and the pine: the two species only strata use are cooked too.
    assert_eq!(written.props_written, 3);
    let species: Vec<(&str, &str)> = written
        .manifest
        .scatter_species
        .iter()
        .map(|(species, asset)| (species.as_str(), asset.as_str()))
        .collect();
    assert_eq!(
        species,
        [
            ("moss", "world/props/moss.ashlar"),
            ("pine tall", "world/props/pine_tall.ashlar")
        ]
    );
    for (_, asset) in species {
        let cooked = CookedBuilding::read(&files[asset]).expect("the species' prop reads back");
        assert_eq!(cooked.pieces(0).count(), 1);
    }

    let mut scatter_bytes = 0;
    let mut points = 0;
    for chunk in &written.manifest.chunks {
        let tag = |v: i32| {
            if v < 0 {
                format!("m{}", -v)
            } else {
                v.to_string()
            }
        };
        let path = format!(
            "world/chunks/scatter_{}_{}.scatter",
            tag(chunk.coords[0]),
            tag(chunk.coords[1])
        );
        assert_eq!(chunk.scatter_asset.as_deref(), Some(path.as_str()));
        let bytes = &files[&path];
        scatter_bytes += bytes.len();
        let file = ScatterFile::decode(bytes).expect("the scatter file decodes");
        assert_eq!(file.coords, chunk.coords);
        assert!((file.chunk_size - written.manifest.chunk_size).abs() < f64::EPSILON);

        let placed = &world.scatter[&chunk.coords];
        assert_eq!(file.layers.len(), placed.len());
        for (l, (from, layer)) in placed.iter().zip(&file.layers).enumerate() {
            assert_eq!(layer.species, from.species);
            assert!(
                written
                    .manifest
                    .scatter_species
                    .contains_key(&layer.species)
            );
            assert_eq!(layer.points.len(), from.points.len());
            for (p, (point, got)) in from.points.iter().zip(&layer.points).enumerate() {
                let [x, y, z] = point.position.map(|v| v as f32);
                assert!((got.position[0] - x).abs() <= 0.000_3);
                assert!((got.position[1] - y).abs() <= 0.000_51);
                assert!((got.position[2] - z).abs() <= 0.000_3);
                let turn = (got.yaw - point.yaw as f32).abs();
                assert!(turn.min(std::f32::consts::TAU - turn) <= 0.000_05);
                assert!((got.scale - point.scale as f32).abs() <= 0.000_02);
                assert!((got.rank - point.rank as f32).abs() <= 1.0 / 65_536.0);
                assert_eq!(
                    file.id(l, p),
                    Some(ScatterId::new(&from.stratum, point.cell))
                );
            }
            points += layer.points.len();
        }
    }
    assert!(points > 3_000, "the world placed {points} points");
    assert_eq!(written.scatter_bytes, scatter_bytes);
    assert_eq!(
        written.bytes,
        files.values().map(Vec::len).sum::<usize>(),
        "bytes counts every file once"
    );
    // Compressed, a point is under the 16 bytes it is stored at.
    assert!(
        scatter_bytes < points * 16,
        "{scatter_bytes} bytes for {points} points"
    );

    let manifest = String::from_utf8(files[&format!("world/{WORLD_FILE}")].clone()).expect("text");
    assert_eq!(
        parse_manifest_ron(&manifest).expect("parses"),
        written.manifest
    );

    // The same world writes the same bytes.
    assert_eq!(write(&world).1, files);
}

#[test]
fn a_world_without_strata_writes_no_scatter_and_the_rest_unchanged() {
    let plain = generate_world(&meadow(32.0)).expect("the world generates");
    let (written, plain_files) = write(&plain);
    assert_eq!(written.scatter_written, 0);
    assert_eq!(written.scatter_bytes, 0);
    assert!(plain_files.keys().all(|path| !path.contains("scatter")));
    let manifest = std::str::from_utf8(&plain_files[&format!("world/{WORLD_FILE}")]).expect("text");
    assert!(!manifest.contains("scatter"), "{manifest}");

    // Strata add the scatter files and change the manifest, and no other file.
    let (_, with_strata) = write(&generate_world(&stratified()).expect("the world generates"));
    for (path, bytes) in &plain_files {
        if !path.ends_with(WORLD_FILE) {
            assert_eq!(&with_strata[path], bytes, "{path} changed");
        }
    }
    let added: Vec<&String> = with_strata
        .keys()
        .filter(|path| !plain_files.contains_key(*path))
        .collect();
    assert_eq!(added.len(), 4);
    assert!(added.iter().all(|path| path.ends_with(".scatter")));
}

/// A world whose structures carry props of their own is written through
/// `write_world_with_props`, and its strata are written all the same.
#[test]
fn a_world_written_with_structure_props_writes_its_scatter_and_species_too() {
    use ashlar::{Building, Element, Geometry, Instance, Part, Pose};
    use ashlar_world::WorldStructure;

    let shed = Building::builder("test:shed")
        .part(
            Part::builder("test:shed")
                .element(Element::new(
                    "walls",
                    Geometry::chamfered_cuboid([3.0, 2.5, 3.0], 0.1),
                    "wall",
                ))
                .build()
                .expect("a shed"),
        )
        .instance(Instance::new("shed", "test:shed"))
        .material("wall", "library:plaster")
        .build()
        .expect("a shed building");
    let spec = stratified().with_structure(WorldStructure::new("shed", "shed", [-8.0, -9.0], 0.0));
    let world = generate_world(&spec).expect("the world generates");
    let structures = BTreeMap::from([("shed".to_owned(), shed)]);
    let WorldPropSource::Custom(vane) = marker("vane").source else {
        unreachable!("a marker is a custom prop");
    };
    let props = BTreeMap::from([(
        "shed".to_owned(),
        vec![(vane, Pose::at([0.0, 2.5, 0.0]), 1.0)],
    )]);

    let (plain, dressed) = (
        tempfile::tempdir().expect("a temp dir"),
        tempfile::tempdir().expect("a temp dir"),
    );
    let ladder = LodPolicy::ladder();
    let by_world = Content::new(plain.path())
        .write_world("world", &world, &structures, &ladder)
        .expect("the world writes");
    let by_props = Content::new(dressed.path())
        .write_world_with_props("world", &world, &structures, &props, &ladder)
        .expect("the world writes");

    assert_eq!(by_props.scatter_written, 4);
    assert_eq!(by_props.scatter_bytes, by_world.scatter_bytes);
    assert_eq!(by_props.manifest, by_world.manifest);
    assert_eq!(
        by_props
            .manifest
            .scatter_species
            .get("moss")
            .map(String::as_str),
        Some("world/props/moss.ashlar")
    );
    let (plain, dressed) = (files(plain.path()), files(dressed.path()));
    let mut scatter_files = 0;
    for (path, bytes) in &plain {
        if path.ends_with("shed.ashlar") {
            assert_ne!(&dressed[path], bytes, "the prop is not in the shed's file");
        } else {
            assert_eq!(&dressed[path], bytes, "{path} differs");
        }
        scatter_files += usize::from(path.ends_with(".scatter"));
    }
    assert_eq!(scatter_files, 4);
    assert_eq!(plain.len(), dressed.len());
    // A game reads a chunk's points back from the file written beside the props.
    let chunk = &by_props.manifest.chunks[0];
    let file = ScatterFile::decode(&dressed[chunk.scatter_asset.as_ref().expect("named")])
        .expect("the scatter file decodes");
    assert_eq!(file.coords, chunk.coords);
    assert!(file.layers.iter().any(|layer| !layer.points.is_empty()));
}

/// Prints what a point costs on a 64 m chunk; run with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement, which asserts nothing a faster test does not"]
fn measure_bytes_per_point_on_a_64_m_chunk() {
    let cases = [
        (
            "half-metre floor in patches",
            ScatterStratum::new("floor", 0.5).with_layer(ScatterLayer::new(
                "moss",
                "moss",
                ScatterDensity::new(0.8).with_patch(ScatterPatch::new(9.0, 0.6)),
            )),
        ),
        (
            "quarter-metre floor, every candidate",
            ScatterStratum::new("floor", 0.25).with_layer(ScatterLayer::new(
                "moss",
                "moss",
                ScatterDensity::new(1.0),
            )),
        ),
    ];
    for (name, stratum) in cases {
        let spec = WorldSpec::new("test:measure", 11, 64.0, WorldBiome::RiverValley)
            .with_rect_chunks(-1..=-1, -1..=-1)
            .with_terrain_config(WorldTerrainConfig {
                grid_resolution: [9, 9],
                ..WorldTerrainConfig::default()
            })
            .with_archetype(marker("moss"))
            .with_stratum(stratum);
        let world = generate_world(&spec).expect("the world generates");
        let file = world
            .scatter_file([-1, -1])
            .expect("gathers")
            .expect("the chunk has strata");
        let stored = file.encode().expect("encodes");
        let packed = file.encode_zstd(19).expect("compresses");
        assert_eq!(
            ScatterFile::decode(&packed).expect("decodes"),
            ScatterFile::decode(&stored).expect("decodes")
        );
        let points = file.points();
        #[expect(
            clippy::cast_precision_loss,
            reason = "byte and point counts of one chunk, as a ratio to print"
        )]
        let per = |bytes: usize| bytes as f64 / points as f64;
        println!(
            "MEASURE {name}: {points} points, stored {} B ({:.2} B/point), zstd-19 {} B ({:.2} B/point)",
            stored.len(),
            per(stored.len()),
            packed.len(),
            per(packed.len()),
        );
    }
}
