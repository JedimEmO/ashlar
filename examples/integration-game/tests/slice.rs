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

/// [`view`] with the film plugin and its lens, the sky and the looks
/// running at noon, `quality` on the app, after one frame.
fn lensed(quality: Option<ashlar_bevy::prelude::SurfaceQuality>) -> (App, Entity) {
    use bevy::extract::sync_world::SyncWorldPlugin;
    use bevy::render::{RenderApp, sync_world::SyncToRenderWorld};
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        SyncWorldPlugin::<RenderApp>::default(),
    ))
    .init_asset::<Image>()
    .init_asset::<Mesh>()
    .init_asset::<AshlarSkyMaterial>()
    .register_required_components::<Camera, Msaa>()
    .register_required_components::<Camera, SyncToRenderWorld>()
    .add_plugins(ashlar_bevy::prelude::AshlarFilmPlugin);
    if let Some(quality) = quality {
        app.insert_resource(quality);
    }
    app.insert_resource(TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs_f64(1.0 / 60.0),
    ))
    .init_resource::<ButtonInput<KeyCode>>()
    .add_plugins((sky::plugin, look::plugin))
    .insert_resource(DayCycle {
        hour: 12.0,
        running: false,
        ..DayCycle::default()
    });
    app.finish();
    app.cleanup();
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
    for _ in 0..2 {
        app.update();
    }
    (app, camera)
}

/// One frame natively and in a browser: the camera asks for `Hdr`, SSAO and
/// its two prepasses, the sky's environment light, the day's bloom and the
/// look's haze, and the sun has the measured cascades: three to 150 m, the
/// first to 6 m. The look puts the lens on before the first frame draws: the
/// temporal resolve with motion vectors and the temporal shadow filter, the
/// depth of field of `soft`, and no FXAA.
#[test]
fn the_view_asks_for_the_desktop_frame() {
    use bevy::{
        anti_alias::{fxaa::Fxaa, taa::TemporalAntiAliasing},
        core_pipeline::prepass::MotionVectorPrepass,
        light::ShadowFilteringMethod,
        post_process::dof::DepthOfField,
    };
    let (lensed, lensed_camera) = lensed(None);
    let entity = lensed.world().entity(lensed_camera);
    let lens = entity
        .get::<ashlar_bevy::film::AshlarLens>()
        .expect("the look's lens");
    assert!(lens.temporal);
    assert_eq!(lens.depth_of_field, Look::soft().lens.lens.depth_of_field);
    assert!(entity.contains::<TemporalAntiAliasing>());
    assert!(entity.contains::<MotionVectorPrepass>());
    assert_eq!(
        entity.get::<ShadowFilteringMethod>(),
        Some(&ShadowFilteringMethod::Temporal)
    );
    assert!(entity.contains::<DepthOfField>(), "soft's depth of field");
    assert!(!entity.contains::<Fxaa>(), "the resolve smooths the edges");
    assert_eq!(entity.get::<Msaa>(), Some(&Msaa::Off));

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

/// The handheld tier keeps FXAA and draws no temporal resolve, depth of
/// field or soft shadow.
#[test]
fn the_handheld_view_keeps_fxaa_and_no_temporal_filter() {
    use bevy::{
        anti_alias::{fxaa::Fxaa, taa::TemporalAntiAliasing},
        post_process::dof::DepthOfField,
    };
    let (mut app, camera) = lensed(Some(ashlar_bevy::prelude::SurfaceQuality::HANDHELD));
    let entity = app.world().entity(camera);
    assert!(entity.contains::<Fxaa>());
    assert!(!entity.contains::<TemporalAntiAliasing>());
    assert!(!entity.contains::<DepthOfField>());
    assert_eq!(
        entity.get::<ashlar_bevy::film::AshlarLens>(),
        Some(&ashlar_bevy::film::AshlarLens::OFF)
    );
    let soft_suns = app
        .world_mut()
        .query_filtered::<(), (
            With<DirectionalLight>,
            With<ashlar_bevy::environment::AshlarSoftShadow>,
        )>()
        .iter(app.world())
        .count();
    assert_eq!(soft_suns, 0, "a hard sun on the handheld tier");
}

#[test]
fn lens_parts_parse_and_mask() {
    use integration_game::LensParts;
    assert_eq!(LensParts::parse("all"), Some(LensParts::ALL));
    assert_eq!(LensParts::parse("none"), Some(LensParts::NONE));
    let some = LensParts::parse("temporal, focus").expect("two parts");
    assert_eq!(
        some,
        LensParts {
            temporal: true,
            focus: true,
            ..LensParts::NONE
        }
    );
    assert_eq!(LensParts::parse("temporal,sharpening"), None);
    for parts in [LensParts::ALL, LensParts::NONE, some] {
        assert_eq!(LensParts::parse(&parts.name()), Some(parts));
    }
    let heavy = Look::heavy();
    let (all, film) = LensParts::ALL.mask(&heavy.lens, heavy.film);
    assert_eq!((all, film), (heavy.lens, heavy.film));
    let (none, film) = LensParts::NONE.mask(&heavy.lens, heavy.film);
    assert_eq!(none.lens, ashlar_bevy::film::AshlarLens::OFF);
    assert_eq!(none.sun_softness, 0.0);
    assert_eq!(none.lamp_radius, None);
    assert_eq!(none.bloom_stretch, 1.0);
    assert_eq!(film.fringe, 0.0);
    assert_eq!(film.grain, heavy.film.grain, "the grain is the look's");
    // Soft shadows go with the resolve.
    let shadows_alone = LensParts {
        shadows: true,
        ..LensParts::NONE
    };
    assert_eq!(
        shadows_alone.mask(&heavy.lens, heavy.film).0.sun_softness,
        0.0
    );
    let (no_film, film) = LensParts::parse("temporal,shadows,focus")
        .expect("three parts")
        .mask(&heavy.lens, heavy.film);
    assert_eq!(no_film.lens, heavy.lens.lens);
    assert_eq!(no_film.sun_softness, heavy.lens.sun_softness);
    assert_eq!(film.fringe, 0.0);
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
        ("paint", Look::paint().tonemapping, Look::paint().film),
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
    assert!(density(plain, 0.0) < density(heavy, 0.0));
    // `heavy` keeps its colour outdoors by day, so it is no hazier than
    // `soft` there; by night and in a storm it is the thicker.
    assert!(density(heavy, 0.0) <= density(soft, 0.0));
    let at_night = |look: &Look| sky::atmosphere_at(23.0, 0.0, look.haze).mist_density;
    assert!(at_night(soft) < at_night(heavy));
    assert!(density(soft, 1.0) < density(heavy, 1.0));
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
    // Counts on consecutive frames in `plain`: the lens's worst of five
    // runs passes; the frame without the lens, the held pairs before the seam
    // was closed, and the old cascades (3, the first to 16 m) fail.
    let sun = flicker_ceiling("sun-patch");
    let beam = flicker_ceiling("beam");
    assert_eq!(judge_flicker(&[10, 88, 57, 21], sun), Ok(88));
    assert_eq!(judge_flicker(&[14, 47, 56, 39], beam), Ok(56));
    assert_eq!(judge_flicker(&[31, 41, 98, 42], beam), Ok(98));
    for (counts, ceiling) in [
        ([459, 464, 414, 406], sun),
        ([822; 4], sun),
        ([2076; 4], sun),
        ([201, 313, 216, 162], beam),
        ([708; 4], beam),
        ([1008; 4], beam),
    ] {
        assert!(
            matches!(judge_flicker(&counts, ceiling), Err(FlickerFault::Over(_))),
            "{counts:?}"
        );
    }
    // At most a quarter of the held check's 822 and 708, as the lens set out
    // to reach.
    assert!(sun <= 205 && beam <= 177, "{sun} {beam}");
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
    assert_eq!(names.len(), 72);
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
        "focus-near",
        "focus-far",
        "exposure-window",
        "exposure-doorway",
        "overcast",
        "rooms-together-night",
    ] {
        assert!(names.iter().any(|n| n == name), "{name}");
    }
    let overcast = integration_game::capture::Shot::named("overcast").expect("overcast");
    assert_eq!(overcast.storm_level, Some(0.5));
    let ghosts: Vec<String> = integration_game::capture::ghost_tour()
        .into_iter()
        .map(|shot| shot.name)
        .collect();
    assert_eq!(
        ghosts,
        [
            "ghost-door",
            "ghost-turn",
            "ghost-motes",
            "station-ghost-bulkhead"
        ]
    );
}

/// The station's two flicker shots have the design's ceiling of their own,
/// 150: the corridor's measured 116 and the viewport's measured 5 pass it,
/// and a pair one over it fails, as the settlement's do.
#[test]
fn the_station_s_flicker_shots_have_their_own_ceilings() {
    use integration_game::capture::{
        FLICKER_CEILING, FlickerFault, flicker_ceiling, judge_flicker, station_tour,
    };
    for (name, pairs, ceiling) in [
        ("station-corridor", [15, 84, 116, 39], 150),
        ("station-viewport", [0, 3, 5, 4], 150),
    ] {
        assert!(
            station_tour().iter().any(|shot| shot.name == name),
            "{name} is a station shot"
        );
        assert_eq!(flicker_ceiling(name), ceiling, "{name}");
        let measured = pairs.into_iter().max().unwrap_or(0);
        assert_eq!(judge_flicker(&pairs, ceiling), Ok(measured));
        assert!(matches!(
            judge_flicker(&[15, ceiling + 1, 40, 9], ceiling),
            Err(FlickerFault::Over(_))
        ));
    }
    // The settlement's default is its own, not the station's.
    assert_eq!(flicker_ceiling("stone-kitchen"), FLICKER_CEILING);
    assert_eq!(FLICKER_CEILING, 123);
}

/// The station's ghost shot is the hab's east bulkhead sliding open, seen
/// from where `station-bulkhead` stands with the doors shut, under the
/// cottage door's ceiling; a run takes only its own place's ghost shots.
#[test]
fn the_station_s_ghost_shot_is_its_bulkhead_and_only_the_station_takes_it() {
    use integration_game::{
        capture::{
            STATION_GHOST_BULKHEAD, Shot, ghost_ceiling, ghost_tour, ghost_tour_in, in_place,
            station_tour,
        },
        place::Place,
    };
    let station: Vec<Shot> = ghost_tour_in(Place::Station);
    assert_eq!(station.len(), 1);
    let ghost = &station[0];
    assert_eq!(ghost.name, STATION_GHOST_BULKHEAD);
    assert_eq!(ghost_ceiling(&ghost.name), ghost_ceiling("ghost-door"));
    let bulkhead = station_tour()
        .into_iter()
        .find(|shot| shot.name == "station-bulkhead")
        .expect("the bulkhead still");
    assert_eq!(
        (ghost.at, ghost.yaw, ghost.height),
        (bulkhead.at, bulkhead.yaw, bulkhead.height)
    );
    assert_eq!(ghost.doors, Some(integration_game::capture::Doors::Shut));
    assert_eq!(ghost.look.as_deref(), Some("soft"));
    let settlement: Vec<String> = ghost_tour_in(Place::Settlement)
        .into_iter()
        .map(|shot| shot.name)
        .collect();
    assert_eq!(settlement, ["ghost-door", "ghost-turn", "ghost-motes"]);
    let every: Vec<(Shot, std::path::PathBuf)> = ghost_tour()
        .into_iter()
        .chain(Shot::named("station-cabin"))
        .map(|shot| {
            let path = format!("{}.png", shot.name).into();
            (shot, path)
        })
        .collect();
    let names = |place| -> Vec<String> {
        in_place(every.clone(), place)
            .into_iter()
            .map(|(shot, _)| shot.name)
            .collect()
    };
    assert_eq!(
        names(Place::Station),
        [STATION_GHOST_BULKHEAD, "station-cabin"],
        "the station drops the settlement's ghosts and keeps every still"
    );
    assert_eq!(
        names(Place::Settlement),
        ["ghost-door", "ghost-turn", "ghost-motes", "station-cabin"]
    );
}

/// A door ghost opens the leaf nearest its doorway and every other leaf of
/// its building that closes the same doorways near it: both of a bulkhead,
/// not a hatch beside it, nor the far bulkhead of another doorway with the
/// same portal index, nor a neighbouring building's leaf whose portal has
/// the same index, and a lone hinge alone.
#[test]
fn a_door_ghost_opens_every_leaf_of_its_doorway() {
    use integration_game::capture::{HAB_BULKHEAD, door_leaves_of};
    let slider = || JointKind::Slider {
        axis: Axis::X,
        range: [0.0, 0.85],
    };
    let leaf = |id: &str, closes: Vec<usize>| AshlarJoint {
        closes,
        ..joint(id, slider())
    };
    let (a, b, hatch, far) = (
        leaf("door-bulkhead-east/leaf-a", vec![3]),
        leaf("door-bulkhead-east/leaf-b", vec![3]),
        leaf("door-stores-door/leaf", vec![5]),
        leaf("door-bulkhead-east/leaf-a", vec![3]),
    );
    let fixed = joint(
        "light",
        JointKind::Rotor {
            axis: Axis::Y,
            speed: 1.0,
        },
    );
    let neighbour = leaf("door-hatch/leaf", vec![3]);
    let joints = [
        (Vec3::new(10.8, 1.0, 1.2), 0, &hatch),
        (Vec3::new(14.0, 1.1, 0.41), 0, &b),
        (Vec3::new(28.0, 1.1, -0.41), 0, &far),
        (Vec3::new(14.0, 1.1, -0.41), 0, &a),
        (Vec3::new(14.0, 2.6, 0.0), 0, &fixed),
        (Vec3::new(14.6, 1.1, 1.2), 1, &neighbour),
    ];
    let mut found = door_leaves_of(&joints, HAB_BULKHEAD);
    found.sort_unstable();
    assert_eq!(found, [1, 3]);
    let lone = joint("cottage/door", hinge());
    assert_eq!(
        door_leaves_of(&[(Vec3::ZERO, 0, &lone), (Vec3::X, 0, &lone)], [0.0, 0.0]),
        [0],
        "a joint that closes no doorway brings no other"
    );
    assert_eq!(
        door_leaves_of(&[(Vec3::ZERO, 0, &fixed)], [0.0, 0.0]),
        Vec::<usize>::new(),
        "a rotor is no door"
    );
}

/// The power-off shot throws the breaker and cuts the works and the hab;
/// every other station shot has the power on and the breaker closed. A
/// recipe shot puts a door back where it spawned and leaves a locker's
/// hinge; a shot with its doors set leaves a door to the hold.
#[test]
fn a_station_shot_sets_the_power_and_the_recipe_s_doors() {
    use integration_game::{
        capture::{BREAKER, POWER_OFF_SHOTS, Shot, is_breaker, station_joint_at, station_power},
        lights::StationPower,
    };
    assert_eq!(POWER_OFF_SHOTS, ["station-power-off"]);
    let off = Shot::named("station-power-off").expect("the power-off still");
    let cabin = Shot::named("station-cabin").expect("the cabin still");
    let airlock = Shot::named("station-airlock").expect("the airlock still");
    assert_eq!(
        station_power(&off.name),
        StationPower {
            works: false,
            hab: false
        }
    );
    assert_eq!(station_power(&cabin.name), StationPower::default());
    assert!(is_breaker(BREAKER) && is_breaker("station-works/breaker-works/breaker"));
    assert!(!is_breaker("breaker-works/lid") && !is_breaker("my-breaker-works/breaker"));
    let breaker = joint(
        BREAKER,
        JointKind::Hinge {
            axis: Axis::X,
            limits: [0.0, 1.2],
        },
    );
    assert_eq!(station_joint_at(&off, &breaker, None), Some(1.2));
    assert_eq!(station_joint_at(&cabin, &breaker, Some(1.2)), Some(0.0));
    let door = AshlarJoint {
        position: 0.85,
        closes: vec![2],
        ..joint(
            "door-airlock-outer/leaf-a",
            JointKind::Slider {
                axis: Axis::X,
                range: [0.0, 0.85],
            },
        )
    };
    assert_eq!(
        airlock.doors, None,
        "the airlock still takes the recipe's doors"
    );
    assert_eq!(station_joint_at(&airlock, &door, Some(0.0)), Some(0.0));
    assert_eq!(
        station_joint_at(&cabin, &door, Some(0.0)),
        None,
        "held open by its shot"
    );
    let locker = joint("cabin-1/locker/door-l", hinge());
    assert_eq!(station_joint_at(&airlock, &locker, Some(0.0)), None);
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

/// A four-byte image `width` × `height`, every pixel `grey`.
fn flat(width: u32, height: u32, grey: u8) -> Image {
    use bevy::{
        asset::RenderAssetUsages,
        render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    };
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        [grey, grey, grey, 255].repeat((width * height) as usize),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

/// Paint the box `[left, top, right, bottom)` of `image` `grey`.
fn paint(image: &mut Image, [left, top, right, bottom]: [u32; 4], grey: u8) {
    let width = image.width();
    let data = image.data.as_mut().expect("pixels");
    for y in top..bottom {
        for x in left..right {
            let at = ((y * width + x) * 4) as usize;
            data[at..at + 3].copy_from_slice(&[grey; 3]);
        }
    }
}

/// The seam the frame pass found lit three blobs in a line down the far
/// wall: in the `beam` and `sun-patch` stills at 1280 × 800, 84, 189 and 252
/// changed pixels at (235..250, 466..481), (139..158, 561..586) and (30..53,
/// 703..735) for `beam`, and 80, 171 and 197 at (235..248, 308..323),
/// (159..174, 401..423) and (85..101, 527..554) for `sun-patch`. The shade
/// boxes hold every blob, and none of the window glass to their left or the
/// sun patch on the floor, which may change.
#[test]
fn the_shade_boxes_catch_todays_seam() {
    use integration_game::capture::{flicker, shade_boxes, shade_count};
    for (shot, blobs, window, patch) in [
        (
            "beam",
            [
                [235, 466, 250, 481],
                [139, 561, 158, 586],
                [30, 703, 53, 735],
            ],
            [0, 220, 100, 540],
            [380, 760, 600, 800],
        ),
        (
            "sun-patch",
            [
                [235, 308, 248, 323],
                [159, 401, 174, 423],
                [85, 527, 101, 554],
            ],
            [0, 100, 105, 380],
            [370, 575, 700, 720],
        ),
    ] {
        let boxes = shade_boxes(shot);
        assert!(!boxes.is_empty(), "{shot} has shade boxes");
        let before = flat(1280, 800, 40);
        let mut after = flat(1280, 800, 40);
        let mut wanted = 0;
        for blob in blobs {
            paint(&mut after, blob, 200);
            wanted += ((blob[2] - blob[0]) * (blob[3] - blob[1])) as usize;
        }
        let (all, difference) = flicker(&before, &after).expect("one size");
        assert_eq!(all, wanted);
        assert_eq!(shade_count(&difference, boxes), wanted, "{shot}");
        // The glass and the sun patch change and are not shade.
        let mut lit = flat(1280, 800, 40);
        paint(&mut lit, window, 200);
        paint(&mut lit, patch, 200);
        let (changed, difference) = flicker(&before, &lit).expect("one size");
        assert!(changed > 10_000);
        assert_eq!(
            shade_count(&difference, boxes),
            0,
            "{shot}: window or patch in a box"
        );
    }
}

/// A moving frame that trails against the same state held counts the trail;
/// a held frame against itself counts nothing, and a change under the ghost
/// threshold is not a trail.
#[test]
fn the_ghost_check_counts_a_trail_and_not_a_held_frame() {
    use integration_game::capture::{GHOST_THRESHOLD, ghost, ghost_ceiling};
    let mut held = flat(64, 48, 30);
    paint(&mut held, [20, 10, 30, 40], 220);
    let mut moving = held.clone();
    // A trail three pixels wide beside the edge, and a faint shimmer.
    paint(&mut moving, [30, 10, 33, 40], 160);
    let faint = u8::try_from(GHOST_THRESHOLD / 3 - 1).expect("a grey");
    paint(&mut moving, [0, 0, 10, 10], 30 + faint);
    let (count, _) = ghost(&moving, &held).expect("one size");
    assert_eq!(count, 3 * 30);
    assert_eq!(ghost(&held, &held).expect("one size").0, 0);
    assert!(ghost(&held, &flat(32, 48, 0)).is_none());
    for name in ["ghost-door", "ghost-turn", "ghost-motes"] {
        assert!(ghost_ceiling(name) < usize::MAX, "{name} has a ceiling");
    }
}

/// `--compare` counts a pixel whose colour differs at all, one level of one
/// channel among them, which the flicker threshold would let through; and a
/// still that only one of the two runs wrote, whichever run it was.
#[test]
fn the_compare_counts_every_changed_pixel_and_every_missing_still() {
    use integration_game::capture::{REPEAT_CEILING, Repeat, changed, compare_dirs, flicker};
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("compare-exact");
    let _ = std::fs::remove_dir_all(&root);
    let (a, b) = (root.join("a"), root.join("b"));
    for dir in [&a, &b] {
        std::fs::create_dir_all(dir).expect("a directory");
    }
    let save = |image: &Image, path: std::path::PathBuf| {
        image
            .clone()
            .try_into_dynamic()
            .expect("an RGBA image")
            .to_rgb8()
            .save(path)
            .expect("written");
    };
    let still = flat(16, 8, 100);
    let mut nudged = still.clone();
    // One level of red in one pixel, and nine of every channel in another:
    // under the flicker threshold of 30 summed, both.
    nudged.data.as_mut().expect("pixels")[4 * 5] += 1;
    paint(&mut nudged, [9, 3, 10, 4], 109);
    assert_eq!(flicker(&still, &nudged).expect("one size").0, 0);
    assert_eq!(changed(&still, &nudged), Some(2));
    assert_eq!(changed(&still, &still), Some(0));
    save(&still, a.join("same.png"));
    save(&still, b.join("same.png"));
    save(&still, a.join("nudged.png"));
    save(&nudged, b.join("nudged.png"));
    save(&still, a.join("only-a.png"));
    save(&still, b.join("only-b.png"));
    let found = compare_dirs(&a, &b).expect("both read");
    let _ = std::fs::remove_dir_all(&root);
    let nudged = Repeat {
        pixels: 2,
        most: 27,
    };
    assert_eq!(
        found,
        vec![
            ("nudged.png".to_owned(), Some(nudged)),
            ("only-a.png".to_owned(), None),
            ("only-b.png".to_owned(), None),
            ("same.png".to_owned(), Some(Repeat { pixels: 0, most: 0 })),
        ]
    );
    // Nine levels a channel is over the ceiling's most, whatever the count.
    assert!(!nudged.within(REPEAT_CEILING));
    assert!(
        Repeat {
            pixels: REPEAT_CEILING.pixels,
            most: REPEAT_CEILING.most
        }
        .within(REPEAT_CEILING)
    );
    assert!(
        !Repeat {
            pixels: REPEAT_CEILING.pixels + 1,
            most: 1
        }
        .within(REPEAT_CEILING)
    );
}

/// The frame a shot is ready on, the capture moves the virtual clock on to
/// the next turn of its wrap period, where the shaders' wrapped time is 0.
/// On the frame after, it moves `FrameCount` forward to the next whole
/// `FRAME_PHASE` and throws the temporal resolve's history away, once: every
/// frame-driven pattern and every swaying tree then runs the same sequence
/// before every still. The count never goes back, because Bevy's mesh
/// preprocessing takes a piece's previous transform only on the frame whose
/// count it was written at.
#[test]
fn the_capture_rewinds_the_frame_count_when_a_shot_is_ready() {
    use bevy::{anti_alias::taa::TemporalAntiAliasing, diagnostic::FrameCount};
    use integration_game::{capture, hud::Loading};
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<DayCycle>()
        .init_resource::<Weather>()
        .add_plugins(capture::plugin(vec![(
            capture::Shot::spawn(),
            "unused.png".into(),
        )]));
    app.world()
        .resource::<capture::PipelinesReady>()
        .0
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let player = app.world_mut().spawn(Player::at([0.0, 0.0], 0.0)).id();
    let camera = app
        .world_mut()
        .spawn((SliceCamera, TemporalAntiAliasing { reset: false }))
        .id();
    app.insert_resource(Loading::default());
    for _ in 0..5 {
        app.update();
    }
    let count = |app: &App| app.world().resource::<FrameCount>().0;
    assert_eq!(count(&app), 5, "nothing rewinds before the shot is ready");
    // Placed: the player lands and the world is in.
    {
        let mut placed = app
            .world_mut()
            .get_mut::<Player>(player)
            .expect("the player");
        placed.landing = None;
        placed.walker.grounded = true;
    }
    app.world_mut().resource_mut::<Loading>().ready = true;
    let before = app.world().resource::<Time<Virtual>>().elapsed();
    app.update();
    assert_eq!(count(&app), 6, "the ready frame moves the clock only");
    let time = app.world().resource::<Time<Virtual>>();
    assert_eq!(
        time.elapsed_wrapped(),
        std::time::Duration::ZERO,
        "the shaders' time is at a whole turn"
    );
    assert!(time.elapsed() > before, "forward, not back");
    let rewound_at = time.elapsed();
    let reset = |app: &App| {
        app.world()
            .get::<TemporalAntiAliasing>(camera)
            .expect("the resolve")
            .reset
    };
    assert!(!reset(&app), "the history is kept until the frame after");
    app.update();
    assert_eq!(
        count(&app),
        capture::FRAME_PHASE,
        "the frame after moves the count on to a whole phase, not back to 0"
    );
    assert!(
        app.world().resource::<Time<Virtual>>().elapsed_wrapped()
            < std::time::Duration::from_secs(1),
        "the first frame drawn after the turn"
    );
    assert!(reset(&app), "and throws the history away");
    app.world_mut()
        .get_mut::<TemporalAntiAliasing>(camera)
        .expect("the resolve")
        .reset = false;
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(count(&app), capture::FRAME_PHASE + 10, "once");
    assert_eq!(capture::next_phase(0), capture::FRAME_PHASE);
    assert_eq!(
        capture::next_phase(capture::FRAME_PHASE),
        2 * capture::FRAME_PHASE,
        "never the count itself"
    );
    assert_eq!(capture::next_phase(capture::FRAME_PHASE + 7) % 64, 0);
    assert!(
        app.world()
            .resource::<Time<Virtual>>()
            .elapsed()
            .saturating_sub(rewound_at)
            < std::time::Duration::from_secs(60),
        "the clock is moved on once"
    );
    assert!(
        !app.world()
            .get::<TemporalAntiAliasing>(camera)
            .expect("the resolve")
            .reset
    );
}

/// A scattered tree has no entity and no `AshlarColliders`: its trunk comes
/// into the collision world from `ScatterIndex`. The walker runs straight at
/// one and never gets inside it; with the tree's id in `ScatterHidden`, as a
/// felled tree's is, the same run goes through where it stood.
#[test]
fn the_walker_is_stopped_by_a_scattered_trunk_and_not_by_a_hidden_one() {
    use ashlar_bevy::{
        ashlar::scatter::{
            ScatterCollider, ScatterFile, ScatterFileLayer, ScatterFileStratum, ScatterInstance,
        },
        scatter::{ScatterHidden, ScatterIndex},
    };
    use integration_game::colliders::ScatterTrunks;

    let file = ScatterFile {
        coords: [0, 0],
        chunk_size: 64.0,
        strata: vec![ScatterFileStratum {
            id: "trees".into(),
            footprint: 0.5,
        }],
        layers: vec![ScatterFileLayer {
            stratum: 0,
            id: "oak".into(),
            species: "oak".into(),
            scale_range: [1.0, 1.0],
            points: vec![ScatterInstance {
                position: [0.25, 0.5, -6.25],
                scale: 1.0,
                ..ScatterInstance::default()
            }],
        }],
    };
    let id = file.id(0, 0).expect("the oak");
    let trunk = ScatterCollider::Cylinder {
        base: DVec3::ZERO,
        radius: 0.3,
        height: 4.0,
    };
    let axis = Vec2::new(0.25, -6.25);
    // The nearest the walker's axis comes to the trunk's over a four second run.
    let nearest = |felled: bool| -> (f32, f32) {
        let mut app = walking();
        app.init_resource::<ButtonInput<KeyCode>>();
        let mut index = ScatterIndex::default();
        index.plant(&file, &[("oak".to_owned(), trunk)].into());
        let mut hidden = ScatterHidden::default();
        if felled {
            hidden.0.insert(id);
        }
        app.insert_resource(index).insert_resource(hidden);
        app.world_mut().spawn((
            Transform::default(),
            AshlarColliders {
                parts: Arc::from(Vec::new()),
                root: Arc::from(vec![ground(0.5)]),
            },
            AshlarSpawned,
        ));
        let player = app
            .world_mut()
            .spawn((Player::at([0.25, 0.0], 0.0), Transform::default()))
            .id();
        for _ in 0..30 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<ScatterTrunks>().len(),
            usize::from(!felled)
        );
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        let mut least = f32::INFINITY;
        for _ in 0..240 {
            app.update();
            let feet = app
                .world()
                .get::<Player>(player)
                .expect("the player")
                .walker
                .feet;
            least = least.min(Vec2::new(feet.x, feet.z).distance(axis));
        }
        let radius = app
            .world()
            .get::<Player>(player)
            .expect("the player")
            .settings
            .radius;
        (least, radius)
    };
    let (stopped, radius) = nearest(false);
    assert!(
        stopped > 0.3 + radius - 0.02 && stopped < 0.3 + radius + 0.25,
        "the walker came {stopped} m from the trunk's axis"
    );
    let (through, _) = nearest(true);
    assert!(
        through < 0.1,
        "a felled tree's place is {through} m off the run"
    );
}
