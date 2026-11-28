//! Retargeting: a take from a motion model, played on a person's own skeleton.
//!
//! The take's skeleton is a T-pose of fixed proportions; a person's is whatever their
//! body came out as, bound with the arms lowered. A joint's rotation in the take is how
//! far it has turned from its rest, so each of our bones is first turned to where the
//! take's bone rests and then by the take's rotation. That carries every joint's twist.
//!
//! Proportions differ, so rotations alone leave the feet a little off the ground or
//! through it. The legs are therefore solved again: each ankle goes where the take's
//! ankle is, scaled by leg length, and the knee bends the way the take's knee does.
//!
//! The take is resampled to the clip's rate, and a loop closed, before the legs are
//! solved, so the feet of the poses kept are the ones the solver put on the ground. Where
//! the take says which feet are down, the clip keeps that too.
//!
//! The model does not move fingers. They take the curl of a resting hand.

use glam::{Quat, Vec3};

use crate::clip::{Clip, FRAMES_PER_SECOND};
use crate::motion::{Frame, JOINTS, Joint, Motion};
use crate::pose::Pose;
use crate::rig::{Rig, Side};
use crate::stand::curl_fingers;

/// How a take becomes a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Retarget {
    /// Name of the clip, such as `walk`.
    pub name: String,
    /// The part of the take to keep, as start and end in seconds. `None` keeps it all.
    pub window: Option<(f32, f32)>,
    /// Whether the clip repeats. A loop is kept in place: the body's travel is taken out
    /// and reported as the clip's speed.
    pub looped: bool,
    /// Seconds at the end of a loop over which its poses are eased into the first.
    pub loop_blend: f32,
    /// The point of the take's first frame that stands at the person's feet.
    pub anchor: Anchor,
    /// How far that point is moved along the ground, in the take's space: where a take
    /// that follows another is placed so its hips start where the other's end. See
    /// [`following`].
    pub shift: Vec3,
    /// Whether a clip played once travels: its path along the ground, straight ahead from
    /// its first frame, is taken out of its poses and kept as [`Clip::travel`], as a loop's
    /// steady travel is taken out and kept as its speed. Setting out from a stand and
    /// coming to one travel so.
    pub travels: bool,
}

/// The point of a take's first frame that becomes the person's own place on the ground.
///
/// A take that stands has its hips over its feet, and either will do. One that sits does
/// not: the feet are out in front of the hips. A clip of sitting down, of sitting and of
/// getting up has to agree on one point for the three to follow each other where the
/// person stands, and the feet are the point that does not move.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Anchor {
    /// The hips.
    #[default]
    Hips,
    /// Halfway between the ankles.
    Feet,
}

/// What is kept beside a take: what to make of it, and where it came from.
///
/// A take cannot be made again without the model and the machine it ran on, so the
/// prompt, the seed and the model are written down next to it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Take {
    /// Name of the clip the take becomes.
    pub name: String,
    /// Whether the clip repeats.
    pub looped: bool,
    /// The part of the take to keep, as start and end in seconds.
    pub window: [f32; 2],
    /// The point of its first frame that stands at the person's feet: the hips, unless
    /// the sidecar says otherwise.
    #[serde(default, skip_serializing_if = "is_hips")]
    pub anchor: Anchor,
    /// The take this one follows, if it is placed by where that one ends: its first
    /// frame's hips stand where the other's last frame leaves them, so a fade from one into
    /// the other does not slide the hips. Sitting follows sitting down, and getting up
    /// follows sitting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// The take whose `.npz` this clip is cut from, when it is not the one of its own name:
    /// a walk's setting out and its stop are cut from the take of the walk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Whether the clip, played once, travels along the ground: see [`Retarget::travels`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub travels: bool,
    /// The text the model was given.
    pub prompt: String,
    /// The seed it was given.
    pub seed: u64,
    /// Which of the samples drawn from that seed in one batch this is.
    #[serde(default)]
    pub sample: u32,
    /// The model's name.
    pub model: String,
    /// Where the model's code is published.
    pub source: String,
    /// The revision of that code the take was made with.
    pub commit: String,
    /// The day it was made.
    pub generated: String,
}

impl Anchor {
    /// Where the anchor is in `frame`, in the take's space.
    fn of(self, frame: &Frame) -> Vec3 {
        match self {
            Self::Hips => frame.positions[Joint::Hips as usize],
            Self::Feet => {
                (frame.positions[Joint::LeftFoot as usize]
                    + frame.positions[Joint::RightFoot as usize])
                    * 0.5
            }
        }
    }
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_hips(anchor: &Anchor) -> bool {
    *anchor == Anchor::Hips
}

impl From<&Take> for Retarget {
    fn from(take: &Take) -> Self {
        Self {
            looped: take.looped,
            anchor: take.anchor,
            travels: take.travels && !take.looped,
            ..Self::looping(take.name.clone()).between(take.window[0], take.window[1])
        }
    }
}

impl Retarget {
    /// A looping clip of the whole take.
    #[must_use]
    pub fn looping(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            window: None,
            looped: true,
            loop_blend: 0.15,
            anchor: Anchor::Hips,
            shift: Vec3::ZERO,
            travels: false,
        }
    }

    /// Keeps only the take between `start` and `end` seconds.
    #[must_use]
    pub fn between(mut self, start: f32, end: f32) -> Self {
        self.window = Some((start, end));
        self
    }
}

/// The part of `motion` that `how` keeps.
fn kept<'a>(motion: &'a Motion, how: &Retarget) -> std::borrow::Cow<'a, Motion> {
    match how.window {
        Some((start, end)) => std::borrow::Cow::Owned(motion.window(start, end)),
        None => std::borrow::Cow::Borrowed(motion),
    }
}

/// Where `how` places the take's own origin, in its space, on the ground.
fn origin_of(motion: &Motion, how: &Retarget) -> Option<Vec3> {
    let first = kept(motion, how).frames.first()?.clone();
    let at = how.anchor.of(&first) + how.shift;
    Some(Vec3::new(at.x, 0.0, at.z))
}

/// The [`Retarget::shift`] that places `motion`, kept and anchored by `how`, so that its
/// first frame's hips stand where `after`, placed by `after_how`, leaves its hips in its
/// last frame. Both are in their takes' own space, and every person's clips are scaled by
/// the same leg length, so what agrees in the takes agrees on each person. Where `after`
/// loops or travels, the travel its clip has taken out is taken out here too. Nothing when
/// either keeps no frames.
///
/// A clip of sitting placed by its feet and one of sitting down placed by theirs do not
/// agree where the hips are, since two takes do not sit the same distance behind their
/// feet; the fade from one to the other slid the hips along the seat. Following moves the
/// feet instead, which the feet's lock holds where they were put down.
#[must_use]
pub fn following(
    motion: &Motion,
    how: &Retarget,
    after: &Motion,
    after_how: &Retarget,
) -> Option<Vec3> {
    let hips = Joint::Hips as usize;
    let after_kept = kept(after, after_how);
    let after_first = after_kept.frames.first()?;
    let after_last = after_kept.frames.last()?;
    let after_origin = origin_of(after, after_how)?;
    let carried_end = if after_how.looped {
        let moved = after_last.positions[hips] - after_first.positions[hips];
        after_origin + Vec3::new(moved.x, 0.0, moved.z)
    } else if after_how.travels {
        let (path, ahead) = on_its_way(&after_kept);
        after_origin + ahead * path.last().copied().unwrap_or(0.0)
    } else {
        after_origin
    };
    let ends = after_last.positions[hips] - carried_end;
    let first = kept(motion, how).frames.first()?.clone();
    let starts = first.positions[hips];
    // The origin that puts this take's first hips at `ends`, less where the anchor alone
    // would put it.
    let origin = starts - ends;
    let anchor = how.anchor.of(&first);
    Some(Vec3::new(origin.x - anchor.x, 0.0, origin.z - anchor.z))
}

/// How far each hand of `motion`, kept as `how` keeps it, is from its chest over the take,
/// left then right, each frame weighted by how fast the hands move there against the
/// chest: [`Clip::reaches`] in the take's own space, for a step that has the take and no
/// person's rig. A take's far hand comes out the same on every person when the two differ
/// by a few centimetres or more.
#[must_use]
pub fn reaches_of(motion: &Motion, how: &Retarget) -> [f32; 2] {
    let kept = kept(motion, how);
    let chest = Joint::Spine3 as usize;
    let hands: Vec<[Vec3; 2]> = kept
        .frames
        .iter()
        .map(|frame| {
            [Joint::LeftHand, Joint::RightHand]
                .map(|hand| frame.positions[hand as usize] - frame.positions[chest])
        })
        .collect();
    let count = hands.len();
    let (mut sums, mut weights) = ([0.0_f32; 2], 0.0_f32);
    for index in 0..count {
        let next = if how.looped {
            (index + 1) % count
        } else {
            (index + 1).min(count - 1)
        };
        let moved =
            hands[index][0].distance(hands[next][0]) + hands[index][1].distance(hands[next][1]);
        for side in 0..2 {
            sums[side] += moved * hands[index][side].length();
        }
        weights += moved;
    }
    if weights <= f32::EPSILON {
        return [0.0; 2];
    }
    sums.map(|sum| sum / weights)
}

/// One of our bones, the take's joint that drives it, and that joint's child, which says
/// where the take's bone points at rest. No child means the bone keeps its own direction.
struct Link {
    bone: usize,
    joint: Joint,
    toward: Option<Joint>,
}

/// The frame `t` of the way from `a` to `b`.
fn blend_frame(a: &Frame, b: &Frame, t: f32) -> Frame {
    Frame {
        rotations: std::array::from_fn(|j| a.rotations[j].slerp(b.rotations[j], t)),
        positions: std::array::from_fn(|j| a.positions[j].lerp(b.positions[j], t)),
    }
}

/// Plays `motion` on `rig` and returns the clip, or `None` when the window holds no frames.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one pass over a take: its size, what travel is taken out of it, and each pose"
)]
pub fn retarget(motion: &Motion, rig: &Rig, how: &Retarget) -> Option<Clip> {
    let cut;
    let motion = match how.window {
        Some((start, end)) => {
            cut = motion.window(start, end);
            &cut
        }
        None => motion,
    };
    let first = motion.frames.first()?;
    let last = motion.frames.last()?;

    // Legs decide the scale, because the feet are what has to meet the ground.
    let source_leg =
        motion.rest_offset(Joint::LeftLeg).length() + motion.rest_offset(Joint::LeftFoot).length();
    let (thigh, calf) = rig.leg_lengths();
    let scale = (thigh + calf) / source_leg.max(1e-3);
    // The lowest the take's ankle gets is its height with the foot flat.
    let source_ankle = motion
        .frames
        .iter()
        .flat_map(|frame| {
            [Joint::LeftFoot, Joint::RightFoot].map(|j| frame.positions[j as usize].y)
        })
        .fold(f32::MAX, f32::min);

    // A loop travels in a straight line at a steady speed; that line is taken out.
    let seconds = motion.duration().max(1.0 / motion.fps);
    let hips = Joint::Hips as usize;
    let travel = if how.looped {
        let moved = last.positions[hips] - first.positions[hips];
        Vec3::new(moved.x, 0.0, moved.z) / seconds
    } else {
        Vec3::ZERO
    };
    let anchor = how.anchor.of(first) + how.shift;
    let origin = Vec3::new(anchor.x, 0.0, anchor.z);
    // A clip played once that travels has its own path taken out: how far the hips have
    // gone straight ahead, smoothed over a step either way so a step's rise and fall of
    // pace stays in the poses as a loop's does.
    let (path, ahead) = if how.travels {
        on_its_way(motion)
    } else {
        (Vec::new(), Vec3::Z)
    };

    // The take at the clip's rate, its travel taken out.
    let steps = (seconds * FRAMES_PER_SECOND).round().max(1.0) as usize;
    let count = if how.looped { steps } else { steps + 1 };
    let sample_motion_at = |time: f32| -> Frame {
        let at = (time * motion.fps).clamp(0.0, (motion.frames.len() - 1) as f32);
        let lower = at.floor() as usize;
        let upper = (lower + 1).min(motion.frames.len() - 1);
        let mut frame = blend_frame(&motion.frames[lower], &motion.frames[upper], at.fract());
        let path_at = if path.is_empty() {
            0.0
        } else {
            let p_lo = path[lower];
            let p_hi = path[upper];
            p_lo + (p_hi - p_lo) * at.fract()
        };
        let carried = origin + travel * time + ahead * path_at;
        for p in &mut frame.positions {
            p.x -= carried.x;
            p.z -= carried.z;
        }
        frame
    };

    // Poses an even step apart over the take: a loop's last is one step short of where
    // it began, a one-shot's last is its end.
    let step_dt = if how.looped {
        seconds / steps as f32
    } else {
        seconds / steps.max(1) as f32
    };
    let mut resampled: Vec<Frame> = (0..count)
        .map(|idx| sample_motion_at(idx as f32 * step_dt))
        .collect();

    // A loop is closed: where the take ends is not quite where it began, and the
    // difference is taken out over the last stretch, so the pose one step past the end is
    // the first.
    if how.looped && resampled.len() > 2 {
        let end = sample_motion_at(seconds);
        let start = resampled[0].clone();
        let rot_fix: [Quat; JOINTS] =
            std::array::from_fn(|j| (start.rotations[j] * end.rotations[j].inverse()).normalize());
        let pos_fix: [Vec3; JOINTS] =
            std::array::from_fn(|j| start.positions[j] - end.positions[j]);
        let blend =
            ((how.loop_blend * FRAMES_PER_SECOND).round() as usize).clamp(1, resampled.len() - 1);
        let from = resampled.len() - blend;
        for (step, frame) in resampled[from..].iter_mut().enumerate() {
            let weight = (step + 1) as f32 / (blend + 1) as f32;
            // Eased in and out, so the seam does not change pace either.
            let w = weight * weight * (3.0 - 2.0 * weight);
            for j in 0..JOINTS {
                frame.rotations[j] =
                    (Quat::IDENTITY.slerp(rot_fix[j], w) * frame.rotations[j]).normalize();
                frame.positions[j] += pos_fix[j] * w;
            }
        }
    }

    let links = links(rig);
    let corrections: Vec<Quat> = links
        .iter()
        .map(|link| {
            link.toward.map_or(Quat::IDENTITY, |child| {
                let rest = motion.rest_offset(child).normalize_or(Vec3::Y);
                Quat::from_rotation_arc(rig.direction(link.bone), rest)
            })
        })
        .collect();

    let pelvis_bind = rig.bind(rig.pelvis);
    let frames: Vec<Pose> = resampled
        .iter()
        .map(|frame| {
            // A point of the take, in our character's space and at our size.
            let place = |point: Vec3| {
                Vec3::new(
                    point.x * scale + pelvis_bind.x,
                    (point.y - source_ankle) * scale + rig.ankle_height(),
                    point.z * scale + pelvis_bind.z,
                )
            };
            let mut pose = Pose::bind(rig);
            pose.pelvis_offset = Vec3::new(
                frame.positions[hips].x * scale,
                place(frame.positions[hips]).y - pelvis_bind.y,
                frame.positions[hips].z * scale,
            );
            for (link, correction) in links.iter().zip(&corrections) {
                pose.set_world(
                    rig,
                    link.bone,
                    frame.rotations[link.joint as usize] * *correction,
                );
            }
            for side in Side::BOTH {
                let (up, knee, foot) = match side {
                    Side::Left => (Joint::LeftUpLeg, Joint::LeftLeg, Joint::LeftFoot),
                    Side::Right => (Joint::RightUpLeg, Joint::RightLeg, Joint::RightFoot),
                };
                let at = |joint: Joint| frame.positions[joint as usize];
                // The knee bends away from the line from hip to ankle, as the take's does.
                let straight = at(foot) - at(up);
                let bend = (at(knee) - at(up)).reject_from(straight);
                let pelvis_fwd = (pose.world(rig, rig.pelvis) * Vec3::Z).normalize_or(Vec3::Z);
                let toward = bend.try_normalize().unwrap_or(pelvis_fwd);
                let leg = rig.leg(side);
                let foot_turn = pose.world(rig, leg.end);
                let toes_turn = leg.tip.map_or(foot_turn, |tip| pose.world(rig, tip));
                pose.place_foot(rig, side, place(at(foot)), foot_turn, toes_turn, toward);
            }
            curl_fingers(rig, &mut pose);
            rig.apply_twist_bones(&mut pose);
            pose
        })
        .collect();

    // The feet the take says are down, at the nearest of its frames to each pose.
    let resampled_contacts = motion.foot_contacts.as_ref().map(|src_contacts| {
        (0..count)
            .map(|idx| {
                let t = idx as f32 * step_dt;
                let src_idx =
                    ((t * motion.fps).round() as usize).min(src_contacts.len().saturating_sub(1));
                let c = src_contacts[src_idx];
                [c[0] || c[1], c[2] || c[3]]
            })
            .collect::<Vec<[bool; 2]>>()
    });

    let mut clip = Clip::new(
        how.name.clone(),
        frames,
        travel.length() * scale,
        how.looped,
    )?;
    if let Some(contacts) = resampled_contacts {
        clip = clip.with_contacts(contacts);
    }
    if !path.is_empty() {
        clip = clip.with_travel(at_poses(&path, motion.fps, count, step_dt, scale));
    }
    Some(clip)
}

/// A take's path, sampled at its own rate, at a clip's `count` poses and at our size.
fn at_poses(path: &[f32], fps: f32, count: usize, step_dt: f32, scale: f32) -> Vec<f32> {
    (0..count)
        .map(|index| {
            let at = (index as f32 * step_dt * fps).clamp(0.0, (path.len() - 1) as f32);
            let lower = at.floor() as usize;
            let upper = (lower + 1).min(path.len() - 1);
            (path[lower] + (path[upper] - path[lower]) * at.fract()) * scale
        })
        .collect()
}

/// How far a take's hips have gone along the ground, straight ahead from the first frame
/// to the last, at each frame, smoothed over a third of a second either way and starting
/// from nought; and which way is ahead.
fn on_its_way(motion: &Motion) -> (Vec<f32>, Vec3) {
    let hips = Joint::Hips as usize;
    let (Some(first), Some(last)) = (motion.frames.first(), motion.frames.last()) else {
        return (Vec::new(), Vec3::Z);
    };
    let moved = last.positions[hips] - first.positions[hips];
    let ahead = Vec3::new(moved.x, 0.0, moved.z).normalize_or(Vec3::Z);
    let raw: Vec<f32> = motion
        .frames
        .iter()
        .map(|frame| (frame.positions[hips] - first.positions[hips]).dot(ahead))
        .collect();
    let reach = (motion.fps / 3.0).round().max(1.0) as usize;
    // Past either end the path goes on at the pace it had there, so a clip that ends
    // walking is not smoothed back towards where it was.
    let n = raw.len();
    let span = reach.min(n - 1).max(1);
    let pace_in = (raw[span.min(n - 1)] - raw[0]) / span as f32;
    let pace_out = (raw[n - 1] - raw[n - 1 - span.min(n - 1)]) / span as f32;
    let padded: Vec<f32> = (0..reach)
        .rev()
        .map(|back| raw[0] - pace_in * (back + 1) as f32)
        .chain(raw.iter().copied())
        .chain((0..reach).map(|on| raw[n - 1] + pace_out * (on + 1) as f32))
        .collect();
    let smooth: Vec<f32> = (0..n)
        .map(|index| {
            let window = &padded[index..=index + 2 * reach];
            window.iter().sum::<f32>() / window.len() as f32
        })
        .collect();
    // From nought, and never back: the body does not step back as it sets out or stops.
    let start = smooth[0];
    let mut most = 0.0_f32;
    let path = smooth
        .iter()
        .map(|metres| {
            most = most.max(metres - start);
            most
        })
        .collect();
    (path, ahead)
}

/// The bones the take drives, parents before children.
fn links(rig: &Rig) -> Vec<Link> {
    let mut links = vec![Link {
        bone: rig.pelvis,
        joint: Joint::Hips,
        toward: None,
    }];
    // The take has four spine joints and a person three or fewer. The lowest and the
    // highest are matched and the middle takes the take's third.
    let spine = [Joint::Spine, Joint::Spine2, Joint::Spine3];
    let from = spine.len().saturating_sub(rig.spine.len());
    for (&bone, &joint) in rig.spine.iter().zip(&spine[from..]) {
        links.push(Link {
            bone,
            joint,
            toward: None,
        });
    }
    let mut link = |bone: Option<usize>, joint: Joint, toward: Option<Joint>| {
        if let Some(bone) = bone {
            links.push(Link {
                bone,
                joint,
                toward,
            });
        }
    };
    link(rig.neck, Joint::Neck, None);
    link(rig.head, Joint::Head, None);
    for side in Side::BOTH {
        let arm = rig.arm(side);
        let leg = rig.leg(side);
        let joints = match side {
            Side::Left => [
                Joint::LeftShoulder,
                Joint::LeftArm,
                Joint::LeftForeArm,
                Joint::LeftHand,
                Joint::LeftHandEnd,
                Joint::LeftUpLeg,
                Joint::LeftLeg,
                Joint::LeftFoot,
                Joint::LeftToeBase,
            ],
            Side::Right => [
                Joint::RightShoulder,
                Joint::RightArm,
                Joint::RightForeArm,
                Joint::RightHand,
                Joint::RightHandEnd,
                Joint::RightUpLeg,
                Joint::RightLeg,
                Joint::RightFoot,
                Joint::RightToeBase,
            ],
        };
        let [
            shoulder,
            upper,
            fore,
            hand,
            hand_end,
            up_leg,
            lower_leg,
            foot,
            toes,
        ] = joints;
        link(rig.clavicle(side), shoulder, Some(upper));
        link(Some(arm.upper), upper, Some(fore));
        link(Some(arm.lower), fore, Some(hand));
        link(Some(arm.end), hand, Some(hand_end));
        link(Some(leg.upper), up_leg, Some(lower_leg));
        link(Some(leg.lower), lower_leg, Some(foot));
        // The take's foot rests flat and pointing forward, as ours does, so the foot and
        // the toes take its turn as it is.
        link(Some(leg.end), foot, None);
        link(leg.tip, toes, None);
    }
    links
}

#[cfg(test)]
mod tests {
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    use super::*;
    use crate::motion::tests::walking;

    fn rig() -> Rig {
        let pack = build_synthetic_pack();
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character");
        Rig::new(&person.skeleton).expect("rig")
    }

    #[test]
    fn a_loop_stays_in_place_and_reports_its_speed() {
        let rig = rig();
        let take = walking(41);
        let clip = retarget(&take, &rig, &Retarget::looping("walk")).expect("a clip");
        assert!(clip.looped);
        assert_eq!(
            clip.frames().len(),
            60,
            "two seconds at thirty poses a second"
        );
        let (thigh, calf) = rig.leg_lengths();
        let scale = (thigh + calf) / 0.86;
        assert!(
            (clip.speed - scale).abs() < 0.02,
            "1 m/s at our size, got {}",
            clip.speed
        );
        for pose in clip.frames() {
            assert!(
                pose.pelvis_offset.z.abs() < 0.01,
                "the body should not travel"
            );
        }
    }

    #[test]
    fn the_arms_come_down_from_the_bind_pose_to_the_takes_t_pose() {
        let rig = rig();
        let clip = retarget(&walking(3), &rig, &Retarget::looping("t")).expect("a clip");
        let pose = &clip.frames()[0];
        for side in Side::BOTH {
            let arm = rig.arm(side);
            let reach = pose.position(&rig, arm.lower) - pose.position(&rig, arm.upper);
            // The take holds its arms straight out, turned with the hips by 0.1 rad.
            let level = reach.normalize();
            assert!(
                level.y.abs() < 0.05,
                "an arm in a T-pose is level, got {level}"
            );
            assert!(level.x * side.sign() > 0.95);
        }
    }

    #[test]
    fn the_feet_meet_the_ground_whatever_the_leg_length() {
        let rig = rig();
        let clip = retarget(&walking(5), &rig, &Retarget::looping("stand")).expect("a clip");
        for side in Side::BOTH {
            let ankle = clip.frames()[0].position(&rig, rig.leg(side).end);
            assert!(
                (ankle.y - rig.ankle_height()).abs() < 0.01,
                "the ankle should rest at its own height, got {}",
                ankle.y
            );
        }
    }

    #[test]
    fn a_window_and_a_one_shot_keep_their_ends() {
        let rig = rig();
        let how = Retarget {
            looped: false,
            ..Retarget::looping("step").between(0.5, 1.0)
        };
        let clip = retarget(&walking(41), &rig, &how).expect("a clip");
        assert!(!clip.looped);
        assert_eq!(clip.frames().len(), 16);
        assert!(
            clip.speed.abs() < 1e-6,
            "a one-shot keeps its travel in its poses"
        );
        assert!(clip.frames()[15].pelvis_offset.z > 0.3);
    }

    #[test]
    fn a_take_anchored_at_its_feet_puts_the_person_where_its_feet_are() {
        let rig = rig();
        // A take that sits: the hips 0.3 m behind the feet.
        let mut take = walking(3);
        for frame in &mut take.frames {
            for (joint, position) in frame.positions.iter_mut().enumerate() {
                let foot = matches!(
                    crate::motion::tests::joint_at(joint),
                    Joint::LeftFoot | Joint::RightFoot | Joint::LeftToeBase | Joint::RightToeBase
                );
                if !foot {
                    position.z -= 0.3;
                }
            }
        }
        let once = |anchor| Retarget {
            looped: false,
            anchor,
            ..Retarget::looping("sit")
        };
        let (thigh, calf) = rig.leg_lengths();
        let source =
            take.rest_offset(Joint::LeftLeg).length() + take.rest_offset(Joint::LeftFoot).length();
        let scale = (thigh + calf) / source;
        let hips = retarget(&take, &rig, &once(Anchor::Hips)).expect("a clip");
        let feet = retarget(&take, &rig, &once(Anchor::Feet)).expect("a clip");
        assert!(hips.frames()[0].pelvis_offset.z.abs() < 1e-4);
        assert!(
            (feet.frames()[0].pelvis_offset.z + 0.3 * scale).abs() < 0.01,
            "the hips stand behind the feet, got {}",
            feet.frames()[0].pelvis_offset.z
        );
    }

    #[test]
    fn a_take_that_follows_another_starts_its_hips_where_the_other_leaves_them() {
        let rig = rig();
        // Two takes that sit, by their feet, 0.4 m lower than standing: one that ends with
        // the hips 0.3 m behind the feet, one with them 0.4 m behind all through. A take's
        // first frame gives its bones' lengths, so both start alike.
        let is_foot = |joint: usize| {
            matches!(
                crate::motion::tests::joint_at(joint),
                Joint::LeftFoot | Joint::RightFoot | Joint::LeftToeBase | Joint::RightToeBase
            )
        };
        let mut sit = walking(3);
        for frame in &mut sit.frames {
            for (joint, position) in frame.positions.iter_mut().enumerate() {
                if !is_foot(joint) {
                    *position += Vec3::new(0.0, -0.4, -0.4);
                }
            }
        }
        let mut down = sit.clone();
        let last = down.frames.len() - 1;
        for (joint, position) in down.frames[last].positions.iter_mut().enumerate() {
            if !is_foot(joint) {
                position.z += 0.1;
            }
        }
        let by_feet = |name: &str| Retarget {
            looped: false,
            anchor: Anchor::Feet,
            ..Retarget::looping(name)
        };
        let down_how = by_feet("sit-down");
        let shift = following(&sit, &by_feet("sit"), &down, &down_how).expect("frames");
        let sit_how = Retarget {
            shift,
            ..by_feet("sit")
        };
        let ends = retarget(&down, &rig, &down_how).expect("a clip");
        let starts = retarget(&sit, &rig, &sit_how).expect("a clip");
        let hips = |clip: &Clip, index: usize| clip.frames()[index].position(&rig, rig.pelvis);
        let last = ends.frames().len() - 1;
        assert!(
            hips(&ends, last).distance(hips(&starts, 0)) < 1e-3,
            "the hips meet: {} and {}",
            hips(&ends, last),
            hips(&starts, 0)
        );
        // And the feet are 0.1 m of the take further out instead.
        let (thigh, calf) = rig.leg_lengths();
        let source =
            sit.rest_offset(Joint::LeftLeg).length() + sit.rest_offset(Joint::LeftFoot).length();
        let ankle = starts.frames()[0].position(&rig, rig.leg(Side::Left).end).z
            - ends.frames()[last]
                .position(&rig, rig.leg(Side::Left).end)
                .z;
        assert!(
            (ankle - 0.1 * (thigh + calf) / source).abs() < 0.01,
            "{ankle}"
        );
    }

    #[test]
    fn a_sidecar_without_an_anchor_anchors_at_the_hips() {
        let text = r#"{"name": "idle", "looped": true, "window": [0.0, 1.0], "prompt": "",
            "seed": 0, "model": "", "source": "", "commit": "", "generated": ""}"#;
        let take: Take = serde_json::from_str(text).expect("it reads");
        assert_eq!(take.anchor, Anchor::Hips);
        assert_eq!(take.follows, None);
        let feet: Take =
            serde_json::from_str(&text.replace("\"seed\"", "\"anchor\": \"feet\", \"seed\""))
                .expect("it reads");
        assert_eq!(Retarget::from(&feet).anchor, Anchor::Feet);
    }

    #[test]
    fn a_hand_is_lowest_where_the_body_is() {
        let rig = rig();
        let frames: Vec<Pose> = [0.0, -0.1, -0.35, -0.2, 0.0]
            .into_iter()
            .map(|down| {
                let mut pose = Pose::bind(&rig);
                pose.pelvis_offset.y = down;
                pose
            })
            .collect();
        let clip = Clip::new("pick-up", frames, 0.0, false).expect("poses");
        assert!((clip.lowest_hand(&rig) - 2.0 / FRAMES_PER_SECOND).abs() < 1e-6);
    }
}
