//! A day planned ahead.
//!
//! A person's day runs from the hour they wake to the hour they wake next, and it begins
//! and ends asleep at home. Between the two the planner picks, one after another, a task
//! their routine has open at that hour, a place for it and a spot nobody planned earlier
//! holds, and walks them there. It never picks one they could not get home from by bed.
//!
//! The plan is a function of the village, the person and the number of the day. Nothing
//! that happens in play changes it.

use std::{collections::HashMap, sync::Arc};

use glam::Vec2;

use ashlar_people_nav::{End, KEEP_RIGHT, Navigator, Walk};

use crate::village::{Activity, Resident, Village, Where};

/// What one step of a plan is.
#[derive(Clone, Debug, PartialEq)]
pub enum StepKind {
    /// At a spot of a place, doing something.
    Stay {
        /// The place.
        place: u16,
        /// The spot of it.
        spot: u16,
        /// What.
        doing: Activity,
    },
    /// On the way to a spot of a place.
    Go {
        /// The walk.
        walk: Walk,
        /// The place walked to.
        place: u16,
        /// The spot of it.
        spot: u16,
    },
    /// Out of the plan: held by something in play where they were taken, as they were.
    /// A plan never has this step; only what [`Life::take`](crate::Life::take) puts in
    /// place of one does.
    Held {
        /// Where they stand, world `[x, z]`.
        at: Vec2,
        /// Which way they face.
        facing: Vec2,
        /// What they are doing: what they were at when taken, or standing about.
        doing: Activity,
        /// The place they were at, or on their way to.
        place: u16,
        /// The spot of it they stand at, if they stand at one.
        spot: Option<u16>,
    },
}

/// One step of a plan: what, and from when to when, in seconds since the first midnight.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// When it starts.
    pub start: f64,
    /// When it ends, which is when the next starts.
    pub end: f64,
    /// What it is.
    pub kind: StepKind,
}

impl Step {
    /// What the person is doing in the step.
    #[must_use]
    pub const fn doing(&self) -> Activity {
        match self.kind {
            StepKind::Stay { doing, .. } | StepKind::Held { doing, .. } => doing,
            StepKind::Go { .. } => Activity::Walk,
        }
    }

    /// The place the step is at, or goes to.
    #[must_use]
    pub const fn place(&self) -> u16 {
        match self.kind {
            StepKind::Stay { place, .. }
            | StepKind::Go { place, .. }
            | StepKind::Held { place, .. } => place,
        }
    }

    /// How long it lasts, seconds.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a step is minutes long, whatever the day it is in"
    )]
    pub fn seconds(&self) -> f32 {
        (self.end - self.start) as f32
    }
}

/// One person's day, from waking to waking.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The steps, each starting where the last ended.
    pub steps: Vec<Step>,
}

impl Plan {
    /// The step under way at `time`, and its number.
    #[must_use]
    pub fn step_at(&self, time: f64) -> (usize, &Step) {
        let at = self
            .steps
            .partition_point(|step| step.end <= time)
            .min(self.steps.len() - 1);
        (at, &self.steps[at])
    }
}

/// A small generator of repeatable numbers.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from 0 up to, not including, 1.
    #[allow(
        clippy::cast_precision_loss,
        reason = "24 bits of the draw, which an f32 holds exactly"
    )]
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1_u64 << 24) as f32
    }
}

/// Mixes `value` into a number that looks nothing like it.
pub(crate) fn scramble(value: u64) -> u64 {
    Dice(value).next()
}

/// One stop of something the planner could have a person do: the walk there, the spot,
/// and how long they stay.
struct Leg {
    walk: Walk,
    place: u16,
    spot: u16,
    seconds: f64,
}

/// Something the planner could have a person do next: one stop, or a round of them.
struct Choice {
    task: usize,
    legs: Vec<Leg>,
    weight: f32,
}

/// Every plan made so far, and what it takes to make another.
pub(crate) struct Planner {
    pub(crate) navigator: Box<dyn Navigator>,
    plans: HashMap<(usize, i64), Arc<Plan>>,
}

impl Planner {
    pub(crate) fn new(navigator: Box<dyn Navigator>) -> Self {
        Self {
            navigator,
            plans: HashMap::new(),
        }
    }

    /// Forgets every plan but those of the days in `keep`.
    pub(crate) fn forget(&mut self, keep: std::ops::RangeInclusive<i64>) {
        self.plans.retain(|(_, day), _| keep.contains(day));
    }

    /// The plan of `resident` for their day number `day`.
    pub(crate) fn plan(&mut self, village: &Village, resident: usize, day: i64) -> Arc<Plan> {
        if let Some(plan) = self.plans.get(&(resident, day)) {
            return Arc::clone(plan);
        }
        let plan = Arc::new(self.make(village, resident, day));
        self.plans.insert((resident, day), Arc::clone(&plan));
        plan
    }

    /// Whether somebody planned before `resident` stands at the spot between two times.
    fn taken(
        &mut self,
        village: &Village,
        resident: usize,
        (place, spot): (u16, u16),
        (from, until): (f64, f64),
    ) -> bool {
        for other in 0..resident {
            let first = day_of(village, &village.residents[other], from);
            let last = day_of(village, &village.residents[other], until);
            for day in first..=last {
                let plan = self.plan(village, other, day);
                let held = plan.steps.iter().any(|step| {
                    step.start < until
                        && step.end > from
                        && matches!(step.kind, StepKind::Stay { place: p, spot: s, doing }
                            if p == place && s == spot && !doing.unseen())
                });
                if held {
                    return true;
                }
            }
        }
        false
    }

    /// Whether somebody planned before `resident` is in company at the place for some of
    /// the time between two times.
    fn company_at(
        &mut self,
        village: &Village,
        resident: usize,
        place: u16,
        (from, until): (f64, f64),
    ) -> bool {
        for other in 0..resident {
            let first = day_of(village, &village.residents[other], from);
            let last = day_of(village, &village.residents[other], until);
            for day in first..=last {
                let plan = self.plan(village, other, day);
                let there = plan.steps.iter().any(|step| {
                    step.start < until
                        && step.end > from
                        && matches!(step.kind, StepKind::Stay { place: p, doing, .. }
                            if p == place && doing.together())
                });
                if there {
                    return true;
                }
            }
        }
        false
    }

    /// Metres from a spot to where `task` is done: the resident's home, or the nearest
    /// of the places it can be done at. Nothing for a task done anywhere.
    fn way_to(
        &self,
        village: &Village,
        task: &crate::village::Task,
        resident: &Resident,
        from: (u16, u16),
        lane: f32,
    ) -> f64 {
        let to: Vec<u16> = match task.at {
            Where::Home => vec![resident.home],
            Where::Work | Where::Round => resident.work.clone(),
            Where::Anywhere => Vec::new(),
        };
        to.into_iter()
            .filter_map(|place| {
                let spots = &village.places[usize::from(place)].spots;
                let spot = spots.iter().position(|s| s.doing.contains(&task.doing))?;
                let walk = self.walk_between(village, from, (place, place_index(spot)), lane);
                Some(f64::from(walk.length()))
            })
            .fold(None, |least: Option<f64>, metres| {
                Some(least.map_or(metres, |least| least.min(metres)))
            })
            .unwrap_or(0.0)
    }

    pub(crate) fn walk_between(
        &self,
        village: &Village,
        from: (u16, u16),
        to: (u16, u16),
        lane: f32,
    ) -> Walk {
        self.navigator
            .walk(end(village, from), end(village, to), lane)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one pass over a day, whose steps share the clock, the place and the tally"
    )]
    fn make(&mut self, village: &Village, index: usize, day: i64) -> Plan {
        let resident = &village.residents[index];
        let hour = f64::from(village.seconds_per_hour);
        let minute = hour / 60.0;
        let pace = f64::from(resident.pace);
        let start = day_start(village, resident, day);
        let end = start + 24.0 * hour;
        let bed = start + f64::from(resident.routine.awake()) * hour;
        #[allow(
            clippy::cast_sign_loss,
            reason = "the day's number is only mixed into a seed"
        )]
        let mut dice = Dice(scramble(resident.seed) ^ scramble(day as u64));
        // People who share a way do not walk in one line: each has a lane of their own.
        // In a narrow place the lanes are as much closer together as they are nearer the way.
        let keep = village.keep_right();
        let lane = keep + (dice.unit() - 0.5) * 0.5 * (keep / KEEP_RIGHT);
        let home = (resident.home, 0_u16);

        let home_place = &village.places[usize::from(home.0)];
        // Somebody whose home is the road out of the village is away, not asleep.
        let night = if home_place.offers(Activity::Sleep) {
            Activity::Sleep
        } else {
            Activity::Away
        };
        // What they do at home when there is nothing else to.
        let indoors = if night == Activity::Sleep {
            Activity::Housework
        } else {
            Activity::Away
        };

        let mut steps: Vec<Step> = Vec::new();
        let mut now = start;
        let mut here = home;
        let mut done = vec![0_u8; resident.routine.tasks.len()];
        let mut last = None;

        // Nobody is out of the door the minute they wake.
        let rising = f64::from(dice.unit()) * 25.0 * minute;
        steps.push(Step {
            start: now,
            end: now + rising,
            kind: StepKind::Stay {
                place: home.0,
                spot: home.1,
                doing: indoors,
            },
        });
        now += rising;

        // A day of very short tasks still ends.
        for _ in 0..200 {
            let share = dice.unit();
            #[allow(
                clippy::cast_possible_truncation,
                reason = "an hour of the day, under 24"
            )]
            let hour_now = ((now / hour).rem_euclid(24.0)) as f32;
            let open = |number: usize| {
                let task = &resident.routine.tasks[number];
                task.times == 0 || done[number] < task.times
            };
            // What has to be done later today, and the latest it can be begun. Nothing
            // picked now may run past that.
            let coming: Vec<(usize, f64, f64)> = resident
                .routine
                .tasks
                .iter()
                .enumerate()
                .filter(|(number, task)| task.must && open(*number) && !task.open_at(hour_now))
                .map(|(number, task)| {
                    let opens = now + f64::from((task.from - hour_now).rem_euclid(24.0)) * hour;
                    // It is begun by the hour it closes, and early enough to be done by bed.
                    let closes = (opens
                        + f64::from((task.until - task.from).rem_euclid(24.0)) * hour)
                        .min(bed - f64::from(task.minutes[0]) * minute - 30.0);
                    (number, opens, closes)
                })
                .filter(|&(_, opens, _)| opens < bed)
                .collect();
            let mut choices: Vec<Choice> = Vec::new();
            for (number, task) in resident.routine.tasks.iter().enumerate() {
                if !task.open_at(hour_now) || !open(number) {
                    continue;
                }
                let shortest = f64::from(task.minutes[0]) * minute;
                let longest = f64::from(task.minutes[1]) * minute;
                if task.at == Where::Round {
                    // Every place of their work that takes it, in the order that walks least.
                    let mut left: Vec<(u16, u16)> = resident
                        .work
                        .iter()
                        .filter_map(|&place| {
                            let spots = &village.places[usize::from(place)].spots;
                            let spot = spots.iter().position(|s| s.doing.contains(&task.doing))?;
                            Some((place, place_index(spot)))
                        })
                        .collect();
                    let seconds = shortest + (longest - shortest) * f64::from(share);
                    let mut legs = Vec::new();
                    let (mut from, mut spent) = (here, 0.0);
                    let first: Vec<f32> = left
                        .iter()
                        .map(|&to| self.walk_between(village, here, to, lane).length())
                        .collect();
                    let between: Vec<Vec<f32>> = left
                        .iter()
                        .map(|&a| {
                            left.iter()
                                .map(|&b| self.walk_between(village, a, b, lane).length())
                                .collect()
                        })
                        .collect();
                    let order = shortest_round(&first, &between);
                    left = order.iter().map(|&k| left[k]).collect();
                    for to in left {
                        let walk = self.walk_between(village, from, to, lane);
                        spent += f64::from(walk.length()) / pace + seconds;
                        legs.push(Leg {
                            walk,
                            place: to.0,
                            spot: to.1,
                            seconds,
                        });
                        from = to;
                    }
                    let back =
                        f64::from(self.walk_between(village, from, home, lane).length()) / pace;
                    if !legs.is_empty() && now + spent + back <= bed {
                        choices.push(Choice {
                            task: number,
                            legs,
                            weight: task.weight,
                        });
                    }
                    continue;
                }
                let places: Vec<u16> = match task.at {
                    Where::Home => vec![resident.home],
                    Where::Work | Where::Round => resident.work.clone(),
                    Where::Anywhere => (0..village.places.len()).map(place_index).collect(),
                };
                let before = choices.len();
                for place in places {
                    let spots = &village.places[usize::from(place)].spots;
                    // Somebody who can do the next thing where they stand does not shuffle
                    // over to the spot beside it.
                    let stays =
                        here.0 == place && spots[usize::from(here.1)].doing.contains(&task.doing);
                    for (spot, _) in spots.iter().enumerate().filter(|(number, spot)| {
                        spot.doing.contains(&task.doing)
                            && (!stays || *number == usize::from(here.1))
                    }) {
                        let to = (place, place_index(spot));
                        let walk = self.walk_between(village, here, to, lane);
                        let there = f64::from(walk.length()) / pace;
                        let back =
                            f64::from(self.walk_between(village, to, home, lane).length()) / pace;
                        let mut room = bed - now - there - back;
                        if !task.must {
                            // And they are away again in time for what has to be done.
                            for &(due, _, closes) in &coming {
                                let on = self.way_to(
                                    village,
                                    &resident.routine.tasks[due],
                                    resident,
                                    to,
                                    lane,
                                ) / pace;
                                room = room.min(closes - on - now - there);
                            }
                        }
                        if room < shortest {
                            continue;
                        }
                        let longest = longest.min(room);
                        let seconds = shortest + (longest - shortest) * f64::from(share);
                        let arrive = now + there;
                        if !task.doing.unseen()
                            && self.taken(
                                village,
                                index,
                                to,
                                (arrive - 2.0, arrive + seconds + 2.0),
                            )
                        {
                            continue;
                        }
                        // The same again straight away is rare, and a long walk is a
                        // reason to do something nearer.
                        let again = if last == Some(number) { 0.05 } else { 1.0 };
                        let variety = 1.0 / (1.0 + 2.0 * f32::from(done[number]));
                        #[allow(clippy::cast_possible_truncation, reason = "seconds of a walk")]
                        let near = 1.0 / (1.0 + there as f32 / 90.0);
                        // Company draws company: a stall with its keeper at it, a
                        // green with somebody on it.
                        let drawn = if task.doing.together()
                            && self.company_at(village, index, place, (arrive, arrive + seconds))
                        {
                            5.0
                        } else {
                            1.0
                        };
                        choices.push(Choice {
                            task: number,
                            legs: vec![Leg {
                                walk,
                                place: to.0,
                                spot: to.1,
                                seconds,
                            }],
                            weight: task.weight * again * variety * near * drawn,
                        });
                    }
                }
                // A task with many spots to do it at is no likelier for that.
                #[allow(clippy::cast_precision_loss, reason = "a handful of spots")]
                let spots = (choices.len() - before).max(1) as f32;
                for choice in &mut choices[before..] {
                    choice.weight /= spots;
                }
            }
            // What has to be done is done before anything else that is open.
            if choices
                .iter()
                .any(|choice| resident.routine.tasks[choice.task].must)
            {
                choices.retain(|choice| resident.routine.tasks[choice.task].must);
            }
            let total: f32 = choices.iter().map(|choice| choice.weight).sum();
            if choices.is_empty() || total <= 0.0 {
                // Nothing is open this hour, or nothing fits before what has to be done.
                let soon = coming
                    .iter()
                    .map(|&(_, opens, _)| opens - now)
                    .fold(f64::INFINITY, f64::min);
                if soon <= 60.0 * minute && here != home {
                    // It is not worth going home for: they stand where they are.
                    let wait = soon.clamp(1.0, 15.0 * minute);
                    stay(&mut steps, now, now + wait, here, Activity::Idle);
                    now += wait;
                    last = None;
                    continue;
                }
                // They wait at home, if there is the time left to go and wait.
                let wait = soon.clamp(1.0, 15.0 * minute);
                let back = if here == home {
                    None
                } else {
                    Some(self.walk_between(village, here, home, lane))
                };
                let walking = back
                    .as_ref()
                    .map_or(0.0, |walk| f64::from(walk.length()) / pace);
                if now + walking + wait >= bed {
                    break;
                }
                if let Some(walk) = back {
                    steps.push(Step {
                        start: now,
                        end: now + walking,
                        kind: StepKind::Go {
                            walk,
                            place: home.0,
                            spot: home.1,
                        },
                    });
                    now += walking;
                    here = home;
                }
                stay(&mut steps, now, now + wait, home, indoors);
                now += wait;
                last = None;
                continue;
            }
            let mut draw = dice.unit() * total;
            let mut picked = choices.len() - 1;
            for (at, choice) in choices.iter().enumerate() {
                if draw < choice.weight {
                    picked = at;
                    break;
                }
                draw -= choice.weight;
            }
            let choice = choices.swap_remove(picked);
            let doing = resident.routine.tasks[choice.task].doing;
            for leg in choice.legs {
                let to = (leg.place, leg.spot);
                if to != here {
                    let seconds = f64::from(leg.walk.length()) / pace;
                    steps.push(Step {
                        start: now,
                        end: now + seconds,
                        kind: StepKind::Go {
                            walk: leg.walk,
                            place: to.0,
                            spot: to.1,
                        },
                    });
                    now += seconds;
                }
                stay(&mut steps, now, now + leg.seconds, to, doing);
                now += leg.seconds;
                here = to;
            }
            done[choice.task] = done[choice.task].saturating_add(1);
            last = Some(choice.task);
        }

        if here != home {
            let walk = self.walk_between(village, here, home, lane);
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
        if now < bed {
            stay(&mut steps, now, bed, home, indoors);
            now = bed;
        }
        stay(&mut steps, now, end.max(now), home, night);
        Plan { steps }
    }
}

/// The end of a walk at a spot of a place: where it is, and the node it is reached by.
pub(crate) fn end(village: &Village, (place, spot): (u16, u16)) -> End {
    let place = &village.places[usize::from(place)];
    let spot = &place.spots[usize::from(spot)];
    End::by(Vec2::from(spot.at), spot.node.unwrap_or(place.node))
}

/// Adds a stay to `steps`, or lengthens the last when it is the same thing at the same spot.
fn stay(steps: &mut Vec<Step>, start: f64, end: f64, at: (u16, u16), doing: Activity) {
    if let Some(Step {
        end: last_end,
        kind:
            StepKind::Stay {
                place,
                spot,
                doing: last,
            },
        ..
    }) = steps.last_mut()
        && (*place, *spot, *last) == (at.0, at.1, doing)
    {
        *last_end = end;
        return;
    }
    steps.push(Step {
        start,
        end,
        kind: StepKind::Stay {
            place: at.0,
            spot: at.1,
            doing,
        },
    });
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a village's places and a place's spots are counted in a u16, and checked to be when it is read"
)]
const fn place_index(index: usize) -> u16 {
    index as u16
}

/// When day number `day` of `resident` starts: the hour they wake.
pub(crate) fn day_start(village: &Village, resident: &Resident, day: i64) -> f64 {
    let hour = f64::from(village.seconds_per_hour);
    #[allow(clippy::cast_precision_loss, reason = "a count of days")]
    let days = day as f64;
    (days * 24.0 + f64::from(resident.routine.wake)) * hour
}

/// The number of the day of `resident` that `time` falls in.
pub(crate) fn day_of(village: &Village, resident: &Resident, time: f64) -> i64 {
    let hour = f64::from(village.seconds_per_hour);
    #[allow(clippy::cast_possible_truncation, reason = "a count of days")]
    let day = ((time / hour - f64::from(resident.routine.wake)) / 24.0).floor() as i64;
    day
}

/// The most places a round is ordered exactly for; past it the nearest is taken next.
const ROUND_EXACT: usize = 7;

/// The order to visit every place in that walks least: `first[k]` is the way from where
/// one stands to place `k`, and `between[a][b]` the way from `a` to `b`.
///
/// Taking the nearest next starts a round in its middle when one lives beside it, and
/// leaves the far end for last. Up to [`ROUND_EXACT`] places every order is tried.
fn shortest_round(first: &[f32], between: &[Vec<f32>]) -> Vec<usize> {
    fn walk(
        order: &mut Vec<usize>,
        length: f32,
        first: &[f32],
        between: &[Vec<f32>],
        best: &mut (f32, Vec<usize>),
    ) {
        if length >= best.0 {
            return;
        }
        if order.len() == first.len() {
            *best = (length, order.clone());
            return;
        }
        for to in 0..first.len() {
            if order.contains(&to) {
                continue;
            }
            let step = order.last().map_or(first[to], |&from| between[from][to]);
            order.push(to);
            walk(order, length + step, first, between, best);
            order.pop();
        }
    }
    let count = first.len();
    if count > ROUND_EXACT {
        let mut left: Vec<usize> = (0..count).collect();
        let mut order = Vec::with_capacity(count);
        let mut from: Option<usize> = None;
        while !left.is_empty() {
            let way = |to: usize| from.map_or(first[to], |from| between[from][to]);
            let nearest = (0..left.len())
                .min_by(|&a, &b| way(left[a]).total_cmp(&way(left[b])))
                .expect("there is a place left");
            let to = left.swap_remove(nearest);
            order.push(to);
            from = Some(to);
        }
        return order;
    }
    let mut best = (f32::INFINITY, Vec::new());
    walk(&mut Vec::new(), 0.0, first, between, &mut best);
    best.1
}
