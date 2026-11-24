//! Windowless, fixed-studio gallery, sharing the interactive renderer.
//!
//! The output is for visual inspection. There is no pixel baseline check:
//! coincident-edge draw ordering and driver revisions move pixels for reasons
//! that have nothing to do with the geometry, so a red build there taught
//! nothing. Look at `index.html`.
use std::{
    collections::VecDeque,
    fmt::Write as _,
    path::PathBuf,
    time::{Duration, Instant},
};

// Bevy 0.20's prelude brings in a `ContextExt` with a `with_context` of its own.

// Importing anyhow's trait under that name shadows it, so `with_context` is anyhow's.

use anyhow::{Context as ContextExt, Result, ensure};
use ashlar::{MeshedBuilding, glam::DVec3};
use ashlar_bevy as materials;
use ashlar_manifold::ManifoldMesher;
use bevy::{
    app::ScheduleRunnerPlugin,
    camera::RenderTarget,
    ecs::system::RunSystemOnce,
    prelude::*,
    render::{
        RenderPlugin,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};

use crate::{
    Catalog, Options,
    viewer::{
        Center, GALLERY_FRAMING, Palette, Preview, PreviewObject, bounds, framing, setup,
        setup_materials, setup_strands,
    },
};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;
const VIEWS: [(&str, f32, f32); 3] = [
    ("front", -0.5, 0.25),
    ("rear", std::f32::consts::PI - 0.5, 0.25),
    ("elevated", -0.65, 0.65),
];
const WARMUP: u32 = 12;

/// How long one scene may take, from the end of its setup to its last view
/// saved, before the run fails.
///
/// Per scene rather than per run, because the catalog grows and a run-wide
/// budget that fits today's gallery times out tomorrow's with every scene
/// healthy. The waiting a run does is bounded all the same: this times the
/// number of scenes. A healthy scene waits seconds; the slack is for the first
/// one, which compiles every pipeline the gallery shares.
const SCENE_BUDGET: Duration = Duration::from_secs(120);

/// Whether the scene `scene` is still within [`SCENE_BUDGET`] after `elapsed`.
///
/// # Errors
///
/// When it is not, naming the scene, so the capture that hung is the one the
/// message points at.
fn within_budget(scene: &str, elapsed: Duration) -> Result<()> {
    ensure!(
        elapsed < SCENE_BUDGET,
        "reference scene `{scene}` timed out after {:.0}s (the budget is {}s per scene)",
        elapsed.as_secs_f64(),
        SCENE_BUDGET.as_secs()
    );
    Ok(())
}

/// The views this run takes: the three fixed ones, or the single one
/// `--reference-view` named.
///
/// A capture of a *surface* rather than of a model wants an angle of its own —
/// a silhouette shows at a grazing angle and at nothing else — and the three
/// above are chosen to show a building. One list rather than a fourth entry,
/// because a run that asked for a grazing close-up does not also want the
/// building shots at that distance.
fn views(options: &Options) -> Result<Vec<View>> {
    match options.reference_view.as_slice() {
        [] => Ok(VIEWS
            .iter()
            .map(|(name, yaw, pitch)| View::at(name, *yaw, *pitch))
            .collect()),
        [yaw, pitch] => Ok(vec![View::at("custom", *yaw, *pitch)]),
        other => anyhow::bail!(
            "--reference-view takes a yaw and a pitch in radians, as `yaw,pitch`; got {} values",
            other.len()
        ),
    }
}

/// One picture of a scene: where the camera stands and how the scene is lit and drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    /// What the file is called after the scene: `{scene}-{name}.png`.
    pub(crate) name: String,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    /// Metres from the framed point; the scene's own distance when `None`.
    pub(crate) distance: Option<f32>,
    /// The key ten degrees off the main face and across it, to show weave and grain.
    pub(crate) raking: bool,
    /// Triangle edges drawn over the shading.
    pub(crate) wireframe: bool,
}

impl View {
    fn at(name: &str, yaw: f32, pitch: f32) -> Self {
        Self {
            name: name.to_owned(),
            yaw,
            pitch,
            distance: None,
            raking: false,
            wireframe: false,
        }
    }
}

pub(crate) struct Prepared {
    pub(crate) name: String,
    pub(crate) display: String,
    /// What every view draws: a scene that depends on the eye is built from
    /// the eyes of all the views.
    pub(crate) mesh: MeshedBuilding,
    /// Where the views look and stand, from the scene as built without an eye.
    pub(crate) center: Center,
    pub(crate) distance: f32,
    pub(crate) definitions: crate::Definitions,
    pub(crate) graphs: crate::Graphs,
    /// The pictures taken of it.
    pub(crate) views: Vec<View>,
}

#[derive(Resource)]
struct Batch {
    queue: VecDeque<Prepared>,
    output: PathBuf,
    target: Handle<Image>,
    current: String,
    distance: f32,
    views: Vec<View>,
    view: usize,
    ready_frames: u32,
    pending: bool,
    advance: bool,
    /// When the scene being captured finished its setup: what [`SCENE_BUDGET`]
    /// runs from.
    scene_started: Instant,
    /// The daylight studio each scene is dressed in, or `None` by night.
    studio: Option<crate::studio::Studio>,
}

pub(crate) fn run(catalog: &Catalog, options: &Options) -> Result<()> {
    let output = options.references.as_ref().expect("reference mode");
    std::fs::create_dir_all(output).context("creating reference directory")?;
    let views = views(options)?;
    let queue = prepare(catalog, options, &views)?;
    write_gallery(output, &queue, &views)?;
    render(queue, output, options)
}

/// Render every view of every prepared scene into `output`, one PNG each.
pub(crate) fn render(
    queue: VecDeque<Prepared>,
    output: &std::path::Path,
    options: &Options,
) -> Result<()> {
    let started = Instant::now();
    let count: usize = queue.iter().map(|prepared| prepared.views.len()).sum();
    let rig = crate::viewer::Rig::new(
        options.night,
        options.reference_key,
        options.reference_ambient,
    );
    let studio = crate::studio::Studio::for_rig(&rig);
    let mut app = App::new();
    app.insert_resource(ClearColor(rig.sky))
        .insert_resource(GlobalAmbientLight {
            // By day the studio's sky is the ambient, and a constant on top
            // of it would light the inside of every reveal it occludes.
            brightness: if studio.is_some() {
                0.0
            } else {
                rig.ambient * 0.2
            },
            ..default()
        })
        .insert_resource(crate::viewer::EnvironmentIntensity(rig.ambient * 5.0))
        .insert_resource(rig.key)
        .insert_resource(crate::viewer::Night(rig.night))
        // The gallery is a set of images that have to be the same images next
        // time, and grass that sways answers a different one every run however
        // many frames it waits. `StrandPlugin` brings a breeze; this takes it
        // away again, after the plugin has had its say.
        .insert_resource(materials::wind::StrandWind::still())
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 60.0,
        )))
        .init_resource::<Palette>()
        .init_resource::<materials::runtime_bake::BakeCache>()
        .init_resource::<materials::cards::CardCache>()
        .add_plugins(
            DefaultPlugins
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .set(AssetPlugin {
                    file_path: options.asset_root.to_string_lossy().into_owned(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(bevy::app::TaskPoolPlugin {
                    task_pool_options: bevy::app::TaskPoolOptions::with_num_threads(4),
                })
                .disable::<WinitPlugin>()
                .disable::<bevy::gilrs::GilrsPlugin>()
                .disable::<PipelinedRenderingPlugin>(),
        )
        // After `DefaultPlugins`, because a material plugin registers an asset
        // and an asset needs the `AssetServer` that `AssetPlugin` inserts. The
        // gallery renders whatever a scene binds, and a scene may bind a
        // compiled surface.
        .add_plugins((
            materials::anti_tiling::AntiTilingPlugin,
            materials::shader::ProceduralMaterialPlugin,
            materials::gpu::GpuBakePlugin,
            materials::wind::StrandPlugin,
        ))
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::from_millis(1)))
        // A view may ask for the triangles' edges; off unless it does.
        .add_plugins(bevy::pbr::wireframe::WireframePlugin::default())
        .insert_resource(bevy::pbr::wireframe::WireframeConfig {
            global: false,
            default_color: Color::BLACK,
            ..default()
        })
        .add_systems(Update, tick);
    let target = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            WIDTH,
            HEIGHT,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    app.insert_resource(Batch {
        queue,
        output: output.to_path_buf(),
        target,
        current: String::new(),
        distance: 0.0,
        views: Vec::new(),
        view: 0,
        ready_frames: 0,
        pending: false,
        advance: true,
        scene_started: Instant::now(),
        studio,
    });
    ensure!(
        matches!(app.run(), AppExit::Success),
        "reference rendering failed"
    );
    println!(
        "Rendered {count} references in {:.2}s: {}",
        started.elapsed().as_secs_f64(),
        output.join("index.html").display()
    );
    Ok(())
}

fn prepare(catalog: &Catalog, options: &Options, views: &[View]) -> Result<VecDeque<Prepared>> {
    let scenes = if options.reference_scenes.is_empty() {
        catalog.scenes().iter().collect::<Vec<_>>()
    } else {
        options
            .reference_scenes
            .iter()
            .map(|name| catalog.require(name))
            .collect::<Result<Vec<_>>>()?
    };
    ensure!(!scenes.is_empty(), "no scenes to render");
    let mut queue = VecDeque::new();
    for scene in scenes {
        let name = scene.name().to_owned();
        ensure!(
            !queue.iter().any(|p: &Prepared| p.name == name),
            "duplicate scene: {name}"
        );
        let framed = scene.build_meshed(&ManifoldMesher::default())?;
        bounds(&framed)?;
        let (center, framed_distance) = framing(&framed, GALLERY_FRAMING)?;
        let distance = options.reference_distance.unwrap_or(framed_distance);
        // One build serves every view: each prop at the level the nearest of
        // the views' eyes calls for, so no view draws a prop coarser than its
        // own distance asks, and the scene is set up once rather than once
        // per view.
        let mesh = if scene.depends_on_eye() {
            let eyes: Vec<DVec3> = views
                .iter()
                .map(|view| view_eye(&center, distance, view.yaw, view.pitch))
                .collect();
            let mesh = scene.build_meshed_seen_from(&ManifoldMesher::default(), &eyes)?;
            bounds(&mesh)?;
            println!(
                "{name}: built from {} eyes {distance:.1} m from the framed point, \
                 {} unique triangles (nearest levels: {})",
                eyes.len(),
                crate::viewer::unique_triangles(&mesh),
                crate::viewer::unique_triangles(&framed)
            );
            mesh
        } else {
            framed
        };
        let building = &mesh.building;
        let (graphs, _) = scene.load_graphs(&options.asset_root)?;
        let mut definitions =
            crate::Definitions(scene.load_materials(&options.asset_root, building, &graphs)?);
        if !options.night {
            crate::viewer::by_day(&mut definitions);
        }
        queue.push_back(Prepared {
            name,
            display: scene.display().to_owned(),
            mesh,
            center,
            distance,
            definitions,
            graphs: crate::Graphs(graphs),
            views: views.to_vec(),
        });
    }
    Ok(queue)
}

fn next_scene(world: &mut World) -> Result<bool> {
    let Some(prepared) = world.resource_mut::<Batch>().queue.pop_front() else {
        return Ok(false);
    };
    let setup_started = Instant::now();
    let mut batch = world.resource_mut::<Batch>();
    batch.current = prepared.name;
    batch.distance = prepared.distance;
    batch.views = prepared.views;
    batch.view = 0;
    batch.ready_frames = 0;
    batch.advance = false;
    world.insert_resource(prepared.center);
    world.insert_resource(prepared.definitions);
    world.insert_resource(prepared.graphs);
    // Each scene brings its own graph library, so a key baked or compiled for
    // the last one says nothing about this one. The images live until their
    // handles do; the shaders are registered under ids nothing holds a strong
    // handle to, so forgetting them is what frees them.
    world
        .resource_mut::<materials::runtime_bake::BakeCache>()
        .clear();
    world.resource_scope(
        |world, mut registry: Mut<materials::shader::GraphShaders>| {
            registry.clear(&mut world.resource_mut::<Assets<bevy::shader::Shader>>());
        },
    );
    {
        let mut palette = world.resource_mut::<Palette>();
        palette.handles.clear();
        palette.originals.clear();
        palette.original_anti_tiled.clear();
        palette.anti_tiled.clear();
        palette.heights.clear();
        palette.shaders.clear();
        palette.shadowless.clear();
    }
    spawn_scene(world, prepared.mesh)?;
    // The budget starts here and not before the setup above. The setup bakes
    // the scene's materials in this one call, which takes minutes for a city
    // in a debug build, and a watchdog checked between frames could not stop
    // it if it hung: counting it would only fail a slow scene that finished.
    // What the budget is for is the waiting that follows, for a texture or a
    // capture that never arrives.
    let mut batch = world.resource_mut::<Batch>();
    println!(
        "{}: set up in {:.1}s",
        batch.current,
        setup_started.elapsed().as_secs_f64()
    );
    batch.scene_started = Instant::now();
    Ok(true)
}

/// Replace whatever the gallery drew with `mesh`, dressed, lit and aimed at
/// for the first view.
fn spawn_scene(world: &mut World, mesh: MeshedBuilding) -> Result<()> {
    let entities = world
        .query_filtered::<Entity, With<PreviewObject>>()
        .iter(world)
        .collect::<Vec<_>>();
    for entity in entities {
        world.despawn(entity);
    }
    world.insert_resource(Preview(mesh));
    world
        .run_system_once::<_, (), _>(setup_materials)
        .map_err(|e| anyhow::anyhow!("preparing reference materials: {e:?}"))?;
    world
        .run_system_once(setup)
        .map_err(|e| anyhow::anyhow!("spawning reference scene: {e:?}"))?;
    world
        .run_system_once(crate::viewer::setup_night_lights)
        .map_err(|e| anyhow::anyhow!("lighting reference lamps: {e:?}"))?;
    let batch = world.resource::<Batch>();
    if let Some(studio) = batch.studio {
        let distance = batch.distance;
        crate::studio::dress(world, studio, distance);
    }
    // The strands last, as the interactive viewer runs them: they are spawned
    // off the same elements `setup` just spawned, and a capture of a lawn with
    // no blades in it is the picture this phase exists to replace.
    world
        .run_system_once::<_, (), _>(setup_strands)
        .map_err(|e| anyhow::anyhow!("growing reference strands: {e:?}"))?;
    aim(world);
    Ok(())
}

/// The camera's transform for a view `distance` from what `center` frames,
/// turned by `yaw` and `pitch`, in renderer coordinates.
fn camera_transform(center: &Center, distance: f32, yaw: f32, pitch: f32) -> Transform {
    // The model stands on the origin rather than straddling it, so what the
    // camera frames is half its height up. See `viewer::Center`.
    let framed = center.target();
    let rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch);
    Transform::from_translation(framed + rotation * Vec3::NEG_Z * distance)
        .looking_at(framed, Vec3::Y)
}

/// Where that view's camera stands, in the scene's own coordinates.
fn view_eye(center: &Center, distance: f32, yaw: f32, pitch: f32) -> DVec3 {
    camera_transform(center, distance, yaw, pitch)
        .translation
        .as_dvec3()
        + center.origin
}

/// The current view.
fn current_view(world: &World) -> View {
    let batch = world.resource::<Batch>();
    batch
        .views
        .get(batch.view)
        .cloned()
        .unwrap_or_else(|| View::at("front", -0.5, 0.25))
}

/// The camera's transform for the current view, in renderer coordinates.
fn view_transform(world: &World) -> Transform {
    let view = current_view(world);
    let distance = view.distance.unwrap_or(world.resource::<Batch>().distance);
    camera_transform(world.resource::<Center>(), distance, view.yaw, view.pitch)
}

/// Where the key stands by default, as `viewer::setup` puts it.
const KEY_FROM: Vec3 = Vec3::new(-10.0, 18.0, -14.0);

/// Light the key for the current view: from its usual place, or raking ten degrees above
/// the horizon from forty degrees to the camera's left, so relief across the faces the
/// camera sees throws long shadows.
fn light(world: &mut World) {
    let view = current_view(world);
    let from = if view.raking {
        let elevation = 10_f32.to_radians();
        let yaw = view.yaw + 40_f32.to_radians();
        let level = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
        (level * elevation.cos() + Vec3::Y * elevation.sin()) * 30.0
    } else {
        KEY_FROM
    };
    let keys = world
        .query_filtered::<(Entity, &crate::viewer::RigRole), With<PreviewObject>>()
        .iter(world)
        .filter(|(_, role)| **role == crate::viewer::RigRole::Key)
        .map(|(entity, _)| entity)
        .collect::<Vec<_>>();
    for key in keys {
        world
            .entity_mut(key)
            .insert(Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y));
    }
    world
        .resource_mut::<bevy::pbr::wireframe::WireframeConfig>()
        .global = view.wireframe;
}

fn aim(world: &mut World) {
    light(world);
    let transform = view_transform(world);
    let target = world.resource::<Batch>().target.clone();
    let cameras = world
        .query_filtered::<Entity, With<Camera3d>>()
        .iter(world)
        .collect::<Vec<_>>();
    for camera in cameras {
        world.entity_mut(camera).insert((
            transform,
            RenderTarget::Image(target.clone().into()),
            Msaa::Off,
            bevy::render::view::NoIndirectDrawing,
        ));
    }
}

fn tick(world: &mut World) {
    if let Err(error) = step(world) {
        eprintln!("Reference capture failed: {error:#}");
        world.write_message(AppExit::error());
    }
}

fn palette_textures_ready(world: &World) -> Result<bool> {
    let server = world.resource::<AssetServer>();
    if let Some(store) = world.get_resource::<Assets<materials::anti_tiling::AntiTilingMaterial>>()
    {
        for handle in world.resource::<Palette>().anti_tiled.values() {
            let Some(material) = store.get(handle) else {
                continue;
            };
            if material.extension.pending_splat.is_some() {
                return Ok(false);
            }
            for splat_handle in [
                &material.extension.splat_base_color,
                &material.extension.splat_normal,
                &material.extension.splat_orm,
                &material.extension.splat_height,
            ]
            .into_iter()
            .flatten()
            {
                let Some(state) = server.get_load_state(splat_handle.id()) else {
                    continue;
                };
                if let bevy::asset::LoadState::Failed(error) = state {
                    anyhow::bail!("splat texture failed: {error}");
                }
                if !server.is_loaded_with_dependencies(splat_handle.id()) {
                    return Ok(false);
                }
            }
        }
    }
    for material in world.resource::<Palette>().originals.values() {
        for handle in [
            &material.base_color_texture,
            &material.normal_map_texture,
            &material.metallic_roughness_texture,
            &material.emissive_texture,
        ]
        .into_iter()
        .flatten()
        {
            // A runtime-baked map was handed to `Assets<Image>` directly and
            // the server has never heard of it, so it has no load state and
            // nothing to wait for. Only a map that came from a file does.
            let Some(state) = server.get_load_state(handle.id()) else {
                continue;
            };
            if let bevy::asset::LoadState::Failed(error) = state {
                anyhow::bail!("texture failed: {error}");
            }
            if !server.is_loaded_with_dependencies(handle.id()) {
                return Ok(false);
            }
        }
    }
    for handle in world.resource::<Palette>().heights.values() {
        let Some(state) = server.get_load_state(handle.id()) else {
            continue;
        };
        if let bevy::asset::LoadState::Failed(error) = state {
            anyhow::bail!("height texture failed: {error}");
        }
        if !server.is_loaded_with_dependencies(handle.id()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn step(world: &mut World) -> Result<()> {
    // Advance first, so the budget checked is the scene now being captured and
    // the first frame has a scene to name.
    if world.resource::<Batch>().advance && !next_scene(world)? {
        world.write_message(AppExit::Success);
        return Ok(());
    }
    {
        let batch = world.resource::<Batch>();
        within_budget(&batch.current, batch.scene_started.elapsed())?;
    }
    if world.resource::<Batch>().pending || !palette_textures_ready(world)? {
        return Ok(());
    }
    let mut batch = world.resource_mut::<Batch>();
    batch.ready_frames += 1;
    if batch.ready_frames < WARMUP {
        return Ok(());
    }
    batch.pending = true;
    let view = batch
        .views
        .get(batch.view)
        .map_or_else(|| "front".to_owned(), |view| view.name.clone());
    let path = batch.output.join(format!("{}-{view}.png", batch.current));
    let target = batch.target.clone();
    world.spawn(Screenshot::image(target)).observe(
        move |event: On<ScreenshotCaptured>,
              mut batch: ResMut<Batch>,
              mut exit: MessageWriter<AppExit>,
              mut commands: Commands| {
            let result = event
                .image
                .clone()
                .try_into_dynamic()
                .map_err(anyhow::Error::from)
                .and_then(|image| image.to_rgb8().save(&path).map_err(anyhow::Error::from));
            if let Err(error) = result {
                eprintln!("Saving {} failed: {error}", path.display());
                exit.write(AppExit::error());
                return;
            }
            println!("saved {}", path.display());
            batch.pending = false;
            batch.ready_frames = 0;
            batch.view += 1;
            if batch.view == batch.views.len() {
                batch.advance = true;
            } else {
                commands.queue(aim);
            }
        },
    );
    Ok(())
}

fn write_gallery(
    output: &std::path::Path,
    scenes: &VecDeque<Prepared>,
    views: &[View],
) -> Result<()> {
    let mut html = String::from(
        "<!doctype html><meta charset='utf-8'><title>Building references</title><style>body{background:#151a21;color:#ddd;font:16px system-ui;margin:32px}section{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:16px}img{width:100%}figure{margin:0}h2{margin-top:40px}a{color:inherit}</style><h1>Building references</h1><p>Fixed studio, 800×600, FXAA. By day: a sun, the sky that lights the model drawn as its backdrop, and a mid-grey ground, through an HDR camera (the preview's studio.rs). Front / rear / elevated. For visual inspection; there is no pixel baseline. Click any image for full resolution.</p>",
    );
    let mut manifest = String::from(
        "scene\tview\twidth\theight\tyaw\tpitch\tdistance\tinstances\tunique_triangles\n",
    );
    for scene in scenes {
        write!(html, "<h2>{}</h2><section>", scene.display)?;
        let distance = scene.distance;
        // What the views draw: every view of a scene draws the same build.
        let triangles = crate::viewer::unique_triangles(&scene.mesh);
        for View {
            name: view,
            yaw,
            pitch,
            ..
        } in views
        {
            let file = format!("{}-{view}.png", scene.name);
            write!(
                html,
                "<figure><a href='{file}'><img src='{file}'></a><figcaption>{view}</figcaption></figure>"
            )?;
            writeln!(
                manifest,
                "{}\t{view}\t{WIDTH}\t{HEIGHT}\t{yaw}\t{pitch}\t{distance}\t{}\t{triangles}",
                scene.name,
                scene.mesh.building.recipe().instances.len()
            )?;
        }
        html.push_str("</section>");
    }
    std::fs::write(output.join("index.html"), html)?;
    std::fs::write(output.join("manifest.tsv"), manifest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything below the screenshot is ordinary code: the queue, the two
    /// writers and the framing. Only the capture itself needs a GPU, and
    /// nothing here starts one.
    fn options(arguments: &[&str]) -> Options {
        Options::try_parse_for(&crate::tests::catalog(), arguments).expect("options")
    }

    fn prepared(catalog: &Catalog, options: &Options) -> Result<VecDeque<Prepared>> {
        prepare(catalog, options, &views(options)?)
    }

    #[test]
    fn preparing_the_queue_meshes_every_requested_scene_in_the_order_asked_for() {
        let catalog = crate::tests::catalog();
        let queue = prepared(
            &catalog,
            &options(&[
                "preview",
                "--references",
                "out",
                "--reference-scenes",
                "two,one",
            ]),
        )
        .expect("both scenes mesh");
        assert_eq!(
            queue.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["two", "one"]
        );
        assert_eq!(queue[0].display, "Two");
        for prepared in &queue {
            assert_eq!(prepared.mesh.parts.len(), 1, "the part was evaluated");
            assert!(prepared.definitions.0.is_none(), "no library, no preflight");
        }

        // Without a selection the gallery renders the whole catalog.
        let all = prepared(&catalog, &options(&["preview", "--references", "out"]))
            .expect("the whole catalog meshes");
        assert_eq!(all.len(), catalog.scenes().len());
    }

    #[test]
    fn an_unknown_reference_scene_reports_the_ones_that_exist() {
        // The command line rejects this too, but a downstream binary can build
        // its own Options, so the queue has to say it as well.
        let mut options = options(&["preview", "--references", "out"]);
        options.reference_scenes = vec!["three".into()];
        let Err(error) = prepared(&crate::tests::catalog(), &options) else {
            panic!("an unknown scene must not silently render nothing");
        };
        let error = error.to_string();
        assert!(error.contains("three"), "{error}");
        assert!(error.contains("one, two"), "{error}");
    }

    #[test]
    fn the_gallery_writes_an_index_and_one_manifest_row_per_view() {
        let output = tempfile::TempDir::new().expect("temp dir");
        let queue = prepared(
            &crate::tests::catalog(),
            &options(&[
                "preview",
                "--references",
                "out",
                "--reference-scenes",
                "one",
            ]),
        )
        .expect("scene meshes");
        write_gallery(output.path(), &queue, &views(&options(&[])).expect("views"))
            .expect("gallery");

        let html = std::fs::read_to_string(output.path().join("index.html")).expect("index");
        for (view, ..) in VIEWS {
            let file = format!("one-{view}.png");
            assert!(html.contains(&format!("<img src=\'{file}\'>")), "{html}");
        }

        let manifest = std::fs::read_to_string(output.path().join("manifest.tsv")).expect("tsv");
        let mut lines = manifest.lines();
        let columns = lines.next().expect("header").split('\t').count();
        let rows = lines.collect::<Vec<_>>();
        assert_eq!(rows.len(), VIEWS.len(), "one row per view of the one scene");

        let front: Vec<&str> = rows[0].split('\t').collect();
        assert_eq!(front.len(), columns);
        assert_eq!(&front[..4], ["one", "front", "800", "600"]);
        assert_eq!(front[7], "1", "one instance");
        assert!(
            front[6].parse::<f32>().expect("distance") > 1.0,
            "the camera stands off the building"
        );
    }

    #[test]
    fn a_scene_seen_from_the_eye_is_built_once_from_every_view_and_counted_as_drawn() {
        use std::sync::{Arc, Mutex};
        let asked: Arc<Mutex<Vec<Vec<DVec3>>>> = Arc::default();
        let record = Arc::clone(&asked);
        let catalog =
            Catalog::new().scene(crate::Scene::seen_from("seen", move |eyes: &[DVec3]| {
                record.lock().expect("lock").push(eyes.to_vec());
                // Seen from an eye the scene is a different building, so the
                // manifest shows which of the two the views draw.
                let id = if eyes.is_empty() {
                    "test:framed"
                } else {
                    "test:seen"
                };
                let mut building = crate::tests::cube(id)?;
                if !eyes.is_empty() {
                    let recipe = building.recipe().clone();
                    building = ashlar::Building::builder(id)
                        .part(recipe.parts[0].clone())
                        .material("shell", "test:grey")
                        .instance(ashlar::Instance::new("a", "test:block"))
                        .instance(
                            ashlar::Instance::new("b", "test:block")
                                .placed(ashlar::Pose::at([3.0, 0.0, 0.0])),
                        )
                        .build()?;
                }
                Ok(ashlar_manifold::mesh_building(
                    &building,
                    &ManifoldMesher::default(),
                )?)
            }));
        let options = options(&["preview", "--references", "out"]);
        let queue = prepared(&catalog, &options).expect("the scene builds");
        let asked = asked.lock().expect("lock").clone();
        assert_eq!(asked.len(), 2, "once to frame it and once for every view");
        assert_eq!(asked[0], [] as [ashlar::glam::DVec3; 0]);
        assert_eq!(asked[1].len(), VIEWS.len());
        let prepared = &queue[0];
        let framed = prepared.center.target().as_dvec3() + prepared.center.origin;
        for eye in &asked[1] {
            let metres = (*eye - framed).length();
            assert!(
                (metres - f64::from(prepared.distance)).abs() < 1e-3,
                "each eye stands at the view's distance: {metres}"
            );
        }
        assert_eq!(prepared.mesh.building.recipe().instances.len(), 2);

        let output = tempfile::TempDir::new().expect("temp dir");
        write_gallery(output.path(), &queue, &views(&options).expect("views")).expect("gallery");
        let manifest = std::fs::read_to_string(output.path().join("manifest.tsv")).expect("tsv");
        for row in manifest.lines().skip(1) {
            let row: Vec<&str> = row.split('\t').collect();
            assert_eq!(row[7], "2", "the instances the views draw");
            assert_eq!(
                row[8],
                crate::viewer::unique_triangles(&prepared.mesh).to_string()
            );
        }
    }

    #[test]
    fn the_time_budget_is_per_scene_and_a_timeout_names_the_scene() {
        // The budget is what one scene gets, so a scene spawned after the
        // batch has run for an hour starts with all of it.
        within_budget("corporate", Duration::ZERO).expect("a fresh scene");
        within_budget(
            "corporate",
            SCENE_BUDGET.saturating_sub(Duration::from_secs(1)),
        )
        .expect("just inside the budget");
        let Err(error) = within_budget("corporate", SCENE_BUDGET) else {
            panic!("a scene past its budget must fail the run");
        };
        let error = error.to_string();
        assert!(error.contains("`corporate`"), "{error}");
        assert!(error.contains("per scene"), "{error}");
    }

    #[test]
    fn reference_cli_is_separate_from_interactive_and_export_modes() {
        let catalog = crate::tests::catalog();
        let options = Options::try_parse_for(
            &catalog,
            [
                "preview",
                "--references",
                "out",
                "--reference-scenes",
                "one,two",
            ],
        )
        .expect("reference selection");
        assert_eq!(options.reference_scenes.len(), 2);
        assert!(
            Options::try_parse_for(&catalog, ["preview", "--reference-scenes", "one"]).is_err()
        );
        assert!(
            Options::try_parse_for(
                &catalog,
                ["preview", "--references", "out", "--screenshot", "shot.png"]
            )
            .is_err()
        );
        assert!(
            Options::try_parse_for(&catalog, ["preview", "--scene", "absent"]).is_err(),
            "scene names are validated against the catalog"
        );
    }
}
