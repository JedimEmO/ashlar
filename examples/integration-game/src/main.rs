//! A game that ships baked ashlar content: one plugin, one component, and the
//! files `integration-content` wrote into `assets/`.
//!
//! ```text
//! cargo run --release -p integration-content   # once, and whenever content changes
//! cargo run --release -p integration-game
//! ```
//!
//! `--screenshot <path>` captures one frame and exits. `--handheld` draws
//! with `SurfaceQuality::HANDHELD`, the surface shader a phone can afford:
//! no stochastic lattice and no parallax, so a wall is three texture reads.
//! The content step gives the adobe the lattice and the roof tiles parallax,
//! so the walls and the roofs are where the difference shows, and from this
//! camera it is slight. The log names the quality the app started with.
//!
//! The village is one building. A streamed world of many is `AshlarWorld`,
//! and which files it keeps loaded between chunks is its
//! `WorldAssetRetention`; `docs/guide/worlds.md` covers both.
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ashlar_bevy::{
    anti_tiling::SurfaceQuality,
    prelude::{
        AshlarAtmosphere, AshlarBuilding, AshlarBuildingSpawned, AshlarColliders, AshlarFailed,
        AshlarPlugin, AshlarSkyMaterial, AshlarSpaces, AtmosphereCamera, AtmosphereKeyLight,
        MapCopy, atmosphere_distance_fog, sky_dome_bundle, sky_environment_light_from,
    },
};
use bevy::{
    anti_alias::fxaa::Fxaa,
    core_pipeline::tonemapping::Tonemapping,
    image::CompressedImageFormatSupport,
    light::CascadeShadowConfigBuilder,
    pbr::ScreenSpaceAmbientOcclusion,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        render_resource::PipelineCache,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};

/// The game's asset root, where the content step writes.
const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

/// The maps as baked, which every adapter samples.
const RAW_MAPS: &str = "materials/library.materials.ron";

/// The block-compressed copy, a quarter of the memory where the adapter
/// samples BC; `integration-content --features bc` writes it.
const BC_MAPS: &str = "materials-bc/library.materials.ron";

/// The ASTC copy, a quarter of the memory where the adapter samples ASTC and
/// not BC, which is a phone; `integration-content --features astc` writes it.
const ASTC_MAPS: &str = "materials-astc/library.materials.ron";

/// The library of each copy of the maps.
fn library(copy: MapCopy) -> &'static str {
    match copy {
        MapCopy::BlockCompressed => BC_MAPS,
        MapCopy::Astc => ASTC_MAPS,
        _ => RAW_MAPS,
    }
}

/// The copies that can be loaded. Natively a copy's library is there or not,
/// and asking first keeps the asset server from logging a missing file; on the
/// web a request is the only way to know, so every copy counts and
/// `fall_back_to_raw_maps` catches the failure.
fn shipped() -> Vec<MapCopy> {
    [MapCopy::Raw, MapCopy::BlockCompressed, MapCopy::Astc]
        .into_iter()
        .filter(|&copy| {
            cfg!(target_arch = "wasm32") || Path::new(ASSETS).join(library(copy)).exists()
        })
        .collect()
}

#[derive(Resource)]
struct Capture(Option<PathBuf>);

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut sky_materials: ResMut<Assets<AshlarSkyMaterial>>,
    mut images: ResMut<Assets<Image>>,
    support: Option<Res<CompressedImageFormatSupport>>,
    quality: Res<SurfaceQuality>,
) {
    let maps = library(MapCopy::best(support.as_deref(), &shipped()));
    info!("maps: {maps}; surface quality: {:?}", *quality);
    let atmosphere = AshlarAtmosphere::day();
    commands.insert_resource(atmosphere);
    commands.spawn(sky_dome_bundle(
        &mut meshes,
        &mut sky_materials,
        &atmosphere,
    ));

    // The whole integration: a building, the library it wears, and a place.
    commands.spawn((
        AshlarBuilding {
            building: server.load("buildings/village.ashlar"),
            materials: server.load(maps),
        },
        Transform::default(),
    ));
    commands.insert_resource(GlobalAmbientLight {
        brightness: 70.0,
        ..default()
    });
    commands.spawn((
        AtmosphereKeyLight::default(),
        DirectionalLight {
            illuminance: 14_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            maximum_distance: 80.0,
            first_cascade_far_bound: 14.0,
            ..default()
        }
        .build(),
        Transform::from_xyz(-10.0, 18.0, -14.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        Tonemapping::AcesFitted,
        Msaa::Off,
        Fxaa::default(),
        ScreenSpaceAmbientOcclusion::default(),
        AtmosphereCamera::default(),
        atmosphere_distance_fog(&atmosphere, None),
        sky_environment_light_from(&mut images, &atmosphere, None, None),
        Transform::from_xyz(18.0, 12.0, 20.0).looking_at(Vec3::new(-2.0, 0.0, -2.0), Vec3::Y),
    ));
}

/// What a game does once a building is in: hand its proxies to physics, its
/// rooms to AI and audio. Here, it says what it got.
fn report(
    mut spawned: MessageReader<AshlarBuildingSpawned>,
    buildings: Query<(&AshlarSpaces, &AshlarColliders)>,
) {
    for event in spawned.read() {
        if let Ok((spaces, colliders)) = buildings.get(event.entity) {
            info!(
                "spawned: {} rooms, {} portals, {} collision proxies",
                spaces.rooms.len(),
                spaces.portals.len(),
                colliders.parts.len() + colliders.root.len()
            );
        }
    }
}

/// Load the raw maps when the compressed copy the adapter allows, BC or ASTC,
/// is not there, and let the plugin try the building again on them.
fn fall_back_to_raw_maps(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut buildings: Query<(Entity, &mut AshlarBuilding)>,
) {
    for (entity, mut building) in &mut buildings {
        let compressed = building
            .materials
            .path()
            .is_some_and(|path| [BC_MAPS, ASTC_MAPS].map(Path::new).contains(&path.path()));
        if compressed && server.load_state(&building.materials).is_failed() {
            info!("no compressed copy of the maps; loading {RAW_MAPS}");
            building.materials = server.load(RAW_MAPS);
            commands.entity(entity).remove::<AshlarFailed>();
        }
    }
}

fn fail(failed: Query<&AshlarFailed>, mut exit: MessageWriter<AppExit>) {
    for failure in &failed {
        error!(
            "{}; run `cargo run -p integration-content` first",
            failure.0
        );
        exit.write(AppExit::error());
    }
}

/// Whether the render world had no pipeline left to compile on its last
/// frame. A piece whose pipeline is still compiling is not drawn, and a debug
/// build compiles the surface shader for seconds.
#[derive(Resource, Clone, Default)]
struct PipelinesReady(Arc<AtomicBool>);

fn note_pipelines(cache: Res<PipelineCache>, ready: Res<PipelinesReady>) {
    ready.0.store(
        cache.waiting_pipelines().next().is_none(),
        Ordering::Relaxed,
    );
}

/// Frames the village has to be spawned with every pipeline compiled before
/// the capture: a map uploaded on one frame draws on the next, and shadows
/// and exposure take a few.
const SETTLE: u32 = 30;

fn capture(
    mut commands: Commands,
    path: Res<Capture>,
    ready: Res<PipelinesReady>,
    spawned: Query<(), With<ashlar_bevy::prelude::AshlarSpawned>>,
    mut settled: Local<u32>,
) {
    let Some(path) = path.0.clone() else {
        return;
    };
    if spawned.is_empty() || !ready.0.load(Ordering::Relaxed) {
        *settled = 0;
        return;
    }
    *settled += 1;
    if *settled == SETTLE {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path))
            .observe(
                |_: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                    exit.write(AppExit::Success);
                },
            );
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let mut screenshot = None;
    let mut quality = SurfaceQuality::FULL;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--screenshot" => screenshot = arguments.next().map(PathBuf::from),
            "--handheld" => quality = SurfaceQuality::HANDHELD,
            _ => {}
        }
    }
    let ready = PipelinesReady::default();
    let mut app = App::new();
    app
        // Before the plugin, so the surface shader is compiled this way from
        // the first frame; changing it later recompiles every surface pipeline.
        .insert_resource(quality)
        .add_plugins((
            DefaultPlugins.set(AssetPlugin {
                file_path: ASSETS.to_owned(),
                ..default()
            }),
            AshlarPlugin::default(),
        ))
        .insert_resource(Capture(screenshot))
        .insert_resource(ready.clone())
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            ((fall_back_to_raw_maps, fail).chain(), report, capture),
        );
    app.sub_app_mut(RenderApp)
        .insert_resource(ready)
        .add_systems(Render, note_pipelines.in_set(RenderSystems::Cleanup));
    app.run();
}
