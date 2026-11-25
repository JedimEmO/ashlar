//! People in the settlement: a few who walk the road and a few who stand on the green.
//!
//! This module is behind the crate's `people` feature and is native only. It makes each
//! person when the game starts, from a seed and a role, which is not how the rest of the
//! template works: everything else the game draws was cooked by the content step. People
//! are to be cooked the same way, and until they are this stays a feature that is off.
//!
//! Where a person is and what they are doing is a function of [`AshlarClock`] alone, so
//! a still taken at one moment shows the same street every time it is taken.

use std::{f32::consts::TAU, fs, path::Path};

use ashlar_bevy::prelude::AshlarClock;
use ashlar_people_bevy::{
    AshlarPeoplePlugin, Leaving, PeopleDetail, PeopleStores, PeopleWorkshop, PersonAnimation,
    PersonClips, PersonRig,
    anim::{ClipSet, Motion, Retarget, Take, retarget},
};
use ashlar_people_cast::{Person, Role};
use bevy::prelude::*;

use crate::{
    colliders::Collisions,
    hud::{self, Loading},
    landmarks,
};

/// Where the body pack and the takes are: the workspace's `assets/people`.
const PEOPLE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/people");

/// How far to the right of the road's centreline a person walks, metres.
const KEEP_RIGHT: f32 = 1.05;
/// Seconds a person stands at each end of their walk before turning back.
const PAUSE: f32 = 9.0;
/// Seconds over which a person turns round at the end of their walk.
const TURN: f32 = 1.2;

/// Seconds over which a person changes from one clip to the next.
const FADE: f32 = 0.45;

/// The takes the people are given.
const TAKES: [&str; 10] = [
    "walk",
    "stroll",
    "walk-elegant",
    "idle",
    "talk",
    "listen",
    "look",
    "wave",
    "arms-crossed",
    "hands-on-hips",
];

/// Who lives here: a seed, a role, and what they do all day. The seeds were picked for
/// a street with some dyed cloth in it: madder, woad, moss and weld beside the undyed.
const CAST: [(u64, Role, Day); 8] = [
    (5, Role::Farmer, walks("stroll", 0.02, 0.55, 0.0)),
    (29, Role::Villager, walks("walk-elegant", 0.10, 0.80, 31.0)),
    (13, Role::Merchant, walks("walk", 0.30, 0.95, 12.0)),
    (41, Role::Traveller, walks("walk", 0.00, 1.00, 55.0)),
    (14, Role::Guard, walks("stroll", 0.45, 0.98, 70.0)),
    // Three on the green, on the grass before the well: two in talk and one who watches them.
    (
        36,
        Role::Villager,
        stands(
            [32.5, 76.1],
            [0.9, 0.6],
            &["talk", "listen", "hands-on-hips", "talk", "look"],
        ),
    ),
    (
        2,
        Role::Elder,
        stands(
            [34.2, 76.4],
            [-0.8, 0.3],
            &["listen", "talk", "idle", "listen", "wave"],
        ),
    ),
    (
        88,
        Role::Farmer,
        stands([33.4, 77.2], [0.0, -1.0], &["arms-crossed", "look", "idle"]),
    ),
];

const fn walks(gait: &'static str, from: f32, to: f32, start: f32) -> Day {
    Day::Walks {
        gait,
        from,
        to,
        start,
    }
}

const fn stands(at: [f32; 2], facing: [f32; 2], acts: &'static [&'static str]) -> Day {
    Day::Stands { at, facing, acts }
}

/// What a person does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Day {
    /// Walks the road between two points, each a share of its length, to and fro.
    /// `start` shifts their day, in seconds, so they are not all in step.
    /// `gait` is the clip they walk in.
    Walks {
        gait: &'static str,
        from: f32,
        to: f32,
        start: f32,
    },
    /// Stands at a place, facing a direction given as `[x, z]`, and goes through `acts`,
    /// a list of clips, one after another and round again.
    Stands {
        at: [f32; 2],
        facing: [f32; 2],
        acts: &'static [&'static str],
    },
}

/// A person of the settlement, on their root entity.
#[derive(Component, Clone, Debug)]
struct Resident {
    day: Day,
    /// Metres a second their walk clip covers, once they have one.
    pace: f32,
    /// How long each of a stander's acts lasts on their own skeleton, in seconds.
    lengths: Vec<f32>,
}

/// What a person is doing at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    at: Vec2,
    facing: Vec2,
    clip: &'static str,
    /// Seconds into the clip.
    into: f32,
    /// The clip they are changing out of: its name, the time into it and how far the
    /// change has gone, 0 to 1.
    leaving: Option<(&'static str, f32, f32)>,
}

/// The people still to be made, the takes they will be given, and whether all are made.
#[derive(Resource, Default)]
struct Casting {
    waiting: Vec<(u64, Role, Day)>,
    takes: Vec<(Take, Motion)>,
    done: bool,
}

/// Adds the settlement's people.
pub fn plugin(app: &mut App) {
    app.add_plugins(AshlarPeoplePlugin)
        .add_systems(Startup, open_workshop)
        .add_systems(
            Update,
            (
                make_people,
                give_clips,
                hold_loading
                    .after(hud::check_loading)
                    .before(crate::colliders::drive_walker),
                live.after(crate::colliders::drive_walker),
            ),
        );
}

/// Reads the body pack and the takes. With either missing there are no people, and the
/// log says which.
fn open_workshop(mut commands: Commands) {
    let dir = Path::new(PEOPLE_DIR);
    let mut casting = Casting {
        done: true,
        ..default()
    };
    let pack = fs::read(dir.join("canonical.mhpack"))
        .map_err(|error| error.to_string())
        .and_then(|bytes| ashlar_people::decode_mhpack(&bytes).map_err(|error| error.to_string()));
    match pack {
        Ok(pack) => {
            commands.insert_resource(PeopleWorkshop::new(pack, PeopleDetail::STREET));
            casting.waiting = CAST.into_iter().rev().collect();
            casting.done = false;
        }
        Err(error) => {
            warn!("no people: {PEOPLE_DIR}/canonical.mhpack did not read: {error}");
        }
    }
    for name in TAKES {
        let take = fs::read_to_string(dir.join(format!("motion/{name}.json")))
            .map_err(|error| error.to_string())
            .and_then(|text| serde_json::from_str::<Take>(&text).map_err(|e| e.to_string()));
        let motion = fs::read(dir.join(format!("motion/{name}.npz")))
            .map_err(|error| error.to_string())
            .and_then(|bytes| Motion::from_npz(&bytes).map_err(|error| error.to_string()));
        match (take, motion) {
            (Ok(take), Ok(motion)) => casting.takes.push((take, motion)),
            (Err(error), _) | (_, Err(error)) => warn!("the take `{name}` did not read: {error}"),
        }
    }
    commands.insert_resource(casting);
}

/// Makes one person a frame, so the loading screen keeps drawing while they are made.
fn make_people(
    mut commands: Commands,
    mut casting: ResMut<Casting>,
    workshop: Option<Res<PeopleWorkshop>>,
    mut stores: PeopleStores,
) {
    let Some(workshop) = workshop else {
        return;
    };
    let Some((seed, role, day)) = casting.waiting.pop() else {
        casting.done = true;
        return;
    };
    let person = Person::cast(seed, role);
    // Out of sight until the first frame of their day puts them somewhere.
    let hidden = Transform::from_xyz(0.0, -1000.0, 0.0);
    match workshop.spawn(
        &mut commands,
        &mut stores.stores(),
        &person.spec,
        person.hair,
        &person.wardrobe,
        hidden,
    ) {
        Ok(spawned) => {
            commands.entity(spawned.root).insert((
                Name::new(format!("person-{seed}")),
                Resident {
                    day,
                    pace: 0.0,
                    lengths: Vec::new(),
                },
                PersonAnimation {
                    playing: false,
                    ..default()
                },
            ));
        }
        Err(error) => warn!("person {seed} was not made: {error}"),
    }
}

/// Gives a new person each take, retargeted onto their own skeleton, and notes their pace.
fn give_clips(
    mut commands: Commands,
    casting: Res<Casting>,
    mut people: Query<(Entity, &PersonRig, &mut Resident), Added<PersonRig>>,
) {
    for (person, rig, mut resident) in &mut people {
        let mut clips = ClipSet::default();
        for (take, motion) in &casting.takes {
            if let Some(clip) = retarget(motion, &rig.0, &Retarget::from(take)) {
                clips.insert(clip);
            }
        }
        if let Day::Walks { gait, .. } = resident.day {
            resident.pace = clips.get(gait).map_or(0.0, |clip| clip.speed);
        }
        if let Day::Stands { acts, .. } = resident.day {
            resident.lengths = acts
                .iter()
                .map(|act| clips.get(act).map_or(4.0, |clip| clip.duration))
                .collect();
        }
        commands.entity(person).insert(PersonClips(clips));
    }
}

/// The loading screen waits for the people as it waits for the chunks.
fn hold_loading(casting: Res<Casting>, mut loading: ResMut<Loading>) {
    if loading.ready && !casting.done {
        loading.ready = false;
    }
}

/// A point `distance` metres along the road and the direction the road runs there.
fn along_road(distance: f32) -> (Vec2, Vec2) {
    let road = landmarks::ROAD.map(Vec2::from_array);
    let mut left = distance.max(0.0);
    for pair in road.windows(2) {
        let span = pair[1] - pair[0];
        let length = span.length();
        if left <= length || pair[1] == road[road.len() - 1] {
            let direction = span / length.max(1e-3);
            return (pair[0] + direction * left.min(length), direction);
        }
        left -= length;
    }
    (road[0], Vec2::X)
}

/// The length of the road, metres.
fn road_length() -> f32 {
    landmarks::ROAD
        .windows(2)
        .map(|pair| Vec2::from_array(pair[0]).distance(Vec2::from_array(pair[1])))
        .sum()
}

/// What a person is doing at `seconds`.
fn moment(resident: &Resident, seconds: f32) -> Moment {
    match resident.day {
        Day::Stands { at, facing, acts } => {
            let at = Vec2::from_array(at);
            let facing = Vec2::from_array(facing).normalize_or(Vec2::X);
            let round: f32 = resident.lengths.iter().sum();
            if acts.is_empty() || resident.lengths.len() != acts.len() || round <= 0.0 {
                return Moment {
                    at,
                    facing,
                    clip: "idle",
                    into: seconds,
                    leaving: None,
                };
            }
            let mut into = seconds.rem_euclid(round);
            let mut act = 0;
            while into >= resident.lengths[act] && act + 1 < acts.len() {
                into -= resident.lengths[act];
                act += 1;
            }
            // The act before this one runs on past its end while this one comes in.
            let before = (act + acts.len() - 1) % acts.len();
            let leaving = (into < FADE && acts.len() > 1)
                .then(|| (acts[before], resident.lengths[before] + into, into / FADE));
            Moment {
                at,
                facing,
                clip: acts[act],
                into,
                leaving,
            }
        }
        Day::Walks {
            gait,
            from,
            to,
            start,
        } => {
            let length = road_length();
            let (near, far) = (from * length, to * length);
            let pace = resident.pace.max(0.1);
            let leg = (far - near) / pace;
            let day = 2.0 * (leg + PAUSE);
            let now = (seconds + start).rem_euclid(day);
            // Out along the road, a pause, back along it, a pause.
            let (out, into) = if now < leg + PAUSE {
                (true, now)
            } else {
                (false, now - leg - PAUSE)
            };
            let walked = (into * pace).min(far - near);
            let along = if out { near + walked } else { far - walked };
            let (centre, mut heading) = along_road(along);
            if !out {
                heading = -heading;
            }
            // The right of a heading `(x, z)` seen from above is `(-z, x)`.
            let right = Vec2::new(-heading.y, heading.x);
            if into < leg {
                // Setting off, the stand they held at the far end goes out.
                let leaving = (into < FADE).then(|| ("idle", PAUSE + into, into / FADE));
                Moment {
                    at: centre + right * KEEP_RIGHT,
                    facing: heading,
                    clip: gait,
                    into,
                    leaving,
                }
            } else {
                // Arrived: they turn round where they stand, to face the way back.
                let stood = into - leg;
                let turned = (stood / TURN).clamp(0.0, 1.0);
                let angle = turned * turned * (3.0 - 2.0 * turned) * std::f32::consts::PI;
                let leaving = (stood < FADE).then(|| (gait, into, stood / FADE));
                Moment {
                    at: centre + right * KEEP_RIGHT * (1.0 - 2.0 * turned),
                    facing: Vec2::from_angle(angle).rotate(heading),
                    clip: "idle",
                    into: stood,
                    leaving,
                }
            }
        }
    }
}

/// Puts every person where their day has them and in the clip that goes with it.
fn live(
    time: Res<Time>,
    clock: Option<Res<AshlarClock>>,
    ground: Option<Res<Collisions>>,
    mut people: Query<(
        &Resident,
        &mut Transform,
        &mut PersonAnimation,
        &mut Visibility,
    )>,
) {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "seconds of play fit an f32"
    )]
    let seconds = clock.map_or_else(|| time.elapsed_secs(), |clock| clock.seconds() as f32);
    for (resident, mut transform, mut animation, mut visibility) in &mut people {
        let Moment {
            at,
            facing,
            clip,
            into,
            leaving,
        } = moment(resident, seconds);
        // The ground is known only near the player. Further off a person is not drawn.
        let height = ground
            .as_ref()
            .and_then(|world| world.0.ground_at(at.x, at.y));
        let Some(height) = height else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        transform.translation = Vec3::new(at.x, height, at.y);
        // A person faces `+Z` in their own space.
        transform.rotation = Quat::from_rotation_y(facing.x.atan2(facing.y).rem_euclid(TAU));
        if animation.clip.as_deref() != Some(clip) {
            animation.clip = Some(clip.to_owned());
        }
        animation.playing = false;
        animation.time = into;
        animation.leaving = leaving.map(|(clip, time, progress)| Leaving {
            clip: clip.to_owned(),
            time,
            progress,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walker() -> Resident {
        Resident {
            day: walks("walk", 0.0, 1.0, 0.0),
            pace: 1.25,
            lengths: Vec::new(),
        }
    }

    #[test]
    fn the_road_is_measured_along_its_spans() {
        let (start, heading) = along_road(0.0);
        assert_eq!(start, Vec2::from_array(landmarks::ROAD[0]));
        assert!(heading.x > 0.9, "the road runs east");
        let (end, _) = along_road(road_length());
        let last = Vec2::from_array(landmarks::ROAD[landmarks::ROAD.len() - 1]);
        assert!(end.distance(last) < 1e-3);
        let (beyond, _) = along_road(road_length() + 50.0);
        assert!(beyond.distance(last) < 1e-3, "the road ends where it ends");
    }

    #[test]
    fn a_walker_keeps_to_the_right_both_ways() {
        let resident = walker();
        let leg = road_length() / resident.pace;
        let out = moment(&resident, 10.0);
        assert_eq!(out.clip, "walk");
        assert!(out.facing.x > 0.9);
        let (centre, _) = along_road(10.0 * resident.pace);
        // Heading east, the right is south, which is `+Z`.
        assert!(
            out.at.y > centre.y + 0.9,
            "eastbound walks south of the centreline"
        );
        let back = moment(&resident, leg + PAUSE + 10.0);
        assert_eq!(back.clip, "walk");
        assert!(back.facing.x < -0.9);
        let (centre, _) = along_road(road_length() - 10.0 * resident.pace);
        assert!(back.at.y < centre.y - 0.9, "westbound walks north of it");
    }

    #[test]
    fn a_walker_covers_ground_at_the_pace_of_their_clip() {
        let resident = walker();
        let (a, b) = (moment(&resident, 20.0).at, moment(&resident, 21.0).at);
        assert!(
            (a.distance(b) - resident.pace).abs() < 0.02,
            "moved {}",
            a.distance(b)
        );
    }

    #[test]
    fn a_walker_stands_and_turns_at_the_end_and_the_day_repeats() {
        let resident = walker();
        let leg = road_length() / resident.pace;
        let arrived = moment(&resident, leg + 0.01);
        assert_eq!(arrived.clip, "idle");
        assert!(
            arrived.into < 0.1 && arrived.facing.x > 0.9,
            "just arrived, still facing east"
        );
        let (old, _, progress) = arrived
            .leaving
            .expect("the walk goes out as the stand comes in");
        assert_eq!(old, "walk");
        assert!(progress < 0.1);
        let turned = moment(&resident, leg + PAUSE - 0.5);
        assert_eq!(turned.clip, "idle");
        assert_eq!(turned.leaving, None);
        assert!(turned.facing.x < -0.9, "turned to face the way back");
        let day = 2.0 * (leg + PAUSE);
        assert_eq!(moment(&resident, 7.0), moment(&resident, 7.0 + day));
    }

    #[test]
    fn a_stander_goes_through_their_acts_and_round_again() {
        let resident = Resident {
            day: stands([1.0, 2.0], [0.0, 1.0], &["talk", "listen", "look"]),
            pace: 0.0,
            lengths: vec![4.0, 6.0, 5.0],
        };
        let talking = moment(&resident, 2.0);
        assert_eq!(
            (talking.clip, talking.into, talking.leaving),
            ("talk", 2.0, None)
        );
        let listening = moment(&resident, 4.1);
        assert_eq!(listening.clip, "listen");
        let (old, time, progress) = listening.leaving.expect("the talk goes out");
        assert_eq!(old, "talk");
        assert!((time - 4.1).abs() < 1e-4, "the talk runs on past its end");
        assert!((progress - 0.1 / FADE).abs() < 1e-3);
        assert_eq!(moment(&resident, 12.0).clip, "look");
        // Round again, and the first act comes in over the last.
        let again = moment(&resident, 15.2);
        assert_eq!(again.clip, "talk");
        assert_eq!(again.leaving.map(|(old, ..)| old), Some("look"));
    }

    #[test]
    fn every_act_in_the_cast_is_a_take_the_game_loads() {
        for (seed, _, day) in CAST {
            let acts = match day {
                Day::Stands { acts, .. } => acts.to_vec(),
                Day::Walks { gait, .. } => vec![gait, "idle"],
            };
            for act in acts {
                assert!(
                    TAKES.contains(&act),
                    "person {seed} has no take for `{act}`"
                );
            }
        }
    }
}
