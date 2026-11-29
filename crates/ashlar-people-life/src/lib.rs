//! What ashlar's people do all day: data-driven activities, pre-indexed social and tool
//! windows, composable detour stacks, and deterministic plans read back at any moment.
//!
//! Pure Rust: zero Bevy, zero solid kernel.

mod plan;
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
    ActivityDef, ActivityId, ActivityTable, Gather, Place, PlayedClip, Resident, Routine, Spot,
    Task, Tool, Village, VillageError, Wall, Where,
};

/// The longest a person takes to turn where they stand, seconds.
pub const TURN: f32 = 1.4;
/// Seconds one person speaks before another of the company does.
pub const SAY: f64 = 6.5;
/// Seconds over which a company turns from one speaker to the next.
pub const HEED: f32 = 0.9;
/// How far from the middle of the company towards the speaker a listener turns.
const ATTEND: f32 = 0.5;

/// Who else is in company with a person at a place.
struct Company {
    centre: Vec2,
    speaker: usize,
    speaker_at: Vec2,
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
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    /// Where they are, world `[x, z]`.
    pub at: Vec2,
    /// Optional 3D height `y` (from spot or 3D walk), metres.
    pub y: Option<f32>,
    /// Optional building storey index.
    pub storey: Option<i32>,
    /// Which way they face.
    pub facing: Vec2,
    /// What they are doing.
    pub doing: ActivityId,
    /// Whether they can be seen: not indoors, and not away.
    pub seen: bool,
    /// Seconds since they began it.
    pub into: f32,
    /// Seconds until they stop.
    pub left: f32,
    /// What they did before it, and for how many seconds.
    pub before: Option<(ActivityId, f32)>,
    /// The place they are at, or on their way to.
    pub place: u16,
    /// Whose turn it is, when what they do is done in company.
    pub voice: Voice,
    /// Metres walked since the step began, for one who is walking.
    pub walked: f32,
    /// How fast they are going, metres a second, for one who is walking.
    pub pace: f32,
    /// Seconds at the start of a stay spent turning from incoming walk direction.
    pub turn_in: f32,
    /// Seconds at the end of a stay spent turning toward outgoing walk direction.
    pub turn_out: f32,
    /// Which part of a walk they are in.
    pub gait: Gait,
    /// Where on the ground the one they attend to stands, in company.
    pub heeds: Option<Vec2>,
}

/// Which part of a walk somebody is in, for a resident with setting-out or stopping clips.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gait {
    /// Not walking, or walking with neither clip.
    #[default]
    Even,
    /// Setting out: seconds into the clip.
    SettingOut(f32),
    /// Between the two: metres into the walk loop, and seconds since setting out ended.
    Striding {
        /// Metres into the loop.
        metres: f32,
        /// Seconds since setting out ended.
        since: Option<f32>,
    },
    /// Coming to a stand: seconds into the clip.
    Stopping(f32),
}

const MAKE_UP: f32 = 1.25;

/// How far somebody is along a walk of `length` metres in `seconds`, `into` seconds in,
/// and which part of it they are in.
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
    let metres = if stop.is_some() && stride > 0.0 {
        let loops = (middle_l / stride).round().max(1.0);
        walked * loops * stride / middle_l
    } else {
        walked
    };
    let since = start.map(|_| into - ts);
    (ds + walked, Gait::Striding { metres, since })
}

/// Kind of active detour on a resident's [`DetourStack`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetourKind {
    /// Sent home (e.g. storm / shelter alert) until [`Life::call_back`].
    Home,
    /// Taken over by a higher-priority driver (scene, conversation, combat) until [`Life::give_back`].
    Taken,
    /// Custom named detour pushed by game logic.
    Custom(String),
}

/// One layer on a resident's composable [`DetourStack`].
#[derive(Clone, Debug)]
struct Detour {
    plan: Arc<Plan>,
    open: Option<DetourKind>,
}

/// Composable stack of detours per resident so nested events (e.g. a scene taking someone
/// during an active storm, or a storm starting/ending while someone is in a scene) compose
/// cleanly without deadlocking or losing state.
#[derive(Clone, Debug, Default)]
pub struct DetourStack {
    /// Active detour plan on top (`None` when following the scheduled day).
    active: Option<Detour>,
    /// Whether a shelter/home directive is currently in effect underneath a `Taken` detour.
    shelter_pending: bool,
}

impl DetourStack {
    fn is_empty(&self) -> bool {
        self.active.is_none() && !self.shelter_pending
    }
}

/// One stay at a place, as the day's index holds it for finding company.
#[derive(Clone, Copy, Debug)]
struct SocialStay {
    resident: usize,
    spot: u16,
    start: f64,
    end: f64,
}

/// The stays of everybody's day at each place, for company, and who holds each tool when,
/// built once a day so a frame does not read every resident's plan.
///
/// A day's index holds every stay that overlaps the day before it as well as the day
/// itself, so who holds a tool is settled the same way on either side of midnight: a
/// stay begun before midnight that lost the tool still loses it after.
struct DayIndex {
    bucket: i64,
    detour_rev: u64,
    social_by_place: HashMap<u16, Vec<SocialStay>>,
    /// For each `(place, doing, tool_spot)`: sorted intervals `(start, end, winning_resident)`
    /// that actually hold the tool (conflicts already resolved in start-time order).
    tool_holders: HashMap<(u16, ActivityId, Option<u16>), Vec<(f64, f64, usize)>>,
}

/// A settlement and the days of its people.
pub struct Life {
    village: Village,
    planner: Planner,
    detours: HashMap<usize, DetourStack>,
    detour_rev: u64,
    day_index: Option<DayIndex>,
}

impl Life {
    /// Validates `village` and builds a sparse A\* 3D [`Ways`] navigator from its nodes and ways.
    ///
    /// # Errors
    ///
    /// Returns [`VillageError`] naming the first validation error.
    pub fn new(village: Village) -> Result<Self, VillageError> {
        village::check(&village)?;
        let ways = if village.node_heights.is_empty() && village.node_storeys.is_empty() {
            Ways::new(&village.nodes, &village.ways, &village.narrows)
        } else {
            let nodes_3d: Vec<[f32; 3]> = (0..village.nodes.len())
                .map(|i| village.node_pos_3d(i))
                .collect();
            Ways::new_3d(
                &nodes_3d,
                &village.node_storeys,
                &village.ways,
                &village.narrows,
            )
        }
        .map_err(|error| match error {
            WaysError::Node { way, node, len } => VillageError::Index {
                what: format!("way {way}"),
                kind: "node",
                index: node,
                len,
            },
            WaysError::TooMany(_) => VillageError::Resident(error.to_string()),
        })?
        .with_obstacles(
            village
                .walls
                .iter()
                .map(|wall| (wall.from.into(), wall.to.into(), wall.storey))
                .collect(),
        );
        Self::checked(village, Box::new(ways))
    }

    /// Validates `village` and pairs it with a custom [`Navigator`] (for example a
    /// [`BuildingNav`](ashlar_people_nav::BuildingNav) derived from an `ashlar` building).
    ///
    /// # Errors
    ///
    /// Returns [`VillageError`] naming the first validation error.
    pub fn with_navigator(
        village: Village,
        navigator: Box<dyn Navigator>,
    ) -> Result<Self, VillageError> {
        village::check(&village)?;
        Self::checked(village, navigator)
    }

    fn checked(village: Village, navigator: Box<dyn Navigator>) -> Result<Self, VillageError> {
        let end_of = |place: &Place| {
            let spot = &place.spots[0];
            let node = spot.node.unwrap_or(place.node);
            let y = spot
                .y
                .or_else(|| village.node_heights.get(usize::from(node)).copied())
                .unwrap_or(0.0);
            End::by_3d(glam::Vec3::new(spot.at[0], y, spot.at[1]), node)
        };
        for pair in village.places.windows(2) {
            if !navigator.joined(end_of(&pair[0]), end_of(&pair[1])) {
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
            detour_rev: 0,
            day_index: None,
        })
    }

    /// The settlement definition.
    #[must_use]
    pub const fn village(&self) -> &Village {
        &self.village
    }

    /// How the village's people find their way: its ways, and the walls they keep to.
    #[must_use]
    pub fn navigator(&self) -> &dyn Navigator {
        self.planner.navigator.as_ref()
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

    /// The scheduled plan `resident` is in at `time`.
    pub fn plan_at(&mut self, resident: usize, time: f64) -> Arc<Plan> {
        let day = day_of(&self.village, &self.village.residents[resident], time);
        self.planner.maybe_prune(day, self.village.residents.len());
        self.planner.plan(&self.village, resident, day)
    }

    /// The active steps `resident` is following at `time` (active detour or scheduled plan).
    fn steps_at(&mut self, resident: usize, time: f64) -> Arc<Plan> {
        let mut expired = false;
        if let Some(stack) = self.detours.get(&resident)
            && let Some(detour) = &stack.active
        {
            let first = &detour.plan.steps[0];
            let last = &detour.plan.steps[detour.plan.steps.len() - 1];
            if time >= first.start && time < last.end {
                return Arc::clone(&detour.plan);
            }
            if detour.open.is_none() && time >= last.end {
                expired = true;
            }
        }
        if expired {
            if let Some(stack) = self.detours.get_mut(&resident) {
                stack.active = None;
                if stack.is_empty() {
                    self.detours.remove(&resident);
                }
            }
            self.detour_rev = self.detour_rev.wrapping_add(1);
        }
        self.plan_at(resident, time)
    }

    /// Ensures the pre-indexed social and tool schedules cover the calendar day containing
    /// `time`. Rebuilds once per day change or detour mutation.
    fn ensure_day_index(&mut self, time: f64) {
        let day_secs = f64::from(self.village.seconds_per_hour) * 24.0;
        #[allow(clippy::cast_possible_truncation, reason = "calendar day bucket")]
        let bucket = (time / day_secs).floor() as i64;
        if let Some(idx) = &self.day_index
            && idx.bucket == bucket
            && idx.detour_rev == self.detour_rev
        {
            return;
        }
        #[allow(clippy::cast_precision_loss, reason = "day count fits f64")]
        let window_start = (bucket - 1) as f64 * day_secs;
        let window_end = window_start + 2.0 * day_secs;

        let mut social_by_place: HashMap<u16, Vec<SocialStay>> = HashMap::new();
        let mut raw_tool_stays: HashMap<(u16, ActivityId, Option<u16>), Vec<(f64, f64, usize)>> =
            HashMap::new();

        let resident_count = self.village.residents.len();
        for resident in 0..resident_count {
            // Collect the plans spanning the day and the one before it, plus any active
            // detour.
            let first_day = day_of(
                &self.village,
                &self.village.residents[resident],
                window_start,
            );
            let last_day = day_of(&self.village, &self.village.residents[resident], window_end);
            let mut plans: Vec<Arc<Plan>> = Vec::with_capacity(3);
            for d in first_day..=last_day {
                plans.push(self.planner.plan(&self.village, resident, d));
            }
            let detour_plan = self
                .detours
                .get(&resident)
                .and_then(|stack| stack.active.as_ref())
                .map(|detour| Arc::clone(&detour.plan));
            let detour_range = detour_plan
                .as_ref()
                .map(|p| (p.steps[0].start, p.steps[p.steps.len() - 1].end));

            let mut ingest_step = |step: &Step, from_detour: bool| {
                if step.end <= window_start || step.start >= window_end {
                    return;
                }
                if !from_detour
                    && let Some((ds, de)) = detour_range
                    && step.start >= ds
                    && step.end <= de
                {
                    return;
                }
                let StepKind::Stay { place, spot, doing } = &step.kind else {
                    return;
                };
                if self.village.activities.is_together(doing) {
                    social_by_place.entry(*place).or_default().push(SocialStay {
                        resident,
                        spot: *spot,
                        start: step.start,
                        end: step.end,
                    });
                }
                let place_def = &self.village.places[usize::from(*place)];
                for tool in &place_def.tools {
                    if tool.doing == *doing && tool.spot.is_none_or(|s| s == *spot) {
                        raw_tool_stays
                            .entry((*place, doing.clone(), tool.spot))
                            .or_default()
                            .push((step.start, step.end, resident));
                    }
                }
            };

            for p in &plans {
                for step in &p.steps {
                    ingest_step(step, false);
                }
            }
            if let Some(dp) = &detour_plan {
                for step in &dp.steps {
                    ingest_step(step, true);
                }
            }
        }

        for list in social_by_place.values_mut() {
            list.sort_by(|a, b| {
                a.start
                    .total_cmp(&b.start)
                    .then(a.resident.cmp(&b.resident))
            });
        }

        let tool_holders = resolve_tool_holders(raw_tool_stays);

        self.day_index = Some(DayIndex {
            bucket,
            detour_rev: self.detour_rev,
            social_by_place,
            tool_holders,
        });
    }

    /// Whether the stay `resident` is in at `time` takes up the tool of its work: the
    /// place has a tool for it, at the spot they stand at when the tool names one, and
    /// nobody who began such a stay before them still has it when they begin theirs.
    /// Two at one work share one tool: whoever began first has it until they stop, and
    /// one who began while it was in somebody's hands goes without for the whole of their
    /// stay, midnight or not, so it never goes from one pair of hands to another. Like
    /// everything else of a day it is read from the plans, and is the same whenever it
    /// is asked.
    pub fn takes_tool(&mut self, resident: usize, time: f64) -> bool {
        let plan = self.steps_at(resident, time);
        let (_, step) = plan.step_at(time);
        let StepKind::Stay { place, spot, doing } = &step.kind else {
            return false;
        };
        let Some(tool) = self.village.places[usize::from(*place)]
            .tools
            .iter()
            .find(|tool| tool.doing == *doing)
        else {
            return false;
        };
        let tool_spot = tool.spot;
        if tool_spot.is_some_and(|at| at != *spot) {
            return false;
        }
        let step_start = step.start;
        let place = *place;
        let doing = doing.clone();

        self.ensure_day_index(time);
        let Some(index) = &self.day_index else {
            return false;
        };
        let Some(winners) = index.tool_holders.get(&(place, doing, tool_spot)) else {
            return false;
        };
        let pos = winners.partition_point(|&(start, _, _)| start < step_start - 1e-6);
        for &(start, _, who) in &winners[pos..] {
            if start > step_start + 1e-6 {
                break;
            }
            if who == resident {
                return true;
            }
        }
        false
    }

    /// Whether `resident` is currently under an active home/shelter directive (either
    /// walking/staying home or queued underneath a higher-priority `Taken` detour).
    #[must_use]
    pub fn sent_home(&self, resident: usize) -> bool {
        self.detours.get(&resident).is_some_and(|stack| {
            stack.shelter_pending
                || stack
                    .active
                    .as_ref()
                    .is_some_and(|d| d.open == Some(DetourKind::Home))
        })
    }

    /// Whether `resident` has been taken and not yet given back.
    #[must_use]
    pub fn taken(&self, resident: usize) -> bool {
        self.detours.get(&resident).is_some_and(|stack| {
            stack
                .active
                .as_ref()
                .is_some_and(|d| d.open == Some(DetourKind::Taken))
        })
    }

    /// Sends `resident` home at `time` until [`call_back`](Self::call_back).
    ///
    /// Composes cleanly with [`take`](Self::take): if `resident` is currently taken by a
    /// scene, the shelter directive is remembered on their [`DetourStack`] so they head home
    /// immediately upon [`give_back`](Self::give_back) unless [`call_back`](Self::call_back)
    /// cleared it in the meantime.
    pub fn send_home(&mut self, resident: usize, time: f64) {
        if let Some(stack) = self.detours.get_mut(&resident) {
            if stack
                .active
                .as_ref()
                .is_some_and(|d| d.open == Some(DetourKind::Home))
            {
                return;
            }
            if stack
                .active
                .as_ref()
                .is_some_and(|d| d.open == Some(DetourKind::Taken))
            {
                // Queue shelter underneath the active scene/take so there is no deadlock.
                stack.shelter_pending = true;
                return;
            }
            if stack.active.is_some() {
                // Already returning from a prior detour; let the new home detour supersede.
            }
        }
        let plan = self.steps_at(resident, time);
        let (_, step) = plan.step_at(time);
        let about = &self.village.residents[resident];
        let (pace, home) = (f64::from(about.pace.max(about.hurry)), (about.home, 0_u16));
        let indoors = if self.village.places[usize::from(home.0)].offers_name(ActivityId::SLEEP) {
            self.village.indoors_activity()
        } else {
            ActivityId::away()
        };
        let mut steps = Vec::new();
        let mut now = time;
        let from = match &step.kind {
            StepKind::Stay { place, spot, .. } => {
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
                if (*place, *spot) != home {
                    steps.push(Step {
                        start: now,
                        end: now + f64::from(TURN),
                        kind: StepKind::Held {
                            at: walk.at(walk.length()),
                            y: Some(walk.height_at(walk.length())),
                            storey: None,
                            facing: walk.heading(walk.length()),
                            doing: ActivityId::idle(),
                            place: *place,
                            spot: Some(*spot),
                        },
                    });
                    now += f64::from(TURN);
                }
                (*place, *spot)
            }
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
        let stack = self.detours.entry(resident).or_default();
        stack.active = Some(Detour {
            plan: Arc::new(Plan { steps }),
            open: Some(DetourKind::Home),
        });
        stack.shelter_pending = false;
        self.detour_rev = self.detour_rev.wrapping_add(1);
    }

    /// Calls `resident` back out at `time`: walks them from home back into their scheduled day.
    /// If currently `Taken`, clears any pending shelter directive underneath so `give_back`
    /// rejoins the scheduled day directly.
    pub fn call_back(&mut self, resident: usize, time: f64) {
        if let Some(stack) = self.detours.get_mut(&resident)
            && stack.shelter_pending
        {
            stack.shelter_pending = false;
            if stack.is_empty() {
                self.detours.remove(&resident);
            }
        }
        let Some(detour) = self
            .detours
            .get(&resident)
            .and_then(|s| s.active.as_ref())
            .filter(|d| d.open == Some(DetourKind::Home))
        else {
            return;
        };
        let mut steps = detour.plan.steps.clone();
        let Some(indoors) = steps.pop() else {
            return;
        };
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
        let stack = self.detours.entry(resident).or_default();
        stack.active = Some(Detour {
            plan: Arc::new(Plan { steps }),
            open: None,
        });
        self.detour_rev = self.detour_rev.wrapping_add(1);
    }

    /// Takes `resident` out of their plan at `time` (e.g. for a staged scene or interaction).
    ///
    /// If `resident` was sent home for a storm, the home directive is preserved underneath on
    /// their [`DetourStack`] so releasing them restores shelter if the storm is still active.
    pub fn take(&mut self, resident: usize, time: f64) {
        if self.taken(resident) {
            return;
        }
        let was_sent_home = self.sent_home(resident);
        let moment = self.moment(resident, time);
        let steps = self.steps_at(resident, time);
        let (_, step) = steps.step_at(time);
        let start = step.start.min(time);
        let (kind, spot) = match &step.kind {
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
        let doing = if moment.doing.is(ActivityId::WALK) {
            ActivityId::idle()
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
                    y: moment.y,
                    storey: moment.storey,
                    facing: moment.facing,
                    doing,
                    place: moment.place,
                    spot,
                },
            },
        ];
        let stack = self.detours.entry(resident).or_default();
        stack.shelter_pending |= was_sent_home;
        stack.active = Some(Detour {
            plan: Arc::new(Plan { steps }),
            open: Some(DetourKind::Taken),
        });
        self.detour_rev = self.detour_rev.wrapping_add(1);
    }

    /// Gives `resident` back at `time`, standing at `at` and facing `facing` (or where taken).
    ///
    /// If a storm / home directive is still pending underneath on their [`DetourStack`], they
    /// hurry home from `at` and stay indoors until [`call_back`](Self::call_back); otherwise
    /// they rejoin their scheduled day smoothly.
    pub fn give_back(&mut self, resident: usize, time: f64, at: Option<(Vec2, Vec2)>) {
        let Some((detour_steps, shelter_pending)) = self.detours.get(&resident).and_then(|s| {
            let d = s
                .active
                .as_ref()
                .filter(|d| d.open == Some(DetourKind::Taken))?;
            Some((d.plan.steps.clone(), s.shelter_pending))
        }) else {
            return;
        };
        let mut steps = detour_steps;
        let Some(held) = steps.pop() else {
            return;
        };
        let StepKind::Held {
            at: was,
            y: was_y,
            storey: was_storey,
            doing,
            place,
            spot,
            ..
        } = held.kind.clone()
        else {
            return;
        };
        let leave = time.max(held.start);
        let moved = at.filter(|(at, _)| at.distance(was) > 0.1);
        let (wait, from) = if let Some((at, facing)) = moved {
            steps.push(Step {
                end: leave,
                ..held.clone()
            });
            let wait = Step {
                start: leave,
                end: f64::INFINITY,
                kind: StepKind::Held {
                    at,
                    y: was_y,
                    storey: was_storey,
                    facing,
                    doing: ActivityId::idle(),
                    place,
                    spot: None,
                },
            };
            let end_pos = End::at(at).with_storey(was_storey);
            (wait, (end_pos, None))
        } else {
            let here = spot.map(|spot| (place, spot));
            let from = here.map_or(End::at(was).with_storey(was_storey), |here| {
                end(&self.village, here)
            });
            (held, (from, here))
        };
        let turn = if self.village.activities.is_unseen(&doing) && moved.is_none() {
            0.0
        } else {
            f64::from(TURN)
        };

        if shelter_pending {
            self.restore_shelter_detour(resident, steps, wait, leave, turn, from);
            return;
        }

        let pace = f64::from(self.village.residents[resident].pace);
        let steps = self.rejoin(resident, steps, wait, leave, turn, from, pace);
        let stack = self.detours.entry(resident).or_default();
        stack.active = Some(Detour {
            plan: Arc::new(Plan { steps }),
            open: None,
        });
        stack.shelter_pending = false;
        self.detour_rev = self.detour_rev.wrapping_add(1);
    }

    fn restore_shelter_detour(
        &mut self,
        resident: usize,
        mut steps: Vec<Step>,
        wait: Step,
        leave: f64,
        turn: f64,
        from: (End, Option<(u16, u16)>),
    ) {
        let about = &self.village.residents[resident];
        let pace = f64::from(about.pace.max(about.hurry));
        let home = (about.home, 0_u16);
        let indoors = if self.village.places[usize::from(home.0)].offers_name(ActivityId::SLEEP) {
            self.village.indoors_activity()
        } else {
            ActivityId::away()
        };
        let mut now = leave;
        if from.1 != Some(home) {
            let depart = leave + turn;
            steps.push(Step {
                end: depart,
                ..wait
            });
            let walk = self.planner.navigator.walk(
                from.0,
                end(&self.village, home),
                self.village.keep_right(),
            );
            let seconds = f64::from(walk.length()) / pace;
            steps.push(Step {
                start: depart,
                end: depart + seconds,
                kind: StepKind::Go {
                    walk,
                    place: home.0,
                    spot: home.1,
                },
            });
            now = depart + seconds;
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
        let stack = self.detours.entry(resident).or_default();
        stack.active = Some(Detour {
            plan: Arc::new(Plan { steps }),
            open: Some(DetourKind::Home),
        });
        stack.shelter_pending = false;
        self.detour_rev = self.detour_rev.wrapping_add(1);
    }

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
        let today = self.plan_at(resident, leave);
        let tomorrow = self.plan_at(resident, today.steps[today.steps.len() - 1].end + 1.0);
        let (first, _) = today.step_at(leave);
        for stay in today.steps[first..].iter().chain(&tomorrow.steps) {
            let StepKind::Stay { place, spot, .. } = &stay.kind else {
                continue;
            };
            let (dest_place, spot) = (*place, *spot);
            if stay.end <= leave || stay.start > leave + day {
                continue;
            }
            if here == Some((dest_place, spot)) {
                let back = leave.max(stay.start);
                steps.push(Step { end: back, ..wait });
                return steps;
            }
            let walk = self.planner.navigator.walk(
                from,
                end(&self.village, (dest_place, spot)),
                self.village.keep_right(),
            );
            let seconds = f64::from(walk.length()) / pace;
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
                kind: StepKind::Go {
                    walk,
                    place: dest_place,
                    spot,
                },
            });
            steps.push(Step {
                start: arrive,
                end: stay.end,
                kind: stay.kind.clone(),
            });
            return steps;
        }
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
        let (at, y, storey, mut facing, doing, place, voice) = match &step.kind {
            StepKind::Go { walk, place, .. } => {
                return Moment {
                    before,
                    ..self.on_the_way(resident, &plan, number, walk, *place, into)
                };
            }
            StepKind::Held {
                at,
                y,
                storey,
                facing,
                doing,
                place,
                ..
            } => (
                *at,
                *y,
                *storey,
                *facing,
                doing.clone(),
                *place,
                Voice::Alone,
            ),
            StepKind::Stay { place, spot, doing } => {
                let stood = &self.village.places[usize::from(*place)].spots[usize::from(*spot)];
                let at = Vec2::from(stood.at);
                let y = stood.y;
                let storey = stood.storey;
                let mut facing = Vec2::from(stood.facing).normalize_or(Vec2::X);
                let mut voice = Voice::Alone;
                if self.village.activities.is_together(doing)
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
                if let Some(StepKind::Go { walk, .. }) =
                    number.checked_sub(1).map(|before| &plan.steps[before].kind)
                {
                    let from = walk.heading(walk.length());
                    turn_in = turn_seconds(from, facing);
                    let turned = smooth(into / turn_in);
                    facing = turn(from, facing, turned);
                }
                (at, y, storey, facing, doing.clone(), *place, voice)
            }
        };
        let mut turn_out = 0.0;
        if let Some(StepKind::Go { walk, .. }) = plan.steps.get(number + 1).map(|after| &after.kind)
        {
            let to = walk.heading(0.0);
            turn_out = turn_seconds(facing, to);
            let turned = smooth(1.0 - left / turn_out);
            facing = turn(facing, to, turned);
        }
        let seen = !self.village.activities.is_unseen(&doing);
        Moment {
            at,
            y,
            storey,
            facing,
            doing,
            seen,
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
        let has_3d =
            !self.village.node_heights.is_empty() || walk.heights().iter().any(|&h| h.abs() > 1e-4);
        Moment {
            at: walk.at(gone),
            y: has_3d.then(|| walk.height_at(gone)),
            storey: None,
            facing: walk.heading(gone),
            doing: ActivityId::walk(),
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

    /// Who else is in company with `resident` at `place` at `time`, queried in $O(k)$ from
    /// the pre-indexed daily social schedule.
    fn company(&mut self, resident: usize, place: u16, time: f64) -> Option<Company> {
        self.ensure_day_index(time);
        let index = self.day_index.as_ref()?;
        let stays = index.social_by_place.get(&place)?;

        let mut company = vec![resident];
        let mut spots = Vec::new();
        let mut centre = Vec2::ZERO;
        let mut together = f64::INFINITY;
        for &stay in stays {
            if stay.start > time {
                break;
            }
            if stay.resident == resident || stay.end <= time {
                continue;
            }
            if company.contains(&stay.resident) {
                continue;
            }
            let stood = Vec2::from(
                self.village.places[usize::from(place)].spots[usize::from(stay.spot)].at,
            );
            centre += stood;
            spots.push((stay.resident, stood));
            company.push(stay.resident);
            together = together.min(time - stay.start).min(stay.end - time);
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
                        format!(
                            "{} {} at {place}",
                            clock(hour),
                            self.village.activities.phrase(doing)
                        )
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
    /// One sent home goes home next.
    pub fn then(&mut self, resident: usize, time: f64) -> Option<u16> {
        let plan = self.steps_at(resident, time);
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

    /// The last time `resident` was doing `doing` at `place`, begun at or before `time`.
    pub fn last_did(
        &mut self,
        resident: usize,
        time: f64,
        doing: &ActivityId,
        place: u16,
    ) -> Option<(f64, f64)> {
        let day = f64::from(self.village.seconds_per_hour) * 24.0;
        // Check active detour first if it covers `time`, then today & yesterday's plans.
        let current = self.steps_at(resident, time);
        if let Some(found) = current.steps.iter().rev().find(|step| {
            step.start <= time
                && matches!(&step.kind, StepKind::Stay { place: at, doing: did, .. }
                    if *at == place && did == doing)
        }) {
            return Some((found.start, found.end));
        }
        [time, time - day].into_iter().find_map(|within| {
            self.plan_at(resident, within)
                .steps
                .iter()
                .rev()
                .find(|step| {
                    step.start <= time
                        && matches!(&step.kind, StepKind::Stay { place: at, doing: did, .. }
                            if *at == place && did == doing)
                })
                .map(|step| (step.start, step.end))
        })
    }

    /// Formats a human-readable description of an already-computed [`Moment`] without
    /// re-evaluating `moment()`.
    #[must_use]
    pub fn about_moment(&self, moment: &Moment) -> String {
        let place = &self.village.places[usize::from(moment.place)].name;
        if moment.doing.is(ActivityId::WALK) {
            format!("on the way to {place}")
        } else {
            format!(
                "{} at {place}",
                self.village.activities.phrase(&moment.doing)
            )
        }
    }

    /// What `resident` is about at `time`, in a few words: `"drawing water at the well"`.
    pub fn about(&mut self, resident: usize, time: f64) -> String {
        let moment = self.moment(resident, time);
        self.about_moment(&moment)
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

fn resolve_tool_holders(
    raw: HashMap<(u16, ActivityId, Option<u16>), Vec<(f64, f64, usize)>>,
) -> HashMap<(u16, ActivityId, Option<u16>), Vec<(f64, f64, usize)>> {
    let mut tool_holders = HashMap::with_capacity(raw.len());
    for (key, mut stays) in raw {
        stays.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        stays.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6 && a.2 == b.2);
        let mut winners = Vec::with_capacity(stays.len());
        let mut free_from = f64::NEG_INFINITY;
        for (start, end, who) in stays {
            if start >= free_from {
                free_from = end;
                winners.push((start, end, who));
            }
        }
        tool_holders.insert(key, winners);
    }
    tool_holders
}

fn turn_seconds(from: Vec2, to: Vec2) -> f32 {
    0.4 + (TURN - 0.4) * from.angle_to(to).abs() / std::f32::consts::PI
}

fn smooth(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

fn turn(from: Vec2, to: Vec2, share: f32) -> Vec2 {
    let angle = from.angle_to(to);
    Vec2::from_angle(angle * share).rotate(from)
}

#[cfg(test)]
mod tests;
