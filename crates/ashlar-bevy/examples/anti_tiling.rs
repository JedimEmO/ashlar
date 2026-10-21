//! A long wall with and without anti-tiling, one above the other.
//!
//! Two sixty-metre walls, one stacked on the other and seen along their length
//! under one light, both wearing one baked texture set a couple of metres a
//! repeat. The lower one is the plain [`StandardMaterial`] a definition has
//! always made; the upper one's definition sets `anti_tiling`, so it is drawn
//! as an [`AntiTilingMaterial`](ashlar_bevy::anti_tiling::AntiTilingMaterial):
//! the same maps read through a random lattice, under a slow world-space
//! variation. Down the lower wall the same marks come round every repeat; the
//! upper one does not repeat.
//!
//! The maps are baked on the way in, by the same content step a game runs
//! (`ashlar_material::export`), into a directory under `target/`, so the
//! example needs nothing on disk first and draws what a game draws: KTX2 files
//! and a `Files` surface. The bake takes a few seconds.
//!
//! `cargo run --release -p ashlar-bevy --example anti_tiling` opens a window;
//! `-- --screenshot <path>` renders one frame offscreen, with no window at all,
//! writes it and exits. `--material <key>` picks another of the default
//! library's graphs, `library:rubble` by default: small stones in a fine
//! matrix, whose darker clusters line up into a lattice down the plain wall.
//! A graph with structure at the scale of its repeat, such as
//! `library:stained-concrete` with its form lines, shows the lattice's cells
//! where its streaks are cut, which is what `AntiTiling::macro_only` is for.
use std::{collections::BTreeMap, path::PathBuf};

use ashlar::{
    AntiTiling, Building, Element, Geometry, Instance, MaterialLibrary, Part, Pose, Surface,
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{
    camera::RenderTarget,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};

/// Where the baked maps are written: the workspace's `target/`, which is
/// ignored by git and which `cargo clean` empties.
const ASSETS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/anti-tiling-example"
);

/// How long the walls are, and how high each one is.
const LENGTH: f64 = 60.0;
const HEIGHT: f64 = 5.0;
/// The dark band between the two, so the eye can tell where one ends.
const BAND: f64 = 0.3;

/// The pixels of an offscreen capture.
const CAPTURE: [u32; 2] = [1600, 900];

/// Bake `key` from the default library into [`ASSETS`] and answer a library of
/// two definitions over the same files: `plain`, as exported, and `anti`, the
/// same with anti-tiling on.
fn library(key: &str) -> anyhow::Result<MaterialLibrary> {
    use ashlar_material::{
        bake::bake_with_report,
        export::{ExportRequest, export},
        ktx2::Supercompression,
        stdlib,
    };
    let graphs = stdlib::graphs();
    let mut definitions = stdlib::materials();
    definitions
        .materials
        .retain(|candidate, _| candidate == key);
    anyhow::ensure!(
        !definitions.materials.is_empty(),
        "the default library has no {key}"
    );
    let exported = export(&ExportRequest {
        graphs: &graphs,
        definitions: &definitions,
        directory: "materials",
        resolution: Some(1024),
        threads: std::num::NonZeroUsize::new(8),
        backend: &bake_with_report,
        encoding: ashlar_material::export::TextureEncoding::default(),
    })?;
    for set in exported.sets {
        for (path, bytes) in set.files(Supercompression::Zstd)? {
            let path = std::path::Path::new(ASSETS).join(path);
            std::fs::create_dir_all(path.parent().expect("a file in a directory"))?;
            std::fs::write(path, bytes)?;
        }
    }
    let plain = exported.library.materials[key].clone();
    anyhow::ensure!(
        matches!(plain.surface, Surface::Files { .. }),
        "{key} did not export to files"
    );
    let anti = ashlar::MaterialDefinition {
        anti_tiling: Some(AntiTiling::default()),
        ..plain.clone()
    };
    let band = ashlar::MaterialDefinition {
        base_color: [0.05; 3],
        ..ashlar::MaterialDefinition::default()
    };
    Ok(MaterialLibrary {
        materials: BTreeMap::from([
            ("example:plain".to_owned(), plain),
            ("example:anti".to_owned(), anti),
            ("example:band".to_owned(), band),
        ]),
    })
}

/// One wall part placed twice, one on the other, each bound to one of the two
/// definitions, with a recessed band between them.
fn building() -> anyhow::Result<Building> {
    let wall = Part::builder("wall")
        .element(Element::new(
            "face",
            Geometry::cuboid([LENGTH, HEIGHT, 0.4]),
            "skin",
        ))
        .build()?;
    let band = Part::builder("band")
        .element(Element::new(
            "strip",
            Geometry::cuboid([LENGTH, BAND, 0.3]),
            "band",
        ))
        .build()?;
    Ok(Building::builder("example:walls")
        .part(wall)
        .part(band)
        .instance(Instance::new("plain", "wall").material("skin", "example:plain"))
        .instance(Instance::new("band", "band").placed(Pose::at([0.0, HEIGHT, 0.0])))
        .instance(
            Instance::new("anti-tiled", "wall")
                .placed(Pose::at([0.0, HEIGHT + BAND, 0.0]))
                .material("skin", "example:anti"),
        )
        .material("skin", "example:plain")
        .material("band", "example:band")
        .build()?)
}

#[derive(Resource)]
struct Shell {
    meshed: ashlar::MeshedBuilding,
    library: MaterialLibrary,
}

/// Where an offscreen run draws and writes its frame.
#[derive(Resource)]
struct Capture {
    path: PathBuf,
    target: Handle<Image>,
}

fn spawn(
    mut commands: Commands,
    shell: Res<Shell>,
    server: Res<AssetServer>,
    capture: Option<Res<Capture>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut anti_tiled: ResMut<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>,
) -> Result {
    let mut cx = ashlar_bevy::UploadContext {
        server: &server,
        meshes: &mut meshes,
        materials: &mut materials,
        anti_tiled: Some(&mut anti_tiled),
    };
    for drawable in ashlar_bevy::drawables(&shell.meshed, &shell.library, &mut cx)? {
        let mut piece = commands.spawn((
            Name::new(drawable.piece.label()),
            Mesh3d(drawable.mesh),
            drawable.transform,
        ));
        drawable.material.insert(&mut piece);
    }
    // Low and from the side, so the relief shows, and the same on both walls.
    commands.spawn((
        DirectionalLight {
            illuminance: 15_000.0,
            ..default()
        },
        Transform::from_xyz(-10.0, 20.0, 30.0).looking_at(Vec3::new(20.0, 0.0, 0.0), Vec3::Y),
    ));
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a height of a few metres, authored as a literal"
    )]
    let middle = (HEIGHT + BAND * 0.5) as f32;
    let mut camera = commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(4.0, middle, 16.0).looking_at(Vec3::new(24.0, middle, 0.0), Vec3::Y),
    ));
    if let Some(capture) = capture {
        camera.insert(RenderTarget::Image(capture.target.clone().into()));
    }
    Ok(())
}

/// Wait out the texture loads, then capture one frame to disk and leave.
fn capture(
    mut commands: Commands,
    capture: Option<Res<Capture>>,
    mut frames: Local<u32>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(capture) = capture else {
        return;
    };
    *frames += 1;
    if *frames == 120 {
        commands
            .spawn(Screenshot::image(capture.target.clone()))
            .observe(save_to_disk(capture.path.clone()))
            .observe(
                |_: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                    exit.write(AppExit::Success);
                },
            );
    }
    if *frames > 600 {
        exit.write(AppExit::error());
    }
}

fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| {
        arguments
            .iter()
            .position(|argument| argument == flag)
            .and_then(|at| arguments.get(at + 1))
            .cloned()
    };
    let screenshot = value("--screenshot").map(PathBuf::from);
    let key = value("--material").unwrap_or_else(|| "library:rubble".to_owned());
    let library = library(&key)?;
    let building = building()?;
    ashlar_bevy::check_library(&library, std::path::Path::new(ASSETS), &building)?;
    let meshed = mesh_building(&building, &ManifoldMesher::default())?;

    let mut app = App::new();
    let plugins = DefaultPlugins
        .set(AssetPlugin {
            file_path: ASSETS.to_owned(),
            ..default()
        })
        // Pipelines built one at a time, as `tests/draw.rs` builds them: some
        // drivers have been seen to crash compiling several at once.
        .set(RenderPlugin {
            synchronous_pipeline_compilation: true,
            ..default()
        });
    if screenshot.is_some() {
        app.add_plugins(
            plugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>()
                .disable::<bevy::gilrs::GilrsPlugin>()
                .disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>(),
        )
        // With no window there is no event loop to drive frames, so a plain
        // loop does.
        .add_plugins(bevy::app::ScheduleRunnerPlugin::run_loop(
            std::time::Duration::ZERO,
        ));
    } else {
        app.add_plugins(plugins);
    }
    app.add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin)
        .insert_resource(Shell { meshed, library })
        .add_systems(Startup, spawn)
        .add_systems(Update, capture);
    if let Some(path) = screenshot {
        let target =
            app.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    CAPTURE[0],
                    CAPTURE[1],
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        app.insert_resource(Capture { path, target });
    }
    app.run();
    Ok(())
}
