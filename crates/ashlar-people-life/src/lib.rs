//! What ashlar's people do all day.
//!
//! A [`Village`] is places, the ways between them, and residents, each with a
//! [`Routine`]: the hours they keep and the tasks they have. [`Life`] plans a resident's
//! day ahead from that, and [`Life::moment`] reads the plan back at any time: where they
//! are, which way they face, what they are doing and whether they can be seen.
//!
//! The plan is a function of the village, the resident and the number of the day, and of
//! nothing that happens in play. So a moment can be asked for out of order: the clock
//! can jump an hour, and everybody is where they would have been. A person nobody is
//! near costs nothing, and a still taken at one hour shows the same street each time.
//!
//! What this is not is a simulation. Nobody is hungry, nothing is owned, and a person
//! does not change their mind because of what another did. People meet because their
//! routines send them to the same place at the same hour, and a spot one holds is not
//! planned for another. The game can lay what it likes on top: a look, a greeting, a
//! step aside.
//!
//! The crate knows nothing about a renderer, and has no clips: [`Activity`] names what
//! a person is doing, and the game picks the motion for it.

mod plan;
mod routines;
mod village;
mod ways;

use std::sync::Arc;

use glam::Vec2;

pub use plan::{Plan, Step, StepKind};
use plan::{Planner, day_of, scramble};
pub use village::{
    Activity, Place, Resident, Routine, Spot, Task, Tool, Village, VillageError, Where,
};
use ways::Ways;
pub use ways::{KEEP_RIGHT, Walk};

/// The longest a person takes to turn where they stand, seconds: to the way a spot
/// faces when they reach it, to the way they will walk before they leave it, and to
/// company that comes.
pub const TURN: f32 = 1.4;
/// Seconds one person speaks before another of the company does.
pub const SAY: f64 = 6.5;

/// Whose turn it is in a company.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    /// Nobody else is here.
    Alone,
    /// This person is speaking.
    Speaking,
    /// Somebody else is.
    Listening,
}

/// What one person is doing at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// Where they are, world `[x, z]`.
    pub at: Vec2,
    /// Which way they face.
    pub facing: Vec2,
    /// What they are doing.
    pub doing: Activity,
    /// Whether they can be seen: not indoors, and not away.
    pub seen: bool,
    /// Seconds since they began it.
    pub into: f32,
    /// Seconds until they stop.
    pub left: f32,
    /// What they did before it, and for how many seconds.
    pub before: Option<(Activity, f32)>,
    /// The place they are at, or on their way to.
    pub place: u16,
    /// Whose turn it is, when what they do is done in company.
    pub voice: Voice,
    /// Metres walked since the step began, for one who is walking.
    pub walked: f32,
}

/// A village and the days of its people.
pub struct Life {
    village: Village,
    planner: Planner,
}

impl Life {
    /// Takes a village, and checks it: every index points at something, every place has
    /// somewhere to stand, and every place can be walked to from every other.
    ///
    /// # Errors
    ///
    /// A [`VillageError`] naming the first thing wrong.
    pub fn new(village: Village) -> Result<Self, VillageError> {
        village::check(&village)?;
        let ways = Ways::of(&village)?;
        for pair in village.places.windows(2) {
            if !ways.joined(pair[0].node, pair[1].node) {
                return Err(VillageError::NoWay {
                    from: pair[0].name.clone(),
                    to: pair[1].name.clone(),
                });
            }
        }
        Ok(Self {
            village,
            planner: Planner::new(ways),
        })
    }

    /// The village.
    #[must_use]
    pub const fn village(&self) -> &Village {
        &self.village
    }

    /// Seconds since the first midnight at `hour` of day `day`, the first day being 1.
    #[must_use]
    pub fn time_of(&self, day: u32, hour: f32) -> f64 {
        (f64::from(day.saturating_sub(1)) * 24.0 + f64::from(hour))
            * f64::from(self.village.seconds_per_hour)
    }

    /// The hour of the day at `time`.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "an hour of the day, under 24"
    )]
    pub fn hour_at(&self, time: f64) -> f32 {
        (time / f64::from(self.village.seconds_per_hour)).rem_euclid(24.0) as f32
    }

    /// The plan `resident` is in at `time`.
    pub fn plan_at(&mut self, resident: usize, time: f64) -> Arc<Plan> {
        let day = day_of(&self.village, &self.village.residents[resident], time);
        // A long play does not keep every day it has been through.
        self.planner.forget(day - 2..=day + 2);
        self.planner.plan(&self.village, resident, day)
    }

    /// What `resident` is doing at `time`, in seconds since the first midnight.
    pub fn moment(&mut self, resident: usize, time: f64) -> Moment {
        let plan = self.plan_at(resident, time);
        let (number, step) = plan.step_at(time);
        #[allow(clippy::cast_possible_truncation, reason = "seconds into a step")]
        let into = (time - step.start).max(0.0) as f32;
        let left = (step.seconds() - into).max(0.0);
        let before = number
            .checked_sub(1)
            .map(|before| (plan.steps[before].doing(), plan.steps[before].seconds()));
        let pace = self.village.residents[resident].pace;
        match &step.kind {
            StepKind::Go { walk, place, .. } => {
                let walked = (into * pace).min(walk.length());
                Moment {
                    at: walk.at(walked),
                    facing: walk.heading(walked),
                    doing: Activity::Walk,
                    seen: true,
                    into,
                    left,
                    before,
                    place: *place,
                    voice: Voice::Alone,
                    walked,
                }
            }
            StepKind::Stay { place, spot, doing } => {
                let stood = &self.village.places[usize::from(*place)].spots[usize::from(*spot)];
                let at = Vec2::from(stood.at);
                let mut facing = Vec2::from(stood.facing).normalize_or(Vec2::X);
                let mut voice = Voice::Alone;
                if doing.together() {
                    let company = self.company(resident, *place, time);
                    if let Some((centre, speaker, together)) = company {
                        // They turn to the others as they come and away as they go.
                        let towards = (centre - at).normalize_or(facing);
                        facing = turn(facing, towards, smooth(together / TURN));
                        voice = if speaker == resident {
                            Voice::Speaking
                        } else {
                            Voice::Listening
                        };
                    }
                }
                // They come in facing the way they walked, and go out facing the way
                // they will.
                if let Some(StepKind::Go { walk, .. }) =
                    number.checked_sub(1).map(|before| &plan.steps[before].kind)
                {
                    let from = walk.heading(walk.length());
                    let turned = smooth(into / turn_seconds(from, facing));
                    facing = turn(from, facing, turned);
                }
                if let Some(StepKind::Go { walk, .. }) =
                    plan.steps.get(number + 1).map(|after| &after.kind)
                {
                    let to = walk.heading(0.0);
                    let turned = smooth(1.0 - left / turn_seconds(facing, to));
                    facing = turn(facing, to, turned);
                }
                Moment {
                    at,
                    facing,
                    doing: *doing,
                    seen: !doing.unseen(),
                    into,
                    left,
                    before,
                    place: *place,
                    voice,
                    walked: 0.0,
                }
            }
        }
    }

    /// Who else is in company with `resident` at `place`: the middle of the others, which
    /// of the whole company is speaking, and the seconds the others have all been there
    /// and will all stay, whichever is less. `None` when nobody else is.
    fn company(&mut self, resident: usize, place: u16, time: f64) -> Option<(Vec2, usize, f32)> {
        let mut company = vec![resident];
        let mut centre = Vec2::ZERO;
        let mut together = f64::INFINITY;
        for other in (0..self.village.residents.len()).filter(|&other| other != resident) {
            let plan = self.plan_at(other, time);
            let (_, step) = plan.step_at(time);
            if let StepKind::Stay {
                place: theirs,
                spot,
                doing,
            } = step.kind
                && theirs == place
                && doing.together()
            {
                centre +=
                    Vec2::from(self.village.places[usize::from(place)].spots[usize::from(spot)].at);
                company.push(other);
                together = together.min(time - step.start).min(step.end - time);
            }
        }
        if company.len() < 2 {
            return None;
        }
        company.sort_unstable();
        #[allow(clippy::cast_precision_loss, reason = "a handful of people")]
        let others = (company.len() - 1) as f32;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the number of the turn is only mixed into a draw"
        )]
        let said = (time / SAY).floor() as i64 as u64;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a draw among a handful of people"
        )]
        let speaker =
            company[(scramble(said ^ (u64::from(place) << 48)) % company.len() as u64) as usize];
        #[allow(clippy::cast_possible_truncation, reason = "seconds of a stay")]
        let together = together.max(0.0) as f32;
        Some((centre / others, speaker, together))
    }

    /// The day `resident` is in at `time`, a line a step: the hour it starts and what it is.
    pub fn diary(&mut self, resident: usize, time: f64) -> Vec<String> {
        let plan = self.plan_at(resident, time);
        plan.steps
            .iter()
            .filter(|step| step.end > step.start)
            .map(|step| {
                let place = &self.village.places[usize::from(step.place())].name;
                let hour = self.hour_at(step.start);
                match &step.kind {
                    StepKind::Stay { doing, .. } => {
                        format!("{} {} at {place}", clock(hour), doing.phrase())
                    }
                    StepKind::Go { walk, .. } => {
                        format!("{} to {place}, {:.0} m", clock(hour), walk.length())
                    }
                }
            })
            .collect()
    }

    /// The place `resident` goes to after what they are doing at `time`, if they are
    /// staying somewhere and go somewhere else before their day's end. One who is on
    /// their way already has nowhere next: where they are going is what they are about.
    pub fn then(&mut self, resident: usize, time: f64) -> Option<u16> {
        let plan = self.plan_at(resident, time);
        let (number, step) = plan.step_at(time);
        if matches!(step.kind, StepKind::Go { .. }) {
            return None;
        }
        plan.steps[number + 1..]
            .iter()
            .find(|after| matches!(after.kind, StepKind::Go { .. }))
            .map(Step::place)
            .filter(|&place| place != step.place())
    }

    /// The last time `resident` was doing `doing` at `place`, begun at or before `time`:
    /// when it began and when it ended, or will. Today, or the day before.
    pub fn last_did(
        &mut self,
        resident: usize,
        time: f64,
        doing: Activity,
        place: u16,
    ) -> Option<(f64, f64)> {
        let day = f64::from(self.village.seconds_per_hour) * 24.0;
        [time, time - day].into_iter().find_map(|within| {
            self.plan_at(resident, within)
                .steps
                .iter()
                .rev()
                .find(|step| {
                    step.start <= time
                        && matches!(step.kind, StepKind::Stay { place: at, doing: did, .. }
                            if at == place && did == doing)
                })
                .map(|step| (step.start, step.end))
        })
    }

    /// What `resident` is about at `time`, in a few words: "drawing water at the well".
    pub fn about(&mut self, resident: usize, time: f64) -> String {
        let moment = self.moment(resident, time);
        let place = &self.village.places[usize::from(moment.place)].name;
        match moment.doing {
            Activity::Walk => format!("on the way to {place}"),
            doing => format!("{} at {place}", doing.phrase()),
        }
    }
}

/// An hour of the day as a clock shows it: `06:30`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "minutes of a day"
)]
pub fn clock(hour: f32) -> String {
    let minutes = (hour.rem_euclid(24.0) * 60.0).floor() as u32;
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

/// How long a turn from one heading to another takes: longer the further round it is,
/// and [`TURN`] for a turn right about.
fn turn_seconds(from: Vec2, to: Vec2) -> f32 {
    0.4 + (TURN - 0.4) * from.angle_to(to).abs() / std::f32::consts::PI
}

fn smooth(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// `from` turned towards `to` by `share` of the angle between them, the short way round.
fn turn(from: Vec2, to: Vec2, share: f32) -> Vec2 {
    let angle = from.angle_to(to);
    Vec2::from_angle(angle * share).rotate(from)
}

#[cfg(test)]
mod tests;
