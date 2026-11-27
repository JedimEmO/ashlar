//! A villager's plan, read each frame and written as their drive.

use ashlar_bevy::prelude::AshlarClock;
use ashlar_people_bevy::{
    Claims, Leaving, LookAt, Motion, PersonClips, PersonDrive, PersonRig, PersonSpawned,
    anim::Side, drive::EYES,
};
use ashlar_people_life::{Activity, Gait, Moment, SAY, Voice};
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
        (Activity::Dine, Voice::Speaking) => &["talk", "idle"],
        (Activity::Dine, Voice::Listening) => &["listen", "attend", "idle"],
        (Activity::Dine, _) => &["attend", "idle"],
        (Activity::Operate, _) => &["console", "look", "idle"],
        (Activity::Adjust | Activity::Cook, _) => &["panel", "console", "idle"],
        (Activity::Mend, _) => &["crouch-panel", "hammer", "idle"],
        (Activity::Inspect, _) => &["inspect-up", "look", "idle"],
        (Activity::Read, _) => &["read-pad", "attend", "idle"],
        (Activity::Tend, _) => &["tend-rack", "weed", "idle"],
        _ => &["idle"],
    }
}

/// A clip played once, forwards or backwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Played {
    /// The clip's name.
    pub clip: &'static str,
    /// Whether it plays from its last frame to its first.
    pub backwards: bool,
}

impl Played {
    /// `clip` played from its first frame to its last.
    #[must_use]
    pub const fn forwards(clip: &'static str) -> Self {
        Self {
            clip,
            backwards: false,
        }
    }

    /// `clip` played from its last frame to its first.
    #[must_use]
    pub const fn backwards(clip: &'static str) -> Self {
        Self {
            clip,
            backwards: true,
        }
    }
}

/// The clips played once to open a stay and to close it: sitting down before a spell on
/// a bench and getting up after, picking a tool up before work and putting it down
/// after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

/// The clips that open and close a stay at `doing`, where `tool` says whether they take
/// up a tool for it: the table [`LifeSettings`] starts with. Somebody sits down before
/// they sit and gets up after. One who takes up the tool of their work picks it up with
/// `put-down` played backwards and puts it down with it played forwards, so their hands
/// come down to the same place both times, where the tool lies.
#[must_use]
pub const fn brackets_for(doing: Activity, tool: bool) -> Bracket {
    match (doing, tool) {
        (Activity::Sit, _) => Bracket {
            begin: Some(Played::forwards("sit-down")),
            end: Some(Played::forwards("get-up")),
        },
        (_, true) => Bracket {
            begin: Some(Played::backwards("put-down")),
            end: Some(Played::forwards("put-down")),
        },
        _ => Bracket::NONE,
    }
}

/// Seconds over which a tool goes from where it lies into the hands that have come down to
/// it, and back: what is left between where it lies and where a hand closes on it is taken
/// up over these, not in a frame.
pub const GRASP: f32 = 0.15;

/// A clip played once: its name, its length, the seconds into it at which a hand is
/// lowest, where a tool is taken up or let go, and whether it plays backwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Once<'a> {
    pub(crate) clip: &'a str,
    pub(crate) lasts: f32,
    pub(crate) reach: f32,
    pub(crate) backwards: bool,
}

impl Once<'_> {
    /// The seconds into the clip shown `into` seconds after it began to play.
    fn shown(&self, into: f32) -> f32 {
        if self.backwards {
            self.lasts - into
        } else {
            into
        }
    }

    /// The seconds after it began to play at which a hand is lowest.
    fn lowest(&self) -> f32 {
        if self.backwards {
            self.lasts - self.reach
        } else {
            self.reach
        }
    }
}

/// How far a tool has gone from where it lies into the hands, `since` seconds after the
/// hand came lowest: nothing before, all of it [`GRASP`] after, eased between.
fn grasped(since: f32) -> f32 {
    let x = (since / GRASP).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// What somebody in a bracketed stay is in at a moment of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Phase {
    /// The clip, and the seconds into it.
    pub(crate) clip: String,
    pub(crate) time: f32,
    /// The clip it fades in over, if it does.
    pub(crate) leaving: Option<Leaving>,
    /// How far the tool of the work has gone from where it lies into their hands, 0 to 1.
    pub(crate) grasp: f32,
}

/// Where in a stay that opens with `begin` and closes with `end` somebody is `moment`
/// into it, standing in `stay` on the clock at `seconds` between the two: the opening
/// clip from the first frame, held while they turn in, the stay faded in over its end,
/// and the closing one faded in over the stay so that it ends as they turn to go. A stay
/// too short for both and a fade either side has neither. Everything is read from the
/// moment, so a still or a jump of the clock finds them where the plan has them.
pub(crate) fn bracketed(
    moment: &Moment,
    stay: &str,
    seconds: f32,
    (begin, end): (Option<Once<'_>>, Option<Once<'_>>),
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
            clip: once.clip.to_owned(),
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
            clip: once.clip.to_owned(),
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
                clip: once.clip.to_owned(),
                time: once.shown(once.lasts),
                progress: since / fade,
            })
        }),
        grasp: 1.0,
    })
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
    /// How far the tool of their work has gone from where it lies into their hands, 0 to
    /// 1: nothing for one who does not take it up.
    grasp: f32,
    /// The seconds into each clip played once at which a hand is lowest, by name, as
    /// they are worked out.
    reaches: Vec<(String, f32)>,
    /// The hand further from the chest in each clip, by name, past which the head of a
    /// tool held in both goes.
    far_hands: Vec<(String, Side)>,
    /// The far hand of the work they hold the tool of their work for, while they hold it.
    far_hand: Option<Side>,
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
            grasp: 0.0,
            reaches: Vec::new(),
            far_hands: Vec::new(),
            far_hand: None,
        }
    }

    /// What they are doing where they can be seen, and at which place: nothing while
    /// they walk, are out of sight or are out of their plan.
    #[must_use]
    pub const fn doing(&self) -> Option<(Activity, u16)> {
        self.doing
    }

    /// Whether the tool of what they are doing is in their hands: once a hand has come
    /// down to it in picking it up and until one comes down to let it go in putting it
    /// down, or all the while they are at it when they do neither. One who goes without,
    /// because somebody else has it, never holds it.
    #[must_use]
    pub fn holding(&self) -> bool {
        self.grasp > 0.0
    }

    /// How far the tool of what they are doing has gone from where it lies into their
    /// hands, 0 to 1: it goes over in the [`GRASP`] seconds after a hand comes lowest in
    /// picking it up, and back in the ones before a hand comes lowest in putting it down.
    #[must_use]
    pub const fn grasp(&self) -> f32 {
        self.grasp
    }

    /// Which hand the head of the tool of their work goes past, while they hold it: the
    /// hand further from the chest in the clip of the work, as `Clip::far_hand` says. It is
    /// the work's for the whole of the stay, so the tool is taken up, worked and put down
    /// the same way round. `None` while they hold nothing, or have no rig to tell.
    #[must_use]
    pub const fn far_hand(&self) -> Option<Side> {
        self.far_hand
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
    mut people: Query<(&PersonClips, Option<&PersonRig>, &mut Villager), Added<PersonClips>>,
) {
    for (clips, rig, mut villager) in &mut people {
        // Where in each clip played once a hand comes lowest, for a tool taken up or put
        // down; at the clip's middle for a person with no rig to tell.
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
        // Which hand each clip works furthest from the chest with, once, not each frame:
        // a tool's head goes past it, and must not turn end for end mid-stroke.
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

/// The clip `name` played once, as the person has it.
fn once(clips: &PersonClips, reaches: &[(String, f32)], played: Played) -> Option<Once<'static>> {
    let clip = clips.0.get(played.clip).filter(|clip| !clip.looped)?;
    let reach = reaches
        .iter()
        .find(|(clip, _)| clip == played.clip)
        .map_or(clip.duration * 0.5, |(_, reach)| *reach);
    Some(Once {
        clip: played.clip,
        lasts: clip.duration,
        reach,
        backwards: played.backwards,
    })
}

/// Where somebody is in a stay their settings bracket with clips played once, as
/// [`bracketed`] says, where `tool` says whether they take up a tool for it; nothing for
/// one who is walking, or whose stay has no bracket they have the clips for.
fn phase_of(
    moment: &Moment,
    tool: bool,
    clips: &PersonClips,
    reaches: &[(String, f32)],
    seconds: f32,
    settings: &LifeSettings,
) -> Option<Phase> {
    if moment.doing == Activity::Walk || !moment.seen {
        return None;
    }
    let bracket = (settings.brackets)(moment.doing, tool);
    let stay = first_held(clips, (settings.clips)(moment.doing, moment.voice));
    let begin = bracket
        .begin
        .and_then(|played| once(clips, reaches, played));
    let end = bracket.end.and_then(|played| once(clips, reaches, played));
    bracketed(moment, stay, seconds, (begin, end), settings.fade)
}

/// What a walker walking in `gait` is in at `moment`: the clip, how far into it, whether it
/// travels with them, in which case how far is metres and otherwise seconds, and the clip
/// it comes in over. A walk whose plan has it set out from a stand or come to one is in
/// `<gait>-start` or `<gait>-stop` for those, as far as the plan has them into it; between
/// the two the walk comes in over the end of setting out, and stopping over the loop where
/// it was when stopping began, which `before` reads back from the plan.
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
                villager.grasp = 0.0;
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
            villager.grasp = 0.0;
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
        // In company the head turns to whoever they attend to, and to the eyes in
        // `Presence` as those come near: the look's point goes over from one to the other
        // by the same degrees the look comes on by, so it never snaps between them.
        let attends = moment
            .heeds
            .map(|heeds| Vec3::new(heeds.x, height + EYES, heeds.y));
        drive.look = match (presence.eyes, attends) {
            (Some(eyes), Some(attends)) => {
                let away = eyes.distance(drive.at + Vec3::Y * EYES);
                let near = ((settings.notice_far - away)
                    / (settings.notice_far - settings.notice_near))
                    .clamp(0.0, 1.0);
                Some(LookAt::always(
                    attends.lerp(eyes, near * near * (3.0 - 2.0 * near)),
                ))
            }
            (None, Some(attends)) => Some(LookAt::always(attends)),
            (eyes, None) => eyes.map(|eyes| LookAt {
                at: eyes,
                near: settings.notice_near,
                far: settings.notice_far,
            }),
        };

        // One going faster than they walk is running, if they have a clip for it.
        let pace = life.village().residents[index].pace;
        let running = moment.pace > pace * settings.running;
        let gait = if running {
            villager.run.clone().or_else(|| villager.gait.clone())
        } else {
            villager.gait.clone()
        };
        // A stay can open and close with a clip played once, read from how far into the
        // stay they are, and anything else runs on the clock. A walk is as far into its
        // clip as the walker is into their walk, so the feet hold the ground.
        let tool = !walking && life.takes_tool(index, mine);
        let phase = phase_of(&moment, tool, clips, &villager.reaches, seconds, &settings);
        villager.grasp = if tool {
            phase.as_ref().map_or(1.0, |phase| phase.grasp)
        } else {
            0.0
        };
        // The tool is held the way its work holds it, from picking it up to putting it down.
        villager.far_hand = tool
            .then(|| first_held(clips, (settings.clips)(moment.doing, moment.voice)))
            .and_then(|work| {
                villager
                    .far_hands
                    .iter()
                    .find(|(clip, _)| clip == work)
                    .map(|(_, side)| *side)
            });
        let (clip, into, travels, mut leaving) = match phase {
            Some(phase) => (phase.clip, phase.time, false, phase.leaving),
            None if walking => walk_at(&moment, gait.as_deref(), clips, fade, |seconds| {
                life.moment(index, mine - f64::from(seconds) - 1e-3)
            }),
            None => (
                clip_at(&moment, clips, gait.as_deref(), settings.clips),
                seconds,
                false,
                None,
            ),
        };
        if leaving.is_some() {
            // The stay fades between its own clips.
        } else if moment.into < fade && moment.before.is_some() {
            // The step before is faded out of in the clip it ended in: the walk or the run
            // it was walked at, the talk or the listening it was in company. A walk ends
            // where it ended and runs on no further, the feet where they were put down;
            // anything else runs on on the clock while this one comes in.
            let then = mine - f64::from(moment.into) - 1e-3;
            let was = life.moment(index, then);
            let was_running = was.pace > pace * settings.running;
            let was_gait = if was_running {
                villager.run.clone().or_else(|| villager.gait.clone())
            } else {
                villager.gait.clone()
            };
            let had = was.doing != Activity::Walk && life.takes_tool(index, then);
            let (old, time) = phase_of(&was, had, clips, &villager.reaches, seconds, &settings)
                .map_or_else(
                    || {
                        if was.doing == Activity::Walk {
                            // Where the walk ended, in the stop or in the loop.
                            let (old, into, travels, _) =
                                walk_at(&was, was_gait.as_deref(), clips, fade, |_| was);
                            let time = if travels {
                                travelled(clips, &old, into)
                            } else {
                                into
                            };
                            (old, time)
                        } else {
                            (
                                clip_at(&was, clips, was_gait.as_deref(), settings.clips),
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
        let (clip, into, travels, leaving) = if stopped > 0.0 && walking {
            // Stopped for somebody: the stand comes in over the walk, and goes out again
            // when the way is clear.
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
        // The walk travels with the walker; whatever else they are in plays on its clock.
        let motion = if travels {
            Motion::Travel { clip, metres: into }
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
    use bevy::math::Vec2;

    use super::*;

    /// A minute's sit on a bench, `into` seconds in, with a second's turn in and a turn out
    /// of 0.8 s.
    fn sitting(into: f32, length: f32) -> Moment {
        Moment {
            at: Vec2::ZERO,
            facing: Vec2::Y,
            doing: Activity::Sit,
            seen: true,
            into,
            left: length - into,
            before: Some((Activity::Walk, 30.0)),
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
            clip: "sit-down",
            lasts: 2.0,
            reach: 1.2,
            backwards: false,
        };
        let up = Once {
            clip: "get-up",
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
                (Some(down), Some(up)),
                fade,
            )
            .expect("a minute is long enough for both")
        };
        // While they turn in they stand in the first frame of sitting down.
        let turning = at(0.5);
        assert_eq!((turning.clip.as_str(), turning.time), ("sit-down", 0.0));
        assert!(turning.grasp == 0.0 && turning.leaving.is_none());
        // Then it plays once through, from the plan's time and not the clock's.
        let sitting_down = at(2.5);
        assert_eq!(sitting_down.clip, "sit-down");
        assert!((sitting_down.time - 1.5).abs() < 1e-5);
        assert!(
            (sitting_down.grasp - 1.0).abs() < 1e-6,
            "past the frame the hands are lowest, and the grasp after it"
        );
        // The sit comes in over its last frame.
        let sat = at(3.2);
        assert_eq!((sat.clip.as_str(), sat.time), ("sit", 123.0));
        let leaving = sat.leaving.expect("the sit fades in");
        assert_eq!(leaving.clip, "sit-down");
        assert!((leaving.time - 2.0).abs() < 1e-5);
        assert!((leaving.progress - 0.2 / fade).abs() < 1e-4);
        assert!(at(30.0).leaving.is_none(), "and then it is only the sit");
        // Getting up comes in over the sit, and ends as the turn out begins.
        let rising = at(60.0 - 0.8 - 2.2 + 0.1);
        assert_eq!(rising.clip, "get-up");
        assert!((rising.time - 0.1).abs() < 1e-4);
        assert_eq!(rising.leaving.expect("over the sit").clip, "sit");
        assert!((rising.grasp - 1.0).abs() < 1e-6);
        let up_now = at(60.0 - 0.5);
        assert_eq!((up_now.clip.as_str(), up_now.time), ("get-up", 2.2));
        assert!(up_now.grasp == 0.0 && up_now.leaving.is_none());

        // A clip played backwards to pick a tool up: it shows from its last frame to its
        // first, and the tool comes into the hands over `GRASP` from the frame the hand is
        // lowest, which is as far from its end as it is from the start played forwards.
        let lift = Once {
            clip: "put-down",
            lasts: 3.0,
            reach: 1.6,
            backwards: true,
        };
        let working = |into: f32| {
            bracketed(
                &sitting(into, 60.0),
                "sweep",
                123.0,
                (Some(lift), None),
                fade,
            )
            .expect("long enough")
        };
        let bending = working(1.0 + 0.4);
        assert_eq!(bending.clip, "put-down");
        assert!((bending.time - 2.6).abs() < 1e-5, "{}", bending.time);
        assert_eq!(bending.grasp, 0.0);
        let closing = working(1.0 + 1.4 + GRASP * 0.5);
        assert!((closing.grasp - 0.5).abs() < 1e-3, "{}", closing.grasp);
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
            ..lift
        };
        let ending = |into: f32| {
            bracketed(
                &sitting(into, 60.0),
                "sweep",
                123.0,
                (None, Some(set)),
                fade,
            )
            .expect("long enough")
        };
        let from = 60.0 - 0.8 - 3.0;
        assert!((ending(from + 1.6 - GRASP).grasp - 1.0).abs() < 1e-6);
        assert!((ending(from + 1.6 - GRASP * 0.5).grasp - 0.5).abs() < 1e-3);
        assert_eq!(ending(from + 1.6 + 0.01).grasp, 0.0);

        // A stay too short for both and a fade either side has neither.
        assert!(bracketed(&sitting(1.0, 6.0), "sit", 0.0, (Some(down), Some(up)), fade).is_none());
        assert!(bracketed(&sitting(1.0, 60.0), "sit", 0.0, (None, None), fade).is_none());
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
