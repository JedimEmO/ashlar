//! The slice's systems, headless under `MinimalPlugins` and with no cooked
//! files: what the view asks the renderer for, the looks, the door key, and
//! the walker fed from the components the plugin spawns.
use std::sync::Arc;

use ashlar_bevy::{
    ashlar::{Axis, JointKind, prop::PropCollider},
    prelude::{
        AshlarAtmosphere, AshlarBroken, AshlarCollider, AshlarColliders, AshlarFilm, AshlarHaze,
        AshlarInteriorLight, AshlarJoint, AshlarJointColliders, AshlarSkyMaterial,
        AshlarSpawnBeyond, AshlarSpawned, AtmosphereKeyLight,
    },
};
use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    ecs::system::RunSystemOnce,
    light::{CascadeShadowConfig, GeneratedEnvironmentMapLight},
    math::DVec3,
    pbr::ScreenSpaceAmbientOcclusion,
    post_process::bloom::Bloom,
    prelude::*,
    render::view::ColorGrading,
    time::TimeUpdateStrategy,
    transform::TransformPlugin,
};
use integration_game::{
    Options, SliceCamera,
    colliders::{self, Collisions, Player},
    doors::{self, DoorInReach},
    look::{self, Look, Looks},
    sky::{self, DayCycle, Weather},
    spawn_view,
    walk::Shape,
};

fn view() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<AshlarSkyMaterial>>();
    let camera = app
        .world_mut()
        .run_system_once(
            move |mut commands: Commands,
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

/// One frame natively and in a browser: the camera asks for `Hdr`, SSAO and
/// its two prepasses, the sky's environment light, the day's bloom and the
/// look's haze, and the sun has the measured cascades: three to 150 m, the
/// first to 6 m.
#[test]
fn the_view_asks_for_the_desktop_frame() {
    let (mut app, camera) = view();
    let entity = app.world().entity(camera);
    assert!(entity.contains::<SliceCamera>());
    assert!(entity.contains::<bevy::camera::Hdr>());
    assert!(entity.contains::<ScreenSpaceAmbientOcclusion>());
    assert!(entity.contains::<bevy::core_pipeline::prepass::DepthPrepass>());
    assert!(entity.contains::<bevy::core_pipeline::prepass::NormalPrepass>());
    assert!(entity.contains::<GeneratedEnvironmentMapLight>());
    assert_eq!(entity.get::<Msaa>(), Some(&Msaa::Off));
    assert!(entity.contains::<Bloom>(), "soft blooms by day");
    let haze = entity.get::<AshlarHaze>().expect("the camera carries haze");
    assert_eq!(
        *haze,
        integration_game::air::haze_for(&Look::soft().air, 0.0, 0.0, 0.0),
        "soft's street haze by day"
    );
    assert!(
        haze.is_off(),
        "the street has no haze: it is a house's, once the camera is near one"
    );
    assert!(
        !integration_game::air::haze_for(&Look::soft().air, 0.0, 0.0, 1.0).is_off(),
        "soft's haze in a house"
    );
    assert_eq!(directional_lights(&mut app), 1, "the sun only");
    let cascades: Vec<Vec<f32>> = app
        .world_mut()
        .query_filtered::<&CascadeShadowConfig, With<DirectionalLight>>()
        .iter(app.world())
        .map(|cascades| cascades.bounds.clone())
        .collect();
    let [bounds] = cascades.as_slice() else {
        panic!("one sun with cascades: {cascades:?}");
    };
    assert_eq!(bounds.len(), 3, "three cascades: {bounds:?}");
    assert!(
        (bounds[0] - 6.0).abs() < 1e-3,
        "the first ends at 6 m: {bounds:?}"
    );
    assert!(
        (bounds[2] - 150.0).abs() < 1e-3,
        "the last ends at 150 m: {bounds:?}"
    );
    assert_eq!(
        app.world()
            .resource::<bevy::light::DirectionalLightShadowMap>()
            .size,
        2048
    );
}

/// How many directional lights `app` has.
fn directional_lights(app: &mut App) -> usize {
    app.world_mut()
        .query::<&DirectionalLight>()
        .iter(app.world())
        .count()
}

#[test]
fn the_fill_light_is_gone() {
    let (mut app, _) = view();
    assert_eq!(directional_lights(&mut app), 1, "the sun only");
    let fills = app
        .world_mut()
        .query::<&ashlar_bevy::prelude::AtmosphereFillLight>()
        .iter(app.world())
        .count();
    assert_eq!(fills, 0);
}

/// The view with the sky and the looks running, the day stopped at `hour` and
/// the storm at `storm`.
fn looking(hour: f32, storm: bool) -> (App, Entity) {
    let (mut app, camera) = view();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs_f64(1.0 / 60.0),
    ))
    .init_resource::<ButtonInput<KeyCode>>()
    .add_plugins((sky::plugin, look::plugin))
    .insert_resource(DayCycle {
        hour,
        running: false,
        ..DayCycle::default()
    })
    .insert_resource(Weather::settled(storm));
    (app, camera)
}

fn tonemapping(app: &App, camera: Entity) -> Option<Tonemapping> {
    app.world().get::<Tonemapping>(camera).copied()
}

#[test]
fn the_soft_look_is_the_default() {
    let (mut app, camera) = looking(12.0, false);
    assert_eq!(app.world().resource::<Looks>().look().name, "soft");
    assert_eq!(
        tonemapping(&app, camera),
        Some(Tonemapping::TonyMcMapface),
        "the camera is spawned soft"
    );
    app.update();
    assert_eq!(
        tonemapping(&app, camera),
        Some(Tonemapping::TonyMcMapface),
        "frame 1"
    );
    assert_eq!(
        app.world().get::<AshlarFilm>(camera),
        Some(&Look::soft().film)
    );
}

#[test]
fn f4_steps_through_the_looks_and_wraps() {
    let (mut app, camera) = looking(12.0, false);
    app.update();
    for (name, tone, film) in [
        ("heavy", Tonemapping::AgX, Look::heavy().film),
        ("plain", Tonemapping::AcesFitted, AshlarFilm::OFF),
        ("soft", Tonemapping::TonyMcMapface, Look::soft().film),
    ] {
        press(&mut app, KeyCode::F4);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
        app.update();
        assert_eq!(app.world().resource::<Looks>().look().name, name);
        assert_eq!(tonemapping(&app, camera), Some(tone), "{name}");
        assert_eq!(app.world().get::<AshlarFilm>(camera), Some(&film), "{name}");
    }
}

/// Whether two grades are the same, field by field: `ColorGrading` has no
/// `PartialEq`.
fn same_grade(a: &ColorGrading, b: &ColorGrading) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

#[test]
fn plain_keeps_today_s_tone() {
    let plain = Look::plain();
    assert_eq!(plain.name, "plain");
    assert_eq!(plain.tonemapping, Tonemapping::AcesFitted);
    assert!(same_grade(&plain.grade, &ColorGrading::default()));
    assert_eq!(plain.film, AshlarFilm::OFF);
    assert!(plain.bloom[0].is_none(), "no bloom by day");
    assert_eq!(plain.haze, [1.0; 3]);
    assert_eq!(plain.interior_at(0.0, 0.0).bounce, [0.0; 3]);
    // And the other two are not plain.
    for other in [Look::soft(), Look::heavy()] {
        assert_ne!(other.tonemapping, plain.tonemapping);
        assert!(!same_grade(&other.grade, &plain.grade), "{}", other.name);
        assert_ne!(other.film, AshlarFilm::OFF, "{}", other.name);
    }
    // The grade on the camera follows: plain clears it.
    let (mut app, camera) = looking(12.0, false);
    app.world_mut().resource_mut::<Looks>().select("plain");
    app.update();
    let grade = app.world().get::<ColorGrading>(camera).expect("a grade");
    assert!(same_grade(grade, &ColorGrading::default()));
    assert!(!app.world().entity(camera).contains::<Bloom>());
}

#[test]
fn every_look_blooms_by_night() {
    for name in ["plain", "soft", "heavy"] {
        let (mut app, camera) = looking(23.0, false);
        assert!(app.world_mut().resource_mut::<Looks>().select(name));
        app.update();
        assert!(app.world().entity(camera).contains::<Bloom>(), "{name}");
    }
}

/// The sun's illuminance, whether it casts shadows, and the illuminance the
/// sky alone would give it.
fn sun(app: &mut App) -> (f32, bool, f32) {
    let atmosphere = *app.world().resource::<AshlarAtmosphere>();
    let wetness = app
        .world()
        .get_resource::<ashlar_bevy::prelude::AshlarWetness>()
        .copied();
    let (config, light) = app
        .world_mut()
        .query::<(&AtmosphereKeyLight, &DirectionalLight)>()
        .single(app.world())
        .map(|(c, l)| (*c, l.shadow_maps_enabled))
        .expect("one sun");
    (
        config.fixed_illuminance.expect("the look sets the key"),
        light,
        atmosphere.key_illuminance(wetness),
    )
}

#[test]
fn a_storm_dims_the_sun_and_drops_its_shadow() {
    let (mut app, _) = looking(12.0, true);
    for _ in 0..3 {
        app.update();
    }
    let (key, shadows, sky) = sun(&mut app);
    assert!(key <= 0.15 * sky, "storm key {key} of {sky}");
    assert!(!shadows, "a storm casts no sun shadow");

    let (mut app, _) = looking(12.0, false);
    for _ in 0..3 {
        app.update();
    }
    let (key, shadows, sky) = sun(&mut app);
    assert!((key - sky).abs() < 1.0, "dry key {key} of {sky}");
    assert!(shadows);
}

#[test]
fn windows_glow_by_night_only() {
    let (mut app, _) = looking(12.0, false);
    for _ in 0..3 {
        app.update();
    }
    let noon = *app.world().resource::<AshlarInteriorLight>();
    assert!(noon.window_glow.abs() < 1e-6, "{noon:?}");
    app.world_mut().resource_mut::<DayCycle>().hour = 23.0;
    // Past the quarter second between writes.
    for _ in 0..20 {
        app.update();
    }
    let night = *app.world().resource::<AshlarInteriorLight>();
    assert!((night.window_glow - 1.0).abs() < 1e-6, "{night:?}");
    let blue_over_red = |light: &AshlarInteriorLight| light.bounce[2] / light.bounce[0];
    assert!(
        blue_over_red(&night) < blue_over_red(&noon),
        "the night's bounce is warmer: {night:?} against {noon:?}"
    );
    assert!(night.mapped_room_light > noon.mapped_room_light);
}

#[test]
fn haze_thickens_with_the_look() {
    let density = |look: &Look, storm: f32| sky::atmosphere_at(12.0, storm, look.haze).mist_density;
    let looks = Looks::default();
    let [plain, soft, heavy] = [0, 1, 2].map(|k| &looks.all[k]);
    assert!(density(plain, 0.0) < density(soft, 0.0));
    assert!(density(soft, 0.0) < density(heavy, 0.0));
    for look in [plain, soft, heavy] {
        assert!(density(look, 1.0) > density(look, 0.0), "{}", look.name);
        // A full storm takes the look's storm gain, not its day's.
        let storm = AshlarAtmosphere::overcast_storm().mist_density * look.haze[2];
        assert!(
            (density(look, 1.0) - storm).abs() < 1e-7,
            "{}: {} against {storm}",
            look.name,
            density(look, 1.0)
        );
    }
    // The sky's own mist under plain.
    assert!((density(plain, 0.0) - AshlarAtmosphere::day().mist_density).abs() < 1e-7);
    // And the running app writes the look's mist.
    let (mut app, _) = looking(12.0, false);
    app.world_mut().resource_mut::<Looks>().select("heavy");
    app.update();
    let written = app.world().resource::<AshlarAtmosphere>().mist_density;
    assert!((written - density(heavy, 0.0)).abs() < 1e-7, "{written}");
}

#[test]
fn the_tour_takes_each_shot_in_each_look() {
    let options = Options {
        tour: Some("tour".into()),
        looks: vec!["plain".into(), "soft".into()],
        ..Options::default()
    };
    let shots = integration_game::capture::tour();
    let captures = options.captures();
    assert_eq!(captures.len(), 2 * shots.len());
    for (shot, path) in &captures {
        let name = path.file_name().and_then(|n| n.to_str()).expect("a name");
        let look = shot.look.as_deref().expect("a look");
        assert!(
            name.ends_with("@plain.png") || name.ends_with("@soft.png"),
            "{name}"
        );
        assert_eq!(name, format!("{}@{look}.png", shot.name));
    }
    // Each shot's looks one after the other.
    for pair in captures.chunks(2) {
        assert_eq!(pair[0].0.name, pair[1].0.name);
        assert_eq!(pair[0].0.look.as_deref(), Some("plain"));
        assert_eq!(pair[1].0.look.as_deref(), Some("soft"));
    }
    let compares = options.compares();
    assert_eq!(compares.len(), shots.len());
    for (compare, shot) in compares.iter().zip(&shots) {
        assert_eq!(
            compare.path,
            std::path::Path::new("tour").join(format!("{}.compare.png", shot.name))
        );
        assert_eq!(compare.stills.len(), 2);
    }
    // One look writes no compare, and no look is the plain tour.
    let one = Options {
        looks: vec!["soft".into()],
        ..options.clone()
    };
    assert_eq!(one.compares(), Vec::new());
    let none = Options {
        looks: Vec::new(),
        ..options
    };
    assert_eq!(none.captures().len(), shots.len());
    assert!(none.captures().iter().all(|(shot, _)| shot.look.is_none()));
}

#[test]
fn the_flicker_check_counts_in_plain_unless_told_otherwise() {
    let check = Options {
        flicker: Some("flicker".into()),
        ..Options::default()
    };
    assert_eq!(check.start_look(), Some("plain"));
    let soft = Options {
        look: Some("soft".into()),
        ..check.clone()
    };
    assert_eq!(soft.start_look(), Some("soft"), "`--look` wins");
    assert_eq!(
        Options::default().start_look(),
        None,
        "play starts in the default"
    );
    assert_eq!(
        check.mode(),
        integration_game::capture::Mode::Flicker { ceiling: None },
        "each shot's own ceiling"
    );
}

#[test]
fn the_flicker_check_fails_the_old_cascades_and_every_whole_frame_step() {
    use integration_game::capture::{FLICKER_STEP, FlickerFault, flicker_ceiling, judge_flicker};
    // Counts in `plain`, the chosen cascades against the old (3, the first
    // to 16 m), as the review measured them.
    let sun = flicker_ceiling("sun-patch");
    let beam = flicker_ceiling("beam");
    assert_eq!(judge_flicker(&[960; 4], sun), Ok(960));
    assert_eq!(
        judge_flicker(&[2076; 4], sun),
        Err(FlickerFault::Over(2076))
    );
    assert_eq!(judge_flicker(&[681; 4], beam), Ok(681));
    assert_eq!(
        judge_flicker(&[1008; 4], beam),
        Err(FlickerFault::Over(1008))
    );
    // In `soft` the old cascades measured 610 on `sun-patch`: a ceiling that
    // passes it holds nothing there.
    assert!(
        sun < 2076 && 610 < sun,
        "the plain ceiling is between the cascades"
    );
    // A pair that steps the whole frame fails the shot; it is not dropped
    // for the least pair, which passed `[377, 377, 377, 20555]` before.
    assert!(FLICKER_STEP > sun && FLICKER_STEP < 10_936);
    for counts in [
        [377, 377, 377, 20555],
        [19891, 19891, 377, 377],
        [10936, 853, 853, 10936],
    ] {
        assert!(
            matches!(judge_flicker(&counts, sun), Err(FlickerFault::Step(_))),
            "{counts:?}"
        );
    }
    assert_eq!(judge_flicker(&[], sun), Err(FlickerFault::NoPairs));
}

#[test]
fn the_tour_names_every_shot_once_and_the_new_ones() {
    let names: Vec<String> = integration_game::capture::tour()
        .into_iter()
        .map(|shot| shot.name)
        .collect();
    assert_eq!(names.len(), 53);
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "a name twice");
    for name in [
        "stone-kitchen-night",
        "cottage-living-night",
        "sun-patch",
        "hearth-night",
        "brick-stair-night",
        "handover-58-day",
        "handover-62-day",
        "beam",
        "motes",
        "hearth-fire",
        "candle",
        "chimney",
        "chimney-storm",
        "stone-bed",
        "brick-desk",
        "baker-table",
    ] {
        assert!(names.iter().any(|n| n == name), "{name}");
    }
}

#[test]
fn side_by_side_puts_the_stills_left_to_right() {
    use bevy::{
        asset::RenderAssetUsages,
        render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    };
    let flat = |value: u8| {
        Image::new_fill(
            Extent3d {
                width: 3,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[value, value, value, 255],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        )
    };
    let (a, b) = (flat(10), flat(200));
    let joined = integration_game::capture::side_by_side(&[&a, &b]).expect("joined");
    assert_eq!((joined.width(), joined.height()), (6, 2));
    let data = joined.data.expect("data");
    for y in 0..2 {
        for x in 0..6 {
            let wanted = if x < 3 { 10 } else { 200 };
            assert_eq!(data[(y * 6 + x) * 4], wanted, "({x}, {y})");
        }
    }
    let small = Image::new_fill(
        Extent3d {
            width: 2,
            height: 2,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    assert!(integration_game::capture::side_by_side(&[&a, &small]).is_none());
}

fn hinge() -> JointKind {
    JointKind::Hinge {
        axis: Axis::Y,
        limits: [-0.2, 1.6],
    }
}

fn joint(id: &str, kind: JointKind) -> AshlarJoint {
    AshlarJoint {
        id: id.into(),
        kind,
        rest: Transform::IDENTITY,
        position: 0.0,
        target: 0.0,
        speed: 1.5,
        driven: true,
        closes: Vec::new(),
    }
}

fn press(app: &mut App, key: KeyCode) {
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.release(key);
    keys.clear();
    keys.press(key);
}

#[test]
fn the_use_key_toggles_the_nearest_door_in_reach_and_nothing_else() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<ButtonInput<KeyCode>>()
        .add_plugins(doors::plugin);
    let eye = Vec3::new(10.0, 1.65, 5.0);
    app.world_mut()
        .spawn((SliceCamera, GlobalTransform::from_translation(eye)));
    let place = |offset: Vec3| GlobalTransform::from_translation(eye + offset);
    let near = app
        .world_mut()
        .spawn((
            joint("cottage/front-door", hinge()),
            place(Vec3::new(1.5, 0.0, 0.0)),
        ))
        .id();
    let far = app
        .world_mut()
        .spawn((
            joint("cottage/back-door", hinge()),
            place(Vec3::new(0.0, 0.0, 4.0)),
        ))
        .id();
    let mill = app
        .world_mut()
        .spawn((
            joint(
                "mill/sails",
                JointKind::Rotor {
                    axis: Axis::Z,
                    speed: 0.6,
                },
            ),
            place(Vec3::new(0.0, 1.0, 0.0)),
        ))
        .id();
    app.update();
    let reach = app.world().resource::<DoorInReach>().0.clone();
    let reach = reach.expect("the front door is in reach");
    assert_eq!(
        (reach.entity, reach.name.as_str(), reach.opens),
        (near, "front-door", true)
    );

    press(&mut app, KeyCode::KeyE);
    app.update();
    let target =
        |app: &App, entity: Entity| app.world().get::<AshlarJoint>(entity).map(|j| j.target);
    assert_eq!(target(&app, near), Some(1.6), "the open limit");
    assert_eq!(target(&app, far), Some(0.0));
    assert_eq!(target(&app, mill), Some(0.0));
    assert!(
        !app.world()
            .resource::<DoorInReach>()
            .0
            .as_ref()
            .is_some_and(|d| d.opens)
    );

    press(&mut app, KeyCode::KeyE);
    app.update();
    assert_eq!(target(&app, near), Some(0.0), "shut again");
    assert_eq!(target(&app, far), Some(0.0));
    assert_eq!(target(&app, mill), Some(0.0));
}

/// An app with the walker's systems and a clock at 60 Hz.
fn walking() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ))
        .add_message::<AshlarBroken>()
        .add_plugins(colliders::plugin);
    app
}

fn corners(min: Vec3, max: Vec3) -> Vec<Vec3> {
    (0..8)
        .map(|corner| {
            Vec3::new(
                if corner & 1 == 0 { min.x } else { max.x },
                if corner & 2 == 0 { min.y } else { max.y },
                if corner & 4 == 0 { min.z } else { max.z },
            )
        })
        .collect()
}

/// A flat 64 m field at `height` around its root's origin.
fn ground(height: f64) -> PropCollider {
    PropCollider::HeightField {
        origin: DVec3::new(-32.0, height, -32.0),
        cell_size: [1.0, 1.0],
        cols: 65,
        rows: 65,
        heights: vec![0.0; 65 * 65],
    }
}

fn root_colliders() -> AshlarColliders {
    AshlarColliders {
        parts: Arc::from(vec![AshlarCollider {
            instance: "shed".into(),
            element: "walls".into(),
            vertices: corners(Vec3::ZERO, Vec3::ONE),
        }]),
        root: Arc::from(vec![ground(0.5)]),
    }
}

fn shape_points(app: &App) -> Vec<Vec<Vec3>> {
    app.world()
        .resource::<Collisions>()
        .0
        .statics()
        .filter_map(|shape| match shape {
            Shape::Points(points) => Some(points.to_vec()),
            Shape::Round { .. } => None,
        })
        .collect()
}

#[test]
fn colliders_follow_their_roots_in_and_out_of_the_world() {
    let mut app = walking();
    let at = Vec3::new(10.0, 1.0, 20.0);
    let root = app
        .world_mut()
        .spawn((
            Transform::from_translation(at),
            root_colliders(),
            AshlarSpawned,
        ))
        .id();
    app.update();
    let shapes = shape_points(&app);
    assert_eq!(shapes.len(), 1);
    let wanted: Vec<Vec3> = corners(at, at + Vec3::ONE);
    assert!(
        shapes[0]
            .iter()
            .zip(&wanted)
            .all(|(a, b)| a.distance(*b) < 1e-5),
        "{:?}",
        shapes[0]
    );
    let world = &app.world().resource::<Collisions>().0;
    assert_eq!(world.ground_at(10.0, 20.0), Some(1.5));
    assert_eq!(
        world.ground_at(-30.0, 20.0),
        None,
        "the field stands about its root"
    );

    app.world_mut().despawn(root);
    app.update();
    assert_eq!(shape_points(&app), Vec::<Vec<Vec3>>::new());
    assert_eq!(
        app.world().resource::<Collisions>().0.ground_at(10.0, 20.0),
        None
    );

    // A far chunk's root adds nothing.
    app.world_mut().spawn((
        Transform::from_translation(at),
        root_colliders(),
        AshlarSpawned,
        AshlarSpawnBeyond(80.0),
    ));
    app.update();
    assert_eq!(shape_points(&app), Vec::<Vec<Vec3>>::new());
    assert_eq!(
        app.world().resource::<Collisions>().0.ground_at(10.0, 20.0),
        None
    );
}

fn moving_points(app: &App) -> Vec<Vec<Vec3>> {
    app.world()
        .resource::<Collisions>()
        .0
        .moving()
        .filter_map(|shape| match shape {
            Shape::Points(points) => Some(points.to_vec()),
            Shape::Round { .. } => None,
        })
        .collect()
}

#[test]
fn a_door_collider_moves_with_its_joint() {
    let mut app = walking();
    let mut player = Player::at([0.0, 0.0], 0.0);
    player.landing = None;
    app.world_mut().spawn((player, Transform::default()));
    let leaf = corners(Vec3::new(0.0, 0.0, -0.025), Vec3::new(1.0, 2.1, 0.025));
    let colliders = AshlarJointColliders(Arc::from(vec![AshlarCollider {
        instance: "cottage".into(),
        element: "door-leaf".into(),
        vertices: leaf.clone(),
    }]));
    let root = app.world_mut().spawn(Transform::default()).id();
    let door = app
        .world_mut()
        .spawn((
            joint("cottage/front-door", hinge()),
            colliders.clone(),
            Transform::from_xyz(2.0, 0.0, 0.0),
            ChildOf(root),
        ))
        .id();
    app.world_mut().spawn((
        joint("barn/door", hinge()),
        colliders,
        Transform::from_xyz(20.0, 0.0, 0.0),
        ChildOf(root),
    ));
    app.update();
    let shut = moving_points(&app);
    assert_eq!(shut.len(), 1, "only the door within reach of the walker");
    let offset = Vec3::new(2.0, 0.0, 0.0);
    assert!(
        shut[0]
            .iter()
            .zip(&leaf)
            .all(|(a, b)| a.distance(*b + offset) < 1e-5)
    );

    let turn = Quat::from_rotation_y(1.6);
    app.world_mut()
        .get_mut::<Transform>(door)
        .expect("the door")
        .rotation = turn;
    app.update();
    let open = moving_points(&app);
    assert_eq!(open.len(), 1);
    assert!(
        open[0]
            .iter()
            .zip(&leaf)
            .all(|(a, b)| a.distance(offset + turn * *b) < 1e-5),
        "{:?}",
        open[0]
    );
    assert!(
        open[0][1].distance(shut[0][1]) > 1.0,
        "the leaf's free edge swung"
    );
}

#[test]
fn the_walker_waits_for_ground_that_has_not_arrived() {
    let mut app = walking();
    let mut player = Player::at([0.0, 0.0], 0.0);
    player.landing = None;
    player.walker.feet = Vec3::new(0.0, 3.0, 0.0);
    let entity = app.world_mut().spawn((player, Transform::default())).id();
    let feet = |app: &App| {
        app.world()
            .get::<Player>(entity)
            .map(|player| (player.walker.feet, player.walker.grounded))
    };
    for _ in 0..120 {
        app.update();
        assert_eq!(feet(&app), Some((Vec3::new(0.0, 3.0, 0.0), false)));
    }
    app.world_mut().spawn((
        Transform::from_xyz(0.0, 2.0, 0.0),
        AshlarColliders {
            parts: Arc::from(Vec::new()),
            root: Arc::from(vec![ground(0.0)]),
        },
        AshlarSpawned,
    ));
    let mut landed = None;
    for frame in 0..60 {
        app.update();
        if let Some((at, true)) = feet(&app)
            && landed.is_none()
        {
            assert!((at.y - 2.0).abs() < 0.01, "{at}");
            landed = Some(frame);
        }
    }
    assert!(landed.is_some(), "still at {:?}", feet(&app));
    assert_eq!(
        app.world().get::<Transform>(entity).map(|t| t.translation),
        feet(&app).map(|f| f.0),
        "the player's transform is its feet"
    );
}
