//! Finding the stretch of a take that repeats.
//!
//! A motion model asked for a walk gives an arc: a start, some steps, often a pause, more
//! steps, a stop. The clip is one cycle cut out of the steady part, and where to cut is
//! a search: over every start and every length, the pair whose two ends match best.

use std::ops::RangeInclusive;

use glam::Vec3;

use crate::motion::{Frame, JOINTS, Joint, Motion};

/// A stretch of a take that can repeat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopWindow {
    /// Where it starts, in seconds.
    pub start: f32,
    /// Where it ends, in seconds.
    pub end: f32,
    /// The mean speed over the ground inside it, metres a second.
    pub speed: f32,
    /// How far apart the two ends are: the mean distance between a joint at the start
    /// and the same joint at the end, with the travel taken out, in metres.
    pub seam: f32,
    /// How unsteady the speed is inside it: its standard deviation over its mean.
    pub unsteady: f32,
}

/// How much a metre a second of difference in a joint's velocity across the seam counts
/// against a window, in metres of seam.
const VELOCITY_WEIGHT: f32 = 0.08;
/// How much unsteadiness counts against a window, in metres of seam.
const UNSTEADY_WEIGHT: f32 = 0.05;

/// The best repeating stretch of `motion` whose length in seconds is within `period`
/// and whose mean speed is at least `min_speed`.
///
/// Give a `min_speed` for anything that travels: without one, the best loop of a walk
/// that pauses is the pause.
#[must_use]
pub fn find_loop(
    motion: &Motion,
    period: RangeInclusive<f32>,
    min_speed: f32,
) -> Option<LoopWindow> {
    let frames = &motion.frames;
    let shortest = ((period.start() * motion.fps).round() as usize).max(2);
    let longest = (period.end() * motion.fps).round() as usize;
    // A frame either side of each end, to measure velocity there.
    let last = frames.len().checked_sub(2)?;
    let speeds: Vec<f32> = frames
        .windows(2)
        .map(|pair| ground(hips(&pair[1]) - hips(&pair[0])).length() * motion.fps)
        .collect();
    let mut best: Option<(f32, LoopWindow)> = None;
    for start in 1..last {
        for length in shortest..=longest {
            let end = start + length;
            if end > last {
                break;
            }
            let inside = &speeds[start..end];
            let travel = ground(hips(&frames[end]) - hips(&frames[start])).length();
            let speed = travel * motion.fps / length as f32;
            if speed < min_speed {
                continue;
            }
            let mean = inside.iter().sum::<f32>() / inside.len() as f32;
            let spread = (inside.iter().map(|s| (s - mean).powi(2)).sum::<f32>()
                / inside.len() as f32)
                .sqrt();
            let unsteady = spread / mean.max(0.05);
            let seam = pose_gap(&frames[start], &frames[end]);
            let velocity = velocity_gap(frames, start, end) * motion.fps;
            let score = seam + VELOCITY_WEIGHT * velocity + UNSTEADY_WEIGHT * unsteady;
            if best.as_ref().is_none_or(|(least, _)| score < *least) {
                best = Some((
                    score,
                    LoopWindow {
                        start: start as f32 / motion.fps,
                        end: end as f32 / motion.fps,
                        speed,
                        seam,
                        unsteady,
                    },
                ));
            }
        }
    }
    best.map(|(_, window)| window)
}

fn hips(frame: &Frame) -> Vec3 {
    frame.positions[Joint::Hips as usize]
}

/// A vector's part along the ground.
fn ground(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// A joint's place with the hips' travel over the ground taken out.
fn placed(frame: &Frame, joint: usize) -> Vec3 {
    frame.positions[joint] - ground(hips(frame))
}

/// The mean distance between each joint in `a` and in `b`, travel taken out.
fn pose_gap(a: &Frame, b: &Frame) -> f32 {
    (0..JOINTS)
        .map(|joint| placed(a, joint).distance(placed(b, joint)))
        .sum::<f32>()
        / JOINTS as f32
}

/// The mean difference, in metres a frame, between how each joint moves into `start`
/// and how it moves into `end`.
fn velocity_gap(frames: &[Frame], start: usize, end: usize) -> f32 {
    (0..JOINTS)
        .map(|joint| {
            let into_start = placed(&frames[start + 1], joint) - placed(&frames[start - 1], joint);
            let into_end = placed(&frames[end + 1], joint) - placed(&frames[end - 1], joint);
            (into_start - into_end).length() * 0.5
        })
        .sum::<f32>()
        / JOINTS as f32
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use glam::Quat;

    use super::*;

    /// A take that stands for two seconds, then walks with a 1.2 s cycle at 1.5 m/s.
    fn stop_then_walk() -> Motion {
        let fps = 20.0;
        let mut along = 0.0;
        let frames = (0..200)
            .map(|index| {
                let seconds = index as f32 / fps;
                let walking = seconds >= 2.0;
                if walking {
                    along += 1.5 / fps;
                }
                let phase = if walking {
                    (seconds - 2.0) / 1.2 * TAU
                } else {
                    0.0
                };
                let mut positions = [Vec3::new(0.0, 1.0, along); JOINTS];
                positions[Joint::LeftFoot as usize] += Vec3::new(0.1, -0.9, 0.3 * phase.sin());
                positions[Joint::RightFoot as usize] += Vec3::new(-0.1, -0.9, -0.3 * phase.sin());
                positions[Joint::LeftHand as usize] += Vec3::new(0.3, 0.0, -0.2 * phase.sin());
                positions[Joint::RightHand as usize] += Vec3::new(-0.3, 0.0, 0.2 * phase.sin());
                Frame {
                    rotations: [Quat::IDENTITY; JOINTS],
                    positions,
                }
            })
            .collect();
        Motion {
            fps,
            frames,
            foot_contacts: None,
            smooth_root_pos: None,
            global_root_heading: None,
        }
    }

    #[test]
    fn the_loop_of_a_walk_is_one_cycle_of_its_steady_part() {
        let window = find_loop(&stop_then_walk(), 0.8..=2.0, 0.5).expect("a loop");
        assert!(window.start >= 2.0, "it starts at {}", window.start);
        assert!(
            (window.end - window.start - 1.2).abs() < 0.051,
            "{window:?}"
        );
        assert!((window.speed - 1.5).abs() < 0.05, "{window:?}");
        assert!(window.seam < 0.01, "{window:?}");
    }

    #[test]
    fn without_a_speed_to_reach_the_loop_of_a_walk_that_pauses_is_the_pause() {
        let window = find_loop(&stop_then_walk(), 0.8..=1.5, 0.0).expect("a loop");
        assert!(window.end <= 2.05, "{window:?}");
        assert!(window.speed < 0.05, "{window:?}");
    }

    #[test]
    fn a_take_too_slow_or_too_short_has_no_loop() {
        assert_eq!(find_loop(&stop_then_walk(), 0.8..=2.0, 3.0), None);
        let short = stop_then_walk().window(0.0, 0.5);
        assert_eq!(find_loop(&short, 0.8..=2.0, 0.0), None);
    }
}
