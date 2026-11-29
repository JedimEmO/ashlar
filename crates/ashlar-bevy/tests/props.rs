//! The unified game path for cooked props, headless: a cooked `.ashlar` file
//! written by `Prop::write_cooked` and a `.materials.ron` library loaded
//! through the asset server, spawned by `AshlarPlugin` via `AshlarBuilding`
//! with every level in its band, meshes shared as labelled sub-assets, vertex
//! colours and named attributes uploaded, shadows off where a level says so,
//! root colliders attached, and the last level drawn as an impostor quad.
#![allow(
    clippy::float_cmp,
    reason = "bands the plugin computes from the same literals"
)]
use std::{collections::BTreeMap, path::Path};

use ashlar::{
    CookedBuilding, FaceSource, MaterialDefinition, MaterialLibrary, Surface, TriangleMesh,
    VertexData, WELD_TOLERANCE,
    impostor::ImpostorLayout,
    prop::{ImpostorRef, Prop, PropCollider, PropLevel, PropPiece},
};
use ashlar_bevy::impostor::{IMPOSTOR_CUTOFF, ImpostorMaterial};
use ashlar_bevy::{
    ATTRIBUTE_ASHLAR_FRAME, ATTRIBUTE_ASHLAR_SURFACE,
    baked::{
        AshlarBuilding, AshlarBuildingSpawned, AshlarCache, AshlarColliders, AshlarFailed,
        AshlarImpostor, AshlarPiece, AshlarPlugin, AshlarSpawnBeyond, AshlarSpawned,
        BakedBuildingAsset, FarLevels, level_range, mesh_label,
    },
};
use bevy::math::DVec3;
use bevy::{
    asset::AssetPlugin, camera::visibility::VisibilityRange, light::NotShadowCaster,
    mesh::VertexAttributeValues, prelude::*,
};
use tempfile::TempDir;

/// A unit quad lifted by `height`, with a colour and a wind pivot per vertex.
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
    let n = mesh.positions.len();
    mesh.colors = Some(vec![[0.25, 0.5, 0.75, 1.0]; n]);
    mesh.attributes
        .insert("pivot".into(), VertexData::F32x3(vec![[0.0, 0.0, 0.0]; n]));
    mesh.attributes
        .insert("ashlar:wind_weight".into(), VertexData::F32(vec![1.0; n]));
    mesh.attributes.insert(
        "ashlar:ao_sky".into(),
        VertexData::F32x2(vec![[0.5, 0.25]; n]),
    );
    mesh
}

fn piece(height: f64, material: &str) -> PropPiece {
    PropPiece {
        mesh: quad(height),
        material: material.into(),
    }
}

/// Four levels: bark and leaves to 20 m; the same bark alone to 50 m, which
/// extends the bark's band rather than spawning a twin; a coarser quad without
/// shadows to 100 m; and an impostor beyond, drawn as one quad.
fn tree() -> Prop {
    Prop::new(
        "test:tree",
        vec![
            PropLevel {
                until: Some(20.0),
                pieces: vec![piece(0.0, "test:bark"), piece(1.0, "test:leaf")],
                ..PropLevel::default()
            },
            PropLevel {
                until: Some(50.0),
                pieces: vec![piece(0.0, "test:bark")],
                ..PropLevel::default()
            },
            PropLevel {
                until: Some(100.0),
                cast_shadows: false,
                pieces: vec![piece(2.0, "test:bark")],
                impostor: None,
            },
            PropLevel {
                until: None,
                cast_shadows: false,
                pieces: Vec::new(),
                impostor: Some(ImpostorRef {
                    albedo: "impostors/tree/albedo.ktx2".into(),
                    normal_depth: "impostors/tree/normal-depth.ktx2".into(),
                    layout: layout(),
                }),
            },
        ],
        vec![PropCollider::Cylinder {
            base: DVec3::ZERO,
            height: 2.0,
            radius: 0.25,
        }],
    )
}

fn layout() -> ImpostorLayout {
    ImpostorLayout {
        frames: 8,
        frame_px: 64,
        radius: 2.0,
        centre: [0.5, 1.5, 0.0],
        hemispherical: true,
    }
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
            ("test:bark".to_owned(), plain([0.3, 0.2, 0.1])),
            ("test:leaf".to_owned(), plain([0.2, 0.6, 0.2])),
        ]),
    }
}

fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    std::fs::write(path, bytes).expect("a file");
}

fn cooked_tree_bytes(prop: &Prop) -> Vec<u8> {
    prop.write_cooked(&ashlar_content::mikktspace_tangents)
        .expect("cooks")
}

fn fixture() -> TempDir {
    let root = TempDir::new().expect("a temp dir");
    write(
        root.path(),
        "props/tree.ashlar",
        &cooked_tree_bytes(&tree()),
    );
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).expect("serialises").as_bytes(),
    );
    root
}

fn app(root: &Path) -> App {
    app_drawing(root, FarLevels::Impostor)
}

fn app_drawing(root: &Path, far_levels: FarLevels) -> App {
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
    .add_plugins(AshlarPlugin {
        far_levels,
        ..AshlarPlugin::default()
    });
    app
}

fn spawn(app: &mut App, prop: &str, library: &str) -> Entity {
    let server = app.world().resource::<AssetServer>().clone();
    app.world_mut()
        .spawn(AshlarBuilding {
            building: server.load(prop.to_owned()),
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
    panic!("the props never finished spawning");
}

fn spawned(app: &mut App) -> Entity {
    let one = spawn(app, "props/tree.ashlar", "materials/library.materials.ron");
    settle(app, &[one]);
    assert!(
        !app.world().entity(one).contains::<AshlarFailed>(),
        "{:?}",
        app.world().entity(one).get::<AshlarFailed>()
    );
    one
}

/// Every piece child of `root`: its piece, band, mesh and whether it casts
/// shadows.
fn children(
    app: &mut App,
    root: Entity,
) -> Vec<(AshlarPiece, Option<VisibilityRange>, Handle<Mesh>, bool)> {
    let world = app.world_mut();
    let mut query = world.query::<(
        &AshlarPiece,
        Option<&VisibilityRange>,
        &Mesh3d,
        Has<NotShadowCaster>,
        &ChildOf,
    )>();
    let mut children: Vec<_> = query
        .iter(world)
        .filter(|(.., parent)| parent.parent() == root)
        .map(|(piece, range, mesh, shadowless, _)| {
            (piece.clone(), range.cloned(), mesh.0.clone(), !shadowless)
        })
        .collect();
    children.sort_by(|a, b| (a.0.level, &a.0.label).cmp(&(b.0.level, &b.0.label)));
    children
}

#[test]
fn a_cooked_prop_spawns_every_level_in_its_band() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawned(&mut app);

    let children = children(&mut app, one);
    let pieces: Vec<_> = children
        .iter()
        .map(|(piece, ..)| (piece.level, piece.label.as_str()))
        .collect();
    assert_eq!(
        pieces,
        vec![
            (0, "piece0/test:bark"),
            (0, "piece1/test:leaf"),
            (2, "piece0/test:bark"),
        ],
        "the bark runs on through level one, and the impostor level spawns no mesh piece"
    );

    let range = |index: usize| children[index].1.clone().expect("every piece has a band");
    // The bark draws from the camera to level one's end, crossfading a tenth.
    assert_eq!(range(0).start_margin, 0.0..0.0);
    assert_eq!(range(0).end_margin, 50.0..55.0);
    // The leaves end with level zero.
    assert_eq!(range(1).end_margin, 20.0..22.0);
    // The coarse bark fades in where the bark fades out and ends before the
    // impostor.
    assert_eq!(range(2).start_margin, 50.0..55.0);
    assert_eq!(range(2).end_margin, 100.0..110.0);

    let casts: Vec<bool> = children.iter().map(|(.., casts)| *casts).collect();
    assert_eq!(casts, vec![true, true, false], "level two casts no shadow");

    let cooked = CookedBuilding::read(&cooked_tree_bytes(&tree())).expect("reads");
    assert_eq!(
        range(1).end_margin,
        level_range(&cooked.levels, 0, 0.1)
            .expect("a band")
            .end_margin
    );

    let world = app.world();
    let colliders = world
        .entity(one)
        .get::<AshlarColliders>()
        .expect("colliders");
    assert_eq!(colliders.root.len(), 1);
    assert!(matches!(
        colliders.root[0],
        PropCollider::Cylinder {
            height: 2.0,
            radius: 0.25,
            ..
        }
    ));

    let world = app.world();
    assert_eq!(world.resource::<Messages<AshlarBuildingSpawned>>().len(), 1);
    assert_eq!(
        world.resource::<AshlarCache>().materials(),
        2,
        "two keys, two materials"
    );
}

/// Every impostor child of `root`: its level, band, mesh, material and
/// whether it casts shadows.
fn impostors(
    app: &mut App,
    root: Entity,
) -> Vec<(
    AshlarImpostor,
    Option<VisibilityRange>,
    Handle<Mesh>,
    Handle<ImpostorMaterial>,
    bool,
)> {
    let world = app.world_mut();
    let mut query = world.query::<(
        &AshlarImpostor,
        Option<&VisibilityRange>,
        &Mesh3d,
        &MeshMaterial3d<ImpostorMaterial>,
        Has<NotShadowCaster>,
        &ChildOf,
    )>();
    query
        .iter(world)
        .filter(|(.., parent)| parent.parent() == root)
        .map(|(impostor, range, mesh, material, shadowless, _)| {
            (
                *impostor,
                range.cloned(),
                mesh.0.clone(),
                material.0.clone(),
                !shadowless,
            )
        })
        .collect()
}

#[test]
fn the_impostor_level_is_one_quad_past_the_last_band() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawned(&mut app);
    let two = spawned(&mut app);

    let first = impostors(&mut app, one);
    assert_eq!(first.len(), 1, "one quad for the impostor level");
    let (impostor, range, mesh, material, casts) = first[0].clone();
    assert_eq!(impostor.level, 3);
    let range = range.expect("the impostor has a band");
    assert_eq!(
        range.start_margin,
        100.0..110.0,
        "where the coarse bark fades out"
    );
    assert_eq!(
        range.end_margin,
        f32::MAX..f32::MAX,
        "and on to any distance"
    );
    assert!(!casts, "an impostor casts no shadow");

    let meshes = app.world().resource::<Assets<Mesh>>();
    let quad = meshes.get(&mesh).expect("the quad is an asset");
    assert_eq!(quad.count_vertices(), 4);
    let materials = app.world().resource::<Assets<ImpostorMaterial>>();
    let drawn = materials.get(&material).expect("the material is an asset");
    let layout = layout();
    assert_eq!(drawn.extension.uniform.sphere.w, layout.radius);
    assert_eq!(drawn.extension.uniform.grid.x, 8.0);
    assert_eq!(drawn.base.alpha_mode, AlphaMode::Mask(IMPOSTOR_CUTOFF));
    let server = app.world().resource::<AssetServer>();
    assert_eq!(
        server
            .get_path(drawn.extension.albedo.id())
            .map(|p| p.to_string()),
        Some("impostors/tree/albedo.ktx2".to_owned())
    );
    assert_eq!(
        server
            .get_path(drawn.extension.normal_depth.id())
            .map(|p| p.to_string()),
        Some("impostors/tree/normal-depth.ktx2".to_owned())
    );

    // A second copy draws the same quad in the same material.
    let second = impostors(&mut app, two);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].2, mesh);
    assert_eq!(second[0].3, material);
    assert_eq!(app.world().resource::<Assets<ImpostorMaterial>>().len(), 1);
}

#[test]
fn every_copy_shares_the_meshes_and_materials() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawned(&mut app);
    let materials = app.world().resource::<Assets<StandardMaterial>>().len();
    let two = spawned(&mut app);

    let first = children(&mut app, one);
    let second = children(&mut app, two);
    assert_eq!(first.len(), second.len());
    for (a, b) in first.iter().zip(&second) {
        assert_eq!(a.2, b.2, "{:?} shares its mesh", a.0);
    }
    assert_eq!(
        app.world().resource::<Assets<StandardMaterial>>().len(),
        materials,
        "the second copy creates no material"
    );
    // Three distinct cooked sub-meshes (level one's bark reuses level zero's)
    // plus the impostor's quad.
    assert_eq!(app.world().resource::<Assets<Mesh>>().len(), 4);

    let server = app.world().resource::<AssetServer>().clone();
    let labelled: Handle<Mesh> = server.load(format!("props/tree.ashlar#{}", mesh_label(1)));
    assert_eq!(
        labelled.id(),
        first[1].2.id(),
        "a piece is its labelled sub-asset"
    );

    let asset_id = app
        .world()
        .get::<AshlarBuilding>(one)
        .expect("a building")
        .building
        .id();
    let assets = app.world().resource::<Assets<BakedBuildingAsset>>();
    let asset = assets.get(asset_id).expect("loaded");
    assert_eq!(asset.mesh_handles().len(), 3);
    assert_eq!(
        asset.cooked().levels[1].groups[0].batches[0].mesh,
        asset.cooked().levels[0].groups[0].batches[0].mesh,
        "an unchanged piece is one mesh record"
    );
    assert_eq!(asset.cooked().root_colliders.len(), 1);
}

#[test]
fn cooked_prop_uploads_compact_32b_surface_channels_and_preserves_container_streams() {
    let cooked = CookedBuilding::read(&cooked_tree_bytes(&tree())).expect("reads");
    assert!(
        cooked.meshes[0]
            .colors
            .as_ref()
            .expect("container colours")
            .iter()
            .all(|c| (c[0] - 0.25).abs() < 0.01 && (c[1] - 0.5).abs() < 0.01)
    );
    assert!(cooked.meshes[0].attributes.contains_key("pivot"));

    let root = fixture();
    let mut app = app(root.path());
    let one = spawned(&mut app);
    let handle = children(&mut app, one)[0].2.clone();
    let meshes = app.world().resource::<Assets<Mesh>>();
    let mesh = meshes.get(&handle).expect("uploaded");
    assert_eq!(
        mesh.get_vertex_size(),
        32,
        "cooked props share the exact same 32-byte GPU vertex layout as buildings"
    );
    assert!(mesh.attribute(ATTRIBUTE_ASHLAR_FRAME).is_some());
    let Some(VertexAttributeValues::Unorm8x4(surfaces)) = mesh.attribute(ATTRIBUTE_ASHLAR_SURFACE)
    else {
        panic!("cooked prop carries packed surface word");
    };
    assert_eq!(surfaces.len(), mesh.count_vertices());
    for s in surfaces {
        assert!((i16::from(s[0]) - 128).abs() <= 1, "local_ao ~ 0.5: {s:?}");
        assert!((i16::from(s[1]) - 64).abs() <= 1, "sky_vis ~ 0.25: {s:?}");
        assert_eq!(s[3] >> 2, 63, "6-bit wind_weight = 1.0 packed into flags");
    }
}

#[test]
fn a_missing_material_or_a_bad_file_fails_the_prop() {
    let root = fixture();
    let mut unknown = tree();
    unknown.levels[0].pieces[1].material = "test:nowhere".into();
    write(
        root.path(),
        "props/unknown.ashlar",
        &cooked_tree_bytes(&unknown),
    );
    write(root.path(), "props/bad.ashlar", b"not a cooked prop");
    let mut app = app(root.path());
    let unknown = spawn(
        &mut app,
        "props/unknown.ashlar",
        "materials/library.materials.ron",
    );
    let bad = spawn(
        &mut app,
        "props/bad.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[unknown, bad]);
    let failed = app
        .world()
        .entity(unknown)
        .get::<AshlarFailed>()
        .expect("failed");
    assert!(failed.0.contains("test:nowhere"), "{}", failed.0);
    let failed = app
        .world()
        .entity(bad)
        .get::<AshlarFailed>()
        .expect("failed");
    assert!(failed.0.contains("building"), "{}", failed.0);
    assert!(app.world().entity(bad).get::<Children>().is_none());
}

#[test]
fn a_changed_prop_is_spawned_again() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawned(&mut app);
    assert_eq!(children(&mut app, one).len(), 3);
    let id = app
        .world()
        .get::<AshlarBuilding>(one)
        .expect("a building")
        .building
        .id();
    {
        let mut assets = app.world_mut().resource_mut::<Assets<BakedBuildingAsset>>();
        let mut asset = assets.get_mut(id).expect("loaded");
        let cooked = asset.cooked_mut();
        cooked.levels.truncate(1);
        cooked.levels[0].until = None;
    }
    app.update();
    settle(&mut app, &[one]);
    let children = children(&mut app, one);
    assert_eq!(children.len(), 2, "one level, two pieces");
    assert!(
        children.iter().all(|(_, range, ..)| range.is_none()),
        "a single level draws at every distance"
    );
    assert!(
        impostors(&mut app, one).is_empty(),
        "the truncated prop despawned its old impostor child"
    );
}

#[test]
fn without_impostors_the_last_mesh_level_draws_to_every_distance() {
    let root = fixture();
    let mut drawn = app(root.path());
    let with = spawned(&mut drawn);
    let mut app = app_drawing(root.path(), FarLevels::LastMeshLevel);
    let one = spawned(&mut app);

    // No impostor entity, quad, material or atlas.
    assert!(impostors(&mut app, one).is_empty());
    let world = app.world_mut();
    assert_eq!(world.query::<&AshlarImpostor>().iter(world).count(), 0);
    assert_eq!(world.resource::<Assets<ImpostorMaterial>>().len(), 0);
    assert_eq!(world.resource::<AshlarCache>().impostors(), 0);
    let server = world.resource::<AssetServer>();
    for atlas in [
        "impostors/tree/albedo.ktx2",
        "impostors/tree/normal-depth.ktx2",
    ] {
        assert!(server.get_path_ids(atlas).is_empty(), "{atlas} was loaded");
    }

    // The same pieces, and every band the same but the coarse bark's end.
    let without = children(&mut app, one);
    let cooked = children(&mut drawn, with);
    assert_eq!(without.len(), cooked.len());
    for (index, (a, b)) in without.iter().zip(&cooked).enumerate() {
        assert_eq!(a.0.label, b.0.label);
        assert_eq!(a.0.level, b.0.level);
        let band = |range: &Option<VisibilityRange>| range.clone().expect("every piece has a band");
        let (a, b) = (band(&a.1), band(&b.1));
        assert_eq!(a.start_margin, b.start_margin);
        if index == 2 {
            assert_eq!(
                b.end_margin,
                100.0..110.0,
                "cooked, it ends at the impostor"
            );
            assert_eq!(a.end_margin, f32::MAX..f32::MAX, "no far cutoff");
        } else {
            assert_eq!(a.end_margin, b.end_margin);
        }
    }
}

#[test]
fn a_far_root_without_impostors_spawns_the_last_mesh_level() {
    let root = fixture();
    let far = |far_levels| {
        let mut app = app_drawing(root.path(), far_levels);
        let server = app.world().resource::<AssetServer>().clone();
        let one = app
            .world_mut()
            .spawn((
                AshlarBuilding {
                    building: server.load("props/tree.ashlar"),
                    materials: server.load("materials/library.materials.ron"),
                },
                AshlarSpawnBeyond(500.0),
            ))
            .id();
        settle(&mut app, &[one]);
        let pieces: Vec<usize> = children(&mut app, one)
            .iter()
            .map(|(piece, ..)| piece.level)
            .collect();
        (pieces, impostors(&mut app, one).len())
    };
    // As a far ring spawns it: past 500 m only the impostor, or in its place
    // the coarse bark.
    assert_eq!(far(FarLevels::Impostor), (Vec::new(), 1));
    assert_eq!(far(FarLevels::LastMeshLevel), (vec![2], 0));
}
