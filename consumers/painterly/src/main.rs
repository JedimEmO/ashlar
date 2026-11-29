//! A game outside the ashlar workspace that restyles ashlar with public API only.
//!
//! It draws one cooked building and one cooked person from the template game's
//! assets in [`PainterlyMaterial`], a material of its own, and saves a still
//! headlessly. `--plain` draws the same shot in ashlar's own materials.
//!
//! Flags:
//! - `--plain`: no providers; ashlar's own look.
//! - `--far`: the person stands about 50 m off, drawn at the far level.
//! - `--close`: frame the person's head and shoulders instead.
//! - `--check`: also assert that every piece and part wears the expected
//!   material, at `--far` that the far mesh is drawn in it, and that the still
//!   is not one flat colour. Exit 1 if not.
//! - `--out <path>`: where the still goes. The default is under
//!   `target/consumers/stills`: `painterly.png`, `plain.png` or `far.png`;
//!   close-ups go to `target/consumers/crops`.
//! - `--structure <name>` and `--person <name>`: the subjects.
//!
//! The assets are read from `$ASHLAR_ASSETS`, or the template game's
//! `examples/integration-game/assets`. A missing file exits 2.

mod material;
mod sky;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use ashlar_bevy::MaterialHandle;
use ashlar_bevy::paint::{AshlarOilPaint, AshlarOutline};
use ashlar_bevy::prelude::{
    AshlarBounds, AshlarBuilding, AshlarCustomSurface, AshlarFailed, AshlarPiece,
    AshlarPieceMaterials, AshlarPlugin, AshlarReady, CookedVertex, PieceMaterialRequest,
    VertexColor,
};
use ashlar_people_bevy::{
    AshlarPeoplePlugin, AshlarPersonMaterials, ClothMaterial, CustomMaterial, EyeMaterial,
    HairMaterial, PersonAnimation, PersonClips, PersonFailed, PersonFile, PersonLevel,
    PersonMaterialRequest, PersonMaterials, PersonPart, PersonSpawned, SkinMaterial,
    materials::{CookedAlpha, MaterialKind},
};
use bevy::{
    app::AppExit,
    asset::AssetMetaCheck,
    camera::RenderTarget,
    core_pipeline::prepass::{DepthPrepass, NormalPrepass},
    light::CascadeShadowConfigBuilder,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::{
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};
use material::{Brush, PainterlyMaterial, PainterlyPlugin};
use sky::{SkyMaterial, SkyPlugin};

/// The building drawn unless `--structure` names another.
const STRUCTURE: &str = "house-cottage";
/// The person drawn unless `--person` names another.
const PERSON: &str = "road-traveller";
/// How far from the camera `--far` stands the person, metres.
const FAR: f32 = 50.0;
/// Frames to wait after everything has loaded: shadows, the first clip frame.
const SETTLE: u32 = 30;
/// Frames after which a capture that is not ready gives up.
const GIVE_UP: u32 = 1200;
/// The still's size.
const SIZE: [u32; 2] = [1280, 800];

/// What the command line asked for.
#[derive(Resource, Clone, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "one switch per flag")]
struct Options {
    plain: bool,
    check: bool,
    close: bool,
    far: bool,
    out: PathBuf,
    structure: String,
    person: String,
}

fn options() -> Result<Options, String> {
    let mut options = Options {
        plain: false,
        check: false,
        close: false,
        far: false,
        out: PathBuf::new(),
        structure: STRUCTURE.to_owned(),
        person: PERSON.to_owned(),
    };
    let mut out = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--plain" => options.plain = true,
            "--check" => options.check = true,
            "--close" => options.close = true,
            "--far" => options.far = true,
            "--out" => out = arguments.next().map(PathBuf::from),
            "--structure" => {
                options.structure = arguments.next().ok_or("--structure takes a name")?;
            }
            "--person" => options.person = arguments.next().ok_or("--person takes a name")?,
            other => return Err(format!("no flag {other}")),
        }
    }
    if options.close && options.far {
        return Err("--close and --far frame different shots".to_owned());
    }
    options.out = out.unwrap_or_else(|| {
        let shot = if options.far {
            "far"
        } else if options.close {
            "close"
        } else {
            "painterly"
        };
        let name = match (shot, options.plain) {
            ("painterly", true) => "plain.png".to_owned(),
            (shot, true) => format!("{shot}-plain.png"),
            (shot, false) => format!("{shot}.png"),
        };
        let dir = if options.close { "crops" } else { "stills" };
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/consumers")
            .join(dir)
            .join(name)
    });
    Ok(options)
}

/// The asset root: `$ASHLAR_ASSETS`, or the template game's.
fn assets() -> PathBuf {
    std::env::var_os("ASHLAR_ASSETS").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/integration-game/assets"),
        PathBuf::from,
    )
}

/// The three files the shot loads, relative to the asset root.
fn files(options: &Options) -> [String; 3] {
    [
        format!("world/structures/{}.ashlar", options.structure),
        "materials/library.materials.ron".to_owned(),
        format!("people/{}.person", options.person),
    ]
}

fn main() -> AppExit {
    let options = match options() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("painterly: {message}");
            return AppExit::from_code(2);
        }
    };
    let root = assets();
    for file in files(&options) {
        if !root.join(&file).is_file() {
            eprintln!(
                "painterly: {} is missing; run `cargo run --release -p integration-content` first",
                root.join(&file).display()
            );
            return AppExit::from_code(2);
        }
    }

    let mut app = App::new();
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs_f64(1.0 / 60.0),
    ))
    .add_plugins(
        DefaultPlugins
            .set(bevy::render::RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .set(AssetPlugin {
                file_path: root.to_string_lossy().into_owned(),
                meta_check: AssetMetaCheck::Never,
                ..default()
            })
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>()
            .disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>(),
    )
    .add_plugins(bevy::app::ScheduleRunnerPlugin::run_loop(
        std::time::Duration::from_millis(1),
    ));

    let excluded = Excluded::default();
    if !options.plain {
        // Both providers go in before the plugins that read them.
        let left = excluded.clone();
        app.insert_resource(AshlarPieceMaterials::from_fn(move |request| {
            piece_material(request, &left)
        }))
        .insert_resource(AshlarPersonMaterials::new(PainterlyPeople));
    }
    app.add_plugins((
        AshlarPlugin {
            // A game material with Bevy's vertex stage needs Bevy's attributes;
            // ashlar's own look keeps its compact layout.
            vertex: if options.plain {
                CookedVertex::Compact
            } else {
                CookedVertex::Standard {
                    color: Some(VertexColor::Occlusion),
                }
            },
            ..default()
        },
        AshlarPeoplePlugin,
        PainterlyPlugin,
        SkyPlugin,
    ))
    .insert_resource(ClearColor(Color::srgb(0.62, 0.74, 0.86)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.72, 0.8, 0.95),
        brightness: 700.0,
        ..default()
    })
    .insert_resource(excluded)
    .insert_resource(options)
    .init_resource::<Capture>()
    .add_systems(Startup, setup)
    .add_systems(
        Update,
        (
            fail_on_errors,
            frame_the_shot,
            stand_still,
            reset_waiting,
            (
                count_unready::<PainterlyMaterial>,
                count_unready::<StandardMaterial>,
                count_unready::<SkinMaterial>,
                count_unready::<HairMaterial>,
                count_unready::<EyeMaterial>,
                count_unready::<ClothMaterial>,
                count_unready_meshes,
            ),
            drive_capture,
        )
            .chain(),
    );
    app.run()
}

/// The bindings the building provider left to ashlar, for `--check`.
#[derive(Resource, Clone, Default)]
struct Excluded(Arc<Mutex<BTreeSet<String>>>);

/// The building provider: every binding whose surface the maps describe, in the painted look.
fn piece_material(
    request: &PieceMaterialRequest<'_>,
    excluded: &Excluded,
) -> Option<MaterialHandle> {
    // Window glass, and a facade's glass with rooms behind it, are painted as
    // flat dark panes; water, stained glass and terrain are left to ashlar.
    let definition = request.definition;
    if definition.glazing.is_some() || definition.interior_mapping.is_some() {
        return Some(
            request.add(
                PainterlyMaterial::new(
                    Vec4::new(0.012, 0.018, 0.028, 1.0),
                    None,
                    bevy::math::Affine2::IDENTITY,
                    AlphaMode::Opaque,
                    request.double_sided(),
                    Brush::BUILDING,
                )
                .glass(),
            ),
        );
    }
    if request.needs_ashlar_shader() {
        if let Ok(mut left) = excluded.0.lock() {
            left.insert(request.binding.material.clone());
        }
        return None;
    }
    Some(request.add(PainterlyMaterial::new(
        request.base_color().to_linear().to_f32_array().into(),
        request.base_color_map(),
        request.uv_transform(),
        request.alpha_mode(),
        request.double_sided(),
        Brush::BUILDING,
    )))
}

/// The people provider: every kind of material, hair included, and the far levels.
///
/// A struct that implements the trait. `AshlarPersonMaterials::from_fn` with
/// `with_distant` is the shorter way to say the same.
struct PainterlyPeople;

impl PersonMaterials for PainterlyPeople {
    fn material(&self, request: &mut PersonMaterialRequest<'_, '_>) -> Option<CustomMaterial> {
        let standard = request.standard_material();
        let mut fading_tips = false;
        let brush = match request.cooked.kind {
            MaterialKind::Skin { .. } => Brush::SKIN,
            // A masked card with soft edges thins toward its tip.
            MaterialKind::Hair { tint, .. } => {
                fading_tips =
                    tint[3] > 0.5 && matches!(request.cooked.base.alpha, CookedAlpha::Mask(_));
                Brush {
                    rim: 0.3,
                    ..Brush::PERSON
                }
            }
            // An eye keeps its iris; strokes would smear it.
            MaterialKind::Eye { .. } => Brush {
                contrast: 0.0,
                rim: 0.0,
                ..Brush::PERSON
            },
            _ => Brush::PERSON,
        };
        info!(
            "person material in {:?}, {:?}, alpha {:?}",
            request.of, request.cooked.kind, standard.alpha_mode
        );
        let material = PainterlyMaterial::from_standard(&standard, brush);
        Some(request.add(if fading_tips {
            material.with_fading_tips()
        } else {
            material
        }))
    }

    fn distant(&self, server: &AssetServer) -> Option<CustomMaterial> {
        // The far meshes carry their colour in COLOR, which the shader
        // multiplies in, and a cloak is seen from inside as well.
        Some(CustomMaterial::new(server.add(PainterlyMaterial::new(
            Vec4::ONE,
            None,
            bevy::math::Affine2::IDENTITY,
            AlphaMode::Opaque,
            true,
            Brush::PERSON,
        ))))
    }
}

/// The camera, drawing into the still's image.
#[derive(Resource)]
struct Target(Handle<Image>);

#[allow(clippy::too_many_arguments, reason = "a Bevy system")]
fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    options: Res<Options>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut painted: ResMut<Assets<PainterlyMaterial>>,
    mut skies: ResMut<Assets<SkyMaterial>>,
) {
    let [building, library, person] = files(&options);
    commands.spawn(AshlarBuilding {
        building: server.load(building),
        materials: server.load(library),
    });
    // Placed once the building's bounds are known.
    commands.spawn(PersonFile(server.load(person)));

    // Ground: the game's own entity, in the same look as the rest of the shot.
    let grass = Color::srgb(0.36, 0.46, 0.25);
    let ground = Mesh3d(meshes.add(Plane3d::default().mesh().size(200.0, 200.0)));
    if options.plain {
        commands.spawn((
            ground,
            MeshMaterial3d(standard.add(StandardMaterial {
                base_color: grass,
                perceptual_roughness: 0.95,
                ..default()
            })),
        ));
    } else {
        commands.spawn((
            ground,
            MeshMaterial3d(painted.add(PainterlyMaterial::new(
                grass.to_linear().to_f32_array().into(),
                None,
                bevy::math::Affine2::IDENTITY,
                AlphaMode::Opaque,
                false,
                Brush::GROUND,
            ))),
        ));
    }

    commands.spawn((
        DirectionalLight {
            illuminance: 11_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            maximum_distance: 90.0,
            first_cascade_far_bound: 12.0,
            ..default()
        }
        .build(),
        Transform::default().looking_to(Vec3::new(0.45, -0.55, -0.7), Vec3::Y),
    ));

    let target = images.add(Image::new_target_texture(
        SIZE[0],
        SIZE[1],
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    let projection = PerspectiveProjection {
        fov: 45f32.to_radians(),
        ..default()
    };
    let camera = commands
        .spawn((
            Camera3d::default(),
            RenderTarget::from(target.clone()),
            Projection::Perspective(projection),
            Transform::from_xyz(12.0, 4.0, 14.0).looking_at(Vec3::ZERO, Vec3::Y),
        ))
        .id();
    if !options.plain {
        // ashlar's own paint passes: the oil paint, then an outline drawn
        // from the depth and normal prepasses as well as the colour, which
        // needs one sample a pixel.
        commands.entity(camera).insert((
            DepthPrepass,
            NormalPrepass,
            Msaa::Off,
            AshlarOilPaint::ANISOTROPIC
                .with_radius(6)
                .with_near(4.0, 0.65),
            AshlarOutline {
                threshold: 0.3,
                normal_step: 0.3,
                ..AshlarOutline::DEFAULT.with_intensity(0.55)
            },
        ));
        sky::spawn_dome(&mut commands, camera, &mut meshes, &mut skies);
    }
    commands.insert_resource(Target(target));
}

/// Exit 1 when a subject failed to load.
fn fail_on_errors(
    buildings: Query<&AshlarFailed>,
    people: Query<(), With<PersonFailed>>,
    mut exit: MessageWriter<AppExit>,
) {
    for failed in &buildings {
        error!("the building failed: {}", failed.0);
        exit.write(AppExit::from_code(1));
    }
    if !people.is_empty() {
        error!("the person failed to load");
        exit.write(AppExit::from_code(1));
    }
}

/// Once the building's bounds are known: put the person in front of it and
/// the camera at three quarters.
fn frame_the_shot(
    mut capture: ResMut<Capture>,
    options: Res<Options>,
    building: Query<(&AshlarBounds, &GlobalTransform), With<AshlarBuilding>>,
    mut person: Query<&mut Transform, (With<PersonFile>, Without<Camera3d>)>,
    mut camera: Query<&mut Transform, With<Camera3d>>,
) {
    if capture.framed {
        return;
    }
    let Ok((bounds, global)) = building.single() else {
        return;
    };
    // The bounds are in the root's frame; take them to the world's.
    let corners = (0..8u8).map(|corner| {
        global.transform_point(Vec3::new(
            if corner & 1 == 0 {
                bounds.min.x
            } else {
                bounds.max.x
            },
            if corner & 2 == 0 {
                bounds.min.y
            } else {
                bounds.max.y
            },
            if corner & 4 == 0 {
                bounds.min.z
            } else {
                bounds.max.z
            },
        ))
    });
    let (low, high) = corners.fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(low, high), corner| (low.min(corner), high.max(corner)),
    );
    let centre = (low + high) * 0.5;
    let size = high - low;
    info!("building bounds {low} .. {high}");
    let ground = low.y.max(0.0);
    // The camera stands off the building's front corner, at eye height; the
    // person stands between, to the left, a few metres in front of the wall,
    // or with `--far` well beyond it, off to the left.
    let toward = Vec3::new(0.62, 0.0, 1.0).normalize();
    let across = Vec3::new(toward.z, 0.0, -toward.x);
    let eye = centre.with_y(ground) + toward * (size.length() * 1.05) + Vec3::Y * 2.3;
    let feet = if options.far {
        let (sin, cos) = 0.5f32.sin_cos();
        (eye - (toward * cos + across * sin) * FAR).with_y(ground)
    } else {
        (eye - toward * 6.8 - across * 1.7).with_y(ground)
    };
    for mut transform in &mut person {
        // A person faces +Z in their own space, so `looking_to` points their back.
        *transform =
            Transform::from_translation(feet).looking_to(-(eye - feet).with_y(0.0), Vec3::Y);
    }
    let (eye, look) = if options.close {
        let head = feet + Vec3::Y * 1.5;
        (head + (eye - feet).with_y(0.0).normalize() * 1.6, head)
    } else {
        let near = feet.with_y(ground + 1.4);
        let look = centre.with_y(ground + size.y * 0.33);
        (
            eye,
            if options.far {
                look
            } else {
                look.lerp(near, 0.25)
            },
        )
    };
    for mut transform in &mut camera {
        *transform = Transform::from_translation(eye).looking_at(look, Vec3::Y);
    }
    capture.framed = true;
}

/// Puts the person in their idle clip, and logs the clips their body has.
fn stand_still(mut people: Query<(&PersonClips, &mut PersonAnimation), Added<PersonClips>>) {
    for (clips, mut animation) in &mut people {
        let names: Vec<&str> = clips
            .0
            .clips()
            .iter()
            .map(|clip| clip.name.as_str())
            .collect();
        info!("the person's clips: {names:?}");
        if clips.0.get("idle").is_some() {
            animation.clip = Some("idle".to_owned());
        }
    }
}

/// The capture's progress.
#[derive(Resource, Default)]
struct Capture {
    frame: u32,
    framed: bool,
    /// The person's things still to load this frame: materials, maps and meshes.
    waiting: usize,
    /// Frames everything has been ready for.
    ready: u32,
    taken: bool,
}

fn reset_waiting(mut capture: ResMut<Capture>) {
    capture.waiting = 0;
}

/// A material's maps, for knowing when they have loaded.
trait Maps {
    fn maps(&self) -> Vec<AssetId<Image>>;
}

fn standard_maps(material: &StandardMaterial) -> Vec<AssetId<Image>> {
    [
        &material.base_color_texture,
        &material.normal_map_texture,
        &material.metallic_roughness_texture,
        &material.occlusion_texture,
        &material.emissive_texture,
    ]
    .into_iter()
    .flatten()
    .map(Handle::id)
    .collect()
}

impl Maps for StandardMaterial {
    fn maps(&self) -> Vec<AssetId<Image>> {
        standard_maps(self)
    }
}

impl<E: MaterialExtension> Maps for ExtendedMaterial<StandardMaterial, E> {
    fn maps(&self) -> Vec<AssetId<Image>> {
        standard_maps(&self.base)
    }
}

impl Maps for PainterlyMaterial {
    fn maps(&self) -> Vec<AssetId<Image>> {
        self.base_color_texture.iter().map(Handle::id).collect()
    }
}

/// Counts the person's parts in `M` whose material or maps have not arrived.
/// It predates `PersonReady`, which says the same of a whole person.
fn count_unready<M: Material + Maps>(
    mut capture: ResMut<Capture>,
    parts: Query<&MeshMaterial3d<M>, With<PersonPart>>,
    materials: Res<Assets<M>>,
    images: Res<Assets<Image>>,
) {
    for handle in &parts {
        capture.waiting += materials.get(&handle.0).map_or(1, |material| {
            material
                .maps()
                .into_iter()
                .filter(|map| images.get(*map).is_none())
                .count()
        });
    }
}

fn count_unready_meshes(
    mut capture: ResMut<Capture>,
    parts: Query<&Mesh3d, With<PersonPart>>,
    meshes: Res<Assets<Mesh>>,
) {
    capture.waiting += parts
        .iter()
        .filter(|mesh| meshes.get(&mesh.0).is_none())
        .count();
}

/// A person's part, for `--check`.
type Part<'a> = (
    &'a Name,
    &'a PersonPart,
    Has<MeshMaterial3d<PainterlyMaterial>>,
    Option<&'a Mesh3d>,
    &'a ViewVisibility,
);

/// Waits for both subjects and everything they draw with, settles, checks and saves.
#[allow(clippy::too_many_arguments, reason = "a Bevy system")]
fn drive_capture(
    mut commands: Commands,
    mut capture: ResMut<Capture>,
    options: Res<Options>,
    target: Res<Target>,
    excluded: Res<Excluded>,
    building: Query<(), (With<AshlarBuilding>, With<AshlarReady>)>,
    person: Query<Option<&PersonLevel>, With<PersonSpawned>>,
    pieces: Query<(&AshlarPiece, Has<MeshMaterial3d<PainterlyMaterial>>)>,
    parts: Query<Part>,
    custom: Query<(), With<AshlarCustomSurface>>,
    mut exit: MessageWriter<AppExit>,
) {
    capture.frame += 1;
    if capture.taken {
        return;
    }
    let level = person.iter().next().flatten().copied();
    // At `--far` the person must have gone to the far level and their far mesh been merged.
    let far_ready = !options.far
        || (level == Some(PersonLevel::Far)
            && parts
                .iter()
                .any(|(name, _, _, mesh, _)| name.as_str() == "far:far" && mesh.is_some()));
    if capture.frame > GIVE_UP {
        error!(
            "not ready after {GIVE_UP} frames: building ready {}, person spawned {}, at {level:?}, framed {}, {} of the person's things loading",
            !building.is_empty(),
            !person.is_empty(),
            capture.framed,
            capture.waiting
        );
        exit.write(AppExit::from_code(1));
        return;
    }
    let ready = !building.is_empty()
        && !person.is_empty()
        && capture.framed
        && capture.waiting == 0
        && far_ready;
    capture.ready = if ready { capture.ready + 1 } else { 0 };
    if capture.ready < SETTLE {
        return;
    }

    let mut failures = Vec::new();
    if options.check {
        failures = check(
            &options,
            &excluded,
            level,
            &pieces,
            &parts,
            custom.iter().count(),
        );
    }

    capture.taken = true;
    let path = options.out.clone();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    info!("saving {}", path.display());
    let check = options.check;
    commands
        .spawn(Screenshot::image(target.0.clone()))
        .observe(save_to_disk(path))
        .observe(
            move |captured: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                let mut failures = failures.clone();
                if check && let Some(problem) = flat(&captured.image) {
                    failures.push(problem);
                }
                for failure in &failures {
                    error!("check: {failure}");
                }
                exit.write(if failures.is_empty() {
                    AppExit::Success
                } else {
                    AppExit::from_code(1)
                });
            },
        );
}

/// What `--check` finds wrong with what the pieces and parts wear.
fn check(
    options: &Options,
    excluded: &Excluded,
    level: Option<PersonLevel>,
    pieces: &Query<(&AshlarPiece, Has<MeshMaterial3d<PainterlyMaterial>>)>,
    parts: &Query<Part>,
    custom: usize,
) -> Vec<String> {
    let mut failures = Vec::new();
    let left = excluded
        .0
        .lock()
        .map(|left| left.clone())
        .unwrap_or_default();
    let mut painted = 0;
    for (piece, wears) in pieces {
        let expected = !options.plain && !left.contains(&piece.binding.material);
        if wears != expected {
            failures.push(format!(
                "piece {} ({}) wears the painted look: {wears}, expected {expected}",
                piece.label, piece.binding.material
            ));
        }
        painted += usize::from(wears);
    }
    let mut drawn = 0;
    let mut far_seen = Vec::new();
    for (name, part, wears, _, visible) in parts {
        if wears == options.plain {
            failures.push(format!(
                "person part {name} wears the painted look: {wears}"
            ));
        }
        if name.as_str().starts_with("far:") && visible.get() {
            far_seen.push(format!("{name} ({:?})", part.levels));
        }
        drawn += 1;
    }
    if pieces.is_empty() || drawn == 0 {
        failures.push("no pieces or no person parts were spawned".to_owned());
    }
    if options.far {
        if level != Some(PersonLevel::Far) {
            failures.push(format!("the person is at {level:?}, not the far level"));
        }
        if far_seen.is_empty() {
            failures.push("no far mesh of the person is drawn".to_owned());
        }
    }
    info!(
        "check: {} pieces, {painted} painted, bindings left to ashlar {left:?}; {drawn} person parts at {level:?}, far meshes drawn {far_seen:?}; {custom} entities wear a game material",
        pieces.iter().count(),
    );
    failures
}

/// Why the still is one flat colour, or `None` when it is not.
fn flat(image: &Image) -> Option<String> {
    let Some(data) = image.data.as_ref() else {
        return Some("the still has no pixels".to_owned());
    };
    let mut colours = BTreeSet::new();
    let (mut low, mut high) = (u8::MAX, u8::MIN);
    for pixel in data.as_chunks::<4>().0 {
        colours.insert([pixel[0] >> 3, pixel[1] >> 3, pixel[2] >> 3]);
        let grey = pixel[1];
        low = low.min(grey);
        high = high.max(grey);
    }
    if colours.len() < 64 || high - low < 64 {
        Some(format!(
            "the still is nearly flat: {} colours, green from {low} to {high}",
            colours.len()
        ))
    } else {
        info!(
            "check: the still has {} colours, green from {low} to {high}",
            colours.len()
        );
        None
    }
}
