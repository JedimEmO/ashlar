//! The game path for baked props, headless: a `.ashprop` file and a
//! `.materials.ron` library loaded through the asset server, spawned by
//! `AshlarPlugin` with every level in its band, meshes shared as labelled
//! sub-assets, vertex data uploaded, shadows off where a level says so, and
//! the last level drawn as an impostor quad. No render device and no feature.
#![allow(
    clippy::float_cmp,
    reason = "bands the plugin computes from the same literals"
)]
use std::{collections::BTreeMap, path::Path};

use ashlar::{
    FaceSource, MaterialDefinition, MaterialLibrary, Surface, TriangleMesh, VertexData,
    WELD_TOLERANCE,
    impostor::ImpostorLayout,
    prop::{ImpostorRef, Prop, PropCollider, PropLevel, PropPiece},
};
use ashlar_bevy::baked::{AshlarCache, AshlarFailed, AshlarPlugin, AshlarSpawned};
use ashlar_bevy::impostor::{IMPOSTOR_CUTOFF, ImpostorMaterial};
use ashlar_bevy::prop::{
    AshlarProp, AshlarPropImpostor, AshlarPropPiece, AshlarPropSpawned, PropAsset, piece_label,
    prop_level_range,
};
use bevy::math::DVec3;
use bevy::{
    asset::AssetPlugin,
    camera::visibility::VisibilityRange,
    light::NotShadowCaster,
    mesh::{VertexAttributeValues, VertexFormat},
    prelude::*,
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

fn fixture() -> TempDir {
    let root = TempDir::new().expect("a temp dir");
    write(
        root.path(),
        "props/tree.ashprop",
        &tree().write().expect("writes"),
    );
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).expect("serialises").as_bytes(),
    );
    root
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

fn spawn(app: &mut App, prop: &str, library: &str) -> Entity {
    let server = app.world().resource::<AssetServer>().clone();
    app.world_mut()
        .spawn(AshlarProp {
            prop: server.load(prop.to_owned()),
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
    let one = spawn(app, "props/tree.ashprop", "materials/library.materials.ron");
    settle(app, &[one]);
    assert!(
        !app.world().entity(one).contains::<AshlarFailed>(),
        "{:?}",
        app.world().entity(one).get::<AshlarFailed>()
    );
    one
}

/// Every child of `root`: its piece, band, mesh and whether it casts shadows.
fn children(
    app: &mut App,
    root: Entity,
) -> Vec<(AshlarPropPiece, Option<VisibilityRange>, Handle<Mesh>, bool)> {
    let world = app.world_mut();
    let mut query = world.query::<(
        &AshlarPropPiece,
        Option<&VisibilityRange>,
        &Mesh3d,
        Has<NotShadowCaster>,
        &ChildOf,
    )>();
    let mut children: Vec<_> = query
        .iter(world)
        .filter(|(.., parent)| parent.parent() == root)
        .map(|(piece, range, mesh, shadowless, _)| {
            (*piece, range.cloned(), mesh.0.clone(), !shadowless)
        })
        .collect();
    children.sort_by_key(|(piece, ..)| (piece.level, piece.piece));
    children
}

#[test]
fn a_prop_spawns_every_level_in_its_band() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawned(&mut app);

    let children = children(&mut app, one);
    let pieces: Vec<_> = children
        .iter()
        .map(|(piece, ..)| (piece.level, piece.piece))
        .collect();
    assert_eq!(
        pieces,
        vec![(0, 0), (0, 1), (2, 0)],
        "the bark runs on through level one, and the impostor level spawns no piece"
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

    // The bands are the public rule's.
    let prop = tree();
    assert_eq!(
        range(1).end_margin,
        prop_level_range(&prop, 0, 0.1).expect("a band").end_margin
    );

    let world = app.world();
    assert_eq!(world.resource::<Messages<AshlarPropSpawned>>().len(), 1);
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
    AshlarPropImpostor,
    Option<VisibilityRange>,
    Handle<Mesh>,
    Handle<ImpostorMaterial>,
    bool,
)> {
    let world = app.world_mut();
    let mut query = world.query::<(
        &AshlarPropImpostor,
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

    // The quad bounds the atlas's sphere, and the material carries the layout.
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
    // Three distinct meshes, level one's bark being level zero's, and the
    // impostor's quad.
    assert_eq!(app.world().resource::<Assets<Mesh>>().len(), 4);

    let server = app.world().resource::<AssetServer>().clone();
    let labelled: Handle<Mesh> = server.load(format!("props/tree.ashprop#{}", piece_label(0, 1)));
    assert_eq!(
        labelled.id(),
        first[1].2.id(),
        "a piece is its labelled sub-asset"
    );

    let asset_id = app
        .world()
        .get::<AshlarProp>(one)
        .expect("a prop")
        .prop
        .id();
    let props = app.world().resource::<Assets<PropAsset>>();
    let asset = props.get(asset_id).expect("loaded");
    assert_eq!(
        asset.meshes[1][0], asset.meshes[0][0],
        "an unchanged piece is one mesh"
    );
    assert!(
        asset.meshes[3].is_empty(),
        "an impostor level uploads nothing"
    );
    assert_eq!(asset.prop.colliders.len(), 1);
}

#[test]
fn colours_and_named_attributes_reach_the_mesh() {
    let root = fixture();
    let mut app = app(root.path());
    let one = spawned(&mut app);
    let handle = children(&mut app, one)[0].2.clone();
    let meshes = app.world().resource::<Assets<Mesh>>();
    let mesh = meshes.get(&handle).expect("uploaded");
    let Some(VertexAttributeValues::Float32x4(colours)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
    else {
        panic!("colours are the vertex colour");
    };
    assert!(colours.iter().all(|c| *c == [0.25, 0.5, 0.75, 1.0]));
    let pivot = ashlar_bevy::attribute("pivot", VertexFormat::Float32x3);
    let Some(VertexAttributeValues::Float32x3(pivots)) = mesh.attribute(pivot) else {
        panic!("the pivot is uploaded under its name");
    };
    assert_eq!(pivots.len(), mesh.count_vertices());
    assert!(mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_some());
}

#[test]
fn a_missing_material_or_a_bad_file_fails_the_prop() {
    let root = fixture();
    let mut unknown = tree();
    unknown.levels[0].pieces[1].material = "test:nowhere".into();
    write(
        root.path(),
        "props/unknown.ashprop",
        &unknown.write().expect("writes"),
    );
    write(root.path(), "props/bad.ashprop", b"not a prop");
    let mut app = app(root.path());
    let unknown = spawn(
        &mut app,
        "props/unknown.ashprop",
        "materials/library.materials.ron",
    );
    let bad = spawn(
        &mut app,
        "props/bad.ashprop",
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
    assert!(failed.0.contains("prop"), "{}", failed.0);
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
        .get::<AshlarProp>(one)
        .expect("a prop")
        .prop
        .id();
    {
        let mut props = app.world_mut().resource_mut::<Assets<PropAsset>>();
        let mut asset = props.get_mut(id).expect("loaded");
        asset.prop.levels.truncate(1);
        asset.prop.levels[0].until = None;
        asset.meshes.truncate(1);
    }
    app.update();
    settle(&mut app, &[one]);
    let children = children(&mut app, one);
    assert_eq!(children.len(), 2, "one level, two pieces");
    assert!(
        children.iter().all(|(_, range, ..)| range.is_none()),
        "a single level draws at every distance"
    );
}
