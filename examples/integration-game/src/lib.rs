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
//! - [`look`]: what the camera and the room lights do to the picture, three
//!   looks that `F4` steps through.
//! - [`lights`] and [`fixtures`]: the lamps, fires, candles and window light
//!   of the rooms near the camera, and the indoor exposure.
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
    AtmosphereKeyLight, MapCopy, MaterialLibraryAsset, WorldAssetRetention, WorldFarRing,
    WorldManifestAsset, WorldStreamOrigin, atmosphere_distance_fog, sky_dome_bundle,
    sky_environment_light_from,
};
use bevy::{
    anti_alias::fxaa::Fxaa,
    camera::{Hdr, RenderTarget},
    image::CompressedImageFormatSupport,
    light::CascadeShadowConfigBuilder,
    pbr::ScreenSpaceAmbientOcclusion,
    prelude::*,
};

pub mod capture;
pub mod colliders;
pub mod doors;
pub mod fixtures;
pub mod hud;
pub mod landmarks;
pub mod lights;
pub mod look;
pub mod play;
pub mod sky;
pub mod view;
pub mod walk;

/// What the renderer may ask for: everything on a desktop, WebGL2's subset in
/// a browser or under `--webgl2-profile`.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// SSAO, an environment map, HDR with bloom, and a key light with three
    /// shadow cascades.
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
    /// Capture the tour's 44 stills into this directory and exit.
    pub tour: Option<PathBuf>,
    /// Only the tour's stills with these names; every one when empty.
    pub shots: Vec<String>,
    /// The still `screenshot` takes; the spawn by default.
    pub shot: Option<capture::Shot>,
    /// Capture the play layer's stills, HUD and all, into this directory and
    /// exit. The play block in `main.rs` takes them; [`Options::captures`]
    /// does not list them, so this crate names nothing in `play`.
    pub play_tour: Option<PathBuf>,
    /// The look to start in, by name; `soft` when `None`.
    pub look: Option<String>,
    /// Take every still once in each of these looks, into
    /// `<still>@<look>.png`, and with two or more, put each still's looks
    /// side by side in `<still>.compare.png`.
    pub looks: Vec<String>,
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
    ///
    /// With [`Options::looks`], each still is taken once in each look, one
    /// still's looks after another, into `<still>@<look>.png`.
    #[must_use]
    pub fn captures(&self) -> Vec<(capture::Shot, PathBuf)> {
        let stills = self.stills();
        if self.looks.is_empty() {
            return stills;
        }
        stills
            .into_iter()
            .flat_map(|(shot, path)| {
                self.looks.iter().map(move |look| {
                    let shot = capture::Shot {
                        look: Some(look.clone()),
                        ..shot.clone()
                    };
                    (shot, in_look(&path, look))
                })
            })
            .collect()
    }

    /// The side-by-side stills a run with two or more [`Options::looks`]
    /// writes: one per still, its looks left to right in the order given.
    #[must_use]
    pub fn compares(&self) -> Vec<capture::Compare> {
        if self.looks.len() < 2 {
            return Vec::new();
        }
        self.stills()
            .into_iter()
            .map(|(_, path)| capture::Compare {
                path: path.with_extension("compare.png"),
                stills: self.looks.iter().map(|look| in_look(&path, look)).collect(),
            })
            .collect()
    }

    /// Each still with its file, before looks.
    fn stills(&self) -> Vec<(capture::Shot, PathBuf)> {
        if let Some(directory) = &self.tour {
            return capture::tour()
                .into_iter()
                .filter(|shot| self.shots.is_empty() || self.shots.contains(&shot.name))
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

/// `path`'s file renamed `<stem>@<look>.png`.
fn in_look(path: &Path, look: &str) -> PathBuf {
    let stem = path
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    path.with_file_name(format!("{stem}@{look}.png"))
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
                look::plugin,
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
    looks: Res<look::Looks>,
) {
    let camera = spawn_view_in(
        &mut commands,
        &mut images,
        &mut meshes,
        &mut sky,
        &atmosphere,
        *profile,
        looks.look(),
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

/// The step the sun's light turns in under WebGL2, radians: three quarters
/// of a degree, which the sun covers in three seconds of a 24-minute day.
pub const SUN_STEP: f32 = 0.013_09;

/// The camera, the sun and the sky for `profile` in the `soft` look; public
/// so a test can check what WebGL2 is asked for. Answers the camera.
pub fn spawn_view(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    sky: &mut Assets<AshlarSkyMaterial>,
    atmosphere: &AshlarAtmosphere,
    profile: Profile,
) -> Entity {
    let soft = look::Look::soft(profile);
    spawn_view_in(commands, images, meshes, sky, atmosphere, profile, &soft)
}

/// The camera, the sun and the sky for `profile`, dressed in `look` so the
/// first frame draws in it, spawned by [`SlicePlugin`]'s startup. Answers the
/// camera.
///
/// There is one directional light, the sun or the moon. The slice used to
/// add the atmosphere's sky fill, a second directional light with no shadow
/// map; it lit every wall that faced away from the sun through the walls, at
/// about eight times a room's lamp, which is what turned interior plaster
/// blue. The sky's environment light, which the walls do keep out, carries
/// its share instead ([`look::Look::ibl_gain`]).
#[allow(
    clippy::too_many_arguments,
    reason = "what the view is spawned into, and how it looks"
)]
pub fn spawn_view_in(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    sky: &mut Assets<AshlarSkyMaterial>,
    atmosphere: &AshlarAtmosphere,
    profile: Profile,
    look: &look::Look,
) -> Entity {
    commands.spawn(sky_dome_bundle(meshes, sky, atmosphere));
    let desktop = profile == Profile::Desktop;
    let [r, g, b] = look.ambient.1;
    commands.insert_resource(GlobalAmbientLight {
        brightness: look.ambient_at(atmosphere.sun_elevation),
        color: Color::linear_rgb(r, g, b),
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
        // WebGL2's one cascade has coarse texels, and a sun that creeps
        // redraws a canopy's shadow differently every frame; there the light
        // turns in steps and its shadows stand still between them.
        AtmosphereKeyLight {
            direction_step: (!desktop).then_some(SUN_STEP),
            ..default()
        },
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        cascades.build(),
        Transform::default(),
    ));
    let mut camera = commands.spawn((
        Name::new("camera"),
        SliceCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 65f32.to_radians(),
            far: 1200.0,
            ..default()
        }),
        look.tonemapping,
        look.grade.clone(),
        look.film,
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
    let night = atmosphere.is_night();
    if let Some(bloom) = look.bloom[usize::from(night)].as_ref() {
        camera.insert(bloom.clone());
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
