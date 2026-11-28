//! How far a foot that is down slides over the ground, on the bodies the content step
//! cooked: in each clip that travels played at its pace, and as the game's driver blends
//! one clip into another when a walk starts, ends, turns a corner, stops for somebody
//! and goes on, and changes to a run; and where a walk has clips of its own for setting
//! out and stopping, in those as the game plays them. Each is measured with the feet free, as the clips
//! have them, and held by [`FootLock`].
//!
//! ```text
//! cargo run --release -p ashlar-people-anim --example foot_slide -- \
//!     examples/integration-game/assets/people/*.body
//! ```
//!
//! A line a body, a clip and a case: the most one foot slid in one spell down and the
//! slide of both feet a metre walked, in centimetres, free and held.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::format_push_string,
    reason = "a probe that counts frames in floats and prints what it measures"
)]

use std::{env, fs};

use ashlar_people::cooked::{CookedBody, CookedClip};
use ashlar_people_anim::{
    Clip, Contacts, FootLock, Pose, Rig,
    feet::{Slide, slide},
};
use glam::{Quat, Vec2, Vec3};

/// The driver's fade from one clip to another, seconds.
const FADE: f32 = 0.45;
/// Frames a second the game is measured at.
const RATE: f32 = 60.0;

fn clip_of(clip: &CookedClip) -> Option<Clip> {
    let bones = usize::from(clip.bones).max(1);
    let frames = clip
        .rotations
        .chunks(bones)
        .zip(&clip.pelvis_offsets)
        .map(|(rotations, offset)| Pose {
            rotations: rotations.iter().copied().map(Quat::from_array).collect(),
            pelvis_offset: Vec3::from_array(*offset),
        })
        .collect();
    Clip::new(clip.name.clone(), frames, clip.speed, clip.looped).map(|made| {
        made.with_travel(clip.travel.clone())
            .with_contacts(clip.contacts.clone())
    })
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// One frame of a case: where the feet are, which way the body faces, the pose and how
/// far down each foot is.
type Frame = (Vec3, f32, Pose, [f32; 2]);

/// A clip and its contacts, sampled.
struct Played<'a> {
    clip: &'a Clip,
    contacts: Contacts,
}

impl Played<'_> {
    fn at(&self, time: f32) -> (Pose, [f32; 2]) {
        (self.clip.sample(time), self.contacts.at(time))
    }
}

/// `from` at its time fading into `to` at its time by `x`, eased as the game eases.
fn blend(from: (Pose, [f32; 2]), to: (Pose, [f32; 2]), x: f32) -> (Pose, [f32; 2]) {
    let x = ease(x);
    let down = [0, 1].map(|s| from.1[s] + (to.1[s] - from.1[s]) * x);
    (from.0.blend(&to.0, x), down)
}

/// Seconds a body takes to gather its walking pace from a stand.
const EASE: f32 = 0.5;

/// Metres gone `t` seconds after setting out at `pace`, gathering speed over [`EASE`].
fn eased(t: f32, pace: f32) -> f32 {
    if t < EASE {
        pace * t * t / (2.0 * EASE)
    } else {
        pace * (t - EASE / 2.0)
    }
}

fn yaw_of(heading: Vec2) -> f32 {
    heading.x.atan2(heading.y)
}

/// A line walked through `points`, and the heading the game's walk takes along it: the
/// chord 0.45 m either side.
struct Line(Vec<Vec2>);

impl Line {
    fn length(&self) -> f32 {
        self.0.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    fn at(&self, metres: f32) -> Vec2 {
        let mut left = metres.clamp(0.0, self.length());
        for w in self.0.windows(2) {
            let span = w[0].distance(w[1]);
            if left <= span {
                return w[0].lerp(w[1], left / span.max(1e-6));
            }
            left -= span;
        }
        *self.0.last().expect("points")
    }

    fn heading(&self, metres: f32) -> Vec2 {
        (self.at(metres + 0.45) - self.at(metres - 0.45)).normalize_or(Vec2::Y)
    }
}

/// Each case for one walk, the stand and the run, and the walk's own clips of setting out
/// and stopping where it has them.
fn cases(
    walk: &Played,
    stand: &Played,
    run: &Played,
    (start, stop): (Option<&Played>, Option<&Played>),
) -> Vec<(&'static str, Vec<Frame>, f32)> {
    let pace = walk.clip.speed;
    let frames = |seconds: f32| (0..(seconds * RATE) as usize).map(|f| f as f32 / RATE);
    let mut out = Vec::new();

    // Setting out in the walk's own clip, as the game plays it: the stand fades into it
    // over its first frames, the body goes along its path, and the loop comes in over its
    // last frame and is walked on at the walk's pace.
    if let Some(start) = start {
        let lasts = start.clip.duration;
        let gone = start.clip.travelled(lasts);
        let set_out: Vec<Frame> = frames(lasts + 1.5)
            .map(|t| {
                if t < lasts {
                    let (pose, down) = blend(stand.at(t + 3.0), start.at(t), t / FADE);
                    (Vec3::Z * start.clip.travelled(t), 0.0, pose, down)
                } else {
                    let metres = (t - lasts) * pace;
                    let (pose, down) =
                        blend(start.at(lasts), walk.at(metres / pace), (t - lasts) / FADE);
                    (Vec3::Z * (gone + metres), 0.0, pose, down)
                }
            })
            .collect();
        out.push(("start-clip", set_out, gone + 1.5 * pace));
        // The clip alone, along its path: whether its path and its feet agree.
        let alone: Vec<Frame> = frames(lasts)
            .map(|t| {
                let (pose, down) = start.at(t);
                (Vec3::Z * start.clip.travelled(t), 0.0, pose, down)
            })
            .collect();
        out.push(("start-alone", alone, gone));
    }
    // Coming to a stand in the walk's own clip: a loop walked to its end, the stop coming
    // in over its first pose, and the stand over its last.
    if let Some(stop) = stop {
        let lasts = stop.clip.duration;
        let gone = stop.clip.travelled(lasts);
        let stride = walk.clip.duration * pace;
        let come: Vec<Frame> = frames(1.0 + lasts + 1.0)
            .map(|t| {
                if t < 1.0 {
                    let metres = stride - pace * (1.0 - t);
                    let (pose, down) = walk.at(metres / pace);
                    (Vec3::Z * pace * t, 0.0, pose, down)
                } else if t < 1.0 + lasts {
                    let into = t - 1.0;
                    let (pose, down) =
                        blend(walk.at(walk.clip.duration), stop.at(into), into / FADE);
                    (
                        Vec3::Z * (pace + stop.clip.travelled(into)),
                        0.0,
                        pose,
                        down,
                    )
                } else {
                    let after = t - 1.0 - lasts;
                    let (pose, down) = blend(stop.at(lasts), stand.at(t + 3.0), after / FADE);
                    (Vec3::Z * (pace + gone), 0.0, pose, down)
                }
            })
            .collect();
        out.push(("stop-clip", come, pace + gone));
        let alone: Vec<Frame> = frames(lasts)
            .map(|t| {
                let (pose, down) = stop.at(t);
                (Vec3::Z * stop.clip.travelled(t), 0.0, pose, down)
            })
            .collect();
        out.push(("stop-alone", alone, gone));
    }

    // Steady, at the walk's own pace: the plan walks a villager at the speed their walk
    // travels, and one catching up at 115% goes as far into the clip for each metre.
    let steady: Vec<Frame> = frames(6.0)
        .map(|t| {
            let (pose, down) = walk.at(t);
            (Vec3::Z * pace * t, 0.0, pose, down)
        })
        .collect();
    out.push(("steady", steady, pace * 6.0));

    // Setting out from a stand: the body goes at once, the walk comes in over the fade.
    let start: Vec<Frame> = frames(2.0)
        .map(|t| {
            let metres = pace * t;
            let (pose, down) = blend(stand.at(t + 3.0), walk.at(metres / pace), t / FADE);
            (Vec3::Z * metres, 0.0, pose, down)
        })
        .collect();
    out.push(("start", start, pace * 2.0));

    // Coming to a stop: the body stops, the walk runs on past its end as the stand comes in.
    let stop: Vec<Frame> = frames(2.0)
        .map(|t| {
            let walked = (t - 1.0).max(0.0);
            let (pose, down) = blend(walk.at(t), stand.at(t + 3.0), walked / FADE);
            (Vec3::Z * pace * t.min(1.0), 0.0, pose, down)
        })
        .collect();
    out.push(("stop", stop, pace));

    // Setting out with the body gathering speed over `EASE`, the walk as far into its clip
    // as the body has gone, the stand going out over the fade.
    let eased_start: Vec<Frame> = frames(2.0)
        .map(|t| {
            let metres = eased(t, pace);
            let (pose, down) = blend(stand.at(t + 3.0), walk.at(metres / pace), t / FADE);
            (Vec3::Z * metres, 0.0, pose, down)
        })
        .collect();
    out.push(("start-eased", eased_start, eased(2.0, pace)));

    // Coming to a stop with the body slowing over `EASE`, the walk held where it ended as
    // the stand comes in.
    let eased_stop: Vec<Frame> = frames(2.5)
        .map(|t| {
            let metres = eased(1.5, pace) * 2.0 - eased((3.0 - t).max(1.5), pace);
            let metres = if t < 1.5 { eased(t, pace) } else { metres };
            let end = eased(1.5, pace) * 2.0 - eased(1.5, pace);
            let walked_to = metres.min(end);
            let (pose, down) = blend(
                walk.at(walked_to / pace),
                stand.at(t + 3.0),
                (t - 1.5) / FADE,
            );
            (Vec3::Z * walked_to, 0.0, pose, down)
        })
        .collect();
    out.push(("stop-eased", eased_stop, eased(1.5, pace)));

    // A corner of a right angle, its heading rounded as the game rounds it.
    let line = Line(vec![Vec2::ZERO, Vec2::new(0.0, 3.0), Vec2::new(3.0, 3.0)]);
    let corner: Vec<Frame> = frames(line.length() / pace)
        .map(|t| {
            let metres = pace * t;
            let at = line.at(metres);
            let (pose, down) = walk.at(t);
            (
                Vec3::new(at.x, 0.0, at.y),
                yaw_of(line.heading(metres)),
                pose,
                down,
            )
        })
        .collect();
    out.push(("corner", corner, line.length()));

    // Stopped for somebody in the way: the walk holds still where it was and the stand
    // comes in, then the walk comes back in and goes on.
    let held_at = 1.0;
    let go_at = 2.5;
    let stopped: Vec<Frame> = frames(4.0)
        .map(|t| {
            let walking = if t < held_at {
                t
            } else if t < go_at {
                held_at
            } else {
                held_at + (t - go_at) * 1.15
            };
            let toward = if t < held_at {
                0.0
            } else if t < go_at {
                ((t - held_at) / FADE).min(1.0)
            } else {
                (1.0 - (t - go_at) / FADE).max(0.0)
            };
            let (pose, down) = blend(walk.at(walking), stand.at(t + 3.0), toward);
            (Vec3::Z * pace * walking, 0.0, pose, down)
        })
        .collect();
    out.push(("stopped", stopped, pace * (held_at + 1.5 * 1.15)));

    // Breaking into a run mid-walk, as the storm sends them home.
    let switch = 1.0;
    let into_run: Vec<Frame> = frames(2.0)
        .map(|t| {
            let (pose, down, metres) = if t < switch {
                let (pose, down) = walk.at(t);
                (pose, down, pace * t)
            } else {
                let metres = pace * switch + run.clip.speed * (t - switch);
                let after = (t - switch) / FADE;
                let (pose, down) = blend(
                    walk.at(t),
                    run.at((metres - pace * switch) / run.clip.speed),
                    after,
                );
                (pose, down, metres)
            };
            (Vec3::Z * metres, 0.0, pose, down)
        })
        .collect();
    let ran = pace * switch + run.clip.speed;
    out.push(("into-run", into_run, ran));
    out
}

fn measured(rig: &Rig, frames: &[Frame]) -> Slide {
    slide(
        rig,
        frames
            .iter()
            .map(|(root, yaw, pose, down)| (*root, *yaw, pose, *down)),
    )
}

fn main() {
    let gaits = ["walk", "stroll", "walk-elegant", "jog"];
    println!("body clip case: worst spell free/held cm, both feet a metre free/held cm");
    for path in env::args().skip(1) {
        let bytes = fs::read(&path).expect("read");
        let body = CookedBody::from_bytes(&bytes).expect("a body");
        let name = std::path::Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_owned();
        let rig = Rig::from_cooked(&body.bones).expect("a rig");
        let clips: Vec<Clip> = body.clips.iter().filter_map(clip_of).collect();
        let played = |name: &str| {
            clips
                .iter()
                .find(|clip| clip.name == name)
                .map(|clip| Played {
                    clip,
                    contacts: Contacts::of(&rig, clip),
                })
        };
        let (Some(stand), Some(run)) = (played("idle"), played("jog")) else {
            continue;
        };
        for gait in gaits {
            let Some(walk) = played(gait) else {
                continue;
            };
            let (start, stop) = (
                played(&format!("{gait}-start")),
                played(&format!("{gait}-stop")),
            );
            for (case, frames, metres) in
                cases(&walk, &stand, &run, (start.as_ref(), stop.as_ref()))
            {
                if gait == "jog" && case == "into-run" {
                    continue;
                }
                let free = measured(&rig, &frames);
                let mut held = frames.clone();
                let mut lock = FootLock::default();
                for (root, yaw, pose, down) in &mut held {
                    lock.hold(&rig, pose, (*root, *yaw), *down, 1.0 / RATE);
                }
                // A foot the lock has let go is lifted as it catches up: it is stepping,
                // not sliding, while it is off the ground.
                for ((_, _, pose, down), (_, _, free, _)) in held.iter_mut().zip(&frames) {
                    for (index, side) in ashlar_people_anim::Side::BOTH.into_iter().enumerate() {
                        let lifted = ashlar_people_anim::feet::foot(&rig, pose, side)
                            .tread_point()
                            .y
                            - ashlar_people_anim::feet::foot(&rig, free, side)
                                .tread_point()
                                .y;
                        if lifted > 0.01 {
                            down[index] = 0.0;
                        }
                    }
                }
                let held = measured(&rig, &held);
                let worst = |s: &Slide| s.worst[0].max(s.worst[1]) * 100.0;
                let per = |s: &Slide| (s.total[0] + s.total[1]) * 100.0 / metres.max(0.1);
                println!(
                    "{name} {gait} {case}: {:.1}/{:.1} cm, {:.1}/{:.1} cm/m",
                    worst(&free),
                    worst(&held),
                    per(&free),
                    per(&held)
                );
            }
        }
    }
}
