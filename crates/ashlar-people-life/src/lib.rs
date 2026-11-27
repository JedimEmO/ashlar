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
//! The ways between places are found by a [`nav::Navigator`]. [`Life::new`] uses the
//! village's own ways, drawn by hand; [`Life::with_navigator`] takes another.
//!
//! Something in play can take a person out of their plan and give them back:
//! [`Life::take`] and [`Life::give_back`]. A storm's [`Life::send_home`] and
//! [`Life::call_back`] are the same thing with home in the middle.
//!
//! The crate knows nothing about a renderer, and has no clips: [`Activity`] names what
//! a person is doing, and the game picks the motion for it.

mod plan;
mod routines;
mod village;

use std::{collections::HashMap, sync::Arc};

/// How people find their way: the [`nav::Navigator`] a plan's walks come from.
pub use ashlar_people_nav as nav;
use ashlar_people_nav::{End, Navigator, Ways, WaysError};
pub use ashlar_people_nav::{KEEP_RIGHT, Walk};
use glam::Vec2;
pub use plan::{Plan, Step, StepKind};
use plan::{Planner, day_of, end, scramble};
pub use village::{
    Activity, Gather, Place, Resident, Routine, Spot, Task, Tool, Village, VillageError, Where,
};

/// The longest a person takes to turn where they stand, seconds: to the way a spot
/// faces when they reach it, to the way they will walk before they leave it, and to
/// company that comes.
pub const TURN: f32 = 1.4;
/// Seconds one person speaks before another of the company does.
pub const SAY: f64 = 6.5;
/// Seconds over which a company turns from one speaker to the next.
pub const HEED: f32 = 0.9;
/// How far from the middle of the company towards the speaker a listener turns, as a
/// share of the angle between them: the head turns the rest of the way.
const ATTEND: f32 = 0.5;

/// Who else is in company with a person at a place.
struct Company {
    /// The middle of the others.
    centre: Vec2,
    /// Which of the whole company is speaking.
    speaker: usize,
    /// Where the speaker stands.
    speaker_at: Vec2,
    /// The seconds the others have all been there and will all stay, whichever is less.
    together: f32,
}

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
    /// How fast they are going, metres a second, for one who is walking: their pace, or
    /// their hurry.
    pub pace: f32,
    /// Seconds at the start of a stay they spend turning from the way they walked in to
    /// the way they stand there. Nothing when they did not walk in, or are walking.
    pub turn_in: f32,
    /// Seconds at the end of a stay they spend turning to the way they walk out. Nothing
    /// when they do not walk out, or are walking.
    pub turn_out: f32,
    /// For one who is walking, which part of the walk they are in and how far into its
    /// clip: see [`Gait`].
    pub gait: Gait,
    /// Where on the ground the one they attend to stands, in company: whoever is
    /// speaking, or for the speaker the middle of the others. It goes over to the next
    /// speaker over [`HEED`] when the turn passes.
    pub heeds: Option<Vec2>,
}

/// Which part of a walk somebody is in, for a resident whose walk has a clip of setting
/// out from a stand or of coming to one ([`Resident::setting_out`],
/// [`Resident::stopping`]).
///
/// A walk that sets out from a stand opens with the clip of it, the body going as far as
/// the clip goes; one that ends at a stand closes with the other; and between the two the
/// walk's own loop is walked at whatever pace makes up the time the two take, so the walker
/// arrives when the plan says. The loop is as far into its clip as the walker is into the
/// stretch between, scaled to end on a whole number of loops where the stop begins, so
/// the stop comes in where the loop is at its first pose. A walk too short to make the
/// time up in at no more than a quarter over its pace leaves out the stop, then the start,
/// then both.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gait {
    /// Not walking, or walking with neither: as far into the walk's loop as
    /// [`Moment::walked`].
    #[default]
    Even,
    /// Setting out: seconds into the clip of it.
    SettingOut(f32),
    /// Between the two: metres into the walk's loop, and the seconds since setting out
    /// ended, when the walk set out from a stand with its clip.
    Striding {
        /// Metres into the loop.
        metres: f32,
        /// Seconds since setting out ended.
        since: Option<f32>,
    },
    /// Coming to a stand: seconds into the clip of it.
    Stopping(f32),
}

/// How much faster than their pace somebody walks the stretch between setting out and
/// stopping, at most, to make up the time the two take.
const MAKE_UP: f32 = 1.25;

/// How far somebody is along a walk of `length` metres in `seconds`, `into` seconds in,
/// and which part of it they are in, where it sets out with `start` and stops with `stop`,
/// and their walk's loop is `stride` metres. See [`Gait`].
#[must_use]
pub fn along(
    into: f32,
    seconds: f32,
    length: f32,
    (start, stop): (Option<&Gather>, Option<&Gather>),
    stride: f32,
) -> (f32, Gait) {
    let even = if seconds > 0.0 {
        (into / seconds * length).min(length)
    } else {
        length
    };
    let pace = length / seconds.max(1e-3);
    // The ends that fit: both, the start alone, the stop alone, or neither.
    let fits = |start: Option<&Gather>, stop: Option<&Gather>| {
        let (ts, ds) = start.map_or((0.0, 0.0), |gather| (gather.seconds, gather.length()));
        let (te, de) = stop.map_or((0.0, 0.0), |gather| (gather.seconds, gather.length()));
        let (middle_t, middle_l) = (seconds - ts - te, length - ds - de);
        (middle_t > 0.5 && middle_l > 0.0 && middle_l / middle_t <= pace * MAKE_UP)
            .then_some((ts, ds, te, de, middle_t, middle_l))
    };
    let chosen = [(start, stop), (start, None), (None, stop)]
        .into_iter()
        .filter(|(a, b)| a.is_some() || b.is_some())
        .find_map(|(a, b)| fits(a, b).map(|fit| (a, b, fit)));
    let Some((start, stop, (ts, ds, te, de, middle_t, middle_l))) = chosen else {
        return (even, Gait::Even);
    };
    if let Some(gather) = start
        && into < ts
    {
        return (gather.at(into), Gait::SettingOut(into));
    }
    if let Some(gather) = stop
        && into >= seconds - te
    {
        let t = (into - (seconds - te)).min(te);
        return (length - de + gather.at(t), Gait::Stopping(t));
    }
    let walked = ((into - ts) / middle_t).clamp(0.0, 1.0) * middle_l;
    // With a stop to come, the loop is scaled to end on a whole number of loops there.
    let metres = if stop.is_some() && stride > 0.0 {
        let loops = (middle_l / stride).round().max(1.0);
        walked * loops * stride / middle_l
    } else {
        walked
    };
    let since = start.map(|_| into - ts);
    (ds + walked, Gait::Striding { metres, since })
}

/// Why somebody is out of their plan while a detour is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Away {
    /// Sent home, to be called back.
    Home,
    /// Taken by something in play, to be given back.
    Taken,
}

/// A stretch of somebody's day that something in play has put in place of their plan:
/// sent home and called back out, or taken and given back.
struct Detour {
    /// What they do in it, step by step, as a plan is.
    plan: Arc<Plan>,
    /// Why they are out of their plan, while the last step has no end yet. `None` once
    /// they are on their way back into it.
    open: Option<Away>,
}

/// A village and the days of its people.
pub struct Life {
    village: Village,
    planner: Planner,
    detours: HashMap<usize, Detour>,
}

impl Life {
    /// Takes a village, and checks it: every index points at something, every place has
    /// somewhere to stand, and every place can be walked to from every other. Its people
    /// find their way by the village's own ways.
    ///
    /// # Errors
    ///
    /// A [`VillageError`] naming the first thing wrong.
    pub fn new(village: Village) -> Result<Self, VillageError> {
        village::check(&village)?;
        let ways =
            Ways::new(&village.nodes, &village.ways, &village.narrows).map_err(
                |error| match error {
                    WaysError::Node { way, node, len } => VillageError::Index {
                        what: format!("way {way}"),
                        kind: "node",
                        index: node,
                        len,
                    },
                    WaysError::TooMany(_) => VillageError::Resident(error.to_string()),
                },
            )?;
        Self::checked(village, Box::new(ways))
    }

    /// Takes a village whose people find their way by `navigator`, and checks it as
    /// [`new`](Self::new) does. The village's own nodes and ways are not used, but a
    /// place's node is still checked to be one of them, and is handed to the navigator
    /// with each walk.
    ///
    /// # Errors
    ///
    /// A [`VillageError`] naming the first thing wrong.
    pub fn with_navigator(
        village: Village,
        navigator: Box<dyn Navigator>,
    ) -> Result<Self, VillageError> {
        village::check(&village)?;
        Self::checked(village, navigator)
    }

    /// Checks that every place can be walked to from every other.
    fn checked(village: Village, navigator: Box<dyn Navigator>) -> Result<Self, VillageError> {
        let end = |place: &Place| End::by(Vec2::from(place.spots[0].at), place.node);
        for pair in village.places.windows(2) {
            if !navigator.joined(end(&pair[0]), end(&pair[1])) {
                return Err(VillageError::NoWay {
                    from: pair[0].name.clone(),
                    to: pair[1].name.clone(),
                });
            }
        }
        Ok(Self {
            village,
            planner: Planner::new(navigator),
            detours: HashMap::new(),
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

    /// The steps `resident` is in at `time`: their plan, or what has been put in its place.
    fn steps_at(&mut self, resident: usize, time: f64) -> Arc<Plan> {
        if let Some(detour) = self.detours.get(&resident) {
            let (first, last) = (
                &detour.plan.steps[0],
                &detour.plan.steps[detour.plan.steps.len() - 1],
            );
            if time >= first.start && time < last.end {
                return Arc::clone(&detour.plan);
            }
            if detour.open.is_none() && time >= last.end {
                // They are back in their day, and the detour is over.
                self.detours.remove(&resident);
            }
        }
        self.plan_at(resident, time)
    }

    /// Whether the stay `resident` is in at `time` takes up the tool of its work: the
    /// place has a tool for it, at the spot they stand at when the tool names one, and
    /// nobody who began such a stay before them still has it when they begin theirs.
    /// Two at one work share one tool: whoever began first has it until they stop, and
    /// one who began while it was in somebody's hands goes without for the whole of their
    /// stay, so it never goes from one pair of hands to another. Like everything else of a
    /// day it is read from the plans, and is the same whenever it is asked.
    pub fn takes_tool(&mut self, resident: usize, time: f64) -> bool {
        let plan = self.steps_at(resident, time);
        let (_, step) = plan.step_at(time);
        let StepKind::Stay { place, spot, doing } = step.kind else {
            return false;
        };
        let Some(tool) = self.village.places[usize::from(place)]
            .tools
            .iter()
            .find(|tool| tool.doing == doing)
        else {
            return false;
        };
        let at = tool.spot;
        if at.is_some_and(|at| at != spot) {
            return false;
        }
        let mine = (step.start, resident);
        let mut stays: Vec<(f64, f64, usize)> = Vec::new();
        for other in 0..self.village.residents.len() {
            let theirs = if other == resident {
                Arc::clone(&plan)
            } else {
                self.steps_at(other, time)
            };
            for step in theirs.steps.iter().take_while(|step| step.start <= time) {
                if let StepKind::Stay {
                    place: there,
                    spot: stood,
                    doing: did,
                } = step.kind
                    && there == place
                    && did == doing
                    && at.is_none_or(|at| at == stood)
                {
                    stays.push((step.start, step.end, other));
                }
            }
        }
        stays.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        let mut free_from = f64::NEG_INFINITY;
        for (start, end, who) in stays {
            let takes = start >= free_from;
            if takes {
                free_from = end;
            }
            if (start, who) == mine {
                return takes;
            }
        }
        false
    }

    /// Whether `resident` has been sent home and not yet called back.
    #[must_use]
    pub fn sent_home(&self, resident: usize) -> bool {
        self.away(resident) == Some(Away::Home)
    }

    /// Whether `resident` has been taken and not yet given back.
    #[must_use]
    pub fn taken(&self, resident: usize) -> bool {
        self.away(resident) == Some(Away::Taken)
    }

    fn away(&self, resident: usize) -> Option<Away> {
        self.detours.get(&resident).and_then(|detour| detour.open)
    }

    /// Sends `resident` home at `time`, whatever their plan says, to stay indoors until
    /// [`call_back`](Self::call_back). One who is walking finishes the walk they are on
    /// first and turns for home where it ends; one who is at something stops it there.
    ///
    /// This is for what a plan cannot know: a storm the player brought in. It does
    /// nothing to one who is already out of their plan, or on their way back into it.
    pub fn send_home(&mut self, resident: usize, time: f64) {
        if self.detours.contains_key(&resident) {
            return;
        }
        let plan = self.plan_at(resident, time);
        let (_, step) = plan.step_at(time);
        let about = &self.village.residents[resident];
        // Home is where one hurries to.
        let (pace, home) = (f64::from(about.pace.max(about.hurry)), (about.home, 0_u16));
        let indoors = if self.village.places[usize::from(home.0)].offers(Activity::Sleep) {
            Activity::Housework
        } else {
            Activity::Away
        };
        let mut steps = Vec::new();
        let mut now = time;
        let from = match &step.kind {
            StepKind::Stay { place, spot, .. } => {
                // What they were at, and a moment more of it to turn for home in. One
                // already indoors needs none.
                if (*place, *spot) != home {
                    now = time + f64::from(TURN);
                }
                steps.push(Step {
                    start: step.start.min(time),
                    end: now,
                    kind: step.kind.clone(),
                });
                (*place, *spot)
            }
            StepKind::Go { walk, place, spot } => {
                steps.push(step.clone());
                now = step.end;
                // Where it ends they stand a moment to turn for home, and do not set off
                // the other way in the stride they came in on.
                if (*place, *spot) != home {
                    steps.push(Step {
                        start: now,
                        end: now + f64::from(TURN),
                        kind: StepKind::Held {
                            at: walk.at(walk.length()),
                            facing: walk.heading(walk.length()),
                            doing: Activity::Idle,
                            place: *place,
                            spot: Some(*spot),
                        },
                    });
                    now += f64::from(TURN);
                }
                (*place, *spot)
            }
            // A plan has no held step, and one who is held has a detour already.
            StepKind::Held { .. } => return,
        };
        if from != home {
            let walk =
                self.planner
                    .walk_between(&self.village, from, home, self.village.keep_right());
            let seconds = f64::from(walk.length()) / pace;
            steps.push(Step {
                start: now,
                end: now + seconds,
                kind: StepKind::Go {
                    walk,
                    place: home.0,
                    spot: home.1,
                },
            });
            now += seconds;
        }
        steps.push(Step {
            start: now,
            end: f64::INFINITY,
            kind: StepKind::Stay {
                place: home.0,
                spot: home.1,
                doing: indoors,
            },
        });
        self.detours.insert(
            resident,
            Detour {
                plan: Arc::new(Plan { steps }),
                open: Some(Away::Home),
            },
        );
    }

    /// Calls `resident` back out at `time`: they walk from home to where their plan has
    /// them, in time to be at something it has them at, and are in their day again from
    /// there. One whose plan has them at home stays in.
    pub fn call_back(&mut self, resident: usize, time: f64) {
        let Some(detour) = self
            .detours
            .get(&resident)
            .filter(|detour| detour.open == Some(Away::Home))
        else {
            return;
        };
        let mut steps = detour.plan.steps.clone();
        let Some(indoors) = steps.pop() else {
            return;
        };
        // They may still be on their way home. They get there first.
        let leave = time.max(indoors.start);
        let about = &self.village.residents[resident];
        let (pace, home) = (f64::from(about.pace), (about.home, 0_u16));
        let from = end(&self.village, home);
        let steps = self.rejoin(
            resident,
            steps,
            indoors,
            leave,
            0.0,
            (from, Some(home)),
            pace,
        );
        self.detours.insert(
            resident,
            Detour {
                plan: Arc::new(Plan { steps }),
                open: None,
            },
        );
    }

    /// Takes `resident` out of their plan at `time`, for something in play to do with
    /// them as it likes: a scene, a fight, a word with the player. They are held where
    /// they are, as they are, until [`give_back`](Self::give_back); one who was walking
    /// stands.
    ///
    /// One who was sent home is taken as they are, and is no longer sent home. Taking
    /// one already taken does nothing.
    pub fn take(&mut self, resident: usize, time: f64) {
        if self.taken(resident) {
            return;
        }
        let moment = self.moment(resident, time);
        let steps = self.steps_at(resident, time);
        let (_, step) = steps.step_at(time);
        let start = step.start.min(time);
        let (kind, spot) = match &step.kind {
            // The walk so far, cut where they stand, so their way up to now is unchanged.
            StepKind::Go { walk, place, spot } => (
                StepKind::Go {
                    walk: walk.cut(moment.walked),
                    place: *place,
                    spot: *spot,
                },
                None,
            ),
            StepKind::Stay { spot, .. } => (step.kind.clone(), Some(*spot)),
            StepKind::Held { spot, .. } => (step.kind.clone(), *spot),
        };
        let doing = if moment.doing == Activity::Walk {
            Activity::Idle
        } else {
            moment.doing
        };
        let steps = vec![
            Step {
                start,
                end: time,
                kind,
            },
            Step {
                start: time,
                end: f64::INFINITY,
                kind: StepKind::Held {
                    at: moment.at,
                    facing: moment.facing,
                    doing,
                    place: moment.place,
                    spot,
                },
            },
        ];
        self.detours.insert(
            resident,
            Detour {
                plan: Arc::new(Plan { steps }),
                open: Some(Away::Taken),
            },
        );
    }

    /// Gives `resident` back to their plan at `time`, standing at `at` and facing
    /// `facing`, or where they were taken when that is `None`. They turn, walk from
    /// there to the next thing their plan has them at, timed to be there for it, and
    /// from then on are exactly where their plan says. One whose plan has them indoors
    /// walks home and goes in.
    ///
    /// The walk back is found by the navigator from `at`, which a hand-drawn graph of
    /// ways joins at its nearest node. Giving back one who is not taken does nothing.
    pub fn give_back(&mut self, resident: usize, time: f64, at: Option<(Vec2, Vec2)>) {
        let Some(detour) = self
            .detours
            .get(&resident)
            .filter(|detour| detour.open == Some(Away::Taken))
        else {
            return;
        };
        let mut steps = detour.plan.steps.clone();
        let Some(held) = steps.pop() else {
            return;
        };
        let StepKind::Held {
            at: was,
            doing,
            place,
            spot,
            ..
        } = held.kind
        else {
            return;
        };
        let leave = time.max(held.start);
        let moved = at.filter(|(at, _)| at.distance(was) > 0.1);
        let (wait, from) = if let Some((at, facing)) = moved {
            // Put somewhere else, they stand there with nothing in hand.
            steps.push(Step {
                end: leave,
                ..held.clone()
            });
            let wait = Step {
                start: leave,
                end: f64::INFINITY,
                kind: StepKind::Held {
                    at,
                    facing,
                    doing: Activity::Idle,
                    place,
                    spot: None,
                },
            };
            (wait, (End::at(at), None))
        } else {
            let here = spot.map(|spot| (place, spot));
            let from = here.map_or(End::at(was), |here| end(&self.village, here));
            (held, (from, here))
        };
        // One in sight takes a moment to turn before they set off.
        let turn = if doing.unseen() && moved.is_none() {
            0.0
        } else {
            f64::from(TURN)
        };
        let pace = f64::from(self.village.residents[resident].pace);
        let steps = self.rejoin(resident, steps, wait, leave, turn, from, pace);
        self.detours.insert(
            resident,
            Detour {
                plan: Arc::new(Plan { steps }),
                open: None,
            },
        );
    }

    /// `steps`, then a way back into `resident`'s plan from `from` at `leave`: they
    /// stay in `wait` until they set out, at least `turn` seconds after `leave`, walk at
    /// `pace` to the next stay of their plan they can be at for 20 seconds or more, and
    /// stay there until it ends. One already at that stay's spot stays in `wait` until it
    /// begins. One with nothing to go to is in their plan again at `leave`.
    #[allow(
        clippy::too_many_arguments,
        reason = "where they are, when, and how fast, which the two callers each know differently"
    )]
    fn rejoin(
        &mut self,
        resident: usize,
        mut steps: Vec<Step>,
        wait: Step,
        leave: f64,
        turn: f64,
        (from, here): (End, Option<(u16, u16)>),
        pace: f64,
    ) -> Vec<Step> {
        let day = f64::from(self.village.seconds_per_hour) * 24.0;
        // Today's plan, and tomorrow's for one who rejoins as their day ends.
        let today = self.plan_at(resident, leave);
        let tomorrow = self.plan_at(resident, today.steps[today.steps.len() - 1].end + 1.0);
        let (first, _) = today.step_at(leave);
        for stay in today.steps[first..].iter().chain(&tomorrow.steps) {
            let StepKind::Stay { place, spot, .. } = stay.kind else {
                continue;
            };
            if stay.end <= leave || stay.start > leave + day {
                continue;
            }
            if here == Some((place, spot)) {
                // Their plan has them where they are: they are, and are in it again.
                let back = leave.max(stay.start);
                steps.push(Step { end: back, ..wait });
                return steps;
            }
            let walk = self.planner.navigator.walk(
                from,
                end(&self.village, (place, spot)),
                self.village.keep_right(),
            );
            let seconds = f64::from(walk.length()) / pace;
            // They set out so as to be there when it begins, or now if it has begun.
            let depart = (leave + turn).max(stay.start - seconds);
            let arrive = depart + seconds;
            if arrive + 20.0 > stay.end {
                continue;
            }
            steps.push(Step {
                end: depart,
                ..wait.clone()
            });
            steps.push(Step {
                start: depart,
                end: arrive,
                kind: StepKind::Go { walk, place, spot },
            });
            steps.push(Step {
                start: arrive,
                end: stay.end,
                kind: stay.kind.clone(),
            });
            return steps;
        }
        // Nothing to go back out to: they are in their day again from here.
        steps.push(Step { end: leave, ..wait });
        steps
    }

    /// What `resident` is doing at `time`, in seconds since the first midnight.
    pub fn moment(&mut self, resident: usize, time: f64) -> Moment {
        let plan = self.steps_at(resident, time);
        let (number, step) = plan.step_at(time);
        #[allow(clippy::cast_possible_truncation, reason = "seconds into a step")]
        let into = (time - step.start).max(0.0) as f32;
        let left = (step.seconds() - into).max(0.0);
        let before = number
            .checked_sub(1)
            .map(|before| (plan.steps[before].doing(), plan.steps[before].seconds()));
        let mut turn_in = 0.0;
        let mut heeds = None;
        let (at, mut facing, doing, place, voice) = match &step.kind {
            StepKind::Go { walk, place, .. } => {
                return Moment {
                    before,
                    ..self.on_the_way(resident, &plan, number, walk, *place, into)
                };
            }
            StepKind::Held {
                at,
                facing,
                doing,
                place,
                ..
            } => (*at, *facing, *doing, *place, Voice::Alone),
            StepKind::Stay { place, spot, doing } => {
                let stood = &self.village.places[usize::from(*place)].spots[usize::from(*spot)];
                let at = Vec2::from(stood.at);
                let mut facing = Vec2::from(stood.facing).normalize_or(Vec2::X);
                let mut voice = Voice::Alone;
                if doing.together()
                    && let Some((towards, look, together, speaking)) =
                        self.attend(resident, *place, at, facing, time)
                {
                    facing = turn(facing, towards, smooth(together / TURN));
                    heeds = Some(look);
                    voice = if speaking {
                        Voice::Speaking
                    } else {
                        Voice::Listening
                    };
                }
                // They come in facing the way they walked. One who is held faces the
                // way they faced already.
                if let Some(StepKind::Go { walk, .. }) =
                    number.checked_sub(1).map(|before| &plan.steps[before].kind)
                {
                    let from = walk.heading(walk.length());
                    turn_in = turn_seconds(from, facing);
                    let turned = smooth(into / turn_in);
                    facing = turn(from, facing, turned);
                }
                (at, facing, *doing, *place, voice)
            }
        };
        // They go out facing the way they will.
        let mut turn_out = 0.0;
        if let Some(StepKind::Go { walk, .. }) = plan.steps.get(number + 1).map(|after| &after.kind)
        {
            let to = walk.heading(0.0);
            turn_out = turn_seconds(facing, to);
            let turned = smooth(1.0 - left / turn_out);
            facing = turn(facing, to, turned);
        }
        Moment {
            at,
            facing,
            doing,
            seen: !doing.unseen(),
            into,
            left,
            before,
            place,
            voice,
            walked: 0.0,
            pace: 0.0,
            turn_in,
            turn_out,
            gait: Gait::Even,
            heeds,
        }
    }

    /// Where `resident` is `into` seconds along `walk`, step `number` of `plan`, on their
    /// way to the place `bound_for`. A walk says how fast it is walked by how long it is given. One that
    /// is walked, not hurried, and that sets out from a stand or ends at one, opens and
    /// closes with the walker's clips of those, as [`along`] says.
    fn on_the_way(
        &self,
        resident: usize,
        plan: &Plan,
        number: usize,
        walk: &Walk,
        bound_for: u16,
        into: f32,
    ) -> Moment {
        let step = &plan.steps[number];
        let who = &self.village.residents[resident];
        let seconds = step.seconds();
        let pace = if seconds > 0.0 {
            walk.length() / seconds
        } else {
            who.pace
        };
        let walking = pace <= who.pace * MAKE_UP;
        let stands = |at: Option<usize>| {
            walking
                && at
                    .and_then(|at| plan.steps.get(at))
                    .is_none_or(|next| !matches!(next.kind, StepKind::Go { .. }))
        };
        let opening = who
            .setting_out
            .as_ref()
            .filter(|_| stands(number.checked_sub(1)));
        let closing = who.stopping.as_ref().filter(|_| stands(Some(number + 1)));
        let (gone, gait) = along(into, seconds, walk.length(), (opening, closing), who.stride);
        Moment {
            at: walk.at(gone),
            facing: walk.heading(gone),
            doing: Activity::Walk,
            seen: true,
            into,
            left: (seconds - into).max(0.0),
            before: None,
            place: bound_for,
            voice: Voice::Alone,
            walked: gone,
            pace,
            turn_in: 0.0,
            turn_out: 0.0,
            gait,
            heeds: None,
        }
    }

    /// How `resident`, standing at `at` facing by `facing` in company at `place`, attends
    /// to it at `time`: the way they turn, the point they look at, the seconds the company
    /// has been together, and whether they are the one speaking. Whoever speaks is faced
    /// half way from the middle of the others, and looked at; the speaker faces and looks
    /// at the middle. When the turn passes, body and look go over to the next speaker
    /// over [`HEED`]. `None` when nobody else is there.
    fn attend(
        &mut self,
        resident: usize,
        place: u16,
        at: Vec2,
        facing: Vec2,
        time: f64,
    ) -> Option<(Vec2, Vec2, f32, bool)> {
        let company = self.company(resident, place, time)?;
        let middle = (company.centre - at).normalize_or(facing);
        let heed = |speaker: usize, speaker_at: Vec2| {
            if speaker == resident {
                (middle, company.centre)
            } else {
                let them = (speaker_at - at).normalize_or(middle);
                (turn(middle, them, ATTEND), speaker_at)
            }
        };
        let (mut towards, mut look) = heed(company.speaker, company.speaker_at);
        #[allow(clippy::cast_possible_truncation, reason = "seconds into a turn")]
        let said = time.rem_euclid(SAY) as f32;
        if said < HEED
            && let Some(was) = self.company(resident, place, time - f64::from(said) - 0.01)
            && was.speaker != company.speaker
        {
            let (from, looked) = heed(was.speaker, was.speaker_at);
            let share = smooth(said / HEED);
            towards = turn(from, towards, share);
            look = looked.lerp(look, share);
        }
        Some((towards, look, company.together, company.speaker == resident))
    }

    /// Who else is in company with `resident` at `place` at `time`. `None` when nobody
    /// else is.
    fn company(&mut self, resident: usize, place: u16, time: f64) -> Option<Company> {
        let mut company = vec![resident];
        let mut spots = Vec::new();
        let mut centre = Vec2::ZERO;
        let mut together = f64::INFINITY;
        for other in (0..self.village.residents.len()).filter(|&other| other != resident) {
            let plan = self.steps_at(other, time);
            let (_, step) = plan.step_at(time);
            if let StepKind::Stay {
                place: theirs,
                spot,
                doing,
            } = step.kind
                && theirs == place
                && doing.together()
            {
                let stood =
                    Vec2::from(self.village.places[usize::from(place)].spots[usize::from(spot)].at);
                centre += stood;
                spots.push((other, stood));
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
        let speaker_at = spots
            .iter()
            .find(|(other, _)| *other == speaker)
            .map_or(centre / others, |(_, stood)| *stood);
        Some(Company {
            centre: centre / others,
            speaker,
            speaker_at,
            together,
        })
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
                    StepKind::Stay { doing, .. } | StepKind::Held { doing, .. } => {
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
