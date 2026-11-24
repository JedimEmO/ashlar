//! The frame under a temporal resolve, and the soft shadows it resolves.
//!
//! Two cases run without a GPU, on wgpu's noop device as
//! `tests/webgpu_limits.rs` opens it: a camera with Bevy's TAA files its
//! particles after the resolve and one without files them in the transparent
//! phase, and every soft-shadow patch finds its line exactly once in the shaders
//! Bevy ships.
//!
//! The rest open a small studio on a GPU, each with a camera of its own, and
//! are `#[ignore]`d; `just draw` runs them:
//!
//! - A door turning on its hinge under TAA, against the same door held still
//!   with its history reset. With the cooked prepass reporting where each
//!   vertex was a frame ago the two match; with no motion of its own the door
//!   leaves a trail.
//! - Motes over a wall, whose added light under TAA is the light they add
//!   without it, because they are drawn after the resolve.
//! - The sun's penumbra on the ground beside a wall's shadow, read across the
//!   shadow's edge near the wall and far from it, and either side of a cascade
//!   bound: it widens with the distance from the caster, and not at the bound.
//! - A shut room of separate slabs under a grazing sun, which takes no sun
//!   inside because its pieces cast with both faces.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]

use std::time::Duration;

use ashlar_bevy::{
    anti_tiling::{AntiTilingMaterial, ashlar_surface},
    clock::AshlarClock,
    environment::AshlarSoftShadow,
    particles::{AshlarEffect, AshlarEmitter, ParticleBlend, ParticleLight, SpawnShape},
};
use bevy::{
    anti_alias::taa::TemporalAntiAliasing,
    app::{TaskPoolOptions, TaskPoolPlugin},
    camera::{Hdr, RenderTarget},
    core_pipeline::{core_3d::Transparent3d, tonemapping::Tonemapping},
    light::{CascadeShadowConfigBuilder, ShadowFilteringMethod},
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        camera::MipBias,
        error_handler::{RenderErrorHandler, RenderErrorPolicy},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_phase::ViewSortedRenderPhases,
        render_resource::{CachedPipelineState, PipelineCache, TextureFormat},
        renderer::RenderDevice,
        settings::{WgpuFeatures, WgpuLimits, WgpuSettings},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};

// --------------------------------------------------------------------------
// Without a GPU
// --------------------------------------------------------------------------

/// What wgpu refused while a test ran.
#[derive(Resource, Default)]
struct Refused(Vec<String>);

/// wgpu's noop device, as `tests/webgpu_limits.rs` makes it: it validates and
/// executes nothing.
fn noop_device() -> bevy::render::settings::RenderCreation {
    use bevy::render::{
        renderer::{RenderAdapter, RenderAdapterInfo, RenderInstance, RenderQueue},
        settings::RenderResources,
    };

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions {
                enable: true,
                // wgpu 30 checks indirect draws against the adapter\'s storage
                // alignment, and the noop adapter\'s own answer of 1 fails it.
                limits: Some(wgpu::Limits {
                    min_storage_buffer_offset_alignment: 256,
                    min_uniform_buffer_offset_alignment: 256,
                    ..wgpu::Limits::unlimited()
                }),
                ..Default::default()
            },
            ..default()
        },
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("wgpu's noop backend offers an adapter");
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: WgpuFeatures::empty(),
        required_limits: WgpuLimits {
            max_sampled_textures_per_shader_stage: 24,
            max_storage_textures_per_shader_stage: 8,
            ..WgpuLimits::defaults()
        },
        ..default()
    }))
    .expect("the noop adapter takes the limits");
    let info = adapter.get_info();
    bevy::render::settings::RenderCreation::Manual(Box::new(RenderResources(
        RenderDevice::from(device),
        RenderQueue::new(queue),
        RenderAdapterInfo::new(info),
        RenderAdapter::new(adapter),
        RenderInstance::new(instance),
    )))
}

/// Bevy on `render` with no window, `extra` added after `DefaultPlugins`.
fn app_on(render: bevy::render::settings::RenderCreation, extra: impl Plugin) -> App {
    let mut app = App::new();
    app.init_resource::<Refused>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 60.0,
        )))
        .insert_resource(RenderErrorHandler(|error, main_world, _| {
            main_world
                .resource_mut::<Refused>()
                .0
                .push(error.description.clone());
            RenderErrorPolicy::StopRendering
        }))
        .add_plugins(
            DefaultPlugins
                .set(RenderPlugin {
                    render_creation: render,
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(TaskPoolPlugin {
                    task_pool_options: TaskPoolOptions::with_num_threads(4),
                })
                .disable::<WinitPlugin>()
                .disable::<bevy::gilrs::GilrsPlugin>()
                .disable::<PipelinedRenderingPlugin>()
                .disable::<bevy::log::LogPlugin>(),
        )
        .add_plugins(extra);
    app.finish();
    app.cleanup();
    app
}

/// A plugin that adds nothing, for an app of Bevy's alone.
struct Nothing;

impl Plugin for Nothing {
    fn build(&self, _: &mut App) {}
}

/// A 64-texel `Hdr` target and a camera on it at `order`, looking at the
/// origin from four metres.
fn small_camera(world: &mut World, order: isize) -> EntityWorldMut<'_> {
    let image = world
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            64,
            64,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    world.spawn((
        Camera3d::default(),
        Camera { order, ..default() },
        RenderTarget::Image(image.into()),
        Hdr,
        Msaa::Off,
        Transform::from_xyz(0.0, 0.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ))
}

#[test]
fn a_view_with_a_temporal_filter_draws_its_particles_after_the_resolve() {
    let mut app = app_on(noop_device(), ashlar_bevy::baked::AshlarPlugin::default());
    let world = app.world_mut();
    let temporal = small_camera(world, 0)
        .insert(TemporalAntiAliasing::default())
        .id();
    let plain = small_camera(world, 1).id();
    for (seed, blend) in [(1, ParticleBlend::Add), (2, ParticleBlend::Alpha)] {
        world.spawn((
            AshlarEmitter::new(
                AshlarEffect {
                    blend,
                    ..AshlarEffect::DEFAULT
                },
                seed,
            ),
            Transform::default(),
        ));
    }
    for _ in 0..12 {
        app.update();
    }
    let refused = &app.world().resource::<Refused>().0;
    assert!(refused.is_empty(), "wgpu refused:\n{}", refused.join("\n"));

    let render = app.sub_app(RenderApp).world();
    let resolved = ashlar_bevy::particles::render::resolved_draws(render);
    let transparent = |camera: Entity| {
        render
            .resource::<ViewSortedRenderPhases<Transparent3d>>()
            .iter()
            .filter(|(view, _)| view.main_entity.id() == camera)
            .map(|(_, phase)| phase.items.len())
            .sum::<usize>()
    };
    println!(
        "after the resolve {resolved:?}; in the transparent phase, temporal {} and plain {}",
        transparent(temporal),
        transparent(plain)
    );
    assert_eq!(
        resolved,
        [(temporal, 2)],
        "the temporal camera's two emitters, and nothing of the plain camera's, are drawn after \
         the resolve"
    );
    assert_eq!(
        transparent(temporal),
        0,
        "the temporal camera files no particle in the transparent phase"
    );
    assert_eq!(
        transparent(plain),
        2,
        "the plain camera files its two in the transparent phase"
    );

    // And each was specialised for where it is drawn.
    let cache = render.resource::<PipelineCache>();
    let drawn = |resolved: bool| {
        cache.pipelines().any(|pipeline| {
            matches!(
                &pipeline.descriptor,
                bevy::render::render_resource::PipelineDescriptor::RenderPipelineDescriptor(d)
                    if d.label.as_deref() == Some(ashlar_bevy::particles::render::DRAW_LABEL)
                        && d.vertex.shader_defs.iter().any(|def| matches!(
                            def,
                            bevy::shader::ShaderDefVal::Bool(name, _) if name == "ASHLAR_RESOLVED"
                        )) == resolved
            ) && matches!(pipeline.state, CachedPipelineState::Ok(_))
        })
    };
    assert!(
        drawn(true),
        "no draw pipeline with ASHLAR_RESOLVED compiled"
    );
    assert!(drawn(false), "no draw pipeline without it compiled");
}

#[test]
fn every_patch_finds_its_line_once_in_bevys_shaders() {
    use ashlar_bevy::environment::{
        SHADOW_BLOCKER_PATCH, SUN_PCSS_CALL_PATCH, SUN_PCSS_FUNCTION_PATCH, SUN_PCSS_IMPORT_PATCH,
    };
    // Bevy alone, so its shaders are read as it ships them.
    let mut app = app_on(noop_device(), Nothing);
    let mut texts = (None, None);
    for _ in 0..20 {
        app.update();
        for (_, shader) in app.world().resource::<Assets<Shader>>().iter() {
            let bevy::shader::Source::Wesl(text) = &shader.source else {
                continue;
            };
            if !shader.path.contains("bevy_pbr") {
                continue;
            }
            if shader.path.ends_with("render/shadow_sampling.wesl") {
                texts.0 = Some(text.to_string());
            } else if shader.path.ends_with("render/shadows.wesl") {
                texts.1 = Some(text.to_string());
            }
        }
        if texts.0.is_some() && texts.1.is_some() {
            break;
        }
    }
    let (Some(sampling), Some(shadows)) = texts else {
        panic!("Bevy's shadow shaders did not load");
    };
    for (name, text, patches) in [
        (
            "shadow_sampling.wesl",
            &sampling,
            [SHADOW_BLOCKER_PATCH, SUN_PCSS_FUNCTION_PATCH],
        ),
        (
            "shadows.wesl",
            &shadows,
            [SUN_PCSS_IMPORT_PATCH, SUN_PCSS_CALL_PATCH],
        ),
    ] {
        for [find, replace] in patches {
            assert_eq!(
                text.matches(find).count(),
                1,
                "{name}: a patch's line is not there exactly once:\n{find}"
            );
            assert!(!text.contains(replace), "{name} is already patched");
        }
    }
}

// --------------------------------------------------------------------------
// On a GPU
// --------------------------------------------------------------------------

/// Frames a case may take before it is called stuck.
const FRAMES: u32 = 900;

/// Frames a temporal camera is given to settle: eight jitter cycles.
const RESOLVE: u32 = 64;

#[derive(Resource)]
struct Target(Handle<Image>);

#[derive(Resource, Default)]
struct Captured(Option<Image>);

/// A camera on a `side`-texel target in an app on the GPU, and what it saw.
struct Studio {
    app: App,
    camera: Entity,
    side: u32,
    fov: f32,
}

impl Studio {
    /// The app, its fill light and its camera at `eye` looking at `look` with
    /// a vertical field of view of `fov`, temporal or not.
    fn open(side: u32, fov: f32, eye: Vec3, look: Vec3, fill: f32, temporal: bool) -> Self {
        let mut app = app_on(
            WgpuSettings::default().into(),
            ashlar_bevy::baked::AshlarPlugin::default(),
        );
        app.init_resource::<Captured>()
            .insert_resource(GlobalAmbientLight {
                brightness: fill,
                ..default()
            });
        let target =
            app.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    side,
                    side,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        app.insert_resource(Target(target.clone()));
        let mut camera = app.world_mut().spawn((
            Camera3d::default(),
            RenderTarget::Image(target.into()),
            Projection::from(PerspectiveProjection {
                fov,
                aspect_ratio: 1.0,
                ..default()
            }),
            Hdr,
            Msaa::Off,
            Tonemapping::None,
            Transform::from_translation(eye).looking_at(look, Vec3::Y),
        ));
        if temporal {
            camera.insert((
                TemporalAntiAliasing::default(),
                MipBias(0.0),
                ShadowFilteringMethod::Temporal,
            ));
        }
        let camera = camera.id();
        Self {
            app,
            camera,
            side,
            fov,
        }
    }

    fn world(&mut self) -> &mut World {
        self.app.world_mut()
    }

    /// One frame, failing on anything wgpu refused.
    fn frame(&mut self) {
        self.app.update();
        let refused = &self.app.world().resource::<Refused>().0;
        assert!(refused.is_empty(), "wgpu refused:\n{}", refused.join("\n"));
    }

    /// Frames until every pipeline has compiled and no settle is running.
    fn warm(&mut self) {
        let mut frames = 0;
        loop {
            self.frame();
            frames += 1;
            let render = self.app.sub_app(RenderApp).world();
            let cache = render.resource::<PipelineCache>();
            let waiting = cache.pipelines().any(|pipeline| {
                matches!(
                    pipeline.state,
                    CachedPipelineState::Queued | CachedPipelineState::Creating(_)
                )
            });
            let settling = self.app.world().resource::<AshlarClock>().is_settling();
            if !waiting && !settling && frames > 4 {
                break;
            }
            assert!(frames < FRAMES, "the pipelines did not compile");
        }
        self.assert_no_pipeline_failed();
    }

    fn assert_no_pipeline_failed(&self) {
        let cache = self
            .app
            .sub_app(RenderApp)
            .world()
            .resource::<PipelineCache>();
        let failed: Vec<String> = cache
            .pipelines()
            .filter_map(|pipeline| match &pipeline.state {
                CachedPipelineState::Err(
                    bevy::shader::ShaderCacheError::ShaderNotLoaded(_)
                    | bevy::shader::ShaderCacheError::ShaderImportNotYetAvailable,
                ) => None,
                CachedPipelineState::Err(error) => Some(error.to_string()),
                _ => None,
            })
            .collect();
        assert!(
            failed.is_empty(),
            "pipelines failed:\n{}",
            failed.join("\n")
        );
    }

    /// The frame drawn in the next update, as a [`Shot`].
    fn capture(&mut self) -> Shot {
        self.app.world_mut().resource_mut::<Captured>().0 = None;
        let target = self.app.world().resource::<Target>().0.clone();
        self.app
            .world_mut()
            .spawn(Screenshot::image(target))
            .observe(
                |event: On<ScreenshotCaptured>, mut captured: ResMut<Captured>| {
                    captured.0 = Some(event.image.clone());
                },
            );
        self.frame();
        let mut frames = 0;
        while self.app.world().resource::<Captured>().0.is_none() {
            assert!(frames < 60, "no frame came back");
            self.frame();
            frames += 1;
        }
        let image = self.app.world().resource::<Captured>().0.clone().unwrap();
        dump(&image);
        Shot::of(&image, self.side)
    }

    /// Reset the camera's history and let it settle.
    fn settle(&mut self) {
        let camera = self.camera;
        if let Some(mut taa) = self.world().get_mut::<TemporalAntiAliasing>(camera) {
            taa.reset = true;
        }
        for _ in 0..RESOLVE {
            self.frame();
        }
    }

    /// Where `point` lands in the frame, in pixels, from the camera's own
    /// transform and projection.
    fn pixel_of(&self, point: Vec3) -> Vec2 {
        let view = self
            .app
            .world()
            .get::<Transform>(self.camera)
            .unwrap()
            .to_matrix()
            .inverse();
        let projection = bevy::math::proj::perspective_infinite_reverse(self.fov, 1.0, 0.1);
        let clip = projection * view * point.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        #[expect(clippy::cast_precision_loss, reason = "a frame a few hundred wide")]
        let side = self.side as f32;
        Vec2::new((ndc.x * 0.5 + 0.5) * side, (0.5 - ndc.y * 0.5) * side)
    }

    /// How far in front of the camera `point` is, along its view.
    fn depth_of(&self, point: Vec3) -> f32 {
        let at = self.app.world().get::<Transform>(self.camera).unwrap();
        (point - at.translation).dot(*at.forward())
    }
}

/// With `ASHLAR_TEMPORAL_DUMP=<dir>`, writes each capture there as a PNG named
/// after the test thread and a count.
fn dump(image: &Image) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let Some(dir) = std::env::var_os("ASHLAR_TEMPORAL_DUMP") else {
        return;
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let name = std::thread::current()
        .name()
        .unwrap_or("temporal")
        .replace("::", "-");
    let file = dir.join(format!(
        "{name}-{}.png",
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    image
        .clone()
        .try_into_dynamic()
        .unwrap()
        .to_rgba8()
        .save(&file)
        .unwrap();
}

/// A captured frame: its 8-bit codes and their linear values.
struct Shot {
    side: u32,
    codes: Vec<[u8; 4]>,
    linear: Vec<[f32; 3]>,
}

impl Shot {
    fn of(image: &Image, side: u32) -> Self {
        assert_eq!(
            image.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );
        let codes: Vec<[u8; 4]> = image.data.as_ref().unwrap().as_chunks::<4>().0.to_vec();
        let linear = codes
            .iter()
            .map(|texel| {
                [0, 1, 2].map(|channel| {
                    let c = f32::from(texel[channel]) / 255.0;
                    if c <= 0.040_45 {
                        c / 12.92
                    } else {
                        ((c + 0.055) / 1.055).powf(2.4)
                    }
                })
            })
            .collect();
        Self {
            side,
            codes,
            linear,
        }
    }

    fn luma(&self, x: u32, y: u32) -> f32 {
        let [red, green, blue] = self.linear[(y * self.side + x) as usize];
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    /// The luma at `at`, bilinear between the four pixel centres round it.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a point inside the frame"
    )]
    fn luma_at(&self, at: Vec2) -> f32 {
        let p = at - Vec2::splat(0.5);
        let (x0, y0) = (p.x.floor().max(0.0) as u32, p.y.floor().max(0.0) as u32);
        let (x1, y1) = ((x0 + 1).min(self.side - 1), (y0 + 1).min(self.side - 1));
        let (fx, fy) = (p.x - p.x.floor(), p.y - p.y.floor());
        let top = self.luma(x0, y0) * (1.0 - fx) + self.luma(x1, y0) * fx;
        let bottom = self.luma(x0, y1) * (1.0 - fx) + self.luma(x1, y1) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// The sum of every pixel's luma.
    fn total(&self) -> f32 {
        (0..self.side)
            .flat_map(|y| (0..self.side).map(move |x| (x, y)))
            .map(|(x, y)| self.luma(x, y))
            .sum()
    }
}

/// The pixels whose summed |ΔRGB| between `a` and `b` is over
/// [`GHOST_THRESHOLD`].
fn ghost(a: &Shot, b: &Shot) -> usize {
    a.codes
        .iter()
        .zip(&b.codes)
        .filter(|(p, q)| {
            (0..3).map(|k| u32::from(p[k].abs_diff(q[k]))).sum::<u32>() > GHOST_THRESHOLD
        })
        .count()
}

/// A changed pixel, summed over the three channels, in 8-bit codes.
const GHOST_THRESHOLD: u32 = 60;

/// A cooked box: Bevy's cuboid of `size`, centred on its origin, uploaded in
/// the compact vertex layout every cooked piece has, so it draws through the
/// cooked surface's own prepass.
fn cooked_box(size: Vec3) -> Mesh {
    cooked(&Mesh::from(Cuboid::from_size(size)))
}

/// `source`, a Bevy mesh with positions, normals and uvs, in the compact
/// vertex layout.
fn cooked(source: &Mesh) -> Mesh {
    use ashlar::glam::DVec3;
    let floats = |attribute| match source.attribute(attribute) {
        Some(bevy::mesh::VertexAttributeValues::Float32x3(values)) => values.clone(),
        _ => panic!("a cuboid has positions and normals"),
    };
    let uvs = match source.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(bevy::mesh::VertexAttributeValues::Float32x2(values)) => values.clone(),
        _ => panic!("a cuboid has uvs"),
    };
    let indices: Vec<u32> = source
        .indices()
        .unwrap()
        .iter()
        .map(|i| u32::try_from(i).unwrap())
        .collect();
    let to_d = |v: &[f32; 3]| DVec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
    let triangles = indices.len() / 3;
    let mesh = ashlar::TriangleMesh {
        positions: floats(Mesh::ATTRIBUTE_POSITION).iter().map(to_d).collect(),
        normals: floats(Mesh::ATTRIBUTE_NORMAL).iter().map(to_d).collect(),
        uvs: uvs
            .iter()
            .map(|uv| [f64::from(uv[0]), f64::from(uv[1])])
            .collect(),
        indices,
        sources: vec![ashlar::FaceSource::BODY; triangles],
        colors: None,
        attributes: std::collections::BTreeMap::default(),
    };
    ashlar_bevy::mesh_compact(&mesh, &[], &ashlar::occlusion::OccluderBvh::build(&[])).unwrap()
}

/// A cooked surface of one colour.
fn cooked_material(world: &mut World, colour: Color) -> Handle<AntiTilingMaterial> {
    world
        .resource_mut::<Assets<AntiTilingMaterial>>()
        .add(ashlar_surface(
            StandardMaterial {
                base_color: colour,
                perceptual_roughness: 1.0,
                reflectance: 0.0,
                ..default()
            },
            None,
        ))
}

/// A plain surface of one colour.
fn plain_material(world: &mut World, colour: Color) -> Handle<StandardMaterial> {
    world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color: colour,
            perceptual_roughness: 1.0,
            reflectance: 0.0,
            ..default()
        })
}

/// The door's hinge: the angle it turns to, and how many more frames it
/// turns for.
#[derive(Component)]
struct Hinge {
    angle: f32,
    turns: u32,
}

/// The door's speed, radians a second.
const SWING: f32 = 1.5;

fn swing(time: Res<Time>, mut hinges: Query<(&mut Hinge, &mut Transform)>) {
    for (mut hinge, mut at) in &mut hinges {
        if hinge.turns > 0 {
            hinge.turns -= 1;
            hinge.angle += SWING * time.delta_secs();
        }
        at.rotation = Quat::from_rotation_y(hinge.angle);
    }
}

/// The ghost count between the door turning and the door held, the most the
/// cooked prepass may leave: the first measurement plus a quarter. Measured
/// 2026-11-21 on an RTX 4090 at 512 pixels: 1,060 with the door's motion
/// reported, the antialiasing an edge in motion has not yet gathered, and
/// 1,614 with `previous_world_position = world`, where TAA's neighbourhood
/// clip leaves a trail a pixel wider along every moving edge.
const DOOR_GHOST_CEILING: usize = 1_325;

#[test]
#[ignore = "needs a GPU: just draw"]
fn a_door_swinging_under_taa_leaves_no_trail() {
    // Close enough that the door's free edge crosses about four pixels a
    // frame, so a trail is wider than the antialiasing an edge in motion
    // loses anyway.
    let mut studio = Studio::open(
        512,
        50_f32.to_radians(),
        Vec3::new(0.1, 1.0, 1.6),
        Vec3::new(0.1, 1.0, -0.5),
        3_000.0,
        true,
    );
    studio.app.add_systems(Update, swing);
    let world = studio.world();
    let wall = plain_material(world, Color::linear_rgb(0.7, 0.7, 0.7));
    let backdrop = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(6.0, 4.0, 0.1));
    world.spawn((
        Mesh3d(backdrop),
        MeshMaterial3d(wall),
        Transform::from_xyz(0.0, 1.0, -1.5),
    ));
    let door_mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(cooked_box(Vec3::new(0.9, 2.0, 0.05)));
    let door_material = cooked_material(world, Color::linear_rgb(0.4, 0.04, 0.03));
    let hinge = world
        .spawn((
            // Half open, where its free edge crosses the view fastest.
            Hinge {
                angle: 0.6,
                turns: 0,
            },
            Transform::from_xyz(-0.45, 0.0, 0.0),
            Visibility::default(),
        ))
        .with_children(|hinge| {
            hinge.spawn((
                Mesh3d(door_mesh),
                MeshMaterial3d(door_material),
                Transform::from_xyz(0.45, 1.0, 0.0),
            ));
        })
        .id();
    studio.warm();
    studio.settle();
    // Turning for a quarter of a second, the last of its frames taken in
    // motion; it then stays where that frame had it.
    studio.world().get_mut::<Hinge>(hinge).unwrap().turns = 16;
    for _ in 0..15 {
        studio.frame();
    }
    let moving = studio.capture();
    assert_eq!(studio.world().get::<Hinge>(hinge).unwrap().turns, 0);
    // Held, the history reset and settled.
    studio.settle();
    let held = studio.capture();
    let count = ghost(&moving, &held);
    println!("the door in motion against the door held: {count} pixels over {GHOST_THRESHOLD}");
    assert!(
        count <= DOOR_GHOST_CEILING,
        "the turning door leaves {count} changed pixels, more than {DOOR_GHOST_CEILING}"
    );
}

/// Dust over a wall: tiny, white, glowing, drifting.
fn dust(seed: u32) -> AshlarEmitter {
    AshlarEmitter::new(
        AshlarEffect {
            rate: 600.0,
            lifetime: [3.5, 3.9],
            shape: SpawnShape::Box {
                half: Vec3::new(1.2, 1.2, 0.4),
            },
            spread: std::f32::consts::PI,
            speed: [0.0, 0.05],
            drag: 0.5,
            turbulence: [0.05, 0.5],
            size: [0.012, 0.012],
            colour: [LinearRgba::WHITE, LinearRgba::WHITE],
            emissive: 40.0,
            fade: [0.05, 0.05],
            light: ParticleLight::UNLIT,
            bounds: 3.0,
            ..AshlarEffect::DEFAULT
        },
        seed,
    )
}

/// The light the dust adds to the frame, with and without a temporal camera.
fn dust_light(temporal: bool) -> f32 {
    let mut studio = Studio::open(
        256,
        50_f32.to_radians(),
        Vec3::new(0.0, 1.0, 3.0),
        Vec3::new(0.0, 1.0, 0.0),
        500.0,
        temporal,
    );
    let world = studio.world();
    let wall = plain_material(world, Color::linear_rgb(0.2, 0.2, 0.2));
    let backdrop = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(6.0, 4.0, 0.1));
    world.spawn((
        Mesh3d(backdrop),
        MeshMaterial3d(wall),
        Transform::from_xyz(0.0, 1.0, -1.0),
    ));
    let emitters: Vec<Entity> = (0..2)
        .map(|seed| {
            world
                .spawn((dust(seed), Transform::from_xyz(0.0, 1.0, 0.0)))
                .id()
        })
        .collect();
    world.resource_mut::<AshlarClock>().settle(240);
    studio.warm();
    studio.settle();
    let with = studio.capture();
    for emitter in emitters {
        studio.world().entity_mut(emitter).despawn();
    }
    studio.settle();
    let without = studio.capture();
    let added = with.total() - without.total();
    println!("temporal {temporal}: the dust adds {added:.3}");
    added
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn a_mote_drawn_after_the_resolve_keeps_its_light() {
    let plain = dust_light(false);
    let resolved = dust_light(true);
    assert!(
        plain > 1.0,
        "the dust adds {plain}, which is nothing to compare"
    );
    assert!(
        resolved >= 0.8 * plain,
        "under TAA the dust adds {resolved}, less than 0.8 of the {plain} it adds without"
    );
}

/// The sun's elevation in the penumbra case, degrees.
const SUN_ELEVATION: f32 = 35.0;

/// The wall's height, metres: its shadow is 11.4 m long at that elevation.
const WALL_HEIGHT: f32 = 8.0;

/// How much wider than the real sun the case's sun is, so a penumbra a metre
/// from its caster is several pixels wide.
const WIDER: f32 = 10.0;

/// The 10 %-90 % width, metres, of the shadow's side edge on the ground `g`
/// metres from the wall along the sun, read across the edge.
fn penumbra_at(studio: &Studio, shot: &Shot, g: f32) -> f32 {
    let expected =
        WIDER * ashlar_bevy::environment::SUN_PENUMBRA * g / SUN_ELEVATION.to_radians().cos();
    let half = (1.3 * expected).max(0.25);
    let steps = 400;
    #[expect(clippy::cast_precision_loss, reason = "a few hundred steps")]
    let profile: Vec<(f32, f32)> = (0..=steps)
        .map(|i| {
            let x = -half + 2.0 * half * i as f32 / steps as f32;
            (x, shot.luma_at(studio.pixel_of(Vec3::new(x, 0.0, g))))
        })
        .collect();
    let mean = |from: f32, to: f32| {
        let inside: Vec<f32> = profile
            .iter()
            .filter(|(x, _)| *x >= from && *x <= to)
            .map(|(_, l)| *l)
            .collect();
        #[expect(clippy::cast_precision_loss, reason = "a few hundred samples")]
        let n = inside.len() as f32;
        inside.iter().sum::<f32>() / n
    };
    let dark = mean(-half, -0.85 * half);
    let lit = mean(0.85 * half, half);
    assert!(
        lit > dark * 1.5,
        "at {g} m the shadow's edge is not there: {dark} to {lit}"
    );
    let crossing = |share: f32| {
        profile
            .iter()
            .find(|(_, l)| (l - dark) / (lit - dark) >= share)
            .map(|(x, _)| *x)
            .unwrap()
    };
    crossing(0.9) - crossing(0.1)
}

/// The ground distance from the wall whose point on the shadow's edge is
/// `depth` metres in front of the camera.
fn ground_at_depth(studio: &Studio, depth: f32) -> f32 {
    let (mut low, mut high) = (0.0_f32, 11.0_f32);
    for _ in 0..40 {
        let mid = f32::midpoint(low, high);
        if studio.depth_of(Vec3::new(0.0, 0.0, mid)) < depth {
            low = mid;
        } else {
            high = mid;
        }
    }
    f32::midpoint(low, high)
}

/// The penumbra widths at 1 m and 8 m from the wall, and either side of the
/// cascade bound, with the ground distances of the last two.
fn penumbrae() -> ([f32; 4], [f32; 2]) {
    let mut studio = Studio::open(
        512,
        60_f32.to_radians(),
        Vec3::new(1.6, 2.6, -2.0),
        Vec3::new(-0.2, 0.0, 6.0),
        40.0,
        true,
    );
    let world = studio.world();
    let grey = plain_material(world, Color::linear_rgb(0.5, 0.5, 0.5));
    let ground = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(30.0, 0.2, 40.0));
    world.spawn((
        Mesh3d(ground),
        MeshMaterial3d(grey.clone()),
        Transform::from_xyz(0.0, -0.1, 10.0),
    ));
    let wall = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(4.0, WALL_HEIGHT, 0.2));
    world.spawn((
        Mesh3d(wall),
        MeshMaterial3d(grey),
        Transform::from_xyz(-2.0, 0.5 * WALL_HEIGHT, 0.0),
    ));
    let (s, c) = SUN_ELEVATION.to_radians().sin_cos();
    world.spawn((
        DirectionalLight {
            illuminance: 1_500.0,
            shadow_maps_enabled: true,
            ..default()
        },
        AshlarSoftShadow::sun(WIDER),
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            minimum_distance: 0.1,
            first_cascade_far_bound: 6.0,
            maximum_distance: 40.0,
            ..default()
        }
        .build(),
        Transform::default().looking_to(Vec3::new(0.0, -s, c), Vec3::Y),
    ));
    studio.warm();
    studio.settle();
    let shot = studio.capture();
    // Either side of the bound, outside the overlap the two cascades blend in
    // (a fifth of the first cascade's reach, 4.8 m to 6 m).
    let before = ground_at_depth(&studio, 4.4);
    let after = ground_at_depth(&studio, 6.6);
    let widths = [1.0, 8.0, before, after].map(|g| penumbra_at(&studio, &shot, g));
    println!(
        "penumbra 10-90 %: {:.3} m at 1 m, {:.3} m at 8 m, {:.3} m at {before:.2} m (cascade 0), \
         {:.3} m at {after:.2} m (cascade 1)",
        widths[0], widths[1], widths[2], widths[3]
    );
    (widths, [before, after])
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn the_sun_penumbra_widens_with_distance_and_not_at_a_cascade_bound() {
    let (widths, [before, after]) = penumbrae();
    let near_far = widths[1] / widths[0];
    assert!(
        (near_far / 8.0 - 1.0).abs() <= 0.3,
        "8 m from the wall the penumbra is {near_far:.2} times its width at 1 m, not 8 within 30 %"
    );
    let across = (widths[3] / widths[2]) / (after / before);
    assert!(
        (across - 1.0).abs() <= 0.3,
        "across the cascade bound the penumbra steps by {:.0} % beyond its distance",
        (across - 1.0) * 100.0
    );
}

/// Pixels inside a shut room lit above its fill, with its pieces `cooked` or
/// Bevy's own, under a grazing sun.
///
/// The wall the sun meets first is a lining: one face, toward the room, as a
/// piece is whose outer face belongs to another piece or to nothing. Drawn
/// with its back face culled it casts nothing, and the sun falls through it;
/// drawn with both faces it shuts the room.
fn sun_inside(cooked: bool) -> usize {
    let mut studio = Studio::open(
        256,
        80_f32.to_radians(),
        Vec3::new(-1.5, 1.4, -1.5),
        Vec3::new(1.5, 0.5, 1.5),
        200.0,
        true,
    );
    let world = studio.world();
    let cooked_grey = cooked_material(world, Color::linear_rgb(0.5, 0.5, 0.5));
    let plain_grey = plain_material(world, Color::linear_rgb(0.5, 0.5, 0.5));
    // Inside x and z from -2 to 2, y from 0 to 3: a floor and a ceiling
    // slab, two walls running the length, and two set between them, none
    // sharing an edge with another.
    for (centre, size) in [
        ([0.0, -0.1, 0.0], [4.4, 0.2, 4.4]),
        ([0.0, 3.1, 0.0], [4.4, 0.2, 4.4]),
        ([-2.1, 1.5, 0.0], [0.2, 3.0, 4.4]),
        ([2.1, 1.5, 0.0], [0.2, 3.0, 4.4]),
        ([0.0, 1.5, 2.1], [4.0, 3.0, 0.2]),
    ] {
        let size = Vec3::from(size);
        let at = Transform::from_translation(Vec3::from(centre));
        if cooked {
            let mesh = world.resource_mut::<Assets<Mesh>>().add(cooked_box(size));
            world.spawn((Mesh3d(mesh), MeshMaterial3d(cooked_grey.clone()), at));
        } else {
            let mesh = world
                .resource_mut::<Assets<Mesh>>()
                .add(Cuboid::from_size(size));
            world.spawn((Mesh3d(mesh), MeshMaterial3d(plain_grey.clone()), at));
        }
    }
    let lining = Mesh::from(Plane3d::new(Vec3::Z, Vec2::new(2.0, 1.5)));
    let at = Transform::from_xyz(0.0, 1.5, -2.0);
    if cooked {
        let mesh = world
            .resource_mut::<Assets<Mesh>>()
            .add(self::cooked(&lining));
        world.spawn((Mesh3d(mesh), MeshMaterial3d(cooked_grey), at));
    } else {
        let mesh = world.resource_mut::<Assets<Mesh>>().add(lining);
        world.spawn((Mesh3d(mesh), MeshMaterial3d(plain_grey), at));
    }
    let (s, c) = 8_f32.to_radians().sin_cos();
    let sun = world
        .spawn((
            DirectionalLight {
                illuminance: 20_000.0,
                shadow_maps_enabled: true,
                ..default()
            },
            CascadeShadowConfigBuilder {
                num_cascades: 1,
                minimum_distance: 0.1,
                first_cascade_far_bound: 12.0,
                maximum_distance: 12.0,
                ..default()
            }
            .build(),
            Transform::default().looking_to(Vec3::new(c * 0.6, -s, c * 0.8), Vec3::Y),
        ))
        .id();
    studio.warm();
    studio.settle();
    let lit = studio.capture();
    studio.world().entity_mut(sun).insert(Visibility::Hidden);
    studio.settle();
    let dark = studio.capture();
    lit.codes
        .iter()
        .zip(&dark.codes)
        .filter(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0) > 8)
        .count()
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn a_closed_room_takes_no_sun_through_its_seams() {
    let culled = sun_inside(false);
    println!("Bevy's own pieces, back faces culled in the shadow map: {culled} lit pixels inside");
    assert!(
        culled > 0,
        "with its back face culled the lining should let the sun in; the case shows nothing"
    );
    let cooked = sun_inside(true);
    println!("cooked pieces, both faces in the shadow map: {cooked} lit pixels inside");
    assert_eq!(
        cooked, 0,
        "the sun reaches {cooked} pixels inside the shut room"
    );
}
