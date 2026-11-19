//! The template game: a streamed settlement and a walker on it.
//!
//! `integration-content` cooks the settlement into `assets/`: fifteen chunks
//! of river valley, a hamlet, a bridge and a keep. This crate draws it with
//! one `AshlarWorld`, puts a first-person walker on the ground, and runs a day
//! and a storm over it. It links `ashlar-bevy` with no features and `bevy`,
//! and nothing else: no geometry kernel, no material graph engine and no
//! physics engine.
//!
//! The pieces, each its own module:
//!
//! - [`walk`]: the kinematic capsule and what it collides with, plain
//!   arithmetic with no `App`, so a test can drive it over cooked files.
//! - [`colliders`]: the walker in the ECS, fed from the colliders the plugin
//!   spawns, and the keys and the mouse that move it.
//! - [`view`]: camera feel, the eye gliding up a step, a landing's dip, a
//!   restrained head bob and a strike's kick.
//! - [`doors`]: the fallback, `E` on the nearest door when nothing else owns
//!   `E`.
//! - [`sky`]: the day, counted, and the storm.
//! - [`hud`]: the loading screen and the debug line.
//! - [`capture`]: stills, taken headless.
//! - [`landmarks`]: the settlement's numbers the game needs.
//! - [`play`]: the game on top, looking at things and using them, what you
//!   carry, fatigue and rest, breaking, and its HUD. It is its own plugin,
//!   [`play::PlayPlugin`], and can be deleted whole: the `play/` directory,
//!   its `pub mod` line here, the play block in `main.rs`, and the two tests
//!   that drive it, `tests/play.rs` and `tests/hud.rs`.
//!
//! The world is held whole and drawn to 300 m. Every structure and prop file
//! is loaded from the start (`WorldAssetRetention::Everything`), and the far
//! ring covers the whole settlement from anywhere in it, so every asset has
//! spawned once before the loading screen goes and the player can move.
use std::path::{Path, PathBuf};

use ashlar_bevy::prelude::{
    AshlarAtmosphere, AshlarFailed, AshlarSkyMaterial, AshlarWorld, AtmosphereCamera,
    AtmosphereFillLight, AtmosphereKeyLight, MapCopy, MaterialLibraryAsset, WorldAssetRetention,
    WorldFarRing, WorldManifestAsset, WorldStreamOrigin, atmosphere_distance_fog, sky_dome_bundle,
    sky_environment_light_from,
};
use bevy::{
    anti_alias::fxaa::Fxaa,
    camera::{Hdr, RenderTarget},
    core_pipeline::tonemapping::Tonemapping,
    image::CompressedImageFormatSupport,
    light::CascadeShadowConfigBuilder,
    pbr::ScreenSpaceAmbientOcclusion,
    prelude::*,
};

pub mod capture;
pub mod colliders;
pub mod doors;
pub mod hud;
pub mod landmarks;
pub mod lights;
pub mod play;
pub mod sky;
pub mod view;
pub mod walk;

/// What the renderer may ask for: everything on a desktop, WebGL2's subset in
/// a browser or under `--webgl2-profile`.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// SSAO, an environment map, HDR with bloom at night, a key and a fill
    /// light with three shadow cascades.
    Desktop,
    /// What WebGL2 can draw: no SSAO, no environment map, no prepass, no HDR
    /// and one directional light with one cascade.
    WebGl2,
}

/// The options `main.rs` reads from the command line (natively) and nothing
/// else.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Draw with the browser's choices, on a device held to WebGL2's limits.
    pub profile_webgl2: bool,
    /// `SurfaceQuality::HANDHELD`: no stochastic lattice and no parallax.
    pub handheld: bool,
    /// Capture one still here and exit.
    pub screenshot: Option<PathBuf>,
    /// Capture the tour's 37 stills into this directory and exit.
    pub tour: Option<PathBuf>,
    /// The still `screenshot` takes; the spawn by default.
    pub shot: Option<capture::Shot>,
    /// Capture the play layer's stills, HUD and all, into this directory and
    /// exit. The play block in `main.rs` takes them; [`Options::captures`]
    /// does not list them, so this crate names nothing in `play`.
    pub play_tour: Option<PathBuf>,
}

impl Options {
    /// Whether the run renders into an image and exits rather than opening a
    /// window.
    #[must_use]
    pub fn headless(&self) -> bool {
        self.screenshot.is_some() || self.tour.is_some() || self.play_tour.is_some()
    }

    /// The slice's own stills this run takes, each with its file. The play
    /// tour's are not among them; the play block in `main.rs` adds those.
    #[must_use]
    pub fn captures(&self) -> Vec<(capture::Shot, PathBuf)> {
        if let Some(directory) = &self.tour {
            return capture::tour()
                .into_iter()
                .map(|shot| {
                    let path = directory.join(format!("{}.png", shot.name));
                    (shot, path)
                })
                .collect();
        }
        self.screenshot
            .iter()
            .map(|path| {
                (
                    self.shot.clone().unwrap_or_else(capture::Shot::spawn),
                    path.clone(),
                )
            })
            .collect()
    }
}

/// The camera, on whichever entity draws the game.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct SliceCamera;

/// The slice on top of `DefaultPlugins` and `AshlarPlugin`: the world, the
/// walker and its view, the sky, the doors and the debug HUD. `main.rs` adds
/// the host plugins, this, and the play layer on top.
pub struct SlicePlugin {
    /// What the renderer may ask for.
    pub profile: Profile,
    /// No window: no HUD or loading screen is drawn.
    pub headless: bool,
}

impl Plugin for SlicePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.profile)
            .add_plugins((
                sky::plugin,
                colliders::plugin,
                view::plugin,
                doors::plugin,
                hud::plugin(self.headless),
                lights::plugin,
            ))
            .add_systems(Startup, start)
            .add_systems(Update, (spawn_world, report_failures));
    }
}

/// The game's asset root natively: where the content step writes.
#[cfg(not(target_arch = "wasm32"))]
pub const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

/// The game's asset root in a browser: `assets` beside the page.
#[cfg(target_arch = "wasm32")]
pub const ASSETS: &str = "assets";

/// The settlement's manifest, under the asset root.
pub const MANIFEST: &str = "world/manifest.world.ron";

/// The maps as baked, which every adapter samples.
pub const RAW_MAPS: &str = "materials/library.materials.ron";

/// The block-compressed copy, a quarter of the memory where the adapter
/// samples BC; `integration-content --features bc` writes it.
pub const BC_MAPS: &str = "materials-bc/library.materials.ron";

/// The ASTC copy, a quarter of the memory where the adapter samples ASTC and
/// not BC, which is a phone; `integration-content --features astc` writes it.
pub const ASTC_MAPS: &str = "materials-astc/library.materials.ron";

/// The library of each copy of the maps.
#[must_use]
pub fn library(copy: MapCopy) -> &'static str {
    match copy {
        MapCopy::BlockCompressed => BC_MAPS,
        MapCopy::Astc => ASTC_MAPS,
        _ => RAW_MAPS,
    }
}

/// The copies that can be loaded. Natively a copy's library is there or not,
/// and asking first keeps the asset server from logging a missing file; in a
/// browser a request is the only way to know, so every copy counts and
/// [`spawn_world`] falls back to the raw maps when the chosen one fails.
fn shipped() -> Vec<MapCopy> {
    [MapCopy::Raw, MapCopy::BlockCompressed, MapCopy::Astc]
        .into_iter()
        .filter(|&copy| {
            cfg!(target_arch = "wasm32") || Path::new(ASSETS).join(library(copy)).exists()
        })
        .collect()
}

/// The library the world will wear, once it has loaded.
#[derive(Resource, Clone, Debug)]
pub struct Maps {
    /// The library.
    pub handle: Handle<MaterialLibraryAsset>,
    /// Its path, to tell a compressed copy from the raw one.
    pub path: &'static str,
}

/// The view, the player and the choice of maps.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
fn start(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut sky: ResMut<Assets<AshlarSkyMaterial>>,
    atmosphere: Res<AshlarAtmosphere>,
    profile: Res<Profile>,
    support: Option<Res<CompressedImageFormatSupport>>,
    target: Option<Res<capture::RenderTo>>,
) {
    let camera = spawn_view(
        &mut commands,
        &mut images,
        &mut meshes,
        &mut sky,
        &atmosphere,
        *profile,
    );
    if let Some(target) = target {
        commands
            .entity(camera)
            .insert(RenderTarget::Image(target.0.clone().into()));
    }
    let mut player = colliders::Player::at(landmarks::SPAWN, landmarks::SPAWN_YAW);
    player.controlled = false;
    commands.spawn((
        Name::new("player"),
        player,
        WorldStreamOrigin,
        Transform::default(),
    ));
    let path = library(MapCopy::best(support.as_deref(), &shipped()));
    info!("maps: {path}");
    commands.insert_resource(Maps {
        handle: server.load(path),
        path,
    });
}

/// The camera, the sun and the sky for `profile`, spawned by
/// [`SlicePlugin`]'s startup; public so a test can check what WebGL2 is asked
/// for. Answers the camera.
pub fn spawn_view(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    sky: &mut Assets<AshlarSkyMaterial>,
    atmosphere: &AshlarAtmosphere,
    profile: Profile,
) -> Entity {
    commands.spawn(sky_dome_bundle(meshes, sky, atmosphere));
    let desktop = profile == Profile::Desktop;
    commands.insert_resource(GlobalAmbientLight {
        brightness: if desktop { 70.0 } else { 560.0 },
        ..default()
    });
    // The sun, and by night the moon. WebGL2 draws one directional light and
    // one cascade; the near 50 m is where a shadow is seen.
    let cascades = if desktop {
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            maximum_distance: 150.0,
            first_cascade_far_bound: 16.0,
            ..default()
        }
    } else {
        CascadeShadowConfigBuilder {
            num_cascades: 1,
            maximum_distance: 50.0,
            ..default()
        }
    };
    commands.spawn((
        Name::new("sun"),
        AtmosphereKeyLight::default(),
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        cascades.build(),
        Transform::default(),
    ));
    if desktop {
        commands.spawn((
            Name::new("sky fill"),
            AtmosphereFillLight::default(),
            DirectionalLight::default(),
            Transform::default(),
        ));
    }
    let mut camera = commands.spawn((
        Name::new("camera"),
        SliceCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 65f32.to_radians(),
            far: 1200.0,
            ..default()
        }),
        Tonemapping::AcesFitted,
        Msaa::Off,
        Fxaa::default(),
        AtmosphereCamera::default(),
        atmosphere_distance_fog(atmosphere, None),
        Transform::from_xyz(landmarks::SPAWN[0], 2.0, landmarks::SPAWN[1]),
    ));
    if desktop {
        camera.insert((
            Hdr,
            ScreenSpaceAmbientOcclusion::default(),
            sky_environment_light_from(images, atmosphere, None, None),
        ));
    }
    camera.id()
}

/// Spawn the world once its library has loaded; load the raw maps instead
/// when the compressed copy the adapter asked for is not there.
fn spawn_world(
    mut commands: Commands,
    server: Res<AssetServer>,
    maps: Option<ResMut<Maps>>,
    worlds: Query<(), With<AshlarWorld>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(mut maps) = maps else {
        return;
    };
    if !worlds.is_empty() {
        return;
    }
    let state = server.load_state(&maps.handle);
    if state.is_failed() {
        if maps.path == RAW_MAPS {
            error!(
                "{RAW_MAPS} did not load; run `cargo run --release -p integration-content` first"
            );
            exit.write(AppExit::error());
        } else {
            info!("no {} copy of the maps; loading {RAW_MAPS}", maps.path);
            *maps = Maps {
                handle: server.load(RAW_MAPS),
                path: RAW_MAPS,
            };
        }
        return;
    }
    if !state.is_loaded() {
        return;
    }
    let manifest: Handle<WorldManifestAsset> = server.load(MANIFEST);
    commands.spawn((
        Name::new("settlement"),
        AshlarWorld::new(manifest, maps.handle.clone())
            .with_retention(WorldAssetRetention::Everything)
            .with_far_ring(WorldFarRing::new(landmarks::FAR_DISTANCE)),
    ));
}

/// Say once what failed to load. A failed root reveals its chunk anyway;
/// a manifest that does not load means the content step has not run.
fn report_failures(
    server: Res<AssetServer>,
    worlds: Query<&AshlarWorld>,
    failed: Query<(Entity, &AshlarFailed), Added<AshlarFailed>>,
    mut exit: MessageWriter<AppExit>,
    mut told: Local<bool>,
) {
    for (entity, failure) in &failed {
        warn!("{entity}: {}", failure.0);
    }
    for world in &worlds {
        if !*told && server.load_state(&world.manifest).is_failed() {
            *told = true;
            error!(
                "{MANIFEST} did not load; run `cargo run --release -p integration-content` first"
            );
            exit.write(AppExit::error());
        }
    }
}
