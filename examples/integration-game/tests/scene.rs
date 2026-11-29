//! Three residents taken out of their planned day by a scene and given back to it, in a
//! headless app with the library's drive, the planned day and the scene's driver and
//! nothing of the game's: nobody jumps or spins as the scene takes them, plays and lets
//! them go, and once they have walked back into their day they are exactly where their
//! plan has them.

use std::time::Duration;

use ashlar_people_bevy::{
    Claims, DrivePlugin, PersonAnimation, PersonClips, PersonDrive, PersonSpawned,
    anim::{Clip, ClipSet, Pose},
};
use ashlar_people_life_bevy::{
    FlatGround, LifeClock, LifePlugin, VillageLife, Villager,
    life::{
        ActivityDef, ActivityId, ActivityTable, Life, Place, Resident, Routine, Spot, Task,
        Village, Where,
    },
};
use ashlar_people_scene_bevy::{OpenGround, SceneAsset, ScenePlay, ScenePlugin, scene::Script};
use bevy::{prelude::*, time::TimeUpdateStrategy};

const FRAME: f32 = 1.0 / 60.0;
/// The residents' pace and their walk's speed, metres a second.
const PACE: f32 = 1.2;
/// The hour the run starts at, on the second day.
const START: f32 = 9.0;

fn home(name: &str, node: u16, door: [f32; 2]) -> Place {
    Place {
        name: name.to_owned(),
        node,
        spots: vec![Spot::new(door, [0.0, 1.0], &["sleep", "eat", "housework"])],
        tools: Vec::new(),
    }
}

fn activities() -> ActivityTable {
    let mut table = ActivityTable::core();
    table.define("eat", ActivityDef::new("at a meal").unseen());
    table.define("housework", ActivityDef::new("about the house").unseen());
    table.define(
        "guard",
        ActivityDef::new("on watch").clips(&["arms-crossed", "look", "idle"]),
    );
    table.define(
        "watch",
        ActivityDef::new("looking about").clips(&["look", "idle"]),
    );
    table
}

/// A street of two houses and a post between them, where three stand guard all day.
fn village() -> Village {
    let guard = Routine {
        wake: 0.5,
        bed: 23.5,
        tasks: vec![
            Task::new("guard", Where::Work, [1.0, 23.0], [3.0, 5.0]).weight(10.0),
            Task::new("watch", Where::Work, [1.0, 23.0], [1.0, 2.0]).weight(4.0),
        ],
    };
    let resident = |name: &str, home: u16, seed: u64| Resident {
        name: name.to_owned(),
        calling: "watchman".to_owned(),
        home,
        work: vec![2],
        pace: PACE,
        hurry: 0.0,
        seed,
        routine: guard.clone(),
        stride: 0.0,
        setting_out: None,
        stopping: None,
    };
    let post = |at: [f32; 2], facing: [f32; 2]| Spot::new(at, facing, &["guard", "watch"]);
    Village {
        seconds_per_hour: 60.0,
        nodes: vec![[0.0, 0.0], [20.0, 0.0], [40.0, 0.0]],
        node_heights: Vec::new(),
        node_storeys: Vec::new(),
        ways: vec![[0, 1], [1, 2]],
        narrows: Vec::new(),
        places: vec![
            home("the west house", 0, [0.0, 3.0]),
            home("the east house", 2, [40.0, 3.0]),
            Place {
                name: "the post".to_owned(),
                node: 1,
                spots: vec![
                    post([16.0, -3.0], [1.0, 0.0]),
                    post([24.0, -3.0], [-1.0, 0.0]),
                    post([20.0, -6.0], [0.0, 1.0]),
                ],
                tools: Vec::new(),
            },
        ],
        residents: vec![
            resident("one", 0, 3),
            resident("two", 1, 8),
            resident("three", 0, 21),
        ],
        keep_right: None,
        walls: Vec::new(),
        activities: activities(),
        indoor_activity: Some(ActivityId::from("housework")),
    }
}

const SCENE: &str = r#"(
    roles: [(name: "a"), (name: "b"), (name: "c", optional: true)],
    marks: {
        "left": (at: (19.0, 1.5)),
        "right": (at: (21.0, 1.5)),
        "back": (at: (20.0, 3.0)),
    },
    tracks: {
        "a": [Walk(to: "left"), Point("here"), Wait(Reached("b", "here")), Face(Role("b")),
              Look(Some(Role("b"))), Say(line: "All quiet.", for: 2.0), Point("said")],
        "b": [Walk(to: "right"), Point("here"), Face(Role("a")), Look(Some(Role("a"))),
              Wait(Reached("a", "said")), Say(line: "Good.", for: 1.5)],
        "c": [Walk(to: "back"), Face(Role("a")), Wait(Reached("a", "said")), Play(clip: "wave", for: 2.0)],
    },
    settings: (stand: "look"),
)"#;

fn clips() -> PersonClips {
    let pose = Pose {
        rotations: vec![Quat::IDENTITY; 4],
        pelvis_offset: Vec3::ZERO,
    };
    let mut set = ClipSet::default();
    for (name, speed, looped, frames) in [
        ("walk", PACE, true, 33),
        ("idle", 0.0, true, 120),
        ("talk", 0.0, true, 90),
        ("look", 0.0, true, 90),
        ("arms-crossed", 0.0, true, 90),
        ("wave", 0.0, false, 72),
    ] {
        set.insert(
            Clip::new(name, vec![pose.clone(); frames], speed, looped).expect("it has poses"),
        );
    }
    PersonClips::from_set(&set)
}

/// The clip a drive has a person in.
fn clip_of(drive: &PersonDrive) -> Option<String> {
    match &drive.motion {
        ashlar_people_bevy::Motion::Travel { clip, .. }
        | ashlar_people_bevy::Motion::Play { clip, .. } => Some(clip.clone()),
        ashlar_people_bevy::Motion::Rest => None,
    }
}

/// The day runs at one second a second.
fn keep_time(time: Res<Time>, mut clock: ResMut<LifeClock>) {
    let hour = START + time.elapsed_secs() / 60.0;
    *clock = LifeClock {
        now: Some((2, hour)),
        running: true,
    };
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "a day before, the scene, and the day after, all watched frame by frame"
)]
fn residents_taken_into_a_scene_walk_back_into_their_day_after_it() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            FRAME,
        )))
        .add_plugins((
            DrivePlugin,
            LifePlugin::<FlatGround>::default(),
            ScenePlugin::<OpenGround>::default(),
        ))
        .insert_resource(FlatGround(0.0))
        .insert_resource(OpenGround)
        .add_systems(First, keep_time.after(bevy::time::TimeSystems));
    app.world_mut().resource_mut::<VillageLife>().0 =
        Some(Life::new(village()).expect("the street holds together"));
    let people: Vec<Entity> = (0..3)
        .map(|index| {
            app.world_mut()
                .spawn((
                    Villager::new(index, "watchman".to_owned()),
                    PersonDrive::default(),
                    Claims::default(),
                    PersonAnimation::default(),
                    clips(),
                    PersonSpawned,
                    Transform::default(),
                    Visibility::Hidden,
                ))
                .id()
        })
        .collect();
    let script = Script::from_ron(SCENE).expect("the scene reads");
    let script = app
        .world_mut()
        .resource_mut::<Assets<SceneAsset>>()
        .add(SceneAsset(script));
    let drives = |app: &App| -> Vec<PersonDrive> {
        people
            .iter()
            .map(|person| {
                app.world()
                    .get::<PersonDrive>(*person)
                    .expect("a drive")
                    .clone()
            })
            .collect()
    };
    let mut untouched = Life::new(village()).expect("the street holds together");
    let planned = |life: &mut Life, index: usize, elapsed: f32| {
        let now = life.time_of(2, START + elapsed / 60.0);
        life.moment(index, now)
    };

    // A minute of their day first, so they are about it when the scene comes.
    for _ in 0..60 * 60 {
        app.update();
    }
    let mut before = drives(&app);
    let scene = app
        .world_mut()
        .spawn(
            ScenePlay::new(script)
                .cast("a", people[0])
                .cast("b", people[1])
                .cast("c", people[2]),
        )
        .id();
    let mut played = false;
    let mut agreed: [Option<f32>; 3] = [None; 3];
    let mut ended = None;
    for frame in 0..60 * 400 {
        app.update();
        let elapsed = app.world().resource::<Time>().elapsed_secs();
        let now = drives(&app);
        for (index, (was, is)) in before.iter().zip(&now).enumerate() {
            if !(was.seen && is.seen) {
                continue;
            }
            let moved = was.at.distance(is.at);
            assert!(
                moved <= PACE * FRAME * 1.05 + 1e-3,
                "resident {index} moved {moved} m in frame {frame}"
            );
            let turned = was.facing.angle_to(is.facing).abs();
            assert!(
                turned <= 5.2 * FRAME + 1e-3,
                "resident {index} turned {turned} rad in frame {frame}"
            );
        }
        before = now;
        let play = app.world().get::<ScenePlay>(scene).expect("the scene");
        if play.playing() {
            played = true;
            for person in &people {
                let claims = app.world().get::<Claims>(*person).expect("claims");
                assert!(claims.holds("scene"));
            }
        }
        if play.over() && ended.is_none() {
            ended = Some(elapsed);
            // The scene let them go in the clips it left them in, which their day's clips
            // come in over rather than cut to.
            let left: Vec<Option<String>> = before.iter().map(clip_of).collect();
            app.update();
            let given = drives(&app);
            for (index, (left, now)) in left.iter().zip(&given).enumerate() {
                let fading = now.leaving.as_ref().map(|leaving| leaving.clip.clone());
                assert!(
                    clip_of(now) == *left || fading == *left,
                    "resident {index} cut from {left:?} to {:?}",
                    now.motion
                );
            }
            before = given;
        }
        let Some(ended) = ended else {
            continue;
        };
        // Given back, each walks into their day; once they are in it they stay in it.
        for (index, agreed) in agreed.iter_mut().enumerate() {
            let drive = &before[index];
            let day = planned(&mut untouched, index, elapsed);
            let on_plan = drive.seen == day.seen
                && (!day.seen || drive.at.distance(Vec3::new(day.at.x, 0.0, day.at.y)) < 1e-4);
            match agreed {
                None if on_plan && elapsed > ended + 1.0 => *agreed = Some(elapsed),
                Some(since) if elapsed > *since + 2.0 => {
                    assert!(
                        on_plan,
                        "resident {index} left their plan again at {elapsed} s"
                    );
                }
                _ => {}
            }
        }
    }
    assert!(played, "the scene played");
    let ended = ended.expect("the scene ended");
    assert!(ended > 60.0 + 5.0, "it took its time: {ended}");
    assert!(
        agreed.iter().all(Option::is_some),
        "everybody got back into their day: {agreed:?}"
    );
    for person in &people {
        let claims = app.world().get::<Claims>(*person).expect("claims");
        assert!(claims.top().is_none(), "nobody claims them after");
    }
}

#[test]
fn all_shipped_scene_scripts_parse_and_pass_validation() {
    for (name, ron) in [
        (
            "watch.scene.ron",
            include_str!("../../integration-content/scenes/watch.scene.ron"),
        ),
        (
            "bridge_watch.scene.ron",
            include_str!("../../integration-content/scenes/bridge_watch.scene.ron"),
        ),
    ] {
        let script =
            Script::from_ron(ron).unwrap_or_else(|e| panic!("{name} failed to parse: {e}"));
        script
            .check()
            .unwrap_or_else(|e| panic!("{name} failed check(): {e}"));
    }
}

/// The station's bridge as `integration-content`'s `station/bridge.rs` lays it out: the
/// room's walls, the chart table's footprint, and the helm the horseshoe of consoles and
/// the helm seats stand round, out to the consoles' backs.
mod bridge {
    pub const WEST: f32 = 28.6;
    pub const EAST: f32 = 38.0;
    pub const HALF: f32 = 5.0;
    /// The chart table's middle, and its half extents along `x` and `z`.
    pub const CHART: [f32; 2] = [31.8, 0.0];
    pub const CHART_HALF: [f32; 2] = [0.7, 0.45];
    /// The helm, and how far out from it the consoles' backs reach.
    pub const HELM: [f32; 2] = [34.0, 0.0];
    pub const HORSESHOE: f32 = 2.4 + 0.3;
}

/// Whether `[x, z]` is within `margin` of the chart table's footprint.
fn at_the_table([x, z]: [f32; 2], margin: f32) -> bool {
    let [cx, cz] = bridge::CHART;
    let [hx, hz] = bridge::CHART_HALF;
    (x - cx).abs() < hx + margin && (z - cz).abs() < hz + margin
}

/// Whether `[x, z]` is inside the bridge's walls by at least `margin`.
fn on_the_bridge([x, z]: [f32; 2], margin: f32) -> bool {
    x > bridge::WEST + margin && x < bridge::EAST - margin && z.abs() < bridge::HALF - margin
}

fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The bridge's scene, played through with everybody cast standing at their entrance:
/// nobody walks through the chart table or into the horseshoe round the helm, and every
/// shot's camera stands on the bridge, clear of the table and of everybody in it.
#[test]
fn the_bridge_scene_keeps_its_people_and_its_camera_clear_of_the_bridge_fittings() {
    use ashlar_people_scene_bevy::scene::{
        Actor, ClipFacts, Motion, OpenStage, Staged, Start,
        glam::{Vec2, Vec3},
    };
    let script = Script::from_ron(include_str!(
        "../../integration-content/scenes/bridge_watch.scene.ron"
    ))
    .expect("the bridge's scene parses");
    let facts = |speed: f32, looped: bool| ClipFacts {
        duration: 1.5,
        speed,
        looped,
    };
    let mut clips = std::collections::BTreeMap::new();
    for name in ["stand", "attend", "talk-quiet", "idle"] {
        clips.insert(name.to_owned(), facts(0.0, true));
    }
    for name in ["hand-up", "nod"] {
        clips.insert(name.to_owned(), facts(0.0, false));
    }
    clips.insert("walk".to_owned(), facts(PACE, true));
    let cast: std::collections::BTreeMap<String, Actor> = script
        .roles
        .iter()
        .map(|role| {
            let mark = script.marks[role.enter.as_deref().expect("every role enters")];
            let start = Start {
                at: Vec3::new(mark.at[0], 0.0, mark.at[1]),
                facing: Vec2::Y,
                seen: false,
                motion: Motion::Rest,
                look: None,
            };
            let actor = Actor {
                start,
                gait: Some("walk".to_owned()),
                clips: clips.clone(),
                eyes: 1.6,
            };
            (role.name.clone(), actor)
        })
        .collect();
    let staged = Staged::plan(
        &script,
        &cast,
        &std::collections::BTreeMap::new(),
        &OpenStage,
    )
    .expect("the bridge's scene plans");
    assert!(staged.length() > 10.0, "{}", staged.length());
    let mut t = 0.0;
    while t <= staged.length() {
        let moment = staged.moment(t, &OpenStage, 16.0 / 9.0);
        let feet: Vec<(String, [f32; 2])> = moment
            .actors
            .iter()
            .map(|(role, state)| (role.clone(), [state.at.x, state.at.z]))
            .collect();
        for (role, at) in &feet {
            assert!(on_the_bridge(*at, 0.25), "{role} at {at:?} at {t:.2} s");
            assert!(
                !at_the_table(*at, 0.2),
                "{role} in the chart table at {t:.2} s"
            );
            assert!(
                apart(*at, bridge::HELM) > bridge::HORSESHOE,
                "{role} in the horseshoe at {at:?} at {t:.2} s"
            );
        }
        let view = moment.camera.expect("every moment has a shot");
        let eye = [view.eye.x, view.eye.z];
        assert!(
            on_the_bridge(eye, 0.3),
            "shot {} at {eye:?} at {t:.2} s",
            view.shot
        );
        assert!(
            !at_the_table(eye, 0.1) || view.eye.y > 1.2,
            "shot {} in the chart table at {t:.2} s",
            view.shot
        );
        for (role, at) in &feet {
            assert!(
                apart(eye, *at) > 0.45,
                "shot {} at {eye:?} is in {role} at {t:.2} s",
                view.shot
            );
        }
        t += 1.0 / 60.0;
    }
}
