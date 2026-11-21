//! The lens, held without a GPU.
//!
//! Most of these run headless, on `MinimalPlugins` and the asset plugin: a
//! camera is given an [`AshlarLens`] and the test reads back the Bevy
//! components the plugin put on it. One opens Bevy's renderer on wgpu's noop
//! device, as `tests/webgpu_limits.rs` does, to read the render world's
//! `Core3d` schedule and hold the film pass's place in it.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]

use std::{collections::HashSet, time::Duration};

use ashlar_bevy::film::{
    AshlarDepthOfField, AshlarFilm, AshlarFilmPlugin, AshlarFocus, AshlarLens, AshlarLensSettle,
    AshlarMetering, FARTHEST_FOCUS, FOCUS_SECONDS, HOLD_SECONDS, NEAREST_FOCUS,
};
use bevy::{
    anti_alias::{
        contrast_adaptive_sharpening::cas,
        fxaa::fxaa,
        smaa::smaa,
        taa::{TemporalAntiAliasing, temporal_anti_alias},
    },
    app::{TaskPoolOptions, TaskPoolPlugin},
    camera::Hdr,
    core_pipeline::{
        Core3d, Core3dSystems,
        fullscreen_material::fullscreen_material_system,
        mip_generation::experimental::depth::late_downsample_depth,
        prepass::{DepthPrepass, MotionVectorPrepass},
        tonemapping::tonemapping,
    },
    ecs::{
        component::ComponentId,
        schedule::{NodeId, ScheduleGraph, SystemKey, graph::Direction},
    },
    light::ShadowFilteringMethod,
    post_process::{
        auto_exposure::{AutoExposure, AutoExposureCompensationCurve},
        bloom::bloom,
        dof::{DepthOfField, DepthOfFieldMode, calculate_focal_length},
    },
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        camera::{MipBias, TemporalJitter},
        pipelined_rendering::PipelinedRenderingPlugin,
        renderer::RenderDevice,
        settings::{WgpuFeatures, WgpuLimits},
        sync_world::{SyncToRenderWorld, SyncWorldPlugin},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
    winit::WinitPlugin,
};

/// The metering `soft` starts from.
const METERING: AshlarMetering = AshlarMetering {
    reference: -2.5,
    share: 0.5,
    darker: 1.0,
    brighter: 0.5,
    speed: [2.0, 1.0],
};

/// One frame of a 60 Hz clock.
const FRAME: Duration = Duration::from_micros(16_667);

/// A headless app with the film plugin and a manual 60 Hz clock.
fn headless() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), SyncWorldPlugin))
        .init_asset::<Image>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
        // What Bevy's camera plugin gives every camera, so a camera here is
        // the camera a game has.
        .register_required_components::<Camera, Msaa>()
        .register_required_components::<Camera, SyncToRenderWorld>()
        .add_plugins(AshlarFilmPlugin);
    app.finish();
    app.cleanup();
    app
}

/// A perspective camera with a vertical field of view of `fov` radians.
fn camera(app: &mut App, fov: f32) -> Entity {
    app.world_mut()
        .spawn((
            Camera3d::default(),
            Projection::Perspective(PerspectiveProjection { fov, ..default() }),
        ))
        .id()
}

#[test]
fn a_temporal_lens_asks_for_taa_motion_vectors_and_the_temporal_filter() {
    let mut app = headless();
    let id = camera(&mut app, 1.0);
    app.world_mut()
        .entity_mut(id)
        .insert((ShadowFilteringMethod::Hardware2x2, Msaa::Sample4));
    app.update();
    app.world_mut().entity_mut(id).insert(AshlarLens::TEMPORAL);
    app.update();

    let world = app.world();
    let entity = world.entity(id);
    assert!(entity.get::<TemporalAntiAliasing>().unwrap().reset);
    assert!(entity.contains::<MotionVectorPrepass>());
    assert!(entity.contains::<DepthPrepass>());
    assert!(entity.contains::<TemporalJitter>());
    assert!(
        (entity.get::<MipBias>().unwrap().0).abs() < f32::EPSILON,
        "no sharper mips: TAA's own softness is wanted"
    );
    assert_eq!(entity.get::<Msaa>(), Some(&Msaa::Off));
    assert_eq!(
        entity.get::<ShadowFilteringMethod>(),
        Some(&ShadowFilteringMethod::Temporal)
    );
    assert!(entity.contains::<AshlarFocus>(), "a lens brings its focus");

    // A change to the rest of the lens keeps the history, with the resolve
    // left on: a depth of field eased as the player aims writes the lens
    // every frame of the ease.
    app.world_mut()
        .entity_mut(id)
        .insert(TemporalAntiAliasing { reset: false });
    app.world_mut()
        .entity_mut(id)
        .insert(AshlarLens::TEMPORAL.with_depth_of_field(AshlarDepthOfField::new(0.0025, 0.006)));
    app.update();
    assert!(
        !app.world().get::<TemporalAntiAliasing>(id).unwrap().reset,
        "a change that is not temporal keeps the history"
    );

    // The same lens written again is no change, so no reset.
    app.world_mut()
        .entity_mut(id)
        .insert(TemporalAntiAliasing { reset: false });
    app.world_mut()
        .entity_mut(id)
        .insert(AshlarLens::TEMPORAL.with_depth_of_field(AshlarDepthOfField::new(0.0025, 0.006)));
    app.update();
    assert!(
        !app.world().get::<TemporalAntiAliasing>(id).unwrap().reset,
        "a look that writes its lens every frame keeps its history"
    );

    // Off: the lens's own gone, the game's own back.
    app.world_mut().entity_mut(id).insert(AshlarLens::OFF);
    app.update();
    let entity = app.world().entity(id);
    assert!(!entity.contains::<TemporalAntiAliasing>());
    assert!(!entity.contains::<MotionVectorPrepass>());
    assert!(!entity.contains::<DepthPrepass>());
    assert!(!entity.contains::<TemporalJitter>());
    assert!(!entity.contains::<MipBias>());
    assert!(!entity.contains::<DepthOfField>());
    assert_eq!(entity.get::<Msaa>(), Some(&Msaa::Sample4));
    assert_eq!(
        entity.get::<ShadowFilteringMethod>(),
        Some(&ShadowFilteringMethod::Hardware2x2)
    );

    // A prepass the game asked for itself stays, and removing the lens is
    // the same as turning it off.
    app.world_mut()
        .entity_mut(id)
        .insert((DepthPrepass, AshlarLens::TEMPORAL));
    app.update();
    app.world_mut().entity_mut(id).remove::<AshlarLens>();
    app.update();
    let entity = app.world().entity(id);
    assert!(!entity.contains::<TemporalAntiAliasing>());
    assert!(!entity.contains::<MotionVectorPrepass>());
    assert!(entity.contains::<DepthPrepass>(), "the game's own prepass");
    assert_eq!(
        entity.get::<ShadowFilteringMethod>(),
        Some(&ShadowFilteringMethod::Hardware2x2)
    );
}

/// The components a full lens puts on a camera, by name: the ones the lens
/// inserts and the ones Bevy's `#[require]` brings with them.
///
/// `tests/webgpu_limits.rs` builds the slice's camera on the browser floor
/// with Bevy's own components, so it does not wait for this crate's lens; the
/// test below holds that camera to this list. If one changes, change both.
const LENS_INSERTS: [&str; 6] = [
    "TemporalAntiAliasing",
    "MipBias(0.0)",
    "Msaa::Off",
    "ShadowFilteringMethod::Temporal",
    "DepthOfField",
    "AutoExposure",
];

/// What `#[require]` brings with [`LENS_INSERTS`] on a camera without them.
const LENS_REQUIRES: [&str; 4] = [
    "TemporalJitter",
    "DepthPrepass",
    "MotionVectorPrepass",
    "Hdr",
];

/// The components on `id`, by id.
fn components(app: &App, id: Entity) -> HashSet<ComponentId> {
    app.world()
        .entity(id)
        .archetype()
        .components()
        .iter()
        .copied()
        .collect()
}

/// The id of component `T` in `app`.
fn id_of<T: Component>(app: &App) -> ComponentId {
    app.world().component_id::<T>().unwrap()
}

#[test]
fn the_lens_inserts_exactly_what_the_limits_test_holds() {
    let mut app = headless();
    let id = camera(&mut app, 1.0);
    app.update();
    let before = components(&app, id);
    app.world_mut().entity_mut(id).insert(
        AshlarLens::TEMPORAL
            .with_depth_of_field(AshlarDepthOfField::new(0.0025, 0.006))
            .with_metering(METERING),
    );
    app.update();
    let added: HashSet<ComponentId> = components(&app, id).difference(&before).copied().collect();
    // The names in LENS_INSERTS and LENS_REQUIRES, as types. `Msaa` a camera
    // has already; the lens changes it.
    let named = [
        ("TemporalAntiAliasing", id_of::<TemporalAntiAliasing>(&app)),
        ("MipBias", id_of::<MipBias>(&app)),
        (
            "ShadowFilteringMethod",
            id_of::<ShadowFilteringMethod>(&app),
        ),
        ("DepthOfField", id_of::<DepthOfField>(&app)),
        ("AutoExposure", id_of::<AutoExposure>(&app)),
        ("TemporalJitter", id_of::<TemporalJitter>(&app)),
        ("DepthPrepass", id_of::<DepthPrepass>(&app)),
        ("MotionVectorPrepass", id_of::<MotionVectorPrepass>(&app)),
        ("Hdr", id_of::<Hdr>(&app)),
    ];
    let mut listed: Vec<&str> = LENS_INSERTS
        .iter()
        .chain(LENS_REQUIRES.iter())
        .map(|name| name.split(['(', ':']).next().unwrap())
        .filter(|name| *name != "Msaa")
        .collect();
    listed.sort_unstable();
    let mut held: Vec<&str> = named.iter().map(|(name, _)| *name).collect();
    held.sort_unstable();
    assert_eq!(listed, held, "the lists name the types this test holds");
    let public: HashSet<ComponentId> = named
        .iter()
        .map(|(_, id)| *id)
        .chain([id_of::<AshlarLens>(&app), id_of::<AshlarFocus>(&app)])
        .collect();
    assert!(before.contains(&id_of::<Msaa>(&app)));
    assert_eq!(app.world().get::<Msaa>(id), Some(&Msaa::Off));
    let missing: Vec<_> = public.difference(&added).collect();
    assert!(missing.is_empty(), "{} not inserted", missing.len());
    // Beyond those, only the lens's two private records: what it took and
    // where it focuses.
    assert_eq!(
        added.difference(&public).count(),
        2,
        "the lens put something on the camera nobody listed"
    );

    // The slice's camera in the limits test is built with these: read from the
    // start of `browser_cameras`, where its metering is made, to the end of
    // the camera's insert.
    let source = include_str!("webgpu_limits.rs");
    let cameras = source
        .find("fn browser_cameras(")
        .expect("webgpu_limits.rs has its cameras");
    let source = &source[cameras..];
    let start = source
        .find("camera(world, \"the slice's camera\"")
        .expect("webgpu_limits.rs builds the slice's camera");
    let end = start
        + source[start..]
            .find("));")
            .expect("the camera's insert ends");
    let block = &source[start..end];
    let made = &source[..end];
    for name in LENS_INSERTS {
        let block = if name == "AutoExposure" { made } else { block };
        assert!(
            block.contains(name),
            "webgpu_limits.rs's slice camera does not hold `{name}`, which the lens inserts"
        );
    }
    assert!(
        !block.contains("Fxaa"),
        "the slice's camera under a temporal lens has no FXAA"
    );
}

/// Bevy's circle of confusion as `dof.wgsl` computes it, as a share of the
/// frame's height, before its clamp: `f² / (sensor × N) × |d − F| / (d × (F − f))`.
fn circle_of_confusion(depth_of_field: &DepthOfField, fov: f32, depth: f32) -> f32 {
    let f = calculate_focal_length(depth_of_field.sensor_height, fov);
    let scale = f * f / (depth_of_field.sensor_height * depth_of_field.aperture_f_stops);
    let focus = depth_of_field.focal_distance;
    let depth = depth.min(depth_of_field.max_depth);
    scale * (depth - focus).abs() / (depth * (focus - f).max(1e-6))
}

#[test]
fn the_blur_is_a_share_of_the_frame_at_any_field_of_view() {
    let blur = AshlarDepthOfField::new(0.0025, 0.006);
    for degrees in [50.0_f32, 65.0, 90.0] {
        let fov = degrees.to_radians();
        let mut app = headless();
        let id = camera(&mut app, fov);
        app.world_mut().entity_mut(id).insert((
            AshlarLens::TEMPORAL.with_depth_of_field(blur),
            AshlarFocus {
                distance: 2.0,
                hold: None,
            },
            AshlarLensSettle,
        ));
        app.update();
        app.update();
        let depth_of_field = *app.world().get::<DepthOfField>(id).unwrap();
        assert_eq!(depth_of_field.mode, DepthOfFieldMode::Gaussian);
        assert!((depth_of_field.focal_distance - 2.0).abs() < 1e-3);
        assert!((depth_of_field.max_depth - FARTHEST_FOCUS).abs() < f32::EPSILON);
        let share = circle_of_confusion(&depth_of_field, fov, 1000.0);
        assert!(
            (share / blur.far_blur - 1.0).abs() < 0.01,
            "at {degrees}°: a blur of {share} of the height at 1 km, not {}",
            blur.far_blur
        );
    }
}

/// The eased focal distance on `id`'s depth of field.
fn focal(app: &App, id: Entity) -> f32 {
    app.world().get::<DepthOfField>(id).unwrap().focal_distance
}

/// Runs frames until `seconds` of the clock have passed, and returns how many
/// seconds did.
fn run_for(app: &mut App, seconds: f32) -> f32 {
    let start = app.world().resource::<Time>().elapsed_secs();
    while app.world().resource::<Time>().elapsed_secs() - start < seconds - 1e-4 {
        app.update();
    }
    app.world().resource::<Time>().elapsed_secs() - start
}

#[test]
fn the_focus_follows_and_the_held_thing_wins() {
    let mut app = headless();
    let id = camera(&mut app, 1.0);
    app.world_mut().entity_mut(id).insert((
        AshlarLens::TEMPORAL.with_depth_of_field(AshlarDepthOfField::new(0.0025, 0.006)),
        AshlarFocus {
            distance: 2.0,
            hold: None,
        },
    ));
    // The first frames start the clock and focus where the lens is pointed.
    app.update();
    app.update();
    app.update();
    assert!((focal(&app, id) - 2.0).abs() < 1e-3, "{}", focal(&app, id));

    // The middle of the view moves to 12 m: a time constant of FOCUS_SECONDS.
    app.world_mut().get_mut::<AshlarFocus>(id).unwrap().distance = 12.0;
    let seconds = run_for(&mut app, FOCUS_SECONDS);
    let share = (focal(&app, id) - 2.0) / 10.0;
    let expected = 1.0 - (-seconds / FOCUS_SECONDS).exp();
    assert!(
        (share - expected).abs() < 0.01 && (share - 0.632).abs() < 0.03,
        "after {seconds} s the focus is {share} of the way, not {expected}"
    );

    // Something in hand at 0.8 m wins, at the hold's rate.
    let from = focal(&app, id);
    app.world_mut().get_mut::<AshlarFocus>(id).unwrap().hold = Some(0.8);
    let seconds = run_for(&mut app, HOLD_SECONDS);
    let share = (from - focal(&app, id)) / (from - 0.8);
    let expected = 1.0 - (-seconds / HOLD_SECONDS).exp();
    assert!(
        (share - expected).abs() < 0.02,
        "after {seconds} s the held focus is {share} of the way, not {expected}"
    );
    run_for(&mut app, 1.0);
    assert!((focal(&app, id) - 0.8).abs() < 1e-3, "{}", focal(&app, id));

    // Settled, it jumps.
    {
        let mut focus = app.world_mut().get_mut::<AshlarFocus>(id).unwrap();
        focus.hold = None;
        focus.distance = 40.0;
    }
    app.world_mut().entity_mut(id).insert(AshlarLensSettle);
    app.update();
    assert!((focal(&app, id) - 40.0).abs() < 1e-3, "{}", focal(&app, id));

    // And never nearer or farther than the lens can focus.
    app.world_mut().get_mut::<AshlarFocus>(id).unwrap().distance = 0.01;
    app.update();
    assert!((focal(&app, id) - NEAREST_FOCUS).abs() < 1e-3);
    app.world_mut().get_mut::<AshlarFocus>(id).unwrap().distance = 1.0e6;
    app.update();
    assert!((focal(&app, id) - FARTHEST_FOCUS).abs() < 1e-3);
    app.world_mut().get_mut::<AshlarFocus>(id).unwrap().distance = f32::INFINITY;
    app.update();
    assert!((focal(&app, id) - FARTHEST_FOCUS).abs() < 1e-3);
}

#[test]
fn the_metering_is_bounded_and_bevy_takes_its_curve() {
    let metering = METERING;
    assert!(metering.offset(metering.reference).abs() < 1e-6);
    assert!((metering.offset(metering.reference + 10.0) + metering.darker).abs() < 1e-6);
    assert!((metering.offset(metering.reference - 10.0) - metering.brighter).abs() < 1e-6);
    // Inside the bounds it goes `share` of the way back.
    assert!((metering.offset(metering.reference + 1.0) + 0.5).abs() < 1e-6);
    assert!((metering.offset(metering.reference - 0.5) - 0.25).abs() < 1e-6);
    let mut last = f32::INFINITY;
    for step in 0..=80 {
        #[expect(clippy::cast_precision_loss, reason = "a step under 100")]
        let l = -6.0 + step as f32 * 0.1;
        let offset = metering.offset(l);
        assert!(
            offset <= last + 1e-6,
            "the offset never grows with the light"
        );
        assert!((-metering.darker..=metering.brighter).contains(&offset));
        last = offset;
    }
    assert!(metering.curve().is_ok());

    let flat = AshlarMetering {
        share: 0.0,
        ..metering
    };
    for l in [-6.0, -2.5, 0.0, 2.0] {
        assert!(flat.offset(l).abs() < f32::EPSILON);
    }
    assert!(flat.curve().is_ok());

    // Bevy is given the curve and the mask.
    let mut app = headless();
    let id = camera(&mut app, 1.0);
    app.world_mut()
        .entity_mut(id)
        .insert(AshlarLens::OFF.with_metering(metering));
    app.update();
    let exposure = app.world().get::<AutoExposure>(id).unwrap().clone();
    assert_eq!(exposure.range, -6.0..=2.0);
    assert_eq!(exposure.filter, 0.10..=0.90);
    assert!(
        app.world()
            .resource::<Assets<AutoExposureCompensationCurve>>()
            .contains(&exposure.compensation_curve)
    );
    assert_ne!(
        exposure.compensation_curve,
        Handle::default(),
        "not Bevy's flat curve"
    );
    let mask = app
        .world()
        .resource::<Assets<Image>>()
        .get(&exposure.metering_mask)
        .expect("the centre-weighted mask");
    assert_eq!(mask.texture_descriptor.size.width, 32);
    assert!(app.world().entity(id).contains::<Hdr>());

    // The curve is made again only when the metering changes.
    app.world_mut()
        .entity_mut(id)
        .insert(AshlarLens::OFF.with_metering(metering));
    app.update();
    assert_eq!(
        app.world()
            .get::<AutoExposure>(id)
            .unwrap()
            .compensation_curve,
        exposure.compensation_curve
    );
    let darker = AshlarMetering {
        reference: -5.0,
        ..metering
    };
    app.world_mut()
        .entity_mut(id)
        .insert(AshlarLens::OFF.with_metering(darker));
    app.update();
    assert_ne!(
        app.world()
            .get::<AutoExposure>(id)
            .unwrap()
            .compensation_curve,
        exposure.compensation_curve
    );

    // Off takes it all away, `Hdr` too, which the camera did not have.
    app.world_mut().entity_mut(id).insert(AshlarLens::OFF);
    app.update();
    assert!(!app.world().entity(id).contains::<AutoExposure>());
    assert!(!app.world().entity(id).contains::<Hdr>());
}

#[test]
fn a_settled_lens_meters_at_once() {
    let mut app = headless();
    let id = camera(&mut app, 1.0);
    app.world_mut()
        .entity_mut(id)
        .insert(AshlarLens::TEMPORAL.with_metering(METERING));
    app.update();
    let speeds = |app: &App| {
        let exposure = app.world().get::<AutoExposure>(id).unwrap();
        (
            exposure.speed_brighten,
            exposure.speed_darken,
            exposure.exponential_transition_distance,
        )
    };
    assert_eq!(speeds(&app), (2.0, 1.0, 1.5), "the look's speeds");
    app.world_mut().entity_mut(id).insert(AshlarLensSettle);
    app.update();
    let (brighten, darken, distance) = speeds(&app);
    assert!(brighten >= 60.0 && darken >= 60.0, "{brighten} {darken}");
    assert!(
        (distance - 1.0).abs() < f32::EPSILON,
        "at 60 Hz a step is the whole difference up to a stop"
    );
    app.world_mut().entity_mut(id).remove::<AshlarLensSettle>();
    app.update();
    assert_eq!(speeds(&app), (2.0, 1.0, 1.5), "the look's speeds again");
}

#[test]
fn off_inserts_nothing() {
    let mut app = headless();
    let id = camera(&mut app, 1.0);
    app.update();
    let before = components(&app, id);
    app.world_mut().entity_mut(id).insert(AshlarLens::OFF);
    app.update();
    let entity = app.world().entity(id);
    for absent in [
        entity.contains::<TemporalAntiAliasing>(),
        entity.contains::<TemporalJitter>(),
        entity.contains::<MotionVectorPrepass>(),
        entity.contains::<DepthPrepass>(),
        entity.contains::<MipBias>(),
        entity.contains::<DepthOfField>(),
        entity.contains::<AutoExposure>(),
        entity.contains::<Hdr>(),
        entity.contains::<ShadowFilteringMethod>(),
    ] {
        assert!(!absent);
    }
    assert_eq!(
        entity.get::<Msaa>(),
        Some(&Msaa::default()),
        "left as it was"
    );
    let added: HashSet<ComponentId> = components(&app, id).difference(&before).copied().collect();
    let lens: HashSet<ComponentId> = [id_of::<AshlarLens>(&app), id_of::<AshlarFocus>(&app)]
        .into_iter()
        .collect();
    assert!(lens.is_subset(&added));
    assert_eq!(
        added.len(),
        3,
        "the lens, its focus and where it focuses, and nothing else"
    );
}

/// wgpu's noop device at `limits`, as Bevy's renderer takes it. Copied from
/// `tests/webgpu_limits.rs`'s `browser_device`, which says why.
fn noop_device(
    limits: WgpuLimits,
    features: WgpuFeatures,
) -> bevy::render::settings::RenderCreation {
    use bevy::render::{
        renderer::{RenderAdapter, RenderAdapterInfo, RenderInstance, RenderQueue, WgpuWrapper},
        settings::RenderResources,
    };
    use std::sync::Arc;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions { enable: true },
            ..default()
        },
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("wgpu's noop backend offers an adapter");
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        required_limits: limits,
        ..default()
    }))
    .expect("the noop adapter takes a browser's limits");
    let info = adapter.get_info();
    bevy::render::settings::RenderCreation::Manual(RenderResources(
        RenderDevice::from(device),
        RenderQueue(Arc::new(WgpuWrapper::new(queue))),
        RenderAdapterInfo(WgpuWrapper::new(info)),
        RenderAdapter(Arc::new(WgpuWrapper::new(adapter))),
        RenderInstance(Arc::new(WgpuWrapper::new(instance))),
    ))
}

/// Every system that `system` (a system or set) is ordered before, through
/// the sets each sits in, as Bevy flattens the graph; or, with
/// `Direction::Incoming`, every one it is ordered after.
fn ordered(graph: &ScheduleGraph, from: NodeId, direction: Direction) -> HashSet<SystemKey> {
    let hierarchy = graph.hierarchy().graph();
    let dependency = graph.dependency().graph();
    // The node and every set it sits in.
    let up = |node: NodeId| {
        let mut found = vec![node];
        let mut at = 0;
        while at < found.len() {
            for parent in hierarchy.neighbors_directed(found[at], Direction::Incoming) {
                if !found.contains(&parent) {
                    found.push(parent);
                }
            }
            at += 1;
        }
        found
    };
    // The node and everything inside it.
    let down = |node: NodeId| {
        let mut found = vec![node];
        let mut at = 0;
        while at < found.len() {
            for child in hierarchy.neighbors_directed(found[at], Direction::Outgoing) {
                if !found.contains(&child) {
                    found.push(child);
                }
            }
            at += 1;
        }
        found
    };
    let mut reached = HashSet::new();
    let mut frontier: Vec<NodeId> = down(from);
    let mut seen: HashSet<NodeId> = frontier.iter().copied().collect();
    while let Some(node) = frontier.pop() {
        for outer in up(node) {
            for next in dependency.neighbors_directed(outer, direction) {
                for inner in down(next) {
                    if let NodeId::System(key) = inner {
                        reached.insert(key);
                    }
                    if seen.insert(inner) {
                        frontier.push(inner);
                    }
                }
            }
        }
    }
    reached
}

/// The node of the set Bevy makes for a system function.
fn system_node<M>(graph: &ScheduleGraph, system: impl IntoSystemSet<M>) -> NodeId {
    let set = system.into_system_set().intern();
    let systems = graph
        .systems_in_set(set)
        .unwrap_or_else(|error| panic!("{set:?} is in Core3d: {error}"));
    assert_eq!(systems.len(), 1, "{set:?} is one system");
    NodeId::System(*systems.first().unwrap())
}

#[test]
fn the_film_runs_after_the_tonemapper_bloom_and_the_antialiasing() {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(RenderPlugin {
                render_creation: noop_device(
                    ashlar_bevy::browser::BROWSER_LIMITS,
                    ashlar_bevy::browser::FLOOR_FEATURES,
                ),
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(TaskPoolPlugin {
                task_pool_options: TaskPoolOptions::with_num_threads(3),
            })
            .disable::<WinitPlugin>()
            .disable::<bevy::gilrs::GilrsPlugin>()
            .disable::<PipelinedRenderingPlugin>()
            .disable::<bevy::log::LogPlugin>(),
    )
    .add_plugins(AshlarFilmPlugin);
    app.finish();
    app.cleanup();
    app.update();

    let world = app.sub_app_mut(RenderApp).world_mut();
    let mut schedule = world
        .resource_mut::<Schedules>()
        .remove(Core3d)
        .expect("the render world has Core3d");
    schedule.initialize(world).expect("Core3d builds");
    {
        let graph = schedule.graph();
        let film = system_node(graph, fullscreen_material_system::<AshlarFilm>);
        let NodeId::System(film_key) = film else {
            unreachable!()
        };
        let before_film = ordered(graph, film, Direction::Incoming);
        let after_film = ordered(graph, film, Direction::Outgoing);
        assert!(!after_film.contains(&film_key), "no cycle through the film");

        let names: [(&str, NodeId); 6] = [
            (
                "the temporal resolve",
                system_node(graph, temporal_anti_alias),
            ),
            ("tonemapping", system_node(graph, tonemapping)),
            ("bloom", system_node(graph, bloom)),
            ("fxaa", system_node(graph, fxaa)),
            ("smaa", system_node(graph, smaa)),
            ("cas", system_node(graph, cas)),
        ];
        for (name, node) in names {
            let NodeId::System(key) = node else {
                unreachable!()
            };
            assert!(
                before_film.contains(&key),
                "the film is not ordered after {name}"
            );
        }

        // Every other pass in the post-process set, Bevy's private ones
        // too, comes before the film. A pass with no order against it is
        // the one that drops out on some frames.
        let post = graph
            .systems_in_set(Core3dSystems::PostProcess.intern())
            .expect("the post-process set");
        // The depth pyramid for occlusion culling sits in the set with no
        // order; it reads depth and never the colour.
        let NodeId::System(pyramid) = system_node(graph, late_downsample_depth) else {
            unreachable!()
        };
        let mut loose = Vec::new();
        for key in post {
            if *key != film_key && *key != pyramid && !before_film.contains(key) {
                loose.push(format!("{key:?}"));
            }
        }
        assert!(
            loose.is_empty(),
            "post passes with no order before the film: {loose:?}"
        );
        assert!(
            post.len() >= 8,
            "the set holds Bevy's post passes ({} found)",
            post.len()
        );
    }
    world.resource_mut::<Schedules>().insert(schedule);
}
