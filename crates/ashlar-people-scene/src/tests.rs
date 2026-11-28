use std::collections::BTreeMap;

use glam::{Vec2, Vec3};

use crate::{
    Actor, ClipFacts, Cue, Gaze, Ground, Motion, OpenStage, Script, Stage, StageError, Staged,
    Start,
};

/// Three people at a bridge: the day watchman at his post, the night watchman walking up
/// to take it over, and an elder who walks up behind and says something.
const BRIDGE: &str = r#"(
    roles: [
        (name: "day"),
        (name: "night", enter: Some("road")),
        (name: "elder", optional: true),
    ],
    marks: {
        "post": (at: (0.0, 0.0), facing: Some(90.0)),
        "beside": (at: (1.2, 0.8)),
        "road": (at: (-30.0, 0.0)),
        "aside": (at: (-2.0, 2.5)),
        "away": (at: (-8.0, 0.0)),
        "cam": (at: (3.0, -4.0)),
    },
    tracks: {
        "day": [
            Stand("arms-crossed"),
            Wait(Reached("night", "here")),
            Face(Role("night")),
            Look(Some(Role("night"))),
            Say(line: "Quiet on the road.", for: 2.5),
            Point("said"),
            Wait(Reached("night", "answered")),
            Expression(Some(Smile)),
            Play(clip: "wave"),
            Look(None),
            Walk(to: "away"),
            Point("gone"),
        ],
        "night": [
            Walk(to: "beside"),
            Point("here"),
            Face(Role("day")),
            Look(Some(Role("day"))),
            Wait(Reached("day", "said")),
            Say(line: "It will be.", for: 2.0),
            Point("answered"),
            Wait(Reached("day", "gone")),
            Walk(to: "post"),
        ],
        "elder": [
            Walk(to: "aside"),
            Face(Role("day")),
            Look(Some(Role("night"))),
            Wait(Reached("night", "answered")),
            Say(line: "Mind the lamps.", for: 2.0),
            Cue("bell"),
        ],
    },
    camera: [
        (frame: Fixed(from: "cam", look: Role("day")), fov: 40.0, lasts: Reached("night", "here")),
        (frame: TwoShot(a: "day", b: "night"), fov: 35.0, lasts: Reached("day", "said")),
        (frame: OverShoulder(of: "day", onto: "night"), fov: 30.0, lasts: Reached("night", "answered")),
        (frame: CloseUp(on: "elder"), fov: 25.0, lasts: For(2.0), move: Push(0.2)),
        (frame: Fixed(from: "cam", look: Role("night")), lasts: Reached("day", "gone")),
    ],
)"#;

fn script() -> Script {
    Script::from_ron(BRIDGE).expect("the bridge scene reads")
}

const WALK_SPEED: f32 = 1.3;

fn clips() -> BTreeMap<String, ClipFacts> {
    let mut clips = BTreeMap::new();
    for (name, duration, speed, looped) in [
        ("idle", 4.0, 0.0, true),
        ("walk", 1.1, WALK_SPEED, true),
        ("talk", 3.0, 0.0, true),
        ("listen", 3.0, 0.0, true),
        ("arms-crossed", 5.0, 0.0, true),
        ("wave", 2.4, 0.0, false),
    ] {
        clips.insert(
            name.to_owned(),
            ClipFacts {
                duration,
                speed,
                looped,
            },
        );
    }
    clips
}

fn actor(at: Vec3, facing: Vec2, motion: Motion) -> Actor {
    Actor {
        start: Start {
            at,
            facing,
            seen: true,
            motion,
            look: None,
        },
        gait: Some("walk".to_owned()),
        clips: clips(),
        eyes: crate::EYES,
    }
}

fn cast(with_elder: bool) -> BTreeMap<String, Actor> {
    let mut cast = BTreeMap::new();
    cast.insert(
        "day".to_owned(),
        actor(
            Vec3::ZERO,
            Vec2::X,
            Motion::Play {
                clip: "idle".to_owned(),
                time: 1.7,
            },
        ),
    );
    cast.insert(
        "night".to_owned(),
        actor(
            Vec3::new(-6.0, 0.0, 0.5),
            Vec2::X,
            Motion::Travel {
                clip: "walk".to_owned(),
                metres: 12.0,
            },
        ),
    );
    if with_elder {
        cast.insert(
            "elder".to_owned(),
            actor(
                Vec3::new(-4.0, 0.0, 6.0),
                Vec2::NEG_Y,
                Motion::Play {
                    clip: "idle".to_owned(),
                    time: 0.0,
                },
            ),
        );
    }
    cast
}

fn plan(cast: &BTreeMap<String, Actor>, lost: &BTreeMap<String, f32>) -> Staged {
    Staged::plan(&script(), cast, lost, &OpenStage).expect("the scene plans")
}

#[test]
fn waits_hold_a_role_until_another_reaches_their_point() {
    let staged = plan(&cast(true), &BTreeMap::new());
    let here = staged
        .point("night", "here")
        .expect("the night watchman arrives");
    // From six metres off he walks to the mark beside the post at his walk's own speed.
    let walk = Vec2::new(-6.0, 0.5).distance(Vec2::new(1.2, 0.8));
    assert!((here - walk / WALK_SPEED).abs() < 1e-3, "{here}");
    let said = staged
        .point("day", "said")
        .expect("the day watchman speaks");
    // The day watchman waits for him, turns to him and speaks for two and a half seconds.
    assert!(said > here + 2.5 && said < here + 2.5 + 1.5, "{said}");
    let answered = staged.point("night", "answered").expect("he answers");
    assert!((answered - (said + 2.0)).abs() < 1e-3);
    let gone = staged
        .point("day", "gone")
        .expect("the day watchman leaves");
    assert!(gone > answered + 2.4, "the wave plays once through first");
    assert!(
        staged.length() > gone,
        "the night watchman walks to the post last"
    );

    // The lines come as cues, each when it is said, the elder's with the night watchman's
    // answer since she waits for it too.
    let lines: Vec<(f32, String)> = staged
        .cues(-1.0, staged.length())
        .filter_map(|(at, cue)| match cue {
            Cue::Line { role, .. } => Some((*at, role.clone())),
            _ => None,
        })
        .collect();
    let roles: Vec<&str> = lines.iter().map(|(_, role)| role.as_str()).collect();
    assert_eq!(roles, ["day", "night", "elder"]);
    assert!((lines[2].0 - answered).abs() < 1e-3);
    let shots: Vec<usize> = staged.shots().map(|(_, _, index)| index).collect();
    assert_eq!(shots, [0, 1, 2, 3, 4]);
}

#[test]
fn a_moment_is_the_same_however_and_whenever_it_is_asked_for() {
    let cast = cast(true);
    let one = plan(&cast, &BTreeMap::new());
    let two = plan(&cast, &BTreeMap::new());
    let times = [7.3, 0.0, 12.25, 3.1, 7.3, 30.0, 0.5];
    let first: Vec<_> = times
        .iter()
        .map(|t| one.moment(*t, &OpenStage, 16.0 / 9.0))
        .collect();
    let backwards: Vec<_> = times
        .iter()
        .rev()
        .map(|t| two.moment(*t, &OpenStage, 16.0 / 9.0))
        .collect();
    for (a, b) in first.iter().zip(backwards.iter().rev()) {
        assert_eq!(a, b);
    }
}

#[test]
fn the_scene_starts_where_people_stand_and_nobody_jumps_or_spins() {
    let cast = cast(true);
    let staged = plan(&cast, &BTreeMap::new());
    let start = staged.moment(0.0, &OpenStage, 1.6);
    for (name, actor) in &cast {
        let state = &start.actors[name];
        assert!(
            state.at.distance(actor.start.at) < 1e-5,
            "{name} at {}",
            state.at
        );
        assert!(
            state.facing.angle_to(actor.start.facing).abs() < 1e-4,
            "{name}"
        );
    }
    // The day watchman goes from his idle into standing with his arms crossed, over a fade.
    let day = &start.actors["day"];
    assert_eq!(
        day.leaving.as_ref().map(|leaving| leaving.clip.as_str()),
        Some("idle")
    );
    assert!(
        day.leaving
            .as_ref()
            .is_some_and(|leaving| (leaving.time - 1.7).abs() < 1e-4)
    );
    // The night watchman walks on in the same walk, as far into it as he was.
    let Motion::Travel { clip, metres } = &start.actors["night"].motion else {
        panic!("still walking");
    };
    assert_eq!((clip.as_str(), *metres), ("walk", 12.0));

    let step = 1.0 / 60.0;
    let mut before = start;
    let mut t = 0.0;
    while t < staged.length() + 1.0 {
        t += step;
        let now = staged.moment(t, &OpenStage, 1.6);
        for (name, state) in &now.actors {
            let was = &before.actors[name];
            let moved = state.at.distance(was.at);
            assert!(
                moved <= WALK_SPEED * step * 1.05 + 1e-4,
                "{name} jumped {moved} m at {t}"
            );
            let turned = state.facing.angle_to(was.facing).abs();
            assert!(
                turned <= 4.0 * step + 1e-4,
                "{name} turned {turned} rad in a frame at {t}"
            );
            if let Some(leaving) = &state.leaving {
                assert!((0.0..1.0).contains(&leaving.progress));
            }
        }
        before = now;
    }
}

#[test]
fn skipped_to_the_end_everybody_is_where_the_script_leaves_them() {
    let staged = plan(&cast(true), &BTreeMap::new());
    let end = staged.moment(staged.length(), &OpenStage, 1.6);
    assert!(end.actors["day"].at.distance(Vec3::new(-8.0, 0.0, 0.0)) < 1e-4);
    let night = &end.actors["night"];
    assert!(night.at.distance(Vec3::ZERO) < 1e-4);
    assert!(
        night.facing.distance(Vec2::X) < 1e-3,
        "turned to the post's way: {}",
        night.facing
    );
    assert!(end.actors["elder"].at.distance(Vec3::new(-2.0, 0.0, 2.5)) < 1e-4);
    // Long after, nothing moves.
    let later = staged.moment(staged.length() + 60.0, &OpenStage, 1.6);
    for (name, state) in &later.actors {
        assert!(state.at.distance(end.actors[name].at) < 1e-5);
    }
}

#[test]
fn somebody_far_off_or_out_of_sight_is_put_at_their_entrance() {
    let mut cast = cast(true);
    let night = cast.get_mut("night").expect("cast");
    night.start.at = Vec3::new(80.0, 0.0, 40.0);
    let staged = plan(&cast, &BTreeMap::new());
    let start = staged.moment(0.0, &OpenStage, 1.6);
    assert!(
        start.actors["night"]
            .at
            .distance(Vec3::new(-30.0, 0.0, 0.0))
            < 1e-5
    );
    assert!(start.actors["night"].seen);
    let here = staged.point("night", "here").expect("he arrives");
    assert!(here > 31.0 / WALK_SPEED, "from the road: {here}");

    // Indoors and unseen is the same.
    let mut cast = self::cast(true);
    let night = cast.get_mut("night").expect("cast");
    night.start.seen = false;
    let staged = plan(&cast, &BTreeMap::new());
    assert!(
        staged.moment(0.0, &OpenStage, 1.6).actors["night"]
            .at
            .distance(Vec3::new(-30.0, 0.0, 0.0))
            < 1e-5
    );
}

#[test]
fn a_missing_optional_role_is_left_out_and_nobody_waits_for_them() {
    let with = plan(&cast(true), &BTreeMap::new());
    let without = plan(&cast(false), &BTreeMap::new());
    assert!(without.roles().all(|role| role != "elder"));
    assert_eq!(with.point("day", "gone"), without.point("day", "gone"));
    // The close-up on the elder frames as the shot before it did.
    let (start, end, _) = without
        .shots()
        .find(|(_, _, index)| *index == 3)
        .expect("the shot keeps its time");
    let middle = f32::midpoint(start, end);
    let view = without
        .moment(middle, &OpenStage, 1.6)
        .camera
        .expect("a camera");
    let before = without
        .moment(start - 0.01, &OpenStage, 1.6)
        .camera
        .expect("a camera");
    assert!(view.fov > 29f32.to_radians() && view.fov < 31f32.to_radians());
    assert!(
        view.eye.distance(before.eye) < 0.2,
        "still over the shoulder"
    );

    // A role that is not optional has to be cast.
    let mut cast = cast(true);
    cast.remove("day");
    assert_eq!(
        Staged::plan(&script(), &cast, &BTreeMap::new(), &OpenStage).err(),
        Some(StageError::Uncast("day".to_owned()))
    );
}

#[test]
fn a_role_lost_partway_ends_there_and_the_others_carry_on_as_planned_up_to_it() {
    let cast = cast(true);
    let whole = plan(&cast, &BTreeMap::new());
    let lost_at = whole.point("night", "here").expect("he arrives") + 1.0;
    let mut lost = BTreeMap::new();
    lost.insert("night".to_owned(), lost_at);
    let cut = plan(&cast, &lost);
    // Up to the loss everybody is where they were.
    for t in [0.0, 1.0, lost_at - 0.5, lost_at] {
        let (a, b) = (
            whole.moment(t, &OpenStage, 1.6),
            cut.moment(t, &OpenStage, 1.6),
        );
        for role in ["day", "elder"] {
            assert!(
                a.actors[role].at.distance(b.actors[role].at) < 1e-5,
                "{role} {t}"
            );
        }
    }
    // He never answers, so whoever waits for his answer goes on from when he was lost,
    // or from when they came to wait, if that was later.
    assert_eq!(cut.point("night", "answered"), None);
    let said = cut.point("day", "said").expect("the day watchman speaks");
    let elder = cut
        .cues(-1.0, cut.length())
        .find_map(|(at, cue)| match cue {
            Cue::Line { role, .. } if role == "elder" => Some(*at),
            _ => None,
        })
        .expect("the elder speaks");
    assert!(elder <= lost_at + 1e-3, "{elder} {lost_at}");
    assert!(cut.point("day", "gone").is_some_and(|gone| gone > said));
    assert!(cut.length() < whole.length());
}

#[test]
fn tracks_that_wait_for_each_other_are_refused() {
    let script = Script::from_ron(
        r#"(
            roles: [(name: "a"), (name: "b")],
            tracks: {
                "a": [Wait(Reached("b", "go")), Point("go")],
                "b": [Wait(Reached("a", "go")), Point("go")],
            },
        )"#,
    )
    .expect("reads");
    let mut cast = BTreeMap::new();
    for name in ["a", "b"] {
        cast.insert(name.to_owned(), actor(Vec3::ZERO, Vec2::Y, Motion::Rest));
    }
    assert!(matches!(
        Staged::plan(&script, &cast, &BTreeMap::new(), &OpenStage),
        Err(StageError::Stuck(_))
    ));
}

#[test]
fn a_look_and_a_face_come_on_by_degrees_and_a_line_moves_the_mouth() {
    let staged = plan(&cast(true), &BTreeMap::new());
    let here = staged.point("night", "here").expect("he arrives");
    let said = staged.point("day", "said").expect("said");
    // While he says his line the day watchman's mouth moves, and not once it is said.
    let talking = (0..50_i16)
        .map(|i| said - 2.5 + 0.05 * f32::from(i))
        .filter(|t| {
            staged.moment(*t, &OpenStage, 1.6).actors["day"]
                .face
                .iter()
                .any(|(name, weight)| name == "jawOpen" && *weight > 0.03)
        })
        .count();
    assert!(talking > 10, "{talking}");
    let after = staged.moment(said + 0.3, &OpenStage, 1.6);
    assert!(
        after.actors["day"]
            .face
            .iter()
            .all(|(name, _)| name != "jawOpen")
    );
    // The look at the night watchman comes on from straight ahead.
    let aside = |t: f32| {
        let moment = staged.moment(t, &OpenStage, 1.6);
        let day = &moment.actors["day"];
        day.look.map_or(0.0, |gaze: Gaze| {
            let to = Vec2::new(gaze.at.x - day.at.x, gaze.at.z - day.at.z);
            day.facing.angle_to(to).abs()
        })
    };
    let night_at = staged.moment(here, &OpenStage, 1.6).actors["night"].at;
    assert!(night_at.distance(Vec3::new(1.2, 0.0, 0.8)) < 1e-3);
    // He looks along the look's way to the night watchman as he turns to him, so
    // nothing jumps: the look's point moves from ahead of him to the other's eyes.
    let mut was = aside(here);
    for i in 1..60_i16 {
        let now = aside(here + f32::from(i) / 60.0);
        assert!((now - was).abs() < 0.2, "the look jumps at {i}");
        was = now;
    }
    // He waves, smiling, once the answer is in.
    let answered = staged.point("night", "answered").expect("answered");
    let moment = staged.moment(answered + 1.0, &OpenStage, 1.6);
    let smile = moment.actors["day"]
        .face
        .iter()
        .find(|(name, _)| name == "mouthSmileLeft")
        .map_or(0.0, |(_, weight)| *weight);
    assert!((smile - 0.45).abs() < 1e-3, "{smile}");
    let Motion::Play { clip, .. } = &moment.actors["day"].motion else {
        panic!("waving");
    };
    assert_eq!(clip, "wave");
}

#[test]
fn somebody_can_turn_to_face_one_who_is_waiting_for_them() {
    let script = Script::from_ron(
        r#"(
            roles: [(name: "a"), (name: "b")],
            marks: {"far": (at: (5.0, 0.0))},
            tracks: {
                "a": [Wait(Reached("b", "said")), Face(Role("b"))],
                "b": [Walk(to: "far"), Face(Role("a")), Say(line: "Over here.", for: 1.0), Point("said")],
            },
        )"#,
    )
    .expect("reads");
    let mut cast = BTreeMap::new();
    cast.insert(
        "a".to_owned(),
        actor(Vec3::new(0.0, 0.0, 3.0), Vec2::Y, Motion::Rest),
    );
    cast.insert("b".to_owned(), actor(Vec3::ZERO, Vec2::X, Motion::Rest));
    let staged = Staged::plan(&script, &cast, &BTreeMap::new(), &OpenStage).expect("it plans");
    let end = staged.moment(staged.length(), &OpenStage, 1.6);
    let towards = |from: &str, to: &str| {
        let (one, other) = (&end.actors[from], &end.actors[to]);
        let way = Vec2::new(other.at.x - one.at.x, other.at.z - one.at.z).normalize();
        one.facing.angle_to(way).abs()
    };
    assert!(towards("a", "b") < 1e-3 && towards("b", "a") < 1e-3);
}

#[test]
fn a_clip_played_once_plays_through_once_and_fades_into_what_comes_after() {
    let staged = plan(&cast(true), &BTreeMap::new());
    let state = |t: f32| {
        staged
            .moment(t, &OpenStage, 16.0 / 9.0)
            .actors
            .remove("day")
            .expect("the day watchman is in it")
    };
    let step = 1.0 / 60.0;
    let times: Vec<f32> = std::iter::successors(Some(0.0_f32), |t| Some(t + step))
        .take_while(|t| *t < staged.length())
        .collect();
    let waving: Vec<(f32, f32)> = times
        .iter()
        .filter_map(|&t| match state(t).motion {
            Motion::Play { clip, time } if clip == "wave" => Some((t, time)),
            _ => None,
        })
        .collect();
    let (&(began, first), &(ended, last)) = (
        waving.first().expect("he waves"),
        waving.last().expect("he waves"),
    );
    assert!(first < step, "the wave starts at its start, at {first}");
    assert!(
        (ended - began - 2.4).abs() < 2.0 * step && (last - 2.4).abs() < 2.0 * step,
        "it plays once through on the clock, from {began} to {ended}, to {last} into it"
    );
    // What comes after comes in over the wave held at its end, and the fade runs out.
    let after = state(ended + step);
    let leaving = after.leaving.expect("the wave is faded out of");
    assert_eq!(leaving.clip, "wave");
    assert!(leaving.time >= 2.4 - 1e-3, "{}", leaving.time);
    assert!(leaving.progress < 0.1, "{}", leaving.progress);
    assert!(
        !matches!(&after.motion, Motion::Play { clip, .. } if clip == "wave"),
        "{:?}",
        after.motion
    );
    assert!(
        state(ended + 1.0).leaving.is_none(),
        "a second on the fade is done"
    );
}

/// A stage whose ground is known west of `known_from` metres along `x`, at 3.3 m, and not
/// yet east of it: a game that has loaded part of its world.
struct HalfLoaded {
    known_from: f32,
}

impl Stage for HalfLoaded {
    fn ground(&self, at: Vec2) -> Ground {
        if at.x <= self.known_from {
            Ground::At(3.3)
        } else {
            Ground::Unknown
        }
    }
}

#[test]
fn nobody_is_shown_on_ground_the_stage_does_not_know_and_level_ground_keeps_their_height() {
    let mut cast = cast(true);
    let night = cast.get_mut("night").expect("cast");
    night.start.at = Vec3::new(80.0, 0.0, 40.0);
    // The night watchman enters on the road, 30 m west, where the ground is known; the
    // post, where the day watchman stands, is not known yet.
    let stage = HalfLoaded { known_from: -10.0 };
    let staged = Staged::plan(&script(), &cast, &BTreeMap::new(), &stage).expect("it plans");
    let start = staged.moment(0.0, &stage, 1.6);
    let night = &start.actors["night"];
    assert!(night.seen, "on known ground he is shown");
    assert!(
        (night.at.y - 3.3).abs() < 1e-6,
        "and stands on it: {}",
        night.at
    );
    assert!(!start.actors["day"].seen, "on ground not known nobody is");
    // Once it is known, they are shown on it.
    let loaded = HalfLoaded {
        known_from: f32::INFINITY,
    };
    let later = staged.moment(0.0, &loaded, 1.6);
    assert!(later.actors["day"].seen);
    assert!((later.actors["day"].at.y - 3.3).abs() < 1e-6);
    // On a stage with no heights everybody keeps the height they stood at.
    let mut high = self::cast(true);
    high.get_mut("day").expect("cast").start.at.y = 1.25;
    let level = plan(&high, &BTreeMap::new()).moment(0.0, &OpenStage, 1.6);
    assert!(level.actors["day"].seen);
    assert!((level.actors["day"].at.y - 1.25).abs() < 1e-6);
}

#[test]
fn script_check_rejects_invalid_durations_camera_targets_and_duplicate_points() {
    let bad_face = Script::from_ron(
        r#"(
            roles: [(name: "a")],
            tracks: { "a": [Face(Camera)] },
        )"#,
    )
    .expect("parses");
    assert!(bad_face.check().is_err());

    let bad_fixed = Script::from_ron(
        r#"(
            roles: [(name: "a")],
            marks: { "m": (at: (0.0, 0.0)) },
            camera: [(frame: Fixed(from: "m", look: Camera), lasts: For(1.0))],
        )"#,
    )
    .expect("parses");
    assert!(bad_fixed.check().is_err());

    let dup_point = Script::from_ron(
        r#"(
            roles: [(name: "a")],
            tracks: { "a": [Point("p"), Point("p")] },
        )"#,
    )
    .expect("parses");
    assert!(dup_point.check().is_err());

    let neg_say = Script::from_ron(
        r#"(
            roles: [(name: "a")],
            tracks: { "a": [Say(line: "x", for: -1.0)] },
        )"#,
    )
    .expect("parses");
    assert!(neg_say.check().is_err());
}

struct OccludingStage {
    hit_t: f32,
}

impl Stage for OccludingStage {
    fn raycast_occlusion(&self, _from: Vec3, _to: Vec3) -> Option<f32> {
        Some(self.hit_t)
    }
}

#[test]
fn multi_storey_level_walk_smooth_shot_blend_occlusion_and_walk_talk() {
    let script = Script::from_ron(
        r#"(
            roles: [(name: "a")],
            marks: {
                "upper": (at: (4.0, 0.0), y: 3.0),
                "cam0": (at: (0.0, -5.0)),
                "cam1": (at: (6.0, -5.0)),
            },
            tracks: {
                "a": [
                    Expression(Some(Grin)),
                    Wait(For(0.1)),
                    Expression(None),
                    Say(line: "Follow me upstairs.", for: 2.5, audio: "vo/follow.ogg", concurrent: true),
                    Walk(to: "upper"),
                    Interact(prop: "console_1", socket: "hand_grip_r", for: 0.5),
                    Choice(id: "reply", prompt: "Ready?", options: ["Yes", "Not yet"]),
                ],
            },
            camera: [
                (frame: Fixed(from: "cam0", look: Role("a")), fov: 40.0, lasts: For(1.0)),
                (frame: Fixed(from: "cam1", look: Role("a")), fov: 30.0, lasts: For(2.0), blend: 0.6),
            ],
        )"#,
    )
    .expect("parses");
    script.check().expect("valid");
    let mut cast = BTreeMap::new();
    cast.insert("a".to_owned(), actor(Vec3::ZERO, Vec2::X, Motion::Rest));
    let staged = Staged::plan(&script, &cast, &BTreeMap::new(), &OpenStage).expect("plans");

    // 1. Expression cleared at t=0.1 (before face_fade=0.4 completed) never pops upward!
    let smile_at = |t: f32| {
        staged.moment(t, &OpenStage, 1.6).actors["a"]
            .face
            .iter()
            .find(|(n, _)| n == "mouthSmileLeft")
            .map_or(0.0, |(_, w)| *w)
    };
    let s_before = smile_at(0.10);
    let s_after = smile_at(0.12);
    assert!(
        s_after <= s_before + 1e-4,
        "expression popped upward on clear: {s_before} -> {s_after}"
    );
    assert!(smile_at(0.6) < 1e-4, "expression faded completely to zero");

    // 2. Walk+talk ran concurrently AND reached upper elevation y=3.0 on OpenStage (Ground::Level).
    let end = staged.moment(staged.length(), &OpenStage, 1.6);
    assert!(
        (end.actors["a"].at.y - 3.0).abs() < 1e-3,
        "got {}",
        end.actors["a"].at
    );
    let talking_while_walking = staged.moment(1.0, &OpenStage, 1.6);
    assert!(matches!(
        talking_while_walking.actors["a"].motion,
        Motion::Travel { .. }
    ));
    assert!(staged.said(1.0).next().is_some());

    // 3. Smooth shot blend interpolates eye between cam0 (x=0) and cam1 (x=6).
    let blended = staged.moment(1.3, &OpenStage, 1.6).camera.expect("camera");
    assert!(
        blended.eye.x > 1.0 && blended.eye.x < 5.0,
        "expected blended eye x between 0 and 6, got {}",
        blended.eye
    );

    // 4. Occlusion pulls camera forward when stage reports a wall at t=0.5.
    let clear = staged.moment(2.0, &OpenStage, 1.6).camera.expect("camera");
    let blocked = staged
        .moment(2.0, &OccludingStage { hit_t: 0.5 }, 1.6)
        .camera
        .expect("camera");
    assert!(
        blocked.eye.distance(blocked.target) < clear.eye.distance(clear.target) * 0.6,
        "camera did not pull forward on occlusion"
    );

    // 5. Audio, Interact, and Choice cues emitted.
    let all_cues: Vec<&Cue> = staged.cues(-1.0, staged.length()).map(|(_, c)| c).collect();
    assert!(all_cues.iter().any(|c| matches!(
        c,
        Cue::Line {
            audio: Some(a),
            ..
        } if a == "vo/follow.ogg"
    )));
    assert!(all_cues.iter().any(|c| matches!(
        c,
        Cue::Interact { prop, .. } if prop == "console_1"
    )));
    assert!(all_cues.iter().any(|c| matches!(
        c,
        Cue::Choice { id, options, .. } if id == "reply" && options.len() == 2
    )));
}
