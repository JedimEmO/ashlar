//! A scene played on people driven by a driver written here, in a headless app: the scene
//! takes them over by claims, plays through, and gives them back where it leaves them.

use std::time::Duration;

use ashlar_people_bevy::{
    Claims, DrivePeople, DrivePlugin, Motion, PersonAnimation, PersonClips, PersonDrive,
    PersonFace,
    anim::{Clip, ClipSet, Pose},
};
use ashlar_people_scene_bevy::{
    Ground, Happening, OpenGround, SceneAsset, SceneCamera, SceneEvent, ScenePlay, ScenePlugin,
    SceneStage, SceneView,
    scene::{Cue, Script},
};
use bevy::{prelude::*, time::TimeUpdateStrategy};

/// A frame, seconds.
const FRAME: f32 = 1.0 / 60.0;
/// The walk's speed, metres a second.
const STRIDE: f32 = 1.3;
/// The everyday driver's name.
const EVERYDAY: &str = "everyday";

const SCENE: &str = r#"(
    roles: [
        (name: "day"),
        (name: "night"),
        (name: "elder", optional: true),
    ],
    marks: {
        "post": (at: (0.0, 0.0), facing: Some(90.0)),
        "beside": (at: (1.2, 0.8)),
        "aside": (at: (-2.0, 2.5)),
        "away": (at: (-5.0, 0.0)),
        "cam": (at: (3.0, -4.0)),
    },
    tracks: {
        "day": [
            Wait(Reached("night", "here")),
            Face(Role("night")),
            Look(Some(Role("night"))),
            Say(line: "Quiet on the road.", for: 2.5),
            Point("said"),
            Wait(Reached("night", "answered")),
            Expression(Some(Smile)),
            Play(clip: "wave"),
            Walk(to: "away"),
        ],
        "night": [
            Walk(to: "beside"),
            Point("here"),
            Face(Role("day")),
            Wait(Reached("day", "said")),
            Say(line: "It will be.", for: 2.0),
            Point("answered"),
        ],
        "elder": [
            Walk(to: "aside"),
            Wait(Reached("night", "answered")),
            Say(line: "Mind the lamps.", for: 2.0),
        ],
    },
    camera: [
        (frame: Fixed(from: "cam", look: Role("day")), fov: 40.0, lasts: Reached("night", "here")),
        (frame: TwoShot(a: "day", b: "night"), fov: 35.0, lasts: Reached("day", "said")),
        (frame: CloseUp(on: "elder"), fov: 25.0, lasts: For(2.0)),
    ],
)"#;

/// Somebody driven by the everyday driver: they go on at `velocity` from wherever they
/// are, as long as nobody else has them.
#[derive(Component)]
struct Everyday {
    velocity: Vec2,
}

fn everyday(time: Res<Time>, mut people: Query<(&Everyday, &Claims, &mut PersonDrive)>) {
    for (everyday, claims, mut drive) in &mut people {
        if !claims.drives(EVERYDAY) {
            continue;
        }
        let step = everyday.velocity * time.delta_secs();
        let walking = everyday.velocity.length() > 0.0;
        let metres = match &drive.motion {
            Motion::Travel { metres, .. } => *metres,
            _ => 0.0,
        };
        *drive = PersonDrive {
            at: drive.at + Vec3::new(step.x, 0.0, step.y),
            facing: if walking {
                everyday.velocity.normalize()
            } else {
                drive.facing
            },
            seen: true,
            motion: if walking {
                Motion::Travel {
                    clip: "walk".to_owned(),
                    metres: metres + step.length(),
                }
            } else {
                Motion::Play {
                    clip: "idle".to_owned(),
                    time: time.elapsed_secs(),
                }
            },
            leaving: None,
            look: None,
        };
    }
}

/// Everything the scenes said, in order.
#[derive(Resource, Default)]
struct Heard(Vec<Happening>);

fn hear(mut events: MessageReader<SceneEvent>, mut heard: ResMut<Heard>) {
    heard
        .0
        .extend(events.read().map(|event| event.what.clone()));
}

fn clips() -> PersonClips {
    let pose = Pose {
        rotations: vec![Quat::IDENTITY; 4],
        pelvis_offset: Vec3::ZERO,
    };
    let mut set = ClipSet::default();
    for (name, speed, looped, frames) in [
        ("walk", STRIDE, true, 33),
        ("jog", 3.0, true, 20),
        ("idle", 0.0, true, 120),
        ("talk", 0.0, true, 90),
        ("wave", 0.0, false, 72),
    ] {
        set.insert(
            Clip::new(name, vec![pose.clone(); frames], speed, looped).expect("it has poses"),
        );
    }
    PersonClips::from_set(&set)
}

struct Stage {
    app: App,
    day: Entity,
    night: Entity,
    elder: Entity,
    camera: Entity,
    script: Handle<SceneAsset>,
}

fn stage() -> Stage {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            FRAME,
        )))
        .add_plugins((DrivePlugin, ScenePlugin::<OpenGround>::default()))
        .insert_resource(OpenGround)
        .init_resource::<Heard>()
        .add_systems(Update, everyday.in_set(DrivePeople::Write))
        .add_systems(Last, hear);
    let mut person = |at: Vec3, velocity: Vec2| {
        app.world_mut()
            .spawn((
                Everyday { velocity },
                PersonDrive {
                    at,
                    seen: true,
                    facing: Vec2::X,
                    ..default()
                },
                Claims::default(),
                PersonAnimation::default(),
                clips(),
                Transform::from_translation(at),
                Visibility::Inherited,
            ))
            .id()
    };
    let day = person(Vec3::ZERO, Vec2::ZERO);
    let night = person(Vec3::new(-6.0, 0.0, 0.5), Vec2::X * STRIDE);
    let elder = person(Vec3::new(-4.0, 0.0, 6.0), Vec2::ZERO);
    let camera = app
        .world_mut()
        .spawn((
            SceneCamera::default(),
            Transform::from_xyz(10.0, 2.0, 10.0),
            Projection::Perspective(PerspectiveProjection::default()),
        ))
        .id();
    let script = Script::from_ron(SCENE).expect("the scene reads");
    let script = app
        .world_mut()
        .resource_mut::<Assets<SceneAsset>>()
        .add(SceneAsset(script));
    // A few frames of the everyday before the scene.
    for _ in 0..10 {
        app.update();
    }
    Stage {
        app,
        day,
        night,
        elder,
        camera,
        script,
    }
}

impl Stage {
    fn play(&mut self, with_elder: bool) -> Entity {
        let mut play = ScenePlay::new(self.script.clone())
            .cast("day", self.day)
            .cast("night", self.night);
        if with_elder {
            play = play.cast("elder", self.elder);
        }
        self.app.world_mut().spawn(play).id()
    }

    fn drive(&self, person: Entity) -> PersonDrive {
        self.app
            .world()
            .get::<PersonDrive>(person)
            .expect("a drive")
            .clone()
    }

    fn scene(&self, scene: Entity) -> &ScenePlay {
        self.app.world().get::<ScenePlay>(scene).expect("a scene")
    }

    fn scene_mut(&mut self, scene: Entity) -> Mut<'_, ScenePlay> {
        self.app
            .world_mut()
            .get_mut::<ScenePlay>(scene)
            .expect("a scene")
    }

    fn holds(&self, person: Entity) -> bool {
        self.app
            .world()
            .get::<Claims>(person)
            .expect("claims")
            .holds("scene")
    }

    fn heard(&self) -> &[Happening] {
        &self.app.world().resource::<Heard>().0
    }
}

#[test]
fn a_scene_takes_its_people_plays_through_and_gives_them_back_where_it_leaves_them() {
    let mut stage = stage();
    let people = [stage.day, stage.night, stage.elder];
    let mut before: Vec<PersonDrive> = people.iter().map(|p| stage.drive(*p)).collect();
    let scene = stage.play(true);
    let mut frames = 0;
    let mut was_playing = false;
    let mut faces = 0;
    while frames < 60 * 60 {
        stage.app.update();
        frames += 1;
        let now: Vec<PersonDrive> = people.iter().map(|p| stage.drive(*p)).collect();
        // Nobody jumps or spins, as the scene takes them, while it has them, or as it
        // gives them back.
        for (index, (was, is)) in before.iter().zip(&now).enumerate() {
            let moved = was.at.distance(is.at);
            assert!(
                moved <= STRIDE * FRAME * 1.05 + 1e-4,
                "{index} moved {moved} m in frame {frames}"
            );
            let turned = was.facing.angle_to(is.facing).abs();
            assert!(
                turned <= 4.0 * FRAME + 1e-3,
                "{index} turned {turned} in frame {frames}"
            );
        }
        before = now;
        let playing = stage.scene(scene).playing();
        if playing {
            assert!(people.iter().all(|person| stage.holds(*person)));
            faces += usize::from(
                stage
                    .app
                    .world()
                    .get::<PersonFace>(stage.day)
                    .is_some_and(|face| face.weight("jawOpen") > 0.03),
            );
        }
        if was_playing && !playing {
            break;
        }
        was_playing = playing;
    }
    assert!(stage.scene(scene).over(), "the scene ends");
    assert!(faces > 20, "the day watchman's mouth moves as he speaks");
    // Let go, they are driven by their everyday driver again from where they were left:
    // the night watchman walks on east from beside the post.
    assert!(people.iter().all(|person| !stage.holds(*person)));
    let left = stage.drive(stage.night).at;
    assert!(left.distance(Vec3::new(1.2, 0.0, 0.8)) < STRIDE * FRAME * 2.0);
    for _ in 0..60 {
        stage.app.update();
    }
    let on = stage.drive(stage.night).at;
    assert!(
        (on.x - left.x - STRIDE).abs() < 0.05,
        "a second's walk on: {left} to {on}"
    );
    for person in people {
        assert!(stage.app.world().get::<PersonFace>(person).is_none());
    }

    let heard = stage.heard();
    assert_eq!(heard.first(), Some(&Happening::Started));
    assert_eq!(heard.last(), Some(&Happening::Ended));
    let lines: Vec<&str> = heard
        .iter()
        .filter_map(|happening| match happening {
            Happening::Cue(Cue::Line { role, .. }) => Some(role.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(lines, ["day", "night", "elder"]);
}

#[test]
fn the_scene_camera_goes_where_the_shots_are_and_back_after() {
    let mut stage = stage();
    let scene = stage.play(true);
    stage.app.update();
    stage.app.update();
    let view = stage.app.world().resource::<SceneView>().0.expect("a shot");
    let camera = *stage
        .app
        .world()
        .get::<Transform>(stage.camera)
        .expect("a camera");
    assert!(camera.translation.distance(view.eye) < 1e-4);
    assert!(camera.translation.distance(Vec3::new(3.0, 1.6, -4.0)) < 1e-4);
    stage.scene_mut(scene).skip();
    for _ in 0..3 {
        stage.app.update();
    }
    let world = stage.app.world();
    assert_eq!(world.resource::<SceneView>().0, None);
    let back = world.get::<Transform>(stage.camera).expect("a camera");
    assert!(back.translation.distance(Vec3::new(10.0, 2.0, 10.0)) < 1e-4);
    let Some(Projection::Perspective(perspective)) = world.get::<Projection>(stage.camera) else {
        panic!("a perspective");
    };
    assert!((perspective.fov - PerspectiveProjection::default().fov).abs() < 1e-6);
}

#[test]
fn skipped_everybody_is_put_where_the_script_leaves_them_and_let_go() {
    let mut stage = stage();
    let scene = stage.play(true);
    for _ in 0..30 {
        stage.app.update();
    }
    stage.scene_mut(scene).skip();
    stage.app.update();
    assert!(stage.scene(scene).over());
    assert!(
        stage
            .drive(stage.day)
            .at
            .distance(Vec3::new(-5.0, 0.0, 0.0))
            < 1e-4
    );
    assert!(
        stage
            .drive(stage.elder)
            .at
            .distance(Vec3::new(-2.0, 0.0, 2.5))
            < 1e-4
    );
    assert!(!stage.holds(stage.day));
    let heard = stage.heard();
    assert!(heard.contains(&Happening::Skipped));
    assert_eq!(heard.last(), Some(&Happening::Ended));
    // The lines skipped are not said.
    let lines = heard
        .iter()
        .filter(|happening| matches!(happening, Happening::Cue(Cue::Line { .. })))
        .count();
    assert_eq!(lines, 0);
}

#[test]
fn a_still_held_at_a_time_is_the_same_however_long_it_is_held() {
    let take = |settle: usize| {
        let mut stage = stage();
        let scene = stage.play(true);
        stage.scene_mut(scene).hold_at(9.0);
        for _ in 0..settle {
            stage.app.update();
        }
        let staged = stage.scene(scene).staged().expect("planned").clone();
        let drives: Vec<PersonDrive> = [stage.day, stage.night, stage.elder]
            .iter()
            .map(|person| stage.drive(*person))
            .collect();
        (drives, staged.length(), stage.scene(scene).time())
    };
    let (one, length, time) = take(5);
    let (two, _, _) = take(40);
    assert_eq!(one, two);
    assert!((time - 9.0).abs() < 1e-6, "held at 9 s: {time}");
    assert!(length > 9.0);
}

#[test]
fn a_stronger_claim_on_an_optional_role_loses_them_and_the_scene_goes_on() {
    let mut stage = stage();
    let scene = stage.play(true);
    for _ in 0..60 {
        stage.app.update();
    }
    let elder = stage.elder;
    stage
        .app
        .world_mut()
        .get_mut::<Claims>(elder)
        .expect("claims")
        .claim("storm", 500);
    stage.app.update();
    assert!(stage.scene(scene).playing(), "the scene goes on");
    assert!(stage.holds(stage.day) && stage.holds(stage.night));
    let claims = stage.app.world().get::<Claims>(elder).expect("claims");
    assert!(
        claims.iter().all(|claim| claim.by != "scene"),
        "the scene let the elder go for good"
    );
    assert!(stage.heard().contains(&Happening::Lost("elder".to_owned())));
    // The storm lets go of her; she is the everyday driver's again, not the scene's.
    stage
        .app
        .world_mut()
        .get_mut::<Claims>(elder)
        .expect("claims")
        .release("storm");
    for _ in 0..60 * 30 {
        stage.app.update();
        if stage.scene(scene).over() {
            break;
        }
        assert!(!stage.holds(elder));
    }
    assert_eq!(stage.heard().last(), Some(&Happening::Ended));
    let elder_lines = stage
        .heard()
        .iter()
        .filter(|happening| {
            matches!(happening, Happening::Cue(Cue::Line { role, .. }) if role == "elder")
        })
        .count();
    assert_eq!(elder_lines, 0);
}

#[test]
fn a_stronger_claim_on_a_role_the_scene_needs_stops_it_and_lets_everybody_go() {
    let mut stage = stage();
    let scene = stage.play(true);
    for _ in 0..60 {
        stage.app.update();
    }
    let night_at = stage.drive(stage.night).at;
    stage
        .app
        .world_mut()
        .get_mut::<Claims>(stage.night)
        .expect("claims")
        .claim("fight", 500);
    stage.app.update();
    assert!(stage.scene(scene).over());
    assert!(!stage.holds(stage.day) && !stage.holds(stage.elder));
    assert_eq!(stage.heard().last(), Some(&Happening::Stopped));
    // Let go where they stood: the day watchman is at his post.
    assert!(stage.drive(stage.day).at.distance(Vec3::ZERO) < 0.05);
    assert!(stage.drive(stage.night).at.distance(night_at) < 0.05);
}

#[test]
fn a_scene_plays_without_an_optional_role_nobody_was_cast_in() {
    let mut stage = stage();
    let scene = stage.play(false);
    let elder_at = stage.drive(stage.elder).at;
    for _ in 0..60 * 40 {
        stage.app.update();
        if stage.scene(scene).over() {
            break;
        }
    }
    assert_eq!(stage.heard().last(), Some(&Happening::Ended));
    assert!(
        stage.drive(stage.elder).at.distance(elder_at) < 1e-4,
        "she was never in it"
    );
}

/// Ground that comes in when the game has loaded it, as a game's does: not known, and then
/// at a height.
#[derive(Resource, Default)]
struct Loading(Option<f32>);

impl SceneStage for Loading {
    fn ground(&self, _: Vec2) -> Ground {
        self.0.map_or(Ground::Unknown, Ground::At)
    }
}

/// The night watchman comes on at the road and walks up to the post.
const ENTRANCE: &str = r#"(
    roles: [(name: "day"), (name: "night", enter: Some("road"))],
    marks: {
        "post": (at: (0.0, 0.0)),
        "beside": (at: (1.2, 0.8)),
        "road": (at: (-20.0, 0.0)),
    },
    tracks: {
        "day": [Wait(Reached("night", "here"))],
        "night": [Walk(to: "beside"), Point("here")],
    },
)"#;

/// Somebody a game spawns only once they are seen, as presence by distance does.
#[derive(Component)]
struct SpawnedWhenSeen;

fn spawn_when_seen(
    mut commands: Commands,
    people: Query<(Entity, &PersonDrive), (With<SpawnedWhenSeen>, Without<PersonClips>)>,
) {
    for (person, drive) in &people {
        if drive.seen {
            commands.entity(person).insert(clips());
        }
    }
}

#[test]
fn somebody_entering_where_the_ground_is_not_known_is_not_shown_until_it_is() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            FRAME,
        )))
        .add_plugins((DrivePlugin, ScenePlugin::<Loading>::default()))
        .init_resource::<Loading>()
        .add_systems(
            Update,
            spawn_when_seen
                .after(DrivePeople::Write)
                .before(DrivePeople::Apply),
        );
    let day = app
        .world_mut()
        .spawn((
            PersonDrive {
                at: Vec3::new(0.0, 3.3, 0.0),
                seen: true,
                ..default()
            },
            Claims::default(),
            PersonAnimation::default(),
            clips(),
            Transform::from_xyz(0.0, 3.3, 0.0),
            Visibility::Inherited,
        ))
        .id();
    // Asleep at home, his drive at a height nobody set.
    let night = app
        .world_mut()
        .spawn((
            SpawnedWhenSeen,
            PersonDrive::default(),
            Claims::default(),
            PersonAnimation::default(),
            Transform::default(),
            Visibility::Hidden,
        ))
        .id();
    let script = Script::from_ron(ENTRANCE).expect("the scene reads");
    let script = app
        .world_mut()
        .resource_mut::<Assets<SceneAsset>>()
        .add(SceneAsset(script));
    let scene = app
        .world_mut()
        .spawn(ScenePlay::new(script).cast("day", day).cast("night", night))
        .id();
    let shown = |app: &App, person: Entity| {
        let world = app.world();
        let drive = world.get::<PersonDrive>(person).expect("a drive");
        let drawn = *world.get::<Visibility>(person).expect("a visibility") != Visibility::Hidden;
        let at = world.get::<Transform>(person).expect("a place").translation;
        (drive.seen, drawn, at)
    };
    // The ground at the road is not known: he is put there, but neither seen nor spawned.
    for _ in 0..30 {
        app.update();
        let (seen, drawn, _) = shown(&app, night);
        assert!(!seen && !drawn, "nobody is shown on ground not known");
        assert!(app.world().get::<PersonClips>(night).is_none());
    }
    let play = app.world().get::<ScenePlay>(scene).expect("a scene");
    assert!(!play.playing() && !play.over(), "the scene waits for him");
    // The ground comes in. From the first frame he is seen he stands on it, and so does
    // everybody else the scene shows.
    app.world_mut().resource_mut::<Loading>().0 = Some(3.3);
    let mut came = false;
    for _ in 0..120 {
        app.update();
        for person in [day, night] {
            let (seen, drawn, at) = shown(&app, person);
            if seen || drawn {
                assert!((at.y - 3.3).abs() < 1e-4, "drawn at {at}");
            }
        }
        came |= shown(&app, night).1;
    }
    assert!(came, "he comes on");
    assert!(
        app.world()
            .get::<ScenePlay>(scene)
            .expect("a scene")
            .playing()
    );
    // Ground that goes out of what the game knows takes them out of sight with it.
    app.world_mut().resource_mut::<Loading>().0 = None;
    app.update();
    for person in [day, night] {
        let (seen, drawn, _) = shown(&app, person);
        assert!(!seen && !drawn, "nobody is shown on ground not known");
    }
}

#[test]
fn ending_a_second_scene_does_not_clobber_active_camera_scene_view() {
    let mut stage = stage();
    let main_scene = stage.play(false);
    // Spawn a short camera-less background scene on `elder` that finishes quickly.
    let bg_script = Script::from_ron(
        r#"(
            roles: [(name: "elder")],
            tracks: { "elder": [Wait(For(0.1))] },
        )"#,
    )
    .expect("bg script");
    let bg_handle = stage
        .app
        .world_mut()
        .resource_mut::<Assets<SceneAsset>>()
        .add(SceneAsset(bg_script));
    let bg_scene = stage
        .app
        .world_mut()
        .spawn(
            ScenePlay::new(bg_handle)
                .cast("elder", stage.elder)
                .at_priority(50),
        )
        .id();

    // Advance until `bg_scene` ends while `main_scene` is still playing.
    let mut bg_ended = false;
    for _ in 0..30 {
        stage.app.update();
        if stage.scene(bg_scene).over() {
            bg_ended = true;
            assert!(stage.scene(main_scene).playing());
            assert!(
                stage.app.world().resource::<SceneView>().0.is_some(),
                "ending a camera-less scene clobbered SceneView"
            );
            break;
        }
    }
    assert!(bg_ended, "background scene should finish during test");
}
