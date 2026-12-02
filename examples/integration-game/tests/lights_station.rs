//! The station's light and air: what its fixtures are, how far a strip
//! reaches, how many lights a frame draws from each of its rooms, the
//! failing strip, the grow lights, what goes out with the breaker, the
//! vents' steam, the mister's mist, the
//! grow room's motes and the haze in each look.
//!
//! The tests over the cooked station read the files the content step
//! writes (`cargo run --release -p integration-content -- --place station`),
//! so they are ignored; run them with
//! `cargo test --release -p integration-game --test lights_station -- --ignored`.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a few rooms, in metres"
)]
use std::{collections::HashMap, path::Path};

use ashlar_bevy::{
    ashlar::{CookedBuilding, CookedInstance, Portal, Pose, Room, glam::DVec3},
    prelude::AshlarSpaces,
};
use bevy::{prelude::*, time::TimeUpdateStrategy, transform::TransformPlugin};
use integration_game::{
    ASSETS, SliceCamera,
    air::{self, AirLook, EffectKind, MIST_BAR, VENT_NOZZLE, effects, preset, station_haze},
    capture::SETTLE_STEPS,
    fixtures::{Fixture, STRIP_SPARE, cone_reach, fixtures, room_of},
    lights::{
        self, FixtureKind, LampLook, RoomFurniture, RoomLight, RoomLights, StationPower,
        cone_to_box, inside, station,
    },
    place::Place,
    sky::DayCycle,
};

/// A cooked station structure: its key, its placements and its spaces.
struct Cooked {
    key: String,
    instances: Vec<CookedInstance>,
    spaces: AshlarSpaces,
}

/// Every cooked structure of the station that has rooms, by key, as the
/// game reads them.
fn cooked_station() -> Vec<Cooked> {
    let dir = Path::new(ASSETS).join("station/world/structures");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| {
            panic!(
                "no cooked station in {} ({error}): run the content step with --place station",
                dir.display()
            )
        })
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "ashlar"))
        .collect();
    files.sort();
    let cooked: Vec<Cooked> = files
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).expect("the cooked file reads");
            let building = CookedBuilding::read(&bytes).expect("the cooked file decodes");
            let portals = building
                .portals
                .iter()
                .map(|portal| Portal {
                    id: portal.id.clone(),
                    instance: portal.instance.clone(),
                    element: portal.element.clone(),
                    corners: portal.corners.map(DVec3::from_array),
                    normal: DVec3::from_array(portal.normal),
                    storey: portal.storey,
                })
                .collect();
            Cooked {
                key: path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                instances: building.instances,
                spaces: AshlarSpaces {
                    rooms: building.rooms,
                    portals,
                },
            }
        })
        .filter(|cooked| !cooked.spaces.rooms.is_empty())
        .collect();
    for key in [
        "station-dock",
        "station-hab",
        "station-works",
        "station-bridge",
    ] {
        assert!(
            cooked.iter().any(|c| c.key == key),
            "{key} is not cooked in {}",
            dir.display()
        );
    }
    cooked
}

/// `point`, building frame, in `room`'s frame.
fn in_room(room: &Room, point: Vec3) -> Vec3 {
    room.pose
        .inverse()
        .transform_point(point.as_dvec3())
        .as_vec3()
}

/// The farthest a ray from `at` within `outer` of `aim` stays in `room`,
/// marched far finer than the fixtures march it: the room's far wall as the
/// strip's cone sees it.
fn far_wall(room: &Room, at: Vec3, aim: Vec3, outer: f32) -> f32 {
    let side = aim.any_orthonormal_vector();
    let up = aim.cross(side);
    let mut farthest: f32 = 0.0;
    for ring in 0..=24 {
        let off = outer * ring as f32 / 24.0;
        for spoke in 0..72 {
            let turn = std::f32::consts::TAU * spoke as f32 / 72.0;
            let way = aim * off.cos() + (side * turn.cos() + up * turn.sin()) * off.sin();
            let within = |t: f32| inside(room, in_room(room, at + way * t), 0.0);
            let mut t = 0.0;
            while t < 0.3 && !within(t) {
                t += 0.005;
            }
            if t >= 0.3 {
                continue;
            }
            while t < 12.0 && within(t) {
                t += 0.005;
            }
            farthest = farthest.max(t - 0.005);
        }
    }
    farthest
}

/// No strip of the cooked station lights past its room's far wall by more
/// than 0.15 m, the far wall taken over its whole spot cone. A strip casts
/// no shadow unless it is one of the few nearest the camera, so a reach
/// past the wall is light in the next room.
#[test]
#[ignore = "reads the cooked station"]
fn no_strip_reaches_past_its_rooms_far_wall() {
    let outer = station::STRIP.cone.expect("a strip is a spot").0;
    let mut strips = 0;
    for cooked in cooked_station() {
        for fixture in fixtures(&cooked.instances, &cooked.spaces) {
            if fixture.kind != FixtureKind::Strip {
                continue;
            }
            strips += 1;
            let room = &cooked.spaces.rooms[fixture.room];
            let wall = far_wall(room, fixture.at, fixture.aim, outer);
            assert!(
                fixture.range <= wall + 0.15,
                "{} {}: a strip at {} reaches {:.2} m, its cone leaves the room at {wall:.2} m",
                cooked.key,
                room.id,
                fixture.at,
                fixture.range
            );
        }
    }
    assert!(strips >= 20, "{strips} strips in the station");
}

/// Every room of the cooked station is lit by a strip or a panel of its
/// own, so none falls back to the lamp a house's room with no pendant gets:
/// every lamp in the station is a `light-lamp-` part.
#[test]
#[ignore = "reads the cooked station"]
fn every_station_room_has_its_own_strip_or_panel_and_no_fallback_lamp() {
    for cooked in cooked_station() {
        let lit = fixtures(&cooked.instances, &cooked.spaces);
        for (index, room) in cooked.spaces.rooms.iter().enumerate() {
            let own: Vec<&Fixture> = lit.iter().filter(|f| f.room == index).collect();
            assert!(
                own.iter().any(|f| matches!(
                    f.kind,
                    FixtureKind::Strip | FixtureKind::Panel | FixtureKind::Canopy
                )),
                "{} {} has no strip, panel or canopy lamp: {own:?}",
                cooked.key,
                room.id
            );
        }
        let lamps = lit.iter().filter(|f| f.kind == FixtureKind::Lamp).count();
        let reading = cooked
            .instances
            .iter()
            .filter(|i| i.id.contains("light-lamp-") && !i.id.contains('/'))
            .count();
        assert_eq!(
            lamps, reading,
            "{}: a lamp that is not a reading lamp",
            cooked.key
        );
    }
}

/// An app with the room lights in the station, its budget and the day
/// stopped at `hour`, and every cooked structure spawned at its place.
fn station_lights(cooked: &[Cooked], hour: f32) -> (App, Vec<Entity>) {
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
        .insert_resource(Place::Station)
        .insert_resource(StationPower::default())
        .add_plugins(lights::plugin)
        .insert_resource(RoomLights::station(false));
    let roots = cooked
        .iter()
        .map(|c| {
            app.world_mut()
                .spawn((
                    Transform::IDENTITY,
                    c.spaces.clone(),
                    RoomFurniture(c.instances.clone()),
                ))
                .id()
        })
        .collect();
    (app, roots)
}

/// What one light gives after the frames ran.
struct Drawn {
    kind: FixtureKind,
    root: Entity,
    room: String,
    lumens: f32,
}

fn drawn(app: &mut App) -> Vec<Drawn> {
    app.world_mut()
        .query::<(
            &RoomLight,
            &Visibility,
            Option<&PointLight>,
            Option<&SpotLight>,
        )>()
        .iter(app.world())
        .filter(|(_, visibility, ..)| **visibility != Visibility::Hidden)
        .map(|(light, _, point, spot)| Drawn {
            kind: light.fixture.kind,
            root: light.root,
            room: light.room.id.clone(),
            lumens: point.map_or(0.0, |p| p.intensity) + spot.map_or(0.0, |s| s.intensity),
        })
        .collect()
}

/// From the middle of every room of the cooked station, on both shifts,
/// the frame draws at most the station's 28 lights, no kind past its cap,
/// and the room the camera stands in is lit by a strip, a panel or a lamp
/// of its own.
#[test]
#[ignore = "reads the cooked station"]
fn from_every_room_the_station_draws_its_budget_and_lights_the_room() {
    let cooked = cooked_station();
    let budget = RoomLights::station(false);
    assert_eq!(budget.max, 28);
    assert_eq!(
        [budget.lamps, budget.glows, budget.guides, budget.windows],
        [12, 6, 4, 4]
    );
    assert!(budget.lamps + budget.glows + budget.guides + budget.windows <= budget.max);
    for hour in [10.0, 23.0] {
        let (mut app, roots) = station_lights(&cooked, hour);
        let camera = app
            .world_mut()
            .spawn((SliceCamera, Transform::default()))
            .id();
        for (c, root) in cooked.iter().zip(&roots) {
            for room in &c.spaces.rooms {
                let [x, _, z] = room.size;
                let middle = room
                    .pose
                    .transform_point(DVec3::new(x * 0.5, 1.6, z * 0.5))
                    .as_vec3();
                assert!(
                    inside(room, in_room(room, middle), 0.0),
                    "{} {}",
                    c.key,
                    room.id
                );
                let along = if x >= z { Vec3::X } else { Vec3::Z };
                let ahead = (room.pose.rotation * along.as_dvec3()).as_vec3();
                *app.world_mut()
                    .get_mut::<Transform>(camera)
                    .expect("a camera") =
                    Transform::from_translation(middle).looking_to(ahead, Vec3::Y);
                for _ in 0..4 {
                    app.update();
                }
                let lights = drawn(&mut app);
                assert!(
                    lights.len() <= budget.max,
                    "{} {} at {hour}: {} lights drawn",
                    c.key,
                    room.id,
                    lights.len()
                );
                let mut kinds: HashMap<usize, usize> = HashMap::new();
                for light in &lights {
                    let group = match light.kind {
                        FixtureKind::Strip | FixtureKind::Panel | FixtureKind::Lamp => 0,
                        FixtureKind::Glow | FixtureKind::Grow => 1,
                        FixtureKind::Guide => 2,
                        FixtureKind::Window => 3,
                        FixtureKind::Canopy => 4,
                        other => panic!("{} {}: a {other:?} in the station", c.key, room.id),
                    };
                    *kinds.entry(group).or_default() += 1;
                }
                let caps = [
                    budget.lamps,
                    budget.glows,
                    budget.guides,
                    budget.windows,
                    budget.canopies,
                ];
                for (group, count) in kinds {
                    assert!(
                        count <= caps[group],
                        "{} {} at {hour}: {count} of a kind capped at {}",
                        c.key,
                        room.id,
                        caps[group]
                    );
                }
                assert!(
                    lights.iter().any(|light| light.root == *root
                        && light.room == room.id
                        && light.lumens > 1.0
                        && matches!(
                            light.kind,
                            FixtureKind::Strip
                                | FixtureKind::Panel
                                | FixtureKind::Lamp
                                | FixtureKind::Canopy
                        )),
                    "{} {} at {hour}: no light of its own is drawn",
                    c.key,
                    room.id
                );
            }
        }
    }
}

/// A station kit placement with its own id and part.
fn kit(id: &str, part: &str, at: [f64; 3], yaw: f64) -> CookedInstance {
    CookedInstance {
        id: id.into(),
        part: part.into(),
        pose: Pose::at(at).rotated(ashlar_bevy::ashlar::glam::DQuat::from_rotation_y(yaw)),
        storey: None,
        palette: 0,
        replaces: Vec::new(),
        shadow: false,
    }
}

/// A viewport in the wall `z = z`, from `x0` to `x1`, its sill at `sill`.
fn viewport(z: f64, [x0, x1]: [f64; 2], sill: f64) -> Portal {
    Portal {
        id: "view".into(),
        instance: "wall".into(),
        element: "w".into(),
        corners: [
            DVec3::new(x0, sill, z),
            DVec3::new(x1, sill, z),
            DVec3::new(x1, sill + 0.8, z),
            DVec3::new(x0, sill + 0.8, z),
        ],
        normal: DVec3::Z,
        storey: Some(0),
    }
}

/// A cabin and a hydroponics room side by side, each with a viewport in its
/// north wall: the cabin lit by a strip, the hydroponics by a panel and a
/// grow light, a vent on the cabin's south wall and a mister in the
/// hydroponics.
fn cabin_and_hydro() -> (Vec<CookedInstance>, AshlarSpaces) {
    let cabin = Room::new("cabin-1", [3.6, 2.8, 4.0]);
    let mut hydro = Room::new("hydro", [6.0, 3.6, 7.0]);
    hydro.pose = Pose::at([4.0, 0.0, 0.0]);
    let spaces = AshlarSpaces {
        rooms: vec![cabin, hydro],
        portals: vec![
            viewport(4.15, [1.1, 2.5], 1.05),
            viewport(7.15, [6.0, 8.0], 1.0),
        ],
    };
    let instances = vec![
        kit(
            "light-strip-cabin-1-1",
            "station:light-strip",
            [1.8, 2.7, 3.9],
            0.0,
        ),
        kit("vent-cabin-1-1", "station:vent", [1.0, 1.6, 0.0], 0.0),
        kit(
            "light-panel-hydro-1",
            "station:light-panel",
            [7.0, 2.75, 3.5],
            0.0,
        ),
        kit(
            "light-glow-hydro-1",
            "station:grow-light",
            [7.0, 2.74, 2.0],
            0.6,
        ),
        kit(
            "mist-hydro-1",
            "station:mister",
            [6.0, 2.3, 6.7],
            std::f64::consts::PI,
        ),
    ];
    (instances, spaces)
}

/// A garden 28 m across under eleven canopy lamps, two rings of five and
/// one over the middle, with four strips on its north wall: the arboretum's
/// count, in one room so no portal decides what is seen.
fn garden() -> (Vec<CookedInstance>, AshlarSpaces) {
    let spaces = AshlarSpaces {
        rooms: vec![Room::new("garden", [28.0, 12.0, 28.0])],
        portals: Vec::new(),
    };
    let mut instances = Vec::new();
    for (ring, (radius, height, turn)) in [(5.2, 8.0, 18.0_f64), (10.4, 6.6, 54.0)]
        .into_iter()
        .enumerate()
    {
        for k in 0..5_u8 {
            let a = (turn + 72.0 * f64::from(k)).to_radians();
            instances.push(kit(
                &format!("light-canopy-{}", ring * 5 + usize::from(k) + 1),
                "station-arboretum:lamp",
                [14.0 + radius * a.cos(), height, 14.0 - radius * a.sin()],
                0.0,
            ));
        }
    }
    instances.push(kit(
        "light-canopy-11",
        "station-arboretum:lamp",
        [14.0, 9.4, 15.6],
        0.0,
    ));
    for k in 0..4 {
        instances.push(kit(
            &format!("light-strip-garden-{}", k + 1),
            "station:light-strip",
            [11.0 + 2.0 * f64::from(k), 2.7, 27.9],
            0.0,
        ));
    }
    (instances, spaces)
}

/// The lights of [`garden`] that are drawn, from under its east side: each
/// one's kind, where it is and its intensity.
fn garden_drawn(handheld: bool) -> Vec<(FixtureKind, Vec3, f32)> {
    let (instances, spaces) = garden();
    let cooked = [Cooked {
        key: "station-arboretum".into(),
        instances,
        spaces,
    }];
    let (mut app, _) = station_lights(&cooked, 10.0);
    app.insert_resource(RoomLights::station(handheld));
    app.world_mut().spawn((
        SliceCamera,
        Transform::from_xyz(24.0, 1.6, 14.0).looking_to(Vec3::NEG_X, Vec3::Y),
    ));
    for _ in 0..4 {
        app.update();
    }
    app.world_mut()
        .query::<(&RoomLight, &Visibility, Option<&SpotLight>)>()
        .iter(app.world())
        .filter(|(_, visibility, _)| **visibility != Visibility::Hidden)
        .map(|(light, _, spot)| {
            (
                light.fixture.kind,
                light.fixture.at,
                spot.map_or(0.0, |spot| spot.intensity),
            )
        })
        .collect()
}

/// A garden's canopy lamps are a kind of their own. On the desktop all
/// eleven are lit and the room's four strips with them, where one cap for
/// both lit twelve of the fifteen. On the handheld tier two canopies are lit
/// out of its five lamps, chosen to stand apart and not for being near, and
/// turned up for the nine left off.
#[test]
fn a_garden_s_canopy_lamps_leave_the_strips_their_slots() {
    let of = |lights: &[(FixtureKind, Vec3, f32)], kind: FixtureKind| -> Vec<(Vec3, f32)> {
        lights
            .iter()
            .filter(|(k, ..)| *k == kind)
            .map(|&(_, at, lumens)| (at, lumens))
            .collect()
    };
    let desktop = garden_drawn(false);
    assert_eq!(of(&desktop, FixtureKind::Canopy).len(), station::CANOPIES);
    assert_eq!(of(&desktop, FixtureKind::Strip).len(), 4);
    assert!(desktop.len() <= RoomLights::station(false).max);

    let budget = RoomLights::station(true);
    let handheld = garden_drawn(true);
    let canopies = of(&handheld, FixtureKind::Canopy);
    let strips = of(&handheld, FixtureKind::Strip);
    assert_eq!(canopies.len(), budget.canopies);
    assert_eq!(canopies.len() + strips.len(), budget.lamp_pool);
    assert!(handheld.len() <= budget.max);
    // The two stand across the garden from each other; the two nearest the
    // camera, on the east of the outer ring, are 12 m apart.
    let apart = canopies[0].0.distance(canopies[1].0);
    assert!(apart > 14.0, "the two lit canopies are {apart} m apart");
    // And each carries what the cap allows of the nine left off.
    let whole = of(&desktop, FixtureKind::Canopy)[0].1;
    for (at, lumens) in &canopies {
        let gain = lumens / whole;
        assert!(
            (gain - lights::CANOPY_MAKE_UP).abs() < 0.01,
            "the canopy at {at} is turned up {gain} times"
        );
    }

    // The choice is the lamps' own: plumb first, then the farthest away.
    let hung: Vec<(Vec3, Vec3)> = [[0.0, 8.0, 0.0], [9.0, 6.0, 0.0], [-4.0, 8.0, 0.0]]
        .into_iter()
        .map(|at| (Vec3::from_array(at), Vec3::NEG_Y))
        .chain([(
            Vec3::new(-9.0, 6.0, 0.0),
            Vec3::new(0.5, -1.0, 0.0).normalize(),
        )])
        .collect();
    assert_eq!(lights::spread(&hung, 2), vec![2, 1]);
    assert_eq!(lights::spread(&hung, 9).len(), 4);
    assert_eq!(lights::spread(&hung, 0), Vec::<usize>::new());
    assert!((lights::canopy_make_up(11, 11) - 1.0).abs() < 1e-6);
    assert!((lights::canopy_make_up(4, 2) - 2.0).abs() < 1e-6);
    assert!((lights::canopy_make_up(11, 2) - lights::CANOPY_MAKE_UP).abs() < 1e-6);
    assert!((lights::canopy_make_up(3, 0) - 1.0).abs() < 1e-6);
}

/// A room lit only by canopy lamps gets no fallback lamp of its own: the
/// arboretum's garden had a cabin's warm lamp hung in the middle of its dome.
#[test]
fn a_room_under_canopy_lamps_gets_no_lamp_of_its_own() {
    let (mut instances, spaces) = garden();
    instances.retain(|instance| instance.id.contains("light-canopy-"));
    let lit = fixtures(&instances, &spaces);
    assert_eq!(
        lit.iter().filter(|f| f.kind == FixtureKind::Canopy).count(),
        station::CANOPIES
    );
    assert!(lit.iter().all(|f| f.kind == FixtureKind::Canopy), "{lit:?}");
}

/// A spot is cut short of a seen room only where its cone meets the room:
/// the galley's panel, 2.8 m past the mess's box and 2.69 m over the deck,
/// is 2.8 m from the box but meets it only at its cone's rim, 2.8 / sin 1.0
/// m off with a cone of 1.0 rad, and nowhere above the deck with the
/// panel's own. A spot whose cone takes in the box's nearest point is cut
/// there, and one inside the box is cut to nothing.
#[test]
fn a_spot_is_cut_short_of_a_seen_room_only_where_its_cone_meets_it() {
    let mess = Room::new("mess", [8.4, 2.8, 6.0]);
    let panel = Vec3::new(11.2, 2.69, 2.0);
    let down = Vec3::NEG_Y;
    let wide = cone_to_box(&mess, panel, down, 1.0, 6.0);
    let rim = 2.8 / 1.0_f32.sin();
    assert!(wide > 2.8 + 0.4, "cut at {wide} m, the box's nearest point");
    assert!(
        (wide - rim).abs() < 0.05,
        "cut at {wide} m, not the rim's {rim}"
    );
    let (outer, _) = station::PANEL.cone.expect("a panel is a spot");
    assert!(
        cone_to_box(&mess, panel, down, outer, 6.0).is_infinite(),
        "the panel's own cone does not meet the mess above its deck"
    );
    let towards = Vec3::new(-1.0, -0.2, 0.0).normalize();
    let near = cone_to_box(&mess, panel, towards, 0.5, 6.0);
    assert!((near - 2.8).abs() < 1e-3, "aimed at it: {near}");
    let inside_it = cone_to_box(&mess, Vec3::new(4.0, 2.69, 3.0), down, 0.8, 6.0);
    assert!(inside_it.abs() < 1e-6, "inside the box: {inside_it}");
}

/// A `light-glow-hydro-` part is a grow light: a pink-white spot that
/// reaches the deck, and that counts against the glows' cap. Any other glow
/// is a screen's.
#[test]
fn a_hydroponics_glow_is_a_grow_light_and_counts_as_a_glow() {
    let (mut instances, spaces) = cabin_and_hydro();
    instances.push(kit(
        "light-glow-cabin-1-1",
        "station:light-glow",
        [3.0, 1.0, 1.0],
        0.0,
    ));
    let lit = fixtures(&instances, &spaces);
    let grow: Vec<&Fixture> = lit.iter().filter(|f| f.kind == FixtureKind::Grow).collect();
    assert_eq!(grow.len(), 1, "{lit:?}");
    assert_eq!(spaces.rooms[grow[0].room].id, "hydro");
    assert!((grow[0].range - station::GROW_RANGE).abs() < 1e-6);
    const { assert!(station::GROW_RANGE > 2.74, "a grow light reaches the deck") };
    assert_eq!(
        lit.iter().filter(|f| f.kind == FixtureKind::Glow).count(),
        1,
        "the cabin's screen is a glow"
    );
    for look in [LampLook::PLAIN, LampLook::SOFT, LampLook::HEAVY] {
        let [red, green, blue] = look.of(FixtureKind::Grow).colour[0];
        assert!(
            red > 0.95 && blue > green && green < red,
            "pink-white: red and blue over green"
        );
        assert!(green > 0.75, "green enough that a leaf reads green");
        assert!(
            look.of(FixtureKind::Grow).cone.is_some(),
            "a spot onto the tiers"
        );
        assert_ne!(look.of(FixtureKind::Grow), look.of(FixtureKind::Glow));
    }
    let budget = RoomLights::station(false);
    assert_eq!(budget.cap(FixtureKind::Grow), budget.cap(FixtureKind::Glow));
}

/// With the breaker thrown, a section's grow lights and reading lamps go out
/// with its strips and panels; only the guides burn, red. A grow light left
/// on is the brightest light in the works, seen by an eye opened for the dark.
#[test]
fn with_the_power_off_no_grow_light_strip_or_lamp_is_lit() {
    let (mut instances, spaces) = cabin_and_hydro();
    instances.push(kit(
        "light-lamp-cabin-1-1",
        "station:light-lamp",
        [0.6, 0.9, 3.4],
        0.0,
    ));
    instances.push(kit(
        "light-guide-hydro-1",
        "station:light-guide",
        [5.0, 0.1, 0.3],
        0.0,
    ));
    let cooked = [Cooked {
        key: "station-works".into(),
        instances,
        spaces,
    }];
    let (mut app, _) = station_lights(&cooked, 10.0);
    let camera = app
        .world_mut()
        .spawn((SliceCamera, Transform::default()))
        .id();
    app.update();
    // The roots carry no cooked file, so each light is given the works'.
    for mut light in app
        .world_mut()
        .query::<&mut RoomLight>()
        .iter_mut(app.world_mut())
    {
        light.structure = "station/world/structures/station-works.ashlar".into();
    }
    // From the cabin and from the hydroponics, which share no doorway.
    let seen = |app: &mut App| -> Vec<Drawn> {
        let mut out = Vec::new();
        for at in [Vec3::new(1.8, 1.6, 2.0), Vec3::new(7.0, 1.6, 3.5)] {
            *app.world_mut()
                .get_mut::<Transform>(camera)
                .expect("a camera") = Transform::from_translation(at).looking_to(Vec3::X, Vec3::Y);
            for _ in 0..4 {
                app.update();
            }
            out.extend(drawn(app));
        }
        out
    };
    let room_light = |kind| {
        matches!(
            kind,
            FixtureKind::Strip | FixtureKind::Panel | FixtureKind::Grow | FixtureKind::Lamp
        )
    };
    let lit = seen(&mut app);
    for kind in [
        FixtureKind::Grow,
        FixtureKind::Lamp,
        FixtureKind::Strip,
        FixtureKind::Panel,
    ] {
        assert!(
            lit.iter().any(|l| l.kind == kind && l.lumens > 1.0),
            "with the power on a {kind:?} is lit"
        );
    }
    app.insert_resource(StationPower {
        works: false,
        hab: false,
    });
    let lit = seen(&mut app);
    let on: Vec<(FixtureKind, &str, f32)> = lit
        .iter()
        .filter(|l| room_light(l.kind) && l.lumens > 0.0)
        .map(|l| (l.kind, l.room.as_str(), l.lumens))
        .collect();
    assert!(on.is_empty(), "lit with the power off: {on:?}");
    assert!(
        lit.iter()
            .any(|l| l.kind == FixtureKind::Guide && l.lumens > 1.0),
        "the guides burn red"
    );
}

/// The fourth strip of the works' corridor drops out in about one burst of
/// three steps in fifty, on the clock's steps alone. Every still is taken
/// with the clock held at [`SETTLE_STEPS`], where it is lit, and only that
/// strip is marked failing.
#[test]
fn the_failing_strip_drops_out_two_in_a_hundred_steps_and_is_lit_in_a_still() {
    let steps = 600_000_u64;
    let out = (0..steps).filter(|&s| station::fault(s) < 1.0).count();
    let share = out as f64 / steps as f64;
    assert!((0.015..=0.025).contains(&share), "{share}");
    // In bursts, not single steps.
    let starts = (1..steps)
        .filter(|&s| station::fault(s) < 1.0 && station::fault(s - 1) >= 1.0)
        .count();
    assert!(out >= 3 * starts - 3, "{out} dark steps in {starts} bursts");
    assert!((station::fault(u64::from(SETTLE_STEPS)) - 1.0).abs() < 1e-6);
    let dim = (0..steps).map(station::fault).fold(1.0_f32, f32::min);
    assert!((dim - station::FAULT_DIM).abs() < 1e-6 && dim < 0.2);
    // Only the one strip is marked.
    let corridor = Room::new("corridor", [13.4, 2.8, 2.4]);
    let spaces = AshlarSpaces {
        rooms: vec![corridor],
        portals: Vec::new(),
    };
    let lit = fixtures(
        &[
            kit(
                station::FAULTY_STRIP.1,
                "station:light-strip",
                [6.0, 2.7, 0.3],
                0.0,
            ),
            kit(
                "light-strip-corridor-3",
                "station:light-strip",
                [3.0, 2.7, 0.3],
                0.0,
            ),
            kit(
                "light-panel-corridor-4",
                "station:light-panel",
                [9.0, 2.7, 1.2],
                0.0,
            ),
        ],
        &spaces,
    );
    let marked: Vec<FixtureKind> = lit.iter().filter(|f| f.fault).map(|f| f.kind).collect();
    assert_eq!(marked, [FixtureKind::Strip], "{lit:?}");
}

/// A strip's reach ends where its cone leaves its room: in a cabin 3.6 by
/// 4 m it reaches less than the station's longest, and no more than the
/// spare past what its cone takes in.
#[test]
fn a_cabin_strip_stops_at_its_cabin_s_far_wall() {
    let (instances, spaces) = cabin_and_hydro();
    let lit = fixtures(&instances, &spaces);
    let strip = lit
        .iter()
        .find(|f| f.kind == FixtureKind::Strip)
        .expect("the cabin's strip");
    let room = &spaces.rooms[strip.room];
    let outer = station::STRIP.cone.expect("a spot").0;
    let reach = cone_reach(room, strip.at, strip.aim, outer);
    assert!(reach > 3.0, "{reach}");
    assert!(
        (strip.range - (reach + STRIP_SPARE).min(6.0)).abs() < 1e-5,
        "{strip:?}"
    );
    assert!(strip.range <= far_wall(room, strip.at, strip.aim, outer) + 0.15);
    assert!(strip.range < 6.0, "{strip:?}");
}

/// A vent steams out of its nozzle, a mister mists under its bar, and of
/// two station rooms with viewports only the grow room has motes, lit by
/// its lamps and not by the sun.
#[test]
fn vents_steam_misters_mist_and_only_the_grow_room_has_motes() {
    let (instances, spaces) = cabin_and_hydro();
    let made = effects(&instances, &spaces);
    let kinds: Vec<EffectKind> = made.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [EffectKind::Steam, EffectKind::Mist, EffectKind::GrowMotes],
        "{made:?}"
    );
    let steam = made[0];
    assert!((steam.at - Vec3::new(1.0, 1.6, VENT_NOZZLE[2])).length() < 1e-5);
    assert!((steam.aim - Vec3::Z).length() < 1e-5, "out of the wall");
    assert_eq!(steam.room, room_of(&spaces.rooms, steam.at));
    let mist = made[1];
    assert!((mist.at - Vec3::new(6.0, 2.3 + MIST_BAR[1], 6.7)).length() < 1e-4);
    assert_eq!(mist.room, Some(1));
    let motes = made[2];
    assert_eq!(motes.room, Some(1), "the grow room's");
    assert!(motes.at.y + motes.extent.y * 0.5 <= air::GROW_MOTES_TOP + 1e-4);
    let grow = preset(EffectKind::GrowMotes, motes.extent);
    let house = preset(EffectKind::Motes, motes.extent);
    assert!(grow.light.sun.abs() < 1e-6 && grow.light.lamps >= 8.0 * house.light.lamps);
    // A house's room with a window keeps its motes.
    let mut house_room = spaces.clone();
    house_room.rooms.truncate(1);
    house_room.portals.truncate(1);
    let dusty = effects(&[], &house_room);
    assert_eq!(
        dusty.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [EffectKind::Motes]
    );
}

/// Steam leaves level and rises about 0.6 m by the end of its life, and
/// mist sinks: the presets' own motion, integrated without the noise.
#[test]
fn steam_rises_about_six_tenths_and_mist_sinks() {
    let rise = |kind: EffectKind| {
        let effect = preset(kind, Vec3::new(1.0, 0.0, 0.04));
        let speed = f32::midpoint(effect.speed[0], effect.speed[1]);
        let mut velocity = effect.direction * speed;
        let mut at = Vec3::ZERO;
        let dt = 1.0 / 240.0;
        let mut t = 0.0;
        while t < effect.lifetime[1] {
            velocity += (effect.acceleration - velocity * effect.drag) * dt;
            at += velocity * dt;
            t += dt;
        }
        (at, effect)
    };
    let (steam, made) = rise(EffectKind::Steam);
    assert!((0.45..=0.8).contains(&steam.y), "steam rises {steam}");
    assert!(steam.z > 0.2 && steam.z < 1.0, "and drifts out {steam}");
    assert!(made.wind.abs() < 1e-6, "no wind indoors");
    assert!(made.lifetime[1] <= 2.5, "a short life");
    let (mist, made) = rise(EffectKind::Mist);
    assert!(mist.y < -0.2, "mist sinks {mist}");
    assert!(
        made.lifetime[0] > 3.0 && made.speed[1] < 0.3,
        "slow and long"
    );
    assert!(made.colour[0].blue > made.colour[0].red, "cool");
}

/// The station's haze is none in `plain`, 0.010 a metre in `soft` and
/// 0.018 in `heavy`, the same on both shifts.
#[test]
fn the_station_haze_is_none_in_plain_and_thickest_in_heavy() {
    let densities: Vec<f32> = [AirLook::PLAIN, AirLook::SOFT, AirLook::HEAVY]
        .iter()
        .map(|air| station_haze(air).density)
        .collect();
    assert!(densities[0].abs() < 1e-9, "{densities:?}");
    assert!((densities[1] - 0.010).abs() < 1e-6, "{densities:?}");
    assert!((densities[2] - 0.018).abs() < 1e-6, "{densities:?}");
}
