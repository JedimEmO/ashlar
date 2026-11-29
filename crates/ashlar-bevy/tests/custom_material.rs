//! A game's own material on cooked pieces: a provider resource asked once per
//! binding, pieces and shards drawn in what it answers, and ashlar's material
//! where it answers nothing. Spawned headless through the game path.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, and a failure is the test failing"
)]
mod common;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, OnceLock},
};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, ConvexSolid, CookedBuilding, Element,
    ElementMesh, FaceSource, Fracture, Geometry, Instance, MaterialDefinition, MaterialLibrary,
    Part, Pose, Side, Surface, TriangleMesh, ZoneId,
    fracture::{ElementFracture, Shard},
    glam::DVec3,
};
use ashlar_bevy::{
    ATTRIBUTE_ASHLAR_FRAME, ATTRIBUTE_ASHLAR_SURFACE, AshlarCustomSurface, AshlarPieceMaterials,
    CookedVertex, MaterialHandle, PieceMaterialRequest, VertexColor,
    anti_tiling::AntiTilingMaterial,
    baked::{
        AshlarBounds, AshlarBuilding, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarReady,
        AshlarSpawned,
    },
    fracture::{AshlarBreak, AshlarShard},
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{
    asset::{AssetPlugin, LoadState},
    ecs::entity_disabling::Disabled,
    mesh::MeshTag,
    prelude::*,
    render::render_resource::AsBindGroup,
};
use common::write;
use tempfile::TempDir;

/// A game's material: one colour, Bevy's default shaders.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct TestMaterial {
    #[uniform(0)]
    color: LinearRgba,
}

impl Material for TestMaterial {}

const SIDE: f64 = 0.9;
const CUT: f64 = 0.45;

fn building() -> Building {
    Building::builder("fixture:yard")
        .part(
            Part::builder("fixture:crate")
                .element(
                    Element::new("body", Geometry::cuboid([SIDE; 3]), "crate")
                        .collision(Collision::Bounds)
                        .fracture(Fracture::new(11, 2, "splinters")),
                )
                .build()
                .unwrap(),
        )
        .part(
            Part::builder("fixture:plinth")
                .element(Element::new(
                    "stone",
                    Geometry::cuboid([1.0, 0.3, 1.0]),
                    "stone",
                ))
                .build()
                .unwrap(),
        )
        .material("crate", "test:oak")
        .material("splinters", "test:pale-oak")
        .material("stone", "test:plaster")
        .instance(Instance::new("crate-1", "fixture:crate"))
        .instance(Instance::new("crate-2", "fixture:crate").placed(Pose::at([2.0, 0.0, 0.5])))
        .instance(Instance::new("plinth", "fixture:plinth").placed(Pose::at([0.0, 0.0, 3.0])))
        .build()
        .unwrap()
}

/// A closed box from `min` to `max`, wound outward.
fn cuboid_mesh(min: DVec3, max: DVec3) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let c = |x: f64, y: f64, z: f64| {
        DVec3::new(
            if x > 0.5 { max.x } else { min.x },
            if y > 0.5 { max.y } else { min.y },
            if z > 0.5 { max.z } else { min.z },
        )
    };
    let quads = [
        (
            [c(0., 0., 1.), c(1., 0., 1.), c(1., 1., 1.), c(0., 1., 1.)],
            DVec3::Z,
        ),
        (
            [c(1., 0., 0.), c(0., 0., 0.), c(0., 1., 0.), c(1., 1., 0.)],
            -DVec3::Z,
        ),
        (
            [c(1., 0., 1.), c(1., 0., 0.), c(1., 1., 0.), c(1., 1., 1.)],
            DVec3::X,
        ),
        (
            [c(0., 0., 0.), c(0., 0., 1.), c(0., 1., 1.), c(0., 1., 0.)],
            -DVec3::X,
        ),
        (
            [c(0., 1., 1.), c(1., 1., 1.), c(1., 1., 0.), c(0., 1., 0.)],
            DVec3::Y,
        ),
        (
            [c(0., 0., 0.), c(1., 0., 0.), c(1., 0., 1.), c(0., 0., 1.)],
            -DVec3::Y,
        ),
    ];
    for (corners, normal) in quads {
        for face in [[0, 1, 2], [0, 2, 3]] {
            let points = face.map(|k| corners[k]);
            mesh.push_triangle(
                points,
                [normal; 3],
                points.map(|p| [p.y, p.z]),
                FaceSource::BODY,
            );
        }
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

fn element_mesh(slot: &str, is_cut: bool, mesh: TriangleMesh) -> ElementMesh {
    ElementMesh {
        id: "body".into(),
        material_slot: slot.into(),
        is_cut,
        side: Side::Exterior,
        zone: ZoneId::Exterior,
        mesh,
    }
}

fn shard(x0: f64, x1: f64) -> Shard {
    let (min, max) = (DVec3::new(x0, 0.0, 0.0), DVec3::new(x1, SIDE, SIDE));
    let cut = cuboid_mesh(
        DVec3::new(CUT - 0.001, 0.0, 0.0),
        DVec3::new(CUT + 0.001, SIDE, SIDE),
    );
    Shard {
        meshes: vec![
            element_mesh("crate", false, cuboid_mesh(min, max)),
            element_mesh("splinters", true, cut),
        ],
        hull: ConvexSolid::from_bounds(min, max),
        centroid: (min + max) * 0.5,
        volume: (x1 - x0) * SIDE * SIDE,
    }
}

/// One level, and two shards for the crate.
fn bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let meshed = mesh_building(&building(), &ManifoldMesher::default()).unwrap();
        BakedBuilding::new(
            meshed.building.clone(),
            vec![BakedLevel {
                until: None,
                parts: meshed.parts.clone(),
                groups: Vec::new(),
            }],
            meshed.part_colliders.clone(),
            meshed.part_portals.clone(),
        )
        .with_fractures(BTreeMap::from([(
            "fixture:crate".to_owned(),
            vec![ElementFracture {
                element: "body".into(),
                shards: vec![shard(0.0, CUT), shard(CUT, SIDE)],
            }],
        )]))
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .unwrap()
    })
}

fn plain(color: [f32; 3]) -> MaterialDefinition {
    MaterialDefinition {
        base_color: color,
        surface: Surface::Plain,
        ..MaterialDefinition::default()
    }
}

/// Oak names a base colour and a normal map on disk; the others are plain.
fn library() -> MaterialLibrary {
    MaterialLibrary {
        materials: BTreeMap::from([
            (
                "test:oak".to_owned(),
                MaterialDefinition {
                    surface: Surface::Files {
                        base_color: Some(OAK_ALBEDO.to_owned()),
                        normal: Some(OAK_NORMAL.to_owned()),
                        orm: None,
                        height: None,
                        emissive: None,
                        baked_from: None,
                    },
                    ..plain([0.5, 0.35, 0.2])
                },
            ),
            (
                "test:pale-oak".to_owned(),
                MaterialDefinition {
                    emissive: [0.2, 0.1, 0.0],
                    roughness: 0.3,
                    metallic: 0.6,
                    ..plain([0.8, 0.65, 0.45])
                },
            ),
            (
                "test:plaster".to_owned(),
                MaterialDefinition {
                    double_sided: true,
                    alpha: ashlar::Alpha::Mask { cutoff: 0.4 },
                    ..plain([0.8, 0.8, 0.75])
                },
            ),
        ]),
    }
}

/// Written to disk as a real PNG.
const OAK_ALBEDO: &str = "materials/oak_albedo.png";
/// Named by the library and never written, so it fails to load.
const OAK_NORMAL: &str = "materials/oak_normal.png";

fn png() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 2, image::Rgba([180, 120, 60, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

/// Every material key a provider was asked about, in order.
type Calls = Arc<Mutex<Vec<String>>>;

/// A provider that draws every binding but `skip` in a [`TestMaterial`], and
/// loads the base colour map when `albedo` is set.
fn provider(calls: &Calls, skip: Option<&'static str>, albedo: bool) -> AshlarPieceMaterials {
    let calls = calls.clone();
    // The maps asked for, held as a material holding them would.
    let maps: Mutex<Vec<Handle<Image>>> = Mutex::default();
    AshlarPieceMaterials::from_fn(move |request| {
        calls.lock().unwrap().push(request.binding.material.clone());
        if skip == Some(request.binding.material.as_str()) {
            return None;
        }
        // The constants and the predicate touch no asset.
        let _ = (
            request.needs_ashlar_shader(),
            request.base_color(),
            request.alpha_mode(),
            request.roughness(),
            request.metallic(),
            request.emissive(),
            request.double_sided(),
            request.cull_mode(),
            request.uv_transform(),
            request.flips_normal_y(),
        );
        if albedo {
            maps.lock().unwrap().extend(request.base_color_map());
        }
        let [r, g, b] = request.definition.base_color;
        Some(request.add(TestMaterial {
            color: LinearRgba::rgb(r, g, b),
        }))
    })
}

struct Fixture {
    app: App,
    roots: Vec<Entity>,
    _files: TempDir,
}

/// Two cooked files of one building, one root each, dressed in one library.
fn spawned(provider: Option<AshlarPieceMaterials>, vertex: CookedVertex) -> Fixture {
    let mut fixture = started(provider, vertex);
    common::settle(&mut fixture.app, &fixture.roots);
    for &root in &fixture.roots {
        let entity = fixture.app.world().entity(root);
        assert!(
            entity.contains::<AshlarSpawned>(),
            "{:?}",
            entity.get::<AshlarFailed>()
        );
    }
    // A material added through the server arrives on a following frame, and
    // the tags are written after transforms propagate.
    for _ in 0..3 {
        fixture.app.update();
    }
    fixture
}

/// [`spawned`] before the first frame.
fn started(provider: Option<AshlarPieceMaterials>, vertex: CookedVertex) -> Fixture {
    let files = TempDir::new().unwrap();
    write(files.path(), OAK_ALBEDO, &png());
    for key in ["buildings/yard.ashlar", "buildings/yard-copy.ashlar"] {
        write(files.path(), key, bytes());
    }
    write(
        files.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: files.path().to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .init_asset::<TestMaterial>()
    .register_asset_loader(bevy::image::ImageLoader::new(
        bevy::image::CompressedImageFormats::NONE,
    ))
    .add_plugins(AshlarPlugin {
        vertex,
        ..AshlarPlugin::default()
    });
    if let Some(provider) = provider {
        app.insert_resource(provider);
    }
    let server = app.world().resource::<AssetServer>().clone();
    let roots = ["buildings/yard.ashlar", "buildings/yard-copy.ashlar"]
        .map(|key| {
            app.world_mut()
                .spawn((
                    AshlarBuilding {
                        building: server.load(key),
                        materials: server.load("materials/library.materials.ron"),
                    },
                    Transform::from_xyz(1.0, 0.5, -2.0),
                ))
                .id()
        })
        .to_vec();
    Fixture {
        app,
        roots,
        _files: files,
    }
}

/// What one piece wears.
#[derive(Debug)]
struct Worn {
    piece: AshlarPiece,
    test: Option<Handle<TestMaterial>>,
    ashlar: bool,
    marked: bool,
    tag: Option<u32>,
    shard: bool,
}

impl Fixture {
    fn worn(&mut self) -> Vec<Worn> {
        let world = self.app.world_mut();
        let mut query = world.query_filtered::<(
            &AshlarPiece,
            Option<&MeshMaterial3d<TestMaterial>>,
            Has<MeshMaterial3d<AntiTilingMaterial>>,
            Has<MeshMaterial3d<StandardMaterial>>,
            Has<AshlarCustomSurface>,
            Option<&MeshTag>,
            Option<&ChildOf>,
        ), Allow<Disabled>>();
        let found: Vec<_> = query
            .iter(world)
            .map(|(piece, test, anti_tiled, standard, marked, tag, parent)| {
                (
                    Worn {
                        piece: piece.clone(),
                        test: test.map(|material| material.0.clone()),
                        ashlar: anti_tiled || standard,
                        marked,
                        tag: tag.map(|tag| tag.value),
                        shard: false,
                    },
                    parent.map(ChildOf::parent),
                )
            })
            .collect();
        found
            .into_iter()
            .map(|(mut worn, parent)| {
                worn.shard =
                    parent.is_some_and(|parent| world.get::<AshlarShard>(parent).is_some());
                worn
            })
            .collect()
    }

    fn break_element(&mut self, root: Entity, element: &str) {
        self.app.world_mut().write_message(AshlarBreak {
            building: root,
            element: element.to_owned(),
        });
        self.app.update();
        self.app.update();
    }
}

#[test]
fn every_piece_wears_the_games_material_and_none_wears_ashlars() {
    let calls = Calls::default();
    let mut fixture = spawned(Some(provider(&calls, None, false)), CookedVertex::Compact);
    let worn = fixture.worn();
    assert!(!worn.is_empty());
    for worn in &worn {
        assert!(worn.test.is_some(), "{worn:?}");
        assert!(!worn.ashlar, "{worn:?}");
        assert!(worn.marked, "{worn:?}");
    }
    let store = fixture.app.world().resource::<Assets<TestMaterial>>();
    for worn in &worn {
        assert!(store.contains(worn.test.as_ref().unwrap()), "{worn:?}");
    }
}

#[test]
fn the_provider_is_asked_once_per_binding_across_two_buildings() {
    let calls = Calls::default();
    let mut fixture = spawned(Some(provider(&calls, None, false)), CookedVertex::Compact);
    let mut asked = calls.lock().unwrap().clone();
    asked.sort();
    // The shards' cut face is the third binding, resolved with the building.
    assert_eq!(asked, ["test:oak", "test:pale-oak", "test:plaster"]);
    // Both buildings wear one asset per binding.
    let mut by_binding: BTreeMap<String, BTreeSet<AssetId<TestMaterial>>> = BTreeMap::new();
    for worn in fixture.worn() {
        by_binding
            .entry(worn.piece.binding.material.clone())
            .or_default()
            .insert(worn.test.unwrap().id());
    }
    assert!(
        by_binding.values().all(|ids| ids.len() == 1),
        "{by_binding:?}"
    );
    assert_eq!(
        fixture.app.world().resource::<Assets<TestMaterial>>().len(),
        3,
        "one material per binding, the shards' pale oak among them"
    );
}

#[test]
fn a_provider_that_answers_none_leaves_the_binding_to_ashlar() {
    let calls = Calls::default();
    let mut fixture = spawned(
        Some(provider(&calls, Some("test:plaster"), false)),
        CookedVertex::Compact,
    );
    let worn = fixture.worn();
    let plaster: Vec<&Worn> = worn
        .iter()
        .filter(|worn| worn.piece.binding.material == "test:plaster")
        .collect();
    assert_eq!(plaster.len(), 2, "one plinth in each building");
    for worn in plaster {
        assert!(
            worn.ashlar && worn.test.is_none() && !worn.marked,
            "{worn:?}"
        );
    }
    for worn in worn
        .iter()
        .filter(|worn| worn.piece.binding.material != "test:plaster")
    {
        assert!(worn.test.is_some() && !worn.ashlar, "{worn:?}");
    }
}

#[test]
fn without_a_provider_every_piece_wears_ashlars_material() {
    let mut fixture = spawned(None, CookedVertex::Compact);
    for worn in fixture.worn() {
        assert!(
            worn.ashlar && worn.test.is_none() && !worn.marked,
            "{worn:?}"
        );
    }
}

#[test]
fn a_piece_carries_the_binding_it_was_cooked_with() {
    let mut fixture = spawned(None, CookedVertex::Compact);
    let cooked = CookedBuilding::read(bytes()).unwrap();
    let bound: BTreeSet<String> = cooked
        .pieces(0)
        .map(|piece| piece.binding.material.clone())
        .collect();
    assert_eq!(
        bound,
        BTreeSet::from(["test:oak".to_owned(), "test:plaster".to_owned()])
    );
    for worn in fixture.worn() {
        let expected = if worn.piece.label.starts_with("crate-") {
            "test:oak"
        } else {
            "test:plaster"
        };
        assert_eq!(worn.piece.binding.material, expected, "{:?}", worn.piece);
        assert!(worn.piece.binding.params.is_empty());
    }
}

#[test]
fn a_shard_wears_the_games_material() {
    let calls = Calls::default();
    let mut fixture = spawned(Some(provider(&calls, None, false)), CookedVertex::Compact);
    let root = fixture.roots[0];
    fixture.break_element(root, "crate-1/body");
    let shards: Vec<Worn> = fixture
        .worn()
        .into_iter()
        .filter(|worn| worn.shard)
        .collect();
    let bindings: BTreeSet<&str> = shards
        .iter()
        .map(|worn| worn.piece.binding.material.as_str())
        .collect();
    assert_eq!(bindings, BTreeSet::from(["test:oak", "test:pale-oak"]));
    for worn in &shards {
        assert!(
            worn.test.is_some() && !worn.ashlar && worn.marked,
            "{worn:?}"
        );
    }
    // Nothing new was asked: the shards were resolved with the building.
    assert_eq!(calls.lock().unwrap().len(), 3);
}

#[test]
fn a_piece_in_the_games_material_is_tagged() {
    let calls = Calls::default();
    let mut fixture = spawned(Some(provider(&calls, None, false)), CookedVertex::Compact);
    for worn in fixture.worn() {
        assert!(worn.tag.is_some(), "{worn:?}");
    }
    // The tag is the one ashlar's own material would have had.
    let mut ashlar = spawned(None, CookedVertex::Compact);
    let tags = |worn: Vec<Worn>| -> BTreeMap<String, Option<u32>> {
        worn.into_iter()
            .map(|worn| (worn.piece.label, worn.tag))
            .collect()
    };
    assert_eq!(tags(fixture.worn()), tags(ashlar.worn()));
}

#[test]
fn no_map_is_loaded_until_the_provider_asks_for_one() {
    let loaded = |fixture: &Fixture, key: &'static str| {
        !fixture
            .app
            .world()
            .resource::<AssetServer>()
            .get_path_ids(key)
            .is_empty()
    };
    let calls = Calls::default();
    let quiet = spawned(Some(provider(&calls, None, false)), CookedVertex::Compact);
    assert!(!loaded(&quiet, OAK_ALBEDO));
    assert!(!loaded(&quiet, OAK_NORMAL));

    let asking = spawned(Some(provider(&calls, None, true)), CookedVertex::Compact);
    assert!(loaded(&asking, OAK_ALBEDO));
    assert!(!loaded(&asking, OAK_NORMAL));

    // ashlar's own material loads both, as it did.
    let ashlar = spawned(None, CookedVertex::Compact);
    assert!(loaded(&ashlar, OAK_ALBEDO));
    assert!(loaded(&ashlar, OAK_NORMAL));
}

#[test]
fn the_standard_vertex_option_reaches_every_loaded_mesh() {
    let calls = Calls::default();
    let fixture = spawned(
        Some(provider(&calls, None, false)),
        CookedVertex::Standard {
            color: Some(VertexColor::Occlusion),
        },
    );
    let meshes = fixture.app.world().resource::<Assets<Mesh>>();
    assert!(!meshes.is_empty());
    for (_, mesh) in meshes.iter() {
        assert!(mesh.contains_attribute(Mesh::ATTRIBUTE_NORMAL));
        assert!(mesh.contains_attribute(Mesh::ATTRIBUTE_TANGENT));
        assert!(mesh.contains_attribute(Mesh::ATTRIBUTE_COLOR));
        assert!(mesh.contains_attribute(ATTRIBUTE_ASHLAR_SURFACE));
        assert!(!mesh.contains_attribute(ATTRIBUTE_ASHLAR_FRAME));
    }
    let compact = spawned(None, CookedVertex::Compact);
    for (_, mesh) in compact.app.world().resource::<Assets<Mesh>>().iter() {
        assert!(mesh.contains_attribute(ATTRIBUTE_ASHLAR_FRAME));
        assert!(!mesh.contains_attribute(Mesh::ATTRIBUTE_NORMAL));
    }
}

#[test]
fn a_custom_handle_compares_by_asset_and_inserts_its_own_type() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<TestMaterial>()
        .init_asset::<StandardMaterial>();
    let handle = app
        .world_mut()
        .resource_mut::<Assets<TestMaterial>>()
        .add(TestMaterial {
            color: LinearRgba::RED,
        });
    let one = MaterialHandle::custom(handle.clone());
    let two = MaterialHandle::custom(handle.clone());
    assert_eq!(one, two);
    assert_eq!(one.id(), handle.id().untyped());
    assert!(one.standard().is_none() && one.anti_tiled().is_none());
    let custom = one.as_custom().unwrap();
    assert_eq!(custom.typed::<TestMaterial>(), Some(handle.clone()));
    assert!(custom.typed::<StandardMaterial>().is_none());

    let entity = app.world_mut().spawn_empty().id();
    one.insert(&mut app.world_mut().commands().entity(entity));
    app.world_mut().flush();
    let worn = app.world().entity(entity);
    assert_eq!(
        worn.get::<MeshMaterial3d<TestMaterial>>().map(|m| m.0.id()),
        Some(handle.id())
    );
    assert!(worn.contains::<AshlarCustomSurface>());
    custom.remove(&mut app.world_mut().commands().entity(entity));
    app.world_mut().flush();
    let bare = app.world().entity(entity);
    assert!(!bare.contains::<MeshMaterial3d<TestMaterial>>());
    assert!(!bare.contains::<AshlarCustomSurface>());
}

/// A provider written as a plain function, as the module docs show.
#[allow(
    clippy::unnecessary_wraps,
    reason = "a provider's signature answers an option"
)]
fn unlit(request: &PieceMaterialRequest<'_>) -> Option<MaterialHandle> {
    let mut material = request.standard();
    material.unlit = true;
    // The constants are what `standard` puts in the material.
    assert_eq!(material.uv_transform, request.uv_transform());
    assert_eq!(material.flip_normal_map_y, request.flips_normal_y());
    assert_eq!(material.base_color, request.base_color());
    assert_eq!(material.alpha_mode, request.alpha_mode());
    assert_eq!(material.perceptual_roughness, request.roughness());
    assert_eq!(material.metallic, request.metallic());
    assert_eq!(material.emissive, request.emissive());
    assert_eq!(material.double_sided, request.double_sided());
    assert_eq!(material.cull_mode, request.cull_mode());
    assert!(!request.needs_ashlar_shader());
    Some(request.add(material))
}

#[test]
fn a_provider_may_answer_a_standard_material_of_its_own() {
    let mut fixture = spawned(
        Some(AshlarPieceMaterials::from_fn(unlit)),
        CookedVertex::Compact,
    );
    let world = fixture.app.world_mut();
    let mut query = world.query_filtered::<(&MeshMaterial3d<StandardMaterial>, Has<AshlarCustomSurface>), With<AshlarPiece>>();
    let found: Vec<(Handle<StandardMaterial>, bool)> = query
        .iter(world)
        .map(|(material, marked)| (material.0.clone(), marked))
        .collect();
    assert_ne!(found.len(), 0);
    let store = world.resource::<Assets<StandardMaterial>>();
    for (material, marked) in found {
        assert!(marked);
        assert!(store.get(&material).unwrap().unlit);
    }
}

/// Every root's state once a frame, until all are ready or a bound passes.
fn until_ready(fixture: &mut Fixture) -> Vec<(bool, bool)> {
    let mut frames = Vec::new();
    for _ in 0..3000 {
        fixture.app.update();
        let world = fixture.app.world();
        let states: Vec<(bool, bool)> = fixture
            .roots
            .iter()
            .map(|&root| {
                let entity = world.entity(root);
                assert!(!entity.contains::<AshlarFailed>());
                (
                    entity.contains::<AshlarSpawned>(),
                    entity.contains::<AshlarReady>(),
                )
            })
            .collect();
        frames.extend(states.iter().copied());
        if states.iter().all(|&(_, ready)| ready) {
            return frames;
        }
    }
    panic!("the buildings never became ready");
}

/// The server is done with `key`, loaded or failed.
fn done(fixture: &Fixture, key: &'static str) -> bool {
    let server = fixture.app.world().resource::<AssetServer>();
    server
        .get_path_ids(key)
        .into_iter()
        .all(|id| !matches!(server.load_state(id), LoadState::Loading))
}

#[test]
fn a_root_is_ready_once_the_games_materials_and_maps_are_in_their_stores() {
    let calls = Calls::default();
    let mut fixture = started(Some(provider(&calls, None, true)), CookedVertex::Compact);
    let frames = until_ready(&mut fixture);
    // Spawned comes first: the material the provider added is not in its
    // store on the frame the pieces are spawned.
    assert!(
        frames.iter().any(|&(spawned, ready)| spawned && !ready),
        "{frames:?}"
    );
    assert!(frames.iter().all(|&(spawned, ready)| spawned || !ready));
    let world = fixture.app.world();
    let server = world.resource::<AssetServer>();
    let albedo = server.get_handle::<Image>(OAK_ALBEDO).unwrap();
    assert!(world.resource::<Assets<Image>>().contains(&albedo));
    assert!(done(&fixture, OAK_ALBEDO));
    let worn = fixture.worn();
    let store = fixture.app.world().resource::<Assets<TestMaterial>>();
    for worn in &worn {
        assert!(store.contains(worn.test.as_ref().unwrap()), "{worn:?}");
    }
}

#[test]
fn a_root_in_ashlars_material_is_ready_once_its_maps_are_done() {
    let mut fixture = started(None, CookedVertex::Compact);
    let frames = until_ready(&mut fixture);
    // ashlar's materials are in their stores at once; the maps are not, since
    // a load started this frame is answered on a later one.
    assert!(
        frames.iter().any(|&(spawned, ready)| spawned && !ready),
        "{frames:?}"
    );
    // The albedo loaded; the normal map is missing and failed, and a failure
    // does not hold the root back.
    let world = fixture.app.world();
    let server = world.resource::<AssetServer>();
    let albedo = server.get_handle::<Image>(OAK_ALBEDO).unwrap();
    assert!(world.resource::<Assets<Image>>().contains(&albedo));
    assert!(done(&fixture, OAK_ALBEDO));
    assert!(done(&fixture, OAK_NORMAL));
    let normal = server.get_path_ids(OAK_NORMAL);
    assert!(
        normal
            .iter()
            .any(|&id| matches!(server.load_state(id), LoadState::Failed(_))),
        "the missing map is the failure case"
    );
}

#[test]
fn a_spawned_root_carries_the_cooked_bounds() {
    let fixture = spawned(None, CookedVertex::Compact);
    let cooked = CookedBuilding::read(bytes()).unwrap();
    let world = fixture.app.world();
    let request = world.get::<AshlarBuilding>(fixture.roots[0]).unwrap();
    let asset = world
        .resource::<Assets<ashlar_bevy::baked::BakedBuildingAsset>>()
        .get(&request.building)
        .unwrap();
    let bounds = *world.get::<AshlarBounds>(fixture.roots[0]).unwrap();
    assert_eq!(bounds, asset.bounds());
    assert_eq!(bounds.min, cooked.bounds[0].as_vec3());
    assert_eq!(bounds.max, cooked.bounds[1].as_vec3());
    // The yard: two crates and a plinth, the plinth 3 m back.
    assert!(bounds.size().z > 3.0 && bounds.size().y > 0.8, "{bounds:?}");
    assert_eq!(bounds.aabb().min(), bounds.min.into());
    // The root stands at (1, 0.5, -2), unturned.
    let at = *world.get::<GlobalTransform>(fixture.roots[0]).unwrap();
    let placed = bounds.in_world(&at);
    let offset = Vec3::new(1.0, 0.5, -2.0);
    assert!(Vec3::from(placed.min).abs_diff_eq(bounds.min + offset, 1e-5));
    assert!(Vec3::from(placed.max).abs_diff_eq(bounds.max + offset, 1e-5));
}
