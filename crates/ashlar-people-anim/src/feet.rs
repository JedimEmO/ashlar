//! Feet on the ground: which foot a clip has down, how far a foot that is down slides
//! over the ground, and a terrain-aware [`FootLock`] that holds planted feet without
//! skating, popping, or re-lock oscillation.

use glam::{Quat, Vec3};

use crate::clip::{Clip, FRAMES_PER_SECOND};
use crate::pose::Pose;
use crate::rig::{Rig, Side};

/// How far above where it rests the heel or the ball of a foot may be and still bear
/// weight, metres.
pub const DOWN_HEIGHT: f32 = 0.02;
/// How fast a foot may move over the ground and still bear weight, metres a second.
pub const DOWN_SPEED: f32 = 0.6;
/// How far a held foot may be from where the clip has it before the lock lets it go,
/// metres.
pub const REACH: f32 = 0.3;
/// How far the body may turn from the way it faced when a foot was put down before the
/// lock lets that foot go, radians.
pub const TWIST: f32 = 0.6;
/// Exponential time constant over which a released foot catches up with its clip, seconds.
pub const CATCH_UP: f32 = 0.12;
/// Cooldown after a forced reach/twist unlock before the same foot may lock again, seconds.
const UNLOCK_COOLDOWN: f32 = 0.22;
/// How high a foot let go is lifted for each metre it has to catch up, and the most.
const LIFT: f32 = 0.35;
const MOST_LIFT: f32 = 0.05;
/// A body that moves further than this in a frame (3D) was teleported, metres.
const JUMP: f32 = 1.0;
/// Vertical jump threshold for teleport reset, metres.
const VERTICAL_JUMP: f32 = 0.55;
/// Maximum surface slope angle to which a planted foot aligns, radians (~35 deg).
const MAX_SLOPE_RAD: f32 = 0.61;
/// Pelvis vertical adaptation damping time constant, seconds.
const PELVIS_DAMP: f32 = 0.06;

/// The part of a foot that takes the weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tread {
    /// The heel, with the ankle above it: the foot is flat or rocking back on its heel.
    Heel,
    /// The ball: the heel is up.
    Ball,
}

/// Where a foot is in character space: its ankle and its ball, and which of the two
/// takes the weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foot {
    /// The ankle's joint.
    pub ankle: Vec3,
    /// The ball of the foot, or a point a little ahead of the ankle on a skeleton with
    /// no bone there.
    pub ball: Vec3,
    /// The part that takes the weight: the ball once the heel is raised off it.
    pub tread: Tread,
}

impl Foot {
    /// The point that takes the weight.
    #[must_use]
    pub const fn tread_point(&self) -> Vec3 {
        match self.tread {
            Tread::Heel => self.ankle,
            Tread::Ball => self.ball,
        }
    }
}

/// How far ahead of the ankle the ball of a foot is taken to be on a skeleton with no
/// bone for it, metres for a 1.75 m adult.
const BALL_AHEAD: f32 = 0.13;

/// Where the ball of the foot rests, in the bind pose.
fn ball_rest(rig: &Rig, side: Side) -> Vec3 {
    let leg = rig.leg(side);
    leg.tip.map_or_else(
        || {
            let ankle = rig.bind(leg.end);
            Vec3::new(
                ankle.x,
                rig.ankle_height() * 0.3,
                ankle.z + BALL_AHEAD * rig.scale(),
            )
        },
        |tip| rig.bind(tip),
    )
}

/// Where the foot on `side` is in `pose`, in character space.
#[must_use]
pub fn foot(rig: &Rig, pose: &Pose, side: Side) -> Foot {
    let leg = rig.leg(side);
    let ankle = pose.position(rig, leg.end);
    let ball = leg.tip.map_or_else(
        || {
            let rest = ball_rest(rig, side);
            ankle + pose.world(rig, leg.end) * (rest - rig.bind(leg.end))
        },
        |tip| pose.position(rig, tip),
    );
    let rest = rig.ankle_height() - ball_rest(rig, side).y;
    let tread = if ankle.y - ball.y > rest + HEEL_UP {
        Tread::Ball
    } else {
        Tread::Heel
    };
    Foot { ankle, ball, tread }
}

/// How far the ankle stands higher over the ball than it rests before the heel is up, metres.
const HEEL_UP: f32 = 0.015;

fn low(heights: impl Iterator<Item = f32>, share: f32) -> f32 {
    let mut heights: Vec<f32> = heights.collect();
    heights.sort_by(f32::total_cmp);
    heights
        .get(((heights.len().saturating_sub(1)) as f32 * share) as usize)
        .copied()
        .unwrap_or(0.0)
}

/// Which feet each pose of a clip has down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contacts {
    frames: Vec<[bool; 2]>,
    looped: bool,
}

impl Contacts {
    /// Works out which feet each of `clip`'s poses has down, directly from a compressed
    /// [`crate::CompressedClip`] without expanding the full clip in memory.
    #[must_use]
    pub fn of_compressed(rig: &Rig, clip: &crate::CompressedClip) -> Self {
        let mut scratch = Pose::bind(rig);
        let feet: Vec<[Foot; 2]> = (0..clip.frame_count)
            .map(|f| {
                clip.sample_into(f as f32 / FRAMES_PER_SECOND, &mut scratch);
                Side::BOTH.map(|side| foot(rig, &scratch, side))
            })
            .collect();
        Self::from_feet_samples(
            &feet,
            clip.speed,
            clip.looped,
            clip.travel(),
            clip.contacts(),
        )
    }

    /// Works out which feet each of `clip`'s poses has down.
    ///
    /// Uses kinematic height + velocity detection, fused with model-reported
    /// [`Clip::contacts`] when available.
    #[must_use]
    pub fn of(rig: &Rig, clip: &Clip) -> Self {
        let feet: Vec<[Foot; 2]> = clip
            .frames()
            .iter()
            .map(|pose| Side::BOTH.map(|side| foot(rig, pose, side)))
            .collect();
        Self::from_feet_samples(
            &feet,
            clip.speed,
            clip.looped,
            clip.travel(),
            clip.contacts(),
        )
    }

    fn from_feet_samples(
        feet: &[[Foot; 2]],
        clip_speed: f32,
        looped: bool,
        path: &[f32],
        model_contacts: Option<&[[bool; 2]]>,
    ) -> Self {
        let count = feet.len();
        let step = 1.0 / FRAMES_PER_SECOND;
        let ground = [0, 1].map(|side| {
            (
                low(feet.iter().map(|feet| feet[side].ankle.y), 0.1),
                low(feet.iter().map(|feet| feet[side].ball.y), 0.1),
            )
        });
        let steady = Vec3::Z * clip_speed;
        let frames = (0..count)
            .map(|at| {
                let (before, after, span) = if looped {
                    ((at + count - 1) % count, (at + 1) % count, 2.0 * step)
                } else {
                    let (before, after) = (at.saturating_sub(1), (at + 1).min(count - 1));
                    (before, after, step * (after - before) as f32)
                };
                let travel = match (path.get(before), path.get(after)) {
                    (Some(from), Some(to)) if span > 0.0 => Vec3::Z * ((to - from) / span),
                    _ => steady,
                };
                [0, 1].map(|side| {
                    let here = feet[at][side];
                    let point = |foot: &Foot| match here.tread {
                        Tread::Heel => foot.ankle,
                        Tread::Ball => foot.ball,
                    };
                    let moved = point(&feet[after][side]) - point(&feet[before][side]);
                    let speed = if span > 0.0 {
                        (moved / span + travel).with_y(0.0).length()
                    } else {
                        travel.length()
                    };
                    let (heel, ball) = ground[side];
                    let above = (here.ankle.y - heel).min(here.ball.y - ball);
                    let kinematic = above < DOWN_HEIGHT && speed < DOWN_SPEED;
                    match model_contacts.and_then(|c| c.get(at)) {
                        Some(mc) => kinematic || (mc[side] && above < DOWN_HEIGHT * 2.0),
                        None => kinematic,
                    }
                })
            })
            .collect();
        Self { frames, looped }
    }

    /// How far down each foot is at `time` into the clip, `0..=1`.
    #[must_use]
    pub fn at(&self, time: f32) -> [f32; 2] {
        let count = self.frames.len();
        if count == 0 {
            return [1.0; 2];
        }
        let at = if self.looped {
            (time * FRAMES_PER_SECOND).rem_euclid(count as f32)
        } else {
            (time * FRAMES_PER_SECOND).clamp(0.0, (count - 1) as f32)
        };
        let first = (at.floor() as usize).min(count - 1);
        let next = if self.looped {
            (first + 1) % count
        } else {
            (first + 1).min(count - 1)
        };
        let t = at.fract();
        [0, 1].map(|side| {
            let a = f32::from(u8::from(self.frames[first][side]));
            let b = f32::from(u8::from(self.frames[next][side]));
            a + (b - a) * t
        })
    }

    /// Whether every pose has a foot down: a clip that stands.
    #[must_use]
    pub fn stands(&self) -> bool {
        self.frames.iter().all(|feet| feet[0] || feet[1])
    }
}

/// How far the feet that were down slid over the ground, for each foot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slide {
    /// Metres slid in all.
    pub total: [f32; 2],
    /// The most slid in one spell down.
    pub worst: [f32; 2],
    /// Spells down.
    pub spells: [u32; 2],
}

/// The world place of a point of a person in character space, with their feet at `root`
/// and turned by `yaw` about the vertical.
#[must_use]
pub fn world(root: Vec3, yaw: f32, point: Vec3) -> Vec3 {
    root + Quat::from_rotation_y(yaw) * point
}

/// Measures how far each foot that is down slides over a run of poses.
#[must_use]
pub fn slide<'a>(
    rig: &Rig,
    run: impl IntoIterator<Item = (Vec3, f32, &'a Pose, [f32; 2])>,
) -> Slide {
    let mut slid = Slide::default();
    let mut last: [Option<(Tread, Vec3)>; 2] = [None; 2];
    let mut spell = [0.0f32; 2];
    for (root, yaw, pose, down) in run {
        for (index, side) in Side::BOTH.into_iter().enumerate() {
            if down[index] < 0.5 {
                if last[index].take().is_some() {
                    slid.worst[index] = slid.worst[index].max(spell[index]);
                }
                spell[index] = 0.0;
                continue;
            }
            let foot = foot(rig, pose, side);
            let here = world(root, yaw, foot.tread_point());
            match last[index] {
                Some((tread, was)) if tread == foot.tread => {
                    let moved = (here - was).with_y(0.0).length();
                    slid.total[index] += moved;
                    spell[index] += moved;
                }
                Some(_) => {}
                None => slid.spells[index] += 1,
            }
            last[index] = Some((foot.tread, here));
        }
    }
    for index in 0..2 {
        slid.worst[index] = slid.worst[index].max(spell[index]);
    }
    slid
}

/// A foot held down: where its tread was put down in the world, which part that was,
/// and which way the body faced then.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    at: Vec3,
    tread: Tread,
    yaw: f32,
}

/// Holds each foot that is down where it was put down, adapting smoothly to uneven terrain,
/// slopes, and stairs while eliminating re-lock jitter and twist pops.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootLock {
    held: [Option<Held>; 2],
    /// Where a foot let go is drawn from where the clip has it, in world XZ.
    behind: [Vec3; 2],
    /// Smoothly decayed yaw offset (radians) carried across heel↔ball transitions and release.
    yaw_offset: [f32; 2],
    /// Remaining cooldown seconds after a forced reach/twist unlock to prevent 60 Hz jitter.
    cooldown: [f32; 2],
    /// Smoothly damped vertical pelvis drop (metres, `<= 0`) for uneven terrain / stairs.
    pelvis_drop: f32,
    /// Where the body was last frame, and which way it faced.
    last: Option<(Vec3, f32)>,
}

/// The shortest turn from `from` to `to`, radians.
fn turn(from: f32, to: f32) -> f32 {
    (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

impl FootLock {
    /// Forgets every foot held: for a person put somewhere new, or not posed for a while.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether a foot is held down.
    #[must_use]
    pub fn holds(&self, side: Side) -> bool {
        self.held[side.index()].is_some()
    }

    /// Holds the feet of `pose` that are `down` on flat ground at `root.y`.
    pub fn hold(
        &mut self,
        rig: &Rig,
        pose: &mut Pose,
        (root, yaw): (Vec3, f32),
        down: [f32; 2],
        seconds: f32,
    ) {
        self.hold_on_ground(rig, pose, (root, yaw), down, seconds, |_| (root.y, Vec3::Y));
    }

    /// Holds the feet of `pose` that are `down` on arbitrary terrain, slopes, or stairs.
    ///
    /// `ground_at` receives the world position of a foot and returns `(ground_y, surface_normal)`.
    /// The pelvis drops smoothly so the lower foot reaches sloped/stepped ground without
    /// hyperextension, and planted feet tilt to match `surface_normal`.
    #[allow(clippy::too_many_lines)]
    pub fn hold_on_ground(
        &mut self,
        rig: &Rig,
        pose: &mut Pose,
        (root, yaw): (Vec3, f32),
        down: [f32; 2],
        seconds: f32,
        ground_at: impl Fn(Vec3) -> (f32, Vec3),
    ) {
        let dt = seconds.max(0.0);
        if self.last.is_some_and(|(was, faced)| {
            was.distance(root) > JUMP
                || (was.y - root.y).abs() > VERTICAL_JUMP
                || turn(faced, yaw).abs() > 1.2
        }) {
            self.reset();
        }
        self.last = Some((root, yaw));

        // Frame-rate-independent exponential decay factors.
        let decay = (-dt / CATCH_UP).exp();
        let pelvis_alpha = 1.0 - (-dt / PELVIS_DAMP).exp();
        let facing = Quat::from_rotation_y(yaw);

        // Pass 1: evaluate foot contact state, world ground heights, and required pelvis drop.
        let mut feet_eval = [None; 2];
        let mut desired_drop = 0.0_f32;
        for (index, side) in Side::BOTH.into_iter().enumerate() {
            let f = foot(rig, pose, side);
            let tread = world(root, yaw, f.tread_point());
            let drawn = tread + self.behind[index];

            // Tick forced-unlock cooldown, or clear it early once the clip genuinely lifts the foot.
            if down[index] < 0.35 {
                self.cooldown[index] = 0.0;
            } else {
                self.cooldown[index] = (self.cooldown[index] - dt).max(0.0);
            }

            let mut held = self.held[index];
            if down[index] >= 0.5 && self.cooldown[index] <= 0.0 {
                // Preserve yaw smoothly when transitioning between heel and ball of the same step!
                let now = match held {
                    Some(prev) if prev.tread == f.tread => prev,
                    Some(prev) => Held {
                        at: drawn,
                        tread: f.tread,
                        yaw: prev.yaw,
                    },
                    None => Held {
                        at: drawn,
                        tread: f.tread,
                        yaw: yaw + self.yaw_offset[index],
                    },
                };
                let far = now.at.with_y(0.0).distance(tread.with_y(0.0)) > REACH;
                let twisted = turn(now.yaw, yaw).abs() > TWIST;
                if far || twisted {
                    self.behind[index] = (now.at - tread).with_y(0.0);
                    self.yaw_offset[index] = turn(yaw, now.yaw);
                    self.cooldown[index] = UNLOCK_COOLDOWN;
                    held = None;
                } else {
                    held = Some(now);
                    self.behind[index] = (now.at - tread).with_y(0.0);
                    self.yaw_offset[index] = turn(yaw, now.yaw);
                }
            } else if let Some(was) = held.take() {
                self.behind[index] = (was.at - tread).with_y(0.0);
                self.yaw_offset[index] = turn(yaw, was.yaw);
            }

            if held.is_none() {
                self.behind[index] *= decay;
                self.yaw_offset[index] *= decay;
            }
            self.held[index] = held;

            let target_world_xz = tread + self.behind[index];
            let (surface_y, raw_normal) = ground_at(target_world_xz);
            let ground_dy = surface_y - root.y;
            let plant_weight = down[index].clamp(0.0, 1.0);
            // If ground under a planted foot is lower than root.y, drop pelvis so the leg reaches.
            if ground_dy < 0.0 && plant_weight > 0.1 {
                desired_drop = desired_drop.min(ground_dy * plant_weight);
            }
            let normal = raw_normal.try_normalize().unwrap_or(Vec3::Y);
            feet_eval[index] = Some((f, tread, ground_dy, normal, plant_weight, held.is_some()));
        }

        // Clamp pelvis drop to a safe fraction of leg length and smooth across frames.
        let (thigh, calf) = rig.leg_lengths();
        let max_drop = (thigh + calf) * 0.45;
        let clamped_drop = desired_drop.clamp(-max_drop, 0.0);
        if dt <= 0.0 {
            self.pelvis_drop = clamped_drop;
        } else {
            self.pelvis_drop += (clamped_drop - self.pelvis_drop) * pelvis_alpha;
        }
        if self.pelvis_drop.abs() > 1e-5 {
            pose.pelvis_offset.y += self.pelvis_drop;
        }

        // Pass 2: solve leg IK for each foot that has horizontal hold, yaw carry, or terrain delta.
        let pelvis_fwd = (pose.world(rig, rig.pelvis) * Vec3::Z).normalize_or(Vec3::Z);
        for (index, side) in Side::BOTH.into_iter().enumerate() {
            let Some((f, tread, ground_dy, ground_normal, plant_weight, is_held)) =
                feet_eval[index]
            else {
                continue;
            };
            let behind = self.behind[index];
            let yaw_off = self.yaw_offset[index];
            let slope_cos = ground_normal.dot(Vec3::Y).clamp(-1.0, 1.0);
            let has_terrain =
                ground_dy.abs() > 1e-4 || slope_cos < 0.9999 || self.pelvis_drop.abs() > 1e-5;
            if behind.length_squared() < 1e-8 && yaw_off.abs() < 1e-5 && !has_terrain {
                continue;
            }

            let lift = if is_held {
                0.0
            } else {
                (behind.length() * LIFT).min(MOST_LIFT)
            };
            let twist = Quat::from_rotation_y(yaw_off);
            let leg = rig.leg(side);

            // Surface slope alignment in character space, clamped to MAX_SLOPE_RAD.
            let char_normal = (facing.inverse() * ground_normal).normalize_or(Vec3::Y);
            let slope_rot = if plant_weight > 1e-4 && char_normal.dot(Vec3::Y) < 0.9999 {
                let raw = Quat::from_rotation_arc(Vec3::Y, char_normal);
                let (axis, angle) = raw.to_axis_angle();
                Quat::from_axis_angle(axis, angle.min(MAX_SLOPE_RAD) * plant_weight)
            } else {
                Quat::IDENTITY
            };

            let foot_turn = (slope_rot * twist * pose.world(rig, leg.end)).normalize();
            let toes_turn = leg.tip.map_or(foot_turn, |tip| {
                (slope_rot * twist * pose.world(rig, tip)).normalize()
            });

            let tread_at = facing.inverse()
                * (tread + behind + Vec3::Y * (lift + ground_dy * plant_weight) - root);
            let from_tread = match f.tread {
                Tread::Heel => Vec3::ZERO,
                Tread::Ball => f.ankle - f.ball,
            };
            let ankle = tread_at + (slope_rot * twist) * from_tread;
            let hip = pose.position(rig, leg.upper);
            let knee = pose.position(rig, leg.lower);
            let bend = (knee - hip)
                .reject_from(f.ankle - hip)
                .try_normalize()
                .unwrap_or(pelvis_fwd);
            pose.place_foot(rig, side, ankle, foot_turn, toes_turn, bend);
        }
        rig.apply_twist_bones(pose);
    }
}

#[cfg(test)]
mod tests {
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    use super::*;
    use crate::retarget::{Retarget, retarget};
    use crate::stand::relaxed;
    use crate::{Gait, Motion};

    fn rig() -> Rig {
        let pack = build_synthetic_pack();
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character");
        Rig::new(&person.skeleton).expect("rig")
    }

    fn take(name: &str) -> Clip {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/people/motion");
        let npz = std::fs::read(format!("{dir}/{name}.npz")).expect("the take");
        let sidecar = std::fs::read(format!("{dir}/{name}.json")).expect("its sidecar");
        let take: crate::Take = serde_json::from_slice(&sidecar).expect("a sidecar");
        let motion = Motion::from_npz(&npz).expect("a motion");
        retarget(&motion, &rig(), &Retarget::from(&take)).expect("a clip")
    }

    #[test]
    fn a_tools_head_goes_past_the_hand_further_from_the_chest_in_each_take_of_work() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/people/motion");
        let rig = rig();
        for (name, far) in [
            ("hoe", Some(Side::Right)),
            ("sweep", Some(Side::Right)),
            ("chop", Some(Side::Right)),
            ("put-down", None),
        ] {
            let clip = take(name);
            let [left, right] = clip.reaches(&rig);
            let npz = std::fs::read(format!("{dir}/{name}.npz")).expect("the take");
            let sidecar = std::fs::read(format!("{dir}/{name}.json")).expect("its sidecar");
            let read: crate::Take = serde_json::from_slice(&sidecar).expect("a sidecar");
            let motion = Motion::from_npz(&npz).expect("a motion");
            let [take_left, take_right] = crate::reaches_of(&motion, &Retarget::from(&read));
            match far {
                Some(far) => {
                    assert_eq!(clip.far_hand(&rig), far, "{name}: {left} {right}");
                    assert!(
                        (right - left).abs() > 0.04,
                        "{name} is clear: {left} {right}"
                    );
                    assert_eq!(
                        take_right > take_left,
                        far == Side::Right,
                        "{name} in the take: {take_left} {take_right}"
                    );
                }
                None => assert!(
                    (right - left).abs() < 0.02,
                    "{name} is a tie: {left} {right}"
                ),
            }
        }
    }

    fn walked(clip: &Clip, seconds: f32) -> Vec<(Vec3, f32, Pose, [f32; 2])> {
        let rig = rig();
        let contacts = Contacts::of(&rig, clip);
        (0..(seconds * 60.0) as usize)
            .map(|frame| {
                let t = frame as f32 / 60.0;
                (
                    Vec3::Z * clip.speed * t,
                    0.0,
                    clip.sample(t),
                    contacts.at(t),
                )
            })
            .collect()
    }

    fn slid(run: &[(Vec3, f32, Pose, [f32; 2])]) -> Slide {
        slide(
            &rig(),
            run.iter()
                .map(|(root, yaw, pose, down)| (*root, *yaw, pose, *down)),
        )
    }

    fn held(mut run: Vec<(Vec3, f32, Pose, [f32; 2])>) -> Vec<(Vec3, f32, Pose, [f32; 2])> {
        let rig = rig();
        let mut lock = FootLock::default();
        for (root, yaw, pose, down) in &mut run {
            let free = pose.clone();
            lock.hold(&rig, pose, (*root, *yaw), *down, 1.0 / 60.0);
            for (index, side) in Side::BOTH.into_iter().enumerate() {
                let lifted = foot(&rig, pose, side).tread_point().y
                    - foot(&rig, &free, side).tread_point().y;
                if lifted > 0.01 {
                    down[index] = 0.0;
                }
            }
        }
        run
    }

    #[test]
    fn a_walk_puts_each_foot_down_once_a_step() {
        let rig = rig();
        let walk = take("stroll");
        let contacts = Contacts::of(&rig, &walk);
        let down = |side: usize| {
            contacts
                .frames
                .iter()
                .zip(contacts.frames.iter().cycle().skip(1))
                .filter(|(now, next)| !now[side] && next[side])
                .count()
        };
        for side in 0..2 {
            let share = contacts.frames.iter().filter(|feet| feet[side]).count() as f32
                / contacts.frames.len() as f32;
            assert!(down(side) >= 1, "each foot comes down");
            assert!(
                (0.25..0.85).contains(&share),
                "a foot is down for a share of a step: {share:.2}"
            );
        }
        let standing =
            Clip::new("stand", vec![relaxed(&rig, &Gait::default())], 0.0, true).expect("a pose");
        assert_eq!(Contacts::of(&rig, &standing).at(0.3), [1.0, 1.0]);
    }

    #[test]
    fn a_held_foot_does_not_slide_where_the_clip_would_have_it_slide() {
        for name in ["walk", "stroll", "walk-elegant", "jog"] {
            let clip = take(name);
            let run = walked(&clip, 4.0);
            let free = slid(&run);
            let held = slid(&held(run));
            for side in 0..2 {
                assert!(
                    held.worst[side] < 0.015 && held.worst[side] < free.worst[side] / 4.0,
                    "{name}: a held foot slides {:.1} cm in a step, {:.1} cm free",
                    held.worst[side] * 100.0,
                    free.worst[side] * 100.0
                );
            }
        }
    }

    #[test]
    fn a_walk_that_stops_leaves_its_feet_where_they_were_put_down() {
        let rig = rig();
        let walk = take("walk");
        let stand =
            Clip::new("stand", vec![relaxed(&rig, &Gait::default())], 0.0, true).expect("a pose");
        let (contacts, standing) = (Contacts::of(&rig, &walk), Contacts::of(&rig, &stand));
        let stop = 1.3;
        let fade = 0.45;
        let mut run = Vec::new();
        for frame in 0..150 {
            let t = frame as f32 / 60.0;
            let x = ((t - stop) / fade).clamp(0.0, 1.0);
            let x = x * x * (3.0 - 2.0 * x);
            let root = Vec3::Z * walk.speed * t.min(stop);
            let pose = walk.sample(t).blend(&stand.sample(t), x);
            let (a, b) = (contacts.at(t), standing.at(t));
            run.push((root, 0.0, pose, [0, 1].map(|s| a[s] + (b[s] - a[s]) * x)));
        }
        let free = slid(&run);
        let held = slid(&held(run));
        for side in 0..2 {
            assert!(
                free.total[side] > 0.05 || free.total[1 - side] > 0.05,
                "the walk that runs on slides its feet: {free:?}"
            );
            assert!(
                held.worst[side] < 0.02,
                "held, a foot slides {:.1} cm",
                held.worst[side] * 100.0
            );
        }
    }

    #[test]
    fn a_body_put_somewhere_new_lets_its_feet_go() {
        let rig = rig();
        let stand = relaxed(&rig, &Gait::default());
        let mut lock = FootLock::default();
        let mut pose = stand.clone();
        lock.hold(&rig, &mut pose, (Vec3::ZERO, 0.0), [1.0; 2], 1.0 / 60.0);
        assert!(lock.holds(Side::Left) && lock.holds(Side::Right));
        let mut pose = stand.clone();
        lock.hold(
            &rig,
            &mut pose,
            (Vec3::new(5.0, 0.0, 0.0), 0.0),
            [1.0; 2],
            1.0 / 60.0,
        );
        assert_eq!(pose, stand, "the feet are where the clip has them");

        // Vertical teleport must also reset foot lock!
        let mut pose2 = stand.clone();
        lock.hold(
            &rig,
            &mut pose2,
            (Vec3::new(5.0, 3.0, 0.0), 0.0),
            [1.0; 2],
            1.0 / 60.0,
        );
        assert_eq!(pose2, stand, "vertical teleport resets foot lock");
    }

    #[test]
    fn forced_twist_unlock_does_not_oscillate_on_next_frame() {
        let rig = rig();
        let stand = relaxed(&rig, &Gait::default());
        let mut lock = FootLock::default();
        let mut pose = stand.clone();
        lock.hold(&rig, &mut pose, (Vec3::ZERO, 0.0), [1.0; 2], 1.0 / 60.0);
        assert!(lock.holds(Side::Left));
        // Exceed TWIST threshold -> must unlock and stay unlocked during cooldown (no 60Hz jitter).
        let mut pose2 = stand.clone();
        lock.hold(
            &rig,
            &mut pose2,
            (Vec3::ZERO, TWIST + 0.15),
            [1.0; 2],
            1.0 / 60.0,
        );
        assert!(!lock.holds(Side::Left), "exceeding twist unlocks foot");
        let mut pose3 = stand.clone();
        lock.hold(
            &rig,
            &mut pose3,
            (Vec3::ZERO, TWIST + 0.15),
            [1.0; 2],
            1.0 / 60.0,
        );
        assert!(
            !lock.holds(Side::Left),
            "cooldown prevents immediate re-lock oscillation on next frame"
        );
    }

    #[test]
    fn foot_lock_adapts_pelvis_and_ankles_on_stair_step() {
        let rig = rig();
        let stand = relaxed(&rig, &Gait::default());
        let mut lock = FootLock::default();
        let mut pose = stand.clone();
        // Left foot (`x > 0`) stands on a 0.18m lower step, right foot at y=0.
        let stair = |p: Vec3| {
            if p.x > 0.0 {
                (-0.18, Vec3::Y)
            } else {
                (0.0, Vec3::Y)
            }
        };
        for _ in 0..30 {
            pose = stand.clone();
            lock.hold_on_ground(
                &rig,
                &mut pose,
                (Vec3::ZERO, 0.0),
                [1.0; 2],
                1.0 / 60.0,
                stair,
            );
        }
        let left_ankle = pose.position(&rig, rig.leg(Side::Left).end);
        let right_ankle = pose.position(&rig, rig.leg(Side::Right).end);
        assert!(
            pose.pelvis_offset.y < stand.pelvis_offset.y - 0.12,
            "pelvis drops to reach lower step: {} vs {}",
            pose.pelvis_offset.y,
            stand.pelvis_offset.y
        );
        assert!(
            (left_ankle.y - (rig.ankle_height() - 0.18)).abs() < 0.02,
            "left ankle meets lower step: got {}",
            left_ankle.y
        );
        assert!(
            (right_ankle.y - rig.ankle_height()).abs() < 0.02,
            "right ankle stays on upper step: got {}",
            right_ankle.y
        );
    }
}
