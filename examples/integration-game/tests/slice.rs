//! The slice's systems, headless under `MinimalPlugins` and with no cooked
//! files: what the WebGL2 profile asks the renderer for, the door key, and the
//! walker fed from the components the plugin spawns.
use std::sync::Arc;

use ashlar_bevy::{
    ashlar::{Axis, JointKind, Room, prop::PropCollider},
    prelude::{
        AshlarAtmosphere, AshlarBroken, AshlarCollider, AshlarColliders, AshlarJoint,
        AshlarJointColliders, AshlarSkyMaterial, AshlarSpaces, AshlarSpawnBeyond, AshlarSpawned,
    },
};
use bevy::{
    camera::Exposure,
    ecs::system::RunSystemOnce,
    light::{CascadeShadowConfig, GeneratedEnvironmentMapLight},
    math::DVec3,
    pbr::ScreenSpaceAmbientOcclusion,
    post_process::bloom::Bloom,
    prelude::*,
    time::TimeUpdateStrategy,
    transform::TransformPlugin,
};
use integration_game::{
    Profile, SliceCamera,
    colliders::{self, Collisions, Player},
    doors::{self, DoorInReach},
    lights::{self, RoomLight},
    sky::DayCycle,
    spawn_view,
    walk::Shape,
};

fn view(profile: Profile) -> (App, Entity) {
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
                    profile,
                )
            },
        )
        .expect("spawn the view");
    (app, camera)
}

#[test]
fn the_webgl2_profile_asks_for_nothing_webgl2_lacks() {
    let (mut app, camera) = view(Profile::WebGl2);
    let camera = app.world().entity(camera);
    assert!(camera.contains::<SliceCamera>());
    assert!(!camera.contains::<ScreenSpaceAmbientOcclusion>());
    assert!(!camera.contains::<bevy::core_pipeline::prepass::DepthPrepass>());
    assert!(!camera.contains::<bevy::core_pipeline::prepass::NormalPrepass>());
    assert!(!camera.contains::<GeneratedEnvironmentMapLight>());
    assert!(!camera.contains::<bevy::camera::Hdr>());
    assert!(!camera.contains::<Bloom>());
    assert_eq!(camera.get::<Msaa>(), Some(&Msaa::Off));
    // The room lights cast no shadow under WebGL2, even the one the camera
    // stands in.
    let shadows = lit(Profile::WebGl2, 30)
        .iter()
        .filter(|light| light.2)
        .count();
    assert_eq!(shadows, 0, "a room light casts shadows under WebGL2");
    let lights: Vec<usize> = app
        .world_mut()
        .query_filtered::<&CascadeShadowConfig, With<DirectionalLight>>()
        .iter(app.world())
        .map(|cascades| cascades.bounds.len())
        .collect();
    let count = app
        .world_mut()
        .query::<&DirectionalLight>()
        .iter(app.world())
        .count();
    assert_eq!(count, 1, "WebGL2 draws one directional light");
    assert_eq!(lights, vec![1], "one cascade");

    // The desktop's camera asks for both, so the test sees the difference.
    let (mut app, camera) = view(Profile::Desktop);
    let entity = app.world().entity(camera);
    assert!(entity.contains::<ScreenSpaceAmbientOcclusion>());
    assert!(entity.contains::<GeneratedEnvironmentMapLight>());
    assert!(entity.contains::<bevy::camera::Hdr>());
    let count = app
        .world_mut()
        .query::<&DirectionalLight>()
        .iter(app.world())
        .count();
    assert_eq!(count, 2);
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

/// An app with the room lights for `profile` and a clock at 60 Hz, the day
/// stopped at `hour`, and a camera at `eye`.
fn lighting(profile: Profile, hour: f32, eye: Vec3) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ))
        .insert_resource(profile)
        .insert_resource(DayCycle {
            hour,
            running: false,
            ..DayCycle::default()
        })
        .add_plugins(lights::plugin);
    let camera = app
        .world_mut()
        .spawn((SliceCamera, Transform::from_translation(eye)))
        .id();
    (app, camera)
}

/// A root at `at` holding one room 3 m by 2.6 m by 3 m from its origin.
fn room_at(app: &mut App, id: &str, at: Vec3) -> Entity {
    app.world_mut()
        .spawn((
            Transform::from_translation(at),
            AshlarSpaces {
                rooms: vec![Room::new(id, [3.0, 2.6, 3.0])],
                portals: Vec::new(),
            },
        ))
        .id()
}

/// `count` rooms in a row along `+X` every 2.5 m, the camera standing in the
/// first; after two frames, each light's root's `x`, whether it is drawn and
/// whether it casts shadows.
fn lit(profile: Profile, count: usize) -> Vec<(f32, bool, bool)> {
    let (mut app, _) = lighting(profile, 12.0, Vec3::new(1.5, 1.6, 1.5));
    for index in 0..count {
        #[expect(clippy::cast_precision_loss, reason = "a few rooms")]
        let x = index as f32 * 2.5;
        room_at(&mut app, &format!("room-{index}"), Vec3::new(x, 0.0, 0.0));
    }
    app.update();
    app.update();
    let mut lights: Vec<(f32, bool, bool)> = app
        .world_mut()
        .query::<(&RoomLight, &PointLight, &Visibility, &ChildOf)>()
        .iter(app.world())
        .map(|(_, point, visibility, parent)| {
            let x = app
                .world()
                .get::<Transform>(parent.parent())
                .map_or(f32::NAN, |t| t.translation.x);
            (
                x,
                *visibility != Visibility::Hidden,
                point.shadow_maps_enabled,
            )
        })
        .collect();
    lights.sort_by(|a, b| a.0.total_cmp(&b.0));
    lights
}

#[test]
fn room_lights_keep_to_their_budget() {
    for (profile, drawn, shadowed) in [(Profile::Desktop, 16, 1), (Profile::WebGl2, 8, 0)] {
        let lights = lit(profile, 30);
        assert_eq!(lights.len(), 30, "{profile:?}: one light per room");
        let on: Vec<f32> = lights.iter().filter(|l| l.1).map(|l| l.0).collect();
        assert_eq!(on.len(), drawn, "{profile:?}: {on:?} drawn");
        // The nearest are the ones drawn: the first `drawn` along the row.
        let nearest: Vec<f32> = lights.iter().take(drawn).map(|l| l.0).collect();
        assert_eq!(on, nearest, "{profile:?}");
        let casting: Vec<f32> = lights.iter().filter(|l| l.2).map(|l| l.0).collect();
        assert_eq!(
            casting.len(),
            shadowed,
            "{profile:?}: {casting:?} cast shadows"
        );
        if shadowed == 1 {
            assert_eq!(casting, vec![0.0], "the camera's own room casts");
        }
    }
    // None past the reach: ten rooms 45 m off.
    let (mut app, _) = lighting(Profile::Desktop, 12.0, Vec3::ZERO);
    for index in 0..10 {
        #[expect(clippy::cast_precision_loss, reason = "a few rooms")]
        let z = 45.0 + index as f32 * 3.0;
        room_at(&mut app, &format!("far-{index}"), Vec3::new(0.0, 0.0, z));
    }
    app.update();
    app.update();
    let drawn = app
        .world_mut()
        .query::<(&RoomLight, &Visibility)>()
        .iter(app.world())
        .filter(|(_, visibility)| **visibility != Visibility::Hidden)
        .count();
    assert_eq!(drawn, 0, "a room 45 m off is lit");
}

#[test]
fn the_exposure_shifts_indoors_and_back() {
    let outside = Vec3::new(-5.0, 1.6, 1.5);
    let inside = Vec3::new(1.5, 1.6, 1.5);
    for (hour, open) in [
        (12.0, lights::INDOOR_DAY_EV),
        (0.0, lights::INDOOR_NIGHT_EV),
    ] {
        let (mut app, camera) = lighting(Profile::Desktop, hour, outside);
        room_at(&mut app, "hall", Vec3::ZERO);
        let ev = |app: &App| app.world().get::<Exposure>(camera).map(|e| e.ev100);
        for _ in 0..30 {
            app.update();
        }
        assert_eq!(ev(&app), Some(lights::OUTDOOR_EV), "outside at {hour}");
        app.world_mut()
            .get_mut::<Transform>(camera)
            .expect("the camera")
            .translation = inside;
        // Two seconds: four time constants.
        for _ in 0..120 {
            app.update();
        }
        let indoors = ev(&app).expect("an exposure");
        let wanted = lights::OUTDOOR_EV - open;
        assert!(
            (indoors - wanted).abs() < 0.05,
            "inside at {hour}: ev100 {indoors}, wanted {wanted}"
        );
        app.world_mut()
            .get_mut::<Transform>(camera)
            .expect("the camera")
            .translation = outside;
        for _ in 0..120 {
            app.update();
        }
        let back = ev(&app).expect("an exposure");
        assert!(
            (back - lights::OUTDOOR_EV).abs() < 0.05,
            "back outside at {hour}: ev100 {back}"
        );
    }
}

#[test]
fn a_room_light_hangs_under_the_pendant_and_reaches_its_corners() {
    let (mut app, _) = lighting(Profile::Desktop, 12.0, Vec3::new(1.5, 1.6, 1.5));
    let root = room_at(&mut app, "hall", Vec3::new(10.0, 2.0, 0.0));
    app.update();
    app.update();
    let (point, at) = app
        .world_mut()
        .query::<(&PointLight, &GlobalTransform, &ChildOf)>()
        .iter(app.world())
        .find(|(.., parent)| parent.parent() == root)
        .map(|(point, at, _)| (*point, at.translation()))
        .expect("a light under the root");
    // The middle of the room's box, under the pendant hung 0.55 m under its
    // 2.6 m ceiling, by the shade's depth.
    #[expect(clippy::cast_possible_truncation, reason = "metres")]
    let under = (2.6 - 0.55 - lights::UNDER_SHADE) as f32;
    assert!(
        at.distance(Vec3::new(11.5, 2.0 + under, 1.5)) < 1e-4,
        "{at}"
    );
    assert!((4.0..=8.0).contains(&point.range), "{}", point.range);
    // It reaches the room's far corners with room to spare.
    assert!(point.range >= 1.3 * (1.5_f32.hypot(1.5)).hypot(under));
}

#[test]
fn inside_a_house_its_other_storeys_lamps_stay_off_but_the_stairs() {
    let (mut app, _) = lighting(Profile::Desktop, 12.0, Vec3::new(1.5, 1.6, 1.5));
    let place = |y: f64, x: f64| ashlar_bevy::ashlar::Pose::at([x, y, 0.0]);
    let rooms = vec![
        Room::new("s0-hall", [3.0, 2.6, 3.0]).placed(place(0.0, 0.0)),
        Room::new("s0-living", [3.0, 2.6, 3.0]).placed(place(0.0, 3.2)),
        Room::new("s1-bed", [3.0, 2.6, 3.0]).placed(place(2.9, 0.0)),
        Room::new("stair-1", [3.0, 2.6, 3.0]).placed(place(2.9, 3.2)),
    ];
    let house = app
        .world_mut()
        .spawn((
            Transform::IDENTITY,
            AshlarSpaces {
                rooms,
                portals: Vec::new(),
            },
        ))
        .id();
    // A neighbour's upper room, outside this house, stays lit.
    room_at(&mut app, "next-door", Vec3::new(0.0, 2.9, 8.0));
    app.update();
    app.update();
    let drawn: Vec<String> = app
        .world_mut()
        .query::<(&RoomLight, &Visibility)>()
        .iter(app.world())
        .filter(|(_, visibility)| **visibility != Visibility::Hidden)
        .map(|(light, _)| light.room.id.clone())
        .collect();
    let mut drawn = drawn;
    drawn.sort();
    assert_eq!(
        drawn,
        ["next-door", "s0-hall", "s0-living", "stair-1"],
        "{house}"
    );
}
