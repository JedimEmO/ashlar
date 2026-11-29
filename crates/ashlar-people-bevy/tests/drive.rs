//! A person driven by a driver written here, in a headless app, with no plan of a day
//! anywhere in the build: `ashlar-people-bevy` is not tied to one way of deciding what
//! people do.
//!
//! The rest poses a person on the synthetic body: a hand a driver puts somewhere, feet on a
//! step, a cut from one clip to another, and a turn too slow for any deadband.

use ashlar_people_bevy::{
    AnimatePlugin, AshlarPerson, BoneRestPose, Claims, DrivePeople, DrivePlugin, Leaving, LookAt,
    Motion, PeopleGround, PeopleGroundPlugin, PersonAnimation, PersonClips, PersonDrive,
    PersonFeet, PersonReach, PersonRig, Reach, SocketId,
    anim::{self, Clip, ClipSet, Contacts, Gait, Pose, Rig, stand},
    known_bone_name,
};
use bevy::{prelude::*, time::TimeUpdateStrategy};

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

/// A person on the synthetic body, spawned as the dressing spawns one: their bones under
/// their root, each with its rest, and a grip under each hand. Nothing here has a
/// `Visibility`, so with no visibility worked out everybody is drawn.
struct Built {
    root: Entity,
    bones: std::collections::BTreeMap<String, Entity>,
    grips: [Entity; 2],
}

/// The grip a hand holds things at, from the hand's joint.
const GRIP: Vec3 = Vec3::new(0.0, -0.03, 0.06);

/// The synthetic body's bones, cooked as the content step cooks them.
fn cooked_bones() -> Vec<ashlar_people::cooked::CookedBone> {
    let pack = ashlar_people::build_synthetic_pack();
    let person = ashlar_people::generate_character(
        &pack,
        &ashlar_people::CharacterSpec::default(),
        ashlar_people::BodyRegionMask::NONE,
    )
    .expect("the synthetic character");
    let skeleton = &person.skeleton;
    let rig = Rig::new(skeleton).expect("a rig");
    let relaxed = stand::relaxed(&rig, &Gait::default());
    skeleton
        .bones
        .iter()
        .enumerate()
        .map(|(index, bone)| ashlar_people::cooked::CookedBone {
            name: bone.name.clone(),
            parent: bone.parent,
            translation: bone.local_translation.to_array(),
            rotation: bone.local_rotation.to_array(),
            relaxed: relaxed.rotations[index].to_array(),
            relaxed_offset: if index == rig.pelvis {
                relaxed.pelvis_offset.to_array()
            } else {
                [0.0; 3]
            },
            role: None,
            twist: None,
        })
        .collect()
}

/// The relaxed stand of `rig` as a pose.
fn relaxed(rig: &Rig) -> Pose {
    stand::relaxed(rig, &Gait::default())
}

/// Spawns a person standing at `at`, facing `+Z`, playing `clip` of `clips`.
fn spawn_person(app: &mut App, clips: &ClipSet, clip: Option<&str>, at: Vec3) -> Built {
    let bones = cooked_bones();
    let rig = Rig::from_cooked(&bones).expect("a rig");
    let clips = PersonClips::from_set(clips);
    let contacts: std::collections::BTreeMap<String, Contacts> = clips
        .0
        .clips()
        .iter()
        .map(|clip| (clip.name.clone(), Contacts::of_compressed(&rig, clip)))
        .collect();
    let world = app.world_mut();
    let root = world.spawn(Transform::from_translation(at)).id();
    let mut joints = Vec::new();
    let mut named = std::collections::BTreeMap::new();
    for (index, bone) in bones.iter().enumerate() {
        let translation = Vec3::from_array(bone.translation);
        let rotation = Quat::from_array(bone.rotation);
        let joint = world
            .spawn((
                Transform {
                    translation,
                    rotation,
                    scale: Vec3::ONE,
                },
                BoneRestPose {
                    name: known_bone_name(&bone.name),
                    translation,
                    rotation,
                    index,
                    relaxed: Quat::from_array(bone.relaxed),
                    relaxed_offset: Vec3::from_array(bone.relaxed_offset),
                },
            ))
            .id();
        let parent = bone
            .parent
            .map_or(root, |parent| joints[usize::from(parent)]);
        world.entity_mut(parent).add_child(joint);
        joints.push(joint);
        named.insert(bone.name.clone(), joint);
    }
    let grips = [
        ("hand_l", SocketId::HandGripL),
        ("hand_r", SocketId::HandGripR),
    ]
    .map(|(hand, _)| {
        let grip = world.spawn(Transform::from_translation(GRIP)).id();
        world.entity_mut(named[hand]).add_child(grip);
        grip
    });
    world.entity_mut(root).insert((
        AshlarPerson {
            bone_entities: named.clone(),
            socket_entities: [
                (SocketId::HandGripL, grips[0]),
                (SocketId::HandGripR, grips[1]),
            ]
            .into_iter()
            .collect(),
            body_entity: root,
            eyelash_entity: None,
            morph_names: Vec::new(),
            shaped_parts: Vec::new(),
        },
        PersonAnimation {
            clip: clip.map(ToOwned::to_owned),
            ..default()
        },
        clips,
        PersonFeet {
            contacts: std::sync::Arc::new(contacts),
            lock: anim::FootLock::default(),
        },
        PersonRig(rig),
    ));
    Built {
        root,
        bones: named,
        grips,
    }
}

/// An app that poses people at 60 frames a second, with their transforms propagated.
fn posing() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin, AnimatePlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ));
    app
}

fn world_of(app: &App, entity: Entity) -> GlobalTransform {
    *app.world()
        .get::<GlobalTransform>(entity)
        .expect("a global transform")
}

/// A set of one clip that stands still in the relaxed stand, and another that holds the
/// right arm out.
fn stand_and_wave(rig: &Rig) -> ClipSet {
    let stand = relaxed(rig);
    let mut wave = stand.clone();
    let arm = rig.arm(anim::Side::Right).upper;
    wave.rotations[arm] *= Quat::from_rotation_z(1.0);
    let mut set = ClipSet::default();
    set.insert(Clip::new("stand", vec![stand; 8], 0.0, true).expect("poses"));
    set.insert(Clip::new("wave", vec![wave; 8], 0.0, true).expect("poses"));
    set
}

fn synthetic_rig() -> Rig {
    Rig::from_cooked(&cooked_bones()).expect("a rig")
}

#[test]
fn a_hand_put_somewhere_in_reach_goes_there_and_one_out_of_reach_stretches_toward_it() {
    let rig = synthetic_rig();
    let mut app = posing();
    let built = spawn_person(&mut app, &stand_and_wave(&rig), Some("stand"), Vec3::ZERO);
    for _ in 0..3 {
        app.update();
    }
    let shoulder = world_of(&app, built.bones["upperarm_r"]).translation();
    let free = world_of(&app, built.grips[1]).translation();
    let (upper, lower) = rig.arm_lengths(anim::Side::Right);

    // In reach, in front of the shoulder and below it.
    let target = shoulder + Vec3::new(0.05, -0.2, 0.3);
    app.world_mut().entity_mut(built.root).insert(PersonReach {
        right: Some(Reach {
            at: target,
            weight: 1.0,
        }),
        left: None,
    });
    for _ in 0..2 {
        app.update();
    }
    let grip = world_of(&app, built.grips[1]).translation();
    assert!(
        grip.distance(target) < 0.01,
        "the grip is {} m from the point",
        grip.distance(target)
    );
    let other = world_of(&app, built.grips[0]).translation();

    // Half of the way.
    app.world_mut()
        .get_mut::<PersonReach>(built.root)
        .expect("a reach")
        .right = Some(Reach {
        at: target,
        weight: 0.5,
    });
    app.update();
    let half = world_of(&app, built.grips[1]).translation();
    assert!(
        half.distance(target) > 0.02 && half.distance(free) > 0.02,
        "half way is between where the clip has the hand and the point: {half}"
    );

    // Out of reach: the arm is straight toward the point.
    let far = shoulder + Vec3::new(0.0, 0.0, 2.0);
    app.world_mut()
        .get_mut::<PersonReach>(built.root)
        .expect("a reach")
        .right = Some(Reach {
        at: far,
        weight: 1.0,
    });
    app.update();
    let wrist = world_of(&app, built.bones["hand_r"]).translation();
    let along = (wrist - shoulder).normalize();
    assert!(
        along.angle_between((far - shoulder).normalize()) < 0.15,
        "the arm points at it: {along}"
    );
    assert!(
        wrist.distance(shoulder) > 0.98 * (upper + lower),
        "and is straight: {} of {}",
        wrist.distance(shoulder),
        upper + lower
    );
    let grip = world_of(&app, built.grips[1]).translation();
    assert!(grip.distance(far) < free.distance(far) - 0.3);
    assert!(
        world_of(&app, built.grips[0]).translation().distance(other) < 1e-4,
        "the other hand is the clip's"
    );

    // Let go, the hand is the clip's again.
    app.world_mut()
        .entity_mut(built.root)
        .remove::<PersonReach>();
    app.update();
    assert!(world_of(&app, built.grips[1]).translation().distance(free) < 1e-4);
}

/// Ground a step high where `x` is above `edge`, and level below it.
#[derive(Resource)]
struct Step {
    edge: f32,
    rise: f32,
}

impl PeopleGround for Step {
    fn ground(&self, at: Vec3) -> Option<(f32, Vec3)> {
        let height = if at.x > self.edge { self.rise } else { 0.0 };
        Some((height, Vec3::Y))
    }
}

/// Where the feet and the pelvis of a person standing at `at` are after a second, with
/// `ground` under them or level ground.
fn stood(at: Vec3, ground: Option<Step>) -> [Vec3; 3] {
    let rig = synthetic_rig();
    let mut app = posing();
    if let Some(ground) = ground {
        app.insert_resource(ground)
            .add_plugins(PeopleGroundPlugin::<Step>::default());
    }
    let built = spawn_person(&mut app, &stand_and_wave(&rig), Some("stand"), at);
    for _ in 0..60 {
        app.update();
    }
    ["foot_l", "foot_r", "hips"].map(|bone| world_of(&app, built.bones[bone]).translation())
}

#[test]
fn a_foot_over_a_step_stands_on_it_and_over_lower_ground_the_pelvis_lets_it_down() {
    let [left, right, pelvis] = stood(Vec3::ZERO, None);
    assert!(left.x > 0.02 && right.x < -0.02, "the left foot is at +x");

    // Stood beside a 10 cm step, the left foot over it: the left foot is on it, the right
    // and the pelvis are where they were.
    let [on_left, on_right, on_pelvis] = stood(
        Vec3::ZERO,
        Some(Step {
            edge: 0.0,
            rise: 0.1,
        }),
    );
    assert!(
        (on_left.y - left.y - 0.1).abs() < 0.01,
        "the left foot is on the step: {} over {}",
        on_left.y,
        left.y
    );
    assert!((on_right.y - right.y).abs() < 0.01, "{on_right} {right}");
    assert!(
        (on_pelvis.y - pelvis.y).abs() < 0.01,
        "{on_pelvis} {pelvis}"
    );

    // Put on the step, the right foot over its edge: the right foot goes down to the
    // ground, and the pelvis comes down with it.
    let at = Vec3::new(0.0, 0.1, 0.0);
    let [up_left, up_right, up_pelvis] = stood(at, None);
    let [down_left, down_right, down_pelvis] = stood(
        at,
        Some(Step {
            edge: 0.0,
            rise: 0.1,
        }),
    );
    assert!(
        (down_left.y - up_left.y).abs() < 0.01,
        "{down_left} {up_left}"
    );
    assert!(
        (up_right.y - down_right.y - 0.1).abs() < 0.01,
        "the right foot is on the ground below: {} under {}",
        down_right.y,
        up_right.y
    );
    let dropped = up_pelvis.y - down_pelvis.y;
    assert!(
        (0.07..0.11).contains(&dropped),
        "the pelvis comes down {dropped} m"
    );
}

#[test]
fn a_cut_from_one_clip_to_another_moves_no_bone_far_in_a_frame() {
    let rig = synthetic_rig();
    let mut app = posing();
    let built = spawn_person(&mut app, &stand_and_wave(&rig), Some("stand"), Vec3::ZERO);
    for _ in 0..5 {
        app.update();
    }
    let arm = built.bones["upperarm_r"];
    let rotation = |app: &App| app.world().get::<Transform>(arm).expect("a bone").rotation;
    let mut was = rotation(&app);
    app.world_mut()
        .get_mut::<PersonAnimation>(built.root)
        .expect("animated")
        .clip = Some("wave".to_owned());
    // The clip turns the arm a radian. Blended away over 0.3 s it turns no more than a
    // seventh of that in a frame, and is still turning ten frames on.
    let mut most = 0.0f32;
    let mut turning = 0;
    for frame in 0..40 {
        app.update();
        let now = rotation(&app);
        let turned = now.angle_between(was);
        most = most.max(turned);
        if turned > 1e-3 {
            turning = frame;
        }
        was = now;
    }
    assert!(most < 0.15, "a bone turned {most} rad in one frame");
    assert!(turning >= 10, "the change was over in {turning} frames");
    // And then the arm is as the new clip has it.
    let arm_rest = *app.world().get::<BoneRestPose>(arm).expect("a rest");
    let wanted =
        (arm_rest.rotation * relaxed(&rig).rotations[arm_rest.index] * Quat::from_rotation_z(1.0))
            .normalize();
    assert!(
        rotation(&app).angle_between(wanted) < 2e-3,
        "{} rad from the clip",
        rotation(&app).angle_between(wanted)
    );
}

#[test]
fn a_slow_turn_reaches_the_bone_every_frame() {
    let mut app = posing();
    let built = spawn_person(&mut app, &ClipSet::default(), None, Vec3::ZERO);
    let spine = built.bones["spine_01"];
    let rest = *app.world().get::<BoneRestPose>(spine).expect("a rest");
    for frame in 0..30u8 {
        // At rest the spine breathes `0.014 sin(1.35 t)` rad: near `t = 0`, held to the
        // clock a sixtieth apart, 0.3 mrad a frame.
        let t = f32::from(frame) / 60.0;
        {
            let mut animation = app
                .world_mut()
                .get_mut::<PersonAnimation>(built.root)
                .expect("animated");
            animation.playing = false;
            animation.time = t;
        }
        app.update();
        let wanted =
            (rest.rotation * rest.relaxed * Quat::from_rotation_x(0.014 * (t * 1.35).sin()))
                .normalize();
        let rotation = app
            .world()
            .get::<Transform>(spine)
            .expect("a bone")
            .rotation;
        // Twice the sine of half the angle between them, which unlike `angle_between`
        // tells a tenth of a milliradian from nothing in `f32`.
        let off = (rotation * wanted.inverse()).xyz().length() * 2.0;
        assert!(off < 2e-5, "frame {frame}: {off} rad off");
    }
}
