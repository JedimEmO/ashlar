//! The game path for baked content, headless: a `.ashlar` file and a
//! `.materials.ron` library loaded through the asset server, spawned by
//! `AshlarPlugin` with every level in its band, shared meshes and materials,
//! collision proxies and spaces. No render device and no feature.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "fixtures built in the test, and bands the plugin computes from the same literals"
)]
use std::{collections::BTreeMap, path::Path};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, Element, Geometry, Instance,
    MaterialDefinition, MaterialLibrary, Part, Pose, Room, Surface,
};
use ashlar_bevy::{
    ATTRIBUTE_ASHLAR_FRAME, ATTRIBUTE_ASHLAR_SURFACE,
    anti_tiling::{AntiTilingMaterial, AshlarInstanceOverrides},
    baked::{
        AshlarBuilding, AshlarBuildingSpawned, AshlarCache, AshlarColliders, AshlarFailed,
        AshlarPiece, AshlarPlugin, AshlarSpaces, AshlarSpawned, Bands,
    },
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{asset::AssetPlugin, camera::visibility::VisibilityRange, prelude::*};
use tempfile::TempDir;

/// A bay: a wall with a doorway marked as a portal and a bounds proxy, and a
/// small standalone light that the coarse level leaves out.
fn bay() -> Part {
    Part::builder("test:bay")
        .element(
            Element::new(
                "wall",
                Geometry::cuboid([4.0, 3.0, 0.3]).subtract(
                    Geometry::cuboid([1.0, 2.1, 0.5])
                        .placed(Pose::at([1.5, -0.05, -0.1]))
                        .portal("door"),
                ),
                "wall",
            )
            .cut_material("reveal")
            .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "lamp",
                Geometry::cuboid([0.3, 0.1, 0.1]).placed(Pose::at([1.85, 2.4, -0.1])),
                "light",
            )
            .standalone(),
        )
        .build()
        .unwrap()
}

fn building() -> Building {
    Building::builder("test:row")
        .part(bay())
        .material("wall", "test:plaster")
        .material("reveal", "test:steel")
        .material("light", "test:light")
        .instance(Instance::new("a", "test:bay"))
        .instance(Instance::new("b", "test:bay").placed(Pose::at([4.0, 0.0, 0.0])))
        .room(
            Room::new("inside", [8.0, 3.0, 3.0])
                .placed(Pose::at([0.0, 0.0, 0.3]))
                .portal("door"),
        )
        .build()
        .unwrap()
}

/// Two levels: the building as meshed until 50 m, then the same without its
/// lamps to any distance.
fn baked() -> BakedBuilding {
    let meshed = mesh_building(&building(), &ManifoldMesher::default()).unwrap();
    let coarse = meshed
        .parts
        .iter()
        .map(|(id, elements)| {
            let kept = elements
                .iter()
                .filter(|element| element.id != "lamp")
                .cloned()
                .collect();
            (id.clone(), kept)
        })
        .collect();
    BakedBuilding::new(
        meshed.building.clone(),
        vec![
            BakedLevel {
                until: Some(50.0),
                parts: meshed.parts.clone(),
                groups: Vec::new(),
            },
            BakedLevel {
                until: None,
                parts: coarse,
                groups: Vec::new(),
            },
        ],
        meshed.part_colliders.clone(),
        meshed.part_portals.clone(),
    )
}

fn plain(color: [f32; 3]) -> MaterialDefinition {
    MaterialDefinition {
        base_color: color,
        surface: Surface::Plain,
        ..MaterialDefinition::default()
    }
}

fn library() -> MaterialLibrary {
    MaterialLibrary {
        materials: BTreeMap::from([
            ("test:plaster".to_owned(), plain([0.8, 0.8, 0.75])),
            ("test:steel".to_owned(), plain([0.5, 0.5, 0.5])),
            ("test:light".to_owned(), plain([1.0, 1.0, 0.9])),
        ]),
    }
}

fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn app(root: &Path) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: root.to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .add_plugins(AshlarPlugin::default());
    app
}

fn spawn(app: &mut App, building: &str, library: &str) -> Entity {
    let server = app.world().resource::<AssetServer>().clone();
    app.world_mut()
        .spawn(AshlarBuilding {
            building: server.load(building.to_owned()),
            materials: server.load(library.to_owned()),
        })
        .id()
}

/// Run frames until every root is spawned or failed.
fn settle(app: &mut App, roots: &[Entity]) {
    for _ in 0..3000 {
        app.update();
        if roots.iter().all(|root| {
            let entity = app.world().entity(*root);
            entity.contains::<AshlarSpawned>() || entity.contains::<AshlarFailed>()
        }) {
            return;
        }
    }
    panic!("the buildings never finished spawning");
}

fn fixture() -> TempDir {
    let root = TempDir::new().unwrap();
    write(
        root.path(),
        "buildings/row.ashlar",
        &baked()
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap(),
    );
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    root
}

#[test]
fn a_baked_building_spawns_every_level_in_its_band() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    assert!(
        !app.world().entity(one).contains::<AshlarFailed>(),
        "{:?}",
        app.world().entity(one).get::<AshlarFailed>()
    );

    let baked = baked();
    let expected: Vec<usize> = (0..2)
        .map(|level| {
            baked
                .level(level)
                .unwrap()
                .pieces()
                .filter(|piece| !piece.mesh.positions.is_empty())
                .count()
        })
        .collect();
    // A piece a coarser level did not change is one entity whose band runs on
    // through that level, so what draws at a level is every piece whose band
    // covers it.
    let world = app.world_mut();
    let mut pieces = world.query::<(&AshlarPiece, &VisibilityRange, &ChildOf)>();
    let mut counts = [0_usize; 2];
    for (piece, range, parent) in pieces.iter(world) {
        assert_eq!(parent.parent(), one);
        let open_ended = range.end_margin.start == f32::MAX;
        if piece.level == 0 {
            assert_eq!(range.start_margin, 0.0..0.0);
            counts[0] += 1;
            if open_ended {
                counts[1] += 1;
            } else {
                assert_eq!(range.end_margin, 50.0..55.0, "a tenth of the boundary");
            }
        } else {
            assert_eq!(range.start_margin, 50.0..55.0, "the crossfade is shared");
            assert!(open_ended, "the last level is open-ended");
            counts[1] += 1;
        }
    }
    assert_eq!(counts.to_vec(), expected);
    assert!(counts[1] < counts[0], "the coarse level drops the lamps");
    let mut levels = world.query::<&AshlarPiece>();
    assert!(
        levels.iter(world).all(|piece| piece.level == 0),
        "the walls did not change, so no piece starts at the coarse level"
    );

    // Two instances of one part at one level are one mesh, and one binding is
    // one unified `AshlarSurfaceMaterial` (`AntiTilingMaterial`), with every
    // cooked mesh carrying the invariant 32-byte GPU vertex layout.
    let mut meshes = world.query::<(&AshlarPiece, &Mesh3d, &MeshMaterial3d<AntiTilingMaterial>)>();
    // A label is `instance/element`, and an element with a cut slot is two
    // batches told apart by their materials.
    let mut by_label: BTreeMap<(usize, String, AssetId<AntiTilingMaterial>), Handle<Mesh>> =
        BTreeMap::new();
    let mut instances = std::collections::BTreeSet::new();
    for (piece, mesh, material) in meshes.iter(world) {
        let (instance, element) = piece.label.split_once('/').unwrap();
        instances.insert(instance.to_owned());
        let key = (piece.level, element.to_owned(), material.0.id());
        let previous = by_label.insert(key, mesh.0.clone());
        if let Some(previous) = previous {
            assert_eq!(
                previous, mesh.0,
                "{element} at level {} is shared",
                piece.level
            );
        }
    }
    assert_eq!(instances.len(), 2, "both instances drew");
    let mesh_store = world.resource::<Assets<Mesh>>();
    for (_, uploaded) in mesh_store.iter() {
        assert_eq!(
            uploaded.get_vertex_size(),
            32,
            "every cooked v2 mesh uses the invariant 32-byte GPU vertex layout"
        );
        assert!(uploaded.attribute(ATTRIBUTE_ASHLAR_FRAME).is_some());
        assert!(uploaded.attribute(ATTRIBUTE_ASHLAR_SURFACE).is_some());
        assert!(uploaded.attribute(Mesh::ATTRIBUTE_NORMAL).is_none());
        assert!(uploaded.attribute(Mesh::ATTRIBUTE_TANGENT).is_none());
    }
    let cache = world.resource::<AshlarCache>();
    assert_eq!(cache.materials(), 3, "three bindings, three materials");

    // Consolidated root colliders and spaces.
    let colliders = world.entity(one).get::<AshlarColliders>().unwrap();
    assert_eq!(colliders.parts.len(), 2, "one wall proxy per instance");
    assert!(colliders.parts.iter().all(|c| c.vertices.len() == 8));
    let spaces = world.entity(one).get::<AshlarSpaces>().unwrap();
    assert_eq!(spaces.rooms.len(), 1);
    assert_eq!(spaces.portals.len(), 2, "one doorway per instance");

    let messages = world.resource::<Messages<AshlarBuildingSpawned>>();
    assert_eq!(messages.len(), 1);
}

#[test]
fn a_second_building_from_the_same_files_shares_every_upload() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    let meshes = app.world().resource::<Assets<Mesh>>().len();
    let (templates, materials) = {
        let cache = app.world().resource::<AshlarCache>();
        (cache.templates(), cache.materials())
    };
    let two = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[two]);
    let cache = app.world().resource::<AshlarCache>();
    assert_eq!(cache.templates(), templates);
    assert_eq!(cache.materials(), materials);
    assert_eq!(app.world().resource::<Assets<Mesh>>().len(), meshes);
}

#[test]
fn a_malformed_file_fails_the_building_and_panics_nothing() {
    let root = fixture();
    write(
        root.path(),
        "buildings/bad.ashlar",
        b"this is not a building",
    );
    let mut app = app(root.path());
    let bad = spawn(
        &mut app,
        "buildings/bad.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[bad]);
    let failed = app.world().entity(bad).get::<AshlarFailed>().unwrap();
    assert!(failed.0.contains("building"), "{}", failed.0);
    assert!(app.world().entity(bad).get::<Children>().is_none());
}

#[test]
fn a_missing_map_fails_the_library_by_its_key() {
    assert!(
        !AshlarPlugin::default().preflight,
        "shipping default avoids reading KTX2 maps twice at startup"
    );
    let root = fixture();
    let mut library = library();
    library.materials.insert(
        "test:plaster".to_owned(),
        MaterialDefinition {
            surface: Surface::Files {
                base_color: Some("materials/plaster/base.ktx2".to_owned()),
                normal: None,
                orm: None,
                height: None,
                emissive: None,
                baked_from: None,
            },
            ..MaterialDefinition::default()
        },
    );
    write(
        root.path(),
        "materials/missing.materials.ron",
        ron::to_string(&library).unwrap().as_bytes(),
    );
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: root.path().to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .add_plugins(AshlarPlugin {
        preflight: true,
        ..AshlarPlugin::default()
    });
    let root_entity = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/missing.materials.ron",
    );
    settle(&mut app, &[root_entity]);
    let failed = app
        .world()
        .entity(root_entity)
        .get::<AshlarFailed>()
        .unwrap();
    assert!(
        failed.0.contains("materials/plaster/base.ktx2"),
        "{}",
        failed.0
    );
}

#[test]
fn a_material_graph_is_refused_by_the_feature_that_would_bake_it() {
    let root = fixture();
    let mut library = library();
    library.materials.insert(
        "test:plaster".to_owned(),
        MaterialDefinition {
            surface: Surface::Graph(ashlar::Bake {
                graph: "library:plaster".to_owned(),
                params: BTreeMap::new(),
                resolution: 512,
            }),
            ..MaterialDefinition::default()
        },
    );
    write(
        root.path(),
        "materials/graph.materials.ron",
        ron::to_string(&library).unwrap().as_bytes(),
    );
    let mut app = app(root.path());
    let root_entity = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/graph.materials.ron",
    );
    settle(&mut app, &[root_entity]);
    let failed = app
        .world()
        .entity(root_entity)
        .get::<AshlarFailed>()
        .unwrap();
    assert!(failed.0.contains("material graph"), "{}", failed.0);
}

#[test]
fn a_changed_building_is_spawned_again() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    let before = app.world().entity(one).get::<Children>().unwrap().len();
    // Whatever changed the asset — a file watcher, a game patching it — the
    // plugin sees one `Modified` and rebuilds from the new value.
    let id = app
        .world()
        .get::<AshlarBuilding>(one)
        .unwrap()
        .building
        .id();
    {
        let mut buildings = app
            .world_mut()
            .resource_mut::<Assets<ashlar_bevy::baked::BakedBuildingAsset>>();
        let mut asset = buildings.get_mut(id).unwrap();
        let cooked = asset.cooked_mut();
        cooked.levels.truncate(1);
        cooked.levels[0].until = None;
    }
    app.update();
    settle(&mut app, &[one]);
    let world = app.world_mut();
    let mut pieces = world.query::<(&AshlarPiece, &ChildOf)>();
    let after: Vec<_> = pieces
        .iter(world)
        .filter(|(_, p)| p.parent() == one)
        .collect();
    assert!(after.iter().all(|(piece, _)| piece.level == 0));
    let lamps = after
        .iter()
        .filter(|(piece, _)| piece.label.ends_with("/lamp"))
        .count();
    assert_eq!(lamps, 2, "the one level keeps the lamps");
    let children = world.entity(one).get::<Children>().unwrap().len();
    assert_eq!(children, before, "the same pieces, now without bands");
    // A single level draws at every distance, so it has no band at all.
    let mut ranged = world.query::<(&AshlarPiece, &VisibilityRange)>();
    assert_eq!(ranged.iter(world).count(), 0);
}

#[test]
fn a_changed_building_takes_its_disabled_pieces_with_it() {
    use bevy::ecs::entity_disabling::Disabled;
    let root = fixture();
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    // A game takes every piece out of play, as one does for a building past
    // its draw distance.
    let world = app.world_mut();
    let mut pieces = world.query_filtered::<Entity, With<AshlarPiece>>();
    let out: Vec<Entity> = pieces.iter(world).collect();
    assert!(!out.is_empty());
    for piece in &out {
        world.entity_mut(*piece).insert(Disabled);
    }
    let id = world.get::<AshlarBuilding>(one).unwrap().building.id();
    {
        let mut buildings = world.resource_mut::<Assets<ashlar_bevy::baked::BakedBuildingAsset>>();
        let mut asset = buildings.get_mut(id).unwrap();
        let cooked = asset.cooked_mut();
        cooked.levels.truncate(1);
        cooked.levels[0].until = None;
    }
    app.update();
    settle(&mut app, &[one]);
    let world = app.world_mut();
    for piece in out {
        assert!(
            world.get_entity(piece).is_err(),
            "a disabled piece of the old building is still in the world"
        );
    }
}

#[test]
fn a_merged_group_is_drawn_about_the_centre_of_its_bounds() {
    // A level switches on the distance to the piece's origin. A merged group's
    // mesh is in building space, so drawn from the building origin a long row
    // would switch level by its distance to one end.
    let mut recipe = building().into_recipe();
    for index in 2..8 {
        recipe.instances.push(
            Instance::new(format!("i{index}"), "test:bay").placed(Pose::at([
                4.0 * f64::from(index),
                0.0,
                0.0,
            ])),
        );
    }
    recipe.merged = true;
    let row = recipe.build().unwrap();
    let baked = ashlar_manifold::bake(
        &row,
        &ashlar::LodPolicy::ladder(),
        &ManifoldMesher::default(),
    )
    .unwrap();
    let [low, high] = baked.levels[0].groups[0].bounds.unwrap();
    let centre = ((low + high) * 0.5).as_vec3();

    let root = fixture();
    write(
        root.path(),
        "buildings/long.ashlar",
        &baked
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap(),
    );
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/long.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    assert!(!app.world().entity(one).contains::<AshlarFailed>());
    let world = app.world_mut();
    let mut pieces = world.query::<(&AshlarPiece, &Transform, &Mesh3d)>();
    let mut groups = 0;
    for (piece, transform, mesh) in pieces.iter(world) {
        if piece.label.ends_with("/lamp") {
            continue;
        }
        groups += 1;
        assert!(
            transform.translation.distance(centre) < 1e-4,
            "{} is drawn from {} rather than {centre}",
            piece.label,
            transform.translation
        );
        let meshes = world.resource::<Assets<Mesh>>();
        let aabb =
            bevy::camera::primitives::MeshAabb::compute_aabb(meshes.get(&mesh.0).unwrap()).unwrap();
        assert!(
            Vec3::from(aabb.center).length() < 16.0,
            "the mesh is shifted to its pivot"
        );
    }
    assert!(groups > 0, "the row drew as a merged group");
}

/// A row of eight bays, 32 m long. Level 0 as placed pieces to 50 m; level 1
/// joined into 8 m cells to 200 m; level 2 without the lamps, joined at the
/// same size, beyond.
fn joined_row() -> BakedBuilding {
    use ashlar::{LodCell, LodPolicy};
    let mut recipe = building().into_recipe();
    for index in 2..8 {
        recipe.instances.push(
            Instance::new(format!("i{index}"), "test:bay").placed(Pose::at([
                4.0 * f64::from(index),
                0.0,
                0.0,
            ])),
        );
    }
    let row = recipe.build().unwrap();
    let cells = Some(LodCell::Side(8.0));
    let ladder = [
        LodPolicy::full(Some(50.0)),
        LodPolicy {
            until: Some(200.0),
            cell: cells,
            ..LodPolicy::default()
        },
        LodPolicy {
            until: None,
            min_feature: 0.5,
            cell: cells,
            ..LodPolicy::default()
        },
    ];
    ashlar_manifold::bake(&row, &ladder, &ManifoldMesher::default()).unwrap()
}

#[test]
fn a_concatenated_level_spawns_one_entity_per_batch_at_its_cell() {
    let baked = joined_row();
    assert!(baked.levels[1].parts.is_empty() && baked.levels[2].parts.is_empty());
    let batches = |level: usize| -> usize {
        baked.levels[level]
            .groups
            .iter()
            .map(|group| group.batches.len())
            .sum()
    };
    // Each cell's pivot: the centre of its bounds at level 1, where it first
    // appears. Level 2 names the same cells and is drawn about the same points,
    // though without the lamps its bounds are not the same.
    let pivots: BTreeMap<String, Vec3> = baked.levels[1]
        .groups
        .iter()
        .map(|group| {
            let [low, high] = group.bounds.unwrap();
            (group.id.clone(), ((low + high) * 0.5).as_vec3())
        })
        .collect();
    assert!(pivots.len() >= 4, "{pivots:?}");
    assert!(
        baked.levels[2]
            .groups
            .iter()
            .all(|group| pivots.contains_key(&group.id))
    );

    let root = fixture();
    write(
        root.path(),
        "buildings/joined.ashlar",
        &baked
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap(),
    );
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/joined.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    assert!(!app.world().entity(one).contains::<AshlarFailed>());
    let world = app.world_mut();
    let mut pieces = world.query::<(&AshlarPiece, &Transform, &VisibilityRange)>();
    let (mut first, mut through) = (0, 0);
    for (piece, transform, range) in pieces.iter(world) {
        if piece.level == 0 {
            // A placed piece hands over to the cell that holds it, whose band
            // is measured to the cell's centre, so its own band runs on by its
            // distance to that centre and by one margin, fading only once the
            // cell has faded in.
            let (instance, element) = piece.label.split_once('/').unwrap();
            let cell = baked.levels[1]
                .groups
                .iter()
                .find(|group| {
                    group
                        .operands
                        .iter()
                        .any(|o| o.instance == instance && o.element == element)
                })
                .unwrap();
            let reach = transform.translation.distance(pivots[&cell.id]);
            assert!(reach > 0.0, "{}", piece.label);
            let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
            assert!(
                near(range.end_margin.start, 55.0 + reach)
                    && near(range.end_margin.end, 60.0 + reach),
                "{}: {:?}",
                piece.label,
                range.end_margin
            );
            continue;
        }
        assert_eq!(piece.level, 1, "level 2 changed nothing but the lamps");
        let (group, _) = piece.label.rsplit_once('/').unwrap();
        let pivot = pivots[group];
        assert!(
            transform.translation.distance(pivot) < 1e-4,
            "{} is drawn from {} rather than {pivot}",
            piece.label,
            transform.translation
        );
        assert_eq!(range.start_margin, 50.0..55.0, "{}", piece.label);
        first += 1;
        if range.end_margin.start == f32::MAX {
            through += 1;
        } else {
            assert_eq!(range.end_margin, 200.0..220.0, "{}", piece.label);
        }
    }
    assert_eq!(
        first,
        batches(1),
        "one entity per batch of the joined level"
    );
    assert_eq!(
        through,
        batches(2),
        "a batch the next joined level left unchanged is the same entity"
    );
    assert!(through < first, "the lamps stop at 200 m");
}

/// A row of `bays` walls 4 m wide, side by side along x, and nothing else:
/// every level draws every wall, so a gap in a handoff between levels shows.
fn wall_row(bays: u32, ladder: &[ashlar::LodPolicy]) -> BakedBuilding {
    let panel = Part::builder("test:panel")
        .element(Element::new(
            "wall",
            Geometry::cuboid([4.0, 3.0, 0.3]),
            "wall",
        ))
        .build()
        .unwrap();
    let mut row = Building::builder("test:walls")
        .part(panel)
        .material("wall", "test:plaster");
    for index in 0..bays {
        row = row.instance(
            Instance::new(format!("i{index}"), "test:panel").placed(Pose::at([
                4.0 * f64::from(index),
                0.0,
                0.0,
            ])),
        );
    }
    ashlar_manifold::bake(&row.build().unwrap(), ladder, &ManifoldMesher::default()).unwrap()
}

/// The pixels of a 4x4 tile that a piece with `range` draws from `distance`,
/// one bit per pixel, as Bevy 0.19.1 decides: culled outside the range on the
/// CPU (`VisibilityRange::is_visible_at_all`), and inside a margin dithered by
/// the level `get_visibility_range_dither_level` computes and
/// `visibility_range_dither` discards by. The tile's thresholds are 0 to 15
/// once each, so a bit per threshold is a bit per pixel.
fn drawn(range: &VisibilityRange, distance: f32) -> u16 {
    if !range.is_visible_at_all(distance) {
        return 0;
    }
    if range.is_abrupt() {
        return u16::MAX;
    }
    let (offset, margin) = if distance >= range.end_margin.start {
        (0, &range.end_margin)
    } else {
        (-16, &range.start_margin)
    };
    let step = if margin.end > margin.start {
        #[expect(clippy::cast_possible_truncation, reason = "clamped to 0..=16")]
        let step = ((distance - margin.start) / (margin.end - margin.start) * 16.0)
            .round()
            .clamp(0.0, 16.0) as i32;
        step
    } else if distance >= margin.end {
        16
    } else {
        0
    };
    let level = offset + step;
    (0..16_i32)
        .filter(|threshold| match level {
            0 => true,
            level if level <= -16 || level >= 16 => false,
            level if level > 0 => level + threshold < 16,
            level => 1 + level + threshold > 0,
        })
        .fold(0, |mask, threshold| mask | 1 << threshold)
}

/// Every place along three sight lines where some wall of `baked`, spawned
/// by the plugin, is not wholly drawn: no level's piece covers every pixel of
/// it. `cut` applies the abrupt bands a WebGL2 device gets.
fn holes(app: &mut App, baked: &BakedBuilding, bays: u32, cut: bool) -> Vec<String> {
    let world = app.world_mut();
    let mut query = world.query::<(&AshlarPiece, &Transform, &VisibilityRange)>();
    let spawned: Vec<(AshlarPiece, Vec3, VisibilityRange)> = query
        .iter(world)
        .map(|(piece, transform, range)| {
            let range = if cut {
                ashlar_bevy::baked::abrupt(range)
            } else {
                range.clone()
            };
            (piece.clone(), transform.translation, range)
        })
        .collect();
    // What each spawned piece draws: its own element, or every operand of
    // the group or cell it is a batch of.
    let draws = |piece: &AshlarPiece, wall: &str| -> bool {
        if piece.label == format!("{wall}/wall") {
            return true;
        }
        let Some((group, _)) = piece.label.rsplit_once('/') else {
            return false;
        };
        baked.levels[piece.level]
            .groups
            .iter()
            .filter(|found| found.id == group)
            .flat_map(|found| &found.operands)
            .any(|operand| operand.instance == wall && operand.element == "wall")
    };
    let mut holes = Vec::new();
    for step in 1..1600_u16 {
        let far = f32::from(step) * 0.5;
        for camera in [
            Vec3::new(-far, 1.5, 0.15),
            Vec3::new(40.0, 1.5, far),
            Vec3::new(-far, far * 0.3, -far),
        ] {
            for bay in 0..bays {
                let wall = format!("i{bay}");
                let covered = spawned
                    .iter()
                    .filter(|(piece, _, _)| draws(piece, &wall))
                    .fold(0, |mask, (_, at, range)| {
                        mask | drawn(range, camera.distance(*at))
                    });
                if covered != u16::MAX {
                    holes.push(format!("{wall} from {camera}: {covered:016b}"));
                }
            }
        }
    }
    holes
}

#[test]
fn no_wall_goes_undrawn_across_a_handoff_to_or_from_a_concatenated_level() {
    use ashlar::{LodCell, LodPolicy};
    let bays = 20;
    let far_cells = {
        let mut ladder = LodPolicy::ladder();
        ladder[2].cell = Some(LodCell::Side(80.0));
        ladder
    };
    let joined = |until, cell| LodPolicy {
        until,
        cell: Some(cell),
        ..LodPolicy::default()
    };
    let ladders = [
        ("placed pieces to 80 m cells", far_cells),
        (
            "16 m cells to the whole building",
            vec![
                LodPolicy::full(Some(60.0)),
                joined(Some(250.0), LodCell::Side(16.0)),
                joined(None, LodCell::Whole),
            ],
        ),
        (
            "the whole building to placed pieces",
            vec![
                LodPolicy::full(Some(60.0)),
                joined(Some(250.0), LodCell::Whole),
                LodPolicy::ladder()[2],
            ],
        ),
        ("placed pieces throughout", LodPolicy::ladder()),
    ];
    for (name, ladder) in ladders {
        let baked = wall_row(bays, &ladder);
        let root = fixture();
        write(
            root.path(),
            "buildings/walls.ashlar",
            &baked
                .write_cooked(&ashlar_content::mikktspace_tangents)
                .unwrap(),
        );
        let mut app = app(root.path());
        let one = spawn(
            &mut app,
            "buildings/walls.ashlar",
            "materials/library.materials.ron",
        );
        settle(&mut app, &[one]);
        assert!(!app.world().entity(one).contains::<AshlarFailed>());
        for cut in [false, true] {
            let holes = holes(&mut app, &baked, bays, cut);
            assert!(
                holes.is_empty(),
                "{name}, {}: {} holes, first {:?}",
                if cut { "abrupt" } else { "crossfading" },
                holes.len(),
                &holes[..holes.len().min(4)]
            );
        }
    }
}

#[test]
fn a_building_nothing_holds_leaves_the_cache() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    assert!(app.world().resource::<AshlarCache>().templates() > 0);
    assert!(!app.world().resource::<Assets<Mesh>>().is_empty());
    app.world_mut().entity_mut(one).despawn();
    for _ in 0..10 {
        app.update();
    }
    let cache = app.world().resource::<AshlarCache>();
    assert_eq!(cache.templates(), 0);
    assert_eq!(cache.materials(), 0);
    assert_eq!(app.world().resource::<Assets<Mesh>>().len(), 0);
}

#[test]
fn abrupt_bands_cut_each_level_at_the_middle_of_its_crossfade() {
    // What a browser gets: Bevy 0.19.1 cannot crossfade a range on WebGL2, so
    // `Bands::Auto` cuts there instead. Forced here so a native test checks
    // the ranges; Bevy culls to them on the CPU either way.
    let root = fixture();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: root.path().to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .add_plugins(AshlarPlugin {
        bands: Bands::Abrupt,
        ..AshlarPlugin::default()
    });
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    let world = app.world_mut();
    let mut pieces = world.query::<(&AshlarPiece, &VisibilityRange)>();
    let mut cut = 0;
    for (piece, range) in pieces.iter(world) {
        assert!(range.is_abrupt(), "{} has nothing to dither", piece.label);
        // The fixture's boundary is at 50 m with a 5 m margin: the cut is at
        // its middle, where a crossfade would be half one level, half the
        // next.
        if range.end_margin.start < f32::MAX {
            assert_eq!(range.start_margin, 0.0..0.0);
            assert_eq!(range.end_margin, 52.5..52.5, "{}", piece.label);
            assert!(piece.label.ends_with("/lamp"), "only the lamps stop");
            cut += 1;
        }
    }
    assert_eq!(cut, 2, "both lamps stop at the cut");
}

#[test]
fn auto_bands_crossfade_natively_without_a_render_device() {
    // A render device decides `Auto` when one exists; a headless app has none,
    // and a native one crossfades as it always did.
    assert!(!Bands::Auto.abrupt_on(None));
    assert!(!Bands::Crossfade.abrupt_on(None));
    assert!(Bands::Abrupt.abrupt_on(None));
    assert_eq!(AshlarPlugin::default().bands, Bands::Auto);
}

/// A library under a named asset source resolves its maps in that source,
/// not in the default one: a game that mounts its generated content as
/// `generated://` gets its maps from beside the library, and the asset it
/// loads carries keys that say so.
#[test]
fn a_library_in_a_named_source_resolves_its_maps_there() {
    use ashlar_bevy::baked::MaterialLibraryAsset;
    use bevy::asset::{AssetApp, io::AssetSourceBuilder};

    let generated = fixture();
    let mut map = Vec::new();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 190, 170, 255]))
        .write_to(&mut std::io::Cursor::new(&mut map), image::ImageFormat::Png)
        .unwrap();
    write(generated.path(), "materials/plaster/base.png", &map);
    let mut library = library();
    library.materials.insert(
        "test:plaster".to_owned(),
        MaterialDefinition {
            surface: Surface::Files {
                base_color: Some("materials/plaster/base.png".to_owned()),
                normal: None,
                orm: None,
                height: None,
                emissive: None,
                baked_from: None,
            },
            ..MaterialDefinition::default()
        },
    );
    write(
        generated.path(),
        "materials/named.materials.ron",
        ron::to_string(&library).unwrap().as_bytes(),
    );

    // The default source is empty, so a bare key would find nothing.
    let empty = TempDir::new().unwrap();
    let mut app = App::new();
    app.register_asset_source(
        "generated",
        AssetSourceBuilder::platform_default(&generated.path().to_string_lossy(), None),
    );
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: empty.path().to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .add_plugins(AshlarPlugin::default());

    let root = spawn(
        &mut app,
        "generated://buildings/row.ashlar",
        "generated://materials/named.materials.ron",
    );
    settle(&mut app, &[root]);
    assert!(
        !app.world().entity(root).contains::<AshlarFailed>(),
        "{:?}",
        app.world().entity(root).get::<AshlarFailed>()
    );
    let libraries = app.world().resource::<Assets<MaterialLibraryAsset>>();
    let (_, loaded) = libraries.iter().next().unwrap();
    let Surface::Files { base_color, .. } = &loaded.0.materials["test:plaster"].surface else {
        panic!("the library keeps its file surface");
    };
    assert_eq!(
        base_color.as_deref(),
        Some("generated://materials/plaster/base.png")
    );
}

/// How many pieces are in play, and how many of them are lamps, which only
/// the finest level draws (the coarse level carries the walls on unchanged).
fn in_play(app: &mut App) -> (usize, usize) {
    let world = app.world_mut();
    let mut pieces = world.query::<&AshlarPiece>();
    let all = pieces.iter(world).count();
    let lamps = pieces
        .iter(world)
        .filter(|p| p.label.contains("lamp"))
        .count();
    (all, lamps)
}

#[test]
fn a_held_building_keeps_only_the_levels_a_camera_can_reach() {
    use ashlar_bevy::levels::AshlarLevelHold;
    use bevy::camera::Camera3d;
    let root = fixture();
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    app.world_mut()
        .entity_mut(one)
        .insert(AshlarLevelHold::default());
    let camera = app
        .world_mut()
        .spawn((Camera3d::default(), Transform::from_xyz(0.0, 1.0, -10.0)))
        .id();
    settle(&mut app, &[one]);
    app.update();
    app.update();
    let (near_all, near_lamps) = in_play(&mut app);
    assert!(near_lamps > 0, "ten metres off, the fine level is in play");
    // Far away the fine level goes and the coarse one comes back.
    app.world_mut()
        .entity_mut(camera)
        .insert(Transform::from_xyz(0.0, 1.0, -200.0));
    app.update();
    app.update();
    let (far_all, far_lamps) = in_play(&mut app);
    assert_eq!(
        far_lamps, 0,
        "two hundred metres off, the fine level is out"
    );
    assert!(far_all > 0, "the walls the coarse level carries stay");
    assert!(far_all < near_all);
    // Between them both are in play, for the crossfade.
    app.world_mut()
        .entity_mut(camera)
        .insert(Transform::from_xyz(0.0, 1.0, -50.0));
    app.update();
    app.update();
    assert_eq!(
        in_play(&mut app),
        (near_all, near_lamps),
        "inside the fade, both"
    );
    // A building without the component is untouched.
    let two = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[two]);
    app.update();
    let world = app.world_mut();
    let mut all = world.query_filtered::<&ChildOf, (
        With<AshlarPiece>,
        Allow<bevy::ecs::entity_disabling::Disabled>,
    )>();
    let total = all.iter(world).filter(|p| p.parent() == two).count();
    let mut live = world.query_filtered::<&ChildOf, With<AshlarPiece>>();
    let live = live.iter(world).filter(|p| p.parent() == two).count();
    assert!(total > 0);
    assert_eq!(live, total, "an unheld building keeps every piece");
}

#[test]
fn instance_overrides_pack_into_piece_mesh_tags_without_duplicating_materials() {
    use ashlar_bevy::anti_tiling::pack_instance_tag;
    use bevy::mesh::MeshTag;

    let root = fixture();
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    let overrides = AshlarInstanceOverrides {
        tint: [1.15, 0.95, 0.85],
        wear: 0.3,
        wetness: 0.6,
        seed: 5,
    };
    app.world_mut().entity_mut(one).insert(overrides);
    let two = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one, two]);
    app.update();
    app.update();

    let materials_count = app.world().resource::<AshlarCache>().materials();
    assert_eq!(
        materials_count, 3,
        "instance overrides never duplicate shared materials"
    );

    let expected_override_tag = pack_instance_tag(Some(0.0), true, Some(&overrides));
    let expected_default_tag = pack_instance_tag(Some(0.0), true, None);
    assert_ne!(expected_override_tag, expected_default_tag);

    let world = app.world_mut();
    let mut tags = world.query::<(&ChildOf, &MeshTag)>();
    let mut one_tags = 0;
    let mut two_tags = 0;
    for (parent, tag) in tags.iter(world) {
        if parent.parent() == one {
            assert_eq!(tag.0, expected_override_tag);
            one_tags += 1;
        } else if parent.parent() == two {
            assert_eq!(tag.0, expected_default_tag);
            two_tags += 1;
        }
    }
    assert!(one_tags > 0 && two_tags > 0);

    // Mutating `AshlarInstanceOverrides` updates child `MeshTag`s on the next frame.
    let updated = AshlarInstanceOverrides {
        tint: [0.85, 1.05, 1.15],
        wear: 0.7,
        wetness: 0.2,
        seed: 3,
    };
    *world
        .entity_mut(one)
        .get_mut::<AshlarInstanceOverrides>()
        .unwrap() = updated;
    app.update();
    let expected_updated_tag = pack_instance_tag(Some(0.0), true, Some(&updated));
    let world = app.world_mut();
    let mut tags = world.query::<(&ChildOf, &MeshTag)>();
    for (parent, tag) in tags.iter(world) {
        if parent.parent() == one {
            assert_eq!(tag.0, expected_updated_tag);
        }
    }
}
