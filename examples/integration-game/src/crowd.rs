//! A crowd, to measure what many people cost: `--crowd N` stands N more people on the
//! green and along the road, beside the hamlet's own.
//!
//! They are the residents' recipes again, taken in turn, so the crowd shares the
//! residents' bodies, heads and clothes. Nobody plans their day. A driver written here,
//! against [`PersonDrive`] alone, has half of them walk to and fro along the road and the
//! other half stand on the green in a clip of the ones everybody has. The hamlet as it is
//! played does not change: without the flag there is nobody here.

use ashlar_people_bevy::{Motion, PersonClips, PersonDrive};
use ashlar_people_life_bevy::{Footing, life::ActivityId};
use bevy::prelude::*;

use crate::{colliders::Collisions, landmarks::GREEN, place::Place};

/// How many people the crowd is, beside the hamlet's own.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Crowd(pub usize);

/// One person more, to look at: `--model NAME@X,Z,FACING[,rest]` stands the resident
/// `NAME`'s recipe at world `[x, z]` in `idle`, or at rest with no clip, facing `FACING`
/// degrees from `+Z` toward `+X`.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Model {
    /// The resident whose recipe it is.
    pub name: String,
    /// Where they stand.
    pub at: Vec2,
    /// Which way they face, degrees.
    pub facing: f32,
    /// Whether they stand at rest, with no clip, their head to the front.
    pub rest: bool,
}

impl Model {
    /// The model `NAME@X,Z,FACING` names, if it does.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (name, at) = text.split_once('@')?;
        let rest = at.ends_with(",rest");
        let at = at.trim_end_matches(",rest");
        let numbers: Vec<f32> = at
            .split(',')
            .filter_map(|v| v.trim().parse().ok())
            .collect();
        let [x, z, facing] = numbers.as_slice() else {
            return None;
        };
        Some(Self {
            name: name.to_owned(),
            at: Vec2::new(*x, *z),
            facing: *facing,
            rest,
        })
    }

    /// Where and how they stand, as one of the crowd.
    #[must_use]
    pub fn extra(&self) -> Extra {
        let (sin, cos) = self.facing.to_radians().sin_cos();
        Extra {
            from: self.at,
            to: None,
            offset: 0.0,
            clip: if self.rest { "" } else { "idle" },
            facing: Some(Vec2::new(sin, cos)),
        }
    }
}

/// One of the crowd, on their root.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Extra {
    /// Where they stand, or where their walk starts, world `[x, z]`.
    pub from: Vec2,
    /// Where their walk turns back, for a walker.
    pub to: Option<Vec2>,
    /// How far into their walk they start, metres, or into their clip, seconds.
    pub offset: f32,
    /// The clip a stander is in; none, at rest, when empty.
    pub clip: &'static str,
    /// Which way a stander faces, world `[x, z]`; toward the green's lamp when `None`.
    pub facing: Option<Vec2>,
}

/// What a stander can be in: clips everybody the content step cooks has.
const STANDING: [&str; 6] = [
    "idle",
    "talk",
    "listen",
    "look",
    "arms-crossed",
    "hands-on-hips",
];

/// How long a walk along the road is before it turns back, metres.
const WALK: f32 = 24.0;

/// How fast the crowd walks, metres a second: about as fast as the residents' own walks.
/// A walker's place goes by it whether they are spawned or not, so one who comes near is
/// where they would have been; their walk clip is timed by the metres, and feet slide a
/// little on legs whose walk is faster or slower.
const PACE: f32 = 1.3;

/// Where the crowd's `index`th person is put in the settlement: a walker on the road for
/// an even index, a stander on the green for an odd one. Neither depends on how many there
/// are, so a crowd of fifty is the first fifty of a crowd of two hundred.
#[must_use]
pub fn place(index: usize) -> Extra {
    place_in(index, Place::Settlement)
}

/// Where the crowd's `index`th person is put for `place` (settlement roads/green,
/// station corridor/bays, or the metropolis's pavements, market and forecourt).
#[must_use]
pub fn place_in(index: usize, place: Place) -> Extra {
    const BAYS: [([f32; 2], [f32; 2]); 8] = [
        ([2.8, -2.4], [0.0, -1.0]),
        ([4.4, -2.4], [0.0, -1.0]),
        ([17.6, -2.4], [1.0, 0.0]),
        ([21.0, 2.6], [0.0, 1.0]),
        ([30.0, -1.0], [1.0, 0.0]),
        ([30.0, 1.0], [1.0, 0.0]),
        ([-2.0, -1.2], [-1.0, 0.0]),
        ([11.0, 0.45], [-1.0, 0.0]),
    ];
    #[allow(
        clippy::cast_precision_loss,
        reason = "an index of a few hundred people"
    )]
    let n = index as f32;
    if place == Place::Station {
        if index.is_multiple_of(2) {
            // Walkers along the station corridor spine (z = ±0.45 m, x in 1..25 m).
            let lane = if (index / 2).is_multiple_of(2) {
                0.42
            } else {
                -0.42
            };
            let span = 8.0_f32;
            let x = 1.5 + (n * 2.3) % 16.0;
            return Extra {
                from: Vec2::new(x, lane),
                to: Some(Vec2::new(x + span, lane)),
                offset: (n * 1.9) % (2.0 * span),
                clip: "idle",
                facing: None,
            };
        }
        // Standers distributed inside the station mess, bridge, and works bays.
        let slot = index / 2;
        let (base, dir) = BAYS[slot % BAYS.len()];
        #[allow(
            clippy::cast_precision_loss,
            reason = "a handful of station crowd rings"
        )]
        let ring = (slot / BAYS.len()) as f32;
        let jitter = Vec2::new((ring * 0.7).sin() * 0.45, (ring * 1.1).cos() * 0.45);
        return Extra {
            from: Vec2::from(base) + jitter,
            to: None,
            offset: (n * 1.37) % 10.0,
            clip: STANDING[slot % STANDING.len()],
            facing: Some(Vec2::from(dir)),
        };
    }
    if place == Place::Metropolis {
        return crate::city::crowd_place(index);
    }
    if index.is_multiple_of(2) {
        // Along the road east of the spawn, in lanes either side of its crown.
        let lane = [-2.6, -1.4, 1.4, 2.6][(index / 2) % 4];
        let x = -6.0 + (n * 7.3) % 96.0;
        Extra {
            from: Vec2::new(x, 64.0 + lane),
            to: Some(Vec2::new(x + WALK, 64.0 + lane)),
            offset: (n * 3.7) % (2.0 * WALK),
            clip: "idle",
            facing: None,
        }
    } else {
        // In rings round the green's lamp, a little over a metre apart.
        let ring = 1 + index / 24;
        let around = (index / 2) % 12;
        #[allow(clippy::cast_precision_loss, reason = "a ring of twelve")]
        let angle = std::f32::consts::TAU * (around as f32 + 0.5 * (ring % 2) as f32) / 12.0;
        #[allow(clippy::cast_precision_loss, reason = "a few rings")]
        let radius = 3.0 + 2.2 * ring as f32;
        Extra {
            from: Vec2::from(GREEN) + Vec2::from_angle(angle) * radius,
            to: None,
            offset: (n * 1.37) % 10.0,
            clip: STANDING[(index / 2) % STANDING.len()],
            facing: None,
        }
    }
}

/// The clip a person walks in: one that loops and travels, and not the run.
fn gait(clips: &PersonClips) -> Option<&str> {
    clips
        .0
        .clips()
        .iter()
        .find(|clip| clip.looped && clip.speed > 0.2 && clip.name != crate::people::RUN)
        .map(|clip| clip.name.as_str())
}

/// Where a walker is `walked` metres into a walk to and fro between `from` and `to`, and
/// which way they face.
#[must_use]
pub fn along(from: Vec2, to: Vec2, walked: f32) -> (Vec2, Vec2) {
    let length = from.distance(to).max(1e-3);
    let heading = (to - from) / length;
    let s = walked.rem_euclid(2.0 * length);
    if s < length {
        (from + heading * s, heading)
    } else {
        (to - heading * (s - length), -heading)
    }
}

/// Writes every one of the crowd's drives: a walker where their walk has them, in their
/// walk, and a stander where they stand, in their clip on the clock. One the ground is not
/// known under is not seen.
pub fn drive_crowd(
    time: Res<Time>,
    clock: Option<Res<ashlar_bevy::prelude::AshlarClock>>,
    ground: Option<Res<Collisions>>,
    mut people: Query<(&Extra, &mut PersonDrive, Option<&PersonClips>)>,
) {
    // The particles' clock, as the residents' clips run on: a still settles it to the same
    // step each time, and a timing runs it.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "seconds of play fit an f32"
    )]
    let t = clock.map_or_else(|| time.elapsed_secs(), |clock| clock.seconds() as f32);
    let idle = ActivityId::idle();
    for (extra, mut drive, clips) in &mut people {
        let (at, facing, motion) = if let Some(to) = extra.to {
            let walked = extra.offset + t * PACE;
            let (at, facing) = along(extra.from, to, walked);
            // Not spawned, nobody knows their walk, and nothing is posed.
            let motion = clips
                .and_then(gait)
                .map_or(Motion::Rest, |clip| Motion::Travel {
                    clip: clip.to_owned(),
                    metres: walked,
                });
            (at, facing, motion)
        } else {
            (
                extra.from,
                extra
                    .facing
                    .unwrap_or_else(|| (Vec2::from(GREEN) - extra.from).normalize_or(Vec2::Y)),
                if extra.clip.is_empty() {
                    Motion::Rest
                } else {
                    Motion::Play {
                        clip: extra.clip.to_owned(),
                        time: extra.offset + t,
                    }
                },
            )
        };
        let height = ground.as_ref().and_then(|ground| ground.height(at, &idle));
        drive.seen = height.is_some();
        drive.at = Vec3::new(at.x, height.unwrap_or(drive.at.y), at.y);
        drive.facing = facing;
        if drive.motion != motion {
            drive.motion = motion;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walker_turns_back_at_the_end_of_the_walk_and_a_crowd_grows_at_its_end() {
        let (from, to) = (Vec2::ZERO, Vec2::new(10.0, 0.0));
        assert_eq!(along(from, to, 4.0), (Vec2::new(4.0, 0.0), Vec2::X));
        assert_eq!(along(from, to, 14.0), (Vec2::new(6.0, 0.0), -Vec2::X));
        assert_eq!(along(from, to, 24.0), (Vec2::new(4.0, 0.0), Vec2::X));
        assert!(place(0).to.is_some() && place(1).to.is_none());
        assert_eq!(place(37), place(37), "the same place whatever the crowd");
    }
}
