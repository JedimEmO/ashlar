//! Interactive Bevy 0.20 Character Creator Studio for ashlar's people.
//!
//! Loads `assets/people/canonical.bodypack` from the workspace root. The status line
//! identifies the loaded pack or explains the fallback to the synthetic body.
//!
//! Controls:
//! - Left-drag: orbit camera | Scroll: zoom (automatically ignored over UI panel)
//! - Right-hand Creator Studio UI (`Tab` to hide/show): Body, Figure, Face, Look, Gear
//! - Hotkeys: `R` Randomize | `C` Camera | `L` LOD | `H` Hair | `B` Beard | `1/2/3` Gear |
//!   `Space` Anim | `F` Expression | `E` Export GLB

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
mod capture;
mod motion;
mod shown;
mod studio;
mod ui;

use std::{
    fs, io,
    num::NonZeroUsize,
    path::Path,
    sync::{Arc, Condvar, Mutex, mpsc},
};

use ashlar_people::{
    BodyPack, CharacterSpec, LodLevel, SliderDef, SpeciesTable, build_synthetic_pack,
    cooked::CookedDrawn, decode_body_pack,
};
use ashlar_people_bake::{PeopleDetail, PeopleWorkshop};
use ashlar_people_bevy::{
    AshlarPeoplePreviewPlugin, CharacterMaterialStores, ClothMaterial, ClothWind, ExpressionPreset,
    EyeMaterial, HairMaterial, PersonAnimation, SkinMaterial, StudioEnvironmentMap,
    spawn_preview_person,
};
use ashlar_people_cast::RoleTable;
use ashlar_people_gltf::{ExportExtras, export_glb_with_catalog};
use ashlar_people_skin::{
    HairStyle, PortraitMeshes, generate_eye_texture, generate_hair_textures,
    generate_skin_textures_cached,
};
use ashlar_people_wardrobe::{
    EquipmentLoadout, EquippedCharacter, OutfitPreset, WardrobeSpec, starter,
};
use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    picking::hover::Hovered,
    prelude::*,
    render::{
        RenderApp, RenderStartup, mesh::allocator::MeshAllocatorSettings, renderer::RenderDevice,
    },
};
use clap::Parser;
use ui::{
    CreatorPanelRoot, CreatorTab, HeroPreset, SavedPreset, UiAction, cycle_beard,
    default_studio_role_table, default_studio_spec, spawn_creator_ui, sync_creator_ui,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnimMode {
    Idle,
    Walk,
    Paused,
}

impl AnimMode {
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Idle => Self::Walk,
            Self::Walk => Self::Paused,
            Self::Paused => Self::Idle,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle (Breathe+Blink)",
            Self::Walk => "Walk",
            Self::Paused => "Paused",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CameraPreset {
    Portrait,
    Bust,
    FullBody,
}

impl CameraPreset {
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Portrait => Self::Bust,
            Self::Bust => Self::FullBody,
            Self::FullBody => Self::Portrait,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Portrait => "Portrait Close-Up",
            Self::Bust => "3/4 Studio Bust",
            Self::FullBody => "Full Body",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindMode {
    Calm,
    Breeze,
    Gusty,
}

impl WindMode {
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Calm => Self::Breeze,
            Self::Breeze => Self::Gusty,
            Self::Gusty => Self::Calm,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Calm => "Calm",
            Self::Breeze => "Studio Breeze",
            Self::Gusty => "Strong Gusts",
        }
    }

    pub(crate) const fn velocity(self) -> Vec3 {
        match self {
            Self::Calm => Vec3::new(0.10, 0.0, -0.25),
            Self::Breeze => Vec3::new(0.95, 0.0, -1.90),
            Self::Gusty => Vec3::new(2.60, 0.25, -4.40),
        }
    }
}

#[derive(Resource)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct ViewerState {
    workshop: Arc<PeopleWorkshop>,
    role_table: RoleTable,
    /// The species a person can be, from the game's table.
    species_table: SpeciesTable,
    /// The sliders the pack declares.
    pub(crate) pack_sliders: Vec<SliderDef>,
    seed: u64,
    pub(crate) spec: CharacterSpec,
    pub(crate) hair_style: HairStyle,
    pub(crate) wardrobe: WardrobeSpec,
    pub(crate) wind_mode: WindMode,
    pub(crate) show_weapons: bool,
    pub(crate) show_ui: bool,
    pub(crate) active_tab: CreatorTab,
    pub(crate) camera_preset: CameraPreset,
    pub(crate) anim_mode: AnimMode,
    pub(crate) expression: ExpressionPreset,
    pub(crate) current_root: Option<Entity>,
    /// The person on show, and the hair they were drawn with.
    current_equipped: Option<(EquippedCharacter, HairStyle)>,
    status_line: String,
}

/// A person made and drawn off the main thread, so slider edits never stall UI frames.
struct BakedStudioPayload {
    equipped: EquippedCharacter,
    hair: HairStyle,
    drawn: CookedDrawn,
}

/// What a bake is asked to make.
struct BakeJob {
    spec: CharacterSpec,
    hair: HairStyle,
    wardrobe: WardrobeSpec,
    loadout: EquipmentLoadout,
}

type BakeResult = (u64, Result<BakedStudioPayload, String>);

/// The one thread that bakes the studio's person, and the newest bake it is asked for.
///
/// A job waits in one slot and a newer job replaces it, so however fast the sliders move
/// one bake runs at a time and a superseded one that has not started never does.
struct BakeWorker {
    next: Arc<(Mutex<Option<(u64, BakeJob)>>, Condvar)>,
    done: Mutex<mpsc::Receiver<BakeResult>>,
}

impl BakeWorker {
    fn start(workshop: Arc<PeopleWorkshop>) -> Self {
        let next: Arc<(Mutex<Option<(u64, BakeJob)>>, Condvar)> = Arc::default();
        let (tx, done) = mpsc::channel();
        let slot = Arc::clone(&next);
        let spawned = std::thread::Builder::new()
            .name("studio-bake".into())
            .spawn(move || {
                loop {
                    let (lock, ready) = &*slot;
                    let Ok(mut waiting) = lock.lock() else {
                        return;
                    };
                    while waiting.is_none() {
                        let Ok(woken) = ready.wait(waiting) else {
                            return;
                        };
                        waiting = woken;
                    }
                    let Some((generation, job)) = waiting.take() else {
                        continue;
                    };
                    drop(waiting);
                    // A bake that panics is reported, and the thread lives for the next.
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        bake_studio_payload(&workshop, &job)
                    }))
                    .unwrap_or_else(|_| Err("the bake panicked".to_owned()));
                    if tx.send((generation, result)).is_err() {
                        return;
                    }
                }
            });
        if let Err(err) = spawned {
            warn!("the studio's bake thread did not start: {err}");
        }
        Self {
            next,
            done: Mutex::new(done),
        }
    }

    /// Asks for `job`, in place of any job still waiting.
    fn ask(&self, generation: u64, job: BakeJob) {
        let (lock, ready) = &*self.next;
        if let Ok(mut waiting) = lock.lock() {
            *waiting = Some((generation, job));
            ready.notify_one();
        }
    }

    /// The newest result finished since the last look, if any.
    fn newest(&self) -> Option<BakeResult> {
        let done = self.done.lock().ok()?;
        done.try_iter().last()
    }
}

/// Debounce and background bake state for interactive studio edits.
#[derive(Resource, Default)]
struct PendingRebuild {
    /// Time remaining before launching a debounced background bake.
    debounce_secs: Option<f32>,
    /// The generation of the newest bake asked for; a result of an older one is dropped.
    generation: u64,
    /// The bake thread, started with the first background bake.
    worker: Option<BakeWorker>,
}

/// Bundled Bevy asset stores for spawning characters without hitting Bevy's 16-param system limit.
#[derive(bevy::ecs::system::SystemParam)]
struct StudioStores<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    skin_materials: ResMut<'w, Assets<SkinMaterial>>,
    hair_materials: ResMut<'w, Assets<HairMaterial>>,
    eye_materials: ResMut<'w, Assets<EyeMaterial>>,
    cloth_materials: ResMut<'w, Assets<ClothMaterial>>,
    ibp: ResMut<'w, Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>,
}

impl StudioStores<'_> {
    fn as_material_stores(&mut self) -> CharacterMaterialStores<'_> {
        CharacterMaterialStores {
            meshes: &mut self.meshes,
            images: &mut self.images,
            standard: &mut self.materials,
            skin: &mut self.skin_materials,
            hair: &mut self.hair_materials,
            eye: &mut self.eye_materials,
            cloth: &mut self.cloth_materials,
            inverse_bindposes: &mut self.ibp,
        }
    }
}

/// Interactive slider debounce window (seconds).
const REBUILD_DEBOUNCE_SECS: f32 = 0.09;

#[derive(Component, Clone, Copy)]
pub(crate) struct OrbitCamera {
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) distance: f32,
    pub(crate) target: Vec3,
}

impl OrbitCamera {
    /// Distance at which `frame_height` metres fill the frame top to bottom.
    fn distance_for(frame_height: f32) -> f32 {
        0.5 * frame_height / (0.5 * studio::LENS_FOV).tan()
    }

    /// Head and neck.
    fn portrait(height_m: f32) -> Self {
        Self {
            yaw: -0.14,
            pitch: 0.02,
            distance: Self::distance_for(0.42),
            target: Vec3::new(0.0, height_m * 0.915, 0.02),
        }
    }

    /// Head to mid-chest.
    fn bust(height_m: f32) -> Self {
        Self {
            yaw: -0.24,
            pitch: 0.05,
            distance: Self::distance_for(0.78),
            target: Vec3::new(0.0, height_m * 0.84, 0.0),
        }
    }

    /// The whole figure with room above the head.
    pub(crate) fn full_body(height_m: f32) -> Self {
        Self {
            yaw: -0.28,
            pitch: 0.07,
            distance: Self::distance_for(height_m * 1.22),
            target: Vec3::new(0.0, height_m * 0.52, 0.0),
        }
    }

    pub(crate) fn transform(&self) -> Transform {
        let offset = Vec3::new(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        ) * self.distance;
        Transform::from_translation(self.target + offset).looking_at(self.target, Vec3::Y)
    }
}

/// How many threads a bake of the studio's person may take. The studio is a window to
/// keep responsive while it bakes, on a machine that may be doing other things.
const BAKE_THREADS: NonZeroUsize = NonZeroUsize::new(4).expect("four is not zero");

#[derive(Resource, Default)]
pub(crate) struct PendingUiActions(pub(crate) Vec<UiAction>);

#[derive(Component)]
struct HudText;

fn main() {
    let cli = capture::StudioCli::parse();
    let capture = cli.capture_request();
    let clip_override = cli.clip_override();
    let mut app = App::new();
    shown::register(&mut app, &cli);
    if let Some(request) = capture {
        // Offscreen run: no window, render to an image, save it and exit.
        app.add_plugins((
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: bevy::window::ExitCondition::DontExit,
                    ..default()
                })
                .set(bevy::render::RenderPlugin {
                    // A still must not be saved before its pipelines exist.
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>(),
            bevy::app::ScheduleRunnerPlugin::run_loop(std::time::Duration::from_millis(16)),
        ))
        .insert_resource(request)
        .add_systems(Startup, capture::retarget_camera.after(setup_scene))
        .add_systems(Update, capture::drive_capture.after(handle_creator_ui));
    } else {
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "ashlar's people — Character Creator Studio (Bevy 0.20)".into(),
                ..default()
            }),
            ..default()
        }));
    }
    app.insert_resource(cli)
        .add_plugins(AshlarPeoplePreviewPlugin)
        .init_resource::<PendingUiActions>()
        .init_resource::<PendingRebuild>()
        .add_observer(on_ui_click)
        .add_observer(ui::on_slider_track_click)
        .add_systems(Startup, (setup_scene, motion::load_takes))
        .add_systems(
            Update,
            (
                (
                    handle_controls,
                    handle_creator_ui,
                    poll_background_rebuild,
                    motion::give_clips,
                    motion::hold_override,
                )
                    .chain(),
                update_orbit_camera,
                update_hud,
                sync_creator_ui,
                ui::tint_hovered_buttons,
            ),
        );
    if let Some(clip) = clip_override {
        app.insert_resource(clip);
    }
    studio::configure(&mut app);
    shown::configure(&mut app);
    app.sub_app_mut(RenderApp)
        .add_systems(RenderStartup, cap_mesh_slabs);
    app.run();
}

fn cap_mesh_slabs(device: Res<RenderDevice>, mut allocator: ResMut<MeshAllocatorSettings>) {
    // Bevy binds the whole morph slab. Rebuilding a character can grow the shared
    // buffer past the binding limit even when each character fits individually.
    let limit = device.limits().max_storage_buffer_binding_size;
    if limit > 0 {
        let size = &mut allocator.slab_allocator_settings.max_slab_size;
        *size = (*size).min(limit);
    }
}

fn on_ui_click(
    mut click: On<PointerClick>,
    actions: Query<&UiAction>,
    mut pending: ResMut<PendingUiActions>,
) {
    if click.button == PointerButton::Primary
        && let Ok(action) = actions.get(click.entity)
    {
        pending.0.push(action.clone());
        click.propagate(false);
    }
}

fn load_best_pack(custom: Option<&Path>) -> (BodyPack, String) {
    let default_path = Path::new("assets/people/canonical.bodypack");
    let path = custom.unwrap_or(default_path);
    let result = fs::read(path).and_then(|bytes| {
        decode_body_pack(&bytes).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    });
    match result {
        Ok(pack) => {
            let message = format!("Loaded {} ({} morph targets)", pack.name, pack.morphs.len());
            (pack, message)
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => (
            build_synthetic_pack(),
            "Using built-in synthetic pack (run ashlar-people-packer pack-anny or pass --pack)"
                .into(),
        ),
        Err(err) => {
            let message = format!(
                "Using synthetic pack. Could not load {}: {err}",
                path.display()
            );
            warn!("{message}");
            (build_synthetic_pack(), message)
        }
    }
}

/// The template game's species table, which the studio reads when given no other.
const DEFAULT_SPECIES_TABLE: &str = "examples/integration-content/species.ron";

/// The species table at `custom`, or the template game's, or the library's human alone
/// when neither reads. The second value names what was read, and any control a species
/// sets that neither the library nor the pack knows.
fn load_species_table(custom: Option<&Path>, sliders: &[SliderDef]) -> (SpeciesTable, String) {
    let path = custom.unwrap_or(Path::new(DEFAULT_SPECIES_TABLE));
    let read = fs::read_to_string(path)
        .map_err(|err| err.to_string())
        .and_then(|text| {
            if path.extension().is_some_and(|e| e == "json") {
                serde_json::from_str::<SpeciesTable>(&text).map_err(|err| err.to_string())
            } else {
                ron::from_str::<SpeciesTable>(&text).map_err(|err| err.to_string())
            }
        });
    match read {
        Ok(mut table) => {
            if table.get("human").is_none() {
                table.species.insert(0, ashlar_people::Species::human());
            }
            let names: Vec<&str> = sliders.iter().map(|s| s.name.as_str()).collect();
            let unknown: Vec<String> = table
                .species
                .iter()
                .flat_map(|species| {
                    species
                        .unknown_controls(&names)
                        .into_iter()
                        .map(|name| format!("{}:{name}", species.key))
                })
                .collect();
            let mut message = format!("{} species from {}", table.species.len(), path.display());
            if !unknown.is_empty() {
                message = format!(
                    "{message}; controls this pack lacks: {}",
                    unknown.join(", ")
                );
                warn!("{message}");
            }
            (table, message)
        }
        Err(err) => {
            if custom.is_some() {
                warn!("Could not read species table {}: {err}", path.display());
            }
            (SpeciesTable::human_only(), "human only".to_owned())
        }
    }
}

fn load_role_table(custom: Option<&Path>) -> RoleTable {
    let Some(path) = custom else {
        return default_studio_role_table();
    };
    let Ok(text) = fs::read_to_string(path) else {
        warn!(
            "Could not read cast table {}; using studio defaults",
            path.display()
        );
        return default_studio_role_table();
    };
    if path.extension().is_some_and(|e| e == "json") {
        serde_json::from_str(&text).unwrap_or_else(|err| {
            warn!("Invalid JSON cast table {}: {err}", path.display());
            default_studio_role_table()
        })
    } else {
        ron::from_str(&text).unwrap_or_else(|err| {
            warn!("Invalid RON cast table {}: {err}", path.display());
            default_studio_role_table()
        })
    }
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn setup_scene(
    mut commands: Commands,
    cli: Res<capture::StudioCli>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut skin_materials: ResMut<Assets<SkinMaterial>>,
    mut hair_materials: ResMut<Assets<HairMaterial>>,
    mut eye_materials: ResMut<Assets<EyeMaterial>>,
    mut cloth_materials: ResMut<Assets<ClothMaterial>>,
    mut ibp: ResMut<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>,
    mut cloth_wind: ResMut<ClothWind>,
    studio_env: Res<StudioEnvironmentMap>,
) {
    let (pack, load_msg) = load_best_pack(cli.pack.as_deref());
    // Portrait detail: a 4096 skin map, the face covering a sixth of it, resolves pores,
    // brows and lips in a close-up.
    let workshop =
        Arc::new(PeopleWorkshop::new(pack, PeopleDetail::PORTRAIT).with_threads(BAKE_THREADS));
    let role_table = load_role_table(cli.cast_table.as_deref());
    let pack_sliders = workshop.pack().sliders.clone();
    let (species_table, species_msg) =
        load_species_table(cli.species_table.as_deref(), &pack_sliders);
    let load_msg = format!("{load_msg}; {species_msg}");
    let (spec, initial_hair) = HeroPreset::Warden.build();
    let initial_wardrobe = OutfitPreset::Traveler.build();
    let initial_wind = WindMode::Breeze;
    cloth_wind.velocity = initial_wind.velocity();

    studio::spawn(
        &mut commands,
        &mut meshes,
        &mut materials,
        studio_env.cubemap.clone(),
        spec.phenotype.height_m,
    );

    // Status line, bottom left.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(14.0),
                left: Val::Px(14.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.075, 0.073, 0.072, 0.8)),
        ))
        .with_child((
            Text::new(""),
            TextFont {
                font_size: FontSize::Px(11.5),
                ..default()
            },
            TextColor(Color::srgb(0.78, 0.76, 0.73)),
            HudText,
        ));

    // Spawn collapsible right-hand Character Creator Studio UI (open on Gear & Wardrobe tab)
    spawn_creator_ui(&mut commands, CreatorTab::Gear, &pack_sliders);

    let mut state = ViewerState {
        workshop,
        role_table,
        species_table,
        pack_sliders,
        seed: spec.seed,
        spec,
        hair_style: initial_hair,
        wardrobe: initial_wardrobe,
        wind_mode: initial_wind,
        show_weapons: false,
        show_ui: true,
        active_tab: CreatorTab::Gear,
        camera_preset: CameraPreset::FullBody,
        anim_mode: AnimMode::Idle,
        expression: ExpressionPreset::NaturalBlink,
        current_root: None,
        current_equipped: None,
        status_line: load_msg,
    };
    let mut stores = CharacterMaterialStores {
        meshes: &mut meshes,
        images: &mut images,
        standard: &mut materials,
        skin: &mut skin_materials,
        hair: &mut hair_materials,
        eye: &mut eye_materials,
        cloth: &mut cloth_materials,
        inverse_bindposes: &mut ibp,
    };
    rebuild_character(&mut state, &mut commands, &mut stores);
    commands.insert_resource(state);
}

fn build_extra_loadout(state: &ViewerState) -> EquipmentLoadout {
    let mut loadout = EquipmentLoadout::default();
    if state.show_weapons {
        loadout.attachments.push(starter::starter_longsword());
        loadout.attachments.push(starter::starter_kite_shield());
    }
    loadout
}

fn apply_camera_preset(preset: CameraPreset, height_m: f32, cams: &mut Query<&mut OrbitCamera>) {
    for mut cam in cams.iter_mut() {
        *cam = match preset {
            CameraPreset::Portrait => OrbitCamera::portrait(height_m),
            CameraPreset::Bust => OrbitCamera::bust(height_m),
            CameraPreset::FullBody => OrbitCamera::full_body(height_m),
        };
    }
}

fn bake_job(state: &ViewerState) -> BakeJob {
    BakeJob {
        spec: state.spec.clone(),
        hair: state.hair_style,
        wardrobe: state.wardrobe.clone(),
        loadout: build_extra_loadout(state),
    }
}

/// The person `job` asks for, dressed and drawn as the cook draws them.
fn bake_studio_payload(
    workshop: &PeopleWorkshop,
    job: &BakeJob,
) -> Result<BakedStudioPayload, String> {
    let equipped = workshop
        .dress_with(&job.spec, &job.wardrobe, &job.loadout)
        .map_err(|err| err.to_string())?;
    let drawn = workshop
        .drawn_whole(&equipped, job.hair)
        .map_err(|err| err.to_string())?;
    Ok(BakedStudioPayload {
        equipped,
        hair: job.hair,
        drawn,
    })
}

fn apply_baked_payload(
    state: &mut ViewerState,
    commands: &mut Commands,
    stores: &mut CharacterMaterialStores<'_>,
    payload: BakedStudioPayload,
) {
    if let Some(old) = state.current_root.take() {
        commands.entity(old).despawn();
    }
    let BakedStudioPayload {
        equipped,
        hair,
        drawn,
    } = payload;
    let spawned = spawn_preview_person(commands, stores, &equipped, &drawn, Transform::IDENTITY);
    commands.entity(spawned.root).insert(PersonAnimation {
        playing: state.anim_mode != AnimMode::Paused,
        clip: (state.anim_mode == AnimMode::Walk).then(|| "walk".to_owned()),
        time: 0.0,
        leaving: None,
        look: Vec2::ZERO,
        look_over_clip: 0.0,
        expression: state.expression,
    });
    state.current_root = Some(spawned.root);
    state.current_equipped = Some((equipped, hair));
}

fn rebuild_character(
    state: &mut ViewerState,
    commands: &mut Commands,
    stores: &mut CharacterMaterialStores<'_>,
) {
    match bake_studio_payload(&state.workshop, &bake_job(state)) {
        Ok(payload) => apply_baked_payload(state, commands, stores, payload),
        Err(err) => {
            state.status_line = format!("Build error: {err}");
        }
    }
}

fn launch_background_rebuild(state: &ViewerState, pending: &mut PendingRebuild) {
    pending.generation = pending.generation.wrapping_add(1);
    let worker = pending
        .worker
        .get_or_insert_with(|| BakeWorker::start(Arc::clone(&state.workshop)));
    worker.ask(pending.generation, bake_job(state));
}

fn poll_background_rebuild(
    time: Res<Time>,
    mut pending: ResMut<PendingRebuild>,
    mut state: ResMut<ViewerState>,
    mut commands: Commands,
    mut stores: StudioStores<'_>,
) {
    if let Some(remaining) = pending.debounce_secs.as_mut() {
        *remaining -= time.delta_secs();
        if *remaining <= 0.0 {
            pending.debounce_secs = None;
            launch_background_rebuild(&state, &mut pending);
        }
    }
    let Some((generation, result)) = pending.worker.as_ref().and_then(BakeWorker::newest) else {
        return;
    };
    if generation != pending.generation {
        return;
    }
    match result {
        Ok(payload) => {
            let mut mat_stores = stores.as_material_stores();
            apply_baked_payload(&mut state, &mut commands, &mut mat_stores, payload);
        }
        Err(err) => {
            state.status_line = format!("Build error: {err}");
        }
    }
}

fn export_current_glb(state: &mut ViewerState) {
    let Some((equipped, hair)) = &state.current_equipped else {
        return;
    };
    let workshop = &state.workshop;
    let spec = &equipped.character.spec;
    let look = &spec.appearance;
    let detail = workshop.detail();
    let skin = generate_skin_textures_cached(
        workshop.skin_cache(),
        look,
        equipped.character.eyes,
        spec.phenotype.age,
        spec.seed,
    );
    let eye = generate_eye_texture(look, detail.eye);
    let hair_maps = generate_hair_textures(look, detail.hair);
    let portrait = PortraitMeshes::build(
        &equipped.character,
        &workshop.pack().mesh,
        *hair,
        equipped.hair_clip_mode,
    );
    let extra_meshes = portrait.into_meshes();
    let extras = ExportExtras {
        skin_textures: Some(&skin),
        eye_texture: Some(&eye),
        hair_texture: Some(&hair_maps.albedo),
        extra_skinned_meshes: &extra_meshes,
    };
    match export_glb_with_catalog(equipped, &extras, workshop.fabrics()) {
        Ok(bytes) => {
            let _ = fs::create_dir_all("out");
            match fs::write("out/character.glb", &bytes) {
                Ok(()) => {
                    state.status_line = format!(
                        "Exported out/character.glb ({:.2} MB with embedded PNG textures)",
                        (bytes.len() as f64) / (1024.0 * 1024.0)
                    );
                }
                Err(e) => state.status_line = format!("Write error: {e}"),
            }
        }
        Err(e) => state.status_line = format!("GLB export error: {e}"),
    }
}

fn save_json_preset(state: &mut ViewerState) {
    let preset = SavedPreset {
        spec: state.spec.clone(),
        hair_style: state.hair_style,
        wardrobe: state.wardrobe.clone(),
        show_weapons: state.show_weapons,
    };
    match serde_json::to_string_pretty(&preset) {
        Ok(json) => {
            let _ = fs::create_dir_all("out");
            match fs::write("out/preset.json", json) {
                Ok(()) => state.status_line = "Saved character preset → out/preset.json".into(),
                Err(e) => state.status_line = format!("Preset write error: {e}"),
            }
        }
        Err(e) => state.status_line = format!("Preset serialize error: {e}"),
    }
}

fn load_json_preset(state: &mut ViewerState) -> bool {
    if let Ok(text) = fs::read_to_string("out/preset.json") {
        match serde_json::from_str::<SavedPreset>(&text) {
            Ok(preset) => {
                state.spec = preset.spec;
                state.hair_style = preset.hair_style;
                state.wardrobe = preset.wardrobe;
                state.show_weapons = preset.show_weapons;
                state.status_line = "Loaded character preset ← out/preset.json".into();
                true
            }
            Err(e) => {
                state.status_line = format!("Preset parse error: {e}");
                false
            }
        }
    } else {
        state.status_line = "No out/preset.json found yet — click Save JSON first!".into();
        false
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn handle_creator_ui(
    mut pending: ResMut<PendingUiActions>,
    mut rebuild: ResMut<PendingRebuild>,
    capturing: Option<Res<capture::CaptureRequest>>,
    mut state: ResMut<ViewerState>,
    mut commands: Commands,
    mut stores: StudioStores<'_>,
    mut cloth_wind: ResMut<ClothWind>,
    mut anims: Query<&mut PersonAnimation>,
    mut cams: Query<&mut OrbitCamera>,
) {
    if pending.0.is_empty() {
        return;
    }
    let mut needs_rebuild = false;
    let mut debounced = true;
    for action in pending.0.drain(..) {
        match action {
            UiAction::SelectTab(tab) => state.active_tab = tab,
            UiAction::SliderStep(id, dir) => {
                let ViewerState {
                    spec, pack_sliders, ..
                } = &mut *state;
                id.step(spec, pack_sliders, dir);
                needs_rebuild = true;
            }
            UiAction::SliderSet(id, fraction) => {
                let ViewerState {
                    spec, pack_sliders, ..
                } = &mut *state;
                id.set_fraction(spec, pack_sliders, fraction);
                needs_rebuild = true;
            }
            UiAction::SetSpecies(key) => {
                if let Some(species) = state.species_table.get(&key).cloned() {
                    species.adopt(&mut state.spec);
                    apply_camera_preset(
                        state.camera_preset,
                        state.spec.phenotype.height_m,
                        &mut cams,
                    );
                    state.status_line = format!("Species: {}", species.label);
                    needs_rebuild = true;
                    debounced = false;
                } else {
                    state.status_line = format!("Unknown species `{key}` in the species table");
                }
            }
            UiAction::CycleSpecies => {
                let table = &state.species_table.species;
                let current = state
                    .spec
                    .species
                    .as_ref()
                    .and_then(|own| table.iter().position(|s| s.key == own.key))
                    .unwrap_or(0);
                if let Some(next) = table.get((current + 1) % table.len().max(1)).cloned() {
                    next.adopt(&mut state.spec);
                    apply_camera_preset(
                        state.camera_preset,
                        state.spec.phenotype.height_m,
                        &mut cams,
                    );
                    state.status_line = format!("Species: {}", next.label);
                    needs_rebuild = true;
                    debounced = false;
                }
            }
            UiAction::Undress => {
                state.wardrobe = bare_wardrobe();
                state.status_line = "No clothes".into();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::ApplyBase(base) => {
                let species = state.spec.species.take();
                state.spec.sculpt_overrides.clear();
                base.apply(&mut state.spec);
                state.spec.appearance.beard = ashlar_people::BeardStyle::CleanShaven;
                if let Some(species) = species {
                    species.adopt(&mut state.spec);
                }
                apply_camera_preset(
                    state.camera_preset,
                    state.spec.phenotype.height_m,
                    &mut cams,
                );
                state.status_line = format!("Adult {base:?} base");
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleHair => {
                state.hair_style = state.hair_style.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleBeard => {
                let b = cycle_beard(&mut state.spec);
                state.status_line = format!("Facial hair: {}", b.label());
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::SetHairColor(rgb) => {
                state.spec.appearance.hair_color = rgb;
                needs_rebuild = true;
            }
            UiAction::SetEyeColor(rgb) => {
                state.spec.appearance.eye_color = rgb;
                needs_rebuild = true;
            }
            UiAction::ApplyOutfitPreset(preset) => {
                state.wardrobe = preset.build();
                state.status_line = format!("Equipped outfit preset: {preset:?}");
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::ToggleHat => {
                state.wardrobe.hat = state
                    .wardrobe
                    .hat
                    .is_none()
                    .then(ashlar_people_wardrobe::BrimHatPattern::default);
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleTorso => {
                state.wardrobe.torso = state.wardrobe.torso.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleLegs => {
                state.wardrobe.legs = state.wardrobe.legs.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleCloak => {
                state.wardrobe.cloak = state.wardrobe.cloak.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleArmor => {
                state.wardrobe.armor = state.wardrobe.armor.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleGuards => {
                use ashlar_people_wardrobe::PauldronPattern;
                if let Some(cut) = state.wardrobe.pauldron_pattern() {
                    state.wardrobe.pauldrons = Some(if cut == PauldronPattern::heavy() {
                        PauldronPattern::compact()
                    } else {
                        PauldronPattern::heavy()
                    });
                    needs_rebuild = true;
                    debounced = false;
                }
            }
            UiAction::CycleBelt => {
                state.wardrobe.belt = state.wardrobe.belt.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleHands => {
                state.wardrobe.hands = state.wardrobe.hands.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleFootwear => {
                state.wardrobe.footwear = state.wardrobe.footwear.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleMetal => {
                state.wardrobe.metal = state.wardrobe.metal.next();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleWind => {
                state.wind_mode = state.wind_mode.next();
                cloth_wind.velocity = state.wind_mode.velocity();
                state.status_line = format!("Cloth wind: {}", state.wind_mode.label());
            }
            UiAction::SetPrimaryDye(rgb) => {
                state.wardrobe.primary_dye = rgb;
                needs_rebuild = true;
            }
            UiAction::SetCloakDye(rgb) => {
                state.wardrobe.cloak_dye = rgb;
                needs_rebuild = true;
            }
            UiAction::ToggleWeapons => {
                state.show_weapons = !state.show_weapons;
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::ToggleLod => {
                state.spec.lod = if state.spec.lod == LodLevel::Lod0Hero {
                    LodLevel::Lod1Gameplay
                } else {
                    LodLevel::Lod0Hero
                };
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::CycleCamera => {
                state.camera_preset = state.camera_preset.next();
                apply_camera_preset(
                    state.camera_preset,
                    state.spec.phenotype.height_m,
                    &mut cams,
                );
            }
            UiAction::CycleAnim => {
                state.anim_mode = state.anim_mode.next();
                for mut a in &mut anims {
                    a.playing = state.anim_mode != AnimMode::Paused;
                    a.clip = (state.anim_mode == AnimMode::Walk).then(|| "walk".to_owned());
                }
            }
            UiAction::CycleExpression => {
                state.expression = state.expression.next();
                for mut a in &mut anims {
                    a.expression = state.expression;
                }
            }
            UiAction::Randomize => {
                state.seed = state.seed.wrapping_add(1);
                let prev_lod = state.spec.lod;
                let species = state.spec.species.take();
                state.spec = CharacterSpec::random(state.seed);
                state.spec.lod = prev_lod;
                if let Some(species) = species {
                    species.adopt(&mut state.spec);
                }
                state.status_line = format!(
                    "Randomized seed={} (h={:.2}m, age={:.0}, beard={})",
                    state.seed,
                    state.spec.phenotype.height_m,
                    state.spec.phenotype.age,
                    state.spec.appearance.beard.label()
                );
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::ResetSpec => {
                let species = state.spec.species.take();
                state.spec = default_studio_spec();
                if let Some(species) = species {
                    species.adopt(&mut state.spec);
                }
                state.hair_style = HairStyle::ShortCrop;
                state.wardrobe = WardrobeSpec::default();
                state.status_line = "Reset to studio baseline".into();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::ApplyHeroPreset(preset) => {
                let (spec, hair) = preset.build();
                let species = state.spec.species.take();
                state.spec = spec;
                if let Some(species) = species {
                    species.adopt(&mut state.spec);
                }
                state.hair_style = hair;
                state.wardrobe = preset.outfit();
                apply_camera_preset(
                    state.camera_preset,
                    state.spec.phenotype.height_m,
                    &mut cams,
                );
                state.status_line = format!("Loaded hero & outfit: {}", preset.label());
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::ApplyCast(seed, role) => {
                if let Some(person) = state.role_table.cast(seed, &role) {
                    let species = state.spec.species.take();
                    state.spec = person.spec;
                    if let Some(species) = species {
                        species.adopt(&mut state.spec);
                    }
                    state.hair_style = person.hair;
                    state.wardrobe = person.wardrobe;
                    apply_camera_preset(
                        state.camera_preset,
                        state.spec.phenotype.height_m,
                        &mut cams,
                    );
                    state.status_line = format!("Cast {role} from seed {seed}");
                    needs_rebuild = true;
                    debounced = false;
                } else {
                    state.status_line = format!("Unknown role `{role}` in active RoleTable");
                }
            }
            UiAction::SavePreset => save_json_preset(&mut state),
            UiAction::LoadPreset => {
                if load_json_preset(&mut state) {
                    needs_rebuild = true;
                    debounced = false;
                }
            }
            UiAction::ExportGlb => export_current_glb(&mut state),
        }
    }

    if needs_rebuild {
        if capturing.is_some() {
            // Headless captures bake synchronously so settle frame counts remain deterministic.
            let mut mat_stores = stores.as_material_stores();
            rebuild_character(&mut state, &mut commands, &mut mat_stores);
        } else if debounced {
            rebuild.debounce_secs = Some(REBUILD_DEBOUNCE_SECS);
        } else {
            rebuild.debounce_secs = None;
            launch_background_rebuild(&state, &mut rebuild);
        }
    }
}

/// A wardrobe with no garment in it.
fn bare_wardrobe() -> WardrobeSpec {
    use ashlar_people_wardrobe::{
        ArmorStyle, BeltStyle, CloakStyle, FootwearStyle, HandStyle, LegStyle, TorsoStyle,
    };
    WardrobeSpec {
        torso: TorsoStyle::None,
        legs: LegStyle::None,
        belt: BeltStyle::None,
        footwear: FootwearStyle::None,
        cloak: CloakStyle::None,
        armor: ArmorStyle::None,
        hands: HandStyle::None,
        pouch: None,
        hat: None,
        custom_slots: std::collections::BTreeMap::new(),
        ..WardrobeSpec::default()
    }
}

/// Keyboard shortcuts. Each one queues the action its button in the panel would.
fn handle_controls(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<ViewerState>,
    mut pending: ResMut<PendingUiActions>,
) {
    if keys.just_pressed(KeyCode::Tab) {
        state.show_ui = !state.show_ui;
    }
    for (key, action) in [
        (KeyCode::KeyR, UiAction::Randomize),
        (KeyCode::KeyL, UiAction::ToggleLod),
        (KeyCode::KeyH, UiAction::CycleHair),
        (KeyCode::KeyB, UiAction::CycleBeard),
        (KeyCode::KeyC, UiAction::CycleCamera),
        (KeyCode::Digit1, UiAction::CycleTorso),
        (KeyCode::Digit2, UiAction::CycleArmor),
        (KeyCode::Digit3, UiAction::CycleCloak),
        (KeyCode::Digit4, UiAction::ToggleWeapons),
        (KeyCode::KeyW, UiAction::CycleWind),
        (KeyCode::Space, UiAction::CycleAnim),
        (KeyCode::KeyF, UiAction::CycleExpression),
        (KeyCode::KeyE, UiAction::ExportGlb),
    ] {
        if keys.just_pressed(key) {
            pending.0.push(action);
        }
    }
}

fn update_orbit_camera(
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    state: Res<ViewerState>,
    panel_q: Query<&Hovered, With<CreatorPanelRoot>>,
    mut q: Query<(&mut OrbitCamera, &mut Transform, &Camera)>,
) {
    let ui_hovered = panel_q.iter().any(Hovered::get);

    for (mut orbit, mut tf, camera) in &mut q {
        if !ui_hovered && buttons.pressed(MouseButton::Left) {
            orbit.yaw -= motion.delta.x * 0.006;
            orbit.pitch = (orbit.pitch + motion.delta.y * 0.006).clamp(-1.1, 1.3);
        }
        if !ui_hovered && scroll.delta.y.abs() > 0.0 {
            // Zoom by a fraction of the distance, so a close-up and a wide shot feel alike.
            orbit.distance = (orbit.distance * (1.0 - scroll.delta.y * 0.08)).clamp(0.45, 8.5);
        }
        *tf = orbit.transform();

        // Centre the subject in the part of the frame the panel leaves free.
        if let Some(size) = camera.logical_viewport_size()
            && state.show_ui
            && size.x > ui::PANEL_FOOTPRINT_PX * 2.0
        {
            let half_width = orbit.distance * (0.5 * studio::LENS_FOV).tan() * size.x / size.y;
            let shift = half_width * ui::PANEL_FOOTPRINT_PX / size.x;
            let right = tf.right();
            tf.translation += right * shift;
        }
    }
}

fn update_hud(
    state: Res<ViewerState>,
    mut q: Query<(&mut Text, &ChildOf), With<HudText>>,
    mut badges: Query<&mut Node>,
) {
    let body_tris = state
        .current_equipped
        .as_ref()
        .map_or(0, |(e, _)| e.character.body_mesh.indices.len() / 3);
    let morph_count = state
        .current_equipped
        .as_ref()
        .map_or(0, |(e, _)| e.character.body_mesh.morph_targets.len());
    let lod_label = if state.spec.lod == LodLevel::Lod0Hero {
        "Hero mesh"
    } else {
        "Gameplay cage"
    };

    for (mut text, badge) in &mut q {
        if let Ok(mut node) = badges.get_mut(badge.parent()) {
            node.display = if state.show_ui {
                Display::Flex
            } else {
                Display::None
            };
        }
        text.0 = format!(
            "{}\n{lod_label}  |  {body_tris} body triangles  |  {morph_count} expression morphs  |  \
             drag to orbit, scroll to zoom",
            state.status_line
        );
    }
}
