//! The station's devices headless, over made-up roots as `tests/play.rs`
//! builds them: the airlock's interlock and its cycle's length, a locker
//! searched for the bridge card, the card lock, the consoles, the breaker,
//! and a door's panel. Roots are named by `Name`, which stands in for an
//! asset's stem.
use std::{sync::Arc, time::Duration};

use ashlar_bevy::{
    ashlar::{Axis, CookedBuilding, CookedInstance, JointKind, Pose, prop::PropCollider},
    prelude::{
        AshlarBroken, AshlarCollider, AshlarColliders, AshlarJoint, AshlarJointColliders,
        AshlarSpawned, AshlarThing,
    },
};
use bevy::{math::DVec3, prelude::*, time::TimeUpdateStrategy, transform::TransformPlugin};
use integration_game::{
    SliceCamera,
    colliders::{self, Player},
    lights::{RoomFurniture, StationPower},
    place::Place,
    play::{
        Act, Inventory, Locks, Panel, PanelAction, PanelKind, PlayPlugin, Say, Target,
        station::{self, AIRLOCK_DOORS, AirlockBeacon, AirlockVent, CYCLE, KEYCARD, console_text},
        stills, texts,
    },
    sky::DayCycle,
    view,
};

/// Every `Say` line and vent puff so far.
#[derive(Resource, Default)]
struct Heard {
    said: Vec<String>,
    vents: Vec<String>,
}

fn hear(
    mut said: MessageReader<Say>,
    mut vents: MessageReader<AirlockVent>,
    mut heard: ResMut<Heard>,
) {
    heard.said.extend(said.read().map(|say| say.0.clone()));
    heard
        .vents
        .extend(vents.read().map(|vent| vent.vent.clone()));
}

/// The walker, its view and the play layer at 60 Hz in the station, with no
/// HUD, over a flat field at the deck.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / 60.0,
        )))
        .insert_resource(Place::Station)
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<DayCycle>()
        .init_resource::<Heard>()
        .add_message::<AshlarBroken>()
        .add_plugins((colliders::plugin, view::plugin, PlayPlugin { hud: false }))
        .add_systems(Last, hear);
    app.world_mut().spawn((SliceCamera, Transform::default()));
    app.world_mut().spawn((
        Transform::default(),
        AshlarColliders {
            parts: Arc::from(Vec::new()),
            root: Arc::from(vec![PropCollider::HeightField {
                origin: DVec3::new(-32.0, 0.0, -32.0),
                cell_size: [1.0, 1.0],
                cols: 65,
                rows: 65,
                heights: vec![0.0; 65 * 65],
            }]),
        },
        AshlarSpawned,
    ));
    app
}

/// A player standing at `[x, z]` on the deck, turned to `yaw` and pitched by
/// `pitch`.
fn player(app: &mut App, at: [f32; 2], yaw: f32, pitch: f32) {
    let mut player = Player::at(at, yaw);
    player.landing = None;
    player.walker.pitch = pitch;
    app.world_mut().spawn((player, Transform::default()));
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

fn proxy(instance: &str, element: &str, min: Vec3, max: Vec3) -> AshlarCollider {
    AshlarCollider {
        instance: instance.into(),
        element: element.into(),
        vertices: corners(min, max),
    }
}

/// A building root named `structure` at the origin with these proxies.
fn root(app: &mut App, structure: &str, parts: Vec<AshlarCollider>) -> Entity {
    app.world_mut()
        .spawn((
            Name::new(structure.to_owned()),
            Transform::default(),
            AshlarColliders {
                parts: Arc::from(parts),
                root: Arc::from(Vec::new()),
            },
            AshlarSpawned,
        ))
        .id()
}

/// A joint `id` of `kind` under `parent`, its pivot at `at`, shut, with
/// `proxies` moving with it in its own frame.
fn joint(
    app: &mut App,
    parent: Entity,
    id: &str,
    kind: JointKind,
    at: Vec3,
    proxies: Vec<AshlarCollider>,
) -> Entity {
    app.world_mut()
        .spawn((
            AshlarJoint {
                id: id.into(),
                kind,
                rest: Transform::from_translation(at),
                position: 0.0,
                target: 0.0,
                speed: 1.5,
                driven: true,
                closes: vec![0],
            },
            AshlarJointColliders(Arc::from(proxies)),
            Transform::from_translation(at),
            ChildOf(parent),
        ))
        .id()
}

/// A bulkhead's two leaves, `{instance}/leaf-a` and `leaf-b`, sliding along
/// X from a pivot at `at`; with `solid` they are a 1.6 m leaf face across
/// the view, 2.2 m tall.
fn leaves(app: &mut App, parent: Entity, instance: &str, at: Vec3, solid: bool) -> [Entity; 2] {
    [("leaf-a", [-0.85, 0.0]), ("leaf-b", [0.0, 0.85])].map(|(leaf, range)| {
        let proxies = if solid {
            let (low, high) = if range[0] < 0.0 {
                (-0.8, 0.0)
            } else {
                (0.0, 0.8)
            };
            vec![proxy(
                leaf,
                leaf,
                Vec3::new(low, 0.0, -0.03),
                Vec3::new(high, 2.2, 0.03),
            )]
        } else {
            Vec::new()
        };
        joint(
            app,
            parent,
            &format!("{instance}/{leaf}"),
            JointKind::Slider {
                axis: Axis::X,
                range,
            },
            at,
            proxies,
        )
    })
}

fn tap(app: &mut App, key: KeyCode) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
    app.update();
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.release(key);
    keys.clear();
}

fn run(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

fn aimed(app: &App) -> Option<(Entity, String, Option<Act>)> {
    app.world()
        .resource::<Target>()
        .0
        .as_ref()
        .map(|aimed| (aimed.entity, aimed.thing.name.clone(), aimed.thing.act))
}

fn target_of(app: &App, entity: Entity) -> f32 {
    app.world()
        .get::<AshlarJoint>(entity)
        .map_or(f32::NAN, |joint| joint.target)
}

fn open(app: &App, door: &[Entity; 2]) -> bool {
    door.iter().any(|&leaf| target_of(app, leaf).abs() > 1e-6)
}

fn said(app: &App) -> Vec<String> {
    app.world().resource::<Heard>().said.clone()
}

fn placed(id: &str, pose: Pose) -> CookedInstance {
    CookedInstance {
        id: id.into(),
        part: id.into(),
        pose,
        storey: None,
        palette: 0,
        replaces: Vec::new(),
        shadow: false,
    }
}

/// The yaw that looks along world `(dx, dz)`, as the capture's.
fn facing(dx: f32, dz: f32) -> f32 {
    (-dx).atan2(-dz)
}

/// The dock's airlock as the content places it: the inner door at x −10.5,
/// the outer at −14, the cycle panel on the north wall at x −11.1 facing
/// south, two vents and the beacon. Answers the root and the two doors'
/// leaves, inner first.
fn airlock(app: &mut App) -> (Entity, [[Entity; 2]; 2]) {
    let dock = root(app, "station-dock", Vec::new());
    let south = Pose::at([-11.1, 1.3, 1.8])
        .rotated(bevy::math::DQuat::from_rotation_y(std::f64::consts::PI));
    app.world_mut().entity_mut(dock).insert(RoomFurniture(vec![
        placed(station::AIRLOCK_PANEL, south),
        placed(
            "airlock-panel-outer",
            Pose::at([-13.35, 1.3, 1.8])
                .rotated(bevy::math::DQuat::from_rotation_y(std::f64::consts::PI)),
        ),
        placed("vent-airlock-1", Pose::at([-13.35, 2.2, 1.8])),
        placed("vent-airlock-2", Pose::at([-13.35, 2.2, -1.8])),
        placed(station::AIRLOCK_BEACON, Pose::at([-12.25, 2.7, -0.6])),
    ]));
    let inner = leaves(
        app,
        dock,
        AIRLOCK_DOORS[0],
        Vec3::new(-10.5, 0.0, 0.0),
        false,
    );
    let outer = leaves(
        app,
        dock,
        AIRLOCK_DOORS[1],
        Vec3::new(-14.0, 0.0, 0.0),
        false,
    );
    (dock, [inner, outer])
}

/// A player in the airlock looking at its cycle panel's button.
fn at_the_panel(app: &mut App) {
    // The eye is 1.65 over the feet at (−11.1, 0.6); the button is at
    // (−11.1, 1.4, 1.75).
    player(app, [-11.1, 0.6], facing(0.0, 1.0), (-0.25f32).atan2(1.15));
}

#[test]
fn the_airlock_never_opens_both_doors_and_cycles_in_four_seconds() {
    let mut app = app();
    let (dock, [inner, outer]) = airlock(&mut app);
    at_the_panel(&mut app);
    run(&mut app, 3);
    assert!(
        open(&app, &inner),
        "it stands open to the dock, where the player came from"
    );
    assert!(!open(&app, &outer));
    assert_eq!(
        aimed(&app),
        Some((dock, "Cycle panel".to_owned(), None)),
        "the crosshair is on the panel's button"
    );

    // 600 frames: two cycles, each started from the panel.
    let mut opened: Vec<(usize, usize)> = Vec::new();
    let mut pressed_at = Vec::new();
    let mut lit_while_cycling = false;
    let mut was = [open(&app, &inner), open(&app, &outer)];
    for frame in 0..600 {
        if frame == 10 || frame == 300 {
            pressed_at.push(frame);
            tap(&mut app, KeyCode::KeyE);
        } else {
            app.update();
        }
        let now = [open(&app, &inner), open(&app, &outer)];
        assert!(!(now[0] && now[1]), "frame {frame}: both doors open");
        for door in 0..2 {
            if now[door] && !was[door] {
                opened.push((door, frame));
            }
        }
        was = now;
        let beacons = app
            .world_mut()
            .query::<&AirlockBeacon>()
            .iter(app.world())
            .count();
        let cycling = app.world().resource::<station::Airlock>().cycle.is_some();
        if cycling {
            lit_while_cycling |= beacons == 1;
        } else if frame > 12 {
            assert_eq!(beacons, 0, "frame {frame}: the beacon outlived its cycle");
        }
    }
    assert_eq!(
        opened.iter().map(|(door, _)| *door).collect::<Vec<_>>(),
        vec![1, 0],
        "the outer door, then the inner"
    );
    #[allow(clippy::cast_precision_loss, reason = "a few hundred frames")]
    for ((_, at), pressed) in opened.iter().zip(&pressed_at) {
        let seconds = (at - pressed) as f32 / 60.0;
        assert!(
            (seconds - CYCLE).abs() <= 1.5 / 60.0,
            "a cycle took {seconds} s"
        );
    }
    assert!((CYCLE - 4.0).abs() < f32::EPSILON, "the cycle is 4.0 s");
    assert!(lit_while_cycling, "the beacon pulses while it cycles");
    let heard = app.world().resource::<Heard>();
    assert_eq!(
        heard.vents.len(),
        8,
        "each cycle puffs both vents twice: {:?}",
        heard.vents
    );
    assert_eq!(
        heard
            .said
            .iter()
            .filter(|line| line.contains("Air hisses from the vents"))
            .count(),
        2
    );
    assert_eq!(
        heard
            .said
            .iter()
            .filter(|line| *line == "The airlock opens.")
            .count(),
        2
    );
}

#[test]
fn the_pulse_is_one_a_second_and_e_on_an_airlock_leaf_is_refused() {
    assert!((station::pulse(0.0) - 1.0).abs() < 1e-6);
    assert!(station::pulse(0.5) < 1e-6);
    assert!((station::pulse(1.0) - 1.0).abs() < 1e-5);

    let mut app = app();
    let dock = root(&mut app, "station-dock", Vec::new());
    let inner = leaves(
        &mut app,
        dock,
        AIRLOCK_DOORS[0],
        Vec3::new(0.0, 0.0, -2.0),
        true,
    );
    let outer = leaves(
        &mut app,
        dock,
        AIRLOCK_DOORS[1],
        Vec3::new(0.0, 0.0, -9.0),
        false,
    );
    player(&mut app, [0.0, 0.0], 0.0, 0.0);
    run(&mut app, 3);
    let aimed_at = aimed(&app).expect("the leaf is in reach");
    assert_eq!((aimed_at.1.as_str(), aimed_at.2), ("Airlock door", None));
    let before = [open(&app, &inner), open(&app, &outer)];
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 2);
    assert!(said(&app).contains(&"Use the cycle panel.".to_owned()));
    assert_eq!([open(&app, &inner), open(&app, &outer)], before);
}

/// A loose locker `id` under `building`, its carcass a box 2 m ahead at eye
/// height, with two doors on hinges.
fn locker(app: &mut App, building: Entity, id: &str) -> [Entity; 2] {
    let thing = app
        .world_mut()
        .spawn((
            AshlarThing {
                id: id.into(),
                kind: station::LOCKER.into(),
                class: "furniture".into(),
                tags: vec!["container".into()],
                room: Some("cabin-1".into()),
            },
            Name::new(id.to_owned()),
            Transform::default(),
            AshlarColliders {
                parts: Arc::from(vec![proxy(
                    "thing",
                    "carcass",
                    Vec3::new(-0.4, 0.0, -2.5),
                    Vec3::new(0.4, 1.9, -2.0),
                )]),
                root: Arc::from(Vec::new()),
            },
            AshlarSpawned,
            ChildOf(building),
        ))
        .id();
    [0u8, 1].map(|k| {
        joint(
            app,
            thing,
            &format!("thing/door-{k}"),
            JointKind::Hinge {
                axis: Axis::Y,
                limits: [0.0, 1.9],
            },
            Vec3::new(-0.4 + 0.4 * f32::from(k), 0.0, -2.0),
            Vec::new(),
        )
    })
}

#[test]
fn the_engineers_locker_is_searched_for_the_bridge_card() {
    let mut app = app();
    let hab = root(&mut app, "station-hab", Vec::new());
    let [first, second] = locker(&mut app, hab, "cabin-1/locker");
    player(&mut app, [0.0, 0.0], 0.0, 0.0);
    run(&mut app, 3);
    let aimed_at = aimed(&app).expect("the locker is in reach");
    assert_eq!(
        (aimed_at.1.as_str(), aimed_at.2),
        ("Engineer's locker", Some(Act::Search))
    );
    tap(&mut app, KeyCode::KeyE);
    let state = "station-hab@0,0/cabin-1/locker";
    assert_eq!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Container {
            state: state.to_owned(),
            name: "Engineer's locker".to_owned()
        })
    );
    app.update();
    assert!(target_of(&app, first) > 1.0, "its first door swung open");
    assert!(target_of(&app, second).abs() < 1e-6);
    app.world_mut().write_message(PanelAction::TakeAll);
    app.update();
    let carried = app.world().resource::<Inventory>().0.clone();
    assert_eq!(carried.count(KEYCARD), 1, "{carried:?}");
    assert_eq!(carried.count("ration"), 1);
    assert_eq!(carried.count("slate"), 1);
    tap(&mut app, KeyCode::Escape);
    app.update();
    assert!(
        target_of(&app, first).abs() < 1e-6,
        "it shut with the panel"
    );

    // A suit locker in the dock holds a tool.
    let mut app = crate::app();
    let dock = root(&mut app, "station-dock", Vec::new());
    locker(&mut app, dock, "airlock/lockers-n");
    player(&mut app, [0.0, 0.0], 0.0, 0.0);
    run(&mut app, 3);
    tap(&mut app, KeyCode::KeyE);
    app.world_mut().write_message(PanelAction::TakeAll);
    app.update();
    assert_eq!(app.world().resource::<Inventory>().0.count("tool"), 1);
}

#[test]
fn the_bridge_bulkhead_refuses_without_the_card_and_opens_with_it() {
    let mut app = app();
    let works = root(&mut app, "station-works", Vec::new());
    let [a, b] = leaves(
        &mut app,
        works,
        "door-bulkhead-east",
        Vec3::new(0.0, 0.0, -2.0),
        true,
    );
    // The recipe would start it open; a locked door is shut as it spawns.
    app.world_mut().get_mut::<AshlarJoint>(a).expect("a").target = -0.85;
    player(&mut app, [0.3, 0.0], 0.0, 0.0);
    run(&mut app, 3);
    assert!(target_of(&app, a).abs() < 1e-6, "shut as it spawned");
    assert_eq!(
        aimed(&app).map(|t| (t.1, t.2)),
        Some(("Bridge bulkhead".to_owned(), Some(Act::Locked)))
    );
    tap(&mut app, KeyCode::KeyE);
    assert!(said(&app).contains(&"Locked.".to_owned()));
    assert!(target_of(&app, a).abs() < 1e-6 && target_of(&app, b).abs() < 1e-6);

    app.world_mut()
        .resource_mut::<Inventory>()
        .0
        .add(KEYCARD, 1);
    app.update();
    assert_eq!(aimed(&app).and_then(|t| t.2), Some(Act::Open));
    tap(&mut app, KeyCode::KeyE);
    assert!(
        (target_of(&app, a) + 0.85).abs() < 1e-6 && (target_of(&app, b) - 0.85).abs() < 1e-6,
        "both leaves open"
    );
    assert!(
        app.world()
            .resource::<Locks>()
            .unlocked
            .contains("station-works@0,0/door-bulkhead-east")
    );
    assert!(
        said(&app).iter().any(|line| line.contains("card reader")),
        "{:?}",
        said(&app)
    );
    assert!(!said(&app).iter().any(|line| line.contains("iron key")));
}

#[test]
fn a_console_opens_its_text() {
    for (id, text) in [
        ("console-dock-1", "dock-log"),
        ("console-engineering-1", "shift-log"),
        ("console-hydro-1", "hydro-schedule"),
        ("console-bridge-3", "orbital-note"),
        ("console-galley-1", "galley-menu"),
    ] {
        assert_eq!(console_text(id), Some(text), "{id}");
        assert!(texts::text(text).is_some(), "{text} is written");
    }
    assert_eq!(console_text("console-mess-1"), None);
    assert_eq!(console_text("cabin-1/locker"), None);
    let log = texts::text("shift-log").expect("the shift log").body;
    assert!(log.contains("bridge card") && log.contains("locker"));

    // A loose console, as the content step writes one.
    let mut app = app();
    let dock = root(&mut app, "station-dock", Vec::new());
    app.world_mut().spawn((
        AshlarThing {
            id: "console-dock-1".into(),
            kind: "console".into(),
            class: "furniture".into(),
            tags: Vec::new(),
            room: Some("dock".into()),
        },
        Name::new("console-dock-1"),
        Transform::default(),
        AshlarColliders {
            parts: Arc::from(vec![proxy(
                "thing",
                "desk",
                Vec3::new(-0.7, 0.0, -2.3),
                Vec3::new(0.7, 1.8, -1.9),
            )]),
            root: Arc::from(Vec::new()),
        },
        AshlarSpawned,
        ChildOf(dock),
    ));
    player(&mut app, [0.0, 0.0], 0.0, 0.0);
    run(&mut app, 3);
    assert_eq!(aimed(&app).map(|t| t.2), Some(Some(Act::Read("dock-log"))));
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Read("dock-log"))
    );

    // One merged into its room is read by its proxy.
    let mut app = crate::app();
    root(
        &mut app,
        "station-hab",
        vec![proxy(
            "console-galley-1",
            "body",
            Vec3::new(-0.3, 1.2, -2.1),
            Vec3::new(0.3, 2.0, -1.9),
        )],
    );
    player(&mut app, [0.0, 0.0], 0.0, 0.0);
    run(&mut app, 3);
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Read("galley-menu"))
    );
}

#[test]
fn the_breaker_flips_station_power() {
    let mut app = app();
    let works = root(
        &mut app,
        "station-works",
        vec![proxy(
            station::BREAKER,
            "cabinet",
            Vec3::new(-0.3, 1.0, -2.2),
            Vec3::new(0.3, 1.9, -2.0),
        )],
    );
    let lever = joint(
        &mut app,
        works,
        "breaker-works/breaker",
        JointKind::Hinge {
            axis: Axis::X,
            limits: [0.0, 1.2],
        },
        Vec3::new(0.0, 1.42, -1.98),
        Vec::new(),
    );
    app.world_mut()
        .get_mut::<AshlarJoint>(lever)
        .expect("lever")
        .closes = Vec::new();
    player(&mut app, [0.0, 0.0], 0.0, 0.0);
    run(&mut app, 3);
    let power = |app: &App| *app.world().resource::<StationPower>();
    assert_eq!(
        power(&app),
        StationPower {
            works: true,
            hab: true
        }
    );
    assert_eq!(
        aimed(&app),
        Some((lever, "Breaker".to_owned(), Some(Act::Open)))
    );
    tap(&mut app, KeyCode::KeyE);
    app.update();
    assert!((target_of(&app, lever) - 1.2).abs() < 1e-6, "thrown");
    assert_eq!(
        power(&app),
        StationPower {
            works: false,
            hab: false
        }
    );
    assert!(
        said(&app)
            .iter()
            .any(|line| line.contains("emergency light"))
    );
    tap(&mut app, KeyCode::KeyE);
    app.update();
    assert_eq!(
        power(&app),
        StationPower {
            works: true,
            hab: true
        }
    );
}

#[test]
fn a_panel_element_resolves_to_its_door_joint() {
    let mut app = app();
    let hab = root(
        &mut app,
        "station-hab",
        vec![
            proxy(
                "door-cabin-1-door",
                "panel",
                Vec3::new(-0.05, 1.5, -2.05),
                Vec3::new(0.05, 1.8, -2.0),
            ),
            // The frame at knee height, beside the panel: not the panel.
            proxy(
                "door-cabin-1-door",
                "surround-jamb-a",
                Vec3::new(0.6, 0.0, -2.05),
                Vec3::new(1.4, 0.7, -2.0),
            ),
        ],
    );
    // The leaf stands off to the side, out of the crosshair's way.
    let leaf = joint(
        &mut app,
        hab,
        "door-cabin-1-door/leaf",
        JointKind::Slider {
            axis: Axis::X,
            range: [0.0, 1.0],
        },
        Vec3::new(4.0, 0.0, -2.0),
        Vec::new(),
    );
    player(&mut app, [0.0, 0.0], 0.0, 0.0);
    run(&mut app, 3);
    assert_eq!(
        aimed(&app),
        Some((leaf, "Hatch".to_owned(), Some(Act::Open))),
        "the panel is its door's joint"
    );
    tap(&mut app, KeyCode::KeyE);
    assert!(
        (target_of(&app, leaf) - 1.0).abs() < 1e-6,
        "the hatch opened"
    );

    // The frame at hand height stands in for a panel with no proxy; low on
    // the frame it is nothing.
    let mut app = crate::app();
    let hab = root(
        &mut app,
        "station-hab",
        vec![proxy(
            "door-cabin-1-door",
            "surround-jamb-a",
            Vec3::new(-0.3, 0.0, -2.05),
            Vec3::new(0.3, 2.2, -2.0),
        )],
    );
    let leaf = joint(
        &mut app,
        hab,
        "door-cabin-1-door/leaf",
        JointKind::Slider {
            axis: Axis::X,
            range: [0.0, 1.0],
        },
        Vec3::new(4.0, 0.0, -2.0),
        Vec::new(),
    );
    player(&mut app, [0.0, 0.0], 0.0, -0.12);
    run(&mut app, 3);
    assert_eq!(aimed(&app).map(|t| t.0), Some(leaf), "at hand height");
    let mut app = crate::app();
    root(
        &mut app,
        "station-hab",
        vec![proxy(
            "door-cabin-1-door",
            "surround-jamb-a",
            Vec3::new(-0.3, 0.0, -2.05),
            Vec3::new(0.3, 2.2, -2.0),
        )],
    );
    player(&mut app, [0.0, 0.0], 0.0, -0.6);
    run(&mut app, 3);
    assert_eq!(aimed(&app), None, "at the knee the frame is only a frame");
}

#[test]
fn the_play_tour_takes_the_stations_own_stills_in_the_station() {
    let names: Vec<String> = stills::tour_in(Place::Station)
        .into_iter()
        .map(|shot| shot.name)
        .collect();
    assert_eq!(names, ["station-airlock-cycling", "station-console-read"]);
    assert_eq!(
        stills::tour().len(),
        9,
        "the settlement's play tour is as it was"
    );
    assert!(
        stills::tour()
            .iter()
            .all(|shot| !shot.name.starts_with("station-"))
    );

    // The cycling still holds the airlock part-way through, so the beacon
    // and the vents are on when it is taken.
    let mut app = app();
    app.add_plugins(stills::plugin);
    let (_, [inner, outer]) = airlock(&mut app);
    at_the_panel(&mut app);
    {
        let world = app.world_mut();
        let mut player = world
            .query::<&mut Player>()
            .single_mut(world)
            .expect("a player");
        player.landing = Some(0.5);
    }
    run(&mut app, 240);
    let airlock = *app.world().resource::<station::Airlock>();
    let cycle = airlock.cycle.expect("held cycling");
    assert!((cycle.elapsed - 1.0).abs() < 1e-3, "{cycle:?}");
    assert!(!open(&app, &inner) && !open(&app, &outer));
}

/// The cooked dock as the content step left it on disk: its placements.
fn cooked_dock() -> Vec<CookedInstance> {
    let path = std::path::Path::new(integration_game::ASSETS)
        .join("station/world/structures/station-dock.ashlar");
    let bytes = std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "no cooked dock at {} ({error}): run the content step with --place station",
            path.display()
        )
    });
    CookedBuilding::read(&bytes)
        .expect("the cooked dock decodes")
        .instances
}

#[test]
#[ignore = "reads the cooked station"]
fn the_cooked_dock_has_a_cycle_panel_by_each_airlock_door_and_the_game_finds_both() {
    // Read from the cook on disk, so a panel the content step stops placing,
    // or one the game stops reading, fails here and not in a player's hands.
    let instances = cooked_dock();
    for id in [station::AIRLOCK_PANEL, "airlock-panel-outer"] {
        assert!(
            instances.iter().any(|instance| instance.id == id),
            "the cooked dock has no {id}"
        );
    }
    let devices = station::Devices::of(&instances);
    assert_eq!(devices.panels.len(), 2, "{:?}", devices.panels);
    // Both on the airlock's north wall, at hand height, one by each door.
    let mut xs: Vec<f32> = devices.panels.iter().map(|button| button.x).collect();
    xs.sort_by(f32::total_cmp);
    for button in &devices.panels {
        assert!(
            (button.z - 1.75).abs() < 0.05 && (1.2..1.6).contains(&button.y),
            "{button}"
        );
    }
    assert!(
        (xs[0] + 13.35).abs() < 0.05 && (xs[1] + 11.1).abs() < 0.05,
        "{xs:?}"
    );
    assert!(station::is_airlock_panel("airlock-panel-outer"));
    assert!(!station::is_airlock_panel("airlock-panels"));
}

#[test]
fn a_player_in_the_collar_finds_the_outer_door_open_and_a_panel_by_it() {
    // The player starts in the docking collar, outside the outer door: the
    // lock stands open to them, and inside it, by that door, is a panel of
    // its own, where the suit lockers hid the inner door's from them.
    let mut app = app();
    let (dock, [inner, outer]) = airlock(&mut app);
    player(&mut app, [-15.6, 0.0], facing(1.0, 0.0), 0.0);
    run(&mut app, 3);
    assert!(open(&app, &outer), "it stands open to the collar");
    assert!(!open(&app, &inner));
    // Inside, by the outer door, the crosshair finds its own panel.
    player(
        &mut app,
        [-13.35, 0.6],
        facing(0.0, 1.0),
        (-0.25f32).atan2(1.15),
    );
    run(&mut app, 3);
    assert_eq!(
        aimed(&app),
        Some((dock, "Cycle panel".to_owned(), None)),
        "the crosshair is on the outer panel's button"
    );
}
