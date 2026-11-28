//! A person driven by a driver written here, in a headless app, with no plan of a day
//! anywhere in the build: `ashlar-people-bevy` is not tied to one way of deciding what
//! people do.

use ashlar_people_bevy::{
    Claims, DrivePeople, DrivePlugin, Leaving, LookAt, Motion, PersonAnimation, PersonClips,
    PersonDrive,
    anim::{Clip, ClipSet, Pose},
};
use bevy::prelude::*;

/// What the stroller's walk travels at, metres a second.
const STRIDE: f32 = 1.25;

/// A person who walks east a tenth of a metre each frame, as long as nobody else
/// has them.
#[derive(Component)]
struct Stroller {
    walked: f32,
}

fn stroll(mut people: Query<(&mut Stroller, &Claims, &mut PersonDrive)>) {
    for (mut stroller, claims, mut drive) in &mut people {
        if !claims.drives("stroll") {
            continue;
        }
        stroller.walked += 0.1;
        *drive = PersonDrive {
            at: Vec3::new(stroller.walked, 0.0, 0.0),
            facing: Vec2::X,
            seen: true,
            motion: Motion::Travel {
                clip: "walk".to_owned(),
                metres: stroller.walked,
            },
            leaving: None,
            look: None,
        };
    }
}

/// A scene that takes the stroller over: it stands them by a door, looking at it.
#[derive(Resource)]
struct Scene {
    running: bool,
}

fn scene(scene: Res<Scene>, mut people: Query<(&mut Claims, &mut PersonDrive)>) {
    for (mut claims, mut drive) in &mut people {
        if !scene.running {
            claims.release("scene");
            continue;
        }
        claims.claim("scene", 10);
        if claims.holds("scene") {
            *drive = PersonDrive {
                at: Vec3::new(-3.0, 0.2, 4.0),
                facing: Vec2::NEG_Y,
                seen: true,
                motion: Motion::Play {
                    clip: "idle".to_owned(),
                    time: 2.0,
                },
                leaving: Some(Leaving {
                    clip: "walk".to_owned(),
                    time: 0.5,
                    progress: 0.25,
                }),
                look: Some(LookAt::always(Vec3::new(-3.0, 1.6, 2.0))),
            };
        }
    }
}

fn clips() -> PersonClips {
    let pose = Pose {
        rotations: vec![Quat::IDENTITY; 4],
        pelvis_offset: Vec3::ZERO,
    };
    let mut set = ClipSet::default();
    for (name, speed) in [("walk", STRIDE), ("idle", 0.0)] {
        set.insert(Clip::new(name, vec![pose.clone(); 8], speed, true).expect("it has poses"));
    }
    PersonClips::from_set(&set)
}

fn app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins(DrivePlugin)
        .insert_resource(Scene { running: false })
        .add_systems(Update, (scene, stroll).chain().in_set(DrivePeople::Write));
    let person = app
        .world_mut()
        .spawn((
            Stroller { walked: 0.0 },
            PersonDrive::default(),
            Claims::default(),
            PersonAnimation::default(),
            clips(),
            Transform::default(),
            Visibility::Hidden,
        ))
        .id();
    (app, person)
}

fn state(app: &App, person: Entity) -> (Transform, Visibility, &PersonAnimation) {
    let world = app.world();
    (
        *world.get::<Transform>(person).expect("a transform"),
        *world.get::<Visibility>(person).expect("a visibility"),
        world.get::<PersonAnimation>(person).expect("an animation"),
    )
}

#[test]
fn a_person_goes_where_a_hand_written_driver_says_and_a_claim_takes_them_over() {
    let (mut app, person) = app();
    for _ in 0..10 {
        app.update();
    }
    let (transform, visibility, animation) = state(&app, person);
    assert_eq!(visibility, Visibility::Inherited);
    assert!((transform.translation.x - 1.0).abs() < 1e-4);
    // Facing east, a person's `+Z` is the world's `+X`.
    assert!((transform.rotation * Vec3::Z).distance(Vec3::X) < 1e-5);
    assert_eq!(animation.clip.as_deref(), Some("walk"));
    assert!(!animation.playing, "the driver keeps the clock");
    assert!(
        (animation.time - 1.0 / STRIDE).abs() < 1e-4,
        "a metre into the walk is a metre's worth of its clip: {}",
        animation.time
    );

    // A scene claims them; the stroller stops writing, and they are where the scene puts
    // them.
    app.world_mut().resource_mut::<Scene>().running = true;
    for _ in 0..5 {
        app.update();
    }
    let (transform, _, animation) = state(&app, person);
    assert_eq!(transform.translation, Vec3::new(-3.0, 0.2, 4.0));
    assert_eq!(
        (animation.clip.as_deref(), animation.time),
        (Some("idle"), 2.0)
    );
    assert_eq!(
        animation
            .leaving
            .as_ref()
            .map(|leaving| leaving.clip.as_str()),
        Some("walk")
    );
    assert!(
        animation.look.x.abs() < 1e-4 && animation.look.y > 0.0,
        "looks down at the door"
    );
    assert!(
        app.world()
            .get::<Stroller>(person)
            .expect("a stroller")
            .walked
            < 1.05,
        "the stroller did not walk while the scene had them"
    );

    // Released, the stroller has them again from where they left off.
    app.world_mut().resource_mut::<Scene>().running = false;
    app.update();
    let (transform, ..) = state(&app, person);
    assert!((transform.translation.x - 1.1).abs() < 1e-4);

    // A driver that says they are not seen hides them, and leaves them where they were.
    app.world_mut()
        .get_mut::<Claims>(person)
        .expect("claims")
        .claim("gone", 1);
    app.world_mut()
        .get_mut::<PersonDrive>(person)
        .expect("a drive")
        .seen = false;
    app.update();
    let (hidden, visibility, _) = state(&app, person);
    assert_eq!(visibility, Visibility::Hidden);
    assert_eq!(hidden.translation, transform.translation);
}
