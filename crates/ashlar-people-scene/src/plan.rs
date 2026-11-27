//! A scene planned ahead from its script and the people cast in it, and read back at any
//! time.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Vec2, Vec3};

use crate::{
    EYES, TURN,
    camera::{self, View},
    face,
    script::{Beat, Expression, Frame, Script, ScriptError, Settings, Shot, Target, Until, Way},
    stage::{Actor, Gaze, Line, Motion, Stage},
};

/// Why a scene could not be planned.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum StageError {
    /// The script names something it does not have.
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
pub enum Cue {
    /// A [`Beat::Cue`] of a role's track.
    Named {
        /// Whose track it is on.
        role: String,
        /// Its name.
        name: String,
    },
    /// A line begins: who says it, what it is and for how long.
    Line {
        /// Who says it.
        role: String,
        /// What is said.
        line: String,
        /// Seconds it takes.
        lasts: f32,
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
    /// Whether they are seen: as the script shows or hides them, and never on ground the
    /// stage does not know yet.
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

/// A clip as it runs: its name, the time it was at at a moment, and how fast it runs on,
/// seconds or metres a second.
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

/// How a stretch of a track moves the person.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Stand {
        at: Vec2,
        facing: Vec2,
    },
    Turn {
        at: Vec2,
        from: Vec2,
        to: Vec2,
        seconds: f32,
    },
    Walk {
        line: Line,
        speed: f32,
        from: Vec2,
        blend: f32,
    },
}

/// A stretch of a track, from `start` to `end`, in one clip.
#[derive(Clone, Debug, PartialEq)]
struct Segment {
    start: f32,
    end: f32,
    kind: Kind,
    run: Option<Run>,
    leaving: Option<(Run, f32)>,
}

impl Segment {
    fn pose(&self, t: f32) -> (Vec2, Vec2) {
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
                line,
                speed,
                from,
                blend,
            } => {
                let walked = (into * speed).min(line.length());
                let heading = line.heading(walked);
                let facing = if *blend > 0.0 && into < *blend {
                    turn(*from, heading, smooth(into / blend))
                } else {
                    heading
                };
                (line.at(walked), facing)
            }
        }
    }
}

/// Where a look is going.
#[derive(Clone, Debug, PartialEq)]
enum LookTo {
    /// The look the person had when the scene started.
    Start(Gaze),
    /// Straight ahead, and then nothing.
    Ahead,
    /// Something.
    At(Target),
}

/// A role's track, planned.
#[derive(Clone, Debug, PartialEq)]
struct Track {
    segments: Vec<Segment>,
    seen: Vec<(f32, bool)>,
    looks: Vec<(f32, LookTo)>,
    faces: Vec<(f32, Option<Expression>)>,
    lines: Vec<(f32, f32, u64, String)>,
    points: BTreeMap<String, f32>,
    base: f32,
    eyes: f32,
    lost: Option<f32>,
    end: f32,
}

impl Track {
    fn segment(&self, t: f32) -> &Segment {
        let after = self.segments.partition_point(|segment| segment.start <= t);
        &self.segments[after.saturating_sub(1)]
    }

    fn pose(&self, t: f32) -> (Vec2, Vec2) {
        self.segment(t).pose(t)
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

/// A shot, planned: when it starts and ends, and how it frames.
#[derive(Clone, Debug, PartialEq)]
struct Planned {
    start: f32,
    end: f32,
    index: usize,
    shot: Shot,
}

/// A scene planned from its script and its cast.
///
/// The plan is a function of the script, the people cast, how each stood when it began,
/// the game's [`Stage`] and the roles lost during it, and of nothing else. So
/// [`Staged::moment`] can be asked for any time in any order: a still at twelve seconds
/// is the same each time, and skipping to the end puts everybody where the script leaves
/// them.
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

/// One track being planned.
struct Cursor<'a> {
    name: String,
    beats: &'a [Beat],
    next: usize,
    t: f32,
    at: Vec2,
    facing: Vec2,
    run: Option<Run>,
    leaving: Option<(Run, f32)>,
    stand: String,
    actor: Option<&'a Actor>,
    track: Track,
    done: bool,
}

/// What a track's clip is to be for a stretch.
enum Want<'a> {
    Stand,
    Clip { clip: &'a str, restart: bool },
    Travel { clip: &'a str, speed: f32 },
}

/// A person's walk speed when their clip does not say, metres a second.
const WALK: f32 = 1.3;

impl Cursor<'_> {
    fn has(&self, clip: &str) -> bool {
        self.actor
            .is_some_and(|actor| actor.clips.contains_key(clip))
    }

    /// Adds a stretch of `seconds` moving as `kind` in the clip `want` asks for.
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
        let (at, facing) = segment.pose(t + seconds);
        self.track.segments.push(segment);
        self.t += seconds;
        self.at = at;
        self.facing = facing;
    }

    /// Turns where they stand to `to`, if it is any way round from where they face.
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
    /// `lost` has the roles something stronger took during the scene, and when: their
    /// tracks end there, and whatever waited for them goes on.
    ///
    /// # Errors
    ///
    /// A [`StageError`] when the script names what it does not have, a role that is not
    /// optional has nobody, or the tracks wait for each other.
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
                at: Vec2::ZERO,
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
                    base: 0.0,
                    eyes: actor.map_or(EYES, |actor| actor.eyes),
                    lost: lost.get(&role.name).copied(),
                    end: 0.0,
                },
                done: actor.is_none(),
            };
            if let Some(actor) = actor {
                let start = &actor.start;
                cursor.at = Vec2::new(start.at.x, start.at.z);
                cursor.facing = start.facing.normalize_or(Vec2::Y);
                cursor.track.base = start.at.y;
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
                // Where the track first goes, for whether they are near enough to walk.
                let first = beats.iter().find_map(|beat| match beat {
                    Beat::Walk { to, .. } => mark_at(to),
                    Beat::Place { at } => mark_at(at),
                    _ => None,
                });
                if let Some(enter) = role.enter.as_deref().and_then(mark_at) {
                    let far = first.is_some_and(|first| cursor.at.distance(first) > role.within);
                    if far || !seen {
                        cursor.at = enter;
                        cursor.facing = role
                            .enter
                            .as_deref()
                            .and_then(mark_facing)
                            .or_else(|| first.map(|first| (first - enter).normalize_or(Vec2::Y)))
                            .unwrap_or(cursor.facing);
                        cursor.track.base =
                            stage.ground(enter).height(start.at.y).unwrap_or(start.at.y);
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

        // The camera's track: the shots in order, each from where the last ended.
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
            // The tracks furthest behind go first, so a turn to face somebody finds them
            // where they are at that time.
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
                // What other tracks say about this moment, worked out before this one moves.
                let waited = match beat {
                    Beat::Wait(until) => resolve(until, t, &cursors),
                    _ => Some(t),
                };
                let faced = match beat {
                    Beat::Face(Target::Role(other)) => {
                        match cursors.iter().position(|c| c.name == *other) {
                            Some(j) if cursors[j].actor.is_none() => Some(None),
                            Some(j) if cursors[j].done || still_until(&cursors, j) >= t => {
                                Some(Some(pose_of(&cursors[j], t).0))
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
            // The camera moves on as far as it can.
            while let Some(shot) = script.camera.get(camera_next) {
                let Some(end) = resolve(&shot.lasts, camera_t, &cursors) else {
                    break;
                };
                if end > camera_t + 1e-4 {
                    shots.push(Planned {
                        start: camera_t,
                        end,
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

        // Each track ends standing, as long as anybody wants to read it.
        let mut length = camera_t;
        let mut tracks = BTreeMap::new();
        for mut cursor in cursors {
            if cursor.actor.is_none() {
                continue;
            }
            let end = cursor
                .track
                .lost
                .map_or(cursor.t, |lost| cursor.t.min(lost));
            length = length.max(end);
            cursor.track.end = cursor.t;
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

        // A shot framed on somebody who is not there frames as the shot before it did, or
        // failing one the shot after.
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
        let framed: Vec<Option<Shot>> = cut
            .iter()
            .map(|planned| usable(&planned.shot.frame, planned.start).then(|| planned.shot.clone()))
            .collect();
        let mut shots = Vec::with_capacity(cut.len());
        for (at, planned) in cut.iter().enumerate() {
            let shot = framed[at]
                .clone()
                .or_else(|| framed[..at].iter().rev().flatten().next().cloned())
                .or_else(|| framed[at + 1..].iter().flatten().next().cloned());
            if let Some(shot) = shot {
                shots.push(Planned {
                    shot,
                    ..planned.clone()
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

    /// Seconds from the start to the end of the scene: the last beat of any track or the
    /// end of the last shot.
    #[must_use]
    pub const fn length(&self) -> f32 {
        self.length
    }

    /// What the plan had to make do with: a clip somebody does not have, a turn to face
    /// the camera.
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

    /// The lines being said at `t`: who says each and what it is, in the order of the
    /// roles' names.
    pub fn said(&self, t: f32) -> impl Iterator<Item = (&str, &str)> {
        self.tracks.iter().flat_map(move |(role, track)| {
            track
                .lines
                .iter()
                .filter(move |(start, lasts, ..)| t >= *start && t < start + lasts)
                .filter(move |_| track.lost.is_none_or(|lost| t < lost))
                .map(move |(.., line)| (role.as_str(), line.as_str()))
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

    /// The scene at `t` seconds: every role and the camera, for a screen `aspect` wide
    /// to its height.
    #[must_use]
    pub fn moment(&self, t: f32, stage: &dyn Stage, aspect: f32) -> Moment {
        let t = t.max(0.0);
        // Where each is and which way they face, before anything that looks at them, and
        // whether the ground they stand on is known: nobody is shown on ground that is not.
        let mut unknown = BTreeSet::new();
        let poses: BTreeMap<&str, (Vec3, Vec2, f32)> = self
            .tracks
            .iter()
            .map(|(name, track)| {
                let (at, facing) = track.pose(t);
                let height = stage.ground(at).height(track.base).unwrap_or_else(|| {
                    unknown.insert(name.as_str());
                    track.base
                });
                (
                    name.as_str(),
                    (Vec3::new(at.x, height, at.y), facing, track.eyes),
                )
            })
            .collect();
        let mark_point = |name: &str, lift: f32| {
            self.marks.get(name).map(|mark| {
                let at = Vec2::from(mark.at);
                let height = stage.ground(at).height(0.0).unwrap_or(0.0);
                Vec3::new(at.x, height + lift, at.y)
            })
        };
        let view = self.view(t, &poses, &mark_point, aspect);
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
            // The look: the one it is going to, coming in over the one it was at.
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

    /// The weights of the face's shapes `track` has on at `t`.
    fn face(&self, track: &Track, t: f32) -> Vec<(String, f32)> {
        let now = track
            .faces
            .iter()
            .rposition(|(when, _)| *when <= t)
            .unwrap_or(0);
        let weights_of = |expression: &Option<Expression>| {
            expression.as_ref().map(face::weights).unwrap_or_default()
        };
        let (since, to) = &track.faces[now];
        let share = smooth((t - since) / self.settings.face_fade.max(1e-3));
        let mut weights: BTreeMap<String, f32> = BTreeMap::new();
        for (name, weight) in weights_of(to) {
            *weights.entry(name).or_default() += weight * share;
        }
        if share < 1.0 && now > 0 {
            for (name, weight) in weights_of(&track.faces[now - 1].1) {
                *weights.entry(name).or_default() += weight * (1.0 - share);
            }
        }
        for &(start, lasts, seed, _) in &track.lines {
            if t > start && t < start + lasts {
                for (name, weight) in face::mouth(seed, t - start, lasts) {
                    *weights.entry(name).or_default() += weight;
                }
            }
        }
        weights
            .into_iter()
            .filter(|(_, weight)| *weight > 1e-4)
            .map(|(name, weight)| (name, weight.min(1.0)))
            .collect()
    }

    /// The camera at `t`, framed on where people are.
    fn view(
        &self,
        t: f32,
        poses: &BTreeMap<&str, (Vec3, Vec2, f32)>,
        mark_point: &dyn Fn(&str, f32) -> Option<Vec3>,
        aspect: f32,
    ) -> Option<View> {
        let at = self
            .shots
            .partition_point(|planned| planned.start <= t)
            .checked_sub(1)?;
        let planned = &self.shots[at];
        let progress = if planned.end.is_finite() && planned.end > planned.start {
            smooth((t - planned.start) / (planned.end - planned.start))
        } else {
            0.0
        };
        camera::frame(
            &planned.shot,
            poses,
            mark_point,
            aspect,
            progress,
            (planned.index, t - planned.start),
        )
    }
}

/// Where a track has its person at `t`, at or before where it has got to.
fn pose_of(cursor: &Cursor<'_>, t: f32) -> (Vec2, Vec2) {
    if t >= cursor.t || cursor.track.segments.is_empty() {
        (cursor.at, cursor.facing)
    } else {
        cursor.track.pose(t)
    }
}

/// How far a track has its person where they are: as far as it has got, or, while it
/// waits for another to reach a point, as far as that other has got, since the point
/// comes no earlier.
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

/// When something that lasts `until` from `t` ends, if the other tracks have got far
/// enough to say.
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

/// Plays one beat of a track: `until` is when a wait ends and `faced` where a turn to
/// face something turns to.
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
    match beat {
        Beat::Walk { to, way, gait } => {
            let Some(mark) = mark(to) else {
                return;
            };
            let to = Vec2::from(mark.at);
            let points = match way {
                Way::Straight => vec![cursor.at, to],
                Way::Found => {
                    let mut points = stage.path(cursor.at, to);
                    points.insert(0, cursor.at);
                    points.push(to);
                    points
                }
            };
            let line = Line::along(&points);
            if line.length() > 0.05 {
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
                let heading = line.heading(0.0);
                let travelling = cursor.run.as_ref().is_some_and(|run| run.travels);
                // Standing, they turn before they set off; walking, they turn as they go.
                if !travelling && cursor.facing.angle_to(heading).abs() > 0.6 {
                    cursor.turn_to(heading, fade);
                }
                let angle = cursor.facing.angle_to(heading).abs();
                let blend = if angle > 0.01 {
                    turn_seconds(cursor.facing, heading)
                } else {
                    0.0
                };
                let seconds = line.length() / speed;
                let want = clip.map_or(Want::Stand, |clip| Want::Travel { clip, speed });
                cursor.push(
                    Kind::Walk {
                        line,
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
                cursor.at = Vec2::from(mark.at);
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
                let to = point - cursor.at;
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
        Beat::Say { line, lasts, clip } => {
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
            cue(
                t,
                Cue::Line {
                    role: name,
                    line: line.clone(),
                    lasts: *lasts,
                },
            );
            cursor
                .track
                .lines
                .push((t, *lasts, face::seed_of(line), line.clone()));
            let kind = Kind::Stand {
                at: cursor.at,
                facing: cursor.facing,
            };
            cursor.push(kind, *lasts, &want, fade);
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

/// How long a turn from one heading to another takes: longer the further round it is,
/// and [`TURN`] for a turn right about.
pub(crate) fn turn_seconds(from: Vec2, to: Vec2) -> f32 {
    0.4 + (TURN - 0.4) * from.angle_to(to).abs() / std::f32::consts::PI
}

pub(crate) fn smooth(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// `from` turned towards `to` by `share` of the angle between them, the short way round.
pub(crate) fn turn(from: Vec2, to: Vec2, share: f32) -> Vec2 {
    let angle = from.angle_to(to);
    Vec2::from_angle(angle * share).rotate(from)
}
