//! A villager's plan, read each frame and written as their drive, with data-driven clip
//! tables and smooth local ORCA crowd steering.

use std::collections::HashMap;

use ashlar_bevy::prelude::AshlarClock;
use ashlar_people_bevy::{
    Claims, Leaving, LookAt, Motion, PersonBuild, PersonClips, PersonDrive, PersonRig,
    PersonSpawned, anim::Side,
};
use ashlar_people_life::{
    ActivityId, ActivityTable, Gait, Moment, SAY, Voice,
    nav::{CrowdAgent, avoid_velocity},
};
use bevy::prelude::*;

use crate::{Footing, LifeClock, LifeSettings, Presence, VillageLife};

/// The name the plan drives by. A villager whose top [claim](Claims) is anybody else's
/// is out of their plan.
pub const LIFE: &str = "life";

/// Resolves the candidate animation clips for `doing` and `voice` from the settlement's
/// data-driven [`ActivityTable`].
#[must_use]
pub fn clips_for_table(table: &ActivityTable, doing: &ActivityId, voice: Voice) -> Vec<String> {
    if let Some(def) = table.get(doing) {
        match voice {
            Voice::Speaking if !def.speak_clips.is_empty() => return def.speak_clips.clone(),
            Voice::Speaking if def.together => return vec!["talk".to_owned(), "idle".to_owned()],
            Voice::Listening if !def.listen_clips.is_empty() => return def.listen_clips.clone(),
            Voice::Listening if def.together => {
                return vec!["listen".to_owned(), "idle".to_owned()];
            }
            _ => {}
        }
        if !def.clips.is_empty() {
            return def.clips.clone();
        }
    }
    vec!["idle".to_owned()]
}

/// A clip played once, forwards or backwards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Played {
    /// The clip's name.
    pub clip: String,
    /// Whether it plays from its last frame to its first.
    pub backwards: bool,
}

impl Played {
    /// `clip` played from its first frame to its last.
    #[must_use]
    pub fn forwards(clip: impl Into<String>) -> Self {
        Self {
            clip: clip.into(),
            backwards: false,
        }
    }

    /// `clip` played from its last frame to its first.
    #[must_use]
    pub fn backwards(clip: impl Into<String>) -> Self {
        Self {
            clip: clip.into(),
            backwards: true,
        }
    }
}

/// The clips played once to open a stay and to close it: sitting down before a spell on
/// a bench and getting up after, picking a tool up before work and putting it down after.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bracket {
    /// Played once as the stay begins, after any turn into it.
    pub begin: Option<Played>,
    /// Played once as it ends, before any turn out of it.
    pub end: Option<Played>,
}

impl Bracket {
    /// No clip either side.
    pub const NONE: Self = Self {
        begin: None,
        end: None,
    };
}

/// Resolves opening and closing bracket clips for `doing` from the settlement's
/// [`ActivityTable`], falling back to the standard tool pick-up / put-down bracket when
/// `tool` is `true`.
#[must_use]
pub fn brackets_for_table(table: &ActivityTable, doing: &ActivityId, tool: bool) -> Bracket {
    if let Some(def) = table.get(doing)
        && (def.begin_clip.is_some() || def.end_clip.is_some())
    {
        return Bracket {
            begin: def.begin_clip.as_ref().map(|p| Played {
                clip: p.clip.clone(),
                backwards: p.backwards,
            }),
            end: def.end_clip.as_ref().map(|p| Played {
                clip: p.clip.clone(),
                backwards: p.backwards,
            }),
        };
    }
    if tool {
        return Bracket {
            begin: Some(Played::backwards("put-down")),
            end: Some(Played::forwards("put-down")),
        };
    }
    Bracket::NONE
}

/// Seconds over which a tool goes from where it lies into the hands that have come down to
/// it, and back.
pub const GRASP: f32 = 0.15;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Once {
    pub(crate) clip: String,
    pub(crate) lasts: f32,
    pub(crate) reach: f32,
    pub(crate) backwards: bool,
}

impl Once {
    fn shown(&self, into: f32) -> f32 {
        if self.backwards {
            self.lasts - into
        } else {
            into
        }
    }

    fn lowest(&self) -> f32 {
        if self.backwards {
            self.lasts - self.reach
        } else {
            self.reach
        }
    }
}

fn grasped(since: f32) -> f32 {
    let x = (since / GRASP).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Phase {
    pub(crate) clip: String,
    pub(crate) time: f32,
    pub(crate) leaving: Option<Leaving>,
    pub(crate) grasp: f32,
}

pub(crate) fn bracketed(
    moment: &Moment,
    stay: &str,
    seconds: f32,
    (begin, end): (Option<&Once>, Option<&Once>),
    fade: f32,
) -> Option<Phase> {
    if begin.is_none() && end.is_none() {
        return None;
    }
    let length = moment.into + moment.left;
    let start = moment.turn_in;
    let stop = length - moment.turn_out;
    let opens = begin.map_or(0.0, |once| once.lasts);
    let closes = end.map_or(0.0, |once| once.lasts);
    if stop - start < opens + closes + 2.0 * fade {
        return None;
    }
    let t = moment.into;
    if let Some(once) = begin
        && t < start + once.lasts
    {
        let into = (t - start).max(0.0);
        return Some(Phase {
            clip: once.clip.clone(),
            time: once.shown(into),
            leaving: None,
            grasp: grasped(into - once.lowest()),
        });
    }
    if let Some(once) = end
        && t >= stop - once.lasts
    {
        let into = (t - (stop - once.lasts)).min(once.lasts);
        return Some(Phase {
            clip: once.clip.clone(),
            time: once.shown(into),
            leaving: (into < fade).then(|| Leaving {
                clip: stay.to_owned(),
                time: seconds,
                progress: into / fade,
            }),
            grasp: grasped(once.lowest() - into),
        });
    }
    let since = t - (start + opens);
    Some(Phase {
        clip: stay.to_owned(),
        time: seconds,
        leaving: begin.and_then(|once| {
            (since < fade).then(|| Leaving {
                clip: once.clip.clone(),
                time: once.shown(once.lasts),
                progress: since / fade,
            })
        }),
        grasp: 1.0,
    })
}

/// A resident of the settlement, on their person's root.
#[derive(Component, Clone, Debug)]
#[require(PersonDrive, Claims)]
pub struct Villager {
    /// Which of the settlement's residents they are.
    pub index: usize,
    /// What they are, in a word: `"smallholder"`, `"engineer"`.
    pub calling: String,
    /// What they are about, in words: `"hoeing at the field"`.
    pub about: String,
    /// Where they go next, in words, when they go anywhere.
    pub then: Option<String>,
    doing: Option<(ActivityId, u16)>,
    gait: Option<String>,
    run: Option<String>,
    behind: f32,
    stopped: f32,
    steer: Steer,
    taken: bool,
    handed: Option<(String, f32, f32)>,
    last: Option<(String, f32)>,
    grasp: f32,
    reaches: Vec<(String, f32)>,
    far_hands: Vec<(String, Side)>,
    far_hand: Option<Side>,
}

impl Villager {
    /// Resident number `index`, a `calling` by trade, with no clips yet.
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
            steer: Steer::NONE,
            taken: false,
            handed: None,
            last: None,
            grasp: 0.0,
            reaches: Vec::new(),
            far_hands: Vec::new(),
            far_hand: None,
        }
    }

    /// What they are doing where they can be seen, and at which place.
    #[must_use]
    pub fn doing(&self) -> Option<(&ActivityId, u16)> {
        self.doing.as_ref().map(|(act, place)| (act, *place))
    }

    /// Whether the tool of what they are doing is currently in their hands.
    #[must_use]
    pub fn holding(&self) -> bool {
        self.grasp > 0.0
    }

    /// How far the tool has moved from where it lies into their hands, 0 to 1.
    #[must_use]
    pub const fn grasp(&self) -> f32 {
        self.grasp
    }

    /// Which hand the head of a two-handed tool goes past while they hold it.
    #[must_use]
    pub const fn far_hand(&self) -> Option<Side> {
        self.far_hand
    }

    /// Their own time at `now`: the settlement's, less what they are behind it.
    #[must_use]
    pub fn time(&self, now: f64) -> f64 {
        now - f64::from(self.behind)
    }
}

pub(crate) fn learn_gait(
    settings: Res<LifeSettings>,
    mut people: Query<(&PersonClips, Option<&PersonRig>, &mut Villager), Added<PersonClips>>,
) {
    for (clips, rig, mut villager) in &mut people {
        villager.reaches = clips
            .0
            .clips()
            .iter()
            .filter(|clip| !clip.looped)
            .map(|clip| {
                let reach = rig.map_or(clip.duration * 0.5, |rig| clip.lowest_hand(&rig.0));
                (clip.name.clone(), reach)
            })
            .collect();
        villager.far_hands = rig.map_or_else(Vec::new, |rig| {
            clips
                .0
                .clips()
                .iter()
                .map(|clip| (clip.name.clone(), clip.far_hand(&rig.0)))
                .collect()
        });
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
        villager.gait = travels(false).or_else(|| villager.run.clone());
    }
}

fn resolve_clips(
    table: &ActivityTable,
    doing: &ActivityId,
    voice: Voice,
    settings: &LifeSettings,
) -> Vec<String> {
    if let Some(custom) = settings.clips {
        custom(table, doing, voice)
    } else {
        clips_for_table(table, doing, voice)
    }
}

fn resolve_bracket(
    table: &ActivityTable,
    doing: &ActivityId,
    tool: bool,
    settings: &LifeSettings,
) -> Bracket {
    if let Some(custom) = settings.brackets {
        custom(table, doing, tool)
    } else {
        brackets_for_table(table, doing, tool)
    }
}

fn first_held(clips: &PersonClips, wanted: &[String]) -> String {
    wanted
        .iter()
        .find(|name| clips.0.get(name).is_some())
        .cloned()
        .unwrap_or_else(|| "idle".to_owned())
}

fn clip_at(
    moment: &Moment,
    table: &ActivityTable,
    clips: &PersonClips,
    gait: Option<&str>,
    settings: &LifeSettings,
) -> String {
    if moment.doing.is(ActivityId::WALK) {
        return gait.unwrap_or("idle").to_owned();
    }
    let wanted = resolve_clips(table, &moment.doing, moment.voice, settings);
    first_held(clips, &wanted)
}

fn once(clips: &PersonClips, reaches: &[(String, f32)], played: &Played) -> Option<Once> {
    let clip = clips.0.get(&played.clip).filter(|clip| !clip.looped)?;
    let reach = reaches
        .iter()
        .find(|(name, _)| name == &played.clip)
        .map_or(clip.duration * 0.5, |(_, reach)| *reach);
    Some(Once {
        clip: played.clip.clone(),
        lasts: clip.duration,
        reach,
        backwards: played.backwards,
    })
}

fn phase_of(
    moment: &Moment,
    table: &ActivityTable,
    tool: bool,
    clips: &PersonClips,
    reaches: &[(String, f32)],
    seconds: f32,
    settings: &LifeSettings,
) -> Option<Phase> {
    if moment.doing.is(ActivityId::WALK) || !moment.seen {
        return None;
    }
    let bracket = resolve_bracket(table, &moment.doing, tool, settings);
    let wanted = resolve_clips(table, &moment.doing, moment.voice, settings);
    let stay = first_held(clips, &wanted);
    let begin = bracket
        .begin
        .as_ref()
        .and_then(|played| once(clips, reaches, played));
    let end = bracket
        .end
        .as_ref()
        .and_then(|played| once(clips, reaches, played));
    bracketed(
        moment,
        &stay,
        seconds,
        (begin.as_ref(), end.as_ref()),
        settings.fade,
    )
}

fn walk_at(
    moment: &Moment,
    gait: Option<&str>,
    clips: &PersonClips,
    fade: f32,
    before: impl FnOnce(f32) -> Moment,
) -> (String, f32, bool, Option<Leaving>) {
    let Some(gait) = gait else {
        return ("idle".to_owned(), moment.into, false, None);
    };
    let end = |which: &str| {
        let name = format!("{gait}-{which}");
        clips
            .0
            .get(&name)
            .filter(|clip| !clip.looped)
            .map(|clip| (name, clip.duration))
    };
    let even = (gait.to_owned(), moment.walked, true, None);
    match moment.gait {
        Gait::Even => even,
        Gait::SettingOut(seconds) => {
            end("start").map_or(even, |(start, _)| (start, seconds, false, None))
        }
        Gait::Striding { metres, since } => {
            let leaving = since.filter(|since| *since < fade).and_then(|since| {
                end("start").map(|(start, lasts)| Leaving {
                    clip: start,
                    time: lasts,
                    progress: since / fade,
                })
            });
            (gait.to_owned(), metres, true, leaving)
        }
        Gait::Stopping(seconds) => end("stop").map_or(even, |(stop, _)| {
            let leaving = (seconds < fade).then(|| {
                let looped = match before(seconds).gait {
                    Gait::Striding { metres, .. } => metres,
                    _ => moment.walked,
                };
                Leaving {
                    clip: gait.to_owned(),
                    time: travelled(clips, gait, looped),
                    progress: seconds / fade,
                }
            });
            (stop, seconds, false, leaving)
        }),
    }
}

fn travelled(clips: &PersonClips, clip: &str, metres: f32) -> f32 {
    let speed = clips.0.get(clip).map_or(0.0, |clip| clip.speed);
    if speed > 1e-3 { metres / speed } else { metres }
}

fn in_the_way(at: Vec2, heading: Vec2, feet: Vec3, settings: &LifeSettings) -> bool {
    let ahead = at + heading * settings.way_ahead;
    Vec2::new(feet.x, feet.z).distance(ahead) < settings.way_clear
}

/// A walker's radius for crowd steering: [`LifeSettings::avoid_radius`] for one of the
/// default build, and as much more as their [`PersonBuild::half_width`] is past its.
/// Nothing when steering is off.
fn avoid_radius(settings: &LifeSettings, build: Option<&PersonBuild>) -> f32 {
    if settings.avoid_radius <= 0.0 {
        return 0.0;
    }
    let wider = PersonBuild::or_person(build).half_width - PersonBuild::PERSON.half_width;
    (settings.avoid_radius + wider).max(0.05)
}

/// Two people further apart than this up or down, metres, are on different storeys and
/// do not steer round one another.
const STOREY_APART: f32 = 1.2;

/// How fast an offset or a turn crowd steering gave somebody goes back to nothing once
/// they are not steering: a share of e to the minus this, each second.
const EASE_BACK: f32 = 3.0;

/// How far crowd steering has taken a walker off their planned line, which way it has
/// turned them from the plan's facing, and how fast it had them going.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Steer {
    offset: Vec2,
    turn: f32,
    velocity: Vec2,
}

/// Where steering puts somebody this frame, and how far forward it let a walker go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Steered {
    at: Vec2,
    facing: Vec2,
    progress: Option<f32>,
}

impl Steer {
    const NONE: Self = Self {
        offset: Vec2::ZERO,
        turn: 0.0,
        velocity: Vec2::ZERO,
    };

    /// [`step_among`](Self::step_among) where the ways know no walls.
    #[cfg(test)]
    pub(crate) fn step(
        &mut self,
        moment: &Moment,
        neighbours: Option<&[CrowdAgent]>,
        facing_now: Vec2,
        dt: f32,
        settings: &LifeSettings,
    ) -> Steered {
        self.step_among(
            moment,
            (neighbours, None),
            facing_now,
            dt,
            (settings, settings.avoid_radius),
        )
    }

    /// One frame of `dt` seconds. A walker given `neighbours` steers round them; anybody
    /// else keeps what steering gave them and loses it by degrees, so nobody jumps back
    /// onto their plan when a walk ends or the day stops.
    ///
    /// `walls` are the walls near the walker where the ways know where theirs are. Steering
    /// keeps the walker off them, and takes them up to 2.5 of their `radius` off their
    /// line as long as it keeps them clear of every wall. Where the ways know no walls,
    /// `None`, a walker is kept within [`LifeSettings::avoid_most`] of their line.
    pub(crate) fn step_among(
        &mut self,
        moment: &Moment,
        (neighbours, walls): (Option<&[CrowdAgent]>, Option<&[(Vec2, Vec2)]>),
        facing_now: Vec2,
        dt: f32,
        (settings, radius): (&LifeSettings, f32),
    ) -> Steered {
        let planned = moment.facing.normalize_or(Vec2::X);
        let Some(neighbours) = neighbours else {
            let decay = (-dt * EASE_BACK).exp();
            self.offset *= decay;
            self.turn *= decay;
            self.velocity = Vec2::ZERO;
            return Steered {
                at: moment.at + self.offset,
                facing: Vec2::from_angle(self.turn).rotate(planned),
                progress: None,
            };
        };
        let me = CrowdAgent::walker(moment.at + self.offset, self.velocity, radius);
        let wanted = planned * moment.pace - self.offset * 1.5;
        let safe = avoid_velocity(
            me,
            wanted,
            neighbours,
            walls.unwrap_or_default(),
            &settings.avoidance,
        );
        self.velocity = safe;
        let forward = safe.dot(planned);
        let lateral = safe - planned * forward;
        self.offset = match walls {
            None => (self.offset + lateral * dt).clamp_length_max(settings.avoid_most),
            Some(walls) => kept_off(
                moment.at,
                (self.offset + lateral * dt).clamp_length_max(2.5 * radius),
                walls,
                radius,
            ),
        };
        let facing = if safe.length_squared() > 0.09 {
            let current = facing_now.normalize_or(planned);
            let most = 4.0 * dt;
            let step = current.angle_to(safe.normalize()).clamp(-most, most);
            Vec2::from_angle(step).rotate(current)
        } else {
            Vec2::from_angle(self.turn * (-dt * EASE_BACK).exp()).rotate(planned)
        };
        self.turn = planned.angle_to(facing);
        Steered {
            at: moment.at + self.offset,
            facing,
            progress: Some(forward),
        }
    }
}

/// `offset`, or as much of it as keeps a walker whose plan has them at `at` clear of
/// `walls`: no nearer than `radius` to one, or than the plan has them, and on the plan's
/// side of each.
fn kept_off(at: Vec2, offset: Vec2, walls: &[(Vec2, Vec2)], radius: f32) -> Vec2 {
    let room = |p: Vec2| {
        walls
            .iter()
            .map(|&(a, b)| {
                let ab = b - a;
                let share = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
                p.distance(a + ab * share)
            })
            .fold(f32::INFINITY, f32::min)
    };
    let crosses = |p: Vec2| {
        walls.iter().any(|&(a, b)| {
            let side = |o: Vec2, q: Vec2, r: Vec2| (q - o).perp_dot(r - o);
            side(a, b, at) * side(a, b, p) < 0.0 && side(at, p, a) * side(at, p, b) < 0.0
        })
    };
    let wanted = room(at).min(radius) - 1e-3;
    let mut offset = offset;
    for _ in 0..8 {
        let p = at + offset;
        if !crosses(p) && room(p) >= wanted {
            return offset;
        }
        offset *= 0.5;
    }
    Vec2::ZERO
}

/// Gathers into `out` everybody in `agents` but `me` and every one of `feet` that stands
/// on the storey of `level`: the ones a walker there steers round.
fn neighbours(
    agents: &[(usize, f32, CrowdAgent)],
    (me, level): (usize, f32),
    feet: &[Vec3],
    radius: f32,
    out: &mut Vec<CrowdAgent>,
) {
    let near = |y: f32| (y - level).abs() < STOREY_APART;
    out.clear();
    out.extend(
        agents
            .iter()
            .filter(|(other, y, _)| *other != me && near(*y))
            .map(|(_, _, agent)| *agent),
    );
    out.extend(
        feet.iter()
            .filter(|feet| near(feet.y))
            .map(|feet| CrowdAgent::stander(feet.xz(), radius * 1.15)),
    );
}

/// Snapshot of nearby villagers for local ORCA crowd steering: who, how high they stand,
/// and how they move, filed by the cell of a grid they stand in; and the ways' walls,
/// filed the same way.
#[derive(Default)]
pub(crate) struct CrowdScratch {
    agents: Vec<(usize, f32, CrowdAgent)>,
    cells: HashMap<(i32, i32), Vec<usize>>,
    near: Vec<(usize, f32, CrowdAgent)>,
    neighbors: Vec<CrowdAgent>,
    walls: Walls,
    wall_near: Vec<(Vec2, Vec2)>,
}

/// The ways' walls, filed by the cell of a grid each crosses, kept while the ways are the
/// same.
#[derive(Default)]
struct Walls {
    all: Vec<(Vec2, Vec2, Option<i32>)>,
    cells: HashMap<(i32, i32), Vec<usize>>,
    side: f32,
}

/// The cell of a grid of cells `side` metres across that `at` is in.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a settlement is a few kilometres across at most"
)]
fn cell_of(at: Vec2, side: f32) -> (i32, i32) {
    ((at.x / side).floor() as i32, (at.y / side).floor() as i32)
}

impl Walls {
    /// Files `walls` again if they are not the ones filed, in cells `side` across.
    fn file(&mut self, walls: &[(Vec2, Vec2, Option<i32>)], side: f32) {
        if self.all.as_slice() == walls && (self.side - side).abs() < 1e-6 {
            return;
        }
        self.all = walls.to_vec();
        self.side = side;
        self.cells.clear();
        for (k, &(a, b, _)) in walls.iter().enumerate() {
            let (low, high) = (cell_of(a.min(b), side), cell_of(a.max(b), side));
            for x in low.0..=high.0 {
                for z in low.1..=high.1 {
                    self.cells.entry((x, z)).or_default().push(k);
                }
            }
        }
    }

    /// The walls within a cell of `at` that stand on `storey`, each once, in filing order.
    fn near(&self, at: Vec2, storey: Option<i32>, out: &mut Vec<(Vec2, Vec2)>) {
        out.clear();
        let (x, z) = cell_of(at, self.side);
        let mut found: Vec<usize> = (x - 1..=x + 1)
            .flat_map(|x| (z - 1..=z + 1).map(move |z| (x, z)))
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .copied()
            .filter(|&k| match (storey, self.all[k].2) {
                (Some(mine), Some(theirs)) => mine == theirs,
                _ => true,
            })
            .collect();
        found.sort_unstable();
        found.dedup();
        out.extend(found.into_iter().map(|k| (self.all[k].0, self.all[k].1)));
    }
}

#[allow(
    clippy::too_many_lines,
    clippy::needless_pass_by_value,
    reason = "one pass over a villager: claims, moment, local crowd steering, footing and clip fades"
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
    mut crowd: Local<CrowdScratch>,
    mut people: Query<
        (
            &mut Villager,
            &PersonClips,
            &Claims,
            &mut PersonDrive,
            Option<&PersonBuild>,
        ),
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
    #[allow(
        clippy::cast_possible_truncation,
        reason = "seconds of play fit an f32"
    )]
    let seconds = clock.map_or_else(|| time.elapsed_secs(), |clock| clock.seconds() as f32);
    let dt = time.delta_secs();
    let passing = if day.running { dt } else { 0.0 };

    // Build snapshot of spawned villagers + player/presence feet for ORCA steering, filed
    // in cells as wide as a walker looks round them, and the ways' walls likewise.
    let crowd = &mut *crowd;
    let side = settings.avoidance.neighbor_dist.max(0.5);
    let walled = !life.navigator().walls().is_empty();
    if walled {
        crowd.walls.file(life.navigator().walls(), side);
    }
    crowd.agents.clear();
    crowd.cells.clear();
    if settings.avoid_radius > 0.0 {
        for (villager, _, _, drive, build) in &people {
            if drive.seen {
                let stationary = villager.steer.velocity.length_squared() < 0.02;
                crowd
                    .cells
                    .entry(cell_of(drive.at.xz(), side))
                    .or_default()
                    .push(crowd.agents.len());
                crowd.agents.push((
                    villager.index,
                    drive.at.y,
                    CrowdAgent {
                        position: drive.at.xz(),
                        velocity: villager.steer.velocity,
                        radius: avoid_radius(&settings, build),
                        stationary,
                    },
                ));
            }
        }
    }

    for (mut villager, clips, claims, mut drive, build) in &mut people {
        let index = villager.index;
        let eyes = PersonBuild::or_person(build).eyes;
        let mine = villager.time(now);
        if !claims.drives(LIFE) {
            if !villager.taken {
                life.take(index, mine);
                villager.taken = true;
                villager.doing = None;
                villager.last = None;
                villager.grasp = 0.0;
                villager.steer = Steer::NONE;
            }
            continue;
        }
        if villager.taken {
            let left = drive.seen.then(|| (drive.at.xz(), drive.facing));
            life.give_back(index, mine, left);
            villager.taken = false;
            villager.handed = match &drive.motion {
                Motion::Rest => None,
                Motion::Play { clip, time } => Some((clip.clone(), *time, seconds)),
                Motion::Travel { clip, metres } => {
                    Some((clip.clone(), travelled(clips, clip, *metres), seconds))
                }
            };
        }
        let moment = life.moment(index, mine);
        let walking = moment.doing.is(ActivityId::WALK);

        // Local ORCA steering round other walkers and the feet in `presence` on the same
        // storey, with a stop for feet straight ahead when it cannot get past.
        let level = moment.y.unwrap_or(drive.at.y);
        let near = |y: f32| (y - level).abs() < STOREY_APART;
        let steering = walking && day.running && settings.avoid_radius > 0.0 && dt > 0.0;
        if steering {
            // Only the cells round the walker are looked in, in the snapshot's order.
            let (x, z) = cell_of(moment.at, side);
            let mut near: Vec<usize> = (x - 1..=x + 1)
                .flat_map(|x| (z - 1..=z + 1).map(move |z| (x, z)))
                .filter_map(|cell| crowd.cells.get(&cell))
                .flatten()
                .copied()
                .collect();
            near.sort_unstable();
            crowd.near.clear();
            crowd.near.extend(near.into_iter().map(|k| crowd.agents[k]));
            neighbours(
                &crowd.near,
                (index, level),
                &presence.feet,
                settings.avoid_radius,
                &mut crowd.neighbors,
            );
            if walled {
                crowd
                    .walls
                    .near(moment.at, moment.storey, &mut crowd.wall_near);
            }
        }
        let steered = villager.steer.step_among(
            &moment,
            (
                steering.then_some(crowd.neighbors.as_slice()),
                walled.then_some(crowd.wall_near.as_slice()),
            ),
            drive.facing,
            dt,
            (&settings, avoid_radius(&settings, build)),
        );
        let (steered_at, steered_facing) = (steered.at, steered.facing);
        let ahead = |at: Vec2| {
            presence
                .feet
                .iter()
                .filter(|feet| near(feet.y))
                .any(|feet| in_the_way(at, moment.facing, *feet, &settings))
        };
        let blocked = match steered.progress {
            Some(progress) => progress < moment.pace * 0.25 && ahead(steered_at),
            None => walking && ahead(moment.at),
        };

        if blocked {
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
        let step = dt / fade.max(1e-3);
        villager.stopped += (toward - villager.stopped).clamp(-step, step);

        let hint_y = moment.y.unwrap_or(drive.at.y);
        let height = ground.as_ref().filter(|_| moment.seen).and_then(|ground| {
            ground.height_3d(
                Vec3::new(steered_at.x, hint_y, steered_at.y),
                moment.storey,
                &moment.doing,
            )
        });
        let Some(height) = height else {
            drive.seen = false;
            villager.doing = None;
            villager.last = None;
            villager.grasp = 0.0;
            villager.steer = Steer::NONE;
            continue;
        };
        let doing = (!walking).then(|| (moment.doing.clone(), moment.place));
        if villager.doing != doing {
            villager.doing = doing;
        }
        drive.seen = true;
        drive.at = Vec3::new(steered_at.x, height, steered_at.y);
        drive.facing = steered_facing;
        let attends = moment
            .heeds
            .map(|heeds| Vec3::new(heeds.x, height + eyes, heeds.y));
        drive.look = match (presence.eyes, attends) {
            (Some(seen_from), Some(attends)) => {
                let away = seen_from.distance(drive.at + Vec3::Y * eyes);
                let near = ((settings.notice_far - away)
                    / (settings.notice_far - settings.notice_near))
                    .clamp(0.0, 1.0);
                Some(LookAt::always(
                    attends.lerp(seen_from, near * near * (3.0 - 2.0 * near)),
                ))
            }
            (None, Some(attends)) => Some(LookAt::always(attends)),
            (seen_from, None) => seen_from.map(|at| LookAt {
                at,
                near: settings.notice_near,
                far: settings.notice_far,
            }),
        };

        let pace = life.village().residents[index].pace;
        let running = moment.pace > pace * settings.running;
        let gait = if running {
            villager.run.clone().or_else(|| villager.gait.clone())
        } else {
            villager.gait.clone()
        };
        let tool = !walking && life.takes_tool(index, mine);
        let table = &life.village().activities;
        let phase = phase_of(
            &moment,
            table,
            tool,
            clips,
            &villager.reaches,
            seconds,
            &settings,
        );
        villager.grasp = if tool {
            phase.as_ref().map_or(1.0, |phase| phase.grasp)
        } else {
            0.0
        };
        villager.far_hand = tool
            .then(|| {
                let wanted = resolve_clips(table, &moment.doing, moment.voice, &settings);
                first_held(clips, &wanted)
            })
            .and_then(|work| {
                villager
                    .far_hands
                    .iter()
                    .find(|(clip, _)| clip == &work)
                    .map(|(_, side)| *side)
            });
        let (clip, into, travels, mut leaving) = match phase {
            Some(phase) => (phase.clip, phase.time, false, phase.leaving),
            None if walking => walk_at(&moment, gait.as_deref(), clips, fade, |s| {
                life.moment(index, mine - f64::from(s) - 1e-3)
            }),
            None => (
                clip_at(&moment, table, clips, gait.as_deref(), &settings),
                seconds,
                false,
                None,
            ),
        };
        if leaving.is_some() {
            // Stay fades between its own clips.
        } else if moment.into < fade && moment.before.is_some() {
            let then = mine - f64::from(moment.into) - 1e-3;
            let was = life.moment(index, then);
            let was_running = was.pace > pace * settings.running;
            let was_gait = if was_running {
                villager.run.clone().or_else(|| villager.gait.clone())
            } else {
                villager.gait.clone()
            };
            let had = !was.doing.is(ActivityId::WALK) && life.takes_tool(index, then);
            let table = &life.village().activities;
            let (old, time) = phase_of(
                &was,
                table,
                had,
                clips,
                &villager.reaches,
                seconds,
                &settings,
            )
            .map_or_else(
                || {
                    if was.doing.is(ActivityId::WALK) {
                        let (old, into, travels, _) =
                            walk_at(&was, was_gait.as_deref(), clips, fade, |_| was.clone());
                        let time = if travels {
                            travelled(clips, &old, into)
                        } else {
                            into
                        };
                        (old, time)
                    } else {
                        (
                            clip_at(&was, table, clips, was_gait.as_deref(), &settings),
                            seconds,
                        )
                    }
                },
                |phase| (phase.clip, phase.time),
            );
            leaving = Some(Leaving {
                clip: old,
                time,
                progress: moment.into / fade,
            });
        } else if moment.voice != Voice::Alone {
            #[allow(clippy::cast_possible_truncation, reason = "seconds into a turn")]
            let said = mine.rem_euclid(SAY) as f32;
            if said < fade {
                let before = life.moment(index, mine - f64::from(said) - 0.01);
                let table = &life.village().activities;
                let old = clip_at(&before, table, clips, gait.as_deref(), &settings);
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
        let (clip, into, travels, leaving) = if stopped > 0.0 && walking {
            if blocked || stopped >= 1.0 {
                let time = if travels {
                    travelled(clips, &clip, into)
                } else {
                    into
                };
                (
                    "idle".to_owned(),
                    seconds,
                    false,
                    (stopped < 1.0).then_some(Leaving {
                        clip,
                        time,
                        progress: stopped,
                    }),
                )
            } else {
                (
                    clip,
                    into,
                    travels,
                    Some(Leaving {
                        clip: "idle".to_owned(),
                        time: seconds,
                        progress: 1.0 - stopped,
                    }),
                )
            }
        } else {
            (clip, into, travels, leaving)
        };
        let motion = if travels {
            Motion::Travel { clip, metres: into }
        } else {
            Motion::Play { clip, time: into }
        };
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

        // What they are about, in words, from the moment already read.
        let about = life.about_moment(&moment);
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
        let hint_y = moment.y.unwrap_or(drive.at.y);
        let height = ground.as_ref().filter(|_| moment.seen).and_then(|ground| {
            ground.height_3d(
                Vec3::new(moment.at.x, hint_y, moment.at.y),
                moment.storey,
                &moment.doing,
            )
        });
        drive.seen = height.is_some();
        drive.at = Vec3::new(moment.at.x, height.unwrap_or(drive.at.y), moment.at.y);
        drive.facing = moment.facing;
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::*;

    fn sitting(into: f32, length: f32) -> Moment {
        Moment {
            at: Vec2::ZERO,
            y: None,
            storey: None,
            facing: Vec2::Y,
            doing: ActivityId::from("sit"),
            seen: true,
            into,
            left: length - into,
            before: Some((ActivityId::walk(), 30.0)),
            place: 0,
            voice: Voice::Alone,
            walked: 0.0,
            pace: 0.0,
            turn_in: 1.0,
            turn_out: 0.8,
            gait: ashlar_people_life::Gait::Even,
            heeds: None,
        }
    }

    #[test]
    fn a_stay_opens_and_closes_with_its_clips_played_once_from_the_plans_time() {
        let down = Once {
            clip: "sit-down".to_owned(),
            lasts: 2.0,
            reach: 1.2,
            backwards: false,
        };
        let up = Once {
            clip: "get-up".to_owned(),
            lasts: 2.2,
            reach: 0.9,
            backwards: false,
        };
        let fade = 0.45;
        let at = |into: f32| {
            bracketed(
                &sitting(into, 60.0),
                "sit",
                123.0,
                (Some(&down), Some(&up)),
                fade,
            )
            .expect("a minute is long enough for both")
        };
        let turning = at(0.5);
        assert_eq!((turning.clip.as_str(), turning.time), ("sit-down", 0.0));
        assert!(turning.grasp == 0.0 && turning.leaving.is_none());
        let sitting_down = at(2.5);
        assert_eq!(sitting_down.clip, "sit-down");
        assert!((sitting_down.time - 1.5).abs() < 1e-5);
        assert!((sitting_down.grasp - 1.0).abs() < 1e-6);
        let sat = at(3.2);
        assert_eq!((sat.clip.as_str(), sat.time), ("sit", 123.0));
        let leaving = sat.leaving.expect("the sit fades in");
        assert_eq!(leaving.clip, "sit-down");
        assert!((leaving.time - 2.0).abs() < 1e-5);
        assert!((leaving.progress - 0.2 / fade).abs() < 1e-4);
        assert!(at(30.0).leaving.is_none());
        let rising = at(60.0 - 0.8 - 2.2 + 0.1);
        assert_eq!(rising.clip, "get-up");
        assert!((rising.time - 0.1).abs() < 1e-4);
        assert_eq!(rising.leaving.expect("over the sit").clip, "sit");
        assert!((rising.grasp - 1.0).abs() < 1e-6);
        let up_now = at(60.0 - 0.5);
        assert_eq!((up_now.clip.as_str(), up_now.time), ("get-up", 2.2));
        assert!(up_now.grasp == 0.0 && up_now.leaving.is_none());

        // A stay too short for both and a fade either side has neither.
        assert!(
            bracketed(
                &sitting(1.0, 6.0),
                "sit",
                0.0,
                (Some(&down), Some(&up)),
                fade
            )
            .is_none()
        );
        assert!(bracketed(&sitting(1.0, 60.0), "sit", 0.0, (None, None), fade).is_none());
    }

    #[test]
    fn a_tool_comes_into_the_hands_and_goes_back_down_over_the_grasp() {
        let fade = 0.45;
        let lift = Once {
            clip: "put-down".to_owned(),
            lasts: 3.0,
            reach: 1.6,
            backwards: true,
        };
        let working = |into: f32| {
            bracketed(
                &sitting(into, 60.0),
                "sweep",
                123.0,
                (Some(&lift), None),
                fade,
            )
            .expect("long enough")
        };
        let bending = working(1.0 + 0.4);
        assert_eq!(bending.clip, "put-down");
        assert!((bending.time - 2.6).abs() < 1e-5);
        assert_eq!(bending.grasp, 0.0);
        let closing = working(1.0 + 1.4 + GRASP * 0.5);
        assert!((closing.grasp - 0.5).abs() < 1e-3);
        assert!((working(1.0 + 1.4 + GRASP).grasp - 1.0).abs() < 1e-6);
        let swept = working(1.0 + 3.1);
        assert_eq!(swept.clip, "sweep");
        let over = swept.leaving.expect("the sweep fades in");
        assert!(
            over.time.abs() < 1e-6,
            "over its first frame, its last shown"
        );
        // Played forwards to put it down, the tool goes back over the `GRASP` before the
        // hand is lowest and lies where it lay from then.
        let set = Once {
            backwards: false,
            ..lift.clone()
        };
        let ending = |into: f32| {
            bracketed(
                &sitting(into, 60.0),
                "sweep",
                123.0,
                (None, Some(&set)),
                fade,
            )
            .expect("long enough")
        };
        let from = 60.0 - 0.8 - 3.0;
        assert!((ending(from + 1.6 - GRASP).grasp - 1.0).abs() < 1e-6);
        assert!((ending(from + 1.6 - GRASP * 0.5).grasp - 0.5).abs() < 1e-3);
        assert_eq!(ending(from + 1.6 + 0.01).grasp, 0.0);
    }

    /// Somebody walking east at 1.2 m/s, at `at`.
    fn walking(at: Vec2) -> Moment {
        Moment {
            doing: ActivityId::walk(),
            before: None,
            pace: 1.2,
            turn_in: 0.0,
            turn_out: 0.0,
            facing: Vec2::X,
            at,
            ..sitting(0.0, 10.0)
        }
    }

    #[test]
    fn a_walker_steered_aside_keeps_it_when_the_walk_ends_and_eases_back() {
        let settings = LifeSettings::default();
        let dt = 1.0 / 60.0;
        // Somebody stands just to the side of the line, a couple of metres on.
        let stander = [CrowdAgent::stander(Vec2::new(2.0, 0.1), 0.4)];
        let mut steer = Steer::NONE;
        let mut facing = Vec2::X;
        let (mut last, mut most) = (Vec2::ZERO, 0.0_f32);
        for frame in 0..100 {
            #[allow(clippy::cast_precision_loss, reason = "a few frames")]
            let on = Vec2::new(frame as f32 * 1.2 * dt, 0.0);
            let steered = steer.step(&walking(on), Some(&stander), facing, dt, &settings);
            let aside = steered.at.distance(on);
            assert!(
                aside <= settings.avoid_most + 1e-5,
                "{aside} m off the line, more than {}",
                settings.avoid_most
            );
            most = most.max(aside);
            facing = steered.facing;
            last = steered.at;
        }
        assert!(most > 0.05, "they stepped aside: {most}");
        // The walk ends where they are on it, and they stand: from the frame the stay
        // begins they go back onto their spot by degrees, not at once.
        let line = Vec2::new(99.0 * 1.2 * dt, 0.0);
        assert!(last.distance(line) > 0.05, "still aside as the walk ends");
        let standing = Moment {
            doing: ActivityId::idle(),
            pace: 0.0,
            ..walking(line)
        };
        let first = steer.step(&standing, None, facing, dt, &settings);
        assert!(
            first.at.distance(last) < 0.02,
            "a jump of {} m as the walk ends",
            first.at.distance(last)
        );
        assert!(first.facing.angle_to(facing).abs() < 0.1);
        let mut was = first;
        for _ in 0..240 {
            let now = steer.step(&standing, None, was.facing, dt, &settings);
            assert!(now.at.distance(was.at) < 0.02);
            assert!(now.facing.angle_to(was.facing).abs() < 0.1);
            was = now;
        }
        assert!(was.at.distance(line) < 0.01, "back on the spot");
        assert!(was.facing.angle_to(Vec2::X).abs() < 0.01);
    }

    #[test]
    fn where_the_ways_know_their_walls_a_walker_steers_further_aside_and_never_into_one() {
        let settings = LifeSettings::default();
        let dt = 1.0 / 60.0;
        // Somebody stands a hand's breadth off the line, a couple of metres on, in a
        // corridor `wide` across.
        let stander = [CrowdAgent::stander(Vec2::new(2.0, 0.1), 0.4)];
        let pass = |wide: f32| {
            let half = wide * 0.5;
            let walls = [
                (Vec2::new(-10.0, -half), Vec2::new(10.0, -half)),
                (Vec2::new(-10.0, half), Vec2::new(10.0, half)),
            ];
            let mut steer = Steer::NONE;
            let mut facing = Vec2::X;
            let (mut aside, mut wall) = (0.0_f32, f32::INFINITY);
            for frame in 0..150 {
                #[allow(clippy::cast_precision_loss, reason = "a few frames")]
                let on = Vec2::new(frame as f32 * 1.2 * dt, 0.0);
                let steered = steer.step_among(
                    &walking(on),
                    (Some(&stander), Some(&walls)),
                    facing,
                    dt,
                    (&settings, settings.avoid_radius),
                );
                aside = aside.max(steered.at.distance(on));
                wall = wall.min(half - steered.at.y.abs());
                facing = steered.facing;
            }
            (aside, wall)
        };
        // In the station's corridor, 2.25 m across, they go round the one standing, further
        // than the cap where the ways know no walls, and keep off the walls.
        let (aside, wall) = pass(2.25);
        assert!(aside > settings.avoid_most + 0.1, "{aside} m aside");
        assert!(wall >= settings.avoid_radius - 1e-3, "{wall} m from a wall");
        assert!(aside <= 2.5 * settings.avoid_radius + 1e-4);
        // In a passage 1.2 m across they keep off its walls as far as their own radius.
        let (_, wall) = pass(1.2);
        assert!(wall >= settings.avoid_radius - 1e-3, "{wall} m from a wall");
    }

    #[test]
    fn a_wider_villager_steers_further_round_others_and_nobody_steers_with_it_off() {
        let settings = LifeSettings::default();
        assert_eq!(avoid_radius(&settings, None), settings.avoid_radius);
        assert_eq!(
            avoid_radius(&settings, Some(&PersonBuild::PERSON)),
            settings.avoid_radius
        );
        let ogre = PersonBuild {
            half_width: 0.35,
            ..PersonBuild::PERSON
        };
        let child = PersonBuild {
            half_width: 0.12,
            ..PersonBuild::PERSON
        };
        assert!(
            (avoid_radius(&settings, Some(&ogre)) - (settings.avoid_radius + 0.15)).abs() < 1e-6
        );
        assert!(
            (avoid_radius(&settings, Some(&child)) - (settings.avoid_radius - 0.08)).abs() < 1e-6
        );
        let off = LifeSettings {
            avoid_radius: 0.0,
            ..LifeSettings::default()
        };
        assert!(avoid_radius(&off, Some(&ogre)).abs() < f32::EPSILON);
    }

    #[test]
    fn a_walker_steers_round_people_on_their_storey_and_not_round_those_above() {
        let agent = |x: f32| CrowdAgent::stander(Vec2::new(x, 0.0), 0.36);
        let agents = [
            (0, 0.0, agent(1.0)),
            (1, 0.4, agent(2.0)),
            (2, 3.2, agent(3.0)),
            (3, -3.0, agent(4.0)),
        ];
        let feet = [Vec3::new(5.0, 0.1, 0.0), Vec3::new(6.0, 3.1, 0.0)];
        let mut out = Vec::new();
        neighbours(&agents, (0, 0.0), &feet, 0.36, &mut out);
        let xs: Vec<f32> = out.iter().map(|agent| agent.position.x).collect();
        assert_eq!(xs, [2.0, 5.0]);
        // Up on the next storey, it is the other way about.
        neighbours(&agents, (1, 3.0), &feet, 0.36, &mut out);
        let xs: Vec<f32> = out.iter().map(|agent| agent.position.x).collect();
        assert_eq!(xs, [3.0, 6.0]);
    }

    #[test]
    fn everything_a_villager_does_has_a_clip_to_fall_back_on_that_everybody_has() {
        use ashlar_people_life::ActivityDef;
        let everybody = [
            "idle",
            "talk",
            "listen",
            "look",
            "arms-crossed",
            "hands-on-hips",
            "wave",
        ];
        let mut table = ActivityTable::core();
        // Done in company with no clips of its own, done alone with no clips, and done
        // with clips that end on one everybody has.
        table.define("chat", ActivityDef::new("talking").together());
        table.define("muse", ActivityDef::new("musing"));
        table.define(
            "hoe",
            ActivityDef::new("hoeing").clips(&["hoe", "hands-on-hips"]),
        );
        let doings: Vec<ActivityId> = table
            .0
            .keys()
            .cloned()
            .chain([ActivityId::from("not in the table")])
            .collect();
        for doing in &doings {
            for voice in [Voice::Alone, Voice::Speaking, Voice::Listening] {
                let clips = clips_for_table(&table, doing, voice);
                let last = clips.last().expect("never empty");
                assert!(everybody.contains(&last.as_str()), "{doing} ends on {last}");
            }
        }
        let chat = ActivityId::from("chat");
        assert_eq!(clips_for_table(&table, &chat, Voice::Speaking)[0], "talk");
        assert_eq!(
            clips_for_table(&table, &chat, Voice::Listening)[0],
            "listen"
        );
    }

    #[test]
    fn a_walker_stops_for_feet_ahead_and_not_for_feet_beside_or_behind() {
        let settings = LifeSettings::default();
        let (at, heading) = (Vec2::new(10.0, 5.0), Vec2::X);
        let way = |feet: Vec3| in_the_way(at, heading, feet, &settings);
        assert!(way(Vec3::new(11.0, 0.0, 5.0)));
        assert!(!way(Vec3::new(10.0, 0.0, 6.6)));
        assert!(!way(Vec3::new(8.8, 0.0, 5.0)));
    }
}
