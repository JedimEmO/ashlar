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
mod studio;
mod ui;

use std::{
    fs, io,
    path::Path,
    sync::{Arc, Mutex, mpsc},
};

use ashlar_people::{
    BakedMesh, BodyPack, CharacterSpec, LodLevel, build_synthetic_pack, decode_body_pack,
};
use ashlar_people_bevy::{
    AshlarPeopleWorkshopPlugin, CharacterMaterialStores, CharacterRenderAssets, ClothMaterial,
    ClothWind, ExpressionPreset, EyeMaterial, HairMaterial, PersonAnimation, SkinMaterial,
    StudioEnvironmentMap, spawn_equipped_character_styled,
};
use ashlar_people_cast::RoleTable;
use ashlar_people_gltf::{ExportExtras, export_glb_with_catalog};
use ashlar_people_skin::{
    CanonicalSkinCache, HairStyle, HairTextureSet, MaterialSynthCatalog, PortraitMeshes, RgbaImage,
    SkinTextureSet, generate_beard_card_atlas, generate_beard_texture, generate_eye_texture,
    generate_eyebrow_texture, generate_eyelash_texture, generate_hair_card_atlas,
    generate_hair_textures, generate_skin_textures_cached,
};
use ashlar_people_wardrobe::{
    EquipmentLoadout, EquipmentRegistry, EquippedCharacter, OutfitPreset, WardrobeSpec, starter,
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
    pack: Arc<BodyPack>,
    skin_cache: Arc<CanonicalSkinCache>,
    equipment_registry: Arc<EquipmentRegistry>,
    material_catalog: MaterialSynthCatalog,
    role_table: RoleTable,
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
    current_root: Option<Entity>,
    current_equipped: Option<EquippedCharacter>,
    current_skin_tex: Option<SkinTextureSet>,
    current_eye_tex: Option<RgbaImage>,
    current_hair_tex: Option<HairTextureSet>,
    current_extra_meshes: Vec<BakedMesh>,
    status_line: String,
}

/// CPU-only baked payload built off the main thread so slider edits never stall UI frames.
struct BakedStudioPayload {
    equipped: EquippedCharacter,
    skin_tex: SkinTextureSet,
    eye_tex: RgbaImage,
    lash_tex: RgbaImage,
    brow_tex: RgbaImage,
    hair_tex: HairTextureSet,
    beard_tex: HairTextureSet,
    hair_card_tex: HairTextureSet,
    beard_card_tex: HairTextureSet,
    portrait: PortraitMeshes,
}

/// Debounce and background bake state for interactive studio edits.
#[derive(Resource, Default)]
struct PendingRebuild {
    /// Time remaining before launching a debounced background bake.
    debounce_secs: Option<f32>,
    /// Generation counter so superseded background bakes are discarded cleanly.
    generation: u64,
    /// In-flight background bake worker channel (`Mutex` makes `Resource: Sync`).
    in_flight: Option<(
        u64,
        Mutex<mpsc::Receiver<Result<BakedStudioPayload, String>>>,
    )>,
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

/// Edge length of the baked skin maps. The face covers a sixth of the atlas, so a
/// portrait needs the large map to resolve pores, brows and lips.
const SKIN_MAP_SIZE: u32 = 4096;

#[derive(Resource, Default)]
pub(crate) struct PendingUiActions(pub(crate) Vec<UiAction>);

#[derive(Component)]
struct HudText;

fn main() {
    let cli = capture::StudioCli::parse();
    let capture = cli.capture_request();
    let clip_override = cli.clip_override();
    let mut app = App::new();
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
        .add_plugins(AshlarPeopleWorkshopPlugin::default())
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
    let skin_cache = Arc::new(CanonicalSkinCache::build(&pack.mesh, SKIN_MAP_SIZE));
    let pack = Arc::new(pack);
    let equipment_registry = Arc::new(EquipmentRegistry::with_builtins());
    let material_catalog = MaterialSynthCatalog::with_builtins();
    let role_table = load_role_table(cli.cast_table.as_deref());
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
    spawn_creator_ui(&mut commands, CreatorTab::Gear);

    let mut state = ViewerState {
        pack,
        skin_cache,
        equipment_registry,
        material_catalog,
        role_table,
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
        current_skin_tex: None,
        current_eye_tex: None,
        current_hair_tex: None,
        current_extra_meshes: Vec::new(),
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

fn bake_studio_payload(
    pack: &BodyPack,
    skin_cache: &CanonicalSkinCache,
    registry: &EquipmentRegistry,
    spec: &CharacterSpec,
    hair_style: HairStyle,
    wardrobe: &WardrobeSpec,
    extra_loadout: &EquipmentLoadout,
) -> Result<BakedStudioPayload, String> {
    let equipped = registry
        .assemble_wardrobe(pack, spec, wardrobe, extra_loadout)
        .map_err(|err| err.to_string())?;
    let skin_tex = generate_skin_textures_cached(
        skin_cache,
        &spec.appearance,
        equipped.character.eyes,
        spec.phenotype.age,
        spec.seed,
    );
    let eye_tex = generate_eye_texture(&spec.appearance, 1024);
    let lash_tex = generate_eyelash_texture(&spec.appearance, 512);
    let brow_tex = generate_eyebrow_texture(&spec.appearance, 512);
    let hair_tex = generate_hair_textures(&spec.appearance, 512);
    let beard_tex = generate_beard_texture(&spec.appearance, 512);
    let hair_card_tex = generate_hair_card_atlas(&spec.appearance, 1024);
    let beard_card_tex = generate_beard_card_atlas(&spec.appearance, 1024);
    let portrait = PortraitMeshes::build(
        &equipped.character,
        &pack.mesh,
        hair_style,
        equipped.hair_clip_mode,
    );
    Ok(BakedStudioPayload {
        equipped,
        skin_tex,
        eye_tex,
        lash_tex,
        brow_tex,
        hair_tex,
        beard_tex,
        hair_card_tex,
        beard_card_tex,
        portrait,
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
        skin_tex,
        eye_tex,
        lash_tex,
        brow_tex,
        hair_tex,
        beard_tex,
        hair_card_tex,
        beard_card_tex,
        portrait,
    } = payload;

    let render_assets = CharacterRenderAssets {
        skin_textures: Some(&skin_tex),
        soft_hair_edges: true,
        simulate_cloth: true,
        garment_map_size: 1024,
        standard_materials_only: false,
        eye_texture: Some(&eye_tex),
        eye_mesh: portrait.eyes.as_ref(),
        eyelash_texture: Some(&lash_tex),
        eyelash_mesh: portrait.lashes.as_ref(),
        tear_meniscus_mesh: portrait.tears.as_ref(),
        eyebrow_texture: Some(&brow_tex),
        eyebrow_mesh: Some(&portrait.brows),
        hair_textures: Some(&hair_tex),
        hair_mesh: portrait.hair.as_ref(),
        hair_card_textures: Some(&hair_card_tex),
        hair_cards_mesh: portrait.hair_cards.as_ref(),
        beard_textures: Some(&beard_tex),
        beard_mesh: portrait.beard.as_ref(),
        beard_card_textures: Some(&beard_card_tex),
        beard_cards_mesh: portrait.beard_cards.as_ref(),
        material_catalog: Some(&state.material_catalog),
    };

    let spawned = spawn_equipped_character_styled(
        commands,
        stores,
        &equipped,
        &render_assets,
        Transform::IDENTITY,
    );
    commands.entity(spawned.root).insert(PersonAnimation {
        playing: state.anim_mode != AnimMode::Paused,
        clip: (state.anim_mode == AnimMode::Walk).then(|| "walk".to_owned()),
        time: 0.0,
        leaving: None,
        look: Vec2::ZERO,
        expression: state.expression,
    });

    state.current_root = Some(spawned.root);
    state.current_equipped = Some(equipped);
    state.current_skin_tex = Some(skin_tex);
    state.current_eye_tex = Some(eye_tex);
    state.current_hair_tex = Some(hair_tex);
    state.current_extra_meshes = portrait.into_meshes();
}

fn rebuild_character(
    state: &mut ViewerState,
    commands: &mut Commands,
    stores: &mut CharacterMaterialStores<'_>,
) {
    let extra_loadout = build_extra_loadout(state);
    match bake_studio_payload(
        &state.pack,
        &state.skin_cache,
        &state.equipment_registry,
        &state.spec,
        state.hair_style,
        &state.wardrobe,
        &extra_loadout,
    ) {
        Ok(payload) => apply_baked_payload(state, commands, stores, payload),
        Err(err) => {
            state.status_line = format!("Build error: {err}");
        }
    }
}

fn launch_background_rebuild(state: &ViewerState, pending: &mut PendingRebuild) {
    pending.generation = pending.generation.wrapping_add(1);
    let generation = pending.generation;
    let pack = Arc::clone(&state.pack);
    let skin_cache = Arc::clone(&state.skin_cache);
    let registry = Arc::clone(&state.equipment_registry);
    let spec = state.spec.clone();
    let hair_style = state.hair_style;
    let wardrobe = state.wardrobe.clone();
    let extra_loadout = build_extra_loadout(state);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = bake_studio_payload(
            &pack,
            &skin_cache,
            &registry,
            &spec,
            hair_style,
            &wardrobe,
            &extra_loadout,
        );
        let _ = tx.send(result);
    });
    pending.in_flight = Some((generation, Mutex::new(rx)));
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

    let recv = {
        let Some((generation, rx)) = pending.in_flight.as_ref() else {
            return;
        };
        let generation = *generation;
        let Ok(guard) = rx.lock() else {
            pending.in_flight = None;
            return;
        };
        (generation, guard.try_recv())
    };
    match recv {
        (generation, Ok(result)) => {
            pending.in_flight = None;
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
        (_, Err(mpsc::TryRecvError::Empty)) => {}
        (_, Err(mpsc::TryRecvError::Disconnected)) => {
            pending.in_flight = None;
        }
    }
}

fn export_current_glb(state: &mut ViewerState) {
    let Some(equipped) = &state.current_equipped else {
        return;
    };
    let extras = ExportExtras {
        skin_textures: state.current_skin_tex.as_ref(),
        eye_texture: state.current_eye_tex.as_ref(),
        hair_texture: state.current_hair_tex.as_ref().map(|h| &h.albedo),
        extra_skinned_meshes: &state.current_extra_meshes,
    };
    match export_glb_with_catalog(equipped, &extras, &state.material_catalog) {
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
                id.step(&mut state.spec, dir);
                needs_rebuild = true;
            }
            UiAction::SliderSet(id, fraction) => {
                id.set_fraction(&mut state.spec, fraction);
                needs_rebuild = true;
            }
            UiAction::ApplyBase(base) => {
                state.spec.sculpt_overrides.clear();
                base.apply(&mut state.spec);
                state.spec.appearance.beard = ashlar_people::BeardStyle::CleanShaven;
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
                state.spec = CharacterSpec::random(state.seed);
                state.spec.lod = prev_lod;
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
                state.spec = default_studio_spec();
                state.hair_style = HairStyle::ShortCrop;
                state.wardrobe = WardrobeSpec::default();
                state.status_line = "Reset to studio baseline".into();
                needs_rebuild = true;
                debounced = false;
            }
            UiAction::ApplyHeroPreset(preset) => {
                let (spec, hair) = preset.build();
                state.spec = spec;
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
                    state.spec = person.spec;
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
        .map_or(0, |e| e.character.body_mesh.indices.len() / 3);
    let morph_count = state
        .current_equipped
        .as_ref()
        .map_or(0, |e| e.character.body_mesh.morph_targets.len());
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
