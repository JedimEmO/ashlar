//! Looping clips and the generators that author them.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::gait::Gait;
use crate::pose::Pose;
use crate::rig::{Rig, Side};

/// Poses stored for each second of a clip.
pub const FRAMES_PER_SECOND: f32 = 30.0;

/// The clips every character has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ClipKind {
    /// Standing at ease: breathing, shifting weight and looking about.
    Idle,
    /// Walking.
    Walk,
    /// Running.
    Run,
    /// Standing and talking, with one hand raised in gesture.
    Talk,
}

impl ClipKind {
    /// Every kind, in a fixed order.
    pub const ALL: [Self; 4] = [Self::Idle, Self::Walk, Self::Run, Self::Talk];

    /// Lower-case name, used for animations in exported files.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Talk => "talk",
        }
    }

    /// Authors this clip for one skeleton and one person's gait.
    #[must_use]
    pub fn build(self, rig: &Rig, gait: &Gait) -> Clip {
        let (duration, speed, frame): (f32, f32, Box<dyn Fn(f32) -> Pose + '_>) = match self {
            Self::Idle => (
                8.0,
                0.0,
                Box::new(|phase| standing(rig, gait, phase, false)),
            ),
            Self::Talk => (4.0, 0.0, Box::new(|phase| standing(rig, gait, phase, true))),
            Self::Walk | Self::Run => {
                let stride = Stride::new(rig, gait, self == Self::Run);
                (
                    stride.duration,
                    stride.speed,
                    Box::new(move |phase| stride.pose(rig, gait, phase)),
                )
            }
        };
        let count = (duration * FRAMES_PER_SECOND).round().max(2.0) as usize;
        let frames = (0..count)
            .map(|index| frame(index as f32 / count as f32))
            .collect();
        Clip {
            kind: self,
            duration,
            speed,
            frames,
        }
    }
}

/// A looping animation: poses at even intervals over one cycle.
#[derive(Clone, Debug)]
pub struct Clip {
    /// What the clip shows.
    pub kind: ClipKind,
    /// Length of one cycle in seconds.
    pub duration: f32,
    /// Speed in metres a second at which the body must travel for its feet not to slide.
    /// Zero for a clip that stays in place.
    pub speed: f32,
    frames: Vec<Pose>,
}

impl Clip {
    /// The stored poses. The cycle closes from the last back to the first.
    #[must_use]
    pub fn frames(&self) -> &[Pose] {
        &self.frames
    }

    /// Seconds between two stored poses.
    #[must_use]
    pub fn frame_time(&self) -> f32 {
        self.duration / self.frames.len() as f32
    }

    /// The pose at `time` seconds, wrapping round the cycle.
    #[must_use]
    pub fn sample(&self, time: f32) -> Pose {
        let count = self.frames.len();
        let at = (time / self.duration).rem_euclid(1.0) * count as f32;
        let first = (at.floor() as usize).min(count - 1);
        self.frames[first].blend(&self.frames[(first + 1) % count], at.fract())
    }
}

/// One person's clips.
#[derive(Clone, Debug)]
pub struct ClipSet {
    clips: Vec<Clip>,
}

impl ClipSet {
    /// Authors every clip for a skeleton and a gait.
    #[must_use]
    pub fn build(rig: &Rig, gait: &Gait) -> Self {
        Self {
            clips: ClipKind::ALL
                .iter()
                .map(|kind| kind.build(rig, gait))
                .collect(),
        }
    }

    /// The clip of one kind.
    #[must_use]
    pub fn get(&self, kind: ClipKind) -> &Clip {
        self.clips
            .iter()
            .find(|clip| clip.kind == kind)
            .unwrap_or(&self.clips[0])
    }

    /// Every clip.
    #[must_use]
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }
}

/// The numbers of one walking or running cycle.
#[derive(Clone, Copy, Debug)]
struct Stride {
    /// Seconds for both feet to step once.
    duration: f32,
    speed: f32,
    /// Share of the cycle a foot spends on the ground.
    stance: f32,
    /// Distance a foot travels back under the body while on the ground.
    travel: f32,
    /// Share of that travel that lies ahead of the hip.
    ahead: f32,
    /// Height the foot is lifted in the middle of its swing.
    clearance: f32,
    /// How far the toes point up as the heel lands, in radians.
    strike: f32,
    /// How far the heel has risen as the toes leave, in radians.
    toe_off: f32,
    /// Height of the pelvis above its bind height as a heel lands.
    low: f32,
    /// How far the pelvis rises above `low` over the standing leg.
    rise: f32,
    running: bool,
}

impl Stride {
    fn new(rig: &Rig, gait: &Gait, running: bool) -> Self {
        let scale = rig.scale();
        let (thigh, calf) = rig.leg_lengths();
        let leg = thigh + calf;
        let (speed, cycle_length, stance, ahead) = if running {
            (gait.run_speed, 2.75 * gait.stride, 0.36, 0.40)
        } else {
            (gait.walk_speed, 1.62 * gait.stride, 0.62, 0.52)
        };
        let speed = speed * scale;
        // A stride is set by the leg, so a short person takes more steps, not shorter time.
        let length = cycle_length * leg;
        let duration = length / speed.max(0.05);
        let mut travel = stance * length;

        // The pelvis is as low as it gets when the front leg lands almost straight.
        let hip = rig.bind(rig.leg(Side::Left).upper);
        let foot_x = 0.5 * stance_width(rig, gait);
        let across = (foot_x - hip.x).abs();
        let landed = leg * if running { 0.94 } else { 0.985 };
        travel = travel.min(0.9 * landed / ahead);
        let reach = ahead * travel;
        let drop = (landed * landed - reach * reach - across * across)
            .max(0.0)
            .sqrt();
        let low = rig.ankle_height() + drop - hip.y;
        let straight = (leg * 0.992).powi(2) - across * across;
        let highest = rig.ankle_height() + straight.max(0.0).sqrt() - hip.y;
        let rise = if running {
            0.05 * scale * gait.bounce
        } else {
            (0.034 * scale * gait.bounce).min((highest - low).max(0.0))
        };
        Self {
            duration,
            speed,
            stance,
            travel,
            ahead,
            clearance: scale * if running { 0.16 } else { 0.075 },
            strike: if running { 0.10 } else { 0.30 },
            toe_off: if running { 0.85 } else { 0.62 },
            low,
            rise,
            running,
        }
    }

    /// The pose at `phase` of the cycle, which starts as the left heel lands.
    fn pose(&self, rig: &Rig, gait: &Gait, phase: f32) -> Pose {
        let mut pose = Pose::bind(rig);
        let turn = TAU * phase;
        let sway = gait.sway;
        let (run, walk) = if self.running { (1.0, 0.0) } else { (0.0, 1.0) };

        // The pelvis leads with the hip of the landing leg, lists towards the swinging one
        // and shifts over the standing one.
        let yaw = -(0.085 * walk + 0.13 * run) * sway * turn.cos();
        let roll = (0.05 * walk + 0.035 * run) * sway * turn.sin();
        let lean = 0.025 * walk + 0.13 * run + 0.35 * gait.stoop;
        let height = if self.running {
            // A runner sinks on the standing leg and is highest in flight.
            self.low + self.rise * 0.5 * (1.0 - (2.0 * turn - TAU * self.stance).cos())
        } else {
            self.low + self.rise * 0.5 * (1.0 - (2.0 * turn).cos())
        };
        pose.pelvis_offset = Vec3::new(
            (0.020 * walk + 0.012 * run) * rig.scale() * sway * turn.sin(),
            height,
            0.0,
        );
        pose.rotations[rig.pelvis] =
            Quat::from_rotation_y(yaw) * Quat::from_rotation_z(roll) * Quat::from_rotation_x(lean);

        // The shoulders turn against the hips and stay level.
        spine(
            rig,
            &mut pose,
            -yaw * (1.75 * walk + 1.5 * run),
            -roll * 0.9,
            0.02 * walk + 0.10 * run + gait.stoop,
        );
        head(
            rig,
            &mut pose,
            0.0,
            0.03 * walk + 0.02 * run + 0.4 * gait.stoop,
        );

        for side in Side::BOTH {
            let offset = if side == Side::Left { 0.0 } else { 0.5 };
            let step = self.step((phase + offset).fract());
            let (ankle, foot, toes) = foot_on_path(rig, gait, side, step);
            let knee_toward =
                Quat::from_rotation_y(side.sign() * gait.toe_out + 0.5 * yaw) * Vec3::Z;
            pose.place_foot(rig, side, ankle, foot, toes, knee_toward);

            // An arm swings with the leg across from it.
            let forward = side.sign() * -turn.cos();
            let amount = (0.34 * walk + 0.62 * run) * gait.arm_swing;
            hang_arm(
                rig,
                &mut pose,
                side,
                Arm {
                    swing: amount * forward + 0.08 * run,
                    flex: 0.12 * walk + 1.35 * run + (0.22 * walk + 0.25 * run) * forward.max(0.0),
                    ..Arm::default()
                },
            );
        }
        pose
    }

    /// Where a foot is at `phase` of its own cycle, which starts as its heel lands.
    fn step(&self, phase: f32) -> Step {
        let front = self.ahead * self.travel;
        let back = front - self.travel;
        if phase < self.stance {
            let along = phase / self.stance;
            let landing = (1.0 - along / 0.14).max(0.0);
            let leaving = smoothstep(0.52, 1.0, along);
            Step {
                forward: front + (back - front) * along,
                lift: 0.0,
                pitch: -self.strike * landing + self.toe_off * leaving,
                toes: -self.strike * landing,
            }
        } else {
            let along = (phase - self.stance) / (1.0 - self.stance);
            // Slow away from the ground, fast through the middle, slow into the landing.
            let eased = along - (TAU * along).sin() / TAU;
            let kick = if self.running { 0.9 } else { 0.25 };
            let pitch = self.toe_off
                + (-self.strike - self.toe_off) * smoothstep(0.0, 1.0, along)
                + kick * (PI * along).sin().powi(2) * (1.0 - along);
            Step {
                forward: back + (front - back) * eased,
                lift: self.clearance * (PI * along).sin().powf(0.9),
                pitch,
                toes: pitch * smoothstep(0.0, 0.25, along),
            }
        }
    }
}

/// A foot's place along its path.
#[derive(Clone, Copy, Debug, Default)]
struct Step {
    /// Distance of the foot ahead of where it stands at rest.
    forward: f32,
    /// Height of the foot above the ground.
    lift: f32,
    /// Pitch of the foot in radians: negative with the toes up, positive with the heel up.
    pitch: f32,
    /// Pitch of the front of the foot, which stays flat while the heel rises off it.
    toes: f32,
}

/// Distance between the two feet.
fn stance_width(rig: &Rig, gait: &Gait) -> f32 {
    let left = rig.bind(rig.leg(Side::Left).upper).x;
    let right = rig.bind(rig.leg(Side::Right).upper).x;
    (left - right).abs() * gait.stance_width
}

/// Turns a step into an ankle position and the rotations of the foot and its toes. The foot
/// rocks over its heel while the toes are up and over its ball while the heel is up.
fn foot_on_path(rig: &Rig, gait: &Gait, side: Side, step: Step) -> (Vec3, Quat, Quat) {
    let leg = rig.leg(side);
    let scale = rig.scale();
    let ankle_height = rig.ankle_height();
    let outward = Quat::from_rotation_y(side.sign() * gait.toe_out);
    let turned = outward * Quat::from_rotation_x(step.pitch);

    let heel = Vec3::new(0.0, -ankle_height, -0.045 * scale);
    let ball = leg
        .tip
        .map_or(Vec3::new(0.0, -ankle_height, 0.12 * scale), |tip| {
            let to_ball = rig.bind(tip) - rig.bind(leg.end);
            Vec3::new(0.0, -ankle_height, to_ball.z.max(0.06 * scale))
        });
    let pivot = if step.pitch >= 0.0 { ball } else { heel };
    let flat = Vec3::new(
        side.sign() * 0.5 * stance_width(rig, gait),
        ankle_height,
        rig.bind(leg.end).z + step.forward,
    );
    let ankle = flat + outward * pivot - turned * pivot + Vec3::Y * step.lift;
    (ankle, turned, outward * Quat::from_rotation_x(step.toes))
}

/// Turns, tilts and bends the spine by the given totals, shared between its bones.
fn spine(rig: &Rig, pose: &mut Pose, yaw: f32, roll: f32, pitch: f32) {
    let share = 1.0 / rig.spine.len().max(1) as f32;
    for &bone in &rig.spine {
        pose.rotations[bone] = Quat::from_rotation_y(yaw * share)
            * Quat::from_rotation_z(roll * share)
            * Quat::from_rotation_x(pitch * share);
    }
}

/// Holds the head steady in character space whatever the trunk does, looking `yaw` to the
/// side and `pitch` down. The neck takes half the difference.
fn head(rig: &Rig, pose: &mut Pose, yaw: f32, pitch: f32) {
    let Some(head) = rig.head else {
        return;
    };
    let level = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch);
    if let Some(neck) = rig.neck {
        let chest = rig
            .parent(neck)
            .map_or(Quat::IDENTITY, |parent| pose.world(rig, parent));
        pose.set_world(rig, neck, chest.slerp(level, 0.5));
    }
    pose.set_world(rig, head, level);
}

/// How one arm is held.
#[derive(Clone, Copy, Debug, Default)]
struct Arm {
    /// Swing of the whole arm forward from hanging, in radians.
    swing: f32,
    /// Bend of the elbow beyond the slight bend of a hanging arm, in radians.
    flex: f32,
    /// Swing of the forearm across the body, in radians, for a gesture.
    across: f32,
    /// Turn of the forearm that brings the palm up, in radians.
    palm_up: f32,
    /// Extra curl of the fingers, where 0 is a relaxed hand and 1 a loose fist.
    grip: f32,
}

/// Least and greatest lean of a hanging arm out from vertical, as a slope.
const ARM_OUT_RANGE: (f32, f32) = (0.12, 0.32);
/// Sideways gap between the hip joint and the wrist that keeps the hand off the thigh
/// and off a skirt worn over it, in metres.
const HIP_CLEARANCE_M: f32 = 0.16;
/// Share of the arm's lean taken by the upper arm and by the forearm.
const LEAN_SHARE: (f32, f32) = (1.15, 0.8);
/// Turn of the forearm about its own length that brings the back of the hand forward.
const FOREARM_TURN: f32 = 0.35;
/// Curl of the three joints of a finger, knuckle first, in radians.
const FINGER_CURL: [f32; 3] = [0.26, 0.40, 0.26];

/// Hangs an arm at the side, clear of the hip, then swings and bends it.
fn hang_arm(rig: &Rig, pose: &mut Pose, side: Side, arm: Arm) {
    let limb = rig.arm(side);
    let sign = side.sign();
    let shoulder = rig.bind(limb.upper);
    let length =
        shoulder.distance(rig.bind(limb.lower)) + rig.bind(limb.lower).distance(rig.bind(limb.end));
    let hip = rig.bind(rig.leg(side).upper).x.abs();
    let lean = ((hip + HIP_CLEARANCE_M * rig.scale() - shoulder.x.abs()) / length.max(1e-3))
        .clamp(ARM_OUT_RANGE.0, ARM_OUT_RANGE.1);

    let upper =
        Quat::from_rotation_x(-arm.swing) * Vec3::new(sign * lean * LEAN_SHARE.0, -1.0, -0.05);
    pose.aim(rig, limb.upper, upper, 0.0);
    let fore = Quat::from_rotation_y(-sign * arm.across)
        * Quat::from_rotation_x(-(arm.swing + arm.flex))
        * Vec3::new(sign * lean * LEAN_SHARE.1, -1.0, 0.24);
    pose.aim(rig, limb.lower, fore, sign * (FOREARM_TURN - arm.palm_up));

    let Some(palm) = palm_normal(rig, limb.end) else {
        return;
    };
    let curl = |bone: usize, angle: f32| {
        rig.direction(bone)
            .cross(palm)
            .try_normalize()
            .map_or(Quat::IDENTITY, |axis| Quat::from_axis_angle(axis, angle))
    };
    pose.rotations[limb.end] = curl(limb.end, 0.10);
    for (bone, rotation) in pose.rotations.iter_mut().enumerate() {
        if !descends_from(rig, bone, limb.end) {
            continue;
        }
        if let Some((strength, joint)) = finger_joint(rig.name(bone)) {
            *rotation = curl(bone, FINGER_CURL[joint] * (strength + 1.6 * arm.grip));
        }
    }
}

fn descends_from(rig: &Rig, mut bone: usize, ancestor: usize) -> bool {
    while let Some(parent) = rig.parent(bone) {
        if parent == ancestor {
            return true;
        }
        bone = parent;
    }
    false
}

/// How strongly a finger curls and which joint this is, for a bone such as `ring_02_l`.
/// The outer fingers curl more than the index, as a resting hand does.
fn finger_joint(name: &str) -> Option<(f32, usize)> {
    let base = name
        .strip_suffix("_l")
        .or_else(|| name.strip_suffix("_r"))?;
    let (finger, joint) = base.rsplit_once('_')?;
    let strength = match finger {
        "index" => 0.7,
        "middle" => 0.9,
        "ring" => 1.05,
        "pinky" => 1.15,
        _ => return None,
    };
    let joint = match joint {
        "01" => 0,
        "02" => 1,
        "03" => 2,
        _ => return None,
    };
    Some((strength, joint))
}

/// Unit normal pointing out of the palm in the bind pose, from the spread of the knuckles.
fn palm_normal(rig: &Rig, hand: usize) -> Option<Vec3> {
    let knuckle = |finger: &str| {
        (0..rig.len()).find(|&bone| {
            rig.parent(bone) == Some(hand)
                && rig
                    .name(bone)
                    .strip_suffix("_l")
                    .or_else(|| rig.name(bone).strip_suffix("_r"))
                    .and_then(|base| base.strip_suffix("_01"))
                    == Some(finger)
        })
    };
    let origin = rig.bind(hand);
    let index = rig.bind(knuckle("index")?) - origin;
    let pinky = rig.bind(knuckle("pinky")?) - origin;
    let normal = index.cross(pinky).try_normalize()?;
    // The bind pose holds the palms facing the ground.
    Some(if normal.y > 0.0 { -normal } else { normal })
}

/// A standing pose at `phase` of its cycle: weight shifting from foot to foot, breath, and
/// a head that looks about. With `talking`, the cycle is half as long, the right hand comes
/// up to gesture and the head nods.
fn standing(rig: &Rig, gait: &Gait, phase: f32, talking: bool) -> Pose {
    let mut pose = Pose::bind(rig);
    let scale = rig.scale();
    let turn = TAU * phase;
    // Whole numbers of cycles keep every movement closed over the loop.
    let wave = |cycles: f32, channel: u32| (cycles * turn + gait.phase(channel)).sin();
    let breath = wave(if talking { 1.0 } else { 2.0 }, 1);
    let shift = wave(1.0, 2);

    // Weight settles over one foot and the hip on that side rides up.
    let (thigh, calf) = rig.leg_lengths();
    let hip = rig.bind(rig.leg(Side::Left).upper);
    let across = (0.5 * stance_width(rig, gait) - hip.x).abs();
    let settled = ((thigh + calf) * 0.985).powi(2) - across * across;
    let low = (rig.ankle_height() + settled.max(0.0).sqrt() - hip.y).min(0.0);
    pose.pelvis_offset = Vec3::new(
        0.022 * scale * gait.sway * shift,
        low - 0.004 * scale * (1.0 - shift.abs()),
        0.006 * scale * wave(2.0, 3),
    );
    let roll = 0.030 * gait.sway * shift;
    pose.rotations[rig.pelvis] = Quat::from_rotation_y(0.02 * wave(1.0, 4))
        * Quat::from_rotation_z(roll)
        * Quat::from_rotation_x(0.2 * gait.stoop);
    spine(
        rig,
        &mut pose,
        0.03 * wave(1.0, 5),
        -roll * 1.2,
        gait.stoop + 0.016 * breath,
    );
    let (look, nod) = if talking {
        (0.10 * wave(1.0, 6), 0.03 + 0.05 * wave(3.0, 7))
    } else {
        (
            0.22 * wave(1.0, 6) + 0.08 * wave(3.0, 8),
            0.02 + 0.03 * wave(2.0, 7),
        )
    };
    head(rig, &mut pose, look, nod + 0.4 * gait.stoop);

    for side in Side::BOTH {
        let (ankle, foot, toes) = foot_on_path(rig, gait, side, Step::default());
        let knee_toward = Quat::from_rotation_y(side.sign() * gait.toe_out) * Vec3::Z;
        pose.place_foot(rig, side, ankle, foot, toes, knee_toward);

        let arm = if talking && side == Side::Right {
            // The hand rises in front of the body, palm turning up, and beats as they speak.
            let beat = wave(3.0, 9);
            Arm {
                swing: 0.22 + 0.05 * wave(1.0, 10),
                flex: 1.25 + 0.22 * beat,
                across: 0.25 + 0.12 * wave(2.0, 11),
                palm_up: 0.9 + 0.3 * beat,
                grip: -0.3,
            }
        } else {
            Arm {
                swing: 0.03 * breath + 0.02 * side.sign() * shift,
                flex: 0.02 * breath,
                ..Arm::default()
            }
        };
        hang_arm(rig, &mut pose, side, arm);
    }
    pose
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use ashlar_people::{
        BodyRegionMask, CharacterSpec, FittedSkeleton, build_synthetic_pack, generate_character,
    };

    use super::*;

    fn skeleton() -> FittedSkeleton {
        let pack = build_synthetic_pack();
        generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character")
            .skeleton
    }

    fn rig() -> Rig {
        Rig::new(&skeleton()).expect("rig")
    }

    #[test]
    fn a_walking_foot_on_the_ground_does_not_slide() {
        let rig = rig();
        let gait = Gait::default();
        let clip = ClipKind::Walk.build(&rig, &gait);
        let ankle = rig.leg(Side::Left).end;
        let frames = clip.frames();
        // Flat-footed part of the left foot's stance: after the heel has rolled down and
        // before it lifts.
        let from = (0.2 * 0.62 * frames.len() as f32) as usize;
        let to = (0.5 * 0.62 * frames.len() as f32) as usize;
        for index in from..to {
            let here = frames[index].position(&rig, ankle);
            let next = frames[index + 1].position(&rig, ankle);
            let slid = (next.z - here.z) + clip.speed * clip.frame_time();
            assert!(slid.abs() < 0.004, "the foot slid {slid} m in a frame");
            assert!(
                (here.y - rig.ankle_height()).abs() < 0.004,
                "a standing foot should be on the ground, ankle at {}",
                here.y
            );
        }
    }

    #[test]
    fn legs_keep_their_length_through_every_clip() {
        let rig = rig();
        let (thigh, calf) = rig.leg_lengths();
        for clip in ClipSet::build(&rig, &Gait::default()).clips() {
            for pose in clip.frames() {
                for side in Side::BOTH {
                    let leg = rig.leg(side);
                    let hip = pose.position(&rig, leg.upper);
                    let knee = pose.position(&rig, leg.lower);
                    let foot = pose.position(&rig, leg.end);
                    assert!((hip.distance(knee) - thigh).abs() < 1e-3);
                    assert!((knee.distance(foot) - calf).abs() < 1e-3);
                    assert!(
                        knee.z > hip.z.min(foot.z) - 0.02,
                        "{:?}: a knee bent backwards",
                        clip.kind
                    );
                }
            }
        }
    }

    #[test]
    fn a_clip_closes_on_itself() {
        let rig = rig();
        for clip in ClipSet::build(&rig, &Gait::default()).clips() {
            let frames = clip.frames();
            let last = &frames[frames.len() - 1];
            let first = &frames[0];
            for (a, b) in last.rotations.iter().zip(&first.rotations) {
                assert!(
                    a.angle_between(*b) < 0.35,
                    "{:?} jumps {} rad where it loops",
                    clip.kind,
                    a.angle_between(*b)
                );
            }
        }
    }

    #[test]
    fn standing_feet_stay_planted_while_the_hips_shift() {
        let rig = rig();
        let clip = ClipKind::Idle.build(&rig, &Gait::default());
        let ankle = rig.leg(Side::Left).end;
        let first = clip.frames()[0].position(&rig, ankle);
        let mut hips = (f32::MAX, f32::MIN);
        for pose in clip.frames() {
            assert!(pose.position(&rig, ankle).distance(first) < 0.003);
            hips = (
                hips.0.min(pose.pelvis_offset.x),
                hips.1.max(pose.pelvis_offset.x),
            );
        }
        assert!(hips.1 - hips.0 > 0.02, "the hips should shift");
    }

    #[test]
    fn running_is_faster_and_quicker_than_walking() {
        let rig = rig();
        let gait = Gait::default();
        let walk = ClipKind::Walk.build(&rig, &gait);
        let run = ClipKind::Run.build(&rig, &gait);
        assert!(run.speed > 2.0 * walk.speed);
        assert!(run.duration < walk.duration);
        assert!(
            walk.duration > 0.8 && walk.duration < 1.4,
            "walk cycle {}",
            walk.duration
        );
    }

    #[test]
    fn two_people_do_not_sway_together() {
        let rig = rig();
        let other = Gait {
            seed: 7,
            ..Gait::default()
        };
        let a = ClipKind::Idle.build(&rig, &Gait::default());
        let b = ClipKind::Idle.build(&rig, &other);
        assert_ne!(a.frames()[0].pelvis_offset, b.frames()[0].pelvis_offset);
    }
}
