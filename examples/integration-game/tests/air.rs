//! The air, headless under `MinimalPlugins` over made-up rooms and
//! placements: which effects a building has and where, which roots they hang
//! under, what each look and hour and storm makes of them, which lights
//! scatter in the haze, and what the fires' flicker counts time by.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a few rooms, in metres"
)]
use std::collections::{HashMap, HashSet};

use ashlar_bevy::{
    ashlar::{CookedInstance, Portal, Pose, Room, glam::DVec3},
    prelude::{
        AshlarClock, AshlarClockPlugin, AshlarEmitter, AshlarHaze, AshlarHazeBox,
        AshlarParticleWind, AshlarSpaces, AshlarSpawnBeyond, AshlarWind,
    },
};
use bevy::{
    light::VolumetricLight, prelude::*, time::TimeUpdateStrategy, transform::TransformPlugin,
};
use integration_game::{
    SliceCamera,
    air::{
        self, AirEffect, Effect, EffectKind, FIREPLACE_EMBERS, HEARTH_EMBERS, KeepSmoke,
        POT_HEIGHT, effects, emitter, haze_for,
    },
    fixtures::{FIREPLACE_FIRE, HEARTH_TIP, fixtures},
    landmarks::KEEP_CHIMNEY,
    lights::{self, FixtureKind, RoomFurniture, RoomLight, RoomSight, flicker, night},
    look::{Look, Looks},
    sky::{self, DayCycle, PARTICLE_WIND, Weather, particle_wind_at},
};

/// A placement of the household catalogue's `item` in `room`, at `at`,
/// turned `yaw` about `+Y`.
fn placed(room: &str, item: &str, at: [f64; 3], yaw: f64) -> CookedInstance {
    CookedInstance {
        id: format!("house:furniture:{room}-{item}-0"),
        part: format!("house:{room}-{item}-0"),
        pose: Pose::at(at).rotated(ashlar_bevy::ashlar::glam::DQuat::from_rotation_y(yaw)),
        storey: None,
        palette: 0,
        replaces: Vec::new(),
        shadow: false,
    }
}

/// A placement with its own id and part, as a showcase building names them.
fn named(id: &str, part: &str, at: [f64; 3], yaw: f64) -> CookedInstance {
    CookedInstance {
        id: id.into(),
        part: part.into(),
        ..placed("x", "x", at, yaw)
    }
}

/// A window in the wall `z = z`, from `x0` to `x1`, its sill at `sill`.
fn window_z(id: &str, z: f64, [x0, x1]: [f64; 2], sill: f64) -> Portal {
    Portal {
        id: id.into(),
        instance: "wall".into(),
        element: "w".into(),
        corners: [
            DVec3::new(x0, sill, z),
            DVec3::new(x1, sill, z),
            DVec3::new(x1, sill + 1.2, z),
            DVec3::new(x0, sill + 1.2, z),
        ],
        normal: DVec3::Z,
        storey: Some(0),
    }
}

/// Two rooms side by side, `lit` (x 0..4) with a window in its `z = 0`
/// wall and `dark` (x 4.2..8.2) with none, both 4 m deep and 2.6 m high.
fn two_rooms() -> AshlarSpaces {
    AshlarSpaces {
        rooms: vec![
            Room::new("lit", [4.0, 2.6, 4.0]),
            Room::new("dark", [4.0, 2.6, 4.0]).placed(Pose::at([4.2, 0.0, 0.0])),
        ],
        portals: vec![window_z("w", -0.15, [1.5, 2.5], 0.9)],
    }
}

/// In `lit`: a hearth against its back wall facing `-Z`, a range facing
/// `+X`, a candle; in `dark`: a candle; and on the roof a stack and a pot.
fn furniture() -> Vec<CookedInstance> {
    vec![
        placed("lit", "hearth", [2.0, 0.0, 3.4], std::f64::consts::PI),
        placed("lit", "range", [0.6, 0.0, 2.0], std::f64::consts::FRAC_PI_2),
        placed("lit", "candle-on-chest", [3.0, 0.5, 1.0], 0.0),
        placed("dark", "candle-on-chest", [6.0, 0.5, 2.0], 0.0),
        named("house:chimney-0", "house:chimney-0", [2.0, 4.0, 3.6], 0.0),
        named("chimney_pot_a", "cottage:chimney-pot", [7.0, 3.5, 2.0], 0.0),
    ]
}

fn count(found: &[Effect], kind: EffectKind) -> usize {
    found.iter().filter(|effect| effect.kind == kind).count()
}

#[test]
fn effects_finds_every_fire_candle_chimney_and_windowed_room() {
    let spaces = two_rooms();
    let found = effects(&furniture(), &spaces);
    for (kind, wanted) in [
        (EffectKind::HearthFlame, 1),
        (EffectKind::HearthEmbers, 1),
        (EffectKind::RangeFlame, 1),
        (EffectKind::CandleFlame, 2),
        (EffectKind::ChimneySmoke, 2),
        (EffectKind::Motes, 1),
    ] {
        assert_eq!(count(&found, kind), wanted, "{kind:?} in {found:#?}");
    }
    // The hearth's flame stands on its embers, turned with it.
    let hearth = found
        .iter()
        .find(|e| e.kind == EffectKind::HearthFlame)
        .expect("a flame");
    let embers = Vec3::new(
        2.0 - HEARTH_EMBERS[0],
        HEARTH_EMBERS[1],
        3.4 - HEARTH_EMBERS[2],
    );
    assert!(hearth.at.distance(embers) < 1e-4, "{:?}", hearth.at);
    assert_eq!(hearth.room, Some(0));
    // The stack smokes from its origin, the pot from half a metre over it.
    let smoke: Vec<Vec3> = found
        .iter()
        .filter(|e| e.kind == EffectKind::ChimneySmoke)
        .map(|e| e.at)
        .collect();
    assert!(
        smoke
            .iter()
            .any(|at| at.distance(Vec3::new(2.0, 4.0, 3.6)) < 1e-4)
    );
    assert!(
        smoke
            .iter()
            .any(|at| at.distance(Vec3::new(7.0, 3.5 + POT_HEIGHT, 2.0)) < 1e-4),
        "{smoke:?}"
    );
    assert!(
        found
            .iter()
            .filter(|e| e.kind == EffectKind::ChimneySmoke)
            .all(|e| e.room.is_none())
    );
    // Motes fill the windowed room only, 0.2 m in from its walls.
    let motes = found
        .iter()
        .find(|e| e.kind == EffectKind::Motes)
        .expect("motes");
    assert_eq!(motes.room, Some(0));
    assert!(
        motes.at.distance(Vec3::new(2.0, 1.3, 2.0)) < 1e-4,
        "{:?}",
        motes.at
    );
    assert!(motes.extent.distance(Vec3::new(3.6, 2.2, 3.6)) < 1e-4);
    // Every seed comes from a name, so none is shared and none depends on order.
    let seeds: HashSet<u32> = found.iter().map(|e| e.seed).collect();
    assert_eq!(seeds.len(), found.len());
    let mut reversed = furniture();
    reversed.reverse();
    let again: HashSet<u32> = effects(&reversed, &spaces).iter().map(|e| e.seed).collect();
    assert_eq!(seeds, again);
    // A placement in no room makes no fire.
    let outside = vec![placed("lit", "hearth", [20.0, 0.0, 20.0], 0.0)];
    assert!(
        effects(&outside, &spaces)
            .iter()
            .all(|e| e.kind == EffectKind::Motes)
    );
}

#[test]
fn a_fireplace_is_a_hearth_with_its_fire_in_the_firebox() {
    let spaces = AshlarSpaces {
        rooms: vec![Room::new("parlour", [4.0, 2.8, 5.0])],
        portals: Vec::new(),
    };
    // As the timber cottage's parlour hearth stands: turned a quarter, its
    // 0.56 m breast against the `x = 4` wall, so its opening faces `-X`
    // into the room and its firebox runs back toward the wall.
    let yaw = std::f64::consts::FRAC_PI_2;
    let origin = [3.44, 0.0, 2.5];
    let fireplace = named("parlour_hearth", "cottage:parlour-hearth", origin, yaw);
    let lights = fixtures(std::slice::from_ref(&fireplace), &spaces);
    let fire = lights
        .iter()
        .find(|f| f.kind == FixtureKind::Hearth)
        .expect("the fireplace is a hearth");
    let turn = Quat::from_rotation_y(yaw as f32);
    let wanted = Vec3::new(3.44, 0.0, 2.5) + turn * Vec3::from_array(FIREPLACE_FIRE);
    assert!(
        fire.at.distance(wanted) < 1e-4,
        "{:?} against {wanted:?}",
        fire.at
    );
    // Its light points out of the opening, `-Z` turned, tipped down.
    let out = turn * Vec3::NEG_Z;
    assert!(
        fire.aim.dot(out) > HEARTH_TIP.cos() - 1e-3,
        "{:?}",
        fire.aim
    );
    assert!(fire.aim.y < 0.0);
    // The fire stands back in the firebox, behind the opening, and still
    // inside the room.
    assert!(fire.at.x > 3.44 && fire.at.x < 4.0, "{:?}", fire.at);
    // And its flame sits on the ember bed.
    let flame = effects(&[fireplace], &spaces)
        .into_iter()
        .find(|e| e.kind == EffectKind::HearthFlame)
        .expect("a flame");
    let bed = Vec3::new(3.44, 0.0, 2.5) + turn * Vec3::from_array(FIREPLACE_EMBERS);
    assert!(flame.at.distance(bed) < 1e-4, "{:?}", flame.at);
    // A household hearth's name does not make it a fireplace.
    let household = placed("parlour", "hearth", [2.0, 0.0, 4.5], 0.0);
    let found = fixtures(&[household], &spaces);
    assert_eq!(
        found
            .iter()
            .filter(|f| f.kind == FixtureKind::Hearth)
            .count(),
        1
    );
}

/// An app with the air, a clock at 60 Hz, the day stopped at `hour`, and
/// the weather settled.
fn airing(hour: f32, storm: bool) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ))
        .insert_resource(DayCycle {
            hour,
            running: false,
            ..DayCycle::default()
        })
        .insert_resource(Weather::settled(storm))
        .insert_resource(Looks::default())
        .add_plugins(air::plugin);
    app
}

fn run(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

/// Every effect hung, by its root, as kinds.
fn hung(app: &mut App) -> HashMap<Option<Entity>, Vec<EffectKind>> {
    let mut by_root: HashMap<Option<Entity>, Vec<EffectKind>> = HashMap::new();
    for effect in app.world_mut().query::<&AirEffect>().iter(app.world()) {
        by_root
            .entry(effect.root)
            .or_default()
            .push(effect.effect.kind);
    }
    by_root
}

#[test]
fn smoke_hangs_under_far_roots_and_fires_only_under_near_ones() {
    let mut app = airing(12.0, false);
    let near = app
        .world_mut()
        .spawn((
            Transform::default(),
            two_rooms(),
            RoomFurniture(furniture()),
        ))
        .id();
    let far = app
        .world_mut()
        .spawn((
            Transform::from_xyz(100.0, 0.0, 0.0),
            two_rooms(),
            RoomFurniture(furniture()),
            AshlarSpawnBeyond(80.0),
        ))
        .id();
    run(&mut app, 3);
    let by_root = hung(&mut app);
    let kinds = |root: Entity| -> Vec<EffectKind> {
        let mut kinds = by_root.get(&Some(root)).cloned().unwrap_or_default();
        kinds.sort_by_key(|kind| format!("{kind:?}"));
        kinds
    };
    assert_eq!(
        kinds(far),
        [EffectKind::ChimneySmoke, EffectKind::ChimneySmoke],
        "a far root smokes and burns nothing"
    );
    let near_kinds = kinds(near);
    assert_eq!(near_kinds.len(), 7, "{near_kinds:?}");
    assert!(
        !near_kinds.contains(&EffectKind::Motes),
        "motes wait for a camera inside"
    );
    // Each hangs under its own root.
    for (entity, effect) in app
        .world_mut()
        .query::<(Entity, &AirEffect)>()
        .iter(app.world())
    {
        let parent = app.world().get::<ChildOf>(entity).map(ChildOf::parent);
        assert_eq!(parent, effect.root, "{:?}", effect.effect.kind);
    }
    // With the air off, every one goes.
    app.insert_resource(air::AirOn(false));
    run(&mut app, 2);
    assert!(hung(&mut app).is_empty());
}

#[test]
fn the_keep_smokes_from_its_landmark() {
    let mut app = airing(15.0, false);
    run(&mut app, 3);
    let smoke: Vec<(Vec3, EffectKind, Option<Entity>)> = app
        .world_mut()
        .query_filtered::<(&GlobalTransform, &AirEffect), With<KeepSmoke>>()
        .iter(app.world())
        .map(|(at, effect)| (at.translation(), effect.effect.kind, effect.root))
        .collect();
    let [(at, kind, root)] = smoke.as_slice() else {
        panic!("one plume over the keep: {smoke:?}");
    };
    assert_eq!(*kind, EffectKind::ChimneySmoke);
    assert_eq!(*root, None, "placed by hand, under no root");
    assert!(at.distance(Vec3::from_array(KEEP_CHIMNEY)) < 1e-4, "{at:?}");
}

/// A hearth, a range, a candle and a chimney, as `effects` would make them.
fn fires() -> Vec<Effect> {
    effects(&furniture(), &two_rooms())
        .into_iter()
        .filter(|e| e.kind != EffectKind::Motes)
        .collect()
}

#[test]
fn plain_has_no_haze_and_no_motes_and_every_look_has_the_same_fires() {
    let looks = Looks::default();
    let plain = Look::plain();
    for night in [0.0, 1.0] {
        for storm in [0.0, 1.0] {
            for indoors in [0.0, 1.0] {
                assert!(haze_for(&plain.air, night, storm, indoors).is_off());
            }
            // A house has haze in `soft` and `heavy`; the street has none in
            // any look, or the sunlit air would veil the village.
            for look in &looks.all[1..] {
                assert!(
                    !haze_for(&look.air, night, storm, 1.0).is_off(),
                    "{}",
                    look.name
                );
                assert!(
                    haze_for(&look.air, night, storm, 0.0).is_off(),
                    "{}",
                    look.name
                );
            }
        }
    }
    assert!(plain.air.motes <= 0.0);
    let motes = effects(&furniture(), &two_rooms())
        .into_iter()
        .find(|e| e.kind == EffectKind::Motes)
        .expect("motes");
    assert!(emitter(&motes, &plain.air, 0.0, 0.0).effect.rate <= 0.0);
    assert!(emitter(&motes, &Look::soft().air, 0.0, 0.0).effect.rate > 0.0);
    // The world's fires and smoke are the same in every look.
    for effect in fires() {
        for (night, storm) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
            let made: Vec<AshlarEmitter> = looks
                .all
                .iter()
                .map(|look| emitter(&effect, &look.air, night, storm))
                .collect();
            assert!(
                made.windows(2).all(|pair| pair[0] == pair[1]),
                "{:?}",
                effect.kind
            );
            assert!(made[0].effect.validate().is_ok(), "{:?}", effect.kind);
        }
    }
}

/// The camera's haze and its box after a few frames, in `look`, at `hour`,
/// dry or in a storm, with the camera `away` metres along `+X` from the
/// middle of a house of [`two_rooms`] that stands at (10, 1, 20) turned a
/// quarter turn, and `within` saying the camera is in it.
fn haze_on_camera(
    look: &str,
    hour: f32,
    storm: bool,
    away: f32,
    within: bool,
) -> (Option<AshlarHaze>, Option<AshlarHazeBox>) {
    let mut app = airing(hour, storm);
    assert!(app.world_mut().resource_mut::<Looks>().select(look));
    let house = Transform::from_xyz(10.0, 1.0, 20.0)
        .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
    let root = app
        .world_mut()
        .spawn((two_rooms(), house, GlobalTransform::from(house)))
        .id();
    if within {
        app.insert_resource(RoomSight {
            within: Some((root, "lit".into(), 0.0)),
            ..RoomSight::default()
        });
    }
    // The rooms span x 0 to 8.2, y 0 to 2.6, z 0 to 4 in the house's frame.
    let eye = house.transform_point(Vec3::new(4.1 + away, 1.3, 2.0));
    let at = Transform::from_translation(eye);
    let camera = app
        .world_mut()
        .spawn((SliceCamera, at, GlobalTransform::from(at)))
        .id();
    run(&mut app, 3);
    (
        app.world().get::<AshlarHaze>(camera).copied(),
        app.world().get::<AshlarHazeBox>(camera).copied(),
    )
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one walk of the camera from house to house, by day, night and storm"
)]
fn the_haze_is_the_houses_and_follows_night_and_storm() {
    let (centre, half) = air::house_box(&two_rooms()).expect("rooms");
    assert!(
        centre.distance(Vec3::new(4.1, 1.3, 2.0)) < 1e-4,
        "{centre:?}"
    );
    let wall = Vec3::splat(air::HAZE_WALL);
    assert!(
        half.distance(Vec3::new(4.1, 1.3, 2.0) + wall) < 1e-4,
        "{half:?}"
    );
    assert!(air::house_box(&AshlarSpaces::default()).is_none());
    for look in [Look::plain(), Look::soft(), Look::heavy()] {
        for hour in [12.0, 0.0] {
            for storm in [false, true] {
                // In the house, 10 m outside it, and too far for it.
                for (away, within) in [
                    (0.0, true),
                    (14.1 + air::HAZE_WALL, false),
                    (4.1 + air::HAZE_WALL + air::HAZE_HOUSE_RANGE + 1.0, false),
                ] {
                    let (on, placed) = haze_on_camera(look.name, hour, storm, away, within);
                    let on = on.unwrap_or_else(|| panic!("{} has a haze component", look.name));
                    let near = away < 20.0;
                    let wanted = haze_for(
                        &look.air,
                        night(hour),
                        if storm { 1.0 } else { 0.0 },
                        if near { 1.0 } else { 0.0 },
                    );
                    let case = format!("{} at {hour}, storm {storm}, {away} m", look.name);
                    assert_eq!(on, wanted, "{case}");
                    assert_eq!(on.is_off(), look.name == "plain" || !near, "{case}");
                    let Some(AshlarHazeBox(placed)) = placed else {
                        assert!(!near, "{case}: a house in range gives its box");
                        continue;
                    };
                    assert!(near, "{case}: no box past the range");
                    // The house's box, turned with the house: its long side
                    // lies along world `-Z` after the quarter turn.
                    assert!(
                        placed.translation.distance(Vec3::new(12.0, 2.3, 15.9)) < 1e-3,
                        "{case}: {placed:?}"
                    );
                    assert!(placed.scale.distance(half * 2.0) < 1e-4, "{case}");
                    assert!(
                        placed
                            .rotation
                            .angle_between(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))
                            < 1e-2,
                        "{case}"
                    );
                }
            }
        }
    }
    let soft = Look::soft().air;
    let at = |night: f32, storm: f32| haze_for(&soft, night, storm, 1.0);
    // The night dims what the haze scatters, which by night is the lamps'
    // and not the sun's.
    assert!(at(1.0, 0.0).light < at(0.0, 0.0).light);
    // `heavy` is thicker than `soft`.
    let heavy = Look::heavy().air;
    assert!(haze_for(&heavy, 0.0, 0.0, 1.0).density > at(0.0, 0.0).density);
    // A camera in one house with another nearer its eye keeps its own.
    let mut app = airing(12.0, false);
    let far = Transform::from_xyz(100.0, 0.0, 0.0);
    let mine = app
        .world_mut()
        .spawn((two_rooms(), far, GlobalTransform::from(far)))
        .id();
    app.world_mut().spawn((
        two_rooms(),
        Transform::default(),
        GlobalTransform::default(),
    ));
    app.insert_resource(RoomSight {
        within: Some((mine, "lit".into(), 0.0)),
        ..RoomSight::default()
    });
    let camera = app
        .world_mut()
        .spawn((
            SliceCamera,
            Transform::default(),
            GlobalTransform::default(),
        ))
        .id();
    run(&mut app, 3);
    let placed = app.world().get::<AshlarHazeBox>(camera).expect("a box").0;
    assert!(placed.translation.x > 100.0, "{placed:?}");
    // The air off takes the haze off the camera.
    let mut app = airing(12.0, false);
    app.world_mut().spawn((
        two_rooms(),
        Transform::default(),
        GlobalTransform::default(),
    ));
    let camera = app
        .world_mut()
        .spawn((
            SliceCamera,
            Transform::default(),
            GlobalTransform::default(),
        ))
        .id();
    run(&mut app, 2);
    assert!(app.world().get::<AshlarHaze>(camera).is_some());
    assert!(app.world().get::<AshlarHazeBox>(camera).is_some());
    app.insert_resource(air::AirOn(false));
    run(&mut app, 2);
    assert!(app.world().get::<AshlarHaze>(camera).is_none());
    assert!(app.world().get::<AshlarHazeBox>(camera).is_none());
    // So does the handheld tier, with the air on.
    app.insert_resource(air::AirOn(true));
    run(&mut app, 2);
    assert!(app.world().get::<AshlarHaze>(camera).is_some());
    app.insert_resource(ashlar_bevy::prelude::SurfaceQuality::HANDHELD);
    run(&mut app, 2);
    assert!(
        app.world().get::<AshlarHaze>(camera).is_none(),
        "the handheld tier has no haze"
    );
}

#[test]
fn a_storm_turns_the_wind_and_the_smoke_leans() {
    let wind = AshlarWind::default();
    let dry = particle_wind_at(0.0, &wind).0;
    let gale = particle_wind_at(1.0, &wind).0;
    assert!((dry.length() - PARTICLE_WIND[0]).abs() < 1e-4, "{dry:?}");
    assert!((gale.length() - PARTICLE_WIND[1]).abs() < 1e-4, "{gale:?}");
    let along = Vec3::new(wind.direction.x, 0.0, wind.direction.y).normalize();
    assert!(gale.normalize().dot(along) > 0.999 && gale.y.abs() < 1e-6);
    // The sky writes it as the storm stands.
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(Weather::settled(true))
        .add_plugins(sky::plugin);
    run(&mut app, 2);
    assert_eq!(
        *app.world().resource::<AshlarParticleWind>(),
        particle_wind_at(1.0, &wind)
    );
    // A plume leans much further in the gale, and puffs faster to stay one.
    let smoke = fires()
        .into_iter()
        .find(|e| e.kind == EffectKind::ChimneySmoke)
        .expect("smoke");
    let look = Look::soft().air;
    let lean = |storm: f32, wind: Vec3| {
        let made = emitter(&smoke, &look, 0.0, storm);
        let v = made.effect.mean_velocity(Quat::IDENTITY, wind);
        (Vec2::new(v.x, v.z).length() / v.y.max(1e-3), made)
    };
    let (upright, calm) = lean(0.0, dry);
    let (leaning, torn) = lean(1.0, gale);
    assert!(
        upright < 1.0,
        "a breeze leaves a plume more up than across: {upright}"
    );
    assert!(leaning > 3.0 * upright, "{leaning} against {upright}");
    assert!(torn.effect.rate > calm.effect.rate);
    assert_eq!(
        torn.effect.ring(),
        calm.effect.ring(),
        "the plume keeps its slots"
    );
}

/// A room 4 × 3 × 4 m with a pendant, at the camera, by `hour`.
fn lit_room(hour: f32) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ))
        .insert_resource(DayCycle {
            hour,
            running: false,
            ..DayCycle::default()
        })
        .add_plugins(lights::plugin);
    app.world_mut().spawn((
        SliceCamera,
        Transform::from_xyz(1.0, 1.6, 1.0).looking_at(Vec3::new(4.0, 1.6, 4.0), Vec3::Y),
    ));
    let spaces = AshlarSpaces {
        rooms: vec![Room::new("room", [4.0, 3.0, 4.0])],
        portals: vec![window_z("w", -0.15, [1.5, 2.5], 0.9)],
    };
    let furniture = vec![
        placed("room", "pendant", [2.0, 2.45, 2.0], 0.0),
        placed("room", "hearth", [2.0, 0.0, 3.4], std::f64::consts::PI),
        placed("room", "candle-on-chest", [3.0, 0.5, 1.0], 0.0),
    ];
    let root = app
        .world_mut()
        .spawn((Transform::default(), spaces, RoomFurniture(furniture)))
        .id();
    (app, root)
}

/// Each room light's kind, whether it casts a shadow, and whether it
/// scatters in haze.
fn scattering(app: &mut App) -> Vec<(FixtureKind, bool, bool)> {
    app.world_mut()
        .query::<(
            &RoomLight,
            Option<&PointLight>,
            Option<&SpotLight>,
            Has<VolumetricLight>,
        )>()
        .iter(app.world())
        .map(|(light, point, spot, volumetric)| {
            let shadows = point.is_some_and(|p| p.shadow_maps_enabled)
                || spot.is_some_and(|s| s.shadow_maps_enabled);
            (light.fixture.kind, shadows, volumetric)
        })
        .collect()
}

#[test]
fn only_shadowed_lights_scatter_in_haze() {
    let (mut app, _) = lit_room(22.5);
    run(&mut app, 4);
    let lights = scattering(&mut app);
    assert!(lights.len() >= 4, "{lights:?}");
    assert!(
        lights.iter().any(|(_, shadows, _)| *shadows),
        "the pendant casts one"
    );
    assert!(
        lights.iter().any(|(_, shadows, _)| !*shadows),
        "and the rest do not"
    );
    // A shadowed pendant or lamp scatters; a fire never does, shadowed or
    // not: its haze would stand as a white ball in its own flames.
    for (kind, shadows, volumetric) in &lights {
        let lamp = matches!(kind, FixtureKind::Pendant | FixtureKind::Lamp);
        assert_eq!(*shadows && lamp, *volumetric, "{kind:?} by night");
    }
    assert!(lights.iter().any(|(_, _, volumetric)| *volumetric));
    // By day the sun's beams are the haze's, and no lamp scatters.
    let (mut app, _) = lit_room(12.0);
    run(&mut app, 4);
    let lights = scattering(&mut app);
    assert!(lights.iter().any(|(_, shadows, _)| *shadows));
    assert!(
        lights.iter().all(|(_, _, volumetric)| !volumetric),
        "{lights:?}"
    );
}

#[test]
fn candles_burn_by_night_and_effects_in_hidden_rooms_are_hidden() {
    let candle = fires()
        .into_iter()
        .find(|e| e.kind == EffectKind::CandleFlame)
        .expect("a candle");
    let look = Look::soft().air;
    assert!(emitter(&candle, &look, 0.0, 0.0).rate <= 0.0, "out by day");
    assert!(emitter(&candle, &look, 1.0, 0.0).rate > 0.0, "lit by night");
    let hearth = fires()
        .into_iter()
        .find(|e| e.kind == EffectKind::HearthFlame)
        .expect("a hearth");
    assert!(
        emitter(&hearth, &look, 0.0, 0.0).rate > 0.0,
        "a fire burns by day too"
    );

    // The camera sees `lit` and not `dark`: the candle in `dark` is hidden,
    // the fires in `lit` are not.
    let mut app = airing(22.5, false);
    let root = app
        .world_mut()
        .spawn((
            Transform::default(),
            two_rooms(),
            RoomFurniture(furniture()),
        ))
        .id();
    app.insert_resource(RoomSight {
        within: None,
        seen: HashMap::from([(root, HashSet::from(["lit".to_owned()]))]),
    });
    run(&mut app, 3);
    let mut seen = Vec::new();
    for (effect, visibility, emitting) in app
        .world_mut()
        .query::<(&AirEffect, &Visibility, &AshlarEmitter)>()
        .iter(app.world())
    {
        if effect.root != Some(root) {
            continue;
        }
        let place = effect.room.as_ref().map(|room| room.id.clone());
        seen.push((effect.effect.kind, place, *visibility, emitting.rate));
    }
    for (kind, room, visibility, rate) in &seen {
        let wanted = if room.as_deref() == Some("dark") {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        assert_eq!(*visibility, wanted, "{kind:?} in {room:?}");
        if *kind == EffectKind::CandleFlame {
            assert!(*rate > 0.0, "a candle burns at 22:30");
        }
    }
    assert!(
        seen.iter()
            .any(|(_, room, ..)| room.as_deref() == Some("dark"))
    );
}

#[test]
fn the_flicker_reads_the_clock() {
    let (mut app, _) = lit_room(21.0);
    app.add_plugins(AshlarClockPlugin);
    run(&mut app, 2);
    app.world_mut().resource_mut::<AshlarClock>().settle(600);
    run(&mut app, 2);
    let clock = *app.world().resource::<AshlarClock>();
    assert_eq!(clock.steps(), 600);
    assert!(clock.is_held());
    let hearth = || {
        move |app: &mut App| -> (f32, f32) {
            app.world_mut()
                .query::<(&RoomLight, &SpotLight)>()
                .iter(app.world())
                .find(|(light, _)| light.fixture.kind == FixtureKind::Hearth)
                .map(|(light, spot)| (light.phase, spot.intensity))
                .expect("a hearth spot")
        }
    };
    let (phase, intensity) = hearth()(&mut app);
    let lumens = lights::LampLook::SOFT.hearth.lumens[1];
    let wanted = lumens * flicker(lights::LampLook::SOFT.hearth.flicker, 10.0 + phase);
    assert!(
        (intensity - wanted).abs() <= 1.0,
        "{intensity} against {wanted} at the clock's 10 s"
    );
    // Bevy's time runs on; the held clock, and the flicker, do not.
    run(&mut app, 37);
    assert!(app.world().resource::<Time>().elapsed_secs() > 0.6);
    assert_eq!(hearth()(&mut app).1, intensity);
}

/// The pixels of `on` brighter than `off` by more than 30 summed over red,
/// green and blue, both PNG files of one size.
fn brightened(on: &std::path::Path, off: &std::path::Path) -> usize {
    use bevy::{
        asset::RenderAssetUsages,
        image::{CompressedImageFormats, ImageSampler, ImageType},
    };
    let load = |path: &std::path::Path| {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        Image::from_buffer(
            &bytes,
            ImageType::Extension("png"),
            CompressedImageFormats::NONE,
            true,
            ImageSampler::default(),
            RenderAssetUsages::default(),
        )
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    let (on, off) = (load(on), load(off));
    let (a, b) = (on.data.expect("pixels"), off.data.expect("pixels"));
    assert_eq!(a.len(), b.len(), "the stills are one size");
    let sum = |c: &[u8; 4]| i32::from(c[0]) + i32::from(c[1]) + i32::from(c[2]);
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| sum(p) - sum(q) > 30)
        .count()
}

/// No sun in the haze where there is no opening. Two views in the `sun-patch`
/// room at 13:00 in `heavy`, turned to a wall with no window and down at the
/// floor under it, taken with the air on and off: the haze may dim what is
/// behind it and a mote may show, but nothing may brighten.
///
/// These are the views that leaked. Looking down hides a room beside this
/// one, and while a hidden room cast no shadow the sun fell through it: a
/// slab of beam over a third of the frame, 216,731 and 231,256 brightened
/// pixels against 305 and 497 now. It runs the game itself, so it needs a
/// GPU and the cooked slice (`cargo run --release -p integration-content`),
/// and is slow unless built with `--release`.
#[test]
#[ignore = "runs the game on a GPU over the cooked slice"]
fn no_sun_scatters_where_a_wall_has_no_opening() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = root.join("target/slice/leaks");
    std::fs::create_dir_all(&out).expect("a directory for the stills");
    for (yaw, pitch) in [("120", "-25"), ("100", "-45")] {
        let still = |air: &str| {
            let path = out.join(format!("wall-{yaw}-{air}.png"));
            let _ = std::fs::remove_file(&path);
            let status = std::process::Command::new(env!("CARGO_BIN_EXE_integration-game"))
                .current_dir(&root)
                .args(["--shot", "sun-patch", "--hour", "13", "--look", "heavy"])
                .args(["--yaw", yaw, "--pitch", pitch, "--air", air])
                .arg("--screenshot")
                .arg(&path)
                .status()
                .expect("the game runs");
            assert!(
                status.success(),
                "the still at yaw {yaw} with the air {air}"
            );
            path
        };
        let (on, off) = (still("on"), still("off"));
        let count = brightened(&on, &off);
        println!("yaw {yaw} pitch {pitch}: {count} pixels brighter with the air on");
        assert!(
            count < 3_000,
            "the haze brightens {count} pixels of a wall with no opening at yaw {yaw}: \
             light is coming through solid geometry"
        );
    }
}
