//! The play layer headless, under `MinimalPlugins` and with no cooked files:
//! what the crosshair picks, what `E` does to it, what is carried, loose
//! things taken and remembered, chest lids, fatigue and rest, the lock,
//! breaking and the shards' settle, and the panel's freeze. Roots are named by `Name`, which stands in for an asset's stem.
use std::{collections::BTreeSet, sync::Arc, time::Duration};

use ashlar_bevy::{
    ashlar::{Axis, JointKind, prop::PropCollider},
    prelude::{
        AshlarBreak, AshlarBreakables, AshlarBroken, AshlarCollider, AshlarColliders, AshlarJoint,
        AshlarJointColliders, AshlarShard, AshlarSpawned, AshlarThing, AshlarThingSpawned,
    },
};
use bevy::{math::DVec3, prelude::*, time::TimeUpdateStrategy, transform::TransformPlugin};
use integration_game::{
    SliceCamera,
    colliders::{self, MouseLook, Player, WalkerGate},
    play::{
        Act, Broken, Containers, Fatigue, Inventory, Locks, Panel, PanelAction, PanelKind,
        PlayPlugin, Resting, Say, Stock, Target, ThingKey,
        breaking::{STRIKE_COOLDOWN, Settling},
        taking::Taken,
        things::contents,
    },
    sky::DayCycle,
    view::{self, Kick},
};

/// Every `Say` line, `AshlarBreak` and `Kick` so far.
#[derive(Resource, Default)]
struct Heard {
    said: Vec<String>,
    breaks: Vec<String>,
    kicks: Vec<f32>,
}

fn hear(
    mut said: MessageReader<Say>,
    mut breaks: MessageReader<AshlarBreak>,
    mut kicks: MessageReader<Kick>,
    mut heard: ResMut<Heard>,
) {
    heard.said.extend(said.read().map(|say| say.0.clone()));
    heard
        .breaks
        .extend(breaks.read().map(|each| each.element.clone()));
    heard.kicks.extend(kicks.read().map(|kick| kick.pitch));
}

/// The walker, its view and the play layer at 60 Hz, with no HUD.
fn app() -> App {
    app_at(60.0)
}

/// [`app`] at `hz` frames a second.
fn app_at(hz: f64) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / hz,
        )))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<DayCycle>()
        .init_resource::<Heard>()
        .add_message::<AshlarBroken>()
        .add_plugins((colliders::plugin, view::plugin, PlayPlugin { hud: false }))
        .add_systems(Last, hear);
    app.world_mut().spawn((SliceCamera, Transform::default()));
    app
}

/// A flat 64 m field at y = 0 about the origin, as a root of its own.
fn ground(app: &mut App) {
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
}

/// A player standing at `[x, z]` on y = 0, looking along −Z, pitched by `pitch`.
fn player(app: &mut App, at: [f32; 2], pitch: f32) -> Entity {
    let mut player = Player::at(at, 0.0);
    player.landing = None;
    player.walker.pitch = pitch;
    app.world_mut().spawn((player, Transform::default())).id()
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

fn hinge(limits: [f64; 2]) -> JointKind {
    JointKind::Hinge {
        axis: Axis::Y,
        limits,
    }
}

/// A door leaf 1 m wide and 2.1 m tall, from its pivot along local `x` by
/// `side` (+1 or −1).
fn leaf(side: f32) -> AshlarJointColliders {
    let (low, high) = if side > 0.0 { (0.0, 1.0) } else { (-1.0, 0.0) };
    AshlarJointColliders(Arc::from(vec![proxy(
        "leaf",
        "leaf",
        Vec3::new(low, 0.0, -0.025),
        Vec3::new(high, 2.1, 0.025),
    )]))
}

/// A joint `id` under `parent` with its pivot at `at`, standing at
/// `position` (and aiming there).
#[allow(clippy::too_many_arguments, reason = "a joint's fields")]
fn joint(
    app: &mut App,
    parent: Entity,
    id: &str,
    limits: [f64; 2],
    position: f32,
    closes: Vec<usize>,
    at: Vec3,
    side: f32,
) -> Entity {
    app.world_mut()
        .spawn((
            AshlarJoint {
                id: id.into(),
                kind: hinge(limits),
                rest: Transform::from_translation(at),
                position,
                target: position,
                speed: 1.5,
                driven: true,
                closes,
            },
            leaf(side),
            Transform::from_translation(at),
            ChildOf(parent),
        ))
        .id()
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

fn hold(app: &mut App, key: KeyCode, frames: usize) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(key);
    for _ in 0..frames {
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
    }
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.release(key);
    keys.clear();
}

fn click(app: &mut App) {
    app.world_mut()
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Left);
    app.update();
    let mut buttons = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
    buttons.release(MouseButton::Left);
    buttons.clear();
}

fn run(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

fn target(app: &App) -> Option<(Entity, String, Option<Act>, bool, bool)> {
    app.world().resource::<Target>().0.as_ref().map(|aimed| {
        (
            aimed.entity,
            aimed.thing.name.clone(),
            aimed.thing.act,
            aimed.thing.strike,
            aimed.thing.empty,
        )
    })
}

fn joint_target(app: &App, entity: Entity) -> f32 {
    app.world()
        .get::<AshlarJoint>(entity)
        .map_or(f32::NAN, |joint| joint.target)
}

fn said(app: &App) -> Vec<String> {
    app.world().resource::<Heard>().said.clone()
}

#[test]
fn look_at_picks_what_is_under_the_crosshair_not_the_nearest() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let barn = root(&mut app, "barn", Vec::new());
    // A's leaf is 2 m straight ahead, across the view; its pivot is 2.6 m
    // from the eye. B's pivot is 2 m away, to the side, and its leaf swings
    // off the axis.
    let a = joint(
        &mut app,
        barn,
        "doors/a",
        [-0.2, 1.6],
        0.0,
        Vec::new(),
        Vec3::new(-0.5, 0.0, -2.0),
        1.0,
    );
    let b = joint(
        &mut app,
        barn,
        "doors/b",
        [-0.2, 1.6],
        0.0,
        Vec::new(),
        Vec3::new(1.0, 0.0, -0.5),
        1.0,
    );
    let eye = Vec3::new(0.0, 1.65, 0.0);
    let pivot = |at: Vec3| at.distance(eye);
    assert!(pivot(Vec3::new(1.0, 0.0, -0.5)) < pivot(Vec3::new(-0.5, 0.0, -2.0)));
    run(&mut app, 3);
    assert_eq!(
        target(&app),
        Some((a, "Door".to_owned(), Some(Act::Open), false, false))
    );
    tap(&mut app, KeyCode::KeyE);
    assert!((joint_target(&app, a) - 1.6).abs() < 1e-6, "A opened");
    assert!(joint_target(&app, b).abs() < 1e-6, "B untouched");
}

#[test]
fn a_shut_door_hides_the_chest_behind_it() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let cottage = root(
        &mut app,
        "timber-cottage",
        vec![proxy(
            "garret_chest",
            "chest_body",
            Vec3::new(-0.4, 1.3, -2.9),
            Vec3::new(0.4, 2.0, -2.4),
        )],
    );
    let door = joint(
        &mut app,
        cottage,
        "doors/side-door",
        [-0.2, 1.6],
        0.0,
        Vec::new(),
        Vec3::new(-0.5, 0.0, -1.2),
        1.0,
    );
    run(&mut app, 3);
    assert_eq!(
        target(&app),
        Some((door, "Side door".to_owned(), Some(Act::Open), false, false)),
        "the shut leaf is in front"
    );

    app.world_mut()
        .get_mut::<Transform>(door)
        .expect("the door")
        .rotation = Quat::from_rotation_y(1.6);
    run(&mut app, 2);
    let aimed = target(&app).expect("the chest is in reach");
    assert_eq!(
        (aimed.0, aimed.1, aimed.2),
        (cottage, "Chest".to_owned(), Some(Act::Search))
    );
}

/// A root named `structure` with a chest of `instance` 2 m ahead at eye height.
fn chest_ahead(app: &mut App, structure: &str, instance: &str) -> Entity {
    root(
        app,
        structure,
        vec![proxy(
            instance,
            "chest_body",
            Vec3::new(-0.4, 1.3, -2.5),
            Vec3::new(0.4, 2.0, -2.0),
        )],
    )
}

fn container(app: &App, state: &str) -> Option<Stock> {
    app.world().resource::<Containers>().0.get(state).cloned()
}

#[test]
fn searching_moves_things_into_the_inventory() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    chest_ahead(&mut app, "timber-cottage", "hall_chest");
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.1, t.2)),
        Some(("Hall chest".to_owned(), Some(Act::Search)))
    );
    tap(&mut app, KeyCode::KeyE);
    let state = "timber-cottage@0,0/hall_chest";
    assert_eq!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Container {
            state: state.to_owned(),
            name: "Hall chest".to_owned()
        })
    );
    assert_eq!(
        container(&app, state),
        Some(Stock(vec![("candle", 2), ("twine", 1)]))
    );

    app.world_mut().write_message(PanelAction::Take("candle"));
    app.update();
    assert_eq!(
        container(&app, state),
        Some(Stock(vec![("candle", 1), ("twine", 1)]))
    );
    assert_eq!(
        app.world().resource::<Inventory>().0,
        Stock(vec![("candle", 1)])
    );
    assert!(said(&app).contains(&"Taken: a tallow candle.".to_owned()));

    // `Space` in a container panel takes everything.
    tap(&mut app, KeyCode::Space);
    assert_eq!(container(&app, state), Some(Stock::default()));
    assert_eq!(
        app.world().resource::<Inventory>().0,
        Stock(vec![("candle", 2), ("twine", 1)])
    );
    assert!(said(&app).contains(&"Taken: a tallow candle, a hank of twine.".to_owned()));

    tap(&mut app, KeyCode::Escape);
    assert_eq!(app.world().resource::<Panel>().0, None);
    run(&mut app, 2);
    assert_eq!(
        target(&app).map(|t| (t.1, t.2, t.4)),
        Some(("Hall chest".to_owned(), Some(Act::Search), true)),
        "Hall chest (empty)"
    );

    // A chest the table does not list holds the same things in every app.
    let mut stocks = Vec::new();
    for _ in 0..2 {
        let mut app = crate::app();
        ground(&mut app);
        player(&mut app, [0.0, 0.0], 0.0);
        chest_ahead(&mut app, "farmhouse", "storeroom_chest");
        run(&mut app, 3);
        tap(&mut app, KeyCode::KeyE);
        stocks.push(container(&app, "farmhouse@0,0/storeroom_chest"));
    }
    assert!(stocks[0].is_some());
    assert_eq!(stocks[0], stocks[1]);
    // And the fallback varies from chest to chest.
    let picks: BTreeSet<String> = (0..32)
        .map(|n| {
            let state = format!("farmhouse@{n},0/chest");
            let key = ThingKey {
                structure: "farmhouse".into(),
                instance: "chest".into(),
                part: "chest_body".into(),
            };
            format!("{:?}", contents(&state, &key))
        })
        .collect();
    assert!(picks.len() > 4, "{picks:?}");
}

fn feet(app: &App, entity: Entity) -> Vec3 {
    app.world()
        .get::<Player>(entity)
        .map(|player| player.walker.feet)
        .expect("the player")
}

fn fatigue(app: &App) -> f32 {
    app.world().resource::<Fatigue>().value
}

fn set_fatigue(app: &mut App, value: f32) {
    app.world_mut().resource_mut::<Fatigue>().value = value;
}

#[test]
fn jumps_spend_fatigue_and_rest_restores_it() {
    let mut app = app();
    ground(&mut app);
    let walker = player(&mut app, [0.0, 0.0], 0.0);
    run(&mut app, 5);
    assert!((fatigue(&app) - 100.0).abs() < 1e-6);

    tap(&mut app, KeyCode::Space);
    assert!(feet(&app, walker).y > 0.01, "the jump left the ground");
    assert!(
        (fatigue(&app) - 88.0).abs() < 1e-4,
        "one jump takes 12: {}",
        fatigue(&app)
    );
    run(&mut app, 60);
    assert!(feet(&app, walker).y.abs() < 0.01, "landed");

    set_fatigue(&mut app, 11.0);
    app.update();
    assert!(!app.world().resource::<WalkerGate>().jump);
    set_fatigue(&mut app, 11.0);
    tap(&mut app, KeyCode::Space);
    assert!(fatigue(&app) >= 11.0, "a refused press spends nothing");
    for _ in 0..20 {
        assert!(feet(&app, walker).y.abs() < 0.01, "too winded to leave");
        app.update();
    }
    assert!(said(&app).contains(&"You are too winded to jump.".to_owned()));

    set_fatigue(&mut app, 11.0);
    run(&mut app, 120);
    assert!(
        (fatigue(&app) - 23.0).abs() < 0.2,
        "2 s standing gives 12: {}",
        fatigue(&app)
    );

    set_fatigue(&mut app, 20.0);
    let hour = app.world().resource::<DayCycle>().hour;
    hold(&mut app, KeyCode::KeyZ, 120);
    let moved = app.world().resource::<DayCycle>().hour - hour;
    assert!((moved - 2.0).abs() < 0.02, "the clock moved {moved} h");
    assert!(
        (fatigue(&app) - 70.0).abs() < 0.5,
        "two hours' rest gives 50: {}",
        fatigue(&app)
    );
    hold(&mut app, KeyCode::KeyZ, 120);
    assert!((fatigue(&app) - 100.0).abs() < 1e-6, "capped");
    app.update();
    assert!(!app.world().resource::<Resting>().0, "Z let go");

    // No rest in the air.
    tap(&mut app, KeyCode::Space);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyZ);
    for _ in 0..10 {
        app.update();
        assert!(feet(&app, walker).y > 0.01);
        assert!(!app.world().resource::<Resting>().0, "resting in the air");
    }
    assert!(said(&app).contains(&"You cannot rest in the air.".to_owned()));
}

#[test]
fn the_clock_counts_days_and_rest_crosses_midnight() {
    let mut day = DayCycle {
        hour: 23.5,
        ..DayCycle::default()
    };
    // An hour of the day's own time: 24 minutes a day is a minute an hour.
    day.advance(60.0);
    assert_eq!(day.day, 2);
    assert!((day.hour - 0.5).abs() < 1e-3, "{}", day.hour);
    day.shift(-1.0);
    assert_eq!(day.day, 1);
    assert!((day.hour - 23.5).abs() < 1e-3, "{}", day.hour);

    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    app.insert_resource(DayCycle {
        hour: 22.0,
        running: false,
        ..DayCycle::default()
    });
    run(&mut app, 5);
    hold(&mut app, KeyCode::KeyZ, 180);
    let day = *app.world().resource::<DayCycle>();
    assert_eq!(day.day, 2);
    assert!((day.hour - 1.0).abs() < 0.02, "{}", day.hour);
}

#[test]
fn a_locked_gate_opens_only_with_its_key_and_both_leaves_swing() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [-0.3, 0.0], 0.0);
    let keep = root(&mut app, "keep-yard", Vec::new());
    let spawn_leaves = |app: &mut App| {
        (
            joint(
                app,
                keep,
                "gate/leaf-west",
                [-1.6, 0.0],
                -1.25,
                vec![0],
                Vec3::new(-1.0, 0.0, -2.0),
                1.0,
            ),
            joint(
                app,
                keep,
                "gate/leaf-east",
                [0.0, 1.6],
                1.15,
                vec![0],
                Vec3::new(1.0, 0.0, -2.0),
                -1.0,
            ),
        )
    };
    let (west, east) = spawn_leaves(&mut app);
    // Another placement's door that shuts the same portal index is no pair.
    let other = joint(
        &mut app,
        keep,
        "shed/door",
        [-0.2, 1.6],
        0.0,
        vec![0],
        Vec3::new(6.0, 0.0, -2.0),
        1.0,
    );
    app.update();
    for leaf in [west, east] {
        let joint = app.world().get::<AshlarJoint>(leaf).expect("a leaf");
        assert_eq!((joint.position, joint.target), (0.0, 0.0), "shut at once");
    }
    run(&mut app, 2);
    assert_eq!(
        target(&app),
        Some((
            west,
            "Keep gate".to_owned(),
            Some(Act::Locked),
            false,
            false
        ))
    );
    tap(&mut app, KeyCode::KeyE);
    assert!(said(&app).contains(&"Locked.".to_owned()));
    assert_eq!(joint_target(&app, west), 0.0);

    app.world_mut()
        .resource_mut::<Inventory>()
        .0
        .add("keep-key", 1);
    app.update();
    assert_eq!(target(&app).and_then(|t| t.2), Some(Act::Unlock));
    tap(&mut app, KeyCode::KeyE);
    assert!(said(&app).contains(&"You turn the iron key.".to_owned()));
    assert!(
        app.world()
            .resource::<Locks>()
            .unlocked
            .contains("keep-yard@0,0/gate")
    );
    assert_eq!(joint_target(&app, west), -1.6);
    assert_eq!(joint_target(&app, east), 1.6, "both leaves swing");
    assert_eq!(joint_target(&app, other), 0.0);

    // The root's joints spawn again, open as the recipe starts them.
    app.world_mut().despawn(west);
    app.world_mut().despawn(east);
    let (west, east) = spawn_leaves(&mut app);
    run(&mut app, 3);
    assert_eq!(joint_target(&app, west), -1.25, "left open: it is unlocked");
    assert_eq!(joint_target(&app, east), 1.15);
    assert_eq!(target(&app).and_then(|t| t.2), Some(Act::Close));
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(joint_target(&app, west), 0.0);
    assert_eq!(joint_target(&app, east), 0.0);
}

/// Shards for `element`, four of a 0.3 m cube around `centre`, under `root`.
fn shards(app: &mut App, root: Entity, element: &str, centre: Vec3) -> Vec<Entity> {
    let hull: Arc<[Vec3]> = Arc::from(corners(Vec3::splat(-0.15), Vec3::splat(0.15)));
    (0..4u32)
        .map(|index| {
            let x = if index & 1 == 0 { -0.2 } else { 0.2 };
            let y = if index & 2 == 0 { -0.2 } else { 0.2 };
            app.world_mut()
                .spawn((
                    AshlarShard {
                        element: element.into(),
                        index,
                        volume: 0.027,
                        hull: hull.clone(),
                    },
                    Transform::from_translation(centre + Vec3::new(x, y, 0.0)),
                    ChildOf(root),
                ))
                .id()
        })
        .collect()
}

/// The lowest point of each shard's hull, world metres (the root is at the
/// origin).
fn lowest(app: &App, shards: &[Entity]) -> Vec<f32> {
    shards
        .iter()
        .map(|&entity| {
            let shard = app.world().get::<AshlarShard>(entity).expect("a shard");
            let at = app.world().get::<Transform>(entity).expect("placed");
            shard
                .hull
                .iter()
                .map(|&p| at.translation.y + (at.rotation * p).y)
                .fold(f32::INFINITY, f32::min)
        })
        .collect()
}

/// Strike the stacked crates twice, break them, and settle hand-made
/// shards; answers the shards' rest poses.
#[expect(
    clippy::too_many_lines,
    reason = "one scene set up, struck and settled, in the order a player would"
)]
fn break_the_stack() -> Vec<Transform> {
    let mut app = app();
    ground(&mut app);
    // Pitched down onto the lower crate's face, 1.4 m off.
    player(&mut app, [0.0, 0.0], -0.8);
    let yard = root(
        &mut app,
        "keep-yard",
        vec![
            proxy(
                "crate-1",
                "body",
                Vec3::new(-0.45, 0.0, -1.9),
                Vec3::new(0.45, 0.9, -1.0),
            ),
            proxy(
                "crate-3",
                "body",
                Vec3::new(-0.4, 0.9, -1.85),
                Vec3::new(0.4, 1.8, -1.05),
            ),
        ],
    );
    app.world_mut().entity_mut(yard).insert(AshlarBreakables {
        intact: ["crate-1/body", "crate-3/body"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        broken: BTreeSet::new(),
    });
    app.world_mut().resource_mut::<MouseLook>().captured = true;
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.0, t.1, t.3)),
        Some((yard, "Crate".to_owned(), true))
    );

    click(&mut app);
    assert!(said(&app).contains(&"The crate cracks.".to_owned()));
    let none: Vec<String> = Vec::new();
    assert_eq!(app.world().resource::<Heard>().breaks, none);
    // Too soon: the cooldown swallows it.
    click(&mut app);
    assert_eq!(app.world().resource::<Heard>().breaks, none);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few dozen frames"
    )]
    run(&mut app, (STRIKE_COOLDOWN * 60.0) as usize + 1);
    click(&mut app);
    app.update();
    let heard = app.world().resource::<Heard>();
    assert_eq!(
        heard.breaks,
        vec!["crate-1/body", "crate-3/body"],
        "the chain"
    );
    assert_eq!(heard.kicks.len(), 2);
    assert!(heard.said.contains(&"The crate bursts apart.".to_owned()));
    assert!(
        heard
            .said
            .contains(&"You gather: 4 wrinkled apples, 3 copper bits.".to_owned()),
        "{:?}",
        heard.said
    );
    let broken = &app.world().resource::<Broken>().0;
    assert!(broken.contains("keep-yard@0,0/crate-1/body"));
    assert!(broken.contains("keep-yard@0,0/crate-3/body"));
    assert_eq!(app.world().resource::<Inventory>().0.count("apple"), 4);

    // The plugin would spawn the shards; here they are made by hand.
    let lower = shards(&mut app, yard, "crate-1/body", Vec3::new(0.0, 0.45, -1.45));
    let upper = shards(&mut app, yard, "crate-3/body", Vec3::new(0.0, 1.35, -1.45));
    for (element, shards) in [("crate-1/body", &lower), ("crate-3/body", &upper)] {
        app.world_mut().write_message(AshlarBroken {
            building: yard,
            element: element.into(),
            shards: shards.clone(),
        });
    }
    let every: Vec<Entity> = lower.iter().chain(&upper).copied().collect();
    app.update();
    assert!(
        every
            .iter()
            .all(|&shard| app.world().get::<Settling>(shard).is_some()),
        "in flight"
    );
    for _ in 0..180 {
        app.update();
        for low in lowest(&app, &every) {
            assert!(low >= -1e-4, "a shard sank to {low}");
        }
    }
    for low in lowest(&app, &every) {
        assert!(
            low.abs() <= 0.02,
            "a shard rests at {low}, not on the field"
        );
    }
    assert!(
        every
            .iter()
            .all(|&shard| app.world().get::<Settling>(shard).is_none()),
        "all at rest"
    );
    every
        .iter()
        .map(|&shard| *app.world().get::<Transform>(shard).expect("placed"))
        .collect()
}

#[test]
fn a_broken_crate_falls_and_comes_to_rest() {
    let first = break_the_stack();
    let again = break_the_stack();
    assert_eq!(first, again, "the same break settles the same way");
    assert!(
        first
            .iter()
            .any(|at| at.translation.distance(Vec3::new(0.0, 0.45, -1.45)) > 0.3),
        "the shards flew"
    );
}

#[test]
fn a_respawned_root_is_broken_again_and_its_shards_rest_at_once() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    app.world_mut()
        .resource_mut::<Broken>()
        .0
        .insert("keep-yard@0,0/crate-1/body".to_owned());
    let yard = root(
        &mut app,
        "keep-yard",
        vec![
            proxy(
                "crate-1",
                "body",
                Vec3::new(-0.45, 0.0, -1.9),
                Vec3::new(0.45, 0.9, -1.0),
            ),
            proxy(
                "crate-2",
                "body",
                Vec3::new(1.0, 0.0, -1.9),
                Vec3::new(1.9, 0.9, -1.0),
            ),
        ],
    );
    app.world_mut().entity_mut(yard).insert(AshlarBreakables {
        intact: ["crate-1/body", "crate-2/body"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        broken: BTreeSet::new(),
    });
    app.update();
    assert_eq!(
        app.world().resource::<Heard>().breaks,
        vec!["crate-1/body"],
        "only what was broken breaks again"
    );
    let pieces = shards(&mut app, yard, "crate-1/body", Vec3::new(0.0, 0.45, -1.45));
    app.world_mut().write_message(AshlarBroken {
        building: yard,
        element: "crate-1/body".into(),
        shards: pieces.clone(),
    });
    app.update();
    for low in lowest(&app, &pieces) {
        assert!(
            low.abs() <= 0.02,
            "a shard rests at {low}, not on the field"
        );
    }
    assert!(
        pieces
            .iter()
            .all(|&shard| app.world().get::<Settling>(shard).is_none()),
        "settled in the frame the shards arrived"
    );
}

/// How a crate's shards are set going in [`settle_crate`].
#[derive(Clone, Copy, Debug)]
enum Flight {
    /// Live, at this many frames a second.
    Live(f64),
    /// Live at 60 Hz, with one 0.3 s frame early in the flight.
    Hitch,
    /// A respawn's re-break, settled in the frame the shards arrive.
    Respawn,
}

/// Break crate-1 beside an intact crate-2 and answer its shards' rest poses.
fn settle_crate(flight: Flight) -> Vec<Transform> {
    let hz = match flight {
        Flight::Live(hz) => hz,
        Flight::Hitch | Flight::Respawn => 60.0,
    };
    let mut app = app_at(hz);
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    if matches!(flight, Flight::Respawn) {
        app.world_mut()
            .resource_mut::<Broken>()
            .0
            .insert("keep-yard@0,0/crate-1/body".to_owned());
    }
    let yard = root(
        &mut app,
        "keep-yard",
        vec![
            proxy(
                "crate-1",
                "body",
                Vec3::new(-0.45, 0.0, -1.9),
                Vec3::new(0.45, 0.9, -1.0),
            ),
            proxy(
                "crate-2",
                "body",
                Vec3::new(0.5, 0.0, -1.9),
                Vec3::new(1.4, 0.9, -1.0),
            ),
        ],
    );
    app.world_mut().entity_mut(yard).insert(AshlarBreakables {
        intact: ["crate-1/body", "crate-2/body"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        broken: BTreeSet::new(),
    });
    app.update();
    let pieces = shards(&mut app, yard, "crate-1/body", Vec3::new(0.0, 0.45, -1.45));
    app.world_mut().write_message(AshlarBroken {
        building: yard,
        element: "crate-1/body".into(),
        shards: pieces.clone(),
    });
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few hundred frames"
    )]
    let frames = (4.0 * hz) as usize;
    for frame in 0..frames {
        if matches!(flight, Flight::Hitch) && (frame == 6 || frame == 7) {
            let step = if frame == 6 { 0.3 } else { 1.0 / 60.0 };
            app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
                step,
            )));
        }
        app.update();
    }
    assert!(
        pieces
            .iter()
            .all(|&shard| app.world().get::<Settling>(shard).is_none()),
        "{flight:?}: all at rest"
    );
    pieces
        .iter()
        .map(|&shard| *app.world().get::<Transform>(shard).expect("placed"))
        .collect()
}

/// The yard looks as you left it: a break rests the same way at 60 Hz, at
/// 144 Hz, through a long frame, and when its root respawns.
#[test]
fn a_break_rests_the_same_at_any_frame_rate_and_after_a_respawn() {
    let at_60 = settle_crate(Flight::Live(60.0));
    assert!(
        at_60
            .iter()
            .any(|at| at.translation.distance(Vec3::new(0.0, 0.45, -1.45)) > 0.3),
        "the shards flew"
    );
    for flight in [Flight::Live(144.0), Flight::Hitch, Flight::Respawn] {
        let other = settle_crate(flight);
        for (a, b) in at_60.iter().zip(&other) {
            assert!(
                a.translation.distance(b.translation) < 1e-4
                    && a.rotation.angle_between(b.rotation) < 1e-3,
                "{flight:?} rests a shard at {b:?}, 60 Hz at {a:?}"
            );
        }
    }
}

#[test]
fn a_panel_freezes_the_walker() {
    let mut app = app();
    ground(&mut app);
    let walker = player(&mut app, [0.0, 0.0], 0.0);
    run(&mut app, 3);
    tap(&mut app, KeyCode::Tab);
    assert_eq!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Inventory)
    );
    app.update();
    assert!(app.world().resource::<WalkerGate>().frozen);
    let before = feet(&app, walker);
    hold(&mut app, KeyCode::KeyW, 30);
    assert!(
        feet(&app, walker).distance(before) < 1e-4,
        "moved {}",
        feet(&app, walker).distance(before)
    );

    tap(&mut app, KeyCode::Tab);
    assert_eq!(app.world().resource::<Panel>().0, None);
    app.update();
    assert!(!app.world().resource::<WalkerGate>().frozen);
    hold(&mut app, KeyCode::KeyW, 30);
    assert!(feet(&app, walker).distance(before) > 0.5, "thawed");
}

/// A loose thing `id` of `kind` under `building`, its proxy a 20 cm box 2 m
/// ahead at eye height, spawned as the plugin spawns one.
fn loose(app: &mut App, building: Entity, id: &str, kind: &str, tags: &[&str]) -> Entity {
    app.world_mut()
        .spawn((
            AshlarThing {
                id: id.into(),
                kind: kind.into(),
                class: "small".into(),
                tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
                room: Some("s1-study".into()),
            },
            Name::new(id.to_owned()),
            Transform::default(),
            AshlarColliders {
                parts: Arc::from(vec![proxy(
                    "thing",
                    "cover",
                    Vec3::new(-0.1, 1.55, -2.1),
                    Vec3::new(0.1, 1.75, -1.9),
                )]),
                root: Arc::from(Vec::new()),
            },
            AshlarSpawned,
            ChildOf(building),
        ))
        .id()
}

#[test]
fn a_loose_book_is_taken_and_stays_taken_when_its_building_spawns_again() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let id = "s1-study-desk-0/top/desk-stack#1";
    let house = root(&mut app, "house-brick", Vec::new());
    let book = loose(&mut app, house, id, "book", &["paper"]);
    run(&mut app, 3);
    assert_eq!(
        target(&app),
        Some((
            book,
            "Book".to_owned(),
            Some(Act::Take("book")),
            false,
            false
        ))
    );
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 2);
    assert!(app.world().get_entity(book).is_err(), "the book is gone");
    assert_eq!(
        app.world().resource::<Inventory>().0,
        Stock(vec![("book", 1)])
    );
    let key = format!("house-brick@0,0/{id}");
    assert!(app.world().resource::<Taken>().0.contains(&key), "{key}");
    assert!(said(&app).contains(&"Taken: a worn book.".to_owned()));
    assert_eq!(target(&app), None, "its proxy left with it");

    // The chunk streams out and back: the house and its things spawn again,
    // and the plugin says so for each thing.
    app.world_mut().entity_mut(house).despawn();
    app.update();
    let again = root(&mut app, "house-brick", Vec::new());
    let book = loose(&mut app, again, id, "book", &["paper"]);
    let cup = loose(
        &mut app,
        again,
        "s0-living-table-set-0/seat-0/table-settings#1",
        "cup",
        &[],
    );
    for thing in [book, cup] {
        app.world_mut().write_message(AshlarThingSpawned {
            building: again,
            thing,
        });
    }
    app.update();
    assert!(
        app.world().get_entity(book).is_err(),
        "the taken book came back"
    );
    assert!(app.world().get_entity(cup).is_ok(), "an untaken cup went");
    run(&mut app, 2);
    assert_eq!(
        target(&app).map(|t| (t.0, t.1, t.2)),
        Some((cup, "Cup".to_owned(), Some(Act::Take("cup"))))
    );
}

#[test]
fn the_open_journal_is_read_not_taken() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let house = root(&mut app, "house-brick", Vec::new());
    loose(
        &mut app,
        house,
        "s1-study-desk-0/top/desk-book#0",
        "book",
        &["paper", "readable"],
    );
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.1, t.2)),
        Some(("Open journal".to_owned(), Some(Act::Read("open-journal"))))
    );
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Read("open-journal"))
    );
    assert!(integration_game::play::texts::text("open-journal").is_some());
    assert!(app.world().resource::<Inventory>().0.is_empty());
}

/// A chest lid `instance/lid` on a hinge at `at`, its proxy a slab from the
/// hinge along local `+X` by `width` (a lid seen end on).
fn lid(app: &mut App, parent: Entity, instance: &str, at: Vec3, width: f32) -> Entity {
    app.world_mut()
        .spawn((
            AshlarJoint {
                id: format!("{instance}/lid"),
                kind: JointKind::Hinge {
                    axis: Axis::X,
                    limits: [0.0, 1.9],
                },
                rest: Transform::from_translation(at),
                position: 0.0,
                target: 0.0,
                speed: 1.5,
                driven: true,
                closes: Vec::new(),
            },
            AshlarJointColliders(Arc::from(vec![proxy(
                "lid",
                "lid",
                Vec3::new(0.0, -0.3, -0.05),
                Vec3::new(width, 0.3, 0.05),
            )])),
            Transform::from_translation(at),
            ChildOf(parent),
        ))
        .id()
}

#[test]
fn a_chest_lid_opens_with_its_panel_and_shuts_when_it_closes() {
    // On the lid: the chest is named and searched on its body's key.
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let instance = "s1-bed-1-foot-chest";
    let house = root(&mut app, "house-stone", Vec::new());
    let on_lid = lid(&mut app, house, instance, Vec3::new(-0.4, 1.65, -2.0), 0.8);
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.0, t.1, t.2)),
        Some((on_lid, "Chest".to_owned(), Some(Act::Search)))
    );
    tap(&mut app, KeyCode::KeyE);
    let state = format!("house-stone@0,0/{instance}");
    assert_eq!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Container {
            state: state.clone(),
            name: "Chest".to_owned()
        })
    );
    let key = ThingKey {
        structure: "house-stone".into(),
        instance: instance.into(),
        part: "chest_body".into(),
    };
    assert_eq!(container(&app, &state), Some(contents(&state, &key)));
    assert!(
        (joint_target(&app, on_lid) - 1.9).abs() < 1e-6,
        "the lid opened"
    );
    tap(&mut app, KeyCode::Escape);
    assert_eq!(app.world().resource::<Panel>().0, None);
    assert!(joint_target(&app, on_lid).abs() < 1e-6, "the lid shut");

    // On the body: the lid beside it opens with the panel all the same.
    let mut app = crate::app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let house = chest_ahead(&mut app, "house-stone", instance);
    let aside = lid(&mut app, house, instance, Vec3::new(3.0, 1.0, 3.0), 0.8);
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.0, t.1, t.2)),
        Some((house, "Chest".to_owned(), Some(Act::Search)))
    );
    tap(&mut app, KeyCode::KeyE);
    assert!(
        (joint_target(&app, aside) - 1.9).abs() < 1e-6,
        "the lid opened"
    );
    tap(&mut app, KeyCode::KeyE);
    assert!(joint_target(&app, aside).abs() < 1e-6, "the lid shut");
}

/// The lines of `source` that are code and name the play layer: a path into
/// `play`, or `PlayPlugin`. Comments are skipped; `pub mod play;` names no
/// path and is the one line `lib.rs` keeps.
fn play_lines(source: &str) -> Vec<(usize, String)> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .filter(|(_, line)| line.contains("play::") || line.contains("PlayPlugin"))
        .map(|(number, line)| (number + 1, line.trim().to_owned()))
        .collect()
}

/// The crate documentation says the play layer can be deleted whole. That
/// holds only while the rest of the crate names nothing in it: `lib.rs` and
/// every module beside `play/` name none of it, and `main.rs` names it only
/// between its `// play: begin` and `// play: end` lines.
#[test]
fn the_play_layer_is_named_only_in_its_block() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in std::fs::read_dir(&src).expect("src") {
        let path = entry.expect("an entry").path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.extension().and_then(|e| e.to_str()) != Some("rs") || name == "main.rs" {
            continue;
        }
        let source = std::fs::read_to_string(&path).expect("a source file");
        assert_eq!(
            play_lines(&source),
            Vec::new(),
            "{name} names the play layer outside `main.rs`'s block"
        );
    }
    let main = std::fs::read_to_string(src.join("main.rs")).expect("main.rs");
    let line_of = |marker: &str| {
        main.lines()
            .position(|line| line.trim_start().starts_with(marker))
            .map_or_else(
                || panic!("main.rs has no `{marker}` line"),
                |index| index + 1,
            )
    };
    let (begin, end) = (line_of("// play: begin"), line_of("// play: end"));
    assert!(begin < end, "the block's lines are in order");
    let named = play_lines(&main);
    assert!(!named.is_empty(), "main.rs adds the play layer");
    for (number, line) in named {
        assert!(
            (begin..end).contains(&number),
            "main.rs:{number} names the play layer outside its block: {line}"
        );
    }
}

#[test]
fn a_gate_opens_and_is_named_gate() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [-0.3, 0.0], 0.0);
    let yard = root(&mut app, "house-baker-yard", Vec::new());
    let a = joint(
        &mut app,
        yard,
        "house-baker-yard-fence/gate-baker-0-a",
        [-1.75, 1.75],
        0.0,
        Vec::new(),
        Vec3::new(-1.0, 0.0, -2.0),
        1.0,
    );
    let b = joint(
        &mut app,
        yard,
        "house-baker-yard-fence/gate-baker-0-b",
        [-1.75, 1.75],
        0.0,
        Vec::new(),
        Vec3::new(1.0, 0.0, -2.0),
        -1.0,
    );
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.0, t.1, t.2)),
        Some((a, "Gate".to_owned(), Some(Act::Open)))
    );
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 2);
    assert!(joint_target(&app, a).abs() > 1.0, "the leaf used opened");
    assert!(joint_target(&app, b).abs() > 1.0, "its pair opened with it");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 2);
    assert!(joint_target(&app, a).abs() < 1e-6 && joint_target(&app, b).abs() < 1e-6);
}

#[test]
fn the_well_fills_a_held_bucket() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [-0.3, 0.0], 0.0);
    let common = root(&mut app, "common", Vec::new());
    let crank = joint(
        &mut app,
        common,
        "common/well/crank",
        [0.0, std::f64::consts::TAU],
        0.0,
        Vec::new(),
        Vec3::new(-1.0, 0.0, -2.0),
        1.0,
    );
    app.world_mut()
        .resource_mut::<Inventory>()
        .0
        .add("bucket", 1);
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.1, t.2)),
        Some(("Well".to_owned(), Some(Act::Open)))
    );
    tap(&mut app, KeyCode::KeyE);
    let tau = std::f32::consts::TAU;
    assert!(
        (joint_target(&app, crank) - tau).abs() < 1e-4,
        "wound round"
    );
    // The driver turns it a whole turn; here the test does.
    app.world_mut()
        .get_mut::<AshlarJoint>(crank)
        .expect("the crank")
        .position = tau;
    run(&mut app, 2);
    assert!(joint_target(&app, crank).abs() < 1e-6, "it runs back");
    let inventory = &app.world().resource::<Inventory>().0;
    assert_eq!(inventory.count("bucket"), 0);
    assert_eq!(inventory.count("water"), 1);
    assert!(said(&app).contains(&"You draw a bucket of water.".to_owned()));
}

#[test]
fn the_notice_board_reads_its_notices() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    root(
        &mut app,
        "common",
        vec![proxy(
            "common/notice-board",
            "posts",
            Vec3::new(-0.6, 0.0, -2.1),
            Vec3::new(0.6, 2.0, -1.9),
        )],
    );
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.1, t.2)),
        Some(("Notice board".to_owned(), Some(Act::Read("notices"))))
    );
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Read("notices"))
    );
    assert!(integration_game::play::texts::text("notices").is_some());
}

#[test]
fn the_new_kinds_are_taken_by_their_items() {
    use integration_game::play::{item, taking::takes};
    for (kind, name) in [
        ("loaf", "a loaf"),
        ("cheese", "a cheese"),
        ("bottle", "a bottle"),
        ("crock", "a stoneware crock"),
        ("kettle", "a copper kettle"),
        ("bucket", "a wooden bucket"),
        ("candlestick", "a pewter candlestick"),
    ] {
        let id = takes(kind).unwrap_or_else(|| panic!("a {kind} is not taken"));
        assert_eq!(item(id).map(|item| item.name), Some(name), "{kind}");
    }
    // A lantern is lit where it stands, not carried.
    assert_eq!(takes("lantern"), None);
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let house = root(&mut app, "house-baker", Vec::new());
    let loaf = loose(
        &mut app,
        house,
        "s0-kitchen-worktable-0/top/worktable-cheese#0",
        "loaf",
        &["food"],
    );
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.0, t.1, t.2)),
        Some((loaf, "Loaf".to_owned(), Some(Act::Take("loaf"))))
    );
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 2);
    assert_eq!(app.world().resource::<Inventory>().0.count("loaf"), 1);
    assert!(said(&app).contains(&"Taken: a loaf.".to_owned()));
}

#[test]
fn a_crate_lid_is_searched_as_a_chest() {
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let instance = "s0-store/floor/store-crate#0";
    let house = root(&mut app, "house-stone", Vec::new());
    let on_lid = lid(&mut app, house, instance, Vec3::new(-0.4, 1.65, -2.0), 0.8);
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.0, t.1, t.2)),
        Some((on_lid, "Crate".to_owned(), Some(Act::Search)))
    );
    tap(&mut app, KeyCode::KeyE);
    assert!(
        (joint_target(&app, on_lid) - 1.9).abs() < 1e-6,
        "the lid opened with the search"
    );
    assert!(matches!(
        app.world().resource::<Panel>().0,
        Some(PanelKind::Container { ref name, .. }) if name == "Crate"
    ));
}

#[test]
fn a_lantern_lights_and_swaps_to_its_lit_file() {
    use ashlar_bevy::prelude::{AshlarBuilding, BakedBuildingAsset, MaterialLibraryAsset};
    use integration_game::play::devices::{LanternLight, Lit, twin_path};
    assert_eq!(
        twin_path("world/things/village-lantern/0a1b.ashlar", true),
        "world/things/village-lantern/0a1b@lit.ashlar"
    );
    assert_eq!(
        twin_path("world/things/village-lantern/0a1b@lit.ashlar", false),
        "world/things/village-lantern/0a1b.ashlar"
    );
    let mut app = app();
    app.add_plugins(bevy::asset::AssetPlugin::default())
        .init_asset::<BakedBuildingAsset>()
        .init_asset::<MaterialLibraryAsset>();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let yard = root(&mut app, "house-baker-yard", Vec::new());
    let id = "house-baker-yard/yard/lantern#0";
    let lantern = loose(&mut app, yard, id, "lantern", &["light"]);
    let server = app.world().resource::<AssetServer>().clone();
    app.world_mut().entity_mut(lantern).insert(AshlarBuilding {
        building: server.load("world/things/village-lantern/0a1b.ashlar"),
        materials: server.load("materials/library.materials.ron"),
    });
    run(&mut app, 3);
    assert_eq!(
        target(&app).map(|t| (t.1, t.2)),
        Some(("Lantern".to_owned(), None))
    );
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 2);
    assert!(
        app.world().get_entity(lantern).is_err(),
        "the unlit root went"
    );
    let key = format!("house-baker-yard@0,0/{id}");
    assert!(app.world().resource::<Lit>().0.contains(&key), "{key}");
    let mut roots = app
        .world_mut()
        .query::<(Entity, &AshlarThing, &AshlarBuilding, &ChildOf)>();
    let (lit, thing, building, parent) = roots
        .iter(app.world())
        .find(|(_, thing, ..)| thing.id == id)
        .map(|(e, t, b, p)| (e, t.clone(), b.building.clone(), p.parent()))
        .expect("the lit lantern");
    assert_eq!(parent, yard);
    assert_eq!(thing.kind, "lantern");
    let path = server.get_path(building.id()).expect("a path");
    assert_eq!(
        path.path().to_string_lossy(),
        "world/things/village-lantern/0a1b@lit.ashlar"
    );
    let mut lights = app.world_mut().query::<(&LanternLight, &ChildOf)>();
    assert!(
        lights.iter(app.world()).any(|(_, of)| of.parent() == lit),
        "no light at its flame"
    );
    assert!(said(&app).contains(&"You light the lantern.".to_owned()));
}

#[test]
fn a_person_under_the_crosshair_is_asked_what_they_are_about() {
    use ashlar_people_life_bevy::Villager;
    use integration_game::{colliders::Bystanders, walk::Shape};
    let mut app = app();
    ground(&mut app);
    player(&mut app, [0.0, 0.0], 0.0);
    let mut resident = Villager::new(0, "smallholder".to_owned());
    resident.about = "hoeing at the field".to_owned();
    resident.then = Some("the well".to_owned());
    let person = app
        .world_mut()
        .spawn((Name::new("road-farmer"), resident, Transform::default()))
        .id();
    // The people's own system is not in this app: their capsule is put by hand, a
    // metre and a half ahead.
    app.insert_resource(Bystanders(vec![(
        person.to_bits(),
        Shape::Round {
            a: Vec3::new(0.0, 0.36, -1.5),
            b: Vec3::new(0.0, 1.45, -1.5),
            radius: 0.26,
        },
    )]));
    run(&mut app, 3);
    let (entity, name, act, ..) = target(&app).expect("the person is under the crosshair");
    assert_eq!(
        (entity, name.as_str(), act),
        (person, "Smallholder", Some(Act::Ask))
    );
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(
        said(&app),
        ["The smallholder is hoeing at the field. The well next."]
    );
}
