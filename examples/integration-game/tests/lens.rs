//! The slice's lens, headless under `MinimalPlugins` with no cooked files:
//! what each look asks of the lens, where the lens focuses, how a storm
//! softens the sun, and how the metering's reference follows the night.
use std::time::Duration;

use ashlar_bevy::{
    environment::{AshlarSoftShadow, SUN_PENUMBRA},
    film::{AshlarDepthOfField, AshlarFilmPlugin, AshlarFocus, AshlarLens, AshlarLensSettle},
    prelude::{AshlarAtmosphere, AshlarFilm, AshlarSkyMaterial},
};
use bevy::{
    ecs::system::RunSystemOnce,
    post_process::dof::DepthOfField,
    prelude::*,
    render::sync_world::{SyncToRenderWorld, SyncWorldPlugin},
    time::TimeUpdateStrategy,
};
use integration_game::{
    LensParts, SliceCamera,
    colliders::{Collisions, Player},
    look::{self, LensLook, Look, STORM_SHADOWLESS, storm_softness},
    sky::{self, DayCycle, Weather},
    spawn_view, view,
    walk::{CollisionWorld, Shape},
};

/// One frame of a 60 Hz clock.
const FRAME: Duration = Duration::from_micros(16_667);

/// A headless app with the asset server, the film plugin and a 60 Hz clock,
/// as `ashlar-bevy`'s own lens tests build one, still to be [`finished`].
fn headless() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), SyncWorldPlugin))
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<AshlarSkyMaterial>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
        .register_required_components::<Camera, Msaa>()
        .register_required_components::<Camera, SyncToRenderWorld>()
        .add_plugins(AshlarFilmPlugin);
    app
}

/// Finish building `app`, once every plugin is in.
fn finished(mut app: App) -> App {
    app.finish();
    app.cleanup();
    app
}

/// [`headless`] with the slice's view spawned, the sky and the looks running,
/// the day stopped at `hour` and the weather `level` of the way into a storm.
fn looking(hour: f32, level: f32) -> (App, Entity) {
    let mut app = headless();
    app.init_resource::<ButtonInput<KeyCode>>()
        .add_plugins((sky::plugin, look::plugin))
        .insert_resource(DayCycle {
            hour,
            running: false,
            ..DayCycle::default()
        });
    let mut app = finished(app);
    let mut weather = Weather::settled(level >= 0.5);
    weather.level = level;
    app.insert_resource(weather);
    let camera = app
        .world_mut()
        .run_system_once(
            |mut commands: Commands,
             mut images: ResMut<Assets<Image>>,
             mut meshes: ResMut<Assets<Mesh>>,
             mut sky: ResMut<Assets<AshlarSkyMaterial>>| {
                spawn_view(
                    &mut commands,
                    &mut images,
                    &mut meshes,
                    &mut sky,
                    &AshlarAtmosphere::day(),
                )
            },
        )
        .expect("spawn the view");
    (app, camera)
}

/// The table the looks are tuned to: temporal in every look, depth of field
/// and metering only in `soft` and `heavy`, softer shadows and more fringe as
/// the looks go on, and the bloom stretched only in `heavy`.
#[test]
fn every_look_has_its_lens() {
    let [plain, soft, heavy] = [Look::plain(), Look::soft(), Look::heavy()];
    for look in [&plain, &soft, &heavy] {
        assert!(look.lens.lens.temporal, "{}", look.name);
    }
    assert_eq!(plain.lens, LensLook::PLAIN);
    assert_eq!(soft.lens, LensLook::SOFT);
    assert_eq!(heavy.lens, LensLook::HEAVY);

    assert_eq!(plain.lens.lens.depth_of_field, AshlarDepthOfField::OFF);
    assert_eq!(
        soft.lens.lens.depth_of_field,
        AshlarDepthOfField::new(0.0025, 0.006)
    );
    assert_eq!(
        heavy.lens.lens.depth_of_field,
        AshlarDepthOfField::new(0.005, 0.012)
    );

    // Metering is cut: no look meters, and the numbers it was built with
    // are kept beside the looks.
    for look in [&plain, &soft, &heavy] {
        assert!(look.lens.lens.metering.is_none(), "{}", look.name);
    }
    let [soft_metering, heavy_metering] = [look::SOFT_METERING, look::HEAVY_METERING];
    assert_eq!(
        [
            soft_metering.share,
            soft_metering.darker,
            soft_metering.brighter
        ],
        [0.5, 1.0, 0.5]
    );
    assert_eq!(soft_metering.speed, [2.0, 1.0]);
    assert_eq!(
        [
            heavy_metering.share,
            heavy_metering.darker,
            heavy_metering.brighter
        ],
        [0.35, 0.75, 0.35]
    );

    assert_eq!(
        [
            plain.lens.sun_softness,
            soft.lens.sun_softness,
            heavy.lens.sun_softness
        ],
        [1.0, 1.6, 2.2]
    );
    assert_eq!(
        [
            plain.lens.lamp_radius,
            soft.lens.lamp_radius,
            heavy.lens.lamp_radius
        ],
        [None, Some(0.06), Some(0.09)]
    );
    assert_eq!(
        [plain.film.fringe, soft.film.fringe, heavy.film.fringe],
        [0.0, 0.0008, 0.0015]
    );
    assert_eq!(plain.film, AshlarFilm::OFF);
    assert_eq!(
        [
            plain.lens.bloom_stretch,
            soft.lens.bloom_stretch,
            heavy.lens.bloom_stretch
        ],
        [1.0, 1.0, 1.25]
    );
    // The night's reference is darker than the day's.
    for look in [&soft, &heavy] {
        let [day, night] = look.lens.metering_reference;
        assert!(night < day, "{}", look.name);
    }

    // The handheld tier draws no lens and no soft shadows, whatever the look.
    for look in [&plain, &soft, &heavy] {
        let (lens, film) = look::lens_for(look, LensParts::ALL, true);
        assert_eq!(lens.lens, AshlarLens::OFF, "{}", look.name);
        assert_eq!(lens.sun_softness, 0.0);
        assert_eq!(lens.lamp_radius, None);
        assert_eq!(film, look.film, "the handheld film is the look's");
    }
}

/// A camera with the lens, a player and the view's systems over a world with
/// one wall 3 m in front of the eye.
fn focusing() -> (App, Entity, Entity) {
    let mut app = headless();
    let mut world = CollisionWorld::new();
    let corners: Vec<Vec3> = (0..8)
        .map(|c| {
            Vec3::new(
                if c & 1 == 0 { -5.0 } else { 5.0 },
                if c & 2 == 0 { 0.0 } else { 3.0 },
                if c & 4 == 0 { -3.2 } else { -3.0 },
            )
        })
        .collect();
    world.add(1, Shape::Points(corners.into()));
    app.init_resource::<ButtonInput<KeyCode>>()
        .add_plugins(view::plugin)
        .insert_resource(Collisions(world));
    let mut app = finished(app);
    let mut player = Player::at([0.0, 0.0], 0.0);
    player.controlled = false;
    let player = app.world_mut().spawn(player).id();
    let camera = app
        .world_mut()
        .spawn((
            SliceCamera,
            Camera3d::default(),
            Projection::Perspective(PerspectiveProjection {
                fov: 65f32.to_radians(),
                ..default()
            }),
            Transform::from_xyz(0.0, 1.6, 0.0),
            LensLook::SOFT.lens,
        ))
        .id();
    (app, camera, player)
}

fn focal(app: &App, camera: Entity) -> f32 {
    app.world()
        .get::<DepthOfField>(camera)
        .expect("soft's depth of field")
        .focal_distance
}

/// The focus is what the crosshair's ray meets, at once while the player is
/// not in control; what the player is using wins over it, and is reached.
#[test]
fn the_focus_is_the_crosshair_and_the_held_thing() {
    let (mut app, camera, player) = focusing();
    for _ in 0..3 {
        app.update();
    }
    let focus = *app.world().get::<AshlarFocus>(camera).expect("a focus");
    assert!((focus.distance - 3.0).abs() < 1e-3, "{focus:?}");
    assert!(
        app.world().entity(camera).contains::<AshlarLensSettle>(),
        "a placed player is not in control: the lens settles"
    );
    assert!(
        (focal(&app, camera) - 3.0).abs() < 1e-3,
        "settled, the focus is there at once: {}",
        focal(&app, camera)
    );

    // In control: the lens eases, and the held thing wins.
    app.world_mut()
        .get_mut::<Player>(player)
        .expect("the player")
        .controlled = true;
    app.update();
    assert!(!app.world().entity(camera).contains::<AshlarLensSettle>());
    app.world_mut()
        .get_mut::<AshlarFocus>(camera)
        .expect("a focus")
        .hold = Some(0.8);
    app.update();
    let after_one = focal(&app, camera);
    assert!(
        after_one > 0.9 && after_one < 3.0,
        "a frame in, the focus is on its way: {after_one}"
    );
    for _ in 0..40 {
        app.update();
    }
    assert!(
        (focal(&app, camera) - 0.8).abs() < 0.01,
        "the held thing is in focus: {}",
        focal(&app, camera)
    );

    // Nothing in reach: the far distance.
    app.world_mut()
        .get_mut::<AshlarFocus>(camera)
        .expect("a focus")
        .hold = None;
    app.world_mut()
        .get_mut::<Transform>(camera)
        .expect("the camera")
        .rotation = Quat::from_rotation_y(std::f32::consts::PI);
    app.update();
    let focus = *app.world().get::<AshlarFocus>(camera).expect("a focus");
    assert!(
        (focus.distance - view::FOCUS_REACH).abs() < 1e-3,
        "{focus:?}"
    );
}

/// The sun's size on the slice's sun after a few frames, or `None` if it is
/// hard, and whether it casts a shadow.
fn sun_softness(app: &mut App) -> (Option<f32>, bool) {
    app.world_mut()
        .query::<(&DirectionalLight, Option<&AshlarSoftShadow>)>()
        .single(app.world())
        .map(|(light, soft)| (soft.map(|soft| soft.size), light.shadow_maps_enabled))
        .expect("one sun")
}

/// A storm widens the sun's penumbra up to six times before its shadow goes
/// at [`STORM_SHADOWLESS`].
#[test]
fn a_storm_softens_the_sun_before_it_drops_it() {
    assert!((storm_softness(0.0) - 1.0).abs() < 1e-6);
    assert!((storm_softness(0.1) - 1.0).abs() < 1e-6);
    assert!((storm_softness(STORM_SHADOWLESS) - 6.0).abs() < 1e-6);
    assert!(storm_softness(0.5) > 1.5 && storm_softness(0.5) < 6.0);
    let soft = LensLook::SOFT.sun_softness;
    for level in [0.0, 0.5] {
        let (mut app, _) = looking(12.0, level);
        for _ in 0..3 {
            app.update();
        }
        let (size, shadows) = sun_softness(&mut app);
        let level = app.world().resource::<Weather>().level;
        let wanted = SUN_PENUMBRA * soft * storm_softness(level);
        let size = size.expect("soft's sun is soft");
        assert!(shadows);
        assert!(
            (size / wanted - 1.0).abs() <= 0.021,
            "storm {level}: {size} against {wanted}"
        );
    }
    let (mut app, _) = looking(12.0, 0.9);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(
        sun_softness(&mut app),
        (None, false),
        "past the storm's cut the sun casts nothing, soft or hard"
    );
    // Without the temporal resolve the sun is hard.
    let (mut app, _) = looking(12.0, 0.0);
    app.insert_resource(LensParts::NONE);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(sun_softness(&mut app), (None, true));
}

/// The metering's reference is the look's by day and its darker one by night,
/// so the metering does not lift the night. No look meters now, so this puts
/// `soft`'s cut metering back on `soft` to hold the mechanism.
#[test]
fn the_metering_reference_darkens_by_night() {
    let reference = |hour: f32| {
        let (mut app, camera) = looking(hour, 0.0);
        {
            let mut looks = app.world_mut().resource_mut::<look::Looks>();
            let current = looks.current;
            let soft = &mut looks.all[current];
            soft.lens.lens = soft.lens.lens.with_metering(look::SOFT_METERING);
        }
        for _ in 0..3 {
            app.update();
        }
        let lens = *app.world().get::<AshlarLens>(camera).expect("a lens");
        lens.metering.expect("soft meters").reference
    };
    let [day, night] = LensLook::SOFT.metering_reference;
    assert!((reference(12.0) - day).abs() < 1e-5);
    assert!((reference(23.0) - night).abs() < 1e-5);
    // Half way into the dusk, in 32nds.
    let metered = LensLook {
        lens: LensLook::SOFT.lens.with_metering(look::SOFT_METERING),
        ..LensLook::SOFT
    };
    let middle = metered.lens_at(0.5).metering.expect("metered").reference;
    assert!((middle - f32::midpoint(day, night)).abs() < 1e-5);
}
