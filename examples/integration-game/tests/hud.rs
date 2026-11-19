//! The game's HUD and the play tour's staging, headless under
//! `MinimalPlugins` with the play layer's resources set by hand.
use bevy::prelude::*;
use integration_game::{
    colliders::{MouseLook, Player},
    play::{
        Act, Aimed, Containers, Fatigue, Inventory, Panel, PanelAction, PanelKind, Resting, Say,
        Target, Thing, ThingKey,
        stills::{self, Staging},
        ui::{self, ClockLine, LabelHints, LabelName, TargetLabel},
    },
    sky::{DayCycle, Weather},
};

/// An app with the play layer's resources and messages, and a player.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Target>()
        .init_resource::<Panel>()
        .init_resource::<Resting>()
        .init_resource::<Inventory>()
        .init_resource::<Containers>()
        .init_resource::<Fatigue>()
        .init_resource::<DayCycle>()
        .init_resource::<Weather>()
        .init_resource::<MouseLook>()
        .init_resource::<integration_game::play::Broken>()
        .add_message::<Say>()
        .add_message::<PanelAction>();
    app.world_mut().spawn(Player::at([0.0, 0.0], 0.0));
    app
}

/// A text root's whole line: its own text and its spans', in order.
fn line<M: Component>(app: &mut App) -> String {
    let world = app.world_mut();
    let root = world
        .query_filtered::<Entity, With<M>>()
        .single(world)
        .expect("one text with the marker");
    let mut out = world.get::<Text>(root).expect("a text").0.clone();
    if let Some(children) = world.get::<Children>(root) {
        for &child in children {
            if let Some(span) = world.get::<TextSpan>(child) {
                out.push_str(&span.0);
            }
        }
    }
    out
}

fn shown<M: Component>(app: &mut App) -> bool {
    let world = app.world_mut();
    let entity = world
        .query_filtered::<Entity, With<M>>()
        .single(world)
        .expect("one node with the marker");
    world.get::<Visibility>(entity) != Some(&Visibility::Hidden)
}

fn aimed(name: &str, act: Act) -> Target {
    Target(Some(Aimed {
        thing: Thing {
            key: ThingKey {
                structure: "timber-cottage".into(),
                instance: "doors".into(),
                part: "front-door".into(),
            },
            state: "timber-cottage@81,97/doors".into(),
            name: name.into(),
            act: Some(act),
            strike: false,
            empty: false,
        },
        entity: Entity::PLACEHOLDER,
        distance: 1.6,
        point: Vec3::ZERO,
    }))
}

#[test]
fn the_hud_says_what_is_aimed_at_and_the_time() {
    let mut app = app();
    app.add_plugins(ui::plugin);
    app.insert_resource(aimed("Cottage door", Act::Open));
    app.insert_resource(DayCycle {
        hour: 21.5,
        day: 2,
        ..default()
    });
    app.update();
    assert!(shown::<TargetLabel>(&mut app), "the label is up");
    assert_eq!(line::<LabelName>(&mut app), "Cottage door");
    assert_eq!(line::<LabelHints>(&mut app), "[E] Open");
    assert_eq!(line::<ClockLine>(&mut app), "Day 2, 21:30");

    // What is aimed at changes, and the label with it.
    app.insert_resource(aimed("Keep gate", Act::Locked));
    app.update();
    assert_eq!(line::<LabelName>(&mut app), "Keep gate");
    assert_eq!(line::<LabelHints>(&mut app), "Locked   [E] Try");

    // A crate offers its strike only where a click reaches it: `E` reaches
    // 2.6 m, a strike 2.0 m.
    let crate_at = |distance: f32| {
        let Target(Some(mut aimed)) = aimed("Crate", Act::Search) else {
            unreachable!()
        };
        aimed.thing.strike = true;
        aimed.distance = distance;
        Target(Some(aimed))
    };
    app.insert_resource(crate_at(1.5));
    app.update();
    assert_eq!(line::<LabelHints>(&mut app), "[E] Search   [LMB] Strike");
    app.insert_resource(crate_at(2.3));
    app.update();
    assert_eq!(
        line::<LabelHints>(&mut app),
        "[E] Search",
        "past the strike's reach, no strike hint"
    );

    // A panel hides the label; so does nothing under the crosshair.
    app.insert_resource(Panel(Some(PanelKind::Inventory)));
    app.update();
    assert!(!shown::<TargetLabel>(&mut app), "a panel hides the label");
    app.insert_resource(Panel(None));
    app.insert_resource(Target(None));
    app.update();
    assert!(!shown::<TargetLabel>(&mut app), "no target, no label");
}

#[test]
fn the_play_tour_stages_each_still_once() {
    let mut app = app();
    app.add_plugins(stills::plugin);
    let index = |app: &App| app.world().resource::<Staging>().index;
    let player = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<&Player>()
            .single(world)
            .expect("a player")
            .clone()
    };
    let set = |app: &mut App, landing: Option<f32>| {
        let world = app.world_mut();
        let mut player = world
            .query::<&mut Player>()
            .single_mut(world)
            .expect("a player");
        player.landing = landing;
    };
    let panel = |app: &App| app.world().resource::<Panel>().0.clone();

    // The player spawns waiting to land: the first shot's placement.
    app.update();
    assert_eq!(index(&app), Some(0));
    assert_eq!(panel(&app), None, "play-door opens nothing");
    assert!(
        player(&mut app).controlled,
        "the staging hands back control"
    );

    // Landing, and frames in between, stage nothing new.
    for landing in [Some(0.5), None, None] {
        set(&mut app, landing);
        app.update();
        assert_eq!(index(&app), Some(0));
    }

    // The second placement: the container's still.
    set(&mut app, Some(0.6));
    app.update();
    set(&mut app, Some(0.6));
    app.update();
    assert_eq!(index(&app), Some(1), "one placement is one still");
    assert!(
        matches!(panel(&app), Some(PanelKind::Container { name, .. }) if name == "Hall chest"),
        "play-container opens the hall chest"
    );
    set(&mut app, None);
    app.update();
    assert_eq!(index(&app), Some(1));

    // The third: the reading panel.
    set(&mut app, Some(0.5));
    app.update();
    assert_eq!(index(&app), Some(2));
    assert_eq!(panel(&app), Some(PanelKind::Read("wardens-note")));
    assert_eq!(
        stills::tour()[2].name,
        "play-read",
        "the third shot the capture takes is the one staged third"
    );
}
