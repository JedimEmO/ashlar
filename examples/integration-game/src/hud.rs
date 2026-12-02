//! The loading screen and the line of text over the game.
//!
//! The slice preloads. Every structure and prop file is held from the start,
//! and the loading screen stays up until the settlement is in: every held
//! file loaded, every chunk within the far ring of the player spawned and
//! revealed, every root spawned, every chunk's grass and understory built,
//! and every map a material wears loaded. The screen itself also stays up
//! until the render world has no pipeline left to create, since a piece is
//! not drawn before its pipeline is. So an
//! asset's first spawn, which costs a frame of its own, happens before the
//! player can move. [`Loading`] says how far it has got, and the capture waits
//! on the same test.
//!
//! The debug line is one line in the top left, written four times a second,
//! and hidden until `F3` shows it:
//!
//! ```text
//! x 41 z 63 | near 9 far 6 | pieces drawn 2,410 | rooms culled 6 | 10:24 | dry | look soft | 16.7 ms | E: open front-door
//! ```
//!
//! "Pieces drawn" counts the pieces some view drew last frame; "rooms culled"
//! counts the rooms of revealed chunks whose pieces the portal culler hid.
//! `P` turns portal culling off and on, so the two can be compared; `F3`
//! shows and hides the line. When `F4` steps the look, its name shows in the
//! middle of the screen for two seconds.
use std::{collections::HashSet, fmt::Write, sync::atomic::Ordering};

use ashlar_bevy::{
    anti_tiling::TerrainSplatMaterial,
    ashlar::ZoneId,
    prelude::{
        AntiTilingMaterial, AshlarBuilding, AshlarChunkReady, AshlarFailed, AshlarLoadedChunks,
        AshlarPiece, AshlarSpawned, AshlarWorld, AshlarWorldAssets, ImpostorMaterial,
        NoPortalCulling, WorldManifestAsset,
    },
    scatter::{ScatterChunk, ScatterChunkBuilt},
};
use bevy::{ecs::system::SystemParam, prelude::*};

use crate::{
    SliceCamera,
    colliders::Player,
    doors::DoorInReach,
    look::Looks,
    place::Place,
    sky::{DayCycle, Weather},
};

/// How far the settlement has loaded around the player.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Loading {
    /// The structure, prop and terrain files the world has asked for.
    pub files: usize,
    /// How many of them have loaded or failed.
    pub loaded: usize,
    /// Whether everything is in: see the module documentation.
    pub ready: bool,
}

/// What the loading test reads.
#[derive(SystemParam)]
pub struct LoadingParams<'w, 's> {
    server: Res<'w, AssetServer>,
    manifests: Option<Res<'w, Assets<WorldManifestAsset>>>,
    worlds: Query<
        'w,
        's,
        (
            &'static AshlarWorld,
            &'static AshlarLoadedChunks,
            &'static AshlarWorldAssets,
        ),
    >,
    revealed: Query<'w, 's, (), With<AshlarChunkReady>>,
    roots: Query<
        'w,
        's,
        (
            &'static AshlarBuilding,
            Has<AshlarSpawned>,
            Has<AshlarFailed>,
        ),
    >,
    players: Query<'w, 's, &'static Player>,
    surfaces: Option<Res<'w, Assets<AntiTilingMaterial>>>,
    terrains: Option<Res<'w, Assets<TerrainSplatMaterial>>>,
    impostors: Option<Res<'w, Assets<ImpostorMaterial>>>,
    standards: Option<Res<'w, Assets<StandardMaterial>>>,
    /// Each chunk's scatter, and whether its tiles are built. None without
    /// the scatter plugin, or in a place with no strata.
    scatter: Query<'w, 's, Has<ScatterChunkBuilt>, With<ScatterChunk>>,
}

impl LoadingParams<'_, '_> {
    /// Whether an image has arrived, failed, or was never asked for.
    fn image_ready(&self, image: &Handle<Image>) -> bool {
        self.server.is_loaded(image)
            || self.server.load_state(image).is_failed()
            || self.server.get_load_state(image).is_none()
    }

    fn standard_ready(&self, material: &StandardMaterial) -> bool {
        [
            &material.base_color_texture,
            &material.normal_map_texture,
            &material.metallic_roughness_texture,
            &material.emissive_texture,
            &material.occlusion_texture,
        ]
        .into_iter()
        .flatten()
        .all(|image| self.image_ready(image))
    }

    /// Whether every map of every material the plugin has made has arrived.
    fn maps_ready(&self) -> bool {
        let ready = |images: &[&Option<Handle<Image>>]| {
            images
                .iter()
                .copied()
                .flatten()
                .all(|i| self.image_ready(i))
        };
        self.surfaces.as_ref().is_none_or(|all| {
            all.iter().all(|(_, m)| {
                self.standard_ready(&m.base)
                    && ready(&[
                        &m.extension.base_color,
                        &m.extension.normal,
                        &m.extension.orm,
                        &m.extension.height,
                        &m.extension.splat_base_color,
                        &m.extension.splat_normal,
                    ])
            })
        }) && self.terrains.as_ref().is_none_or(|all| {
            all.iter().all(|(_, m)| {
                self.standard_ready(&m.base)
                    && ready(&[
                        &m.extension.base_color,
                        &m.extension.normal,
                        &m.extension.orm,
                        &m.extension.height,
                    ])
            })
        }) && self.impostors.as_ref().is_none_or(|all| {
            all.iter().all(|(_, m)| {
                self.standard_ready(&m.base)
                    && self.image_ready(&m.extension.albedo)
                    && self.image_ready(&m.extension.normal_depth)
            })
        }) && self
            .standards
            .as_ref()
            .is_none_or(|all| all.iter().all(|(_, m)| self.standard_ready(m)))
    }

    /// The test of the module documentation, at the player's position.
    pub fn loading(&self) -> Loading {
        let Some(origin) = self.players.iter().next().map(|p| p.walker.feet) else {
            return Loading::default();
        };
        let mut files = HashSet::new();
        let mut loaded = 0;
        let mut count = |handle: &Handle<_>, loaded: &mut usize| {
            if files.insert(handle.id()) {
                let state = self.server.load_state(handle);
                *loaded += usize::from(state.is_loaded() || state.is_failed());
            }
        };
        let mut ready = !self.worlds.is_empty();
        for (world, chunks, held) in &self.worlds {
            for handle in held.held() {
                count(handle, &mut loaded);
            }
            let Some(manifest) = self
                .manifests
                .as_ref()
                .and_then(|manifests| manifests.get(&world.manifest))
            else {
                ready = false;
                continue;
            };
            let manifest = &manifest.0;
            let load = world
                .load_distance_override
                .unwrap_or(manifest.stream_load_distance);
            let unload = world
                .unload_distance_override
                .unwrap_or(manifest.stream_unload_distance);
            let reach = world.far.map_or(load, |far| far.distance);
            let is_ready =
                |entity: Option<&Entity>| entity.is_some_and(|e| self.revealed.contains(*e));
            for chunk in &manifest.chunks {
                let distance = square_distance(origin, chunk.center_xz, manifest.chunk_size);
                let near = chunks.active.get(&chunk.coords);
                let far = chunks.far.get(&chunk.coords);
                let in_place = if distance <= load {
                    is_ready(near)
                } else if distance <= reach {
                    is_ready(far) || (distance <= unload && is_ready(near))
                } else {
                    true
                };
                ready &= in_place;
            }
        }
        for (root, spawned, failed) in &self.roots {
            count(&root.building, &mut loaded);
            ready &= spawned || failed;
        }
        // A chunk's grass arrives after its ground, a chunk a frame.
        ready &= self.scatter.iter().all(|built| built);
        let files = files.len();
        ready &= loaded == files && self.maps_ready();
        Loading {
            files,
            loaded,
            ready,
        }
    }
}

/// Metres from `origin` to the nearest point of the chunk square of side
/// `size` centred at `centre`, across the ground.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a world a few kilometres across is metres in f32"
)]
fn square_distance(origin: Vec3, centre: [f64; 2], size: f64) -> f32 {
    let half = (size * 0.5) as f32;
    let dx = ((origin.x - centre[0] as f32).abs() - half).max(0.0);
    let dz = ((origin.z - centre[1] as f32).abs() - half).max(0.0);
    dx.hypot(dz)
}

/// Write [`Loading`] every frame.
pub fn check_loading(params: LoadingParams, mut loading: ResMut<Loading>) {
    loading.set_if_neq(params.loading());
}

/// The loading screen's root node.
#[derive(Component)]
pub struct LoadingScreen;

/// In the app when the loading screen stays up until the render world has no
/// pipeline left to create, and the flag that world writes: put there with a
/// render world, which is what says so, and not without one.
#[derive(Resource, Clone)]
pub struct HoldForPipelines(pub crate::capture::PipelinesReady);

/// The HUD's text.
#[derive(Component)]
pub struct HudLine;

/// Registers the loading test, and the loading screen and HUD unless
/// `headless`.
pub fn plugin(headless: bool) -> impl Fn(&mut App) {
    move |app: &mut App| {
        app.init_resource::<Loading>()
            .add_systems(Update, check_loading);
        if !headless {
            // The screen holds for the pipelines too, where a render world
            // is there to say when they are made; a still has its own wait.
            if let Some(ready) = crate::capture::watch_pipelines(app) {
                app.insert_resource(HoldForPipelines(ready));
            }
            app.add_systems(Startup, spawn)
                .add_systems(Update, (loading_screen, keys, write_line, toast_look));
        }
    }
}

fn spawn(mut commands: Commands, place: Option<Res<Place>>) {
    let place = place.map_or(Place::Settlement, |place| *place);
    commands.spawn((
        LoadingScreen,
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(Color::srgb(0.047, 0.055, 0.071)),
        GlobalZIndex(10),
        children![(
            Text::new(format!("Loading the {}", place.name())),
            TextFont {
                font_size: FontSize::Px(26.0),
                ..default()
            },
            TextColor(Color::srgb(0.85, 0.83, 0.8)),
        )],
    ));
    commands.spawn((
        HudLine,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(15.0),
            ..default()
        },
        TextColor(Color::srgb(0.95, 0.94, 0.9)),
        TextShadow::default(),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(10.0),
            left: Val::Px(12.0),
            ..default()
        },
        // The game's own HUD is the default; `F3` shows this line.
        Visibility::Hidden,
    ));
    commands.spawn((
        LookToast,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(22.0),
            ..default()
        },
        TextColor(Color::srgb(0.95, 0.92, 0.85)),
        TextShadow::default(),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(48.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
        Visibility::Hidden,
    ));
}

/// The name of a look `F4` has just turned on, shown for [`TOAST_SECONDS`].
#[derive(Component)]
pub struct LookToast;

/// How long the look's name stays up.
pub const TOAST_SECONDS: f32 = 2.0;

/// Show the look's name when it changes, and hide it again after
/// [`TOAST_SECONDS`].
fn toast_look(
    time: Res<Time>,
    looks: Option<Res<Looks>>,
    mut left: Local<f32>,
    mut toasts: Query<(&mut Text, &mut Visibility), With<LookToast>>,
) {
    let Some(looks) = looks else {
        return;
    };
    if looks.is_changed() && !looks.is_added() {
        *left = TOAST_SECONDS;
        for (mut text, mut visibility) in &mut toasts {
            text.0 = format!("look: {}", looks.look().name);
            *visibility = Visibility::Inherited;
        }
        return;
    }
    if *left > 0.0 {
        *left -= time.delta_secs();
        if *left <= 0.0 {
            for (_, mut visibility) in &mut toasts {
                *visibility = Visibility::Hidden;
            }
        }
    }
}

fn loading_screen(
    mut commands: Commands,
    loading: Res<Loading>,
    screens: Query<(Entity, &Children), With<LoadingScreen>>,
    mut texts: Query<&mut Text, Without<HudLine>>,
    mut players: Query<&mut Player>,
    place: Option<Res<Place>>,
    hold: Option<Res<HoldForPipelines>>,
) {
    let place = place.map_or(Place::Settlement, |place| *place);
    // A piece whose pipeline is still being created is not drawn. With a
    // warm shader cache the last is created about as the last file loads;
    // with a cold one the grass's and the understory's took seconds longer,
    // and the place would have been walked before its grass came in.
    let compiled = hold.is_none_or(|hold| hold.0.0.load(Ordering::Relaxed));
    for (screen, children) in &screens {
        if loading.ready && compiled {
            // One line a probe can time a visit's wait by.
            info!(
                "loading: the {} is in, {} files",
                place.name(),
                loading.files
            );
            commands.entity(screen).despawn();
            for mut player in &mut players {
                player.controlled = true;
            }
            continue;
        }
        for &child in children {
            if let Ok(mut text) = texts.get_mut(child) {
                let line = if loading.ready {
                    format!("Loading the {}: its shaders", place.name())
                } else {
                    format!(
                        "Loading the {}: {} of {} files",
                        place.name(),
                        loading.loaded,
                        loading.files
                    )
                };
                if text.0 != line {
                    text.0 = line;
                }
            }
        }
    }
}

fn keys(
    mut commands: Commands,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    cameras: Query<(Entity, Has<NoPortalCulling>), With<SliceCamera>>,
    mut lines: Query<&mut Visibility, With<HudLine>>,
) {
    let Some(keys) = keys else {
        return;
    };
    if keys.just_pressed(KeyCode::KeyP) {
        for (camera, off) in &cameras {
            if off {
                commands.entity(camera).remove::<NoPortalCulling>();
            } else {
                commands.entity(camera).insert(NoPortalCulling);
            }
        }
    }
    if keys.just_pressed(KeyCode::F3) {
        for mut visibility in &mut lines {
            visibility.toggle_visible_hidden();
        }
    }
}

/// Thousands with commas, as the HUD prints counts.
fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// How often the line is written, seconds.
const EVERY: f32 = 0.25;

#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
#[allow(clippy::type_complexity, reason = "a Bevy query")]
fn write_line(
    time: Res<Time>,
    mut since: Local<f32>,
    mut frame: Local<f32>,
    day: Res<DayCycle>,
    weather: Res<Weather>,
    reach: Res<DoorInReach>,
    players: Query<&Player>,
    worlds: Query<&AshlarLoadedChunks>,
    pieces: Query<(
        &AshlarPiece,
        &ViewVisibility,
        &InheritedVisibility,
        &ChildOf,
    )>,
    parents: Query<(Option<&ChildOf>, Has<AshlarBuilding>, Has<AshlarChunkReady>)>,
    culling_off: Query<(), (With<SliceCamera>, With<NoPortalCulling>)>,
    looks: Option<Res<Looks>>,
    mut lines: Query<&mut Text, With<HudLine>>,
) {
    let dt = time.delta_secs();
    *frame = if *frame == 0.0 {
        dt
    } else {
        *frame * 0.9 + dt * 0.1
    };
    *since += dt;
    if *since < EVERY {
        return;
    }
    *since = 0.0;
    let Some(player) = players.iter().next() else {
        return;
    };
    let at = player.walker.feet;
    let (near, far) = worlds.iter().fold((0, 0), |(n, f), chunks| {
        (n + chunks.active.len(), f + chunks.far.len())
    });
    let mut drawn = 0;
    let mut culled = HashSet::new();
    for (piece, view, inherited, parent) in &pieces {
        // A piece of a room the culler hid is still marked in view where a
        // light's shadow needs it; it is drawn into a shadow map, not here.
        drawn += usize::from(view.get() && inherited.get());
        let ZoneId::Room(room) = &piece.zone else {
            continue;
        };
        if inherited.get() {
            continue;
        }
        // The root is the piece's parent, or its joint's.
        let mut entity = parent.parent();
        for _ in 0..2 {
            let Ok((up, is_root, _)) = parents.get(entity) else {
                break;
            };
            if is_root {
                let revealed = up
                    .and_then(|chunk| parents.get(chunk.parent()).ok())
                    .is_some_and(|(_, _, ready)| ready);
                if revealed {
                    culled.insert((entity, room.clone()));
                }
                break;
            }
            let Some(up) = up else {
                break;
            };
            entity = up.parent();
        }
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "hours and minutes of a day"
    )]
    let clock = {
        let minutes = (day.hour * 60.0) as u32;
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    };
    let weather = if weather.level <= 0.0 {
        "dry".to_owned()
    } else if weather.level >= 1.0 {
        "storm".to_owned()
    } else {
        format!("storm {:.0}%", weather.level * 100.0)
    };
    let culling = if culling_off.is_empty() {
        format!("rooms culled {}", culled.len())
    } else {
        "portal culling off".to_owned()
    };
    let look = looks.map_or("", |looks| looks.look().name);
    let mut line = format!(
        "x {:.0} z {:.0} | near {near} far {far} | pieces drawn {} | {culling} | {clock} | {weather} | look {look} | {:.1} ms",
        at.x,
        at.z,
        grouped(drawn),
        *frame * 1000.0,
    );
    if player.flying {
        line.push_str(" | flying");
    }
    if let Some(door) = &reach.0 {
        let verb = if door.opens { "open" } else { "shut" };
        let _ = write!(line, " | E: {verb} {}", door.name);
    }
    for mut text in &mut lines {
        text.0.clone_from(&line);
    }
}
