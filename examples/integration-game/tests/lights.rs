//! The room lights, headless under `MinimalPlugins` over made-up rooms,
//! portals and furniture: what is lit, where, how far it reaches and what
//! casts a shadow.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a few rooms, in metres"
)]
use ashlar_bevy::{
    ashlar::{CookedInstance, Portal, Pose, Room, glam::DVec3},
    prelude::{AshlarShutPortals, AshlarSpaces},
};
use std::f64::consts::FRAC_PI_2;

use bevy::{camera::Exposure, prelude::*, time::TimeUpdateStrategy, transform::TransformPlugin};
use integration_game::{
    SliceCamera,
    fixtures::{Fixture, WINDOW_INSET, fixtures},
    lights::{
        self, FixtureKind, LampLook, Lamps, PENDANT_NEAR_Z, RoomFurniture, RoomLight, RoomLights,
        SoftLamps,
    },
    sky::DayCycle,
};

/// A placement of the household catalogue's `item` in `room`, at `at`, its
/// front along `+Z`.
fn placed(room: &str, item: &str, at: [f64; 3]) -> CookedInstance {
    turned(room, item, at, 0.0)
}

/// [`placed`], turned `yaw` about `+Y`.
fn turned(room: &str, item: &str, at: [f64; 3], yaw: f64) -> CookedInstance {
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

/// A window in the wall `x = x`, from `z0` to `z1`, its sill at `sill`.
fn window_x(id: &str, x: f64, [z0, z1]: [f64; 2], sill: f64) -> Portal {
    Portal {
        corners: [
            DVec3::new(x, sill, z0),
            DVec3::new(x, sill, z1),
            DVec3::new(x, sill + 1.2, z1),
            DVec3::new(x, sill + 1.2, z0),
        ],
        normal: DVec3::X,
        ..window_z(id, 0.0, [0.0, 1.0], sill)
    }
}

/// A door in the wall `x = x`, from `z0` to `z1`.
fn door_x(id: &str, x: f64, [z0, z1]: [f64; 2]) -> Portal {
    Portal {
        id: id.into(),
        instance: "wall".into(),
        element: "w".into(),
        corners: [
            DVec3::new(x, 0.0, z0),
            DVec3::new(x, 0.0, z1),
            DVec3::new(x, 2.1, z1),
            DVec3::new(x, 2.1, z0),
        ],
        normal: DVec3::X,
        storey: Some(0),
    }
}

/// An app with the room lights, a clock at 60 Hz, the day stopped at `hour`,
/// and a camera at `eye` looking at `towards`.
fn lighting(hour: f32, eye: Vec3, towards: Vec3) -> (App, Entity) {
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
    let camera = app
        .world_mut()
        .spawn((
            SliceCamera,
            Transform::from_translation(eye).looking_at(towards, Vec3::Y),
        ))
        .id();
    (app, camera)
}

/// A building root at `at` with `spaces` and `furniture`.
fn house(app: &mut App, at: Vec3, spaces: AshlarSpaces, furniture: Vec<CookedInstance>) -> Entity {
    app.world_mut()
        .spawn((
            Transform::from_translation(at),
            spaces,
            RoomFurniture(furniture),
        ))
        .id()
}

/// What one light is, after the frames ran.
#[derive(Clone, Debug)]
struct Lit {
    kind: FixtureKind,
    room: String,
    root: Entity,
    drawn: bool,
    shadows: bool,
    /// Where it is, in the world.
    at: Vec3,
    /// The way its `-Z` points, in the world.
    aim: Vec3,
    range: f32,
    near_z: f32,
    spot: bool,
}

fn lit(app: &mut App) -> Vec<Lit> {
    app.world_mut()
        .query::<(
            &RoomLight,
            &Visibility,
            &GlobalTransform,
            Option<&PointLight>,
            Option<&SpotLight>,
        )>()
        .iter(app.world())
        .map(|(light, visibility, at, point, spot)| {
            let (shadows, range, near_z) = match (point, spot) {
                (Some(p), _) => (p.shadow_maps_enabled, p.range, p.shadow_map_near_z),
                (_, Some(s)) => (s.shadow_maps_enabled, s.range, s.shadow_map_near_z),
                _ => (false, 0.0, 0.0),
            };
            Lit {
                kind: light.fixture.kind,
                room: light.room.id.clone(),
                root: light.root,
                drawn: *visibility != Visibility::Hidden,
                shadows,
                at: at.translation(),
                aim: at.forward().as_vec3(),
                range,
                near_z,
                spot: spot.is_some(),
            }
        })
        .collect()
}

fn run(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

/// A small room 2.4 m by 2.6 m by 3 m from its root's origin, with a window
/// in its `-X` wall, and in it a pendant, a hearth, a range and a candle. A
/// camera in a row of these looking along `+X` sees every room's window.
fn furnished_room(app: &mut App, id: &str, at: Vec3) -> Entity {
    let spaces = AshlarSpaces {
        rooms: vec![Room::new(id, [2.4, 2.6, 3.0])],
        portals: vec![window_x("w", -0.15, [1.1, 1.9], 0.9)],
    };
    let furniture = vec![
        placed(id, "pendant", [1.2, 2.05, 1.5]),
        placed(id, "hearth", [1.2, 0.0, 0.0]),
        placed(id, "range", [0.6, 0.0, 0.0]),
        placed(id, "candle-on-chest", [2.0, 0.5, 2.5]),
    ];
    house(app, at, spaces, furniture)
}

/// The budget is the same natively and in a browser: 28 lights, 12 lamps, 3
/// fires, 3 candles and 10 windows, to 40 m, and three shadow units.
#[test]
fn the_room_lights_are_the_desktop_budget() {
    let budget = RoomLights::default();
    assert_eq!(budget.max, 28);
    assert_eq!(
        [budget.lamps, budget.fires, budget.candles, budget.windows],
        [12, 3, 3, 10]
    );
    assert!((budget.reach - 40.0).abs() < 1e-6, "{}", budget.reach);
    assert_eq!(budget.shadows, 3);
    // And the plugin draws with it.
    let (app, _) = lighting(12.0, Vec3::ZERO, Vec3::Z);
    let installed = app.world().resource::<RoomLights>();
    assert_eq!(
        [
            installed.max,
            installed.lamps,
            installed.fires,
            installed.candles,
            installed.windows
        ],
        [28, 12, 3, 3, 10]
    );
    assert_eq!(installed.shadows, 3);
}

#[test]
fn room_lights_keep_to_their_budget() {
    let budget = RoomLights::default();
    for hour in [12.0, 23.0] {
        let (mut app, _) = lighting(hour, Vec3::new(1.2, 1.6, 1.5), Vec3::new(30.0, 1.6, 1.5));
        // Thirty rooms in a row every 3 m, the camera in the first. Each
        // room's window looks into the room before it, which the camera also
        // sees, so its light stops short of that room; 0.6 m apart leaves it
        // more than the 0.5 m under which a cut light is turned off.
        for index in 0..30 {
            let x = index as f32 * 3.0;
            furnished_room(&mut app, &format!("room-{index}"), Vec3::new(x, 0.0, 0.0));
        }
        run(&mut app, 3);
        let lights = lit(&mut app);
        assert_eq!(lights.len(), 30 * 5, "five fixtures a room");
        let drawn = lights.iter().filter(|l| l.drawn).count();
        assert!(drawn <= 28, "{hour}: {drawn} drawn");
        assert!(drawn <= budget.max, "{hour}: {drawn} drawn");
        assert!(drawn > 0, "{hour}: nothing drawn");
        for (kinds, cap) in [
            (&[FixtureKind::Pendant, FixtureKind::Lamp][..], budget.lamps),
            (&[FixtureKind::Hearth, FixtureKind::Range][..], budget.fires),
            (&[FixtureKind::Candle][..], budget.candles),
            (&[FixtureKind::Window][..], budget.windows),
        ] {
            let mut of_kind: Vec<&Lit> =
                lights.iter().filter(|l| kinds.contains(&l.kind)).collect();
            of_kind.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
            let on: Vec<bool> = of_kind.iter().map(|l| l.drawn).collect();
            let count = on.iter().filter(|&&on| on).count();
            assert!(count <= cap, "{hour} {kinds:?}: {count} over {cap}");
            // The nearest are the ones drawn: no drawn light stands past
            // one of its kind left dark, but for fires, which come two to a
            // room.
            let last_on = on.iter().rposition(|&on| on);
            let first_off = on.iter().position(|&on| !on);
            if let (Some(last_on), Some(first_off)) = (last_on, first_off) {
                let slack = usize::from(kinds.len() == 2);
                assert!(last_on <= first_off + slack, "{hour} {kinds:?}: {on:?}");
            }
        }
        // Candles burn only at night, and windows give no light then.
        let count = |kind: FixtureKind| lights.iter().filter(|l| l.kind == kind && l.drawn).count();
        if hour < 20.0 {
            assert_eq!(count(FixtureKind::Candle), 0, "candles by day");
        } else {
            assert_eq!(count(FixtureKind::Window), 0, "windows at night");
        }
        // The caps add up to more than is drawn neither by day nor at
        // night, so each kind fills its own.
        let lit_kind = if hour < 20.0 {
            (FixtureKind::Window, budget.windows)
        } else {
            (FixtureKind::Candle, budget.candles)
        };
        assert_eq!(count(lit_kind.0), lit_kind.1, "{hour}");
        assert_eq!(count(FixtureKind::Pendant), budget.lamps);
        let shadows = lights.iter().filter(|l| l.shadows).count();
        assert!(shadows as u32 <= budget.shadows, "{shadows} shadows");
        assert!(
            lights
                .iter()
                .any(|l| l.shadows && l.room == "room-0" && l.kind == FixtureKind::Pendant),
            "the camera's own pendant casts"
        );
    }
    // None past the reach: ten rooms 45 m off.
    let (mut app, _) = lighting(12.0, Vec3::ZERO, Vec3::Z);
    for index in 0..10 {
        let z = 45.0 + index as f32 * 3.5;
        furnished_room(&mut app, &format!("far-{index}"), Vec3::new(0.0, 0.0, z));
    }
    run(&mut app, 3);
    let drawn = lit(&mut app).iter().filter(|l| l.drawn).count();
    assert_eq!(drawn, 0, "a room 45 m off is lit");
}

#[test]
fn the_exposure_shifts_indoors_and_back() {
    let outside = Vec3::new(-5.0, 1.6, 1.5);
    let inside = Vec3::new(1.2, 1.6, 1.5);
    for look in [LampLook::SOFT, LampLook::HEAVY, LampLook::PLAIN] {
        for (hour, open) in [(12.0, look.open_ev[0]), (0.0, look.open_ev[1])] {
            let (mut app, camera) = lighting(hour, outside, Vec3::X);
            app.insert_resource(Lamps(look));
            furnished_room(&mut app, "hall", Vec3::ZERO);
            let ev = |app: &App| app.world().get::<Exposure>(camera).map(|e| e.ev100);
            run(&mut app, 30);
            assert_eq!(ev(&app), Some(lights::OUTDOOR_EV), "outside at {hour}");
            app.world_mut()
                .get_mut::<Transform>(camera)
                .expect("the camera")
                .translation = inside;
            // Four and a half seconds: five of the slower time constant,
            // stepping in.
            run(&mut app, 270);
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
            run(&mut app, 120);
            let back = ev(&app).expect("an exposure");
            assert!(
                (back - lights::OUTDOOR_EV).abs() < 0.05,
                "back outside at {hour}: ev100 {back}"
            );
        }
    }
}

#[test]
fn a_pendant_light_is_at_its_bulb_and_its_shade_casts_nothing() {
    // The shade's far rim is 0.25 m from the bulb.
    let shade = 0.20_f32.hypot(0.15);
    assert!(PENDANT_NEAR_Z >= shade + 0.02, "{PENDANT_NEAR_Z}");
    let root = Vec3::new(10.0, 2.0, 0.0);
    let bulb = [1.3, 2.05, 1.4];
    for look in [LampLook::SOFT, LampLook::PLAIN, LampLook::HEAVY] {
        let (mut app, _) = lighting(
            22.5,
            root + Vec3::new(1.5, 1.6, 1.0),
            root + Vec3::new(1.5, 1.6, 3.0),
        );
        app.insert_resource(Lamps(look));
        let spaces = AshlarSpaces {
            rooms: vec![Room::new("s0-living", [3.0, 2.6, 3.0])],
            portals: Vec::new(),
        };
        house(
            &mut app,
            root,
            spaces,
            vec![placed("s0-living", "pendant", bulb)],
        );
        run(&mut app, 3);
        let lights = lit(&mut app);
        let pendant = lights
            .iter()
            .find(|l| l.kind == FixtureKind::Pendant)
            .expect("a pendant light");
        let want = root + Vec3::new(1.3, 2.05, 1.4);
        assert!(
            pendant.at.distance(want) < 1e-3,
            "{} not {want}",
            pendant.at
        );
        assert_eq!(
            pendant.spot,
            look.pendant.cone.is_some(),
            "a spot in a look with a cone"
        );
        if pendant.spot {
            assert!(
                pendant.aim.dot(Vec3::NEG_Y) > 0.9999,
                "aimed {}",
                pendant.aim
            );
        }
        assert!(pendant.near_z >= 0.27, "near z {}", pendant.near_z);
        assert!(
            pendant.drawn && pendant.shadows,
            "the camera's pendant casts"
        );
        assert!(
            !lights.iter().any(|l| l.kind == FixtureKind::Lamp),
            "a room with a pendant has no lamp"
        );
    }
}

#[test]
fn the_stair_light_is_under_the_stair_pendant() {
    // A stair room whose pendant hangs over the floor before its first door,
    // 1.2 m off the middle of the room.
    let room = Room::new("stair-0", [2.4, 2.7, 4.6]);
    let hub = ashlar_bevy::ashlar::furnish::lamp_point(&room).as_vec3();
    let pendant = [f64::from(hub.x), f64::from(hub.y), f64::from(hub.z) + 1.2];
    let spaces = AshlarSpaces {
        rooms: vec![room],
        portals: Vec::new(),
    };
    let found: Vec<Fixture> = fixtures(&[placed("stair-0", "pendant", pendant)], &spaces);
    let lights: Vec<&Fixture> = found
        .iter()
        .filter(|f| matches!(f.kind, FixtureKind::Pendant | FixtureKind::Lamp))
        .collect();
    assert_eq!(lights.len(), 1, "{found:?}");
    let want = Vec3::new(hub.x, hub.y, hub.z + 1.2);
    assert!(lights[0].at.distance(want) < 1e-3, "{:?}", lights[0]);
    assert!(lights[0].at.distance(hub) > 1.0, "at the hub");

    // And in the app, the light stands there too.
    let (mut app, _) = lighting(22.5, Vec3::new(1.2, 1.6, 1.0), Vec3::Z);
    house(
        &mut app,
        Vec3::ZERO,
        spaces,
        vec![placed("stair-0", "pendant", pendant)],
    );
    run(&mut app, 3);
    let drawn: Vec<Lit> = lit(&mut app).into_iter().filter(|l| l.drawn).collect();
    assert_eq!(drawn.len(), 1);
    assert!(drawn[0].at.distance(want) < 1e-3, "{:?}", drawn[0]);
}

/// Three rooms in a row along `+X` (`r0`: 0..4, `r1`: 4.2..8.2, `r2`:
/// 8.4..12.4, z 0..4, y 0..3), doors `d01` at `x = 4.1` and `d12` at
/// `x = 8.3`, both `z = 1.5..2.5`, a side room `r_side` (`x 4.2..8.2`,
/// `z 4.2..8.2`) through `d_side` at `z = 4.1`, and a front door at `x = 0`.
/// The portal tests' suite.
fn three_room_suite() -> AshlarSpaces {
    let rooms = vec![
        Room::new("r0", [4.0, 3.0, 4.0]).placed(Pose::at([0.0, 0.0, 0.0])),
        Room::new("r1", [4.0, 3.0, 4.0]).placed(Pose::at([4.2, 0.0, 0.0])),
        Room::new("r2", [4.0, 3.0, 4.0]).placed(Pose::at([8.4, 0.0, 0.0])),
        Room::new("r_side", [4.0, 3.0, 4.0]).placed(Pose::at([4.2, 0.0, 4.2])),
    ];
    let portals = vec![
        door_x("front_door", 0.0, [1.5, 2.5]),
        door_x("d01", 4.1, [1.5, 2.5]),
        door_x("d12", 8.3, [1.5, 2.5]),
        Portal {
            id: "d_side".into(),
            instance: "wall".into(),
            element: "w".into(),
            corners: [
                DVec3::new(5.5, 0.0, 4.1),
                DVec3::new(6.5, 0.0, 4.1),
                DVec3::new(6.5, 2.1, 4.1),
                DVec3::new(5.5, 2.1, 4.1),
            ],
            normal: DVec3::Z,
            storey: Some(0),
        },
    ];
    AshlarSpaces { rooms, portals }
}

/// A pendant in the middle of each of `spaces`' 3 m rooms.
fn pendants(spaces: &AshlarSpaces) -> Vec<CookedInstance> {
    spaces
        .rooms
        .iter()
        .map(|room| {
            let middle = room.pose.transform_point(DVec3::new(
                room.size[0] * 0.5,
                room.size[1] - 0.55,
                room.size[2] * 0.5,
            ));
            placed(&room.id, "pendant", middle.to_array())
        })
        .collect()
}

#[test]
fn inside_a_house_its_hidden_rooms_are_dark() {
    for shut in [false, true] {
        let (mut app, _) = lighting(22.5, Vec3::new(1.5, 1.6, 2.0), Vec3::new(12.0, 1.6, 2.0));
        let spaces = three_room_suite();
        let furniture = pendants(&spaces);
        let root = house(&mut app, Vec3::ZERO, spaces, furniture);
        app.world_mut()
            .entity_mut(root)
            .insert(AshlarShutPortals(vec![false, false, shut, false]));
        run(&mut app, 3);
        let lights = lit(&mut app);
        let on = |room: &str| lights.iter().any(|l| l.room == room && l.drawn);
        assert!(on("r0"), "the camera's own room");
        assert!(on("r1"), "the room through the open door");
        assert_eq!(on("r2"), !shut, "past d12, shut {shut}");
        assert!(!on("r_side"), "the side room is out of view");
    }
    // Turned round to look out of the front door, only its own room is lit.
    let (mut app, _) = lighting(22.5, Vec3::new(1.5, 1.6, 2.0), Vec3::new(-10.0, 1.6, 2.0));
    let spaces = three_room_suite();
    let furniture = pendants(&spaces);
    house(&mut app, Vec3::ZERO, spaces, furniture);
    run(&mut app, 3);
    let drawn: Vec<String> = lit(&mut app)
        .into_iter()
        .filter(|l| l.drawn)
        .map(|l| l.room)
        .collect();
    assert_eq!(drawn, ["r0"]);
}

#[test]
fn no_unshadowed_light_reaches_the_camera_s_room_through_a_wall() {
    // Seven 3 m rooms in a row along +X, 0.2 m walls, every door open and in
    // line, so the camera in the first sees them all; more pendants than the
    // three spot shadows a desktop gives. Each room has a window in its front
    // wall and a hearth and a candle by the next room's partition, so every
    // kind is held to the rule, not only the pendants.
    let rooms: Vec<Room> = (0..7)
        .map(|i| {
            Room::new(format!("r{i}"), [3.0, 2.7, 3.0]).placed(Pose::at([
                f64::from(i) * 3.2,
                0.0,
                0.0,
            ]))
        })
        .collect();
    let mut portals: Vec<Portal> = (1..7)
        .map(|i| door_x(&format!("d{i}"), f64::from(i) * 3.2 - 0.1, [1.0, 2.0]))
        .collect();
    portals.extend((0..7).map(|i| {
        let x = f64::from(i) * 3.2;
        window_z(&format!("w{i}"), -0.15, [x + 1.0, x + 2.0], 0.9)
    }));
    let spaces = AshlarSpaces { rooms, portals };
    let mut furniture = pendants(&spaces);
    for i in 0..7 {
        let x = f64::from(i) * 3.2;
        furniture.push(turned(
            &format!("r{i}"),
            "hearth",
            [x + 0.1, 0.0, 1.5],
            FRAC_PI_2,
        ));
        furniture.push(placed(
            &format!("r{i}"),
            "candle-on-chest",
            [x + 0.3, 0.5, 2.5],
        ));
    }
    for (look, hour) in [
        (LampLook::SOFT, 22.5),
        (LampLook::SOFT, 12.0),
        (LampLook::PLAIN, 22.5),
        (LampLook::HEAVY, 22.5),
    ] {
        for camera in [0.5_f32, 1.5, 2.5] {
            let here = Vec3::new(5.0, 1.0, -3.0);
            let (mut app, _) = lighting(
                hour,
                here + Vec3::new(camera, 1.6, 1.5),
                here + Vec3::new(30.0, 1.6, 1.5),
            );
            app.insert_resource(Lamps(look));
            let root = house(&mut app, here, spaces.clone(), furniture.clone());
            run(&mut app, 3);
            let lights = lit(&mut app);
            let drawn: Vec<&Lit> = lights.iter().filter(|l| l.drawn).collect();
            assert!(drawn.len() >= 3, "{hour}: {drawn:?}");
            assert!(
                drawn.iter().any(|l| l.room == "r0" && l.shadows),
                "the camera's pendant casts"
            );
            // Something past r0 is still lit, cut short or shadowed.
            assert!(
                drawn.iter().any(|l| l.room != "r0"),
                "{hour}: only the camera's room is lit"
            );
            for light in drawn {
                assert_eq!(light.root, root);
                if light.shadows || light.room == "r0" {
                    continue;
                }
                // The way to the camera's room, r0: 0..3 x 0..2.7 x 0..3.
                let p = light.at - here;
                let gap = (Vec3::ZERO - p)
                    .max(p - Vec3::new(3.0, 2.7, 3.0))
                    .max(Vec3::ZERO)
                    .length();
                assert!(
                    light.range < gap,
                    "{hour}: {:?} in {} reaches {} of the {gap} m to the camera's room",
                    light.kind,
                    light.room,
                    light.range
                );
            }
        }
    }
}

/// Every room of [`three_room_suite`] lit by a pendant, a camera outside its
/// front door at `x = -6` looking along `+X` into `r0`, `r1` and `r2`, and
/// the lights after three frames.
fn from_the_street(look: &LampLook, towards: Vec3) -> Vec<Lit> {
    let (mut app, _) = lighting(22.5, Vec3::new(-6.0, 1.6, 2.0), towards);
    app.insert_resource(Lamps(*look));
    let spaces = three_room_suite();
    let furniture = pendants(&spaces);
    house(&mut app, Vec3::ZERO, spaces, furniture);
    run(&mut app, 3);
    lit(&mut app)
}

#[test]
fn from_outside_a_room_the_camera_cannot_see_is_dark() {
    let lights = from_the_street(&LampLook::SOFT, Vec3::new(12.0, 1.6, 2.0));
    let on = |room: &str| lights.iter().any(|l| l.room == room && l.drawn);
    assert!(on("r0") && on("r1") && on("r2"), "{lights:?}");
    // r_side lies behind r1's side wall: lit, its pendant would light
    // r1's floor through it.
    assert!(!on("r_side"), "the side room is out of view");
    // Turned away from the house, nothing in it is lit.
    let lights = from_the_street(&LampLook::SOFT, Vec3::new(-20.0, 1.6, 2.0));
    assert!(!lights.iter().any(|l| l.drawn), "{lights:?}");
}

#[test]
fn from_outside_the_nearest_rooms_seen_cast_shadows() {
    let towards = Vec3::new(12.0, 1.6, 2.0);
    // Soft's spots cost a unit each: the three rooms seen all cast.
    let lights = from_the_street(&LampLook::SOFT, towards);
    for room in ["r0", "r1", "r2"] {
        assert!(
            lights
                .iter()
                .any(|l| l.room == room && l.drawn && l.shadows),
            "{room}: {lights:?}"
        );
    }
    // Plain's point light costs all three: the nearest room's casts.
    let lights = from_the_street(&LampLook::PLAIN, towards);
    let shadowed: Vec<&str> = lights
        .iter()
        .filter(|l| l.shadows)
        .map(|l| l.room.as_str())
        .collect();
    assert_eq!(shadowed, ["r0"]);
}

#[test]
fn a_window_light_stops_at_its_room_s_far_wall() {
    // A deep room, a shallow one and an L, each with windows on two sides.
    let l_room = Room::new("ell", [5.0, 2.6, 5.0])
        .with_outline(vec![
            [0.0, 0.0],
            [5.0, 0.0],
            [5.0, 2.0],
            [2.0, 2.0],
            [2.0, 5.0],
            [0.0, 5.0],
        ])
        .placed(Pose::at([20.0, 0.0, 0.0]));
    let spaces = AshlarSpaces {
        rooms: vec![
            Room::new("deep", [4.0, 2.6, 6.5]),
            Room::new("shallow", [5.0, 2.6, 1.9]).placed(Pose::at([10.0, 0.0, 0.0])),
            l_room,
        ],
        portals: vec![
            window_z("deep-front", -0.15, [1.0, 2.0], 0.9),
            window_z("shallow-front", -0.15, [11.0, 12.0], 0.9),
            window_z("ell-front", -0.15, [23.0, 24.0], 0.9),
            window_z("ell-back", 5.15, [20.5, 21.5], 0.9),
            // A door in an outside wall is not a window.
            window_z("deep-back-door", 6.65, [1.0, 2.0], 0.0),
        ],
    };
    let found = fixtures(&[], &spaces);
    let windows: Vec<&Fixture> = found
        .iter()
        .filter(|f| f.kind == FixtureKind::Window)
        .collect();
    assert_eq!(windows.len(), 4, "{windows:?}");
    // The way from each light to the far wall along its aim, flat.
    let depths = [
        6.5 - WINDOW_INSET,
        1.9 - WINDOW_INSET,
        2.0 - WINDOW_INSET,
        5.0 - WINDOW_INSET,
    ];
    for (window, depth) in windows.iter().zip(depths) {
        let flat = Vec3::new(window.aim.x, 0.0, window.aim.z).normalize();
        assert!(flat.dot(Vec3::Z).abs() > 0.999, "{window:?}");
        assert!(window.aim.y < -0.3, "tipped down: {window:?}");
        assert!(
            window.range <= depth + 0.2,
            "{window:?} reaches past {depth} m"
        );
        assert!(
            window.range >= depth.min(2.0),
            "{window:?} short of {depth} m"
        );
        assert!(
            spaces.rooms[window.room].contains(window.at.as_dvec3()),
            "{window:?} is not in its room"
        );
    }
}

/// An upstairs pendant's range ends short of the floor of the room under it,
/// so it does not light that floor and what stands low on it. It still
/// reaches the lower room's walls and tall furniture through the ceiling
/// when it casts no shadow; a range short of the lower room's ceiling would
/// leave its own floor, 2.15 m under the bulb, past its range too.
#[test]
fn a_lamp_s_range_ends_above_the_floor_below() {
    // A large room upstairs over two below, the storeys 2.9 m apart.
    let spaces = AshlarSpaces {
        rooms: vec![
            Room::new("s0-living", [4.0, 2.6, 8.0]),
            Room::new("s0-kitchen", [4.0, 2.6, 8.0]).placed(Pose::at([4.2, 0.0, 0.0])),
            Room::new("s1-bed", [8.2, 2.7, 8.0]).placed(Pose::at([0.0, 2.9, 0.0])),
            Room::new("s1-bath", [2.0, 2.7, 2.0]).placed(Pose::at([8.4, 2.9, 0.0])),
        ],
        portals: Vec::new(),
    };
    let found = fixtures(&pendants(&spaces), &spaces);
    let upstairs: Vec<&Fixture> = found
        .iter()
        .filter(|f| f.kind == FixtureKind::Pendant && f.at.y > 2.9)
        .collect();
    assert_eq!(upstairs.len(), 2);
    for pendant in upstairs {
        let above = pendant.at.y - 0.0;
        assert!(above >= 2.15 + 2.9 - 0.01, "{pendant:?}");
        assert!(pendant.range < above, "{pendant:?} reaches the floor below");
        assert!(
            pendant.range >= 3.0 || pendant.range > above - 0.1,
            "{pendant:?}"
        );
    }
    // The big room's pendant would reach past its floor below uncut.
    let bed = found
        .iter()
        .find(|f| f.kind == FixtureKind::Pendant && spaces.rooms[f.room].id == "s1-bed")
        .expect("the bedroom's pendant");
    let farthest = 4.1_f32.hypot(4.0).hypot(2.15) * 1.05;
    assert!(farthest > bed.at.y, "the test's room is big enough");
}

#[test]
fn lamps_are_warmer_than_daylight() {
    for look in [LampLook::SOFT, LampLook::HEAVY] {
        for (name, shine) in [
            ("pendant", look.pendant),
            ("lamp", look.lamp),
            ("candle", look.candle),
            ("hearth", look.hearth),
            ("range", look.range),
        ] {
            for [red, _, blue] in shine.colour {
                assert!(blue / red < 0.15, "{name}: {:?}", shine.colour);
            }
        }
        for [red, _, blue] in look.window.colour {
            assert!(blue / red > 1.0, "window: {:?}", look.window.colour);
        }
    }
}

#[test]
fn inside_a_house_its_other_storeys_lamps_stay_off_but_the_stairs() {
    let (mut app, _) = lighting(12.0, Vec3::new(1.5, 1.6, 1.5), Vec3::new(1.5, 1.6, 10.0));
    let place = |y: f64, x: f64| Pose::at([x, y, 0.0]);
    let rooms = vec![
        Room::new("s0-hall", [3.0, 2.6, 3.0]).placed(place(0.0, 0.0)),
        Room::new("s0-living", [3.0, 2.6, 3.0]).placed(place(0.0, 3.2)),
        Room::new("s1-bed", [3.0, 2.6, 3.0]).placed(place(2.9, 0.0)),
        Room::new("stair-1", [3.0, 2.6, 3.0]).placed(place(2.9, 3.2)),
    ];
    let spaces = AshlarSpaces {
        rooms,
        portals: Vec::new(),
    };
    let furniture = pendants(&spaces);
    house(&mut app, Vec3::ZERO, spaces, furniture);
    // A neighbour's upper room, outside this house, stays lit.
    let next = AshlarSpaces {
        rooms: vec![Room::new("next-door", [3.0, 2.6, 3.0])],
        portals: Vec::new(),
    };
    let furniture = pendants(&next);
    house(&mut app, Vec3::new(0.0, 2.9, 8.0), next, furniture);
    run(&mut app, 3);
    let mut drawn: Vec<String> = lit(&mut app)
        .into_iter()
        .filter(|l| l.drawn)
        .map(|l| l.room)
        .collect();
    drawn.sort();
    assert_eq!(drawn, ["next-door", "s0-hall", "s0-living", "stair-1"]);
}

#[test]
fn a_look_that_changes_a_spot_to_a_point_swaps_the_light() {
    let (mut app, _) = lighting(22.5, Vec3::new(1.2, 1.6, 1.5), Vec3::Z);
    furnished_room(&mut app, "hall", Vec3::ZERO);
    run(&mut app, 3);
    let spot = |app: &mut App| {
        lit(app)
            .into_iter()
            .find(|l| l.kind == FixtureKind::Pendant)
            .map(|l| (l.spot, l.drawn))
    };
    assert_eq!(spot(&mut app), Some((true, true)), "soft: a spot");
    app.insert_resource(Lamps(LampLook::PLAIN));
    run(&mut app, 3);
    assert_eq!(spot(&mut app), Some((false, true)), "plain: a point");
    let hearth = lit(&mut app)
        .into_iter()
        .find(|l| l.kind == FixtureKind::Hearth)
        .map(|l| l.drawn);
    assert_eq!(hearth, Some(false), "plain has no fires");
    app.insert_resource(Lamps(LampLook::SOFT));
    run(&mut app, 3);
    assert_eq!(spot(&mut app), Some((true, true)), "soft again");
}

/// A showcase fireplace, a part whose name ends `-hearth`, lights its room
/// as a household hearth does: a flickering spot over its ember bed,
/// pointing out of its opening, which faces the part's `-Z`. It casts no
/// shadow, so it does not scatter in haze; the room's lamp, which does,
/// does.
#[test]
fn a_fireplace_lights_its_room_as_a_hearth() {
    let (mut app, _) = lighting(21.0, Vec3::new(1.0, 1.6, 1.0), Vec3::new(3.0, 1.0, 3.0));
    let spaces = AshlarSpaces {
        rooms: vec![Room::new("parlour", [4.0, 2.8, 4.0])],
        portals: Vec::new(),
    };
    // Turned a quarter, its 0.56 m breast against the `x = 4` wall.
    let fireplace = CookedInstance {
        id: "parlour_hearth".into(),
        part: "cottage:parlour-hearth".into(),
        ..turned("parlour", "x", [3.44, 0.0, 2.0], FRAC_PI_2)
    };
    house(&mut app, Vec3::ZERO, spaces, vec![fireplace]);
    run(&mut app, 3);
    let lights = lit(&mut app);
    let fire = lights
        .iter()
        .find(|l| l.kind == FixtureKind::Hearth)
        .expect("the fireplace is lit as a hearth");
    assert!(fire.drawn && fire.spot, "{fire:?}");
    let wanted = Vec3::new(
        3.44 + integration_game::fixtures::FIREPLACE_FIRE[2],
        0.25,
        2.0,
    );
    assert!(fire.at.distance(wanted) < 1e-3, "{:?}", fire.at);
    assert!(
        fire.aim.x < -0.9,
        "out of the opening, into the room: {:?}",
        fire.aim
    );
    assert!(!fire.shadows);
    // By night the room's lamp casts the shadow and scatters; the fire does
    // neither.
    let scattering: Vec<FixtureKind> = app
        .world_mut()
        .query_filtered::<&RoomLight, With<bevy::light::VolumetricLight>>()
        .iter(app.world())
        .map(|light| light.fixture.kind)
        .collect();
    assert_eq!(scattering, [FixtureKind::Lamp]);
    assert!(
        lights
            .iter()
            .any(|l| l.kind == FixtureKind::Lamp && l.shadows)
    );
}

/// The metres from `p` to the box `min..max`, zero inside it.
fn gap_to(p: Vec3, min: Vec3, max: Vec3) -> f32 {
    (min - p).max(p - max).max(Vec3::ZERO).length()
}

/// The camera in `r0` of [`three_room_suite`] by night, looking through both
/// doors into `r1` and `r2`, in `plain`, whose pendants are point lights:
/// one shadow's worth, so only the camera's own pendant casts. The lamps of
/// `r1` and `r2` light nothing of each other or of `r0`.
///
/// Before the rule took in every seen room, `r1`'s pendant, 2 m from `r2`
/// and 4 m in range, lit `r2` through the wall between them.
#[test]
fn a_lamp_in_a_seen_room_stops_short_of_every_other_seen_room() {
    let (mut app, _) = lighting(22.5, Vec3::new(1.0, 1.6, 2.0), Vec3::new(12.0, 1.6, 2.0));
    app.insert_resource(Lamps(LampLook::PLAIN));
    let spaces = three_room_suite();
    let furniture = pendants(&spaces);
    house(&mut app, Vec3::ZERO, spaces, furniture);
    run(&mut app, 3);
    let lights = lit(&mut app);
    let boxes = [
        ("r0", Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 3.0, 4.0)),
        ("r1", Vec3::new(4.2, 0.0, 0.0), Vec3::new(8.2, 3.0, 4.0)),
        ("r2", Vec3::new(8.4, 0.0, 0.0), Vec3::new(12.4, 3.0, 4.0)),
    ];
    let drawn: Vec<&Lit> = lights.iter().filter(|l| l.drawn).collect();
    for room in ["r1", "r2"] {
        assert!(
            drawn.iter().any(|l| l.room == room && !l.shadows),
            "{room}'s pendant is drawn, unshadowed: {lights:?}"
        );
    }
    for light in drawn.iter().filter(|l| !l.shadows) {
        for (room, min, max) in boxes {
            if room == light.room {
                continue;
            }
            let gap = gap_to(light.at, min, max);
            assert!(
                light.range < gap,
                "{:?} in {} reaches {} m, past the {gap} m to the seen room {room}",
                light.kind,
                light.room,
                light.range
            );
        }
    }
}

/// A spot that casts its shadow is soft while the look gives its lamps a
/// radius, as `soft` and `heavy` do under the temporal lens, and hard in
/// `plain`, whose lamps have none. A spot with no shadow is never soft.
#[test]
fn a_shadowed_spot_is_soft_in_soft_and_hard_in_plain() {
    use ashlar_bevy::environment::AshlarSoftShadow;
    use integration_game::look::Look;
    for look in [Look::soft(), Look::plain()] {
        let (mut app, _) = lighting(22.5, Vec3::new(1.0, 1.6, 2.0), Vec3::new(12.0, 1.6, 2.0));
        // Plain's lamps would be points; the soft lamps make spots of them,
        // so the radius alone decides here.
        app.insert_resource(Lamps(LampLook::SOFT))
            .insert_resource(SoftLamps(look.lens.lamp_radius));
        let spaces = three_room_suite();
        let furniture = pendants(&spaces);
        house(&mut app, Vec3::ZERO, spaces, furniture);
        run(&mut app, 3);
        let mut soft = app
            .world_mut()
            .query::<(&RoomLight, Option<&SpotLight>, Option<&AshlarSoftShadow>)>();
        let found: Vec<(bool, Option<f32>)> = soft
            .iter(app.world())
            .filter_map(|(_, spot, soft)| {
                spot.map(|spot| (spot.shadow_maps_enabled, soft.map(|soft| soft.size)))
            })
            .collect();
        assert!(found.iter().any(|(shadows, _)| *shadows), "{found:?}");
        for (shadows, size) in &found {
            let wanted = if *shadows {
                look.lens.lamp_radius
            } else {
                None
            };
            assert_eq!(*size, wanted, "{}: shadows {shadows}", look.name);
        }
    }
    assert_eq!(Look::soft().lens.lamp_radius, Some(0.06));
    assert_eq!(Look::plain().lens.lamp_radius, None);
}

/// Each light of `room`: its kind, whether it is drawn and its reach.
fn lights_of(app: &mut App, room: &str) -> Vec<(FixtureKind, bool, f32)> {
    lit(app)
        .into_iter()
        .filter(|l| l.room == room)
        .map(|l| (l.kind, l.drawn, l.range))
        .collect()
}

/// A candle in the camera's room `r0`, its flame 0.5 m from `r1`, which a
/// cut short of `r1` would leave under half a metre and turn off. Turning
/// from the front door to the door into `r1`, which brings `r1` and `r2`
/// into view, and back again, changes none of `r0`'s lights on any frame:
/// none goes on or off and no reach moves.
#[test]
fn turning_toward_a_door_changes_no_light_of_the_camera_s_room() {
    let eye = Vec3::new(1.5, 1.6, 2.0);
    let (mut app, camera) = lighting(22.5, eye, Vec3::new(-10.0, 1.6, 2.0));
    let spaces = three_room_suite();
    let mut furniture = pendants(&spaces);
    furniture.push(placed("r0", "candle-on-chest", [3.7, 0.5, 1.94]));
    house(&mut app, Vec3::ZERO, spaces, furniture);
    run(&mut app, 3);
    let away = lights_of(&mut app, "r0");
    assert!(
        away.iter()
            .any(|&(kind, drawn, _)| kind == FixtureKind::Candle && drawn),
        "the candle is lit: {away:?}"
    );
    let turn = |app: &mut App, towards: Vec3| {
        *app.world_mut()
            .get_mut::<Transform>(camera)
            .expect("the camera") = Transform::from_translation(eye).looking_at(towards, Vec3::Y);
    };
    turn(&mut app, Vec3::new(12.0, 1.6, 2.0));
    for frame in 0..120 {
        run(&mut app, 1);
        assert_eq!(
            lights_of(&mut app, "r0"),
            away,
            "frame {frame} toward the door"
        );
    }
    assert!(
        lights_of(&mut app, "r1").iter().any(|&(_, drawn, _)| drawn),
        "the turn brought r1 into view"
    );
    turn(&mut app, Vec3::new(-10.0, 1.6, 2.0));
    for frame in 0..120 {
        run(&mut app, 1);
        assert_eq!(lights_of(&mut app, "r0"), away, "frame {frame} turned back");
    }
}

/// A candle in `r1`, its flame 1 m from `r2`, and the door between them
/// opened, which brings `r2` into view: the candle's reach eases down to its
/// cut over a few frames rather than snapping to it. Shut again, `r2` still
/// cuts it for [`lights::CUT_HOLD`], and then the reach eases back.
#[test]
fn a_cut_eases_in_and_holds_after_the_room_leaves_view() {
    let (mut app, _) = lighting(22.5, Vec3::new(1.5, 1.6, 2.0), Vec3::new(12.0, 1.6, 2.0));
    let spaces = three_room_suite();
    let mut furniture = pendants(&spaces);
    furniture.push(placed("r1", "candle-on-chest", [7.4, 0.5, 1.94]));
    let root = house(&mut app, Vec3::ZERO, spaces, furniture);
    let shut = |app: &mut App, shut: bool| {
        app.world_mut()
            .entity_mut(root)
            .insert(AshlarShutPortals(vec![false, false, shut, false]));
    };
    let candle = |app: &mut App| {
        let lights = lights_of(app, "r1");
        lights
            .iter()
            .find(|(kind, ..)| *kind == FixtureKind::Candle)
            .map(|&(_, drawn, reach)| {
                assert!(drawn, "the candle is lit: {lights:?}");
                reach
            })
            .expect("a candle in r1")
    };
    shut(&mut app, true);
    run(&mut app, 3);
    let whole = candle(&mut app);
    assert!(
        (whole - 2.0).abs() < 1e-3,
        "uncut while r2 is hidden: {whole}"
    );
    shut(&mut app, false);
    run(&mut app, 1);
    let first = candle(&mut app);
    assert!(
        first < whole && first > 1.8,
        "one frame on, eased, not snapped to the cut: {first}"
    );
    // Six time constants: within a fraction of a centimetre of 0.95.
    run(&mut app, 90);
    let cut = candle(&mut app);
    assert!((cut - 0.95).abs() < 0.01, "cut short of r2: {cut}");
    shut(&mut app, true);
    #[expect(clippy::cast_sign_loss, reason = "a hold of a second")]
    let frames = (lights::CUT_HOLD * 60.0).round() as usize;
    run(&mut app, frames - 6);
    let kept = candle(&mut app);
    assert!((kept - cut).abs() < 0.01, "held while r2 left view: {kept}");
    run(&mut app, 6 + 120);
    let back = candle(&mut app);
    assert!((back - whole).abs() < 0.01, "and eased back: {back}");
}
