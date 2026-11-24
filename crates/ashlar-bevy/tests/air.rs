//! The air: the particle planner without a renderer, and, behind `just
//! draw`, the particles and the haze on a GPU.
//!
//! The headless cases run the particle plugin's main-world half on
//! `MinimalPlugins`: who holds slots, when an emitter gives them back, how a
//! prewarm is spread over frames and what a settle does. With no render world
//! there is no compute pipeline to wait for, so the planner plans from the
//! first frame.
//!
//! The GPU cases each open a small studio of their own: a dark box room four
//! metres by three by four with one window slot, a sun through it, and an `Hdr`
//! camera with a depth prepass. They are `#[ignore]`d, because they need a GPU,
//! and `just draw` runs them. The two haze cases run again with the camera
//! under Bevy's TAA, where the haze's dither moves with the frame and it marches
//! half the steps, and must hold the same.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]

use std::time::Duration;

use ashlar_bevy::{
    clock::AshlarClock,
    particles::{
        AshlarEffect, AshlarEmitter, AshlarEmitterSlots, AshlarParticleBudget,
        AshlarParticlesPlugin, sim,
    },
};
use bevy::{prelude::*, time::TimeUpdateStrategy};

/// The particle plugin's main-world half on `MinimalPlugins`, `budget` in
/// place, every frame `frame` long, and a camera at the origin.
fn planner_app(budget: AshlarParticleBudget, frame: Duration) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
        .insert_resource(budget)
        .add_plugins(AshlarParticlesPlugin)
        .add_plugins(AshlarParticlesPlugin);
    app.finish();
    app.cleanup();
    app.world_mut()
        .spawn((Camera::default(), Transform::default()));
    app
}

/// A small budget a test can fill.
const SMALL: AshlarParticleBudget = AshlarParticleBudget {
    pool: 400,
    emitters: 8,
    spawns_per_step: 400,
    prewarm_steps_per_frame: 100,
};

/// An effect whose ring is exactly `capacity` slots.
fn sized(capacity: u32) -> AshlarEffect {
    AshlarEffect {
        capacity,
        ..AshlarEffect::DEFAULT
    }
}

fn slots(app: &App, entity: Entity) -> Option<AshlarEmitterSlots> {
    app.world().get::<AshlarEmitterSlots>(entity).copied()
}

#[test]
fn an_emitter_is_allocated_in_range_and_freed_out_of_it() {
    let mut app = planner_app(SMALL, Duration::from_millis(16));
    let emitter = app
        .world_mut()
        .spawn((
            AshlarEmitter::new(sized(100), 1).with_distances(30.0, 40.0),
            Transform::from_xyz(10.0, 0.0, 0.0),
        ))
        .id();
    for _ in 0..3 {
        app.update();
    }
    let held = slots(&app, emitter).expect("an emitter 10 m away holds slots");
    assert_eq!(held.ring, 100);

    app.world_mut()
        .entity_mut(emitter)
        .insert(Transform::from_xyz(60.0, 0.0, 0.0));
    app.update();
    app.update();
    assert_eq!(
        slots(&app, emitter),
        None,
        "past its sim distance it gives its slots back"
    );

    app.world_mut()
        .entity_mut(emitter)
        .insert(Transform::from_xyz(-20.0, 0.0, 0.0));
    app.update();
    app.update();
    let again = slots(&app, emitter).expect("back in range, it holds slots again");
    assert_eq!(again.born, 0, "and starts again from nothing");
}

#[test]
fn a_despawned_root_gives_back_its_emitters_slots() {
    let mut app = planner_app(SMALL, Duration::from_millis(16));
    let root = app
        .world_mut()
        .spawn((Transform::default(), Visibility::default()))
        .with_children(|root| {
            root.spawn((
                AshlarEmitter::new(sized(200), 1),
                Transform::from_xyz(1.0, 0.0, 0.0),
            ));
            root.spawn((
                AshlarEmitter::new(sized(200), 2),
                Transform::from_xyz(2.0, 0.0, 0.0),
            ));
        })
        .id();
    for _ in 0..3 {
        app.update();
    }
    // The pool is full: a third emitter, farther away, gets nothing.
    let late = app
        .world_mut()
        .spawn((
            AshlarEmitter::new(sized(400), 3),
            Transform::from_xyz(5.0, 0.0, 0.0),
        ))
        .id();
    app.update();
    app.update();
    assert_eq!(slots(&app, late), None, "the pool is full");

    app.world_mut().entity_mut(root).despawn();
    app.update();
    app.update();
    let held = slots(&app, late).expect("the root's emitters gave their slots back");
    assert_eq!(
        (held.first, held.ring),
        (0, 400),
        "the whole pool, joined again"
    );
}

#[test]
fn a_new_emitter_prewarms_within_the_frame_budget() {
    // Frames of no time, so every step taken is a prewarm step.
    let mut app = planner_app(SMALL, Duration::ZERO);
    let effect = AshlarEffect {
        prewarm: 5.0,
        ..sized(100)
    };
    let emitter = app
        .world_mut()
        .spawn((AshlarEmitter::new(effect, 1), Transform::default()))
        .id();
    let mut seen = Vec::new();
    for _ in 0..8 {
        app.update();
        if let Some(held) = slots(&app, emitter) {
            seen.push(held.steps);
        }
    }
    // Five seconds is 300 steps, a hundred a frame.
    assert_eq!(
        seen.iter()
            .copied()
            .filter(|steps| *steps > 0)
            .take(3)
            .collect::<Vec<_>>(),
        [100, 200, 300],
        "the prewarm runs a frame's budget at a time: {seen:?}"
    );
    assert_eq!(*seen.last().unwrap(), 300, "and stops when it is warm");

    // Two emitters coming into range together share the frame's budget.
    let a = app
        .world_mut()
        .spawn((
            AshlarEmitter::new(effect, 2),
            Transform::from_xyz(1.0, 0.0, 0.0),
        ))
        .id();
    let b = app
        .world_mut()
        .spawn((
            AshlarEmitter::new(effect, 3),
            Transform::from_xyz(2.0, 0.0, 0.0),
        ))
        .id();
    app.update();
    let (a, b) = (slots(&app, a).unwrap(), slots(&app, b).unwrap());
    assert!(
        a.steps + b.steps <= 100,
        "{} and {} steps in one frame's budget of 100",
        a.steps,
        b.steps
    );
    assert_eq!(a.steps, 100, "the nearer one warms first");
}

#[test]
fn settle_resets_every_emitter_and_steps_them_together() {
    let mut app = planner_app(SMALL, Duration::from_millis(16));
    let effect = AshlarEffect {
        rate: 30.0,
        ..sized(100)
    };
    let early = app
        .world_mut()
        .spawn((AshlarEmitter::new(effect, 1), Transform::default()))
        .id();
    for _ in 0..20 {
        app.update();
    }
    let late = app
        .world_mut()
        .spawn((
            AshlarEmitter::new(
                AshlarEffect {
                    rate: 12.0,
                    ..effect
                },
                2,
            ),
            Transform::from_xyz(1.0, 0.0, 0.0),
        ))
        .id();
    for _ in 0..5 {
        app.update();
    }
    let (before_early, before_late) = (slots(&app, early).unwrap(), slots(&app, late).unwrap());
    assert!(before_early.steps > before_late.steps);

    app.world_mut().resource_mut::<AshlarClock>().settle(120);
    app.update();
    let clock = *app.world().resource::<AshlarClock>();
    assert!(clock.is_held() && !clock.is_settling());
    assert_eq!(clock.steps(), 120);
    for (entity, rate) in [(early, 30.0), (late, 12.0)] {
        let held = slots(&app, entity).unwrap();
        assert_eq!(held.steps, 120, "every emitter took the settle's steps");
        let mut carry = 0.0;
        let mut born = 0;
        for _ in 0..120 {
            let (count, next) = sim::births(
                &AshlarEffect { rate, ..effect },
                1.0,
                carry,
                AshlarClock::STEP_SECONDS,
            );
            carry = next;
            born += u64::from(count);
        }
        assert_eq!(held.born, born, "from nothing, as a fresh emitter would");
    }
    // Held: nothing moves after.
    app.update();
    assert_eq!(slots(&app, early).unwrap().steps, 120);
}

// --------------------------------------------------------------------------
// On a GPU
// --------------------------------------------------------------------------

use ashlar_bevy::{
    haze::AshlarHaze,
    particles::{
        AshlarParticleWind, ParticleBlend, ParticleLight, ParticleSprite, SpawnShape,
        sim::{EmitterGpu, Particle, StepGpu},
    },
};
use bevy::{
    app::{TaskPoolOptions, TaskPoolPlugin},
    camera::{Hdr, RenderTarget},
    core_pipeline::{prepass::DepthPrepass, tonemapping::Tonemapping},
    light::{CascadeShadowConfigBuilder, VolumetricLight},
    render::{
        RenderApp, RenderPlugin,
        error_handler::{RenderErrorHandler, RenderErrorPolicy},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{CachedPipelineState, PipelineCache, TextureFormat},
        renderer::{RenderDevice, RenderQueue},
        settings::WgpuSettings,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};

/// The capture's side, pixels.
const SIDE: u32 = 256;

/// The sun on the window, lux.
const SUN_LUX: f32 = 20_000.0;

/// The fill that lets a wall in shade be measured: bright enough that one
/// 8-bit code is about one percent of it, cd/m².
const FILL: f32 = 2_000.0;

/// Frames a case may take before it is called stuck.
const FRAMES: u32 = 600;

/// Where the camera stands, and what it looks at: across the room, through
/// the beam, at the far wall.
const EYE: Vec3 = Vec3::new(-1.8, 1.2, 1.5);
const LOOK: Vec3 = Vec3::new(2.0, 1.2, 0.25);

/// A point on the far wall whose line of sight crosses the beam, and one
/// whose line of sight stays in shade.
const THROUGH_BEAM: Vec3 = Vec3::new(1.99, 1.2, 1.5);
const IN_SHADE: Vec3 = Vec3::new(1.99, 1.2, -1.0);

#[derive(Resource, Default)]
struct Refused(Vec<String>);

#[derive(Resource)]
struct Target(Handle<Image>);

#[derive(Resource, Default)]
struct Captured(Option<Image>);

/// A dark box room four metres by three by four with one window slot in its
/// +Z wall, the sun through it, and an `Hdr` camera with a depth prepass.
struct AirStudio {
    app: App,
    camera: Entity,
    started: bool,
}

impl AirStudio {
    #[expect(clippy::too_many_lines, reason = "the app, the camera and the room")]
    fn open(render: WgpuSettings) -> Self {
        let mut app = App::new();
        app.init_resource::<Captured>()
            .init_resource::<Refused>()
            .insert_resource(GlobalAmbientLight {
                brightness: FILL,
                ..default()
            })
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
                        synchronous_pipeline_compilation: true,
                        render_creation: render.into(),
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
            .add_plugins(ashlar_bevy::baked::AshlarPlugin::default());
        let target =
            app.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    SIDE,
                    SIDE,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        app.insert_resource(Target(target.clone()));
        let world = app.world_mut();
        let camera = world
            .spawn((
                Camera3d::default(),
                RenderTarget::Image(target.into()),
                Projection::from(PerspectiveProjection {
                    fov: std::f32::consts::FRAC_PI_2,
                    aspect_ratio: 1.0,
                    ..default()
                }),
                Hdr,
                DepthPrepass,
                Msaa::Off,
                Tonemapping::None,
                Transform::from_translation(EYE).looking_at(LOOK, Vec3::Y),
            ))
            .id();
        let grey = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color: Color::linear_rgb(0.5, 0.5, 0.5),
                perceptual_roughness: 1.0,
                reflectance: 0.0,
                ..default()
            });
        // The room, inside x and z from -2 to 2 and y from 0 to 3, walls 0.2
        // thick, and a window slot in the +Z wall from x -0.4 to 0.4 and y
        // 1.8 to 2.6.
        for (centre, size) in [
            ([0.0, -0.1, 0.0], [4.4, 0.2, 4.4]),
            ([0.0, 3.1, 0.0], [4.4, 0.2, 4.4]),
            ([-2.1, 1.5, 0.0], [0.2, 3.0, 4.0]),
            ([2.1, 1.5, 0.0], [0.2, 3.0, 4.0]),
            ([0.0, 1.5, -2.1], [4.4, 3.0, 0.2]),
            ([-1.3, 1.5, 2.1], [1.8, 3.0, 0.2]),
            ([1.3, 1.5, 2.1], [1.8, 3.0, 0.2]),
            ([0.0, 0.9, 2.1], [0.8, 1.8, 0.2]),
            ([0.0, 2.8, 2.1], [0.8, 0.4, 0.2]),
        ] {
            wall(world, centre, size, &grey);
        }
        // The sun from +Z and above: through the slot it lands on the floor
        // from z 0.7 to 1.1, and at z 1.5 it stands from y 0.8 to 1.6.
        world.spawn((
            DirectionalLight {
                illuminance: SUN_LUX,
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
            Transform::from_xyz(0.0, 2.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        Self {
            app,
            camera,
            started: false,
        }
    }

    fn world(&mut self) -> &mut World {
        self.app.world_mut()
    }

    /// The pixel `point` lands on.
    fn pixel_of(point: Vec3) -> UVec2 {
        let view = Transform::from_translation(EYE)
            .looking_at(LOOK, Vec3::Y)
            .to_matrix()
            .inverse();
        let projection =
            bevy::math::proj::perspective_infinite_reverse(std::f32::consts::FRAC_PI_2, 1.0, 0.1);
        let clip = projection * view * point.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a point the camera sees, inside a 256-pixel frame"
        )]
        let at = UVec2::new(
            ((ndc.x * 0.5 + 0.5) * SIDE as f32) as u32,
            ((0.5 - ndc.y * 0.5) * SIDE as f32) as u32,
        );
        at
    }

    /// Run frames until the pipelines are ready and any settle has run, then
    /// `extra` more, then capture.
    fn capture(&mut self, extra: u32) -> Shot {
        if !self.started {
            self.started = true;
            self.app.finish();
            self.app.cleanup();
        }
        let mut frames = 0;
        let mut quiet = 0;
        while frames < FRAMES && quiet < extra {
            self.app.update();
            self.fail_on_refusal();
            frames += 1;
            let settling = self.app.world().resource::<AshlarClock>().is_settling();
            quiet = if settling { 0 } else { quiet + 1 };
        }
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
        while frames < FRAMES && self.app.world().resource::<Captured>().0.is_none() {
            self.app.update();
            self.fail_on_refusal();
            frames += 1;
        }
        let image = self
            .app
            .world()
            .resource::<Captured>()
            .0
            .clone()
            .unwrap_or_else(|| panic!("no frame came back in {frames} frames"));
        self.assert_no_pipeline_failed();
        dump(&image);
        Shot::of(&image)
    }

    fn fail_on_refusal(&self) {
        let refused = &self.app.world().resource::<Refused>().0;
        assert!(refused.is_empty(), "wgpu refused:\n{}", refused.join("\n"));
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

    /// The pool's slots, read back from the GPU.
    fn pool(&self) -> Vec<Particle> {
        let render = self.app.sub_app(RenderApp).world();
        let pool = ashlar_bevy::particles::render::pool_buffer(render)
            .expect("the particle pool was made");
        let device = render.resource::<RenderDevice>();
        let queue = render.resource::<RenderQueue>();
        let size = pool.size();
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("air test readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_buffer_to_buffer(&pool, 0, &staging, 0, size);
        queue.submit([encoder.finish()]);
        staging.slice(..).map_async(wgpu::MapMode::Read, |result| {
            result.expect("mapping the readback");
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("waiting for the readback");
        let bytes = staging
            .slice(..)
            .get_mapped_range()
            .expect("the readback range is mapped")
            .to_vec();
        staging.unmap();
        bytes
            .as_chunks::<48>()
            .0
            .iter()
            .map(|chunk| {
                let f = |at: usize| f32::from_le_bytes(chunk[at..at + 4].try_into().unwrap());
                let u = |at: usize| u32::from_le_bytes(chunk[at..at + 4].try_into().unwrap());
                Particle {
                    position: Vec3::new(f(0), f(4), f(8)),
                    age: f(12),
                    velocity: Vec3::new(f(16), f(20), f(24)),
                    life: f(28),
                    seed: u(32),
                    size: f(36),
                    spin: f(40),
                    emitter: u(44),
                }
            })
            .collect()
    }
}

/// With `ASHLAR_AIR_DUMP=<dir>`, writes each capture there as a PNG named
/// after the test thread and a count, for a person to look at.
fn dump(image: &Image) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let Some(dir) = std::env::var_os("ASHLAR_AIR_DUMP") else {
        return;
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let name = std::thread::current()
        .name()
        .unwrap_or("air")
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

/// One wall of the room, a box at `centre` of `size`.
fn wall(world: &mut World, centre: [f32; 3], size: [f32; 3], material: &Handle<StandardMaterial>) {
    let mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(size[0], size[1], size[2]));
    world.spawn((
        Mesh3d(mesh),
        MeshMaterial3d(material.clone()),
        Transform::from_translation(Vec3::from(centre)),
    ));
}

/// A captured frame, as linear values.
struct Shot {
    linear: Vec<[f32; 3]>,
    codes: Vec<[u8; 4]>,
}

impl Shot {
    fn of(image: &Image) -> Self {
        assert_eq!(
            image.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );
        let data = image.data.as_ref().expect("a capture carries its bytes");
        let codes: Vec<[u8; 4]> = data.as_chunks::<4>().0.to_vec();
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
        Self { linear, codes }
    }

    fn luma(&self, x: u32, y: u32) -> f32 {
        let [red, green, blue] = self.linear[(y * SIDE + x) as usize];
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    /// The mean luma of a square of side `2 × half + 1` round `at`.
    #[expect(clippy::cast_precision_loss, reason = "a few hundred pixels")]
    fn patch(&self, at: UVec2, half: u32) -> f32 {
        let mut sum = 0.0;
        let mut count = 0;
        for y in at.y.saturating_sub(half)..(at.y + half + 1).min(SIDE) {
            for x in at.x.saturating_sub(half)..(at.x + half + 1).min(SIDE) {
                sum += self.luma(x, y);
                count += 1;
            }
        }
        sum / count as f32
    }
}

/// Motes filling one quarter of the room each, lit by the sun and the lamps
/// and nothing else.
fn motes(seed: u32) -> AshlarEmitter {
    AshlarEmitter::new(
        AshlarEffect {
            rate: 900.0,
            lifetime: [3.5, 3.9],
            shape: SpawnShape::Box {
                half: Vec3::new(1.9, 1.4, 1.9),
            },
            spread: std::f32::consts::PI,
            speed: [0.0, 0.02],
            drag: 0.5,
            turbulence: [0.03, 0.5],
            size: [0.01, 0.01],
            colour: [LinearRgba::WHITE, LinearRgba::WHITE],
            emissive: 0.0,
            fade: [0.05, 0.05],
            light: ParticleLight {
                sun: 1.0,
                lamps: 1.0,
                ambient: LinearRgba::NONE,
            },
            bounds: 3.0,
            ..AshlarEffect::DEFAULT
        },
        seed,
    )
}

#[test]
#[ignore = "needs a GPU: just draw"]
#[expect(
    clippy::too_many_lines,
    reason = "four effects, then each against its mirror"
)]
fn the_gpu_simulation_is_the_cpu_mirror() {
    const STEPS: u32 = 240;
    let mut studio = AirStudio::open(WgpuSettings::default());
    let wind = Vec3::new(1.5, 0.0, 0.3);
    studio.world().insert_resource(AshlarParticleWind(wind));
    let effects = [
        (
            "soft motes in a turned box",
            AshlarEffect {
                rate: 40.0,
                lifetime: [2.0, 5.0],
                shape: SpawnShape::Box {
                    half: Vec3::new(0.5, 0.3, 0.2),
                },
                spread: 3.0,
                speed: [0.0, 0.05],
                drag: 0.5,
                turbulence: [0.05, 0.5],
                ..AshlarEffect::DEFAULT
            },
            Transform::from_xyz(-1.0, 1.0, -1.0).with_rotation(Quat::from_rotation_y(0.7)),
        ),
        (
            "puff smoke in the wind",
            AshlarEffect {
                rate: 12.0,
                lifetime: [3.0, 4.5],
                shape: SpawnShape::Disc { radius: 0.2 },
                spread: 0.2,
                speed: [0.7, 0.9],
                acceleration: Vec3::new(0.0, 0.5, 0.0),
                drag: 0.4,
                wind: 1.0,
                turbulence: [0.4, 1.5],
                sprite: ParticleSprite::Puff,
                blend: ParticleBlend::Alpha,
                ..AshlarEffect::DEFAULT
            },
            Transform::from_xyz(0.5, 0.2, -0.5),
        ),
        (
            "flame with spread",
            AshlarEffect {
                rate: 70.0,
                lifetime: [0.35, 0.7],
                shape: SpawnShape::Sphere { radius: 0.08 },
                spread: 0.35,
                speed: [0.4, 0.6],
                acceleration: Vec3::new(0.0, 1.5, 0.0),
                turbulence: [0.3, 0.1],
                sprite: ParticleSprite::Flame,
                ..AshlarEffect::DEFAULT
            },
            Transform::from_xyz(-0.5, 0.3, 0.5),
        ),
        (
            "streaks under gravity",
            AshlarEffect {
                rate: 20.0,
                lifetime: [0.4, 0.8],
                spread: 0.5,
                speed: [1.0, 2.0],
                acceleration: Vec3::new(0.0, -9.8, 0.0),
                sprite: ParticleSprite::Streak,
                ..AshlarEffect::DEFAULT
            },
            Transform::from_xyz(1.0, 1.5, 1.0).with_rotation(Quat::from_rotation_x(0.3)),
        ),
    ];
    let entities: Vec<Entity> = effects
        .iter()
        .zip(1..)
        .map(|((_, effect, at), seed)| {
            studio
                .world()
                .spawn((AshlarEmitter::new(*effect, seed), *at))
                .id()
        })
        .collect();
    studio.world().resource_mut::<AshlarClock>().settle(STEPS);
    studio.capture(3);
    let gpu = studio.pool();

    for (((name, effect, at), seed), entity) in effects.iter().zip(1..).zip(&entities) {
        let held = studio
            .app
            .world()
            .get::<AshlarEmitterSlots>(*entity)
            .copied();
        let held = held.unwrap_or_else(|| panic!("{name} holds no slots"));
        assert_eq!(held.steps, u64::from(STEPS), "{name}");
        let mut cpu = vec![Particle::default(); gpu.len()];
        let mut emitter = EmitterGpu::new(
            effect,
            at.translation,
            at.rotation,
            seed,
            held.first,
            held.ring,
        );
        let (mut carry, mut cursor, mut born) = (0.0, 0, 0_u32);
        for s in 0..STEPS {
            let (count, next) = sim::births(effect, 1.0, carry, AshlarClock::STEP_SECONDS);
            carry = next;
            emitter.cursor = cursor;
            emitter.spawn = count;
            emitter.birth_base = born;
            sim::step(
                &mut cpu,
                &emitter,
                &StepGpu {
                    dt: AshlarClock::STEP_SECONDS,
                    step: s,
                    wind,
                    blocks: 0,
                },
            );
            cursor = (cursor + count) % held.ring;
            born += count;
        }
        assert_eq!(u64::from(born), held.born, "{name}: the planner's births");
        let range = held.first as usize..(held.first + held.ring) as usize;
        let mut alive = 0;
        let mut worst = (0.0_f32, 0.0_f32);
        for (slot, (g, c)) in gpu[range.clone()].iter().zip(&cpu[range]).enumerate() {
            assert_eq!(
                g.life > 0.0,
                c.life > 0.0,
                "{name}: slot {slot} is alive on one side only: GPU {g:?}, CPU {c:?}"
            );
            if c.life <= 0.0 {
                continue;
            }
            alive += 1;
            let apart = g.position.distance(c.position);
            let older = (g.age - c.age).abs();
            worst = (worst.0.max(apart), worst.1.max(older));
            assert!(
                apart < 1e-3,
                "{name}: slot {slot} is {apart} m from the mirror"
            );
            assert!(older < 1e-5, "{name}: slot {slot}'s age is {older} s off");
            assert_eq!(g.seed, c.seed, "{name}: slot {slot}");
        }
        println!(
            "{name}: {alive} alive, worst {:.2e} m and {:.2e} s from the CPU mirror",
            worst.0, worst.1
        );
        assert!(alive > 3, "{name}: too few alive to compare");
    }
}

/// Motes in the room, captured with and without them, the difference at a
/// patch through the beam and one in shade.
fn motes_in_beam_and_shade(render: WgpuSettings) -> (f32, f32) {
    let mut studio = AirStudio::open(render);
    let emitters: Vec<Entity> = (0..4)
        .map(|seed| {
            studio
                .world()
                .spawn((motes(seed), Transform::from_xyz(0.0, 1.5, 0.0)))
                .id()
        })
        .collect();
    studio.world().resource_mut::<AshlarClock>().settle(360);
    let with = studio.capture(4);
    for emitter in emitters {
        studio.world().entity_mut(emitter).despawn();
    }
    let without = studio.capture(4);
    let (beam, shade) = (
        AirStudio::pixel_of(THROUGH_BEAM),
        AirStudio::pixel_of(IN_SHADE),
    );
    let beam = with.patch(beam, 12) - without.patch(beam, 12);
    let shade = with.patch(shade, 12) - without.patch(shade, 12);
    println!("motes add {beam:.5} through the beam and {shade:.5} in shade");
    (beam, shade)
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn a_mote_shows_in_the_beam_and_not_in_the_shade() {
    let (beam, shade) = motes_in_beam_and_shade(WgpuSettings::default());
    assert!(
        beam > 0.002,
        "the motes in the beam add {beam}, which is nothing"
    );
    assert!(
        beam >= 3.0 * shade.max(0.0),
        "the beam's motes add {beam}, the shade's {shade}: not three times"
    );
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn particles_draw_on_a_device_held_to_the_browser_floor() {
    let (beam, shade) = motes_in_beam_and_shade(ashlar_bevy::browser::held_to_browser(
        ashlar_bevy::browser::BROWSER_LIMITS,
    ));
    assert!(beam > 0.002, "on the browser floor the motes add {beam}");
    assert!(beam >= 3.0 * shade.max(0.0));
}

/// The test's haze: thin, so the wall in shade loses little to it, and a
/// large gain so the beam it scatters is plain to measure.
const TEST_HAZE: AshlarHaze = AshlarHaze::new(0.0015, 1.0, 0.5, 60.0)
    .with_reach(8.0)
    .with_steps(64);

/// Frames a temporal camera settles for before a capture: eight cycles of
/// its jitter.
const RESOLVE: u32 = 64;

/// The studio's camera under Bevy's TAA, as a temporal lens makes it.
fn temporal(studio: &mut AirStudio) {
    let camera = studio.camera;
    studio.world().entity_mut(camera).insert((
        bevy::anti_alias::taa::TemporalAntiAliasing::default(),
        bevy::render::camera::MipBias(0.0),
        bevy::light::ShadowFilteringMethod::Temporal,
    ));
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn a_window_casts_a_beam_in_haze() {
    beam_in_haze(false);
}

/// The same beam seen through a temporal filter, where the haze's dither
/// moves with the frame and it marches half the steps.
#[test]
#[ignore = "needs a GPU: just draw"]
fn a_window_casts_a_beam_in_haze_under_taa() {
    beam_in_haze(true);
}

fn beam_in_haze(taa: bool) {
    let mut studio = AirStudio::open(WgpuSettings::default());
    if taa {
        temporal(&mut studio);
    }
    let settle = if taa { RESOLVE } else { 0 };
    let sun = {
        let world = studio.world();
        let mut lights = world.query_filtered::<Entity, With<DirectionalLight>>();
        lights.single(world).unwrap()
    };
    studio.world().entity_mut(sun).insert(VolumetricLight);
    let off = studio.capture(4 + settle);
    let camera = studio.camera;
    studio.world().entity_mut(camera).insert(TEST_HAZE);
    let on = studio.capture(6 + settle);
    let (beam, shade) = (
        AirStudio::pixel_of(THROUGH_BEAM),
        AirStudio::pixel_of(IN_SHADE),
    );
    let lift = on.patch(beam, 6) - off.patch(beam, 6);
    let (shade_on, shade_off) = (on.patch(shade, 6), off.patch(shade, 6));
    println!(
        "haze lifts the beam by {lift:.5}; the wall in shade goes from {shade_off:.5} to {shade_on:.5}"
    );
    assert!(shade_off > 0.01, "the wall in shade is too dark to measure");
    assert!(lift > 0.02, "the haze lifts the beam by only {lift}");
    assert!(
        (shade_on - shade_off).abs() <= 0.02 * shade_off,
        "the wall in shade moved from {shade_off} to {shade_on}, more than 2 %"
    );
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn haze_carries_no_lamp_through_a_wall() {
    no_lamp_through_a_wall(false);
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn haze_carries_no_lamp_through_a_wall_under_taa() {
    no_lamp_through_a_wall(true);
}

fn no_lamp_through_a_wall(taa: bool) {
    let mut studio = AirStudio::open(WgpuSettings::default());
    if taa {
        temporal(&mut studio);
    }
    let settle = if taa { RESOLVE } else { 0 };
    // A shut box beside the room, sharing its +X wall.
    let dark = studio
        .world()
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color: Color::linear_rgb(0.5, 0.5, 0.5),
            perceptual_roughness: 1.0,
            ..default()
        });
    for (centre, size) in [
        ([3.5, -0.1, 0.0], [2.8, 0.2, 4.4]),
        ([3.5, 3.1, 0.0], [2.8, 0.2, 4.4]),
        ([4.9, 1.5, 0.0], [0.2, 3.4, 4.4]),
        ([3.5, 1.5, -2.1], [2.8, 3.4, 0.2]),
        ([3.5, 1.5, 2.1], [2.8, 3.4, 0.2]),
    ] {
        wall(studio.world(), centre, size, &dark);
    }
    let lamp = studio
        .world()
        .spawn((
            SpotLight {
                intensity: 2_000_000.0,
                range: 12.0,
                shadow_maps_enabled: true,
                outer_angle: 1.0,
                inner_angle: 0.6,
                ..default()
            },
            VolumetricLight,
            Transform::from_xyz(4.2, 1.5, 0.0).looking_at(Vec3::new(2.0, 1.2, 0.5), Vec3::Y),
        ))
        .id();
    let camera = studio.camera;
    studio.world().entity_mut(camera).insert(TEST_HAZE);
    let lit = studio.capture(6 + settle);
    studio.world().entity_mut(lamp).insert(Visibility::Hidden);
    let unlit = studio.capture(6 + settle);
    // Under TAA a hard edge, the window's or the sun patch's, is never quite
    // still: each frame's jitter moves it under a pixel, and the resolve
    // takes a tenth of that frame where its history is new. So a pixel at an
    // edge of the unlit frame is left out there; the lamp would light the
    // haze in a broad cone, nowhere near an edge alone.
    let edge = |i: usize| {
        let side = SIDE as usize;
        let (x, y) = (i % side, i / side);
        let here = unlit.codes[i];
        (y.saturating_sub(1)..(y + 2).min(side)).any(|ny| {
            (x.saturating_sub(1)..(x + 2).min(side)).any(|nx| {
                let there = unlit.codes[ny * side + nx];
                (0..3).any(|c| here[c].abs_diff(there[c]) > 8)
            })
        })
    };
    let worst = lit
        .codes
        .iter()
        .zip(&unlit.codes)
        .enumerate()
        .filter(|(i, _)| !taa || !edge(*i))
        .map(|(_, (a, b))| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0))
        .max()
        .unwrap_or(0);
    println!("the lamp behind the wall moves a pixel of the room by {worst} codes at most");
    assert!(
        worst <= 1,
        "the lamp in the shut box reaches the room: {worst} codes"
    );
}

/// The largest step between neighbouring pixels down the column through the
/// middle of a big soft particle half sunk in the floor, as a share of the
/// column's brightest.
fn step_at_the_floor(soft: f32) -> f32 {
    let mut studio = AirStudio::open(WgpuSettings::default());
    let camera = studio.camera;
    let eye = Vec3::new(0.0, 0.8, -0.2);
    studio
        .world()
        .entity_mut(camera)
        .insert(Transform::from_translation(eye).looking_at(Vec3::new(0.0, 0.0, -1.8), Vec3::Y));
    studio.world().spawn((
        AshlarEmitter::new(
            AshlarEffect {
                rate: 1.0,
                lifetime: [100.0, 100.0],
                capacity: 1,
                speed: [0.0, 0.0],
                size: [1.0, 1.0],
                colour: [LinearRgba::WHITE, LinearRgba::WHITE],
                // About 0.8 of full scale at the default exposure, brighter
                // than the floor's 0.46.
                emissive: 800.0,
                fade: [0.0, 0.0],
                blend: ParticleBlend::Alpha,
                soft,
                bounds: 1.0,
                ..AshlarEffect::DEFAULT
            },
            1,
        ),
        Transform::from_xyz(0.0, 0.0, -1.0),
    ));
    studio.world().resource_mut::<AshlarClock>().settle(120);
    let shot = studio.capture(4);
    let column = SIDE / 2;
    let values: Vec<f32> = (0..SIDE).map(|y| shot.luma(column, y)).collect();
    let brightest = values.iter().copied().fold(0.0, f32::max);
    let step = values
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max);
    println!("soft {soft}: brightest {brightest:.4}, largest step {step:.4}");
    assert!(
        brightest > 0.55,
        "the particle did not draw: the column's brightest is {brightest}"
    );
    step / brightest
}

#[test]
#[ignore = "needs a GPU: just draw"]
fn soft_particles_fade_into_a_wall() {
    let hard = step_at_the_floor(0.0);
    let soft = step_at_the_floor(0.4);
    assert!(
        hard > 0.3,
        "with no soft edge the particle should meet the floor in a hard line, a step of {hard}"
    );
    assert!(
        soft < 0.1,
        "with a soft edge it still meets the floor in a step of {soft} of its brightest"
    );
}
