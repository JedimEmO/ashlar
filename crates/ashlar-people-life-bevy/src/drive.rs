//! A villager's plan, read each frame and written as their drive.

use ashlar_bevy::prelude::AshlarClock;
use ashlar_people_bevy::{
    Claims, Leaving, LookAt, Motion, PersonClips, PersonDrive, PersonSpawned,
};
use ashlar_people_life::{Activity, Moment, SAY, Voice};
use bevy::prelude::*;

use crate::{Footing, LifeClock, LifeSettings, Presence, VillageLife};

/// The name the plan drives by. A villager whose top [claim](Claims) is anybody else's
/// is out of their plan.
pub const LIFE: &str = "life";

/// The clips a villager can be in for what they are doing, the likeliest first: the
/// table [`LifeSettings`] starts with. Every list ends on a clip everybody the template
/// cooks has.
#[must_use]
pub const fn clips_for(doing: Activity, voice: Voice) -> &'static [&'static str] {
    match (doing, voice) {
        (Activity::Chat | Activity::Sell | Activity::Browse, Voice::Speaking) => &["talk"],
        (Activity::Chat | Activity::Sell | Activity::Browse, Voice::Listening) => &["listen"],
        (Activity::Sell, Voice::Alone) => &["hands-on-hips", "idle"],
        (Activity::Chat | Activity::Browse | Activity::Watch, _) => &["look", "idle"],
        (Activity::Rest | Activity::Guard, _) => &["arms-crossed", "idle"],
        (Activity::DrawWater, _) => &["draw-water", "hands-on-hips"],
        (Activity::Hoe, _) => &["hoe", "hands-on-hips"],
        (Activity::Weed, _) => &["weed", "look"],
        (Activity::Sweep, _) => &["sweep", "look"],
        (Activity::Chop, _) => &["chop", "hands-on-hips"],
        (Activity::Hammer, _) => &["hammer", "hands-on-hips"],
        (Activity::Stretch, _) => &["stretch", "hands-on-hips"],
        (Activity::TendLamp, _) => &["tend-lamp", "look"],
        (Activity::Sit, _) => &["sit", "arms-crossed", "idle"],
        _ => &["idle"],
    }
}

/// A resident of the village, on their person's root.
#[derive(Component, Clone, Debug)]
#[require(PersonDrive, Claims)]
pub struct Villager {
    /// Which of the village's residents they are.
    pub index: usize,
    /// What they are, in a word: "smallholder".
    pub calling: String,
    /// What they are about, in words: "hoeing at the field".
    pub about: String,
    /// Where they go next, in words, when they go anywhere.
    pub then: Option<String>,
    /// What they are doing where they can be seen, and at which place.
    doing: Option<(Activity, u16)>,
    /// The clip they walk in, once they have been spawned: the one that travels.
    gait: Option<String>,
    /// The clip they run in, if they have one.
    run: Option<String>,
    /// Seconds they are behind their day, for having stopped for somebody.
    behind: f32,
    /// How far they have gone from walking to standing still in somebody's way, 0 to 1.
    stopped: f32,
    /// Whether they are out of their plan for somebody's claim.
    taken: bool,
    /// The clip they were in when they were given back, the time into it then, and the
    /// clock's seconds then: what their first clip of the plan comes in over.
    handed: Option<(String, f32, f32)>,
    /// The clip they were in last frame, and how far into it.
    last: Option<(String, f32)>,
}

impl Villager {
    /// The village's resident number `index`, a `calling` by trade, with no clips yet and
    /// nothing known of their day.
    #[must_use]
    pub const fn new(index: usize, calling: String) -> Self {
        Self {
            index,
            calling,
            about: String::new(),
            then: None,
            doing: None,
            gait: None,
            run: None,
            behind: 0.0,
            stopped: 0.0,
            taken: false,
            handed: None,
            last: None,
        }
    }

    /// What they are doing where they can be seen, and at which place: nothing while
    /// they walk, are out of sight or are out of their plan.
    #[must_use]
    pub const fn doing(&self) -> Option<(Activity, u16)> {
        self.doing
    }

    /// Their own time at `now`: the village's, less what they are behind it.
    #[must_use]
    pub fn time(&self, now: f64) -> f64 {
        now - f64::from(self.behind)
    }
}

/// Notes, of a villager just spawned, which of their clips is their walk, the one that
/// travels, and whether they have the one to run in.
pub(crate) fn learn_gait(
    settings: Res<LifeSettings>,
    mut people: Query<(&PersonClips, &mut Villager), Added<PersonClips>>,
) {
    for (clips, mut villager) in &mut people {
        let run = settings.run.as_str();
        let travels = |running: bool| {
            clips
                .0
                .clips()
                .iter()
                .find(|clip| clip.looped && clip.speed > 0.2 && (clip.name == run) == running)
                .map(|clip| clip.name.clone())
        };
        villager.run = travels(true);
        // One whose only clip that travels is the run walks in it.
        villager.gait = travels(false).or_else(|| villager.run.clone());
    }
}

/// The first of `wanted` the person has a clip for, or `idle`.
fn first_held(clips: &PersonClips, wanted: &[&'static str]) -> &'static str {
    wanted
        .iter()
        .copied()
        .find(|name| clips.0.get(name).is_some())
        .unwrap_or("idle")
}

/// The clip a villager is in at a moment of their day: their walk, or the first clip
/// they have for what they are doing.
fn clip_at(
    moment: &Moment,
    clips: &PersonClips,
    gait: Option<&str>,
    table: fn(Activity, Voice) -> &'static [&'static str],
) -> String {
    if moment.doing == Activity::Walk {
        return gait.unwrap_or("idle").to_owned();
    }
    first_held(clips, table(moment.doing, moment.voice)).to_owned()
}

/// How far into the clip `clip` that travels a walker `metres` along it is, seconds, as
/// the drive plays it.
fn travelled(clips: &PersonClips, clip: &str, metres: f32) -> f32 {
    let speed = clips.0.get(clip).map_or(0.0, |clip| clip.speed);
    if speed > 1e-3 { metres / speed } else { metres }
}

/// Whether `feet` stand in the way of a walker at `at` heading by `heading`.
fn in_the_way(at: Vec2, heading: Vec2, feet: Vec3, settings: &LifeSettings) -> bool {
    let ahead = at + heading * settings.way_ahead;
    Vec2::new(feet.x, feet.z).distance(ahead) < settings.way_clear
}

/// Puts every villager where their day has them, in the clip that goes with it.
#[allow(
    clippy::too_many_lines,
    clippy::needless_pass_by_value,
    reason = "one pass over a villager: their claim, their moment, their place, their clip and what it fades from"
)]
pub(crate) fn drive_villagers<F: Footing>(
    (time, clock, day, settings): (
        Res<Time>,
        Option<Res<AshlarClock>>,
        Res<LifeClock>,
        Res<LifeSettings>,
    ),
    ground: Option<Res<F>>,
    presence: Res<Presence>,
    mut village: ResMut<VillageLife>,
    mut people: Query<
        (&mut Villager, &PersonClips, &Claims, &mut PersonDrive),
        With<PersonSpawned>,
    >,
) {
    let Some((today, hour)) = day.now else {
        return;
    };
    let Some(life) = village.0.as_mut() else {
        return;
    };
    let now = life.time_of(today, hour);
    let fade = settings.fade;
    // A stander's clip runs on the particles' clock, which a still settles to the same
    // step each time, and which runs on when the day is stopped.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "seconds of play fit an f32"
    )]
    let seconds = clock.map_or_else(|| time.elapsed_secs(), |clock| clock.seconds() as f32);
    // A day that is stopped, or that a key has just moved, is not one to catch up in.
    let passing = if day.running { time.delta_secs() } else { 0.0 };
    for (mut villager, clips, claims, mut drive) in &mut people {
        let index = villager.index;
        let mine = villager.time(now);
        if !claims.drives(LIFE) {
            // Somebody else has them. They are out of their plan where they stand.
            if !villager.taken {
                life.take(index, mine);
                villager.taken = true;
                villager.doing = None;
                villager.last = None;
            }
            continue;
        }
        if villager.taken {
            // Given back where they were left, they walk from there into their day.
            let left = drive.seen.then(|| (drive.at.xz(), drive.facing));
            life.give_back(index, mine, left);
            villager.taken = false;
            // And whatever had them left them in a clip, which their day's comes in over.
            villager.handed = match &drive.motion {
                Motion::Rest => None,
                Motion::Play { clip, time } => Some((clip.clone(), *time, seconds)),
                Motion::Travel { clip, metres } => {
                    Some((clip.clone(), travelled(clips, clip, *metres), seconds))
                }
            };
        }
        let moment = life.moment(index, mine);
        let walking = moment.doing == Activity::Walk;
        let blocked = walking
            && presence
                .feet
                .iter()
                .any(|feet| in_the_way(moment.at, moment.facing, *feet, &settings));
        if blocked {
            // Their own time stands still, and so do they.
            villager.behind += passing;
        } else if villager.behind > 0.0 {
            let gain = if walking {
                settings.hurry
            } else {
                settings.cut_short
            };
            villager.behind = (villager.behind - gain * passing).max(0.0);
        }
        let toward = if blocked { 1.0 } else { 0.0 };
        let step = time.delta_secs() / fade;
        villager.stopped += (toward - villager.stopped).clamp(-step, step);

        // Nobody is shown where the ground is not known, nor one who is indoors or away.
        let height = ground
            .as_ref()
            .filter(|_| moment.seen)
            .and_then(|ground| ground.height(moment.at, moment.doing));
        let Some(height) = height else {
            drive.seen = false;
            villager.doing = None;
            villager.last = None;
            continue;
        };
        // One who has stopped for somebody has not put their tool down, and one who is
        // walking has not taken one up.
        let doing = (!walking).then_some((moment.doing, moment.place));
        if villager.doing != doing {
            villager.doing = doing;
        }
        drive.seen = true;
        drive.at = Vec3::new(moment.at.x, height, moment.at.y);
        drive.facing = moment.facing;
        drive.look = presence.eyes.map(|eyes| LookAt {
            at: eyes,
            near: settings.notice_near,
            far: settings.notice_far,
        });

        // One going faster than they walk is running, if they have a clip for it.
        let pace = life.village().residents[index].pace;
        let running = moment.pace > pace * settings.running;
        let gait = if running {
            villager.run.clone().or_else(|| villager.gait.clone())
        } else {
            villager.gait.clone()
        };
        let clip = clip_at(&moment, clips, gait.as_deref(), settings.clips);
        // A walk is as far into its clip as the walker is into their walk, so the feet
        // hold the ground; anything else runs on the clock.
        let into = if walking { moment.into } else { seconds };
        let mut leaving = None;
        if moment.into < fade && moment.before.is_some() {
            // The step before is faded out of in the clip it ended in: the walk or the run
            // it was walked at, the talk or the listening it was in company. A walk ends
            // where it ended and runs on no further, the feet where they were put down;
            // anything else runs on on the clock while this one comes in.
            let was = life.moment(index, mine - f64::from(moment.into) - 1e-3);
            let was_running = was.pace > pace * settings.running;
            let was_gait = if was_running {
                villager.run.clone().or_else(|| villager.gait.clone())
            } else {
                villager.gait.clone()
            };
            let old = clip_at(&was, clips, was_gait.as_deref(), settings.clips);
            let time = if was.doing == Activity::Walk {
                travelled(clips, &old, was.walked)
            } else {
                seconds
            };
            leaving = Some(Leaving {
                clip: old,
                time,
                progress: moment.into / fade,
            });
        } else if moment.voice != Voice::Alone {
            // In company the turn to speak passes from one to another.
            #[allow(clippy::cast_possible_truncation, reason = "seconds into a turn")]
            let said = mine.rem_euclid(SAY) as f32;
            if said < fade {
                let before = life.moment(index, mine - f64::from(said) - 0.01);
                let old = clip_at(&before, clips, gait.as_deref(), settings.clips);
                if old != clip {
                    leaving = Some(Leaving {
                        clip: old,
                        time: seconds,
                        progress: said / fade,
                    });
                }
            }
        }
        let stopped = villager.stopped;
        let (clip, into, leaving) = if stopped > 0.0 && walking {
            // Stopped for somebody: the stand comes in over the walk, and goes out again
            // when the way is clear.
            if blocked || stopped >= 1.0 {
                (
                    "idle".to_owned(),
                    seconds,
                    (stopped < 1.0).then_some(Leaving {
                        clip,
                        time: into,
                        progress: stopped,
                    }),
                )
            } else {
                (
                    clip,
                    into,
                    Some(Leaving {
                        clip: "idle".to_owned(),
                        time: seconds,
                        progress: 1.0 - stopped,
                    }),
                )
            }
        } else {
            (clip, into, leaving)
        };
        // The walk travels with the walker; whatever else they are in plays on its clock.
        let travels = walking && gait.as_deref() == Some(clip.as_str());
        let motion = if travels {
            Motion::Travel {
                clip,
                metres: moment.walked,
            }
        } else {
            Motion::Play { clip, time: into }
        };
        // A clip that changes with nothing planned to fade it in, as when the company
        // somebody was talking in breaks up, comes in over the last one all the same. A
        // day that is stopped, or that a key has just moved, is not one that fades: a
        // still is of the hour, whatever came before it.
        let (ours, ours_at) = match &motion {
            Motion::Travel { clip, metres } => (clip.clone(), travelled(clips, clip, *metres)),
            Motion::Play { clip, time } => (clip.clone(), *time),
            Motion::Rest => (String::new(), 0.0),
        };
        if let Some((last, at)) = villager.last.replace((ours.clone(), ours_at))
            && leaving.is_none()
            && villager.handed.is_none()
            && day.running
            && last != ours
        {
            villager.handed = Some((last, at, seconds));
        }
        // Given back, they leave the clip they were handed in over a fade, unless their day
        // has them in it.
        let leaving = match villager.handed.take() {
            Some((clip, time, since)) if seconds - since < fade => {
                let into = seconds - since;
                let ours = match &motion {
                    Motion::Travel { clip, .. } | Motion::Play { clip, .. } => Some(clip),
                    Motion::Rest => None,
                };
                let handed = (ours != Some(&clip)).then(|| Leaving {
                    clip: clip.clone(),
                    time: time + into,
                    progress: into / fade,
                });
                villager.handed = Some((clip, time, since));
                handed.or(leaving)
            }
            _ => leaving,
        };
        if drive.motion != motion {
            drive.motion = motion;
        }
        drive.leaving = leaving;

        let about = life.about(index, mine);
        if villager.about != about {
            villager.about = about;
            let home = life.village().residents[index].home;
            villager.then = life.then(index, mine).map(|place| {
                if place == home {
                    "home".to_owned()
                } else {
                    life.village().places[usize::from(place)].name.clone()
                }
            });
        }
    }
}

/// Writes where each villager who is not spawned is, which way they face and whether they
/// are seen, from their plan, so a game that spawns people only near knows where they are.
/// Nothing else of their drive is written until they are spawned.
pub(crate) fn place_away<F: Footing>(
    day: Res<LifeClock>,
    ground: Option<Res<F>>,
    mut village: ResMut<VillageLife>,
    mut people: Query<(&Villager, &Claims, &mut PersonDrive), Without<PersonSpawned>>,
) {
    let Some((today, hour)) = day.now else {
        return;
    };
    let Some(life) = village.0.as_mut() else {
        return;
    };
    let now = life.time_of(today, hour);
    for (villager, claims, mut drive) in &mut people {
        if !claims.drives(LIFE) {
            continue;
        }
        let moment = life.moment(villager.index, villager.time(now));
        let height = ground
            .as_ref()
            .filter(|_| moment.seen)
            .and_then(|ground| ground.height(moment.at, moment.doing));
        drive.seen = height.is_some();
        drive.at = Vec3::new(moment.at.x, height.unwrap_or(drive.at.y), moment.at.y);
        drive.facing = moment.facing;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walker_stops_for_feet_ahead_and_not_for_feet_beside_or_behind() {
        let settings = LifeSettings::default();
        let (at, heading) = (Vec2::new(10.0, 5.0), Vec2::X);
        let way = |feet: Vec3| in_the_way(at, heading, feet, &settings);
        assert!(way(Vec3::new(11.0, 0.0, 5.0)));
        assert!(!way(Vec3::new(10.0, 0.0, 6.6)));
        assert!(!way(Vec3::new(8.8, 0.0, 5.0)));
    }

    #[test]
    fn everything_a_villager_does_has_a_clip_to_fall_back_on_that_everybody_has() {
        let everybody = [
            "idle",
            "talk",
            "listen",
            "look",
            "arms-crossed",
            "hands-on-hips",
            "wave",
        ];
        for doing in [
            Activity::Idle,
            Activity::Chat,
            Activity::Watch,
            Activity::Rest,
            Activity::DrawWater,
            Activity::Hoe,
            Activity::Weed,
            Activity::Sweep,
            Activity::Chop,
            Activity::Sell,
            Activity::Browse,
            Activity::Guard,
            Activity::Sit,
            Activity::Stretch,
            Activity::Hammer,
        ] {
            for voice in [Voice::Alone, Voice::Speaking, Voice::Listening] {
                let last = clips_for(doing, voice).last().expect("never empty");
                assert!(everybody.contains(last), "{doing:?} ends on {last}");
            }
        }
    }
}
