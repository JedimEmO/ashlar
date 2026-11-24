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
    AshlarPeoplePlugin, PeopleDetail, PeopleStores, PeopleWorkshop, PersonAnimation, PersonClips,
    PersonRig,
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

/// Who lives here: a seed, a role, and what they do all day.
const CAST: [(u64, Role, Day); 8] = [
    (
        11,
        Role::Farmer,
        Day::Walks {
            from: 0.02,
            to: 0.55,
            start: 0.0,
        },
    ),
    (
        23,
        Role::Villager,
        Day::Walks {
            from: 0.10,
            to: 0.80,
            start: 31.0,
        },
    ),
    (
        37,
        Role::Merchant,
        Day::Walks {
            from: 0.30,
            to: 0.95,
            start: 12.0,
        },
    ),
    (
        41,
        Role::Traveller,
        Day::Walks {
            from: 0.00,
            to: 1.00,
            start: 55.0,
        },
    ),
    (
        59,
        Role::Guard,
        Day::Walks {
            from: 0.45,
            to: 0.98,
            start: 70.0,
        },
    ),
    (
        64,
        Role::Villager,
        Day::Stands {
            at: [33.2, 80.2],
            facing: [-1.2, -1.2],
        },
    ),
    (
        72,
        Role::Elder,
        Day::Stands {
            at: [31.2, 80.6],
            facing: [2.0, -0.4],
        },
    ),
    (
        88,
        Role::Farmer,
        Day::Stands {
            at: [30.4, 84.6],
            facing: [-1.4, 1.4],
        },
    ),
];

/// What a person does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Day {
    /// Walks the road between two points, each a share of its length, to and fro.
    /// `start` shifts their day, in seconds, so they are not all in step.
    Walks { from: f32, to: f32, start: f32 },
    /// Stands at a place, facing a direction given as `[x, z]`.
    Stands { at: [f32; 2], facing: [f32; 2] },
}

/// A person of the settlement, on their root entity.
#[derive(Component, Clone, Copy, Debug)]
struct Resident {
    day: Day,
    /// Metres a second their walk clip covers, once they have one.
    pace: f32,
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
    for name in ["walk", "idle"] {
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
                Resident { day, pace: 0.0 },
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
        resident.pace = clips.get("walk").map_or(0.0, |clip| clip.speed);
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

/// Where a person is at `seconds`, which way they face, and the clip they are in with
/// the time into it.
fn moment(resident: &Resident, seconds: f32) -> (Vec2, Vec2, &'static str, f32) {
    match resident.day {
        Day::Stands { at, facing } => (
            Vec2::from_array(at),
            Vec2::from_array(facing).normalize_or(Vec2::X),
            "idle",
            seconds,
        ),
        Day::Walks { from, to, start } => {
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
            let at = if out { near + walked } else { far - walked };
            let (centre, mut heading) = along_road(at);
            if !out {
                heading = -heading;
            }
            // The right of a heading `(x, z)` seen from above is `(-z, x)`.
            let right = Vec2::new(-heading.y, heading.x);
            if into < leg {
                (centre + right * KEEP_RIGHT, heading, "walk", into)
            } else {
                // Arrived: they turn round where they stand, to face the way back.
                let turned = ((into - leg) / TURN).clamp(0.0, 1.0);
                let angle = turned * turned * (3.0 - 2.0 * turned) * std::f32::consts::PI;
                let facing = Vec2::from_angle(angle).rotate(heading);
                let side = right * KEEP_RIGHT * (1.0 - 2.0 * turned);
                (centre + side, facing, "idle", into - leg)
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
        let (at, facing, clip, into) = moment(resident, seconds);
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walker() -> Resident {
        Resident {
            day: Day::Walks {
                from: 0.0,
                to: 1.0,
                start: 0.0,
            },
            pace: 1.25,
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
        let (out, heading, clip, _) = moment(&resident, 10.0);
        assert_eq!(clip, "walk");
        assert!(heading.x > 0.9);
        let (centre, _) = along_road(10.0 * resident.pace);
        // Heading east, the right is south, which is `+Z`.
        assert!(
            out.y > centre.y + 0.9,
            "eastbound walks south of the centreline"
        );
        let (back, heading, clip, _) = moment(&resident, leg + PAUSE + 10.0);
        assert_eq!(clip, "walk");
        assert!(heading.x < -0.9);
        let (centre, _) = along_road(road_length() - 10.0 * resident.pace);
        assert!(back.y < centre.y - 0.9, "westbound walks north of it");
    }

    #[test]
    fn a_walker_covers_ground_at_the_pace_of_their_clip() {
        let resident = walker();
        let (a, ..) = moment(&resident, 20.0);
        let (b, ..) = moment(&resident, 21.0);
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
        let (_, before, clip, into) = moment(&resident, leg + 0.01);
        assert_eq!(clip, "idle");
        assert!(
            into < 0.1 && before.x > 0.9,
            "just arrived, still facing east"
        );
        let (_, after, clip, _) = moment(&resident, leg + PAUSE - 0.5);
        assert_eq!(clip, "idle");
        assert!(after.x < -0.9, "turned to face the way back");
        let day = 2.0 * (leg + PAUSE);
        assert_eq!(moment(&resident, 7.0), moment(&resident, 7.0 + day));
    }
}
