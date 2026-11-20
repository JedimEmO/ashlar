//! How Bevy bins two hundred loose things of one file: the experiment behind
//! drawing loose things by reference.
//!
//! A loose thing is its own root on a cooked file every placement of the same
//! variant shares, so all of them draw one mesh asset with one material. In
//! Bevy 0.19 an opaque item's bin is its mesh asset and its batch set is its
//! pipeline, draw function and material bind group, so N copies are one bin
//! and one draw. Per-instance tint, wear and seed ride in `MeshTag`, which is
//! per-instance data and must not split a bin. A different material does.
//!
//! Each case opens a renderer, spawns 200 roots of one thing file of two
//! elements (two meshes, two materials) in front of a camera, and reads the
//! opaque phase. The camera carries `NoIndirectDrawing`, which bins as a
//! browser does, one draw call a bin, so the bins and their instances can be
//! read; a second camera without it reports the native multi-draw batch sets.
//!
//! **This needs a GPU**, so each case is `#[ignore]`d:
//!
//! ```text
//! cargo test -p ashlar-bevy --test instancing -- --ignored --test-threads 1 --nocapture
//! ```
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Element, Geometry, Instance, MaterialDefinition,
    MaterialLibrary, Part, Pose, Surface, ThingMeta,
};
use ashlar_bevy::{
    anti_tiling::AshlarInstanceOverrides,
    baked::{AshlarBuilding, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarSpawned},
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::prelude::*;
use bevy::{
    app::{TaskPoolOptions, TaskPoolPlugin},
    camera::RenderTarget,
    core_pipeline::core_3d::Opaque3d,
    render::{
        RenderApp, RenderPlugin, pipelined_rendering::PipelinedRenderingPlugin,
        render_phase::ViewBinnedRenderPhases, render_resource::TextureFormat,
        settings::WgpuSettings, view::NoIndirectDrawing,
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use tempfile::TempDir;

const ROOTS: usize = 200;
const BOOK: &str = "things/book.ashlar";
const LIBRARY: &str = "materials/library.materials.ron";
const OTHER_LIBRARY: &str = "materials/other.materials.ron";

/// A book of two elements in two slots: two meshes and two materials.
fn book() -> Vec<u8> {
    let part = Part::builder("test:book")
        .element(Element::new(
            "boards",
            Geometry::cuboid([0.03, 0.24, 0.17]),
            "cover",
        ))
        .element(Element::new(
            "pages",
            Geometry::cuboid([0.026, 0.23, 0.16]).placed(Pose::at([0.002, 0.005, 0.005])),
            "pages",
        ))
        .build()
        .unwrap();
    let building = Building::builder("thing:book")
        .part(part)
        .material("cover", "test:cloth")
        .material("pages", "test:paper")
        .instance(Instance::new("book", "test:book"))
        .build()
        .unwrap();
    let meshed = mesh_building(&building, &ManifoldMesher::default()).unwrap();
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
    .with_thing(ThingMeta {
        family: "test:book".into(),
        kind: "book".into(),
        class: "small".into(),
        bounds: [[0.0; 3], [0.03, 0.24, 0.17]],
        ..ThingMeta::default()
    })
    .write_cooked(&ashlar_content::mikktspace_tangents)
    .unwrap()
}

fn library(cloth: [f32; 3]) -> MaterialLibrary {
    let plain = |base_color| MaterialDefinition {
        base_color,
        surface: Surface::Plain,
        ..MaterialDefinition::default()
    };
    MaterialLibrary {
        materials: BTreeMap::from([
            ("test:cloth".to_owned(), plain(cloth)),
            ("test:paper".to_owned(), plain([0.9, 0.85, 0.7])),
        ]),
    }
}

fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn fixture() -> TempDir {
    let root = TempDir::new().unwrap();
    write(root.path(), BOOK, &book());
    for (key, cloth) in [(LIBRARY, [0.5, 0.1, 0.1]), (OTHER_LIBRARY, [0.1, 0.1, 0.5])] {
        write(
            root.path(),
            key,
            ron::to_string(&library(cloth)).unwrap().as_bytes(),
        );
    }
    root
}

/// What each root wears.
#[derive(Clone, Copy)]
enum Case {
    /// One file, one library, nothing else.
    Plain,
    /// Each root with tint, wear and seed of its own.
    Overrides,
    /// Every other root on a second library, whose cloth is another colour:
    /// what a per-instance binding costs.
    TwoLibraries,
}

/// A renderer with no window, two cameras on one image target, and 200 books
/// in a 20 x 10 grid in front of them.
fn open(root: &Path, case: Case) -> (App, Entity, Entity) {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin {
                file_path: root.to_string_lossy().into_owned(),
                ..default()
            })
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                render_creation: WgpuSettings::default().into(),
                ..default()
            })
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(TaskPoolPlugin {
                task_pool_options: TaskPoolOptions::with_num_threads(4),
            })
            .disable::<WinitPlugin>()
            .disable::<bevy::gilrs::GilrsPlugin>()
            .disable::<PipelinedRenderingPlugin>()
            .disable::<bevy::log::LogPlugin>(),
    )
    .add_plugins(AshlarPlugin::default());
    // What `App::run` does first: `RenderPlugin` opens the adapter here.
    app.finish();
    app.cleanup();
    let target = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            256,
            256,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let world = app.world_mut();
    let at = Transform::from_xyz(1.0, 0.6, 3.0).looking_at(Vec3::new(1.0, 0.3, 0.0), Vec3::Y);
    let browser = world
        .spawn((
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            Msaa::Off,
            NoIndirectDrawing,
            at,
        ))
        .id();
    let native = world
        .spawn((
            Camera3d::default(),
            Camera {
                order: 1,
                ..default()
            },
            RenderTarget::Image(target.into()),
            Msaa::Off,
            at,
        ))
        .id();
    world.spawn((
        DirectionalLight::default(),
        Transform::from_xyz(2.0, 4.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let server = world.resource::<AssetServer>().clone();
    let book = server.load::<ashlar_bevy::baked::BakedBuildingAsset>(BOOK);
    let libraries = [server.load(LIBRARY), server.load(OTHER_LIBRARY)];
    for index in 0..ROOTS {
        #[expect(clippy::cast_precision_loss, reason = "a grid of 200")]
        let (x, z) = ((index % 20) as f32 * 0.1, (index / 20) as f32 * -0.2);
        let library = match case {
            Case::TwoLibraries => libraries[index % 2].clone(),
            _ => libraries[0].clone(),
        };
        let mut root = world.spawn((
            AshlarBuilding {
                building: book.clone(),
                materials: library,
            },
            Transform::from_xyz(x, 0.0, z),
        ));
        if let Case::Overrides = case {
            #[expect(clippy::cast_precision_loss, reason = "small steps")]
            let step = (index % 3) as f32 * 0.1;
            root.insert(AshlarInstanceOverrides {
                tint: [0.95 + step, 1.05, 1.15 - step],
                wear: step,
                wetness: 0.0,
                seed: u8::try_from(index % 8).unwrap(),
            });
        }
    }
    (app, browser, native)
}

/// The opaque phase of one camera: the number of instances of the 200 books'
/// pieces in each bin, sorted, and the number of multi-draw batch sets.
fn bins(app: &mut App, camera: Entity) -> (Vec<usize>, usize) {
    let world = app.world_mut();
    let pieces: HashSet<Entity> = world
        .query_filtered::<Entity, With<AshlarPiece>>()
        .iter(world)
        .collect();
    let render = app.sub_app(RenderApp).world();
    let phases = render.resource::<ViewBinnedRenderPhases<Opaque3d>>();
    let (_, phase) = phases
        .0
        .iter()
        .find(|(view, _)| view.main_entity.id() == camera)
        .expect("the camera has an opaque phase");
    let mut counts: Vec<usize> = phase
        .batchable_meshes
        .values()
        .map(|bin| {
            bin.entities()
                .keys()
                .filter(|entity| pieces.contains(&entity.id()))
                .count()
        })
        .filter(|count| *count > 0)
        .collect();
    counts.sort_unstable();
    let unbatched: usize = phase.unbatchable_meshes.len();
    assert_eq!(unbatched, 0, "a book's piece went unbatched");
    (counts, phase.multidrawable_meshes.len())
}

fn run(case: Case) -> (Vec<usize>, usize) {
    let root = fixture();
    let (mut app, browser, native) = open(root.path(), case);
    for frame in 0..3000 {
        app.update();
        let world = app.world_mut();
        let spawned = world
            .query_filtered::<(), (With<AshlarBuilding>, With<AshlarSpawned>)>()
            .iter(world)
            .count();
        if let Some(failed) = world.query::<&AshlarFailed>().iter(world).next() {
            panic!("a root failed: {}", failed.0);
        }
        if spawned == ROOTS {
            break;
        }
        assert!(frame < 2999, "the books never spawned");
    }
    for _ in 0..5 {
        app.update();
    }
    let (browser_bins, _) = bins(&mut app, browser);
    let (_, native_sets) = bins(&mut app, native);
    (browser_bins, native_sets)
}

#[test]
#[ignore = "needs a GPU: cargo test -p ashlar-bevy --test instancing -- --ignored"]
fn two_hundred_roots_of_one_file_are_one_bin_per_mesh() {
    let (bins, sets) = run(Case::Plain);
    println!("plain: bins {bins:?}, native multi-draw batch sets {sets}");
    assert_eq!(bins, [ROOTS, ROOTS], "one bin a mesh, every root in it");
}

#[test]
#[ignore = "needs a GPU: cargo test -p ashlar-bevy --test instancing -- --ignored"]
fn per_instance_overrides_do_not_split_a_bin() {
    let (bins, sets) = run(Case::Overrides);
    println!("overrides: bins {bins:?}, native multi-draw batch sets {sets}");
    assert_eq!(bins, [ROOTS, ROOTS], "tint, wear and seed are per instance");
}

#[test]
#[ignore = "needs a GPU: cargo test -p ashlar-bevy --test instancing -- --ignored"]
fn a_second_material_is_a_bin_of_its_own() {
    let (bins, sets) = run(Case::TwoLibraries);
    println!("two libraries: bins {bins:?}, native multi-draw batch sets {sets}");
    assert_eq!(
        bins,
        [ROOTS / 2; 4],
        "each library's two materials bin the half that wears them"
    );
}
