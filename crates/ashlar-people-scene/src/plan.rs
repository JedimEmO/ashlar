//! A scene planned ahead from its script and the people cast in it, and read back at any
//! time.

use std::collections::{BTreeMap, BTreeSet};

use ashlar_people_nav::Walk;
use glam::{Vec2, Vec3};

use crate::{
    EYES, TURN,
    camera::{self, View},
    face,
    script::{Beat, Expression, Frame, Script, ScriptError, Settings, Shot, Target, Until, Way},
    stage::{Actor, Gaze, Motion, Stage},
};

/// Why a scene could not be planned.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum StageError {
    /// The script names something it does not have, or fails validation.
    #[error(transparent)]
    Script(#[from] ScriptError),
    /// A role that is not optional has nobody cast in it.
    #[error("nobody is cast as `{0}`")]
    Uncast(String),
    /// Every track left waits for another, and none of them will come.
    #[error("the tracks of {0:?} wait for each other")]
    Stuck(Vec<String>),
}

/// Something a scene tells the game at a moment of it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Cue {
    /// A [`Beat::Cue`] of a role's track.
    Named {
        /// Whose track it is on.
        role: String,
        /// Its name.
        name: String,
    },
    /// A line begins: who says it, what it is, for how long, and optional audio asset id.
    Line {
        /// Who says it.
        role: String,
        /// What is said.
        line: String,
        /// Seconds it takes.
        lasts: f32,
        /// Optional voiceover audio clip id/path.
        audio: Option<String>,
    },
    /// A role interacts with a world prop or socket.
    Interact {
        /// Who interacts.
        role: String,
        /// Prop identifier.
        prop: String,
        /// Optional socket name.
        socket: Option<String>,
    },
    /// A branching dialogue / player choice hook.
    Choice {
        /// Choice identifier.
        id: String,
        /// Role presenting or associated with the choice.
        role: String,
        /// Prompt string.
        prompt: String,
        /// Choice options.
        options: Vec<String>,
    },
    /// A role reaches a point of their track.
    Point {
        /// Whose track it is on.
        role: String,
        /// Its name.
        name: String,
    },
    /// The camera cuts to a shot, by its number in the script.
    Shot(usize),
}

/// A clip a person is changing out of, as `ashlar-people-bevy`'s `Leaving`.
#[derive(Clone, Debug, PartialEq)]
pub struct Fading {
    /// The clip.
    pub clip: String,
    /// Seconds into it.
    pub time: f32,
    /// How far the change has gone, 0 to 1.
    pub progress: f32,
}

/// What a role is doing at one moment of a scene.
#[derive(Clone, Debug, PartialEq)]
pub struct ActorState {
    /// Where their feet are.
    pub at: Vec3,
    /// Which way they face, world `[x, z]`.
    pub facing: Vec2,
    /// Whether they are seen.
    pub seen: bool,
    /// What their body is doing.
    pub motion: Motion,
    /// The clip they are leaving, if they are.
    pub leaving: Option<Fading>,
    /// What they look at.
    pub look: Option<Gaze>,
    /// The weights of the head's shapes their face and their mouth put on.
    pub face: Vec<(String, f32)>,
}

/// One moment of a scene: every role cast and present, and the camera.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    /// Each role's state, by name.
    pub actors: BTreeMap<String, ActorState>,
    /// The camera, when the scene has shots.
    pub camera: Option<View>,
}

#[derive(Clone, Debug, PartialEq)]
struct Run {
    clip: String,
    at: f32,
    value: f32,
    rate: f32,
    travels: bool,
}

impl Run {
    fn value(&self, t: f32) -> f32 {
        self.value + self.rate * (t - self.at)
    }

    fn seconds(&self, t: f32) -> f32 {
        if self.travels && self.rate > 1e-3 {
            self.value(t) / self.rate
        } else {
            self.value(t)
        }
    }

    fn motion(&self, t: f32) -> Motion {
        if self.travels {
            Motion::Travel {
                clip: self.clip.clone(),
                metres: self.value(t),
            }
        } else {
            Motion::Play {
                clip: self.clip.clone(),
                time: self.value(t),
            }
        }
    }
}

/// How a stretch of a track moves the person, tracking 3D elevation smoothly across walks
/// and multi-storey marks.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Stand {
        at: Vec3,
        facing: Vec2,
    },
    Turn {
        at: Vec3,
        from: Vec2,
        to: Vec2,
        seconds: f32,
    },
    Walk {
        walk: Walk,
        speed: f32,
        from: Vec2,
        blend: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Segment {
    start: f32,
    end: f32,
    kind: Kind,
    run: Option<Run>,
    leaving: Option<(Run, f32)>,
}

impl Segment {
    fn pose_3d(&self, t: f32) -> (Vec3, Vec2) {
        let into = (t - self.start).max(0.0);
        match &self.kind {
            Kind::Stand { at, facing } => (*at, *facing),
            Kind::Turn {
                at,
                from,
                to,
                seconds,
            } => (*at, turn(*from, *to, smooth(into / seconds.max(1e-3)))),
            Kind::Walk {
                walk,
                speed,
                from,
                blend,
            } => {
                let walked = (into * speed).min(walk.length());
                let heading = walk.heading(walked);
                let facing = if *blend > 0.0 && into < *blend {
                    turn(*from, heading, smooth(into / blend))
                } else {
                    heading
                };
                (walk.at_3d(walked), facing)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum LookTo {
    Start(Gaze),
    Ahead,
    At(Target),
}

#[derive(Clone, Debug, PartialEq)]
struct SpokenLine {
    start: f32,
    lasts: f32,
    seed: u64,
    text: String,
    visemes: Vec<(f32, String, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
struct Track {
    segments: Vec<Segment>,
    seen: Vec<(f32, bool)>,
    looks: Vec<(f32, LookTo)>,
    faces: Vec<(f32, Option<Expression>)>,
    lines: Vec<SpokenLine>,
    points: BTreeMap<String, f32>,
    eyes: f32,
    lost: Option<f32>,
    end: f32,
}

impl Track {
    fn segment(&self, t: f32) -> &Segment {
        let after = self.segments.partition_point(|segment| segment.start <= t);
        &self.segments[after.saturating_sub(1)]
    }

    fn pose_3d(&self, t: f32) -> (Vec3, Vec2) {
        self.segment(t).pose_3d(t)
    }

    fn seen(&self, t: f32) -> bool {
        self.seen
            .iter()
            .rev()
            .find(|(when, _)| *when <= t)
            .or(self.seen.first())
            .is_some_and(|(_, seen)| *seen)
    }
}

/// A planned camera shot. Preserves `origin_start` and `origin_end` across splits caused by
/// optional role loss so camera `Move` progress never snaps back to zero.
#[derive(Clone, Debug, PartialEq)]
struct Planned {
    start: f32,
    end: f32,
    origin_start: f32,
    origin_end: f32,
    index: usize,
    shot: Shot,
}

/// A scene planned from its script and its cast.
#[derive(Clone, Debug)]
pub struct Staged {
    settings: Settings,
    marks: BTreeMap<String, crate::script::Mark>,
    tracks: BTreeMap<String, Track>,
    shots: Vec<Planned>,
    cues: Vec<(f32, Cue)>,
    length: f32,
    warnings: Vec<String>,
}

struct Cursor<'a> {
    name: String,
    beats: &'a [Beat],
    next: usize,
    t: f32,
    at: Vec3,
    facing: Vec2,
    run: Option<Run>,
    leaving: Option<(Run, f32)>,
    stand: String,
    actor: Option<&'a Actor>,
    track: Track,
    done: bool,
}

enum Want<'a> {
    Stand,
    Clip { clip: &'a str, restart: bool },
    Travel { clip: &'a str, speed: f32 },
}

const WALK: f32 = 1.3;

impl Cursor<'_> {
    fn has(&self, clip: &str) -> bool {
        self.actor
            .is_some_and(|actor| actor.clips.contains_key(clip))
    }

    fn push(&mut self, kind: Kind, seconds: f32, want: &Want<'_>, fade: f32) {
        let t = self.t;
        let run = match *want {
            Want::Stand => {
                let clip = self.stand.clone();
                match &self.run {
                    Some(run) if run.clip == clip && !run.travels => Some(run.clone()),
                    _ => Some(Run {
                        clip,
                        at: t,
                        value: 0.0,
                        rate: 1.0,
                        travels: false,
                    }),
                }
            }
            Want::Clip { clip, restart } => match &self.run {
                Some(run) if !restart && run.clip == clip && !run.travels => Some(run.clone()),
                _ => Some(Run {
                    clip: clip.to_owned(),
                    at: t,
                    value: 0.0,
                    rate: 1.0,
                    travels: false,
                }),
            },
            Want::Travel { clip, speed } => match &self.run {
                Some(run) if run.travels && run.clip == clip => Some(run.clone()),
                _ => Some(Run {
                    clip: clip.to_owned(),
                    at: t,
                    value: 0.0,
                    rate: speed,
                    travels: true,
                }),
            },
        };
        if run != self.run {
            self.leaving = self.run.take().map(|old| (old, t));
        } else if self
            .leaving
            .as_ref()
            .is_some_and(|(_, since)| t >= since + fade)
        {
            self.leaving = None;
        }
        self.run = run;
        let segment = Segment {
            start: t,
            end: t + seconds,
            kind,
            run: self.run.clone(),
            leaving: self.leaving.clone(),
        };
        let (at, facing) = segment.pose_3d(t + seconds);
        self.track.segments.push(segment);
        self.t += seconds;
        self.at = at;
        self.facing = facing;
    }

    fn turn_to(&mut self, to: Vec2, fade: f32) {
        if self.facing.angle_to(to).abs() < 0.02 {
            return;
        }
        let seconds = turn_seconds(self.facing, to);
        self.push(
            Kind::Turn {
                at: self.at,
                from: self.facing,
                to,
                seconds,
            },
            seconds,
            &Want::Stand,
            fade,
        );
    }
}

impl Staged {
    /// Plans `script` with `cast`, each role's person by the role's name, on `stage`.
    ///
    /// # Errors
    ///
    /// Returns [`StageError`] if script validation fails, a required role is uncast, or tracks
    /// deadlock waiting on one another.
    #[allow(
        clippy::too_many_lines,
        reason = "one pass over every track's beats, in the order of their clocks"
    )]
    pub fn plan(
        script: &Script,
        cast: &BTreeMap<String, Actor>,
        lost: &BTreeMap<String, f32>,
        stage: &dyn Stage,
    ) -> Result<Self, StageError> {
        script.check()?;
        let settings = &script.settings;
        let fade = settings.fade;
        let mut warnings = Vec::new();
        let mark_at = |name: &str| script.marks.get(name).map(|mark| Vec2::from(mark.at));
        let mark_pos_3d = |name: &str, fallback_y: f32| {
            script.marks.get(name).map(|mark| {
                let y = mark.y.unwrap_or_else(|| {
                    stage
                        .ground_3d(Vec3::new(mark.at[0], fallback_y, mark.at[1]))
                        .height(fallback_y)
                        .unwrap_or(fallback_y)
                });
                Vec3::new(mark.at[0], y, mark.at[1])
            })
        };
        let mark_facing = |name: &str| {
            script
                .marks
                .get(name)
                .and_then(|mark| mark.facing)
                .map(facing_of)
        };
        let mut cursors: Vec<Cursor> = Vec::new();
        for role in &script.roles {
            let actor = cast.get(&role.name);
            if actor.is_none() && !role.optional {
                return Err(StageError::Uncast(role.name.clone()));
            }
            let beats = script.tracks.get(&role.name).map_or(&[][..], Vec::as_slice);
            let mut cursor = Cursor {
                name: role.name.clone(),
                beats,
                next: 0,
                t: 0.0,
                at: Vec3::ZERO,
                facing: Vec2::Y,
                run: None,
                leaving: None,
                stand: settings.stand.clone(),
                actor,
                track: Track {
                    segments: Vec::new(),
                    seen: Vec::new(),
                    looks: Vec::new(),
                    faces: vec![(f32::NEG_INFINITY, None)],
                    lines: Vec::new(),
                    points: BTreeMap::new(),
                    eyes: actor.map_or(EYES, |actor| actor.eyes),
                    lost: lost.get(&role.name).copied(),
                    end: 0.0,
                },
                done: actor.is_none(),
            };
            if let Some(actor) = actor {
                let start = &actor.start;
                cursor.at = start.at;
                cursor.facing = start.facing.normalize_or(Vec2::Y);
                let mut seen = start.seen;
                cursor.run = match &start.motion {
                    Motion::Rest => None,
                    Motion::Play { clip, time } => Some(Run {
                        clip: clip.clone(),
                        at: 0.0,
                        value: *time,
                        rate: 1.0,
                        travels: false,
                    }),
                    Motion::Travel { clip, metres } => Some(Run {
                        clip: clip.clone(),
                        at: 0.0,
                        value: *metres,
                        rate: actor
                            .clips
                            .get(clip)
                            .map_or(WALK, |facts| facts.speed.max(0.1)),
                        travels: true,
                    }),
                };
                let mut look = start.look.map(LookTo::Start);
                let first = beats.iter().find_map(|beat| match beat {
                    Beat::Walk { to, .. } => mark_at(to),
                    Beat::Place { at } => mark_at(at),
                    _ => None,
                });
                if let Some(enter_name) = role.enter.as_deref()
                    && let Some(enter_pos) = mark_pos_3d(enter_name, start.at.y)
                {
                    let enter_xz = Vec2::new(enter_pos.x, enter_pos.z);
                    let cur_xz = Vec2::new(cursor.at.x, cursor.at.z);
                    let far = first.is_some_and(|first| cur_xz.distance(first) > role.within);
                    if far || !seen {
                        cursor.at = enter_pos;
                        cursor.facing = mark_facing(enter_name)
                            .or_else(|| first.map(|first| (first - enter_xz).normalize_or(Vec2::Y)))
                            .unwrap_or(cursor.facing);
                        cursor.run = None;
                        seen = true;
                        look = None;
                    }
                }
                cursor.track.seen.push((f32::NEG_INFINITY, seen));
                cursor
                    .track
                    .looks
                    .push((f32::NEG_INFINITY, look.unwrap_or(LookTo::Ahead)));
            }
            cursors.push(cursor);
        }

        let mut shots: Vec<Planned> = Vec::new();
        let mut camera_t = 0.0_f32;
        let mut camera_next = 0;
        let mut cues: Vec<(f32, usize, Cue)> = Vec::new();
        let mut order = 0_usize;
        let mut cue = |cues: &mut Vec<(f32, usize, Cue)>, at: f32, what: Cue| {
            cues.push((at, order, what));
            order += 1;
        };

        loop {
            let mut progressed = false;
            let mut turns: Vec<usize> = (0..cursors.len()).filter(|&i| !cursors[i].done).collect();
            turns.sort_by(|&a, &b| cursors[a].t.total_cmp(&cursors[b].t).then(a.cmp(&b)));
            for i in turns {
                if cursors[i].done {
                    continue;
                }
                if cursors[i]
                    .track
                    .lost
                    .is_some_and(|lost| cursors[i].t >= lost)
                {
                    cursors[i].done = true;
                    progressed = true;
                    continue;
                }
                let Some(beat) = cursors[i].beats.get(cursors[i].next) else {
                    cursors[i].done = true;
                    progressed = true;
                    continue;
                };
                let t = cursors[i].t;
                let waited = match beat {
                    Beat::Wait(until) => resolve(until, t, &cursors),
                    _ => Some(t),
                };
                let faced = match beat {
                    Beat::Face(Target::Role(other)) => {
                        match cursors.iter().position(|c| c.name == *other) {
                            Some(j) if cursors[j].actor.is_none() => Some(None),
                            Some(j) if cursors[j].done || still_until(&cursors, j) >= t => {
                                let p = pose_of(&cursors[j], t).0;
                                Some(Some(Vec2::new(p.x, p.z)))
                            }
                            _ => None,
                        }
                    }
                    Beat::Face(Target::Mark(mark)) => Some(mark_at(mark)),
                    _ => Some(None),
                };
                let (Some(until), Some(faced)) = (waited, faced) else {
                    continue;
                };
                let cursor = &mut cursors[i];
                step(
                    cursor,
                    beat,
                    (until, faced),
                    script,
                    stage,
                    &mut warnings,
                    &mut |at, what| cue(&mut cues, at, what),
                );
                cursor.next += 1;
                progressed = true;
            }
            while let Some(shot) = script.camera.get(camera_next) {
                let Some(end) = resolve(&shot.lasts, camera_t, &cursors) else {
                    break;
                };
                if end > camera_t + 1e-4 {
                    shots.push(Planned {
                        start: camera_t,
                        end,
                        origin_start: camera_t,
                        origin_end: end,
                        index: camera_next,
                        shot: shot.clone(),
                    });
                    cue(&mut cues, camera_t, Cue::Shot(camera_next));
                }
                camera_t = camera_t.max(end);
                camera_next += 1;
                progressed = true;
            }
            let roles_done = cursors.iter().all(|cursor| cursor.done);
            if roles_done && camera_next >= script.camera.len() {
                break;
            }
            if !progressed {
                let mut stuck: Vec<String> = cursors
                    .iter()
                    .filter(|cursor| !cursor.done)
                    .map(|cursor| cursor.name.clone())
                    .collect();
                if camera_next < script.camera.len() {
                    stuck.push("the camera".to_owned());
                }
                return Err(StageError::Stuck(stuck));
            }
        }

        let mut length = camera_t;
        let mut tracks = BTreeMap::new();
        for mut cursor in cursors {
            if cursor.actor.is_none() {
                continue;
            }
            // Account for concurrent spoken lines that may outlast the last blocking beat.
            let line_end = cursor
                .track
                .lines
                .iter()
                .map(|l| l.start + l.lasts)
                .fold(0.0_f32, f32::max);
            let natural_end = cursor.t.max(line_end);
            let end = cursor
                .track
                .lost
                .map_or(natural_end, |lost| natural_end.min(lost));
            length = length.max(end);
            cursor.track.end = natural_end;
            cursor.push(
                Kind::Stand {
                    at: cursor.at,
                    facing: cursor.facing,
                },
                f32::INFINITY,
                &Want::Stand,
                fade,
            );
            tracks.insert(cursor.name.clone(), cursor.track);
        }
        for track in tracks.values_mut() {
            track.end = track.end.max(length);
        }

        let absent = |role: &str, t: f32| {
            tracks
                .get(role)
                .is_none_or(|track| track.lost.is_some_and(|lost| t >= lost))
        };
        let usable = |frame: &Frame, t: f32| frame.roles().iter().all(|role| !absent(role, t));
        let mut cut: Vec<Planned> = Vec::new();
        for planned in shots {
            let lost_at = planned
                .shot
                .frame
                .roles()
                .iter()
                .filter_map(|role| tracks.get(*role).and_then(|track| track.lost))
                .filter(|lost| *lost > planned.start && *lost < planned.end)
                .fold(f32::INFINITY, f32::min);
            if lost_at.is_finite() {
                cut.push(Planned {
                    end: lost_at,
                    ..planned.clone()
                });
                cut.push(Planned {
                    start: lost_at,
                    ..planned
                });
            } else {
                cut.push(planned);
            }
        }
        let framed: Vec<Option<Planned>> = cut
            .iter()
            .map(|planned| usable(&planned.shot.frame, planned.start).then(|| planned.clone()))
            .collect();
        let mut shots = Vec::with_capacity(cut.len());
        for (at, planned) in cut.iter().enumerate() {
            let fallback = framed[at]
                .clone()
                .or_else(|| framed[..at].iter().rev().flatten().next().cloned())
                .or_else(|| framed[at + 1..].iter().flatten().next().cloned());
            if let Some(source) = fallback {
                shots.push(Planned {
                    start: planned.start,
                    end: planned.end,
                    // Preserve original timing of the chosen shot so `Move` does not snap!
                    origin_start: source.origin_start,
                    origin_end: source.origin_end,
                    index: planned.index,
                    shot: source.shot,
                });
            }
        }

        cues.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        Ok(Self {
            settings: settings.clone(),
            marks: script.marks.clone(),
            tracks,
            shots,
            cues: cues.into_iter().map(|(at, _, cue)| (at, cue)).collect(),
            length,
            warnings,
        })
    }

    /// Seconds from the start to the end of the scene.
    #[must_use]
    pub const fn length(&self) -> f32 {
        self.length
    }

    /// Warnings generated while making do with missing clips.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The roles played, by name.
    pub fn roles(&self) -> impl Iterator<Item = &str> {
        self.tracks.keys().map(String::as_str)
    }

    /// When `role` reaches `point`, if they do.
    #[must_use]
    pub fn point(&self, role: &str, point: &str) -> Option<f32> {
        self.tracks.get(role)?.points.get(point).copied()
    }

    /// The lines being said at `t`: who says each and what it is.
    pub fn said(&self, t: f32) -> impl Iterator<Item = (&str, &str)> {
        self.tracks.iter().flat_map(move |(role, track)| {
            track
                .lines
                .iter()
                .filter(move |line| t >= line.start && t < line.start + line.lasts)
                .filter(move |_| track.lost.is_none_or(|lost| t < lost))
                .map(move |line| (role.as_str(), line.text.as_str()))
        })
    }

    /// The cues after `from` and up to `to`, in order.
    pub fn cues(&self, from: f32, to: f32) -> impl Iterator<Item = &(f32, Cue)> {
        self.cues
            .iter()
            .filter(move |(at, _)| *at > from && *at <= to)
    }

    /// Each shot as planned: when it starts and ends, and its number in the script.
    pub fn shots(&self) -> impl Iterator<Item = (f32, f32, usize)> + '_ {
        self.shots
            .iter()
            .map(|planned| (planned.start, planned.end, planned.index))
    }

    /// The scene at `t` seconds: every role and the camera (including smooth shot blends
    /// and occlusion pullback).
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "evaluates every role, gaze, expression, and smooth-blended camera shot at time t"
    )]
    pub fn moment(&self, t: f32, stage: &dyn Stage, aspect: f32) -> Moment {
        let t = t.max(0.0);
        let mut unknown = BTreeSet::new();
        let poses: BTreeMap<&str, (Vec3, Vec2, f32)> = self
            .tracks
            .iter()
            .map(|(name, track)| {
                let (tracked_pos, facing) = track.pose_3d(t);
                let height = stage
                    .ground_3d(tracked_pos)
                    .height(tracked_pos.y)
                    .unwrap_or_else(|| {
                        unknown.insert(name.as_str());
                        tracked_pos.y
                    });
                (
                    name.as_str(),
                    (
                        Vec3::new(tracked_pos.x, height, tracked_pos.z),
                        facing,
                        track.eyes,
                    ),
                )
            })
            .collect();
        let mark_point = |name: &str, lift: f32| {
            self.marks.get(name).map(|mark| {
                let fallback_y = mark.y.unwrap_or(0.0);
                let base_y = mark.y.unwrap_or_else(|| {
                    stage
                        .ground_3d(Vec3::new(mark.at[0], fallback_y, mark.at[1]))
                        .height(fallback_y)
                        .unwrap_or(fallback_y)
                });
                Vec3::new(mark.at[0], base_y + lift, mark.at[1])
            })
        };
        let view = self.view(t, &poses, &mark_point, stage, aspect);
        let point_of = |look: &LookTo, own: (Vec3, Vec2, f32)| -> Vec3 {
            let ahead = own.0 + Vec3::new(own.1.x, 0.0, own.1.y) * 4.0 + Vec3::Y * own.2;
            match look {
                LookTo::Start(gaze) => gaze.at,
                LookTo::Ahead => ahead,
                LookTo::At(Target::Mark(mark)) => mark_point(mark, EYES).unwrap_or(ahead),
                LookTo::At(Target::Role(role)) => poses
                    .get(role.as_str())
                    .map_or(ahead, |(feet, _, eyes)| *feet + Vec3::Y * *eyes),
                LookTo::At(Target::Camera) => view.as_ref().map_or(ahead, |view| view.eye),
            }
        };
        let mut actors = BTreeMap::new();
        for (name, track) in &self.tracks {
            let own = poses[name.as_str()];
            let segment = track.segment(t);
            let fade = self.settings.fade;
            let leaving = segment.leaving.as_ref().and_then(|(run, since)| {
                let progress = (t - since) / fade.max(1e-3);
                (progress < 1.0).then(|| Fading {
                    clip: run.clip.clone(),
                    time: run.seconds(t),
                    progress: progress.max(0.0),
                })
            });
            let now = track
                .looks
                .iter()
                .rposition(|(when, _)| *when <= t)
                .unwrap_or(0);
            let (since, to) = &track.looks[now];
            let share = smooth((t - since) / self.settings.look_fade.max(1e-3));
            let mut gaze_at = point_of(to, own);
            if share < 1.0 && now > 0 {
                gaze_at = point_of(&track.looks[now - 1].1, own).lerp(gaze_at, share);
            }
            let look = match to {
                LookTo::Start(gaze) => Some(Gaze {
                    at: gaze_at,
                    ..*gaze
                }),
                LookTo::Ahead if share >= 1.0 || now == 0 => None,
                _ => Some(Gaze::always(gaze_at)),
            };
            actors.insert(
                name.clone(),
                ActorState {
                    at: own.0,
                    facing: own.1,
                    seen: track.seen(t) && !unknown.contains(name.as_str()),
                    motion: segment
                        .run
                        .as_ref()
                        .map_or(Motion::Rest, |run| run.motion(t)),
                    leaving,
                    look,
                    face: self.face(track, t),
                },
            );
        }
        Moment {
            actors,
            camera: view,
        }
    }

    /// Evaluates expression weights sequentially up to `t` so rapid expression changes or
    /// `Expression(None)` fade-outs never pop upward, then overlays spoken mouth/viseme shapes.
    fn face(&self, track: &Track, t: f32) -> Vec<(String, f32)> {
        let fade = self.settings.face_fade.max(1e-3);
        let weights_of = |expression: &Option<Expression>| -> BTreeMap<String, f32> {
            let mut map = BTreeMap::new();
            if let Some(expr) = expression {
                for (name, w) in face::weights(expr) {
                    *map.entry(name).or_default() += w;
                }
            }
            map
        };

        // Fold transitions in order up to `t` so each transition blends smoothly from the
        // exact weights achieved at the moment it began (no upward pop on early clear!).
        let mut current: BTreeMap<String, f32> = BTreeMap::new();
        for i in 0..track.faces.len() {
            let (since, ref target_expr) = track.faces[i];
            if since > t {
                break;
            }
            let next_t = track
                .faces
                .get(i + 1)
                .map_or(t, |(next_when, _)| next_when.min(t));
            let share = if since.is_infinite() {
                1.0
            } else {
                smooth((next_t - since) / fade)
            };
            let target = weights_of(target_expr);
            if share >= 1.0 {
                current = target;
            } else {
                let mut blended: BTreeMap<String, f32> = BTreeMap::new();
                for (name, w) in &current {
                    let v = w * (1.0 - share);
                    if v > 1e-5 {
                        blended.insert(name.clone(), v);
                    }
                }
                for (name, w) in target {
                    *blended.entry(name).or_default() += w * share;
                }
                current = blended;
            }
        }

        for line in &track.lines {
            if t > line.start && t < line.start + line.lasts {
                let into = t - line.start;
                if line.visemes.is_empty() {
                    for (name, weight) in face::mouth(line.seed, into, line.lasts) {
                        *current.entry(name).or_default() += weight;
                    }
                } else {
                    for (name, weight) in sample_visemes(&line.visemes, into) {
                        *current.entry(name).or_default() += weight;
                    }
                }
            }
        }
        current
            .into_iter()
            .filter(|(_, weight)| *weight > 1e-4)
            .map(|(name, weight)| (name, weight.min(1.0)))
            .collect()
    }

    fn view(
        &self,
        t: f32,
        poses: &BTreeMap<&str, (Vec3, Vec2, f32)>,
        mark_point: &dyn Fn(&str, f32) -> Option<Vec3>,
        stage: &dyn Stage,
        aspect: f32,
    ) -> Option<View> {
        let at = self
            .shots
            .partition_point(|planned| planned.start <= t)
            .checked_sub(1)?;
        let planned = &self.shots[at];
        let eval_shot = |p: &Planned, sample_t: f32| -> Option<View> {
            let span = p.origin_end - p.origin_start;
            let progress = if p.origin_end.is_finite() && span > 1e-4 {
                smooth((sample_t - p.origin_start) / span)
            } else {
                0.0
            };
            camera::frame(
                &p.shot,
                poses,
                mark_point,
                aspect,
                progress,
                (p.index, (sample_t - p.start).max(0.0)),
            )
        };

        let mut view = eval_shot(planned, t)?;

        // Smooth camera blend from previous shot when `shot.blend > 0.0`.
        if planned.shot.blend > 1e-4 && at > 0 {
            let into = t - planned.start;
            if into < planned.shot.blend
                && let Some(prev_view) = eval_shot(&self.shots[at - 1], t)
            {
                let share = smooth(into / planned.shot.blend);
                view = prev_view.lerp(view, share);
            }
        }

        // Camera wall-occlusion pullback so walls/pillars never block a dialogue frame.
        if let Some(hit_t) = stage.raycast_occlusion(view.target, view.eye)
            && hit_t > 0.0
            && hit_t < 1.0
        {
            let dist = view.target.distance(view.eye);
            let margin_t = if dist > 0.3 { 0.15 / dist } else { 0.05 };
            let pull_t = (hit_t - margin_t).clamp(0.15, 1.0);
            view.eye = view.target.lerp(view.eye, pull_t);
        }

        Some(view)
    }
}

/// Samples authored viseme keyframes `(time, shape_name, weight)` at `into` seconds using
/// piecewise linear interpolation per shape.
fn sample_visemes(keys: &[(f32, String, f32)], into: f32) -> Vec<(String, f32)> {
    let mut by_shape: BTreeMap<&str, Vec<(f32, f32)>> = BTreeMap::new();
    for (t, name, w) in keys {
        by_shape.entry(name.as_str()).or_default().push((*t, *w));
    }
    let mut out = Vec::new();
    for (name, mut track) in by_shape {
        track.sort_by(|a, b| a.0.total_cmp(&b.0));
        let pos = track.partition_point(|&(t, _)| t <= into);
        let weight = if pos == 0 {
            0.0
        } else if pos >= track.len() {
            track.last().map_or(0.0, |&(_, w)| w)
        } else {
            let (t0, w0) = track[pos - 1];
            let (t1, w1) = track[pos];
            let span = (t1 - t0).max(1e-5);
            w0 + (w1 - w0) * ((into - t0) / span).clamp(0.0, 1.0)
        };
        if weight > 1e-4 {
            out.push((name.to_owned(), weight.clamp(0.0, 1.0)));
        }
    }
    out
}

fn pose_of(cursor: &Cursor<'_>, t: f32) -> (Vec3, Vec2) {
    if t >= cursor.t || cursor.track.segments.is_empty() {
        (cursor.at, cursor.facing)
    } else {
        cursor.track.pose_3d(t)
    }
}

fn still_until(cursors: &[Cursor<'_>], at: usize) -> f32 {
    let cursor = &cursors[at];
    if let Some(Beat::Wait(Until::Reached(role, point))) = cursor.beats.get(cursor.next)
        && let Some(other) = cursors.iter().find(|other| other.name == *role)
        && other.actor.is_some()
        && !other.track.points.contains_key(point)
        && other.track.lost.is_none()
    {
        return cursor.t.max(other.t);
    }
    cursor.t
}

fn resolve(until: &Until, t: f32, cursors: &[Cursor<'_>]) -> Option<f32> {
    match until {
        Until::For(seconds) => Some(t + seconds.max(0.0)),
        Until::At(at) => Some(t.max(*at)),
        Until::Reached(role, point) => {
            let Some(other) = cursors.iter().find(|cursor| cursor.name == *role) else {
                return Some(t);
            };
            if other.actor.is_none() {
                return Some(t);
            }
            if let Some(reached) = other.track.points.get(point) {
                return Some(t.max(*reached));
            }
            if let Some(lost) = other.track.lost
                && (other.done || other.t >= lost)
            {
                return Some(t.max(lost));
            }
            other.done.then_some(t.max(other.t))
        }
    }
}

#[allow(clippy::too_many_lines, reason = "one arm a beat")]
fn step(
    cursor: &mut Cursor<'_>,
    beat: &Beat,
    (until, faced): (f32, Option<Vec2>),
    script: &Script,
    stage: &dyn Stage,
    warnings: &mut Vec<String>,
    cue: &mut dyn FnMut(f32, Cue),
) {
    let settings = &script.settings;
    let fade = settings.fade;
    let t = cursor.t;
    let name = cursor.name.clone();
    let mark = |mark: &str| script.marks.get(mark).copied();
    let mark_3d = |m: crate::script::Mark, fallback_y: f32| {
        let y = m.y.unwrap_or_else(|| {
            stage
                .ground_3d(Vec3::new(m.at[0], fallback_y, m.at[1]))
                .height(fallback_y)
                .unwrap_or(fallback_y)
        });
        Vec3::new(m.at[0], y, m.at[1])
    };
    match beat {
        Beat::Walk { to, way, gait } => {
            let Some(mark) = mark(to) else {
                return;
            };
            let target_pos = mark_3d(mark, cursor.at.y);
            let points = match way {
                Way::Straight => vec![cursor.at, target_pos],
                Way::Found => {
                    let mut pts = stage.path_3d(cursor.at, target_pos);
                    pts.insert(0, cursor.at);
                    pts.push(target_pos);
                    pts
                }
            };
            let walk = Walk::along_3d(&points);
            if walk.length() > 0.05 {
                let clip = gait
                    .as_deref()
                    .or(cursor.actor.and_then(|actor| actor.gait.as_deref()));
                let clip = clip.filter(|clip| cursor.has(clip));
                if clip.is_none() {
                    warnings.push(format!("`{name}` has no clip to walk in"));
                }
                let speed = clip
                    .and_then(|clip| cursor.actor?.clips.get(clip))
                    .map_or(WALK, |facts| facts.speed.max(0.1));
                let heading = walk.heading(0.0);
                let travelling = cursor.run.as_ref().is_some_and(|run| run.travels);
                if !travelling && cursor.facing.angle_to(heading).abs() > 0.6 {
                    cursor.turn_to(heading, fade);
                }
                let angle = cursor.facing.angle_to(heading).abs();
                let blend = if angle > 0.01 {
                    turn_seconds(cursor.facing, heading)
                } else {
                    0.0
                };
                let seconds = walk.length() / speed;
                let want = clip.map_or(Want::Stand, |clip| Want::Travel { clip, speed });
                cursor.push(
                    Kind::Walk {
                        walk,
                        speed,
                        from: cursor.facing,
                        blend,
                    },
                    seconds,
                    &want,
                    fade,
                );
            }
            if let Some(facing) = mark.facing {
                cursor.turn_to(facing_of(facing), fade);
            }
        }
        Beat::Place { at } => {
            if let Some(mark) = mark(at) {
                cursor.at = mark_3d(mark, cursor.at.y);
                if let Some(facing) = mark.facing {
                    cursor.facing = facing_of(facing);
                }
            }
        }
        Beat::Face(target) => match (target, faced) {
            (Target::Camera, _) => {
                warnings.push(format!("`{name}` cannot turn to face the camera"));
            }
            (_, Some(point)) => {
                let to = point - Vec2::new(cursor.at.x, cursor.at.z);
                if to.length() > 0.05 {
                    cursor.turn_to(to.normalize(), fade);
                }
            }
            _ => {}
        },
        Beat::Play { clip, lasts } => {
            let facts = cursor
                .actor
                .and_then(|actor| actor.clips.get(clip))
                .copied();
            let kind = Kind::Stand {
                at: cursor.at,
                facing: cursor.facing,
            };
            if let Some(facts) = facts {
                let seconds = lasts.unwrap_or(facts.duration);
                let restart = lasts.is_none() || !facts.looped;
                cursor.push(kind, seconds, &Want::Clip { clip, restart }, fade);
            } else {
                warnings.push(format!("`{name}` has no clip `{clip}`"));
                if let Some(seconds) = lasts {
                    cursor.push(kind, *seconds, &Want::Stand, fade);
                }
            }
        }
        Beat::Say {
            line,
            lasts,
            clip,
            audio,
            visemes,
            concurrent,
        } => {
            cue(
                t,
                Cue::Line {
                    role: name.clone(),
                    line: line.clone(),
                    lasts: *lasts,
                    audio: audio.clone(),
                },
            );
            cursor.track.lines.push(SpokenLine {
                start: t,
                lasts: *lasts,
                seed: face::seed_of(line),
                text: line.clone(),
                visemes: visemes.clone(),
            });
            if !*concurrent {
                let clip = clip.as_deref().unwrap_or(&settings.talk);
                let want = if cursor.has(clip) {
                    Want::Clip {
                        clip,
                        restart: false,
                    }
                } else {
                    warnings.push(format!("`{name}` has no clip `{clip}` to talk in"));
                    Want::Stand
                };
                let kind = Kind::Stand {
                    at: cursor.at,
                    facing: cursor.facing,
                };
                cursor.push(kind, *lasts, &want, fade);
            }
        }
        Beat::Interact {
            prop,
            socket,
            clip,
            lasts,
        } => {
            cue(
                t,
                Cue::Interact {
                    role: name.clone(),
                    prop: prop.clone(),
                    socket: socket.clone(),
                },
            );
            let kind = Kind::Stand {
                at: cursor.at,
                facing: cursor.facing,
            };
            if let Some(clip) = clip {
                let facts = cursor
                    .actor
                    .and_then(|actor| actor.clips.get(clip))
                    .copied();
                if let Some(facts) = facts {
                    let seconds = lasts.unwrap_or(facts.duration);
                    let restart = lasts.is_none() || !facts.looped;
                    cursor.push(kind, seconds, &Want::Clip { clip, restart }, fade);
                } else {
                    warnings.push(format!("`{name}` has no clip `{clip}`"));
                    if let Some(seconds) = lasts
                        && *seconds > 0.0
                    {
                        cursor.push(kind, *seconds, &Want::Stand, fade);
                    }
                }
            } else if let Some(seconds) = lasts
                && *seconds > 0.0
            {
                cursor.push(kind, *seconds, &Want::Stand, fade);
            }
        }
        Beat::Choice {
            id,
            prompt,
            options,
        } => {
            cue(
                t,
                Cue::Choice {
                    id: id.clone(),
                    role: name,
                    prompt: prompt.clone(),
                    options: options.clone(),
                },
            );
        }
        Beat::Stand(clip) => {
            if cursor.has(clip) {
                cursor.stand.clone_from(clip);
            } else {
                warnings.push(format!("`{name}` has no clip `{clip}` to stand in"));
            }
        }
        Beat::Wait(_) => {
            if until > t + 1e-4 {
                let kind = Kind::Stand {
                    at: cursor.at,
                    facing: cursor.facing,
                };
                cursor.push(kind, until - t, &Want::Stand, fade);
            }
        }
        Beat::Look(target) => {
            let to = target.clone().map_or(LookTo::Ahead, LookTo::At);
            cursor.track.looks.push((t, to));
        }
        Beat::Expression(expression) => {
            cursor.track.faces.push((t, expression.clone()));
        }
        Beat::Point(point) => {
            cursor.track.points.insert(point.clone(), t);
            cue(
                t,
                Cue::Point {
                    role: name,
                    name: point.clone(),
                },
            );
        }
        Beat::Cue(what) => {
            cue(
                t,
                Cue::Named {
                    role: name,
                    name: what.clone(),
                },
            );
        }
        Beat::Show | Beat::Hide => {
            cursor.track.seen.push((t, matches!(beat, Beat::Show)));
        }
    }
}

/// The way a mark faces, from its degrees about the vertical: 0 faces `+Z`, 90 faces `+X`.
#[must_use]
pub fn facing_of(degrees: f32) -> Vec2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Vec2::new(sin, cos)
}

pub(crate) fn turn_seconds(from: Vec2, to: Vec2) -> f32 {
    0.4 + (TURN - 0.4) * from.angle_to(to).abs() / std::f32::consts::PI
}

pub(crate) fn smooth(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

pub(crate) fn turn(from: Vec2, to: Vec2, share: f32) -> Vec2 {
    let angle = from.angle_to(to);
    Vec2::from_angle(angle * share).rotate(from)
}
