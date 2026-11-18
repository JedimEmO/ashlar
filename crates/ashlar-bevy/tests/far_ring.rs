//! The far ring through the game path, headless: a root carrying
//! `AshlarSpawnBeyond` spawns only the pieces drawn past its distance, a
//! streamed chunk is shown only once its ground has spawned, and a world with
//! a far ring draws its chunks past the unload distance with fewer pieces than
//! their near selves.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, and cooked through the same crates the game path reads"
)]
use std::{collections::BTreeMap, path::Path};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, Element, FaceSource, Geometry, Instance,
    MaterialDefinition, MaterialLibrary, Part, Pose, Surface, TriangleMesh, WELD_TOLERANCE,
    prop::{Prop, PropLevel, PropPiece},
};
use ashlar_bevy::{
    baked::{
        AshlarBuilding, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarSpawnBeyond, AshlarSpawned,
    },
    world::{
        AshlarChunkTerrain, AshlarFarChunk, AshlarLoadedChunks, AshlarWorld, AshlarWorldChunk,
        WorldFarRing, WorldManifestAsset, WorldStreamOrigin,
    },
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::math::DVec3;
use bevy::{asset::AssetPlugin, camera::visibility::VisibilityRange, prelude::*};
use tempfile::TempDir;

// ------------------------------------------------------------------ fixtures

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
            ("test:bark".to_owned(), plain([0.3, 0.2, 0.1])),
        ]),
    }
}

fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A unit quad lifted by `height`, so each level of a prop is its own mesh and
/// no level carries another's piece on.
fn quad(height: f64) -> TriangleMesh {
    let corners = [
        DVec3::new(0.0, height, 0.0),
        DVec3::new(1.0, height, 0.0),
        DVec3::new(1.0, height + 1.0, 0.0),
        DVec3::new(0.0, height + 1.0, 0.0),
    ];
    let mut mesh = TriangleMesh::default();
    for face in [[0, 1, 2], [0, 2, 3]] {
        let points = face.map(|i| corners[i]);
        mesh.push_triangle(
            points,
            [DVec3::Z; 3],
            points.map(|p| [p.x, p.y]),
            FaceSource::BODY,
        );
    }
    mesh.weld(WELD_TOLERANCE);
    mesh
}

/// A prop of three levels, ending at 10 m, at 30 m and never.
fn post() -> Prop {
    let level = |until: Option<f32>, height: f64| PropLevel {
        until,
        pieces: vec![PropPiece {
            mesh: quad(height),
            material: "test:bark".into(),
        }],
        ..PropLevel::default()
    };
    Prop::new(
        "test:post",
        vec![
            level(Some(10.0), 0.0),
            level(Some(30.0), 1.0),
            level(None, 2.0),
        ],
        Vec::new(),
    )
}

/// A wall with a doorway and a lamp, as `tests/cooked.rs` has it.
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
        .build()
        .unwrap()
}

/// The row at three levels ending at 60 m, 250 m and never, as
/// `LodPolicy::ladder()` switches. Each level is lifted by a centimetre more
/// than the one before, so no level carries another's pieces on and every
/// piece belongs to exactly one level.
fn ladder() -> BakedBuilding {
    let meshed = mesh_building(&building(), &ManifoldMesher::default()).unwrap();
    let lifted = |by: f64| {
        let mut parts = meshed.parts.clone();
        for element in parts.values_mut().flatten() {
            for position in &mut element.mesh.positions {
                position.y += by;
            }
        }
        parts
    };
    BakedBuilding::new(
        meshed.building.clone(),
        [Some(60.0), Some(250.0), None]
            .into_iter()
            .enumerate()
            .map(|(index, until)| BakedLevel {
                until,
                parts: lifted(0.01 * f64::from(u8::try_from(index).unwrap())),
                groups: Vec::new(),
            })
            .collect(),
        meshed.part_colliders.clone(),
        meshed.part_portals.clone(),
    )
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

/// Run frames until every root in the app is spawned or failed and `done`
/// holds, with a little sleep so the asset server's reads land.
fn settle_until(app: &mut App, mut done: impl FnMut(&mut App) -> bool) {
    for _ in 0..3000 {
        app.update();
        let pending = app
            .world_mut()
            .query_filtered::<(), (
                With<AshlarBuilding>,
                Without<AshlarSpawned>,
                Without<AshlarFailed>,
            )>()
            .iter(app.world())
            .count();
        if pending == 0 && done(app) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the app never settled");
}

/// Every `AshlarPiece` under `root`, however deep (a jointed piece hangs under
/// its joint), with its band.
fn pieces_under(app: &mut App, root: Entity) -> Vec<(AshlarPiece, Option<VisibilityRange>)> {
    let world = app.world_mut();
    let mut found = Vec::new();
    let mut query = world.query::<(Entity, &AshlarPiece, Option<&VisibilityRange>)>();
    for (entity, piece, range) in query.iter(world) {
        let mut at = entity;
        while let Some(parent) = world.get::<ChildOf>(at).map(ChildOf::parent) {
            if parent == root {
                found.push((piece.clone(), range.cloned()));
                break;
            }
            at = parent;
        }
    }
    found
}

fn levels_of(pieces: &[(AshlarPiece, Option<VisibilityRange>)]) -> Vec<usize> {
    let mut levels: Vec<usize> = pieces.iter().map(|(piece, _)| piece.level).collect();
    levels.sort_unstable();
    levels.dedup();
    levels
}

// --------------------------------------------------------------------- tests

#[test]
fn a_far_root_spawns_only_the_pieces_drawn_beyond_its_distance() {
    let root = TempDir::new().unwrap();
    write(
        root.path(),
        "props/post.ashlar",
        &post()
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap(),
    );
    write(
        root.path(),
        "buildings/row.ashlar",
        &ladder()
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap(),
    );
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );

    let mut app = app(root.path());
    let server = app.world().resource::<AssetServer>().clone();
    let library =
        server.load::<ashlar_bevy::baked::MaterialLibraryAsset>("materials/library.materials.ron");
    let spawn = |app: &mut App, file: &str, beyond: Option<f32>| {
        let mut root = app.world_mut().spawn(AshlarBuilding {
            building: server.load(file.to_owned()),
            materials: library.clone(),
        });
        if let Some(beyond) = beyond {
            root.insert(AshlarSpawnBeyond(beyond));
        }
        root.id()
    };
    let post_near = spawn(&mut app, "props/post.ashlar", None);
    let post_far = spawn(&mut app, "props/post.ashlar", Some(20.0));
    let row_near = spawn(&mut app, "buildings/row.ashlar", None);
    let row_far = spawn(&mut app, "buildings/row.ashlar", Some(70.0));
    settle_until(&mut app, |_| true);
    for root in [post_near, post_far, row_near, row_far] {
        assert!(
            app.world().entity(root).contains::<AshlarSpawned>(),
            "{:?}",
            app.world().get::<AshlarFailed>(root)
        );
    }

    let near = pieces_under(&mut app, post_near);
    assert_eq!(levels_of(&near), [0, 1, 2], "without it every level spawns");
    let far = pieces_under(&mut app, post_far);
    assert_eq!(
        levels_of(&far),
        [1, 2],
        "the level ending at 10 m is left out"
    );
    for (piece, range) in &far {
        let range = range
            .as_ref()
            .expect("a three-level prop gives every piece a band");
        assert!(
            range.end_margin.end > 20.0,
            "level {} ends at {}",
            piece.level,
            range.end_margin.end
        );
    }

    let near = pieces_under(&mut app, row_near);
    assert_eq!(levels_of(&near), [0, 1, 2]);
    let far = pieces_under(&mut app, row_far);
    assert_eq!(
        levels_of(&far),
        [1, 2],
        "level zero ends at 66 m, inside 70"
    );
    assert!(far.iter().all(|(_, range)| {
        range
            .as_ref()
            .is_some_and(|range| range.end_margin.end > 70.0)
    }));
    let near_beyond = near.iter().filter(|(piece, _)| piece.level > 0).count();
    assert_eq!(far.len(), near_beyond, "every coarser piece is still there");

    // A far root still answers for its joints and colliders as a near one does.
    let colliders = |root: Entity| {
        app.world()
            .get::<ashlar_bevy::baked::AshlarColliders>(root)
            .map(|colliders| colliders.parts.len())
    };
    assert_eq!(colliders(row_far), colliders(row_near));
    assert!(colliders(row_far).is_some_and(|parts| parts > 0));
}

/// A world of `columns × rows` 60 m chunks, loading at 20 m and unloading at
/// 25 m, with a boulder scattered on it and the row standing in `[0, 0]`;
/// terrain levels end at `terrain_levels`.
fn cooked_world(
    root: &Path,
    columns: i32,
    rows: i32,
    terrain_levels: [f32; 2],
) -> ashlar_content::WorldWritten {
    use ashlar_organic::RockSpec;
    use ashlar_world::{
        BiomeScatterRule, StructurePad, WorldBiome, WorldPropArchetype, WorldSpec, WorldStructure,
        WorldTerrainConfig, generate_world,
    };

    let content = ashlar_content::Content::new(root);
    let mut rock_spec = RockSpec::boulder("test:boulder", 5);
    rock_spec.material = "test:steel".into();
    let world_spec = WorldSpec::new("test:kingdom", 1234, 60.0, WorldBiome::Alpine)
        .with_rect_chunks(0..=columns - 1, 0..=rows - 1)
        .with_stream_distances(20.0, 25.0)
        .with_terrain_config(WorldTerrainConfig {
            grid_resolution: [17, 17],
            splat_material: Some("test:plaster".into()),
            lod_distances: Some(terrain_levels),
            ..WorldTerrainConfig::default()
        })
        .with_structure(
            WorldStructure::new("keep-0-0", "row", [4.0, -4.0], 0.0)
                .with_pad(StructurePad::auto([5.0, 3.0], 3.0)),
        )
        .with_archetype(WorldPropArchetype::rock("boulder", rock_spec))
        .with_scatter(BiomeScatterRule::new(
            "boulders",
            vec!["boulder".into()],
            16.0,
            4,
        ));
    let mut generated = generate_world(&world_spec).unwrap();
    for terrain_prop in generated.terrain_chunks.values_mut() {
        for level in &mut terrain_prop.levels {
            for piece in &mut level.pieces {
                if piece.material != "test:plaster" {
                    piece.material = "test:steel".into();
                }
            }
        }
    }
    let structures = BTreeMap::from([("row".to_owned(), building())]);
    let written = content
        .write_world("worlds/kingdom", &generated, &structures, &[])
        .unwrap();
    write(
        root,
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    written
}

/// An app streaming `written` with `ring` around an origin at `x`.
fn world_app(
    root: &Path,
    written: &ashlar_content::WorldWritten,
    ring: WorldFarRing,
    x: f32,
) -> (App, Entity, Entity) {
    let mut app = app(root);
    let server = app.world().resource::<AssetServer>().clone();
    let manifest: Handle<WorldManifestAsset> = server.load(&written.manifest_path);
    let materials = server.load("materials/library.materials.ron");
    let origin = app
        .world_mut()
        .spawn((WorldStreamOrigin, Transform::from_xyz(x, 5.0, 0.0)))
        .id();
    let world = app
        .world_mut()
        .spawn(AshlarWorld::new(manifest, materials).with_far_ring(ring))
        .id();
    (app, world, origin)
}

fn loaded(app: &App, world: Entity) -> (Vec<[i32; 2]>, Vec<[i32; 2]>) {
    let loaded = app.world().get::<AshlarLoadedChunks>(world).unwrap();
    let mut near: Vec<[i32; 2]> = loaded.active.keys().copied().collect();
    let mut far: Vec<[i32; 2]> = loaded.far.keys().copied().collect();
    near.sort_unstable();
    far.sort_unstable();
    (near, far)
}

#[test]
fn a_streamed_world_reveals_each_chunk_with_its_ground() {
    let root = TempDir::new().unwrap();
    let written = cooked_world(root.path(), 2, 2, [65.0, 160.0]);
    let (mut app, _, origin) = world_app(root.path(), &written, WorldFarRing::new(200.0), -40.0);

    let mut shown_while_spawning = 0;
    let mut reveals = 0;
    let mut far_seen = false;
    let mut previous: Vec<Entity> = Vec::new();
    for frame in 0..600u16 {
        // Out along x and back, then across z: every chunk goes near and far.
        let t = f32::from(frame) / 600.0;
        let (x, z) = if t < 0.5 {
            (-40.0 + 260.0 * t, 0.0)
        } else {
            (90.0 - 180.0 * (t - 0.5), -40.0 + 260.0 * (t - 0.5))
        };
        app.world_mut()
            .entity_mut(origin)
            .insert(Transform::from_xyz(x, 5.0, z));
        app.update();

        let world_ref = app.world_mut();
        let mut chunks = world_ref.query_filtered::<
            (Entity, &Visibility, &Children, Has<AshlarFarChunk>),
            With<AshlarWorldChunk>,
        >();
        let mut terrains =
            world_ref.query_filtered::<Has<AshlarSpawned>, With<AshlarChunkTerrain>>();
        let mut shown = Vec::new();
        for (chunk, visibility, children, is_far) in chunks.iter(world_ref) {
            far_seen |= is_far;
            if *visibility == Visibility::Hidden {
                continue;
            }
            shown.push(chunk);
            let ground = children
                .iter()
                .find_map(|child| terrains.get(world_ref, child).ok());
            if ground != Some(true) {
                shown_while_spawning += 1;
            }
        }
        reveals += shown
            .iter()
            .filter(|chunk| !previous.contains(chunk))
            .count();
        previous = shown;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(far_seen, "the walk never put a chunk in the far ring");
    assert!(
        reveals >= 6,
        "only {reveals} chunks were shown over the walk"
    );
    assert_eq!(
        shown_while_spawning, 0,
        "a chunk was drawn before its terrain had spawned"
    );
}

#[test]
fn the_far_ring_draws_the_world_past_the_unload_distance() {
    let root = TempDir::new().unwrap();
    // Terrain level zero ends at 11 m with its crossfade; the far filter is at
    // 20 − 5 = 15 m, so a far chunk's terrain leaves level zero out.
    let written = cooked_world(root.path(), 4, 1, [10.0, 40.0]);
    let mut ring = WorldFarRing::new(200.0);
    ring.overhang = 5.0;
    let (mut app, world, origin) = world_app(root.path(), &written, ring, 0.0);
    settle_until(&mut app, |app| loaded(app, world).1.len() == 3);
    let (near, far) = loaded(&app, world);
    assert_eq!(near, vec![[0, 0]]);
    assert_eq!(
        far,
        vec![[1, 0], [2, 0], [3, 0]],
        "30, 90 and 150 m off: all drawn"
    );

    let count = |app: &mut App, coords: [i32; 2], far: bool| {
        let loaded = app.world().get::<AshlarLoadedChunks>(world).unwrap();
        let chunk = if far { &loaded.far } else { &loaded.active }[&coords];
        let roots: Vec<Entity> = app.world().get::<Children>(chunk).unwrap().iter().collect();
        roots
            .into_iter()
            .map(|root| pieces_under(app, root).len())
            .sum::<usize>()
    };
    let far_counts: Vec<(i32, usize)> = (1..=3)
        .map(|cx| (cx, count(&mut app, [cx, 0], true)))
        .collect();

    for (cx, far_pieces) in far_counts {
        // Stand in the middle of the chunk until its near self is in and its
        // far self is gone.
        app.world_mut()
            .entity_mut(origin)
            .insert(Transform::from_xyz(
                60.0 * f32::from(u8::try_from(cx).unwrap()),
                5.0,
                0.0,
            ));
        settle_until(&mut app, |app| {
            let (near, far) = loaded(app, world);
            near.contains(&[cx, 0]) && !far.contains(&[cx, 0])
        });
        let near_pieces = count(&mut app, [cx, 0], false);
        assert!(
            far_pieces < near_pieces,
            "chunk [{cx}, 0]: {far_pieces} pieces far, {near_pieces} near"
        );
    }
}
