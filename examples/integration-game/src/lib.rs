//! The template game: a streamed settlement and a walker on it.
//!
//! `integration-content` cooks the settlement into `assets/`: fifteen chunks
//! of river valley, a hamlet, a bridge and a keep. This crate draws it with
//! one `AshlarWorld`, puts a first-person walker on the ground, and runs a day
//! and a storm over it. It links `ashlar-bevy` with its `scatter` and `water`
//! features, `bevy`,
//! `ashlar-people-bevy` for the people the content step cooked and
//! `ashlar-people-life-bevy` for their days, and nothing else: no geometry
//! kernel, no material graph engine, no physics engine and none of the crates
//! that make a person.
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
//! - [`scatter`]: the settlement's grass and understory, drawn as instances.
//! - [`look`]: what the camera and the room lights do to the picture, three
//!   looks that `F4` steps through.
//! - [`lights`] and [`fixtures`]: the lamps, fires, candles and window light
//!   of the rooms near the camera, and the indoor exposure.
//! - [`air`]: the haze the light shows in, the fires' flames and embers,
//!   chimney smoke and the dust in a sunbeam.
//! - [`hud`]: the loading screen and the debug line.
//! - [`panel`]: the small panel a stranger steers the demo with: the place,
//!   the look, the hour and the weather.
//! - [`tier`]: what the frame may cost, the desktop's or a browser's.
//! - [`page`]: the options a browser's link carries.
//! - [`capture`]: stills, taken headless.
//! - [`landmarks`]: the settlement's numbers the game needs.
//! - [`city`]: the metropolis's lamps, signs and shopfronts as lights, and
//!   its crowd.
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

use ashlar_bevy::film::AshlarDepthOfField;
use ashlar_bevy::prelude::{
    AshlarAtmosphere, AshlarFailed, AshlarFilm, AshlarSkyMaterial, AshlarSpaceSkyMaterial,
    AshlarWorld, AtmosphereCamera, AtmosphereKeyLight, MapCopy, MaterialLibraryAsset,
    SurfaceQuality, WorldAssetRetention, WorldFarRing, WorldManifestAsset, WorldStreamOrigin,
    atmosphere_distance_fog, sky_dome_bundle, sky_environment_light_from,
};
use bevy::{
    camera::{Hdr, RenderTarget},
    image::CompressedImageFormatSupport,
    light::CascadeShadowConfigBuilder,
    pbr::ScreenSpaceAmbientOcclusion,
    prelude::*,
};

pub mod afloat;
pub mod air;
pub mod capture;
pub mod city;
pub mod colliders;
pub mod crowd;
pub mod doors;
pub mod film;
pub mod fixtures;
pub mod hud;
pub mod landmarks;
pub mod lights;
pub mod look;
pub mod page;
pub mod panel;
pub mod people;
pub mod place;
pub mod play;
pub mod scatter;
pub mod scenes;
pub mod sky;
pub mod space;
pub mod tier;
pub mod view;
pub mod walk;

use place::Place;

/// The options `main.rs` reads from the command line (natively) and nothing
/// else.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "one switch an option")]
pub struct Options {
    /// `SurfaceQuality::HANDHELD`: no stochastic lattice and no parallax.
    pub handheld: bool,
    /// Capture one still here and exit.
    pub screenshot: Option<PathBuf>,
    /// Capture the tour's 50 stills into this directory and exit.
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
    /// Take each still twice, one frame of day apart with every other clock
    /// stopped, into this directory, count the pixels that changed, and fail
    /// past [`Options::flicker_ceiling`]. See [`capture::Mode::Flicker`].
    pub flicker: Option<PathBuf>,
    /// The most changed pixels a flicker pair may have; each shot's
    /// [`capture::flicker_ceiling`] when `None`.
    pub flicker_ceiling: Option<usize>,
    /// Time 300 frames of each still after it settles, into
    /// `<dir>/time.jsonl`. See [`capture::Mode::Time`].
    pub time: Option<PathBuf>,
    /// The air: haze, fire, smoke and motes. Off for an A/B of what they cost.
    pub air: bool,
    /// How much of the weather's wind blows, as a part of it
    /// ([`sky::Breeze`]): 1 as the weather has it, 0.15 a calm.
    pub wind: f32,
    /// The sun's shadow cascades; [`Cascades::default`] when `None`.
    pub cascades: Option<Cascades>,
    /// The headless image's width and height; 1280 × 800 when `None`.
    pub size: Option<[u32; 2]>,
    /// Which parts of the lens the run draws; [`LensParts::ALL`] by default.
    pub lens: LensParts,
    /// Take the [`capture::ghost_tour`] into this directory: each shot in
    /// motion against the same state held and settled, and fail past its
    /// ceiling. See [`capture::Mode::Ghost`].
    pub ghost: Option<PathBuf>,
    /// Compare every PNG of one directory with the one of the same name in
    /// the other and exit, nonzero if any pixel changed.
    pub compare: Option<[PathBuf; 2]>,
    /// The place walked, and whose tour `--tour` takes.
    pub place: Place,
    /// How many people `--crowd N` stands on the green and along the road beside the
    /// hamlet's own, to measure a crowd; none by default. In the metropolis it is
    /// how many walk and stand beside its residents, [`city::CROWD`] when `None`,
    /// and `--crowd 0` leaves the streets to the residents.
    pub crowd: Option<usize>,
    /// `--model NAME@X,Z,FACING`: one more person, standing, to look at.
    pub model: Option<crowd::Model>,
    /// `--levels street|mid|far`: every person drawn at that level whatever their
    /// distance, to look at one; by their size on screen when `None`.
    pub levels: Option<ashlar_people_bevy::PersonLevel>,
    /// `--near METRES`: people are spawned within that many metres of the camera and
    /// taken away ten metres further, to watch them come and go; 90 by default.
    pub near: Option<f32>,
    /// `--scene NAME`: a scene played as the game starts, `--scene-at SECONDS` held at
    /// that time, and `--no-close-ups` with everybody's own head.
    pub scene: Option<crate::scenes::SceneAsked>,
    /// `--film <dir>`: the shot run on at a fixed step once it is ready, every few frames
    /// written into the directory. See [`film`].
    pub film: Option<PathBuf>,
    /// `--log <dir>`: the film's log of every person, written into `<dir>/before.txt` for
    /// each frame of a still or any shot that is not a film, as a film logs the frames
    /// before it starts. See [`film`].
    pub log: Option<PathBuf>,
    /// How long it is filmed, how often a frame is written, the step, and who the camera
    /// follows.
    pub film_plan: film::Film,
    /// `--tier desktop|browser`: what the frame may cost; the build's own,
    /// [`tier::Tier::of_build`], when `None`.
    pub tier: Option<tier::Tier>,
    /// Whether a window gets the panel of [`panel`]; `--no-panel` and
    /// `?panel=0` leave it out.
    pub panel: bool,
    /// `--inside`: start a window's visit past the place's way in
    /// ([`Place::inside`]), the station's airlock. A browser's page does
    /// unless its link says `?inside=0`.
    pub inside: bool,
    /// Whether the grass and the understory are drawn ([`scatter`]);
    /// `--no-scatter` and `?scatter=0` leave them out.
    pub scatter: bool,
    /// Whether water is drawn in `ashlar-bevy`'s water material
    /// (`ashlar_bevy::water::WaterPlugin`); `--no-water` and `?water=0`
    /// draw it through the surface shader, as a game without the plugin does.
    pub water: bool,
    /// `--fell SECONDS`: fell the tree ahead of the camera and hold it that
    /// far into its fall, for a still.
    pub fell: Option<f32>,
}

/// Which parts of the lens a run draws: `--lens all` (the default), `--lens
/// none` (the frame of the air pass), or a list of `temporal`, `shadows`,
/// `focus`, `film`.
///
/// Soft shadows go with the temporal resolve: without it their rotated taps
/// are noise. The haze's moving dither goes with it in the library.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "one switch a part")]
pub struct LensParts {
    /// The temporal resolve.
    pub temporal: bool,
    /// The soft sun and lamp shadows.
    pub shadows: bool,
    /// Depth of field.
    pub focus: bool,
    /// The fringe and the bloom's stretch.
    pub film: bool,
}

impl Default for LensParts {
    fn default() -> Self {
        Self::ALL
    }
}

impl LensParts {
    /// Every part.
    pub const ALL: Self = Self {
        temporal: true,
        shadows: true,
        focus: true,
        film: true,
    };

    /// None: the frame as the air pass left it.
    pub const NONE: Self = Self {
        temporal: false,
        shadows: false,
        focus: false,
        film: false,
    };

    /// `all`, `none`, or a comma-separated list of the parts; `None` for a
    /// name it does not know.
    #[must_use]
    pub fn parse(list: &str) -> Option<Self> {
        match list.trim() {
            "all" => return Some(Self::ALL),
            "none" | "" => return Some(Self::NONE),
            _ => {}
        }
        let mut parts = Self::NONE;
        for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            match name {
                "temporal" => parts.temporal = true,
                "shadows" => parts.shadows = true,
                "focus" => parts.focus = true,
                "film" => parts.film = true,
                _ => return None,
            }
        }
        Some(parts)
    }

    /// The name [`LensParts::parse`] reads back: `all`, `none` or the list.
    #[must_use]
    pub fn name(&self) -> String {
        if *self == Self::ALL {
            return "all".into();
        }
        let names: Vec<&str> = [
            (self.temporal, "temporal"),
            (self.shadows, "shadows"),
            (self.focus, "focus"),
            (self.film, "film"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        if names.is_empty() {
            "none".into()
        } else {
            names.join(",")
        }
    }

    /// `look` with the parts this run leaves out taken away. Soft shadows go
    /// with `temporal`; the film part is the fringe and the bloom's stretch,
    /// and the grain and vignette stay.
    #[must_use]
    pub fn mask(&self, look: &look::LensLook, film: AshlarFilm) -> (look::LensLook, AshlarFilm) {
        let mut look = *look;
        let mut film = film;
        if !self.temporal {
            look.lens.temporal = false;
        }
        if !self.temporal || !self.shadows {
            look.sun_softness = 0.0;
            look.lamp_radius = None;
        }
        if !self.focus {
            look.lens.depth_of_field = AshlarDepthOfField::OFF;
        }
        if !self.film {
            film.fringe = 0.0;
            look.bloom_stretch = 1.0;
        }
        (look, film)
    }
}

impl Default for Options {
    /// A window, the `soft` look, the air on.
    fn default() -> Self {
        Self {
            handheld: false,
            screenshot: None,
            tour: None,
            shots: Vec::new(),
            shot: None,
            play_tour: None,
            look: None,
            looks: Vec::new(),
            flicker: None,
            flicker_ceiling: None,
            time: None,
            air: true,
            wind: 1.0,
            cascades: None,
            size: None,
            lens: LensParts::ALL,
            ghost: None,
            compare: None,
            place: Place::Settlement,
            crowd: None,
            model: None,
            levels: None,
            near: None,
            scene: None,
            film: None,
            log: None,
            film_plan: film::Film::default(),
            tier: None,
            panel: true,
            inside: false,
            scatter: true,
            water: true,
            fell: None,
        }
    }
}

impl Options {
    /// Whether the run renders into an image and exits rather than opening a
    /// window.
    #[must_use]
    pub fn headless(&self) -> bool {
        self.screenshot.is_some()
            || self.tour.is_some()
            || self.play_tour.is_some()
            || self.flicker.is_some()
            || self.time.is_some()
            || self.ghost.is_some()
            || self.film.is_some()
    }

    /// The look the run starts in: [`Options::look`], or `plain` for a
    /// flicker check, where its ceilings were measured. `None` keeps the
    /// default, `soft`.
    #[must_use]
    pub fn start_look(&self) -> Option<&str> {
        match (&self.look, &self.flicker) {
            (Some(look), _) => Some(look),
            (None, Some(_)) => Some("plain"),
            (None, None) => None,
        }
    }

    /// What the stills are taken for: an image each, a flicker pair each, or
    /// a timing each.
    #[must_use]
    pub fn mode(&self) -> capture::Mode {
        if self.flicker.is_some() {
            capture::Mode::Flicker {
                ceiling: self.flicker_ceiling,
            }
        } else if self.ghost.is_some() {
            capture::Mode::Ghost { ceiling: None }
        } else if self.film.is_some() {
            capture::Mode::Film
        } else if let Some(directory) = &self.time {
            capture::Mode::Time {
                out: directory.join("time.jsonl"),
                air: self.air,
                lens: self.lens.name(),
            }
        } else {
            capture::Mode::Still
        }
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
        if let Some(directory) = &self.ghost {
            return capture::ghost_tour()
                .into_iter()
                .filter(|shot| self.shots.is_empty() || self.shots.contains(&shot.name))
                .map(|shot| {
                    let path = directory.join(format!("{}.png", shot.name));
                    (shot, path)
                })
                .collect();
        }
        if let Some(directory) = &self.film
            && self.tour.is_none()
            && self.shots.is_empty()
        {
            // A film of the shot placed by hand, or of the spawn.
            return vec![(self.placed_shot(), directory.join("film.png"))];
        }
        let measured = self
            .flicker
            .as_ref()
            .or(self.time.as_ref())
            .or(self.film.as_ref());
        if let (Some(directory), None, true, Some(shot)) =
            (measured, &self.tour, self.shots.is_empty(), &self.shot)
        {
            // A flicker pair or a timing of one shot placed by hand.
            return vec![(shot.clone(), directory.join(format!("{}.png", shot.name)))];
        }
        if let Some(directory) = self.tour.as_ref().or(measured) {
            return self
                .place
                .tour()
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
            .map(|path| (self.placed_shot(), path.clone()))
            .collect()
    }

    /// The shot `--screenshot` takes: [`Options::shot`], or the place's
    /// spawn. A shot placed by hand in a place with a deck stands on it, and
    /// a free eye given no feet stands them at the place's spawn.
    fn placed_shot(&self) -> capture::Shot {
        let mut shot = self
            .shot
            .clone()
            .unwrap_or_else(|| capture::Shot::spawn_in(self.place));
        #[expect(
            clippy::float_cmp,
            reason = "the settlement's spawn constant, copied and never computed"
        )]
        let unplaced = shot.at == capture::Shot::spawn().at;
        if shot.eye.is_some() && unplaced {
            shot.at = self.place.spawn().0;
        }
        if shot.height.is_none() {
            shot.height = self.place.spawn().2;
        }
        shot
    }
}

/// `path`'s file renamed `<stem>@<look>.png`.
fn in_look(path: &Path, look: &str) -> PathBuf {
    let stem = path
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    path.with_file_name(format!("{stem}@{look}.png"))
}

/// The sun's shadow cascades: how many, and where the first ends. The last
/// ends at [`Cascades::REACH`].
///
/// Cascade 0 covers the camera's frustum from 0.1 m to `first`, in a 2048
/// map, so its texel is about `2.4 × first / 2048` at the slice's 65° field.
/// A glazing bar is 25 mm across. With a texel near its size, the sun turning
/// moves the bar across texel centres and its shadow pops on and off, which
/// the shadow filter turns into a soft round blob. Smaller texels make the
/// pops smaller and rarer; [`Cascades::default`] is the measured choice.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Cascades {
    /// How many cascades.
    pub count: usize,
    /// Where the first ends, metres.
    pub first: f32,
    /// Each cascade's map is this many texels square.
    pub map: usize,
    /// The sun's `shadow_depth_bias` and `shadow_normal_bias`.
    pub bias: [f32; 2],
}

impl Cascades {
    /// Where the last cascade ends, metres.
    pub const REACH: f32 = 150.0;

    /// The configuration Bevy is given.
    #[must_use]
    pub fn config(self) -> bevy::light::CascadeShadowConfig {
        CascadeShadowConfigBuilder {
            num_cascades: self.count,
            maximum_distance: Self::REACH,
            first_cascade_far_bound: self.first,
            ..default()
        }
        .build()
    }
}

impl Default for Cascades {
    /// Three cascades in 2048 maps, the first to 6 m: a 0.7 cm texel.
    ///
    /// Measured on the `sun-patch` view at five hours, one frame of the day
    /// apart: 926 changed pixels on average, against 1,744 with the first to
    /// 16 m. A fourth cascade, a first bound of 4 or 8 m and 4096 maps were
    /// no better. What is left is texel-sized dots along the patch's edges
    /// and leaks of sun into the shade, not the round blobs at the glazing
    /// bars.
    fn default() -> Self {
        Self {
            count: 3,
            first: 6.0,
            map: 2048,
            bias: [
                DirectionalLight::DEFAULT_SHADOW_DEPTH_BIAS,
                DirectionalLight::DEFAULT_SHADOW_NORMAL_BIAS,
            ],
        }
    }
}

/// The camera, on whichever entity draws the game. People are seen from it, and their
/// levels of detail are worked out for it.
#[derive(Component, Clone, Copy, Debug, Default)]
#[require(ashlar_people_bevy::PeopleView)]
pub struct SliceCamera;

/// The slice on top of `DefaultPlugins` and `AshlarPlugin`: the world, the
/// walker and its view, the sky, the doors and the debug HUD. `main.rs` adds
/// the host plugins, this, and the play layer on top.
pub struct SlicePlugin {
    /// No window: no HUD or loading screen is drawn.
    pub headless: bool,
    /// The place walked.
    pub place: Place,
}

impl Plugin for SlicePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.place);
        if self.place == Place::Station {
            app.add_plugins(space::plugin);
        }
        app.add_plugins((
            sky::plugin,
            look::plugin,
            colliders::plugin,
            view::plugin,
            doors::plugin,
            hud::plugin(self.headless),
            lights::plugin,
            air::plugin,
            afloat::plugin,
        ))
        .add_systems(Startup, start)
        .add_systems(Update, (spawn_world, report_failures));
        app.add_plugins((people::plugin, page::plugin));
        if self.place == Place::Station {
            // The station has no ground: people and the walker stand on its deck.
            app.world_mut()
                .resource_mut::<colliders::Collisions>()
                .0
                .set_deck(Some(landmarks::station::DECK));
            let handheld =
                app.world().get_resource::<SurfaceQuality>() == Some(&SurfaceQuality::HANDHELD);
            app.insert_resource(lights::RoomLights::station(handheld))
                .init_resource::<lights::StationPower>();
        }
        if self.place == Place::Metropolis {
            // A city has no height field: people and the walker stand on its
            // carriageways, and a kerb, a plinth or a lobby's floor above them.
            let mut collisions = app.world_mut().resource_mut::<colliders::Collisions>();
            collisions.0.set_deck(Some(landmarks::metropolis::ROAD));
            collisions.0.set_deck_rise(landmarks::metropolis::RISE);
            app.add_plugins(city::plugin);
            // The city is met at night, in the rain.
            app.insert_resource(sky::DayCycle {
                hour: landmarks::metropolis::HOUR,
                ..default()
            })
            .insert_resource(sky::Weather::settled(true));
        }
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

/// The copies of `place`'s maps that can be loaded. Natively a copy's
/// library is there or not, and asking first keeps the asset server from
/// logging a missing file; in a browser a request is the only way to know,
/// so every copy counts and [`spawn_world`] falls back to the raw maps when
/// the chosen one fails.
fn shipped(place: Place) -> Vec<MapCopy> {
    [MapCopy::Raw, MapCopy::BlockCompressed, MapCopy::Astc]
        .into_iter()
        .filter(|&copy| {
            cfg!(target_arch = "wasm32") || Path::new(ASSETS).join(place.library(copy)).exists()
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
    (mut images, mut meshes): (ResMut<Assets<Image>>, ResMut<Assets<Mesh>>),
    (mut sky, mut space): (
        ResMut<Assets<AshlarSkyMaterial>>,
        ResMut<Assets<AshlarSpaceSkyMaterial>>,
    ),
    atmosphere: Res<AshlarAtmosphere>,
    support: Option<Res<CompressedImageFormatSupport>>,
    target: Option<Res<capture::RenderTo>>,
    looks: Res<look::Looks>,
    cascades: Option<Res<Cascades>>,
    place: Option<Res<Place>>,
) {
    let place = place.map_or(Place::Settlement, |place| *place);
    let cascades = cascades.map_or_else(Cascades::default, |cascades| *cascades);
    let (at, yaw, deck) = place.spawn();
    let camera = match place {
        Place::Settlement | Place::Metropolis => spawn_view_in(
            &mut commands,
            &mut images,
            &mut meshes,
            &mut sky,
            &atmosphere,
            looks.look(),
            cascades,
        ),
        Place::Station => space::spawn_station_view(
            &mut commands,
            (&mut images, &mut meshes, &mut space),
            looks.look(),
            cascades,
            at,
        ),
    };
    if let Some(target) = target {
        commands
            .entity(camera)
            .insert(RenderTarget::Image(target.0.clone().into()));
    }
    let mut player = match deck {
        Some(height) => colliders::Player::on_deck(at, yaw, height),
        None => colliders::Player::at(at, yaw),
    };
    player.controlled = false;
    commands.spawn((
        Name::new("player"),
        player,
        WorldStreamOrigin,
        Transform::default(),
    ));
    let path = place.library(MapCopy::best(support.as_deref(), &shipped(place)));
    info!("maps: {path}");
    commands.insert_resource(Maps {
        handle: server.load(path),
        path,
    });
}

/// The camera, the sun and the sky in the `soft` look; public so a test can
/// check what the renderer is asked for. Answers the camera.
pub fn spawn_view(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    sky: &mut Assets<AshlarSkyMaterial>,
    atmosphere: &AshlarAtmosphere,
) -> Entity {
    let soft = look::Look::soft();
    spawn_view_in(
        commands,
        images,
        meshes,
        sky,
        atmosphere,
        &soft,
        Cascades::default(),
    )
}

/// The camera, the sun and the sky, dressed in `look` so the first frame
/// draws in it, spawned by [`SlicePlugin`]'s startup. Answers the camera.
///
/// The frame is the same natively and in a browser: `Hdr`, SSAO with its
/// depth and normal prepasses, the sky's environment light, a sun with
/// `cascades` (see [`Cascades`]), and [`air::haze_for`]'s haze. It fits
/// `ashlar_bevy::browser::BROWSER_LIMITS`. The antialiasing is the look's:
/// the lens's temporal resolve, or FXAA on the handheld tier, put on by
/// [`look`] before the first frame draws.
///
/// There is one directional light, the sun or the moon. The slice used to
/// add the atmosphere's sky fill, a second directional light with no shadow
/// map; it lit every wall that faced away from the sun through the walls, at
/// about eight times a room's lamp, which is what turned interior plaster
/// blue. The sky's environment light, which the walls do keep out, carries
/// its share instead ([`look::Look::ibl_gain`]).
pub fn spawn_view_in(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    sky: &mut Assets<AshlarSkyMaterial>,
    atmosphere: &AshlarAtmosphere,
    look: &look::Look,
    cascades: Cascades,
) -> Entity {
    commands.spawn(sky_dome_bundle(meshes, sky, atmosphere));
    commands.insert_resource(bevy::light::DirectionalLightShadowMap { size: cascades.map });
    let [r, g, b] = look.ambient.1;
    commands.insert_resource(GlobalAmbientLight {
        brightness: look.ambient_at(atmosphere.sun_elevation),
        color: Color::linear_rgb(r, g, b),
        ..default()
    });
    // The sun, and by night the moon.
    commands.spawn((
        Name::new("sun"),
        AtmosphereKeyLight::default(),
        DirectionalLight {
            shadow_maps_enabled: true,
            shadow_depth_bias: cascades.bias[0],
            shadow_normal_bias: cascades.bias[1],
            ..default()
        },
        cascades.config(),
        Transform::default(),
    ));
    let camera = spawn_camera(commands, look, atmosphere.is_night(), landmarks::SPAWN);
    commands.entity(camera).insert((
        sky_environment_light_from(images, atmosphere, None, None),
        AtmosphereCamera::default(),
        atmosphere_distance_fog(atmosphere, None),
    ));
    camera
}

/// The camera both places draw with, dressed in `look` by day or by
/// `night`, over world `[x, z]` until the walker moves it: `Hdr`, SSAO, the
/// look's tone, grade, film and bloom, and its haze. Its environment light is
/// the place's. Answers the camera.
pub fn spawn_camera(
    commands: &mut Commands,
    look: &look::Look,
    night: bool,
    at: [f32; 2],
) -> Entity {
    let mut camera = commands.spawn((
        Name::new("camera"),
        SliceCamera,
        Camera3d::default(),
        // A glazed pane reads the frame behind it. Since Bevy 0.20 a camera asks for that.
        bevy::pbr::ScreenSpaceTransmission::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 65f32.to_radians(),
            far: 1200.0,
            ..default()
        }),
        look.tonemapping,
        look.grade.clone(),
        look.film,
        Msaa::Off,
        Hdr,
        ScreenSpaceAmbientOcclusion::default(),
        Transform::from_xyz(at[0], 2.0, at[1]),
    ));
    if let Some(bloom) = look.bloom[usize::from(night)].as_ref() {
        camera.insert(bloom.clone());
    }
    camera.insert(air::haze_for(
        &look.air,
        if night { 1.0 } else { 0.0 },
        0.0,
        0.0,
    ));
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
    place: Option<Res<Place>>,
) {
    let Some(mut maps) = maps else {
        return;
    };
    if !worlds.is_empty() {
        return;
    }
    let place = place.map_or(Place::Settlement, |place| *place);
    let raw = place.library(MapCopy::Raw);
    let state = server.load_state(&maps.handle);
    if state.is_failed() {
        if maps.path == raw {
            error!("{raw} did not load; run `{}` first", content_command(place));
            exit.write(AppExit::error());
        } else {
            info!("no {} copy of the maps; loading {raw}", maps.path);
            *maps = Maps {
                handle: server.load(raw),
                path: raw,
            };
        }
        return;
    }
    if !state.is_loaded() {
        return;
    }
    let manifest: Handle<WorldManifestAsset> = server.load(place.manifest());
    commands.spawn((
        Name::new(place.name()),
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
    place: Option<Res<Place>>,
) {
    let place = place.map_or(Place::Settlement, |place| *place);
    for (entity, failure) in &failed {
        warn!("{entity}: {}", failure.0);
    }
    for world in &worlds {
        if !*told && server.load_state(&world.manifest).is_failed() {
            *told = true;
            error!(
                "{} did not load; run `{}` first",
                place.manifest(),
                content_command(place)
            );
            exit.write(AppExit::error());
        }
    }
}

/// The content step that writes `place`'s files.
fn content_command(place: Place) -> &'static str {
    match place {
        Place::Settlement => "cargo run --release -p integration-content",
        Place::Station => "cargo run --release -p integration-content -- --place station",
        Place::Metropolis => "cargo run --release -p integration-content -- --place metropolis",
    }
}
