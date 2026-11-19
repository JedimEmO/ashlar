//! The explorable demo: ashlar's baked scenes and its material library, in a
//! window or a browser tab.
//!
//! One Bevy app with two modes. **Scenes** loads a baked `.ashlar` building and
//! the file-backed material library it wears through
//! [`AshlarPlugin`](ashlar_bevy::prelude::AshlarPlugin) — the path a game ships,
//! levels of detail and all — and lets a visitor orbit it, walk its streets,
//! light it by night, cut its storeys away, see its level bands, open and
//! shut its doors and break what breaks.
//! **Materials** shows the default library on a sphere, a wall and a floor,
//! loaded from files like everything else; moving one of a material's
//! parameters re-bakes its graph on the spot, single-threaded, which is the
//! one thing here a shipped game would not do.
//!
//! Nothing it draws is committed. `examples/content.rs` writes the files, and
//! `just site` runs it into a staging directory under `target/`.
use ashlar_bevy::prelude::MapCopy;
use bevy::{asset::AssetMetaCheck, prelude::*};

pub mod catalog;

mod articulated;
mod camera;
#[cfg(not(target_arch = "wasm32"))]
mod capture;
mod gallery;
mod lighting;
mod scenes;
mod streaming;
mod ui;

/// Which half of the demo is on screen.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// A baked building.
    #[default]
    Scenes,
    /// The material stage.
    Materials,
}

/// How the level-of-detail bands are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LodView {
    /// As a game draws them: each level in its distance band.
    #[default]
    Bands,
    /// Every piece tinted by the level drawn at its distance from the
    /// camera, still banded.
    Tint,
    /// One level at every distance.
    Force(usize),
}

/// How much the device the demo runs on can draw.
///
/// A phone runs the same app as a desktop on a slower thread and a smaller
/// GPU, at two or three device pixels to each CSS pixel, so it draws less: no
/// multisampling, no shadow map, no surface lattice or parallax, and fewer
/// lamps, and it fits WebGPU's guaranteed limits. The browser picks
/// [`Quality::Handheld`] where the primary pointer is a finger; `quality` in
/// the query string, or `--quality` natively, overrides it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// Everything the rig has.
    #[default]
    Full,
    /// A phone or a tablet.
    Handheld,
}

/// Which copy of the scene and gallery maps the demo loads. `maps` in the
/// query string, or `--maps` natively, picks one, so the copies can be
/// measured against each other on one machine.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Maps {
    /// The block-compressed copy where the adapter samples BC, the ASTC copy
    /// where it samples ASTC and not BC, and the raw copy on any other adapter
    /// or where the chosen copy is not deployed.
    #[default]
    Auto,
    /// The raw copy: RGBA8 and half-float, as baked.
    Raw,
    /// The block-compressed copy, BC7, BC5 and BC6H. On an adapter without BC
    /// the raw copy is loaded instead, with a warning.
    BlockCompressed,
    /// The ASTC copy, ASTC 4x4 with emissive raw. On an adapter without ASTC
    /// the raw copy is loaded instead, with a warning.
    Astc,
}

impl Maps {
    /// The copy to load on an adapter with this support. A copy asked for by
    /// name that the adapter cannot sample would load as missing textures, so
    /// the raw copy is loaded in its place and the swap is logged.
    #[must_use]
    pub fn copy(self, support: Option<&bevy::image::CompressedImageFormatSupport>) -> MapCopy {
        let asked = match self {
            Self::Auto => return MapCopy::best(support, &catalog::COPIES),
            Self::Raw => return MapCopy::Raw,
            Self::BlockCompressed => MapCopy::BlockCompressed,
            Self::Astc => MapCopy::Astc,
        };
        if asked.samplable(support) {
            asked
        } else {
            warn!(
                "maps: {asked:?} was asked for and this adapter cannot sample it; \
                 loading the raw maps instead"
            );
            MapCopy::Raw
        }
    }
}

/// How a scene's doors stand when it spawns: every hinge and slider at its
/// open limit, or shut. `doors` in the query string, or `--doors` natively,
/// picks one; without it each joint starts where the recipe says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doors {
    /// Every hinge and slider at the limit farther from zero.
    Open,
    /// Every hinge and slider at zero, where it was authored.
    Shut,
}

/// What a visitor has chosen. The UI writes it; the systems that act on it
/// run when it changes.
#[derive(Resource, Clone, Debug)]
pub struct View {
    /// The scene, as an index into [`catalog::SCENES`].
    pub scene: usize,
    /// Lit by night.
    pub night: bool,
    /// Hide every storey above this one.
    pub max_storey: Option<i32>,
    /// Hide the pieces seen from outside, which is what opens a building up.
    pub hide_exterior: bool,
    /// How levels of detail are shown.
    pub lod: LodView,
    /// The camera walks rather than orbits.
    pub walk: bool,
}

/// How the app starts: from the command line natively, from the page's query
/// string in a browser.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The scene to open on, by name.
    pub scene: Option<String>,
    /// Day or night, where given; otherwise the scene's own.
    pub night: Option<bool>,
    /// Open on the material stage, showing this library key.
    pub material: Option<String>,
    /// Parameter overrides for that material, `name=value`, applied as if a
    /// slider had moved them.
    pub params: Vec<(String, String)>,
    /// Hide every storey above this one.
    pub max_storey: Option<i32>,
    /// Hide the exterior.
    pub hide_exterior: bool,
    /// The level-of-detail view.
    pub lod: LodView,
    /// Start at street level, walking.
    pub walk: bool,
    /// How much to draw.
    pub quality: Quality,
    /// Which copy of the maps to load.
    pub maps: Maps,
    /// How the doors stand when a scene spawns, where given.
    pub doors: Option<Doors>,
    /// Break every breakable element as a scene spawns, its shards already
    /// on the ground.
    pub break_all: bool,
    /// Where the asset root is. Natively this defaults to the staging
    /// directory `just site` writes; in a browser it is `assets` beside the
    /// page and cannot be changed.
    pub assets: Option<String>,
    /// Capture one frame to this file once everything has loaded, and exit.
    pub screenshot: Option<String>,
}

/// The default asset root for a native run: where `just site` stages the
/// content step's output.
#[cfg(not(target_arch = "wasm32"))]
const NATIVE_ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/web/assets");

fn add_host_plugins(app: &mut App, file_path: String, headless: bool) {
    #[cfg(not(target_arch = "wasm32"))]
    if headless {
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
                    file_path,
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
        let render_target =
            app.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    1280,
                    800,
                    bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        app.insert_resource(capture::ScreenshotTarget(render_target));
        return;
    }
    let _ = headless;
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin {
                file_path,
                // A `.meta` file is a request per asset and a 404 per request
                // over HTTP; the content step writes none.
                meta_check: AssetMetaCheck::Never,
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "ashlar — explorable demo".into(),
                    canvas: Some("#ashlar".into()),
                    fit_canvas_to_parent: true,
                    prevent_default_event_handling: true,
                    resolution: (1280, 800).into(),
                    ..default()
                }),
                ..default()
            }),
    )
    .add_plugins(bevy_egui::EguiPlugin::default());
}

/// The breeze smoke drifts in, in metres per second, as the template game's on
/// a dry day.
const SMOKE_BREEZE: f32 = 1.2;

/// The wind particles drift in: [`SMOKE_BREEZE`] along the trees' wind.
fn smoke_wind(wind: &ashlar_bevy::prelude::AshlarWind) -> ashlar_bevy::prelude::AshlarParticleWind {
    let along = wind.direction.normalize_or_zero();
    ashlar_bevy::prelude::AshlarParticleWind(Vec3::new(along.x, 0.0, along.y) * SMOKE_BREEZE)
}

/// Build the app.
pub fn app(options: Options) -> App {
    let scene = options
        .scene
        .as_deref()
        .and_then(|name| catalog::SCENES.iter().position(|scene| scene.name == name))
        .unwrap_or(0);
    let view = View {
        scene,
        night: options.night.unwrap_or(catalog::SCENES[scene].night),
        max_storey: options.max_storey,
        hide_exterior: options.hide_exterior,
        lod: options.lod,
        walk: options.walk,
    };
    #[cfg(not(target_arch = "wasm32"))]
    let file_path = options
        .assets
        .clone()
        .unwrap_or_else(|| NATIVE_ASSETS.to_owned());
    #[cfg(target_arch = "wasm32")]
    let file_path = "assets".to_owned();

    let mut app = App::new();
    #[cfg(not(target_arch = "wasm32"))]
    let headless = options.screenshot.is_some();
    #[cfg(target_arch = "wasm32")]
    let headless = false;

    add_host_plugins(&mut app, file_path, headless);

    // Preflight reads every map a library names before the library loads,
    // which over HTTP is every scene's maps before the first one draws. The
    // content step that wrote them is the check this demo trusts; a scene
    // then downloads only the maps it wears.
    app.add_plugins(ashlar_bevy::prelude::AshlarPlugin {
        preflight: false,
        stand_in_shadows: Some(lighting::STAND_IN_SHADOWS),
        ..default()
    })
    .insert_resource(view)
    .insert_resource(options.quality)
    .insert_resource(options.maps)
    // The library's own breeze, which sways the banners and lanterns and
    // the trees' canopies, and the same breeze for the cottage's smoke to
    // lean in.
    .insert_resource(ashlar_bevy::prelude::AshlarWind::default())
    .insert_resource(smoke_wind(&ashlar_bevy::prelude::AshlarWind::default()))
    .insert_resource(if options.material.is_some() {
        Mode::Materials
    } else {
        Mode::Scenes
    })
    .add_plugins((
        camera::plugin,
        lighting::plugin,
        scenes::plugin,
        streaming::plugin,
        gallery::plugin(options.material.clone(), options.params.clone()),
        articulated::plugin(options.doors, options.break_all),
    ));
    if options.quality == Quality::Handheld {
        app.insert_resource(ashlar_bevy::prelude::SurfaceQuality::HANDHELD)
            .insert_resource(ashlar_bevy::prelude::AshlarParticleBudget::HANDHELD);
    }
    if !headless {
        app.add_plugins(ui::plugin);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = options.screenshot {
        app.add_plugins(capture::plugin(path));
    }
    app
}
