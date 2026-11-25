//! People in the settlement: a few who walk the road and a few who stand on the green.
//!
//! The content step cooks each person to a `.person` file, and this module loads the
//! files and gives each person a day. A person whose file is not there, because the
//! content step had no body pack to make people from, is left out and logged once.
//!
//! Where a person is and what they are doing is a function of [`AshlarClock`] alone, so
//! a still taken at one moment shows the same street every time it is taken.

use std::f32::consts::TAU;

use ashlar_bevy::prelude::{AshlarClock, MapCopy};
use ashlar_people_bevy::{
    AshlarPeoplePlugin, Leaving, PersonAnimation, PersonClips, PersonFailed, PersonFile,
    PersonSpawned,
};
use bevy::{image::CompressedImageFormatSupport, light::NotShadowCaster, prelude::*};

use crate::{
    colliders::{Bystanders, Collisions, Player},
    hud::{self, Loading},
    landmarks,
    walk::Shape,
};

/// How far to the right of the road's centreline a person walks, metres.
const KEEP_RIGHT: f32 = 1.05;
/// Seconds a person stands at each end of their walk before turning back.
const PAUSE: f32 = 9.0;
/// Seconds over which a person turns round at the end of their walk.
const TURN: f32 = 1.2;

/// How wide a person is to the walker: the radius of the capsule that stands for them.
const GIRTH: f32 = 0.26;
/// Within this many metres a person looks at the player.
const NOTICE_NEAR: f32 = 2.0;
/// Beyond this many they do not. In between, the look comes on by degrees.
const NOTICE_FAR: f32 = 3.2;
/// How far a head turns to either side, radians.
const HEAD_TURN: f32 = 1.05;
/// How far it tips up or down, radians.
const HEAD_TIP: f32 = 0.35;
/// Past this many metres from the player a person casts no shadow. The sun's cascades
/// reach 150 m, and at this distance a person's shadow is a few texels of them.
const SHADOW_FAR: f32 = 45.0;
/// And within this many they cast one again. The gap keeps a person at the edge from
/// changing every frame.
const SHADOW_NEAR: f32 = 40.0;
/// The height of a person's eyes above their feet, near enough, metres.
const EYES: f32 = 1.55;

/// Seconds over which a person changes from one clip to the next.
const FADE: f32 = 0.45;

/// Who lives here: the name of their cooked file and what they do all day.
pub const CAST: [(&str, Day); 8] = [
    ("road-farmer", walks("stroll", 0.02, 0.55, 0.0)),
    ("road-villager", walks("walk-elegant", 0.10, 0.80, 31.0)),
    ("road-merchant", walks("walk", 0.30, 0.95, 12.0)),
    ("road-traveller", walks("walk", 0.00, 1.00, 55.0)),
    ("road-guard", walks("stroll", 0.45, 0.98, 70.0)),
    // Three on the green, on the grass before the well: two in talk and one who watches.
    (
        "green-villager",
        stands(
            [32.5, 76.1],
            [0.9, 0.6],
            &["talk", "listen", "hands-on-hips", "talk", "look"],
        ),
    ),
    (
        "green-elder",
        stands(
            [34.2, 76.4],
            [-0.8, 0.3],
            &["listen", "talk", "idle", "listen", "wave"],
        ),
    ),
    (
        "green-farmer",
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
pub enum Day {
    /// Walks the road between two points, each a share of its length, to and fro.
    /// `start` shifts their day, in seconds, so they are not all in step.
    Walks {
        /// The clip they walk in.
        gait: &'static str,
        /// Where the walk starts, as a share of the road's length.
        from: f32,
        /// Where it turns back.
        to: f32,
        /// How far into their day they are when the clock starts, in seconds.
        start: f32,
    },
    /// Stands at a place, facing a direction given as `[x, z]`, and goes through `acts`,
    /// a list of clips, one after another and round again.
    Stands {
        /// Where, as `[x, z]`.
        at: [f32; 2],
        /// Which way they face.
        facing: [f32; 2],
        /// The clips they go through.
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
    /// Whether they are far enough off that their shadow has been taken away.
    shadowless: bool,
}

/// On a part whose shadow was taken away for distance, so it can be given back.
#[derive(Component, Clone, Copy, Debug)]
struct ShadowTaken;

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

impl Day {
    /// The clips this day plays, which the person's file has to hold.
    #[must_use]
    pub fn clips(&self) -> Vec<&'static str> {
        match self {
            Self::Stands { acts, .. } => acts.to_vec(),
            Self::Walks { gait, .. } => vec![gait, "idle"],
        }
    }
}

/// The game's path to a person's cooked file, relative to its assets.
#[must_use]
pub fn asset_path(name: &str) -> String {
    format!("people/{name}.person")
}

/// The path to the copy of a person's file whose maps are BC7, where the content step
/// was built with `bc` and wrote one.
#[must_use]
pub fn bc_asset_path(name: &str) -> String {
    format!("people-bc/{name}.person")
}

/// On a person whose file was asked for with block-compressed maps. If that file does
/// not load, [`fall_back_to_plain`] asks for the plain one.
#[derive(Component, Clone, Copy, Debug)]
struct BlockCompressedCopy;

/// Adds the settlement's people.
pub fn plugin(app: &mut App) {
    app.add_plugins(AshlarPeoplePlugin)
        .init_resource::<Bystanders>()
        .add_systems(Startup, call_people)
        .add_systems(
            Update,
            (
                fall_back_to_plain,
                learn_clips,
                hold_loading
                    .after(hud::check_loading)
                    .before(crate::colliders::drive_walker),
                live.after(crate::colliders::drive_walker),
                far_shadows.after(live),
            ),
        );
}

/// Asks for every person's file. Each stays out of sight until their day places them.
///
/// An adapter that samples BC gets the copy with BC7 maps, a quarter the size on disk
/// and on the GPU. Natively the copy is there or not, and asking first keeps the asset
/// server from logging a missing file; in a browser a request is the only way to know.
fn call_people(
    mut commands: Commands,
    assets: Res<AssetServer>,
    support: Option<Res<CompressedImageFormatSupport>>,
) {
    let compressed = MapCopy::BlockCompressed.samplable(support.as_deref())
        && (cfg!(target_arch = "wasm32")
            || CAST.iter().all(|(name, _)| {
                std::path::Path::new(crate::ASSETS)
                    .join(bc_asset_path(name))
                    .exists()
            }));
    info!(
        "people: {}",
        if compressed { "people-bc" } else { "people" }
    );
    for (name, day) in CAST {
        let path = if compressed {
            bc_asset_path(name)
        } else {
            asset_path(name)
        };
        let mut person = commands.spawn((
            Name::new(name),
            PersonFile(assets.load(path)),
            Transform::from_xyz(0.0, -1000.0, 0.0),
            Visibility::Hidden,
            Resident {
                day,
                pace: 0.0,
                lengths: Vec::new(),
                shadowless: false,
            },
        ));
        if compressed {
            person.insert(BlockCompressedCopy);
        }
    }
}

/// Asks for the plain file of a person whose block-compressed one did not load.
fn fall_back_to_plain(
    mut commands: Commands,
    failed: Query<(Entity, &Name), (With<PersonFailed>, With<BlockCompressedCopy>)>,
    assets: Res<AssetServer>,
) {
    for (entity, name) in &failed {
        commands
            .entity(entity)
            .remove::<(PersonFailed, BlockCompressedCopy)>()
            .insert(PersonFile(assets.load(asset_path(name.as_str()))));
    }
}

/// Notes, of a person just spawned, how fast their walk travels and how long each of
/// their acts lasts. Both are their own: a clip is retargeted onto one skeleton.
fn learn_clips(mut people: Query<(&PersonClips, &mut Resident), Added<PersonClips>>) {
    for (clips, mut resident) in &mut people {
        match resident.day {
            Day::Walks { gait, .. } => {
                resident.pace = clips.0.get(gait).map_or(0.0, |clip| clip.speed);
            }
            Day::Stands { acts, .. } => {
                resident.lengths = acts
                    .iter()
                    .map(|act| clips.0.get(act).map_or(4.0, |clip| clip.duration))
                    .collect();
            }
        }
    }
}

/// The loading screen waits for the people as it waits for the chunks.
fn hold_loading(
    waiting: Query<
        (),
        (
            With<Resident>,
            Without<PersonSpawned>,
            Without<PersonFailed>,
        ),
    >,
    mut loading: ResMut<Loading>,
) {
    if loading.ready && !waiting.is_empty() {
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

/// Takes the shadow from a person far from the player and gives it back when they are
/// near again. A part the cook left without a shadow is not touched.
fn far_shadows(
    mut commands: Commands,
    players: Query<&Player>,
    mut people: Query<(Entity, &Transform, &mut Resident), With<PersonSpawned>>,
    children: Query<&Children>,
    parts: Query<(Has<NotShadowCaster>, Has<ShadowTaken>), With<Mesh3d>>,
) {
    let Some(player) = players.iter().next() else {
        return;
    };
    for (person, transform, mut resident) in &mut people {
        let distance = transform.translation.distance(player.walker.feet);
        let far = if resident.shadowless {
            distance > SHADOW_NEAR
        } else {
            distance > SHADOW_FAR
        };
        if far == resident.shadowless {
            continue;
        }
        resident.shadowless = far;
        for part in children.iter_descendants(person) {
            match parts.get(part) {
                Ok((false, _)) if far => {
                    commands.entity(part).insert((NotShadowCaster, ShadowTaken));
                }
                Ok((_, true)) if !far => {
                    commands
                        .entity(part)
                        .remove::<(NotShadowCaster, ShadowTaken)>();
                }
                _ => {}
            }
        }
    }
}

/// How a person at `feet`, facing by `facing`, turns their head towards `eyes`: to
/// their left and downward, in radians. Nothing when the eyes are far off or behind.
fn look(feet: Vec3, facing: Quat, eyes: Vec3) -> Vec2 {
    let to = facing.inverse() * (eyes - (feet + Vec3::Y * EYES));
    let distance = to.length();
    if distance < 0.2 {
        return Vec2::ZERO;
    }
    let near = ((NOTICE_FAR - distance) / (NOTICE_FAR - NOTICE_NEAR)).clamp(0.0, 1.0);
    // A person faces `+Z`, and their left is `+X`.
    let aside = to.x.atan2(to.z);
    // Past what a neck turns, the look lets go by degrees and is gone at a right angle
    // and a little.
    let reach = ((1.75 - aside.abs()) / (1.75 - HEAD_TURN)).clamp(0.0, 1.0);
    let weight = near * near * (3.0 - 2.0 * near) * reach;
    let down = -(to.y / distance).asin();
    Vec2::new(
        aside.clamp(-HEAD_TURN, HEAD_TURN),
        down.clamp(-HEAD_TIP, HEAD_TIP),
    ) * weight
}

/// Puts every person where their day has them and in the clip that goes with it.
fn live(
    time: Res<Time>,
    clock: Option<Res<AshlarClock>>,
    ground: Option<Res<Collisions>>,
    players: Query<&Player>,
    mut bystanders: ResMut<Bystanders>,
    mut people: Query<
        (
            Entity,
            &Resident,
            &mut Transform,
            &mut PersonAnimation,
            &mut Visibility,
        ),
        With<PersonSpawned>,
    >,
) {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "seconds of play fit an f32"
    )]
    let seconds = clock.map_or_else(|| time.elapsed_secs(), |clock| clock.seconds() as f32);
    let eyes = players
        .iter()
        .next()
        .map(|player| player.walker.feet + Vec3::Y * player.settings.height);
    bystanders.0.clear();
    for (person, resident, mut transform, mut animation, mut visibility) in &mut people {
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
        animation.look = eyes.map_or(Vec2::ZERO, |eyes| {
            look(transform.translation, transform.rotation, eyes)
        });
        // To the walker a person is a capsule from the shins to the shoulders.
        let feet = transform.translation;
        bystanders.0.push((
            person.to_bits(),
            Shape::Round {
                a: feet + Vec3::Y * (GIRTH + 0.1),
                b: feet + Vec3::Y * 1.45,
                radius: GIRTH,
            },
        ));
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
            shadowless: false,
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
            shadowless: false,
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
    fn a_person_looks_at_eyes_that_are_near_and_in_front_and_at_no_others() {
        let feet = Vec3::new(10.0, 2.0, 5.0);
        // Facing `+Z`, eyes level, a metre and a half ahead and to the left.
        let ahead = look(feet, Quat::IDENTITY, feet + Vec3::new(1.0, EYES, 1.2));
        assert!(ahead.x > 0.5, "the head turns left: {ahead}");
        assert!(ahead.y.abs() < 0.05, "and stays level: {ahead}");
        let below = look(feet, Quat::IDENTITY, feet + Vec3::new(0.0, EYES - 0.6, 1.2));
        assert!(
            below.y > 0.2,
            "eyes lower than theirs tip the head down: {below}"
        );
        let far = look(feet, Quat::IDENTITY, feet + Vec3::new(0.0, EYES, 6.0));
        assert_eq!(far, Vec2::ZERO);
        let behind = look(feet, Quat::IDENTITY, feet + Vec3::new(0.2, EYES, -1.5));
        assert_eq!(behind, Vec2::ZERO);
        // Turned about, what was behind is ahead.
        let turned = Quat::from_rotation_y(std::f32::consts::PI);
        let now_ahead = look(feet, turned, feet + Vec3::new(0.0, EYES, -1.5));
        assert!(now_ahead.x.abs() < 0.05 && now_ahead.y.abs() < 0.05);
        // The look comes on by degrees with distance.
        let coming = look(feet, Quat::IDENTITY, feet + Vec3::new(1.5, EYES, 2.0));
        let closer = look(feet, Quat::IDENTITY, feet + Vec3::new(1.2, EYES, 1.6));
        assert!(
            coming.x > 0.0 && closer.x > coming.x,
            "{coming} then {closer}"
        );
    }

    #[test]
    fn every_person_has_a_file_of_their_own() {
        let mut names: Vec<&str> = CAST.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), CAST.len());
        assert_eq!(asset_path("road-farmer"), "people/road-farmer.person");
    }
}
