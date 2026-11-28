//! A take from a motion model, as the model wrote it.
//!
//! A take is the pose of a 27-joint skeleton at even intervals: each joint's rotation and
//! position in the take's own space, which has `+Y` up, `+Z` forward and the left side at
//! `+X`, in metres, like a person's own. Its rest pose is a T-pose with every joint's
//! frame aligned to the world, so a joint's rotation is how far it has turned from rest.
//!
//! When present in the `.npz` archive, auxiliary motion-model tracks (`foot_contacts`,
//! `smooth_root_pos`, `global_root_heading`) are preserved alongside the frames.

use glam::{Mat3, Quat, Vec3};

use crate::npz::{self, Array, NpzError};
use crate::rig::Side;

/// Number of joints in a take.
pub const JOINTS: usize = 27;

/// The joints of a take, in the order its arrays hold them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs, reason = "the joints are named for what they are")]
#[repr(usize)]
pub enum Joint {
    Hips,
    Spine,
    Spine1,
    Spine2,
    Spine3,
    Neck,
    Head,
    RightShoulder,
    RightArm,
    RightForeArm,
    RightHand,
    RightHandEnd,
    RightHandThumb1,
    LeftShoulder,
    LeftArm,
    LeftForeArm,
    LeftHand,
    LeftHandEnd,
    LeftHandThumb1,
    RightUpLeg,
    RightLeg,
    RightFoot,
    RightToeBase,
    LeftUpLeg,
    LeftLeg,
    LeftFoot,
    LeftToeBase,
}

impl Joint {
    /// All 27 joints in canonical index order.
    pub const ALL: [Self; JOINTS] = [
        Self::Hips,
        Self::Spine,
        Self::Spine1,
        Self::Spine2,
        Self::Spine3,
        Self::Neck,
        Self::Head,
        Self::RightShoulder,
        Self::RightArm,
        Self::RightForeArm,
        Self::RightHand,
        Self::RightHandEnd,
        Self::RightHandThumb1,
        Self::LeftShoulder,
        Self::LeftArm,
        Self::LeftForeArm,
        Self::LeftHand,
        Self::LeftHandEnd,
        Self::LeftHandThumb1,
        Self::RightUpLeg,
        Self::RightLeg,
        Self::RightFoot,
        Self::RightToeBase,
        Self::LeftUpLeg,
        Self::LeftLeg,
        Self::LeftFoot,
        Self::LeftToeBase,
    ];

    /// The joint this one hangs from, or `None` for the hips.
    #[must_use]
    pub const fn parent(self) -> Option<Self> {
        Some(match self {
            Self::Hips => return None,
            Self::Spine | Self::RightUpLeg | Self::LeftUpLeg => Self::Hips,
            Self::Spine1 => Self::Spine,
            Self::Spine2 => Self::Spine1,
            Self::Spine3 => Self::Spine2,
            Self::Neck | Self::RightShoulder | Self::LeftShoulder => Self::Spine3,
            Self::Head => Self::Neck,
            Self::RightArm => Self::RightShoulder,
            Self::RightForeArm => Self::RightArm,
            Self::RightHand => Self::RightForeArm,
            Self::RightHandEnd | Self::RightHandThumb1 => Self::RightHand,
            Self::LeftArm => Self::LeftShoulder,
            Self::LeftForeArm => Self::LeftArm,
            Self::LeftHand => Self::LeftForeArm,
            Self::LeftHandEnd | Self::LeftHandThumb1 => Self::LeftHand,
            Self::RightLeg => Self::RightUpLeg,
            Self::RightFoot => Self::RightLeg,
            Self::RightToeBase => Self::RightFoot,
            Self::LeftLeg => Self::LeftUpLeg,
            Self::LeftFoot => Self::LeftLeg,
            Self::LeftToeBase => Self::LeftFoot,
        })
    }

    /// Canonical name for this joint when exporting to generic motion IR.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hips => "pelvis",
            Self::Spine => "spine_01",
            Self::Spine1 => "spine_02",
            Self::Spine2 => "spine_03",
            Self::Spine3 => "chest",
            Self::Neck => "neck_01",
            Self::Head => "head",
            Self::RightShoulder => "clavicle_r",
            Self::RightArm => "upperarm_r",
            Self::RightForeArm => "lowerarm_r",
            Self::RightHand => "hand_r",
            Self::RightHandEnd => "hand_end_r",
            Self::RightHandThumb1 => "thumb_01_r",
            Self::LeftShoulder => "clavicle_l",
            Self::LeftArm => "upperarm_l",
            Self::LeftForeArm => "lowerarm_l",
            Self::LeftHand => "hand_l",
            Self::LeftHandEnd => "hand_end_l",
            Self::LeftHandThumb1 => "thumb_01_l",
            Self::RightUpLeg => "thigh_r",
            Self::RightLeg => "calf_r",
            Self::RightFoot => "foot_r",
            Self::RightToeBase => "ball_r",
            Self::LeftUpLeg => "thigh_l",
            Self::LeftLeg => "calf_l",
            Self::LeftFoot => "foot_l",
            Self::LeftToeBase => "ball_l",
        }
    }
}

/// Why a take could not be read.
#[derive(Debug, thiserror::Error)]
pub enum MotionError {
    /// The archive itself could not be read.
    #[error(transparent)]
    Npz(#[from] NpzError),
    /// An array is not the shape a take's is.
    #[error("array `{name}` has shape {found:?}, and a take's is {expected}")]
    Shape {
        /// Name of the array.
        name: &'static str,
        /// The shape it has.
        found: Vec<usize>,
        /// The shape it should have, in words.
        expected: &'static str,
    },
    /// The take holds no frames.
    #[error("the take holds no frames")]
    Empty,
}

/// One frame of a take.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Each joint's rotation from rest, in the take's space.
    pub rotations: [Quat; JOINTS],
    /// Each joint's position, in the take's space.
    pub positions: [Vec3; JOINTS],
}

/// A take: frames at even intervals, plus optional auxiliary model tracks.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    /// Frames a second.
    pub fps: f32,
    /// The frames, first to last.
    pub frames: Vec<Frame>,
    /// Optional ground-truth foot contact flags per frame:
    /// `[left_heel, left_toe, right_heel, right_toe]`.
    pub foot_contacts: Option<Vec<[bool; 4]>>,
    /// Optional smoothed root positions per frame from the motion model.
    pub smooth_root_pos: Option<Vec<Vec3>>,
    /// Optional global root heading unit vectors `[sin, cos]` / `[x, z]` per frame.
    pub global_root_heading: Option<Vec<[f32; 2]>>,
}

impl Motion {
    /// Reads a take from the `.npz` archive the model writes.
    ///
    /// Reads `global_rot_mats`, `posed_joints`, and `fps`, plus optional
    /// `foot_contacts`, `smooth_root_pos`, and `global_root_heading` tracks when present.
    ///
    /// # Errors
    /// Returns [`MotionError`] if the archive or required arrays are missing or malformed.
    pub fn from_npz(bytes: &[u8]) -> Result<Self, MotionError> {
        let arrays = npz::read(bytes)?;
        let get = |name: &'static str| {
            arrays
                .get(name)
                .ok_or_else(|| MotionError::Npz(NpzError::Missing(name.to_owned())))
        };
        let rotations = get("global_rot_mats")?;
        let positions = get("posed_joints")?;
        let fps = get("fps")?.values.first().copied().unwrap_or(20.0);
        if !fps.is_finite() || fps <= 0.0 {
            return Err(MotionError::Empty);
        }
        let count = shaped(
            rotations,
            "global_rot_mats",
            &[JOINTS, 3, 3],
            "(frames, 27, 3, 3)",
        )?;
        let same = shaped(positions, "posed_joints", &[JOINTS, 3], "(frames, 27, 3)")?;
        if count == 0 || same != count {
            return Err(MotionError::Empty);
        }
        let frames = (0..count)
            .map(|frame| Frame {
                rotations: std::array::from_fn(|joint| {
                    let m = &rotations.values[(frame * JOINTS + joint) * 9..][..9];
                    // The archive stores each matrix row by row; glam wants columns.
                    Quat::from_mat3(&Mat3::from_cols(
                        Vec3::new(m[0], m[3], m[6]),
                        Vec3::new(m[1], m[4], m[7]),
                        Vec3::new(m[2], m[5], m[8]),
                    ))
                    .normalize()
                }),
                positions: std::array::from_fn(|joint| {
                    let p = &positions.values[(frame * JOINTS + joint) * 3..][..3];
                    Vec3::new(p[0], p[1], p[2])
                }),
            })
            .collect();

        let foot_contacts = arrays.get("foot_contacts").and_then(|arr| {
            let n = shaped(arr, "foot_contacts", &[4], "(frames, 4)").ok()?;
            if n != count {
                return None;
            }
            Some(
                (0..count)
                    .map(|f| {
                        let c = &arr.values[f * 4..f * 4 + 4];
                        [c[0] > 0.5, c[1] > 0.5, c[2] > 0.5, c[3] > 0.5]
                    })
                    .collect(),
            )
        });

        let smooth_root_pos = arrays.get("smooth_root_pos").and_then(|arr| {
            let n = shaped(arr, "smooth_root_pos", &[3], "(frames, 3)").ok()?;
            if n != count {
                return None;
            }
            Some(
                (0..count)
                    .map(|f| {
                        let p = &arr.values[f * 3..f * 3 + 3];
                        Vec3::new(p[0], p[1], p[2])
                    })
                    .collect(),
            )
        });

        let global_root_heading = arrays.get("global_root_heading").and_then(|arr| {
            let n = shaped(arr, "global_root_heading", &[2], "(frames, 2)").ok()?;
            if n != count {
                return None;
            }
            Some(
                (0..count)
                    .map(|f| [arr.values[f * 2], arr.values[f * 2 + 1]])
                    .collect(),
            )
        });

        Ok(Self {
            fps,
            frames,
            foot_contacts,
            smooth_root_pos,
            global_root_heading,
        })
    }

    /// Length in seconds.
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.frames.len().saturating_sub(1) as f32 / self.fps
    }

    /// The frames from `start` to `end` seconds as a take of their own.
    #[must_use]
    pub fn window(&self, start: f32, end: f32) -> Self {
        let last = self.frames.len() - 1;
        let from = ((start * self.fps).round().max(0.0) as usize).min(last);
        let to = ((end * self.fps).round().max(0.0) as usize).clamp(from, last);
        Self {
            fps: self.fps,
            frames: self.frames[from..=to].to_vec(),
            foot_contacts: self.foot_contacts.as_ref().map(|c| c[from..=to].to_vec()),
            smooth_root_pos: self.smooth_root_pos.as_ref().map(|p| p[from..=to].to_vec()),
            global_root_heading: self
                .global_root_heading
                .as_ref()
                .map(|h| h[from..=to].to_vec()),
        }
    }

    /// Model-reported foot contact for `side` at `frame` (`true` if heel or toe is planted).
    #[must_use]
    pub fn foot_contact_at(&self, frame: usize, side: Side) -> Option<bool> {
        let flags = self.foot_contacts.as_ref()?.get(frame)?;
        Some(match side {
            Side::Left => flags[0] || flags[1],
            Side::Right => flags[2] || flags[3],
        })
    }

    /// Where `joint` sits from its parent in the rest pose, in the take's space.
    ///
    /// A take's skeleton does not change shape, so the first frame says it: the offset as
    /// posed, turned back by the parent's rotation.
    #[must_use]
    pub fn rest_offset(&self, joint: Joint) -> Vec3 {
        let frame = &self.frames[0];
        joint.parent().map_or(Vec3::ZERO, |parent| {
            frame.rotations[parent as usize].inverse()
                * (frame.positions[joint as usize] - frame.positions[parent as usize])
        })
    }
}

/// Checks that `array` is `(frames, tail...)` and returns the number of frames.
fn shaped(
    array: &Array,
    name: &'static str,
    tail: &[usize],
    expected: &'static str,
) -> Result<usize, MotionError> {
    match array.shape.split_first() {
        Some((&frames, rest)) if rest == tail => Ok(frames),
        _ => Err(MotionError::Shape {
            name,
            found: array.shape.clone(),
            expected,
        }),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A take of `count` frames: the rest pose of a small skeleton, walking forward at
    /// 1 m/s with the hips turned a little.
    pub(crate) fn walking(count: usize) -> Motion {
        let rest = |joint: Joint| match joint {
            Joint::Hips => Vec3::new(0.0, 0.95, 0.0),
            Joint::Spine | Joint::Spine1 | Joint::Spine2 | Joint::Spine3 => Vec3::Y * 0.09,
            Joint::Neck => Vec3::Y * 0.24,
            Joint::Head => Vec3::Y * 0.12,
            Joint::LeftShoulder => Vec3::new(0.03, 0.17, 0.0),
            Joint::RightShoulder => Vec3::new(-0.03, 0.17, 0.0),
            Joint::LeftArm => Vec3::X * 0.16,
            Joint::RightArm => Vec3::NEG_X * 0.16,
            Joint::LeftForeArm => Vec3::X * 0.29,
            Joint::RightForeArm => Vec3::NEG_X * 0.29,
            Joint::LeftHand => Vec3::X * 0.23,
            Joint::RightHand => Vec3::NEG_X * 0.23,
            Joint::LeftHandEnd | Joint::LeftHandThumb1 => Vec3::X * 0.07,
            Joint::RightHandEnd | Joint::RightHandThumb1 => Vec3::NEG_X * 0.07,
            Joint::LeftUpLeg => Vec3::new(0.095, -0.03, 0.0),
            Joint::RightUpLeg => Vec3::new(-0.095, -0.03, 0.0),
            Joint::LeftLeg | Joint::RightLeg => Vec3::NEG_Y * 0.41,
            Joint::LeftFoot | Joint::RightFoot => Vec3::NEG_Y * 0.45,
            Joint::LeftToeBase | Joint::RightToeBase => Vec3::new(0.0, -0.06, 0.16),
        };
        let frames = (0..count)
            .map(|index| {
                let turn = Quat::from_rotation_y(0.1);
                let mut rotations = [Quat::IDENTITY; JOINTS];
                let mut positions = [Vec3::ZERO; JOINTS];
                for joint in Joint::ALL {
                    match joint.parent() {
                        None => {
                            rotations[joint as usize] = turn;
                            positions[joint as usize] =
                                rest(joint) + Vec3::Z * (index as f32 / 20.0);
                        }
                        Some(parent) => {
                            rotations[joint as usize] = rotations[parent as usize];
                            positions[joint as usize] = positions[parent as usize]
                                + rotations[parent as usize] * rest(joint);
                        }
                    }
                }
                Frame {
                    rotations,
                    positions,
                }
            })
            .collect();
        Motion {
            fps: 20.0,
            frames,
            foot_contacts: None,
            smooth_root_pos: None,
            global_root_heading: None,
        }
    }

    pub(crate) fn joint_at(index: usize) -> Joint {
        Joint::ALL[index]
    }

    #[test]
    fn the_joints_are_in_the_order_the_arrays_hold_them() {
        for index in 0..JOINTS {
            assert_eq!(joint_at(index) as usize, index);
        }
        assert_eq!(Joint::LeftToeBase as usize, JOINTS - 1);
    }

    #[test]
    fn a_rest_offset_is_the_same_whatever_the_pose() {
        let take = walking(4);
        let offset = take.rest_offset(Joint::LeftForeArm);
        assert!(offset.distance(Vec3::X * 0.29) < 1e-5, "got {offset}");
        assert_eq!(take.rest_offset(Joint::Hips), Vec3::ZERO);
    }

    #[test]
    fn a_window_keeps_the_frames_between_its_ends() {
        let take = walking(41);
        assert!((take.duration() - 2.0).abs() < 1e-6);
        let cut = take.window(0.5, 1.5);
        assert_eq!(cut.frames.len(), 21);
        assert_eq!(cut.frames[0], take.frames[10]);
    }

    #[test]
    fn real_walk_npz_ingests_auxiliary_tracks() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/people/motion");
        let npz = std::fs::read(format!("{dir}/walk.npz")).expect("walk.npz");
        let motion = Motion::from_npz(&npz).expect("parses");
        let contacts = motion.foot_contacts.as_ref().expect("foot_contacts");
        assert_eq!(contacts.len(), motion.frames.len());
        assert_eq!(
            motion
                .smooth_root_pos
                .as_ref()
                .expect("smooth_root_pos")
                .len(),
            motion.frames.len()
        );
        assert_eq!(
            motion
                .global_root_heading
                .as_ref()
                .expect("global_root_heading")
                .len(),
            motion.frames.len()
        );
    }
}
