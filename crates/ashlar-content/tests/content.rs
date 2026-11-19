//! The content step writes what the game path reads.
use ashlar::{
    BakedBuilding, Building, CookedBuilding, Element, Geometry, Instance, LodPolicy,
    MaterialLibrary, Part, Surface,
};
use ashlar_content::{Content, LIBRARY_FILE};
use ashlar_material::stdlib;

fn building() -> Building {
    Building::builder("game:shed")
        .part(
            Part::builder("game:shed")
                .element(Element::new(
                    "walls",
                    Geometry::chamfered_cuboid([4.0, 3.0, 3.0], 0.1),
                    "wall",
                ))
                .element(Element::new(
                    "vent",
                    Geometry::cylinder(0.1, 0.2, 24).placed(ashlar::Pose::at([2.0, 3.0, 1.5])),
                    "wall",
                ))
                .build()
                .expect("a shed"),
        )
        .instance(Instance::new("shed", "game:shed"))
        .material("wall", "library:plaster")
        .build()
        .expect("a shed building")
}

#[test]
fn materials_and_a_building_land_where_the_game_path_reads_them() {
    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path()).resolution(Some(256));
    let mut definitions = stdlib::materials();
    definitions
        .materials
        .retain(|key, _| key == "library:paving-slabs");
    let written = content
        .write_materials(&stdlib::graphs(), &definitions, "materials")
        .expect("materials write");
    assert_eq!(written.sets.len(), 1);
    let text = std::fs::read_to_string(root.path().join("materials").join(LIBRARY_FILE))
        .expect("the library is written");
    let library: MaterialLibrary = ron::from_str(&text).expect("the library parses");
    let Surface::Files {
        base_color,
        baked_from,
        ..
    } = &library.materials["library:paving-slabs"].surface
    else {
        panic!("a baked definition becomes files");
    };
    assert!(baked_from.is_some());
    assert!(
        root.path()
            .join(base_color.as_ref().expect("a base map"))
            .is_file()
    );

    let baked = content
        .write_building("buildings/shed.ashlar", &building(), &LodPolicy::ladder())
        .expect("the building writes");
    assert_eq!(baked.triangles.len(), LodPolicy::ladder().len());
    let bytes = std::fs::read(root.path().join("buildings/shed.ashlar")).expect("written");
    assert!(CookedBuilding::is_cooked(&bytes));
    let read = CookedBuilding::read(&bytes).expect("reads back");
    assert_eq!(read.levels.len(), baked.triangles.len());
    // No temporary file is left behind.
    assert!(!root.path().join("buildings/shed.ashlar.partial").exists());
}

#[test]
fn per_instance_overrides_become_definitions_of_their_own() {
    use ashlar::{Binding, ParamValue};
    use ashlar_content::flatten_overrides;

    let tinted = |id: &str, colour: [f32; 3]| {
        Instance::new(id, "game:shed").binding(
            "wall",
            Binding::new("library:plaster").param("color", ParamValue::Color(colour)),
        )
    };
    let recipe = building().into_recipe();
    let mut builder = Building::builder("game:street").part(recipe.parts[0].clone());
    builder = builder
        .material("wall", "library:plaster")
        .instance(tinted("a", [0.6, 0.5, 0.4]))
        .instance(tinted("b", [0.6, 0.5, 0.4]).placed(ashlar::Pose::at([5.0, 0.0, 0.0])))
        .instance(tinted("c", [0.3, 0.4, 0.5]).placed(ashlar::Pose::at([10.0, 0.0, 0.0])))
        .instance(Instance::new("d", "game:shed").placed(ashlar::Pose::at([15.0, 0.0, 0.0])));
    let street = builder.build().expect("a street");
    let (flattened, library) =
        flatten_overrides(&[street], &stdlib::materials()).expect("flattens");
    let street = &flattened[0];
    let key = |id: &str| street.material(id, "wall").expect("bound").to_owned();
    assert_eq!(key("a"), key("b"), "one override, one definition");
    assert_ne!(key("a"), key("c"));
    assert_eq!(key("d"), "library:plaster", "a plain binding is left alone");
    for id in ["a", "b", "c", "d"] {
        assert!(street.binding(id, "wall").expect("bound").params.is_empty());
        assert!(library.materials.contains_key(&key(id)), "{id}");
    }
    let Surface::Graph(bake) = &library.materials[&key("c")].surface else {
        panic!("an override is a baked definition until the export");
    };
    assert_eq!(
        bake.params["color"],
        ashlar::ParamValue::Color([0.3, 0.4, 0.5])
    );
}

#[test]
fn a_path_outside_the_root_is_refused() {
    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path().join("assets"));
    for path in [
        "",
        ".",
        "../escape.ashlar",
        "/etc/escape.ashlar",
        "buildings/../../x",
    ] {
        let error = content.write_file(path, b"x").expect_err(path);
        assert!(
            matches!(error, ashlar_content::ContentError::OutsideRoot(_)),
            "{path}: {error}"
        );
    }
    assert!(!root.path().join("escape.ashlar").exists());
}

#[test]
fn replacing_an_asset_preserves_neighbouring_files_and_cleans_up_on_failure() {
    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path());
    let neighbour = root.path().join("wall.ashlar.partial");
    std::fs::write(&neighbour, b"another writer's file").expect("neighbour");
    content
        .write_file("wall.ashlar", b"old")
        .expect("first write");
    content
        .write_file("wall.ashlar", b"new")
        .expect("replacement");
    assert_eq!(
        std::fs::read(root.path().join("wall.ashlar")).expect("asset"),
        b"new"
    );
    assert_eq!(
        std::fs::read(neighbour).expect("neighbour survives"),
        b"another writer's file"
    );

    // Replacing a directory must fail without leaving a temporary file behind.
    std::fs::create_dir(root.path().join("occupied")).expect("directory");
    assert!(content.write_file("occupied", b"data").is_err());
    assert_eq!(std::fs::read_dir(root.path()).expect("root").count(), 3);
}

#[test]
fn an_override_whose_key_is_taken_is_refused() {
    use ashlar::{Binding, ParamValue};
    use ashlar_content::flatten_overrides;

    let override_of =
        |colour| Binding::new("library:plaster").param("color", ParamValue::Color(colour));
    let street = |colour| {
        let recipe = building().into_recipe();
        Building::builder("game:street")
            .part(recipe.parts[0].clone())
            .material("wall", "library:plaster")
            .instance(Instance::new("a", "game:shed").binding("wall", override_of(colour)))
            .build()
            .expect("a street")
    };
    let (flattened, _) =
        flatten_overrides(&[street([0.6, 0.5, 0.4])], &stdlib::materials()).expect("flattens");
    let key = flattened[0]
        .material("a", "wall")
        .expect("bound")
        .to_owned();
    // A library that already holds that key as something else.
    let mut definitions = stdlib::materials();
    let other = definitions.materials["library:adobe"].clone();
    definitions.materials.insert(key, other);
    let error =
        flatten_overrides(&[street([0.6, 0.5, 0.4])], &definitions).expect_err("the key is taken");
    assert!(error.path.starts_with("instances[a]"), "{error}");
}

#[test]
fn review_pngs_land_beside_the_maps_and_the_library_still_names_the_ktx2() {
    let root = tempfile::tempdir().expect("a temp dir");
    let mut definitions = stdlib::materials();
    definitions
        .materials
        .retain(|key, _| key == "library:plaster" || key == "library:emissive-strip");
    let written = Content::new(root.path())
        .resolution(Some(512))
        .review_pngs(true)
        .write_materials(&stdlib::graphs(), &definitions, "materials")
        .expect("materials write");
    assert_eq!(written.sets.len(), 2);
    for (name, colour) in [
        ("plaster/base.png", image::ColorType::Rgba8),
        ("plaster/height.png", image::ColorType::L16),
        ("emissive-strip/emissive.png", image::ColorType::Rgba8),
    ] {
        let path = root.path().join("materials/library").join(name);
        let png = image::open(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!((png.width(), png.height()), (512, 512), "{name}");
        assert_eq!(png.color(), colour, "{name}");
    }
    let text = std::fs::read_to_string(root.path().join("materials").join(LIBRARY_FILE))
        .expect("the library is written");
    assert!(!text.contains(".png"), "the library names the KTX2 files");
}

/// Every file under `root`, by path relative to it, with its bytes.
fn tree(root: &std::path::Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn walk(
        root: &std::path::Path,
        dir: &std::path::Path,
        out: &mut std::collections::BTreeMap<String, Vec<u8>>,
    ) {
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
    let mut out = std::collections::BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// Paving at two tints: two sets, with a second key sharing the first set
/// because it differs only in its repeat.
fn pavings(tint: [f32; 3]) -> MaterialLibrary {
    use ashlar::ParamValue;
    let mut definitions = stdlib::materials();
    definitions
        .materials
        .retain(|key, _| key == "library:paving-slabs");
    let paving = definitions.materials["library:paving-slabs"].clone();
    let mut tinted = paving.clone();
    let Surface::Graph(bake) = &mut tinted.surface else {
        panic!("a library definition names its graph");
    };
    bake.params
        .insert("tint".to_owned(), ParamValue::Color(tint));
    let mut wide = paving;
    wide.tile_metres = [4.0, 4.0];
    definitions
        .materials
        .insert("game:paving-tinted".to_owned(), tinted);
    definitions
        .materials
        .insert("game:paving-wide".to_owned(), wide);
    definitions
}

#[test]
fn a_warm_cache_replays_every_file_and_bakes_nothing() {
    let cache = tempfile::tempdir().expect("a temp dir");
    let cold = tempfile::tempdir().expect("a temp dir");
    let warm = tempfile::tempdir().expect("a temp dir");
    let content = |root: &std::path::Path| {
        Content::new(root)
            .resolution(Some(256))
            .cache(Some(cache.path()))
    };
    let uncached = tempfile::tempdir().expect("a temp dir");
    let definitions = pavings([0.8, 0.7, 0.6]);

    let first = content(cold.path())
        .write_materials(&stdlib::graphs(), &definitions, "materials")
        .expect("materials write");
    assert_eq!(first.sets.len(), 2, "the wide paving shares a set");
    assert_eq!(first.cached, [] as [std::string::String; 0]);
    let baked = content(cold.path())
        .write_building("buildings/shed.ashlar", &building(), &LodPolicy::ladder())
        .expect("the building writes");
    assert!(!baked.cached);

    let second = content(warm.path())
        .write_materials(&stdlib::graphs(), &definitions, "materials")
        .expect("materials write");
    assert!(second.sets.is_empty(), "nothing is baked twice");
    assert_eq!(second.cached.len(), 2);
    assert_eq!(second.library, first.library);
    let replayed = content(warm.path())
        .write_building("buildings/shed.ashlar", &building(), &LodPolicy::ladder())
        .expect("the building writes");
    assert!(replayed.cached);
    assert_eq!(replayed.triangles, baked.triangles);
    assert!(tree(cold.path()) == tree(warm.path()), "the same bytes");

    // And the cache changes nothing about what is written.
    Content::new(uncached.path())
        .resolution(Some(256))
        .write_materials(&stdlib::graphs(), &definitions, "materials")
        .expect("materials write");
    Content::new(uncached.path())
        .write_building("buildings/shed.ashlar", &building(), &LodPolicy::ladder())
        .expect("the building writes");
    assert!(tree(cold.path()) == tree(uncached.path()), "the same bytes");
}

#[test]
fn a_changed_parameter_bakes_only_its_own_set() {
    let cache = tempfile::tempdir().expect("a temp dir");
    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path())
        .resolution(Some(256))
        .cache(Some(cache.path()));
    content
        .write_materials(&stdlib::graphs(), &pavings([0.8, 0.7, 0.6]), "materials")
        .expect("materials write");
    let again = content
        .write_materials(&stdlib::graphs(), &pavings([0.5, 0.5, 0.9]), "materials")
        .expect("materials write");
    assert_eq!(
        again
            .sets
            .iter()
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>(),
        ["game:paving-tinted"]
    );
    assert_eq!(again.cached, ["game:paving-wide"]);
}

#[test]
fn an_unchanged_file_is_not_rewritten() {
    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path());
    content.write_file("a.bin", b"same").expect("first write");
    let path = root.path().join("a.bin");
    let before = std::fs::metadata(&path)
        .expect("written")
        .modified()
        .expect("a time");
    std::thread::sleep(std::time::Duration::from_millis(20));
    content.write_file("a.bin", b"same").expect("second write");
    let after = std::fs::metadata(&path)
        .expect("written")
        .modified()
        .expect("a time");
    assert_eq!(before, after, "the same bytes are left alone");
    content
        .write_file("a.bin", b"different")
        .expect("third write");
    assert_eq!(std::fs::read(&path).expect("written"), b"different");
}

#[test]
fn a_prop_lands_where_the_game_path_reads_it() {
    use ashlar::{
        FaceSource, TriangleMesh, VertexData,
        glam::DVec3,
        prop::{Prop, PropCollider, PropLevel, PropPiece},
    };
    use ashlar_content::ContentError;

    let mut mesh = TriangleMesh::default();
    let points = [DVec3::ZERO, DVec3::X, DVec3::Y];
    mesh.push_triangle(
        points,
        [DVec3::Z; 3],
        points.map(|p| [p.x, p.y]),
        FaceSource::BODY,
    );
    mesh.attributes
        .insert("ao".into(), VertexData::F32(vec![1.0, 0.5, 0.0]));
    let prop = Prop::new(
        "game:marker",
        vec![PropLevel {
            pieces: vec![PropPiece {
                mesh,
                material: "library:plaster".into(),
            }],
            ..PropLevel::default()
        }],
        vec![PropCollider::Capsule {
            a: DVec3::ZERO,
            b: DVec3::Y,
            radius: 0.2,
        }],
    );

    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path());
    let written = content
        .write_prop("props/marker.ashlar", &prop)
        .expect("the prop writes");
    assert_eq!(written.triangles, vec![1]);
    let bytes = std::fs::read(root.path().join("props/marker.ashlar")).expect("written");
    assert_eq!(bytes.len(), written.bytes);
    let cooked = CookedBuilding::read(&bytes).expect("reads back");
    assert_eq!(cooked.id, "game:marker");
    assert_eq!(cooked.triangles(), vec![1]);
    assert_eq!(cooked.root_colliders, prop.colliders);
    assert!(cooked.meshes[0].attributes.contains_key("ao"));

    let mut invalid = prop;
    invalid.levels.clear();
    assert!(matches!(
        content.write_prop("props/invalid.ashlar", &invalid),
        Err(ContentError::Baked(_))
    ));
    assert!(!root.path().join("props/invalid.ashlar").exists());
}

#[test]
fn a_content_step_can_write_the_cooked_building() {
    let root = tempfile::tempdir().expect("a temp dir");
    let full = Content::new(root.path()).cooked_buildings(false);
    let cooked = Content::new(root.path());
    let full_written = full
        .write_building("buildings/full.ashlar", &building(), &LodPolicy::ladder())
        .expect("the full building writes");
    let full_bytes = std::fs::read(root.path().join("buildings/full.ashlar")).expect("written");
    assert!(BakedBuilding::read(&full_bytes).is_ok());
    let cooked_written = cooked
        .write_building("buildings/cooked.ashlar", &building(), &LodPolicy::ladder())
        .expect("the cooked building writes");
    let bytes = std::fs::read(root.path().join("buildings/cooked.ashlar")).expect("written");
    assert!(CookedBuilding::is_cooked(&bytes));
    let read = CookedBuilding::read(&bytes).expect("reads back");
    assert_eq!(read.levels.len(), cooked_written.triangles.len());
    assert_eq!(cooked_written.triangles, full_written.triangles);
    assert!(cooked_written.bytes < full_written.bytes);
    // The collision file is the same either way.
    assert_eq!(
        std::fs::read(root.path().join("buildings/cooked.collision")).expect("written"),
        std::fs::read(root.path().join("buildings/full.collision")).expect("written"),
    );
}

#[test]
fn a_world_with_props_cooks_them_into_their_structure() {
    use std::collections::BTreeMap;

    use ashlar::{
        FaceSource, TriangleMesh,
        glam::DVec3,
        prop::{Prop, PropLevel, PropPiece},
    };
    use ashlar_world::{WorldBiome, WorldSpec, WorldStructure, WorldTerrainConfig, generate_world};

    // A one-chunk world placing the shed twice, as two structures.
    let spec = WorldSpec::new("test:yard", 7, 32.0, WorldBiome::RiverValley)
        .with_rect_chunks(0..=0, 0..=0)
        .with_terrain_config(WorldTerrainConfig {
            grid_resolution: [9, 9],
            ..WorldTerrainConfig::default()
        })
        .with_structure(WorldStructure::new("one", "shed", [-6.0, 0.0], 0.0))
        .with_structure(WorldStructure::new("two", "barn", [6.0, 0.0], 0.0));
    let world = generate_world(&spec).expect("the world generates");
    let mut structures = BTreeMap::new();
    structures.insert("shed".to_owned(), building());
    structures.insert("barn".to_owned(), building());

    // A marker in a material nothing else wears, one level, standing on the
    // shed's roof.
    let mut mesh = TriangleMesh::default();
    let points = [DVec3::ZERO, DVec3::X, DVec3::Y];
    mesh.push_triangle(
        points,
        [DVec3::Z; 3],
        points.map(|p| [p.x, p.y]),
        FaceSource::BODY,
    );
    let marker = Prop::new(
        "game:marker",
        vec![PropLevel {
            pieces: vec![PropPiece {
                mesh,
                material: "library:glass".into(),
            }],
            ..PropLevel::default()
        }],
        Vec::new(),
    );
    let mut props = BTreeMap::new();
    props.insert(
        "shed".to_owned(),
        vec![(marker, ashlar::Pose::at([1.0, 3.0, 1.0]), 1.0)],
    );

    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path());
    let ladder = LodPolicy::ladder();
    let written = content
        .write_world_with_props("world", &world, &structures, &props, &ladder)
        .expect("the world writes");
    let read = |file: &str| {
        CookedBuilding::read(&std::fs::read(root.path().join(file)).expect("written"))
            .expect("reads back")
    };
    let markers = |cooked: &CookedBuilding, level: usize| {
        cooked
            .pieces(level)
            .filter(|piece| piece.binding.material == "library:glass")
            .count()
    };
    let shed = read("world/structures/shed.ashlar");
    let barn = read("world/structures/barn.ashlar");
    assert_eq!(shed.levels.len(), barn.levels.len());
    for level in 0..shed.levels.len() {
        assert!(
            markers(&shed, level) > 0,
            "the shed has no marker at level {level}"
        );
        assert_eq!(
            markers(&barn, level),
            0,
            "the barn has a marker at level {level}"
        );
    }

    // An empty map writes what `write_world` writes, byte for byte.
    let plain = tempfile::tempdir().expect("a temp dir");
    let empty = tempfile::tempdir().expect("a temp dir");
    let by_world = Content::new(plain.path())
        .write_world("world", &world, &structures, &ladder)
        .expect("the world writes");
    let by_props = Content::new(empty.path())
        .write_world_with_props("world", &world, &structures, &BTreeMap::new(), &ladder)
        .expect("the world writes");
    assert_eq!(by_world.manifest, by_props.manifest);
    assert_eq!(by_world.bytes, by_props.bytes);
    assert_eq!(tree(plain.path()), tree(empty.path()));
    assert_ne!(
        std::fs::read(plain.path().join("world/structures/shed.ashlar")).expect("written"),
        std::fs::read(root.path().join("world/structures/shed.ashlar")).expect("written"),
        "the props changed the shed's file"
    );
    assert_eq!(written.structures_written, 2);
}
