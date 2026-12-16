//! Animation from other sources than the motion model: `.bvh` motion capture and glTF 2.0
//! animations, read into one form, [`GenericMotionClip`], and played onto a skeleton.
//!
//! A clip made for the skeleton it plays on, such as a glTF character's own walk, is
//! played bone for bone by name with [`onto_skeleton`], and reproduces the source. A clip
//! made for another skeleton, a mocap take on a cooked person, is retargeted by bone role
//! onto a [`Rig`] with [`retarget_generic`]: each bone turns from its rest as the source's
//! does, measured from where the source's rest pose points it, so a T-pose take plays on a
//! skeleton bound in an A-pose.

use ashlar_people::{BoneRole, cooked::CookedBone, cooked::motion_bone, infer_bone_role};
use glam::{Mat4, Quat, Vec3};

use crate::clip::{Clip, FRAMES_PER_SECOND, ShapeTrack};
use crate::motion::{Joint, Motion};
use crate::pose::Pose;
use crate::rig::Rig;
use crate::stand::curl_fingers;

/// Why an external animation file could not be imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// Invalid or truncated BVH text.
    #[error("invalid BVH file: {0}")]
    Bvh(String),
    /// Invalid or unsupported glTF/GLB binary or JSON.
    #[error("invalid glTF animation: {0}")]
    Gltf(String),
    /// Animation contains no frames or no matching bones.
    #[error("animation holds no usable frames")]
    Empty,
}

/// A clip read from any source: its bones, their rest pose and their rotations at even
/// intervals.
///
/// Positions and rotations are in the clip's character space: metres, `+Y` up, the ground
/// at `y = 0`, whatever units and axes the file was written in. A rotation is relative to
/// the bone's parent; a root's is relative to character space.
#[derive(Clone, Debug)]
pub struct GenericMotionClip {
    /// Clip name.
    pub name: String,
    /// Sample rate in frames per second.
    pub fps: f32,
    /// Number of sampled frames.
    pub frame_count: usize,
    /// Bone names in topological order (parent before child).
    pub bone_names: Vec<String>,
    /// Parent index per bone, or `None` for roots.
    pub bone_parents: Vec<Option<usize>>,
    /// Each bone's position in the rest pose, in character space.
    pub rest_positions: Vec<Vec3>,
    /// Each bone's rotation from its parent in the rest pose.
    pub rest_rotations: Vec<Quat>,
    /// Each bone's rotation from its parent at each frame, `frame * bone_count + bone`.
    pub local_rotations: Vec<Quat>,
    /// The bone the body moves by: the hips, or the first root for a skeleton with none.
    pub motion_bone: usize,
    /// Where [`Self::motion_bone`] is at each frame, in character space.
    pub root_translations: Vec<Vec3>,
    /// Optional `[left_heel, left_toe, right_heel, right_toe]` foot contact flags per frame.
    pub foot_contacts: Option<Vec<[bool; 4]>>,
    /// The shapes the clip moves, a face's smile or blink, each with a weight a frame;
    /// none for a format that has none, or a clip that moves bones alone.
    pub shapes: Vec<ShapeTrack>,
}

impl GenericMotionClip {
    /// Converts a 27-joint `.npz` [`Motion`] take into the generic animation IR.
    #[must_use]
    pub fn from_motion(name: impl Into<String>, motion: &Motion) -> Self {
        let bone_names: Vec<String> = Joint::ALL.iter().map(|j| j.name().to_owned()).collect();
        let bone_parents: Vec<Option<usize>> = Joint::ALL
            .iter()
            .map(|j| j.parent().map(|p| p as usize))
            .collect();
        // The take's rest has every joint unturned, so its offsets are in character space.
        let mut rest_positions = vec![Vec3::ZERO; Joint::ALL.len()];
        for joint in Joint::ALL {
            let at = joint
                .parent()
                .map_or(Vec3::ZERO, |p| rest_positions[p as usize]);
            rest_positions[joint as usize] = at + motion.rest_offset(joint);
        }
        // Standing, the lowest joint is on the ground.
        let lowest = rest_positions
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        for position in &mut rest_positions {
            position.y -= lowest;
        }
        let frame_count = motion.frames.len();
        let mut local_rotations = Vec::with_capacity(frame_count * Joint::ALL.len());
        let mut root_translations = Vec::with_capacity(frame_count);
        for frame in &motion.frames {
            root_translations.push(frame.positions[Joint::Hips as usize]);
            for joint in Joint::ALL {
                let world = frame.rotations[joint as usize];
                let local = match joint.parent() {
                    Some(p) => (frame.rotations[p as usize].inverse() * world).normalize(),
                    None => world,
                };
                local_rotations.push(local);
            }
        }
        Self {
            name: name.into(),
            fps: motion.fps,
            frame_count,
            bone_names,
            bone_parents,
            rest_positions,
            rest_rotations: vec![Quat::IDENTITY; Joint::ALL.len()],
            local_rotations,
            motion_bone: Joint::Hips as usize,
            root_translations,
            foot_contacts: motion.foot_contacts.clone(),
            shapes: Vec::new(),
        }
    }

    /// Number of bones in this source clip.
    #[must_use]
    pub fn bone_count(&self) -> usize {
        self.bone_names.len()
    }

    /// The rotation of `bone` at `frame` in character space.
    #[must_use]
    pub fn world_rotation(&self, frame: usize, bone: usize) -> Quat {
        let n = self.bone_count();
        let local = self.local_rotations[frame * n + bone];
        match self.bone_parents[bone] {
            Some(parent) => (self.world_rotation(frame, parent) * local).normalize(),
            None => local,
        }
    }

    /// The rotation of `bone` in the rest pose, in character space.
    #[must_use]
    pub fn rest_world_rotation(&self, bone: usize) -> Quat {
        let local = self.rest_rotations[bone];
        match self.bone_parents[bone] {
            Some(parent) => (self.rest_world_rotation(parent) * local).normalize(),
            None => local,
        }
    }

    /// How far `bone` has turned from its rest at `frame`, in character space: a direction
    /// on the bone at rest points along `delta * v` at the frame.
    #[must_use]
    pub fn world_delta(&self, frame: usize, bone: usize) -> Quat {
        (self.world_rotation(frame, bone) * self.rest_world_rotation(bone).inverse()).normalize()
    }

    /// How high [`Self::motion_bone`] stands above the lowest bone in the rest pose.
    #[must_use]
    pub fn standing_height(&self) -> f32 {
        let lowest = self
            .rest_positions
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        self.rest_positions
            .get(self.motion_bone)
            .map_or(0.0, |p| p.y - lowest.min(p.y))
    }

    /// The unit direction `bone` points in the rest pose: towards its first child, or away
    /// from its parent when it has none.
    fn rest_direction(&self, bone: usize) -> Option<Vec3> {
        let child = self.bone_parents.iter().position(|&p| p == Some(bone));
        child
            .and_then(|child| {
                (self.rest_positions[child] - self.rest_positions[bone]).try_normalize()
            })
            .or_else(|| {
                self.bone_parents[bone].and_then(|parent| {
                    (self.rest_positions[bone] - self.rest_positions[parent]).try_normalize()
                })
            })
    }

    /// The sum of the lengths of the bones named in `names` from their parents, in the
    /// rest pose: a measure of the figure's size.
    fn size_over(&self, names: &[&str]) -> f32 {
        let mut total = 0.0;
        for (bone, parent) in self.bone_parents.iter().enumerate() {
            if let Some(parent) = parent
                && names.contains(&self.bone_names[bone].as_str())
                && names.contains(&self.bone_names[*parent].as_str())
            {
                total += self.rest_positions[bone].distance(self.rest_positions[*parent]);
            }
        }
        total
    }
}

/// The frames of an output clip: [`FRAMES_PER_SECOND`] apart over the source's length, and
/// for each the source frame it falls at, as a whole frame and a fraction past it.
fn output_frames(source: &GenericMotionClip, looped: bool) -> Vec<(usize, usize, f32)> {
    let last = source.frame_count.saturating_sub(1);
    let seconds = (last as f32 / source.fps).max(1.0 / FRAMES_PER_SECOND);
    let steps = (seconds * FRAMES_PER_SECOND).round().max(1.0) as usize;
    let count = if looped { steps } else { steps + 1 };
    (0..count)
        .map(|index| {
            let at = (index as f32 / FRAMES_PER_SECOND * source.fps).clamp(0.0, last as f32);
            let lo = (at.floor() as usize).min(last);
            let hi = (lo + 1).min(last);
            (lo, hi, at - lo as f32)
        })
        .collect()
}

/// How far a looping clip's motion bone moves along the ground over one cycle, a second.
fn travel_of(source: &GenericMotionClip, looped: bool) -> Vec3 {
    if !looped || source.frame_count < 2 {
        return Vec3::ZERO;
    }
    let first = source.root_translations[0];
    let last = source.root_translations[source.frame_count - 1];
    let seconds = (source.frame_count - 1) as f32 / source.fps;
    Vec3::new(last.x - first.x, 0.0, last.z - first.z) / seconds.max(1e-6)
}

/// The `[left, right]` feet a clip reports down at each output frame, from the source's
/// `[left_heel, left_toe, right_heel, right_toe]` at the nearest source frame.
fn contacts_at(
    source: &GenericMotionClip,
    frames: &[(usize, usize, f32)],
) -> Option<Vec<[bool; 2]>> {
    let contacts = source.foot_contacts.as_ref()?;
    Some(
        frames
            .iter()
            .map(|&(lo, hi, x)| {
                let at = contacts
                    .get(if x < 0.5 { lo } else { hi })
                    .copied()
                    .unwrap_or_default();
                [at[0] || at[1], at[2] || at[3]]
            })
            .collect(),
    )
}

/// The shapes `source` moves at each output frame, between the source frames either side.
/// A clip that loops has each shape come round to the weight it began with, as
/// [`close_loop`] has its bones, where it ends within [`SEAM_WEIGHT`] of it.
fn shapes_at(
    source: &GenericMotionClip,
    frames: &[(usize, usize, f32)],
    looped: bool,
) -> Vec<ShapeTrack> {
    let last = source.frame_count.saturating_sub(1);
    source
        .shapes
        .iter()
        .filter(|track| track.weights.len() == source.frame_count)
        .map(|track| {
            let short = if looped && last > 0 {
                Some(track.weights[0] - track.weights[last])
                    .filter(|short| short.abs() <= SEAM_WEIGHT)
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let at =
                |frame: usize| track.weights[frame] + short * (frame as f32 / last.max(1) as f32);
            ShapeTrack {
                name: track.name.clone(),
                weights: frames
                    .iter()
                    .map(|&(lo, hi, x)| at(lo) + (at(hi) - at(lo)) * x)
                    .collect(),
            }
        })
        .collect()
}

/// How far from where it began a bone may end a looping clip, radians, and still be brought
/// round by [`close_loop`]: what a cut from a longer take leaves.
const SEAM_TURN: f32 = 0.2;
/// The same for the pelvis, metres.
const SEAM_MOVE: f32 = 0.05;
/// And for a shape's weight.
const SEAM_WEIGHT: f32 = 0.25;

/// Brings a looping clip round to where it began: what its last pose differs from its
/// first by is taken out, none of it at the first pose and all of it at the last.
///
/// A loop is played from its last pose into its first. A cycle made to repeat ends where
/// it began and is left as it is; a take cut out of a longer performance does not, and
/// what it is short by is a jolt each time round. Spread over the whole clip it is a
/// drift nobody sees.
///
/// Only a small difference is one a cut left, so each bone is brought round only from
/// within [`SEAM_TURN`] and the pelvis from within [`SEAM_MOVE`]. A bone that ends
/// further off was not made to come round, and is left to play as it was made: taking
/// that much out would change the motion more than its jolt does.
fn close_loop(poses: &mut [Pose]) {
    let [first, .., last] = poses else {
        return;
    };
    let (first, last) = (first.clone(), last.clone());
    let end = (poses.len() - 1) as f32;
    let short: Vec<Quat> = first
        .rotations
        .iter()
        .zip(&last.rotations)
        .map(|(first, last)| {
            let turn = (last.inverse() * *first).normalize();
            let turn = if turn.w < 0.0 { -turn } else { turn };
            if 2.0 * turn.w.clamp(-1.0, 1.0).acos() <= SEAM_TURN {
                turn
            } else {
                Quat::IDENTITY
            }
        })
        .collect();
    let moved = Some(first.pelvis_offset - last.pelvis_offset)
        .filter(|moved| moved.length() <= SEAM_MOVE)
        .unwrap_or(Vec3::ZERO);
    for (index, pose) in poses.iter_mut().enumerate() {
        let share = index as f32 / end;
        for (rotation, short) in pose.rotations.iter_mut().zip(&short) {
            *rotation = (*rotation * Quat::IDENTITY.slerp(*short, share)).normalize();
        }
        pose.pelvis_offset += moved * share;
    }
}

/// Retargets `source` onto `rig` by bone role, falling back to an exact name, and
/// resamples it to [`FRAMES_PER_SECOND`].
///
/// Each mapped bone turns from its rest as the source's bone turns from its own, after
/// being turned from where the rig's rest points it to where the source's rest does: a
/// T-pose take on an A-pose rig holds its arms as the take does. The pelvis moves as the
/// source's hips do from their standing height, scaled by the two figures' hip heights.
/// A looping clip's travel along the ground is taken out and given as its speed, and it
/// is brought round to the pose and the face it began with where it ends near them. Fingers
/// the source has keep its animation; the rest curl as a resting hand. Foot contacts the
/// source reports are carried.
#[must_use]
pub fn retarget_generic(source: &GenericMotionClip, rig: &Rig, looped: bool) -> Option<Clip> {
    if source.frame_count == 0 || source.bone_count() == 0 || source.fps <= 0.0 {
        return None;
    }
    let mut source_roles: Vec<Option<BoneRole>> = source
        .bone_names
        .iter()
        .map(|n| infer_bone_role(n))
        .collect();
    // The spine's bones numbered up from the pelvis in the order they hang, whatever their
    // names number them from: Mixamo's `Spine1` is its second, SMPL's `spine1` its first.
    let mut level = 0u8;
    for role in &mut source_roles {
        if matches!(role, Some(BoneRole::Spine(_))) {
            *role = Some(BoneRole::Spine(level));
            level = level.saturating_add(1);
        }
    }

    // Each rig bone and the source bone it follows, with the turn from where the rig's
    // rest points the bone to where the source's rest points its own.
    let mut map: Vec<(usize, usize, Quat)> = Vec::new();
    for target in 0..rig.len() {
        let role = rig.role(target).filter(|r| **r != BoneRole::Twist);
        let found = role
            .and_then(|r| source_roles.iter().position(|sr| sr.as_ref() == Some(r)))
            .or_else(|| {
                let name = rig.name(target);
                source
                    .bone_names
                    .iter()
                    .position(|n| n.eq_ignore_ascii_case(name))
            });
        if let Some(src) = found {
            let align = source.rest_direction(src).map_or(Quat::IDENTITY, |from| {
                Quat::from_rotation_arc(rig.direction(target), from)
            });
            map.push((target, src, align));
        }
    }
    if map.is_empty() {
        return None;
    }

    let travel = travel_of(source, looped);
    let standing = source.standing_height();
    let scale = if standing > 0.05 {
        (rig.hip_height() / standing).clamp(0.2, 5.0)
    } else {
        1.0
    };
    let first = source.root_translations[0];
    let rest = source.rest_positions[source.motion_bone];

    let pose_at = |frame: usize| {
        let mut pose = Pose::bind(rig);
        curl_fingers(rig, &mut pose);
        let at = source.root_translations[frame];
        let carried = travel * (frame as f32 / source.fps);
        pose.pelvis_offset = Vec3::new(
            at.x - first.x - carried.x,
            at.y - rest.y,
            at.z - first.z - carried.z,
        ) * scale;
        for &(target, src, align) in &map {
            pose.set_world(rig, target, source.world_delta(frame, src) * align);
        }
        pose
    };
    let mut poses: Vec<Pose> = (0..source.frame_count).map(pose_at).collect();
    if looped {
        close_loop(&mut poses);
    }
    let frames_at = output_frames(source, looped);
    let frames: Vec<Pose> = frames_at
        .iter()
        .map(|&(lo, hi, x)| {
            let mut pose = poses[lo].blend(&poses[hi], x);
            rig.apply_twist_bones(&mut pose);
            pose
        })
        .collect();
    let contacts = contacts_at(source, &frames_at);
    let clip = Clip::new(source.name.clone(), frames, travel.length() * scale, looped)?
        .with_shapes(shapes_at(source, &frames_at, looped));
    Some(match contacts {
        Some(contacts) => clip.with_contacts(contacts),
        None => clip,
    })
}

/// Plays `source` on the skeleton it was made for, bone for bone by name, resampled to
/// [`FRAMES_PER_SECOND`].
///
/// Each bone of `bones` the source names turns as the source's does in character space;
/// one it does not name keeps its rest. The bone a clip's pelvis offset moves,
/// [`motion_bone`], moves as the source's bone of that name does from its rest, in
/// character space, scaled by the two skeletons' sizes: a skeleton cooked at another
/// height or from a file in other units plays the clip at its own size. A looping clip's
/// travel along the ground is taken out and given as its speed, and it is brought round to
/// the pose and the face it began with where its last frame is a little short of them, as
/// a take cut from a longer one is. What ends far from where it began plays as it was made.
///
/// # Errors
///
/// [`ImportError::Empty`] for a clip with no frames, or one that names none of the bones.
#[allow(
    clippy::too_many_lines,
    reason = "the skeletons measured, then each frame's turns and the pelvis's move"
)]
pub fn onto_skeleton(
    source: &GenericMotionClip,
    bones: &[CookedBone],
    looped: bool,
) -> Result<Clip, ImportError> {
    if source.frame_count == 0 || source.bone_count() == 0 || source.fps <= 0.0 {
        return Err(ImportError::Empty);
    }
    let by_name: Vec<Option<usize>> = bones
        .iter()
        .map(|bone| source.bone_names.iter().position(|n| *n == bone.name))
        .collect();
    if by_name.iter().all(Option::is_none) {
        return Err(ImportError::Empty);
    }
    let rest_locals: Vec<Quat> = bones
        .iter()
        .map(|bone| Quat::from_array(bone.rotation).normalize())
        .collect();
    let mut rest_world = Vec::with_capacity(bones.len());
    let mut rest_at = Vec::with_capacity(bones.len());
    for (index, bone) in bones.iter().enumerate() {
        let (at, turned) = match bone.parent.map(usize::from) {
            Some(parent) if parent < index => (rest_at[parent], rest_world[parent]),
            Some(_) => return Err(ImportError::Empty),
            None => (Vec3::ZERO, Quat::IDENTITY),
        };
        rest_at.push(at + turned * Vec3::from_array(bone.translation));
        rest_world.push((turned * rest_locals[index]).normalize());
    }

    // The two skeletons' sizes over the bones they share.
    let shared: Vec<&str> = bones
        .iter()
        .zip(&by_name)
        .filter(|(_, found)| found.is_some())
        .map(|(bone, _)| bone.name.as_str())
        .collect();
    let target_size: f32 = bones
        .iter()
        .enumerate()
        .filter_map(|(index, bone)| {
            let parent = usize::from(bone.parent?);
            (shared.contains(&bone.name.as_str()) && shared.contains(&bones[parent].name.as_str()))
                .then(|| rest_at[index].distance(rest_at[parent]))
        })
        .sum();
    let source_size = source.size_over(&shared);
    let scale = if source_size > 1e-6 && target_size > 1e-6 {
        target_size / source_size
    } else {
        1.0
    };

    let moves = motion_bone(bones);
    let moved_by = moves.and_then(|bone| by_name[bone]);
    let travel = travel_of(source, looped);

    let pose_at = |frame: usize| {
        let mut pose = Pose {
            rotations: vec![Quat::IDENTITY; bones.len()],
            pelvis_offset: Vec3::ZERO,
        };
        let mut posed = Vec::with_capacity(bones.len());
        for (index, bone) in bones.iter().enumerate() {
            let parent = bone
                .parent
                .map_or(Quat::IDENTITY, |parent| posed[usize::from(parent)]);
            let world = match by_name[index] {
                Some(src) => {
                    let world = source.world_rotation(frame, src);
                    pose.rotations[index] =
                        (rest_locals[index].inverse() * parent.inverse() * world).normalize();
                    world
                }
                None => (parent * rest_locals[index]).normalize(),
            };
            posed.push(world);
        }
        if let (Some(target), Some(src)) = (moves, moved_by) {
            // Where the source's bone is, less the travel a loop carries, from where it
            // rests, in character space: the frame a pose keeps its pelvis offset in.
            let carried = travel * (frame as f32 / source.fps);
            let at = source.root_translations[frame] - carried;
            pose.pelvis_offset = scale
                * match source.bone_parents[src] {
                    None => at - source.rest_positions[src],
                    // Under a parent it moves with its parent: how far it is from its rest
                    // in that parent's frame, stood back up the way the target's parent
                    // rests. A root that rests on its side, as one made with another axis
                    // up does, would otherwise have the pelvis sway into the ground.
                    Some(parent) => {
                        let parent_at = source_position(source, frame, parent);
                        let now = source.world_rotation(frame, parent).inverse() * (at - parent_at);
                        let then = source.rest_world_rotation(parent).inverse()
                            * (source.rest_positions[src] - source.rest_positions[parent]);
                        let parent_rest = bones[target]
                            .parent
                            .map_or(Quat::IDENTITY, |parent| rest_world[usize::from(parent)]);
                        parent_rest * (now - then)
                    }
                };
        }
        pose
    };
    let mut poses: Vec<Pose> = (0..source.frame_count).map(pose_at).collect();
    if looped {
        close_loop(&mut poses);
    }
    let frames_at = output_frames(source, looped);
    let frames: Vec<Pose> = frames_at
        .iter()
        .map(|&(lo, hi, x)| poses[lo].blend(&poses[hi], x))
        .collect();
    let clip = Clip::new(source.name.clone(), frames, travel.length() * scale, looped)
        .ok_or(ImportError::Empty)?
        .with_shapes(shapes_at(source, &frames_at, looped));
    Ok(match contacts_at(source, &frames_at) {
        Some(contacts) => clip.with_contacts(contacts),
        None => clip,
    })
}

/// Where `bone` of `source` is at `frame`, in character space: down from the motion bone,
/// or for a bone above it from its own rest, turned as its ancestors are.
fn source_position(source: &GenericMotionClip, frame: usize, bone: usize) -> Vec3 {
    match source.bone_parents[bone] {
        None => {
            if bone == source.motion_bone {
                source.root_translations[frame]
            } else {
                source.rest_positions[bone]
            }
        }
        Some(parent) => {
            let parent_at = source_position(source, frame, parent);
            let delta = source.world_delta(frame, parent);
            parent_at + delta * (source.rest_positions[bone] - source.rest_positions[parent])
        }
    }
}

/// Units a `.bvh` file may be written in, metres each: metres, centimetres, millimetres,
/// inches, and the CMU database's `1/0.45` inch.
const BVH_UNITS: [f32; 5] = [1.0, 0.01, 0.001, 0.0254, 0.056_444];

/// Imports a Biovision Hierarchy (`.bvh`) motion-capture file.
///
/// Reads any joint hierarchy, any Euler channel order and root translation channels. The
/// units are whichever of metres, centimetres, millimetres, inches and the CMU database's
/// `1/0.45` inch make the rest pose's figure, end sites and all, nearest a person's 1.7 m.
/// A figure of another size says its units with [`from_bvh_in`].
///
/// # Errors
/// [`ImportError::Bvh`] if the hierarchy or motion section is malformed, a value in a frame
/// is not a number, or a frame has too few or too many values; [`ImportError::Empty`] with
/// no frames.
pub fn from_bvh(name: impl Into<String>, text: &str) -> Result<GenericMotionClip, ImportError> {
    from_bvh_in(name, text, None)
}

/// [`from_bvh`] in the units `metres_per_unit` gives, or guessed with `None`.
///
/// # Errors
/// As [`from_bvh`].
#[allow(clippy::too_many_lines)]
pub fn from_bvh_in(
    name: impl Into<String>,
    text: &str,
    metres_per_unit: Option<f32>,
) -> Result<GenericMotionClip, ImportError> {
    #[derive(Clone, Copy)]
    enum Channel {
        PosX,
        PosY,
        PosZ,
        RotX,
        RotY,
        RotZ,
    }

    let mut bone_names = Vec::new();
    let mut bone_parents = Vec::new();
    let mut offsets: Vec<Vec3> = Vec::new();
    let mut bone_channels: Vec<Vec<Channel>> = Vec::new();
    // End sites: the bone each hangs from and its offset, for the figure's extent.
    let mut ends: Vec<(usize, Vec3)> = Vec::new();

    let mut stack: Vec<Option<usize>> = Vec::new();
    let mut in_end: Option<usize> = None;
    let mut lines = text.lines();
    let mut saw_motion = false;

    let numbers = |rest: &str, what: &str| -> Result<Vec<f32>, ImportError> {
        rest.split_whitespace()
            .map(|t| {
                t.parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| ImportError::Bvh(format!("`{t}` in {what} is not a number")))
            })
            .collect()
    };

    for raw_line in lines.by_ref() {
        let line = raw_line.trim();
        if line.is_empty() || line.eq_ignore_ascii_case("HIERARCHY") {
            continue;
        }
        if line.eq_ignore_ascii_case("MOTION") {
            saw_motion = true;
            break;
        }
        if let Some(rest) = line
            .strip_prefix("ROOT ")
            .or_else(|| line.strip_prefix("JOINT "))
        {
            let parent = stack.last().copied().flatten();
            let idx = bone_names.len();
            bone_names.push(rest.trim().to_owned());
            bone_parents.push(parent);
            offsets.push(Vec3::ZERO);
            bone_channels.push(Vec::new());
            stack.push(Some(idx));
        } else if line.starts_with("End Site") {
            let parent = stack
                .last()
                .copied()
                .flatten()
                .ok_or_else(|| ImportError::Bvh("an End Site outside any joint".into()))?;
            in_end = Some(ends.len());
            ends.push((parent, Vec3::ZERO));
            stack.push(None);
        } else if line == "{" {
            // A block opens with the line before it.
        } else if line == "}" {
            if stack.pop() == Some(None) {
                in_end = None;
            }
        } else if let Some(rest) = line.strip_prefix("OFFSET") {
            let nums = numbers(rest, "an OFFSET")?;
            if nums.len() != 3 {
                return Err(ImportError::Bvh(format!(
                    "an OFFSET has {} values, not 3",
                    nums.len()
                )));
            }
            let offset = Vec3::new(nums[0], nums[1], nums[2]);
            match (in_end, stack.last().copied().flatten()) {
                (Some(end), _) => ends[end].1 = offset,
                (None, Some(cur)) => offsets[cur] = offset,
                (None, None) => return Err(ImportError::Bvh("an OFFSET outside any joint".into())),
            }
        } else if let Some(rest) = line.strip_prefix("CHANNELS") {
            let Some(Some(cur)) = stack.last().copied() else {
                return Err(ImportError::Bvh("CHANNELS outside a joint".into()));
            };
            let mut parts = rest.split_whitespace();
            let count: usize = parts
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| ImportError::Bvh("invalid CHANNELS count".into()))?;
            let mut chans = Vec::with_capacity(count);
            for token in parts {
                chans.push(match token {
                    "Xposition" => Channel::PosX,
                    "Yposition" => Channel::PosY,
                    "Zposition" => Channel::PosZ,
                    "Xrotation" => Channel::RotX,
                    "Yrotation" => Channel::RotY,
                    "Zrotation" => Channel::RotZ,
                    other => return Err(ImportError::Bvh(format!("unknown channel `{other}`"))),
                });
            }
            if chans.len() != count {
                return Err(ImportError::Bvh(format!(
                    "CHANNELS says {count} and names {}",
                    chans.len()
                )));
            }
            bone_channels[cur] = chans;
        } else {
            return Err(ImportError::Bvh(format!("unexpected line `{line}`")));
        }
    }
    if !saw_motion || bone_names.is_empty() {
        return Err(ImportError::Bvh(
            "missing HIERARCHY or MOTION section".into(),
        ));
    }

    let mut frame_count: Option<usize> = None;
    let mut frame_time: Option<f32> = None;
    let mut rows: Vec<Vec<f32>> = Vec::new();
    for raw_line in lines {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Frames:") {
            frame_count = Some(
                rest.trim()
                    .parse()
                    .map_err(|_| ImportError::Bvh("invalid Frames count".into()))?,
            );
        } else if let Some(rest) = line.strip_prefix("Frame Time:") {
            frame_time = Some(
                rest.trim()
                    .parse()
                    .map_err(|_| ImportError::Bvh("invalid Frame Time".into()))?,
            );
        } else {
            rows.push(numbers(line, &format!("frame {}", rows.len()))?);
        }
    }
    let frames = frame_count.unwrap_or(rows.len()).min(rows.len());
    if frames == 0 {
        return Err(ImportError::Empty);
    }
    let dt = frame_time.unwrap_or(1.0 / 30.0);
    if !dt.is_finite() || dt <= 0.0 {
        return Err(ImportError::Bvh("invalid Frame Time".into()));
    }
    let total_channels: usize = bone_channels.iter().map(Vec::len).sum();
    let bone_count = bone_names.len();

    // The rest pose, in the file's units: every joint unturned.
    let mut rest = vec![Vec3::ZERO; bone_count];
    for bone in 0..bone_count {
        rest[bone] = bone_parents[bone].map_or(Vec3::ZERO, |p| rest[p]) + offsets[bone];
    }
    let unit = metres_per_unit.unwrap_or_else(|| {
        let points = rest
            .iter()
            .copied()
            .chain(ends.iter().map(|&(bone, offset)| rest[bone] + offset));
        let (low, high) = points.fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), p| {
            (l.min(p.y), h.max(p.y))
        });
        // Measured from the ground when the root stands above it, as most files' do.
        let height = (high - low).max(high);
        BVH_UNITS
            .into_iter()
            .min_by(|a, b| {
                let off = |unit: f32| (height * unit / 1.7).max(1e-9).ln().abs();
                off(*a).total_cmp(&off(*b))
            })
            .unwrap_or(1.0)
    });

    // A root that rests at the ground's origin with the legs below it, as CMU's does,
    // stands with its lowest point on the ground.
    let lowest = rest
        .iter()
        .copied()
        .chain(ends.iter().map(|&(bone, offset)| rest[bone] + offset))
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min);
    let lift = Vec3::new(0.0, (-lowest).max(0.0), 0.0);
    let mut local_rotations = Vec::with_capacity(frames * bone_count);
    let mut root_translations = Vec::with_capacity(frames);
    for (index, row) in rows.iter().take(frames).enumerate() {
        if row.len() != total_channels {
            return Err(ImportError::Bvh(format!(
                "frame {index} has {} values, the channels {total_channels}",
                row.len()
            )));
        }
        let mut cursor = 0usize;
        let mut root = rest[0] + lift;
        for (bone, chans) in bone_channels.iter().enumerate() {
            let mut q = Quat::IDENTITY;
            let mut pos = offsets[bone];
            let mut has_pos = false;
            for &ch in chans {
                let v = row[cursor];
                cursor += 1;
                match ch {
                    Channel::PosX => (pos.x, has_pos) = (v, true),
                    Channel::PosY => (pos.y, has_pos) = (v, true),
                    Channel::PosZ => (pos.z, has_pos) = (v, true),
                    Channel::RotX => q *= Quat::from_rotation_x(v.to_radians()),
                    Channel::RotY => q *= Quat::from_rotation_y(v.to_radians()),
                    Channel::RotZ => q *= Quat::from_rotation_z(v.to_radians()),
                }
            }
            if bone == 0 && has_pos {
                root = pos;
            }
            local_rotations.push(q.normalize());
        }
        root_translations.push(root * unit);
    }
    let rest_positions = rest.iter().map(|p| (*p + lift) * unit).collect();
    let motion_bone = bone_names
        .iter()
        .position(|n| infer_bone_role(n) == Some(BoneRole::Pelvis))
        .filter(|&bone| bone == 0)
        .unwrap_or(0);
    Ok(GenericMotionClip {
        name: name.into(),
        fps: 1.0 / dt,
        frame_count: frames,
        bone_names,
        bone_parents,
        rest_positions,
        rest_rotations: vec![Quat::IDENTITY; bone_count],
        local_rotations,
        motion_bone,
        root_translations,
        foot_contacts: None,
        shapes: Vec::new(),
    })
}

/// How a glTF sampler goes from one key to the next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Interpolation {
    Step,
    Linear,
    CubicSpline,
}

/// One animation channel's keys: its times, and its values `width` floats a key, three
/// values a key (in-tangent, value, out-tangent) for a cubic spline.
struct Track {
    node: usize,
    path: Path,
    times: Vec<f32>,
    values: Vec<f32>,
    width: usize,
    interpolation: Interpolation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Path {
    Translation,
    Rotation,
    Scale,
    /// A mesh's shape weights; a track of them holds one shape's, a float a key.
    Weights,
}

impl Track {
    /// The value at `t`, `width` floats; held at the ends.
    #[allow(
        clippy::many_single_char_names,
        reason = "glTF's names for the Hermite terms"
    )]
    fn sample(&self, t: f32) -> [f32; 4] {
        let width = self.width;
        let key = |index: usize, part: usize| -> [f32; 4] {
            let base = match self.interpolation {
                Interpolation::CubicSpline => (index * 3 + part) * width,
                _ => index * width,
            };
            let mut out = [0.0; 4];
            out[..width].copy_from_slice(&self.values[base..base + width]);
            out
        };
        let value = |index| key(index, 1);
        let last = self.times.len() - 1;
        if self.times.len() == 1 || t <= self.times[0] {
            return value(0);
        }
        if t >= self.times[last] {
            return value(last);
        }
        let hi = self.times.partition_point(|&k| k <= t).clamp(1, last);
        let lo = hi - 1;
        let span = (self.times[hi] - self.times[lo]).max(1e-9);
        let s = ((t - self.times[lo]) / span).clamp(0.0, 1.0);
        match self.interpolation {
            Interpolation::Step => value(lo),
            Interpolation::Linear => {
                let (a, b) = (value(lo), value(hi));
                if self.path == Path::Rotation {
                    let q = Quat::from_array(a).slerp(Quat::from_array(b), s);
                    q.to_array()
                } else {
                    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * s)
                }
            }
            Interpolation::CubicSpline => {
                // glTF's cubic Hermite: the out-tangent of the key before and the
                // in-tangent of the key after, each times the span.
                let (v0, b0) = (value(lo), key(lo, 2));
                let (v1, a1) = (value(hi), key(hi, 0));
                let (s2, s3) = (s * s, s * s * s);
                let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
                let h10 = s3 - 2.0 * s2 + s;
                let h01 = -2.0 * s3 + 3.0 * s2;
                let h11 = s3 - s2;
                let out: [f32; 4] = std::array::from_fn(|c| {
                    h00 * v0[c] + h10 * span * b0[c] + h01 * v1[c] + h11 * span * a1[c]
                });
                if self.path == Path::Rotation {
                    Quat::from_array(out).normalize().to_array()
                } else {
                    out
                }
            }
        }
    }
}

/// A node's rest transform: translation, rotation, scale.
#[derive(Clone, Copy)]
struct Trs {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}

impl Trs {
    fn matrix(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

/// Imports every animation in a glTF 2.0 file, binary `.glb` or `.gltf` text with its
/// buffers embedded, each sampled at `sample_fps`.
///
/// The skeleton is the joints of every skin, or with no skin every node an animation
/// moves and the nodes above them. A transform on nodes above the skeleton (a Z-up
/// export's turn, Mixamo's armature scale of `0.01`) is taken into character space, so
/// the clip is in metres with `+Y` up. Step, linear and cubic-spline samplers are read,
/// as are normalised-integer rotations and sparse accessors. The motion bone is the
/// skeleton's hips (`hips`, `pelvis`, `mixamorig:Hips`), or its first root; its place at
/// each frame comes from every translation above and on it, so a `root -> pelvis`
/// skeleton keeps the pelvis's bob and travel. Time starts at the first key.
///
/// # Errors
/// [`ImportError::Gltf`] if the file, an accessor or a sampler is malformed, a node above
/// the skeleton is scaled unevenly, or an animation changes a bone's scale;
/// [`ImportError::Empty`] with no animation that moves the skeleton.
#[allow(clippy::too_many_lines)]
pub fn from_gltf(bytes: &[u8], sample_fps: f32) -> Result<Vec<GenericMotionClip>, ImportError> {
    if !sample_fps.is_finite() || sample_fps <= 0.0 {
        return Err(ImportError::Gltf("sample_fps must be positive".into()));
    }
    let (doc, bin) = parse_gltf(bytes)?;
    let buffers = buffers_of(&doc, bin)?;
    let array = |key: &str| {
        doc.get(key)
            .and_then(|v| v.as_array())
            .map_or(&[][..], Vec::as_slice)
    };
    let nodes = array("nodes");
    if nodes.is_empty() {
        return Err(ImportError::Gltf("missing nodes array".into()));
    }
    let animations = array("animations");
    if animations.is_empty() {
        return Err(ImportError::Gltf("no animations in glTF".into()));
    }

    let mut node_parent = vec![None; nodes.len()];
    for (p_idx, node) in nodes.iter().enumerate() {
        for child in node
            .get("children")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            let c = index_of(child)
                .filter(|&c| c < nodes.len())
                .ok_or_else(|| {
                    ImportError::Gltf(format!("node {p_idx} names a child that is not a node"))
                })?;
            node_parent[c] = Some(p_idx);
        }
    }
    let rest: Vec<Trs> = nodes.iter().map(node_trs).collect::<Result<_, _>>()?;

    // The names a node's mesh gives its shapes, as exporters write them.
    let meshes = array("meshes");
    let shape_names = |node: usize| -> Vec<String> {
        nodes[node]
            .get("mesh")
            .and_then(index_of)
            .and_then(|mesh| meshes.get(mesh))
            .and_then(|mesh| mesh.get("extras"))
            .and_then(|extras| extras.get("targetNames"))
            .and_then(|names| names.as_array())
            .map(|names| {
                names
                    .iter()
                    .map(|name| name.as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };

    let mut tracks_of: Vec<(String, Vec<Track>, Vec<(String, Track)>)> = Vec::new();
    for (anim_i, anim) in animations.iter().enumerate() {
        let name = anim
            .get("name")
            .and_then(|v| v.as_str())
            .map_or_else(|| format!("clip_{anim_i}"), str::to_owned);
        let channels = anim
            .get("channels")
            .and_then(|v| v.as_array())
            .map_or(&[][..], Vec::as_slice);
        let samplers = anim
            .get("samplers")
            .and_then(|v| v.as_array())
            .map_or(&[][..], Vec::as_slice);
        let mut tracks = Vec::new();
        let mut shaped = Vec::new();
        for ch in channels {
            let target = ch.get("target");
            let Some(node) = target.and_then(|t| t.get("node")).and_then(index_of) else {
                continue;
            };
            if node >= nodes.len() {
                return Err(ImportError::Gltf(format!(
                    "a channel moves node {node}, which is not one"
                )));
            }
            let path = match target.and_then(|t| t.get("path")).and_then(|v| v.as_str()) {
                Some("translation") => Path::Translation,
                Some("rotation") => Path::Rotation,
                Some("scale") => Path::Scale,
                Some("weights") => Path::Weights,
                _ => continue,
            };
            let sampler = ch
                .get("sampler")
                .and_then(index_of)
                .and_then(|i| samplers.get(i))
                .ok_or_else(|| ImportError::Gltf("a channel names no sampler".into()))?;
            let interpolation = match sampler.get("interpolation").and_then(|v| v.as_str()) {
                None | Some("LINEAR") => Interpolation::Linear,
                Some("STEP") => Interpolation::Step,
                Some("CUBICSPLINE") => Interpolation::CubicSpline,
                Some(other) => {
                    return Err(ImportError::Gltf(format!(
                        "unknown interpolation `{other}`"
                    )));
                }
            };
            let input = sampler
                .get("input")
                .and_then(index_of)
                .ok_or_else(|| ImportError::Gltf("missing sampler input".into()))?;
            let output = sampler
                .get("output")
                .and_then(index_of)
                .ok_or_else(|| ImportError::Gltf("missing sampler output".into()))?;
            let (times, one) = read_accessor(&doc, &buffers, input)?;
            if one != 1 || times.is_empty() || times.windows(2).any(|w| w[1] < w[0]) {
                return Err(ImportError::Gltf(format!(
                    "sampler input {input} is not rising times"
                )));
            }
            let (values, width) = read_accessor(&doc, &buffers, output)?;
            let keys = times.len()
                * if interpolation == Interpolation::CubicSpline {
                    3
                } else {
                    1
                };
            if path == Path::Weights {
                // One weight a shape a key, the mesh's shapes in turn. A shape with no
                // name cannot be told from another mesh's, so it is not played.
                let names = shape_names(node);
                let each = values.len() / keys;
                if width != 1 || each == 0 || values.len() != keys * each {
                    return Err(ImportError::Gltf(format!(
                        "sampler output {output} holds {} weights for {} keys",
                        values.len(),
                        times.len()
                    )));
                }
                for (shape, name) in names.into_iter().enumerate().take(each) {
                    if name.is_empty() {
                        continue;
                    }
                    shaped.push((
                        name,
                        Track {
                            node,
                            path,
                            times: times.clone(),
                            values: values.iter().skip(shape).step_by(each).copied().collect(),
                            width: 1,
                            interpolation,
                        },
                    ));
                }
                continue;
            }
            let want = if path == Path::Rotation { 4 } else { 3 };
            if width != want || values.len() != keys * width {
                return Err(ImportError::Gltf(format!(
                    "sampler output {output} holds {} values for {} keys",
                    values.len() / width.max(1),
                    times.len()
                )));
            }
            tracks.push(Track {
                node,
                path,
                times,
                values,
                width,
                interpolation,
            });
        }
        if !tracks.is_empty() {
            tracks_of.push((name, tracks, shaped));
        }
    }

    // The skeleton: every skin's joints, or the nodes moved and those above them.
    let mut is_joint = vec![false; nodes.len()];
    for skin in array("skins") {
        for joint in skin
            .get("joints")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if let Some(j) = index_of(joint).filter(|&j| j < nodes.len()) {
                is_joint[j] = true;
            }
        }
    }
    if !is_joint.contains(&true) {
        for (_, tracks, _) in &tracks_of {
            for track in tracks {
                let mut node = Some(track.node);
                while let Some(n) = node {
                    is_joint[n] = true;
                    node = node_parent[n];
                }
            }
        }
    }
    let mut ordered = Vec::new();
    let mut placed = vec![false; nodes.len()];
    for node in 0..nodes.len() {
        place_joint(node, &node_parent, &is_joint, &mut placed, &mut ordered);
    }
    let mut bone_of = vec![None; nodes.len()];
    for (bone, &node) in ordered.iter().enumerate() {
        bone_of[node] = Some(bone);
    }
    let bone_parents: Vec<Option<usize>> = ordered
        .iter()
        .map(|&node| {
            let mut up = node_parent[node];
            while let Some(p) = up {
                if let Some(bone) = bone_of[p] {
                    return Some(bone);
                }
                up = node_parent[p];
            }
            None
        })
        .collect();
    // What lies above a bone that is not a bone itself: the armature, a Z-up turn.
    let above = |node: usize| -> Result<Mat4, ImportError> {
        let mut matrix = Mat4::IDENTITY;
        let mut up = node_parent[node];
        while let Some(p) = up {
            if bone_of[p].is_some() {
                break;
            }
            matrix = rest[p].matrix() * matrix;
            up = node_parent[p];
        }
        Ok(matrix)
    };
    let mut frames_above = Vec::with_capacity(ordered.len());
    for (bone, &node) in ordered.iter().enumerate() {
        let matrix = if bone_parents[bone].is_none() {
            above(node)?
        } else {
            Mat4::IDENTITY
        };
        let (scale, _, _) = matrix.to_scale_rotation_translation();
        if (scale.max_element() - scale.min_element()).abs() > 1e-3 * scale.max_element() {
            return Err(ImportError::Gltf(format!(
                "the nodes above `{}` scale it unevenly, by {scale}",
                node_name(nodes, node)
            )));
        }
        frames_above.push(matrix);
    }

    let bone_names: Vec<String> = ordered.iter().map(|&n| node_name(nodes, n)).collect();
    let motion_bone = bone_names
        .iter()
        .position(|n| infer_bone_role(n) == Some(BoneRole::Pelvis))
        .or_else(|| bone_parents.iter().position(Option::is_none))
        .unwrap_or(0);

    // A pose of the skeleton: each bone's place and turn in character space, from its
    // nodes' transforms.
    let pose = |trs: &[Trs]| -> (Vec<Vec3>, Vec<Quat>, Vec<Quat>) {
        let mut world: Vec<Mat4> = Vec::with_capacity(ordered.len());
        let mut joints_at = Vec::with_capacity(ordered.len());
        let mut turns = Vec::with_capacity(ordered.len());
        let mut locals = Vec::with_capacity(ordered.len());
        for (bone, &node) in ordered.iter().enumerate() {
            let parent = bone_parents[bone].map_or(frames_above[bone], |p| world[p]);
            let matrix = parent * trs[node].matrix();
            let (_, turned, at) = matrix.to_scale_rotation_translation();
            // A root's turn is in character space, the nodes above it included.
            let parent_turn = bone_parents[bone].map_or(Quat::IDENTITY, |p| turns[p]);
            locals.push((parent_turn.inverse() * turned).normalize());
            joints_at.push(at);
            turns.push(turned.normalize());
            world.push(matrix);
        }
        (joints_at, turns, locals)
    };
    let (rest_positions, _, rest_rotations) = pose(&rest);

    let mut clips = Vec::new();
    for (name, tracks, shaped) in tracks_of {
        if !tracks.iter().any(|t| bone_of[t.node].is_some()) {
            continue;
        }
        let start = tracks
            .iter()
            .map(|t| t.times[0])
            .fold(f32::INFINITY, f32::min);
        let end = tracks
            .iter()
            .map(|t| t.times[t.times.len() - 1])
            .fold(f32::NEG_INFINITY, f32::max);
        let frame_count = ((end - start) * sample_fps).round() as usize + 1;
        let mut local_rotations = Vec::with_capacity(frame_count * ordered.len());
        let mut root_translations = Vec::with_capacity(frame_count);
        for frame in 0..frame_count {
            let t = (start + frame as f32 / sample_fps).min(end);
            let mut trs = rest.clone();
            for track in &tracks {
                let v = track.sample(t);
                let at = &mut trs[track.node];
                match track.path {
                    Path::Weights => {}
                    Path::Translation => at.translation = Vec3::new(v[0], v[1], v[2]),
                    Path::Rotation => at.rotation = Quat::from_array(v).normalize(),
                    Path::Scale => {
                        let scale = Vec3::new(v[0], v[1], v[2]);
                        if bone_of[track.node].is_some()
                            && (scale - rest[track.node].scale).abs().max_element()
                                > 1e-3 * rest[track.node].scale.abs().max_element().max(1e-6)
                        {
                            return Err(ImportError::Gltf(format!(
                                "`{name}` changes the scale of `{}`, which is not played",
                                node_name(nodes, track.node)
                            )));
                        }
                    }
                }
            }
            let (joints_at, _, locals) = pose(&trs);
            local_rotations.extend(locals);
            root_translations.push(joints_at[motion_bone]);
        }
        // Several meshes of one character, its skin, lashes and teeth, carry one shape
        // each under one name and are keyed alike: the name is played once, at the
        // weight furthest from nought among them. A shape that stays out is left to
        // whoever plays the clip.
        let mut shapes: Vec<ShapeTrack> = Vec::new();
        for (shape, track) in &shaped {
            let weights = (0..frame_count)
                .map(|frame| track.sample((start + frame as f32 / sample_fps).min(end))[0]);
            match shapes.iter_mut().find(|known| known.name == *shape) {
                Some(known) => {
                    for (held, weight) in known.weights.iter_mut().zip(weights) {
                        if weight.abs() > held.abs() {
                            *held = weight;
                        }
                    }
                }
                None => shapes.push(ShapeTrack {
                    name: shape.clone(),
                    weights: weights.collect(),
                }),
            }
        }
        shapes.retain(|track| track.weights.iter().any(|weight| weight.abs() > 1e-4));
        clips.push(GenericMotionClip {
            name,
            fps: sample_fps,
            frame_count,
            bone_names: bone_names.clone(),
            bone_parents: bone_parents.clone(),
            rest_positions: rest_positions.clone(),
            rest_rotations: rest_rotations.clone(),
            local_rotations,
            motion_bone,
            root_translations,
            foot_contacts: None,
            shapes,
        });
    }
    if clips.is_empty() {
        return Err(ImportError::Empty);
    }
    Ok(clips)
}

/// Orders the skeleton's nodes parents first.
fn place_joint(
    node: usize,
    parents: &[Option<usize>],
    is_joint: &[bool],
    placed: &mut [bool],
    ordered: &mut Vec<usize>,
) {
    if placed[node] || !is_joint[node] {
        return;
    }
    placed[node] = true;
    let mut up = parents[node];
    while let Some(p) = up {
        if is_joint[p] {
            place_joint(p, parents, is_joint, placed, ordered);
            break;
        }
        up = parents[p];
    }
    ordered.push(node);
}

fn node_name(nodes: &[serde_json::Value], node: usize) -> String {
    nodes[node]
        .get("name")
        .and_then(|v| v.as_str())
        .map_or_else(|| format!("node_{node}"), str::to_owned)
}

fn index_of(value: &serde_json::Value) -> Option<usize> {
    value.as_u64().and_then(|u| usize::try_from(u).ok())
}

fn floats(value: Option<&serde_json::Value>, count: usize) -> Option<Vec<f32>> {
    let list = value?.as_array()?;
    (list.len() == count).then(|| {
        list.iter()
            .map(|v| v.as_f64().unwrap_or(0.0) as f32)
            .collect()
    })
}

/// A node's transform at rest, from its `matrix` or its `translation`, `rotation` and
/// `scale`.
fn node_trs(node: &serde_json::Value) -> Result<Trs, ImportError> {
    if let Some(m) = floats(node.get("matrix"), 16) {
        let matrix = Mat4::from_cols_slice(&m);
        let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
        return Ok(Trs {
            translation,
            rotation: rotation.normalize(),
            scale,
        });
    }
    let t = floats(node.get("translation"), 3).unwrap_or_else(|| vec![0.0; 3]);
    let r = floats(node.get("rotation"), 4).unwrap_or_else(|| vec![0.0, 0.0, 0.0, 1.0]);
    let s = floats(node.get("scale"), 3).unwrap_or_else(|| vec![1.0; 3]);
    let rotation = Quat::from_xyzw(r[0], r[1], r[2], r[3]);
    if !rotation.is_finite() || rotation.length_squared() < 1e-6 {
        return Err(ImportError::Gltf(
            "a node has no rotation to speak of".into(),
        ));
    }
    Ok(Trs {
        translation: Vec3::new(t[0], t[1], t[2]),
        rotation: rotation.normalize(),
        scale: Vec3::new(s[0], s[1], s[2]),
    })
}

/// The JSON of a `.glb` or `.gltf` file, and the binary chunk of a `.glb`.
fn parse_gltf(bytes: &[u8]) -> Result<(serde_json::Value, &[u8]), ImportError> {
    let (json, bin) = if bytes.starts_with(b"glTF") {
        parse_glb_chunks(bytes)?
    } else {
        (bytes, &[][..])
    };
    let doc =
        serde_json::from_slice(json).map_err(|e| ImportError::Gltf(format!("JSON parse: {e}")))?;
    Ok((doc, bin))
}

/// Each buffer's bytes: the binary chunk, or a base64 data URI. A buffer in a file of its
/// own cannot be read from the bytes alone.
fn buffers_of<'a>(
    doc: &serde_json::Value,
    bin: &'a [u8],
) -> Result<Vec<std::borrow::Cow<'a, [u8]>>, ImportError> {
    let list = doc
        .get("buffers")
        .and_then(|v| v.as_array())
        .map_or(&[][..], Vec::as_slice);
    list.iter()
        .map(|buffer| match buffer.get("uri").and_then(|v| v.as_str()) {
            None => Ok(std::borrow::Cow::Borrowed(bin)),
            Some(uri) => {
                let data = uri
                    .strip_prefix("data:")
                    .and_then(|rest| rest.split_once(";base64,"))
                    .ok_or_else(|| {
                        ImportError::Gltf(format!(
                            "the buffer `{uri}` is in a file of its own; read the .glb"
                        ))
                    })?
                    .1;
                Ok(std::borrow::Cow::Owned(decode_base64(data)?))
            }
        })
        .collect()
}

fn decode_base64(input: &str) -> Result<Vec<u8>, ImportError> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0u32);
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => u32::from(b - b'A'),
            b'a'..=b'z' => u32::from(b - b'a') + 26,
            b'0'..=b'9' => u32::from(b - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return Err(ImportError::Gltf("invalid base64 in a data URI".into())),
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn parse_glb_chunks(bytes: &[u8]) -> Result<(&[u8], &[u8]), ImportError> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err(ImportError::Gltf("missing glTF magic header".into()));
    }
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let version = word(4);
    if version != 2 {
        return Err(ImportError::Gltf(format!(
            "unsupported glTF version {version}"
        )));
    }
    let mut cursor = 12usize;
    let mut json_chunk: Option<&[u8]> = None;
    let mut bin_chunk: Option<&[u8]> = None;
    while cursor + 8 <= bytes.len() {
        let len = word(cursor) as usize;
        let kind = word(cursor + 4);
        cursor += 8;
        let end = cursor
            .checked_add(len)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| ImportError::Gltf("truncated GLB chunk".into()))?;
        match kind {
            0x4E4F_534A => json_chunk = Some(&bytes[cursor..end]),
            0x004E_4942 => bin_chunk = Some(&bytes[cursor..end]),
            _ => {}
        }
        cursor = end;
    }
    let json = json_chunk.ok_or_else(|| ImportError::Gltf("missing JSON chunk".into()))?;
    Ok((json, bin_chunk.unwrap_or(&[])))
}

/// Reads an accessor's elements as floats, with its component count: `f32`s as they are,
/// integers as they are or, `normalized`, mapped to `-1..=1` or `0..=1` as glTF says.
/// Sparse substitutions are applied.
#[allow(
    clippy::too_many_lines,
    reason = "the accessor, its view and its sparse substitutions, in the order glTF lays them"
)]
fn read_accessor(
    doc: &serde_json::Value,
    buffers: &[std::borrow::Cow<'_, [u8]>],
    idx: usize,
) -> Result<(Vec<f32>, usize), ImportError> {
    let err = |what: &str| ImportError::Gltf(format!("accessor {idx}: {what}"));
    let acc = doc
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(idx))
        .ok_or_else(|| err("not there"))?;
    let width = match acc.get("type").and_then(|v| v.as_str()) {
        Some("SCALAR") => 1,
        Some("VEC2") => 2,
        Some("VEC3") => 3,
        Some("VEC4") => 4,
        Some("MAT4") => 16,
        _ => return Err(err("unknown type")),
    };
    let component = acc
        .get("componentType")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let normalized = acc
        .get("normalized")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let count = acc
        .get("count")
        .and_then(index_of)
        .ok_or_else(|| err("no count"))?;
    let size = match component {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(err("unknown componentType")),
    };
    let decode = |bytes: &[u8]| -> f32 {
        match component {
            5126 => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            5120 => {
                let v = f32::from(bytes[0] as i8);
                if normalized { (v / 127.0).max(-1.0) } else { v }
            }
            5121 => {
                let v = f32::from(bytes[0]);
                if normalized { v / 255.0 } else { v }
            }
            5122 => {
                let v = f32::from(i16::from_le_bytes([bytes[0], bytes[1]]));
                if normalized {
                    (v / 32767.0).max(-1.0)
                } else {
                    v
                }
            }
            5123 => {
                let v = f32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
                if normalized { v / 65535.0 } else { v }
            }
            _ => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32,
        }
    };
    let view = |view: usize| -> Result<(&[u8], Option<usize>), ImportError> {
        let bv = doc
            .get("bufferViews")
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(view))
            .ok_or_else(|| err("bufferView not there"))?;
        let buffer = bv
            .get("buffer")
            .and_then(index_of)
            .and_then(|b| buffers.get(b))
            .ok_or_else(|| err("buffer not there"))?;
        let offset = bv.get("byteOffset").and_then(index_of).unwrap_or(0);
        let length = bv
            .get("byteLength")
            .and_then(index_of)
            .ok_or_else(|| err("bufferView has no length"))?;
        let bytes = offset
            .checked_add(length)
            .and_then(|end| buffer.get(offset..end))
            .ok_or_else(|| err("bufferView reads past its buffer"))?;
        Ok((bytes, bv.get("byteStride").and_then(index_of)))
    };
    let elements = |bytes: &[u8],
                    stride: usize,
                    at: usize,
                    n: usize,
                    out: &mut Vec<f32>|
     -> Result<(), ImportError> {
        for i in 0..n {
            for c in 0..width {
                let start = at + i * stride + c * size;
                let chunk = bytes
                    .get(start..start + size)
                    .ok_or_else(|| err("reads past its bufferView"))?;
                out.push(decode(chunk));
            }
        }
        Ok(())
    };
    if count > (1 << 26) {
        return Err(err("too many elements"));
    }
    let mut out = Vec::with_capacity(count * width);
    match acc.get("bufferView").and_then(index_of) {
        Some(v) => {
            let (bytes, stride) = view(v)?;
            let at = acc.get("byteOffset").and_then(index_of).unwrap_or(0);
            elements(bytes, stride.unwrap_or(width * size), at, count, &mut out)?;
        }
        None => out.resize(count * width, 0.0),
    }
    if let Some(sparse) = acc.get("sparse") {
        let n = sparse
            .get("count")
            .and_then(index_of)
            .ok_or_else(|| err("sparse has no count"))?;
        let indices = sparse
            .get("indices")
            .ok_or_else(|| err("sparse has no indices"))?;
        let values = sparse
            .get("values")
            .ok_or_else(|| err("sparse has no values"))?;
        let (ibytes, _) = view(
            indices
                .get("bufferView")
                .and_then(index_of)
                .ok_or_else(|| err("sparse indices have no bufferView"))?,
        )?;
        let ioff = indices.get("byteOffset").and_then(index_of).unwrap_or(0);
        let isize = match indices
            .get("componentType")
            .and_then(serde_json::Value::as_u64)
        {
            Some(5121) => 1,
            Some(5123) => 2,
            Some(5125) => 4,
            _ => return Err(err("sparse indices of an unknown type")),
        };
        let (vbytes, _) = view(
            values
                .get("bufferView")
                .and_then(index_of)
                .ok_or_else(|| err("sparse values have no bufferView"))?,
        )?;
        let voff = values.get("byteOffset").and_then(index_of).unwrap_or(0);
        let mut replaced = Vec::with_capacity(n * width);
        elements(vbytes, width * size, voff, n, &mut replaced)?;
        for i in 0..n {
            let start = ioff + i * isize;
            let raw = ibytes
                .get(start..start + isize)
                .ok_or_else(|| err("sparse indices read past their bufferView"))?;
            let target = match isize {
                1 => usize::from(raw[0]),
                2 => usize::from(u16::from_le_bytes([raw[0], raw[1]])),
                _ => u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize,
            };
            if target >= count {
                return Err(err("a sparse index past the accessor"));
            }
            out[target * width..(target + 1) * width]
                .copy_from_slice(&replaced[i * width..(i + 1) * width]);
        }
    }
    Ok((out, width))
}

#[cfg(test)]
mod tests {
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    use super::*;
    use crate::rig::Side;

    fn rig() -> Rig {
        let pack = build_synthetic_pack();
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character");
        Rig::new(&person.skeleton).expect("rig")
    }

    /// The angle between two rotations, radians, without the loss `acos` has near nought.
    fn apart(a: Quat, b: Quat) -> f32 {
        let d = a.inverse() * b;
        2.0 * Vec3::new(d.x, d.y, d.z).length().atan2(d.w.abs())
    }

    const NOD: &str = r"HIERARCHY
ROOT Hips
{
    OFFSET 0.0 95.0 0.0
    CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
    JOINT Spine
    {
        OFFSET 0.0 15.0 0.0
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT Head
        {
            OFFSET 0.0 45.0 0.0
            CHANNELS 3 Zrotation Xrotation Yrotation
            End Site
            {
                OFFSET 0.0 15.0 0.0
            }
        }
    }
}
MOTION
Frames: 3
Frame Time: 0.05
0.0 95.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0
0.0 95.0 5.0 0.0 0.0 10.0 0.0 5.0 0.0 0.0 0.0 15.0
0.0 95.0 10.0 0.0 0.0 20.0 0.0 10.0 0.0 0.0 0.0 30.0
";

    #[test]
    fn bvh_importer_parses_hierarchy_and_retargets_to_rig() {
        let generic = from_bvh("nod", NOD).expect("parses BVH");
        assert_eq!(generic.frame_count, 3);
        assert_eq!(generic.bone_count(), 3);
        assert!((generic.fps - 20.0).abs() < 1e-4);
        assert!(
            (generic.root_translations[0].y - 0.95).abs() < 1e-4,
            "cm auto-scaled to m"
        );

        let rig = rig();
        let clip = retarget_generic(&generic, &rig, false).expect("retargets");
        assert!(clip.frames().len() >= 4);
        let head = rig.head.expect("head");
        let last_head = clip.frames().last().expect("last").world(&rig, head);
        assert!(
            last_head.angle_between(Quat::IDENTITY) > 0.3,
            "head rotation transferred from BVH"
        );
    }

    /// A figure of CMU's shape: the root at the ground's origin, the legs below it and the
    /// head above, 31 units in all, as the database's files are.
    fn cmu_like(rows: &str) -> String {
        format!(
            "HIERARCHY
ROOT hip
{{
    OFFSET 0 0 0
    CHANNELS 6 Xposition Yposition Zposition Zrotation Yrotation Xrotation
    JOINT lThigh
    {{
        OFFSET 1.6 -1.2 0
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT lShin
        {{
            OFFSET 0 -7.3 0
            CHANNELS 3 Zrotation Xrotation Yrotation
            End Site
            {{
                OFFSET 0 -7.1 0
            }}
        }}
    }}
    JOINT chest
    {{
        OFFSET 0 6.4 0
        CHANNELS 3 Zrotation Xrotation Yrotation
        End Site
        {{
            OFFSET 0 8.6 0
        }}
    }}
}}
MOTION
Frames: 1
Frame Time: 0.0083333
{rows}
"
        )
    }

    #[test]
    fn a_cmu_file_is_read_in_its_own_unit_and_a_bad_row_is_an_error() {
        let clip = from_bvh("cmu", &cmu_like("0 15.6 0 0 0 0 0 0 0 0 0 0 0 0 0")).expect("reads");
        let height = clip.root_translations[0].y + 0.0;
        // 15.6 units of 1/0.45 inch is 0.88 m of hip, as a person's.
        assert!(
            (height - 15.6 * 0.056_444).abs() < 1e-4,
            "hips at {height} m"
        );
        assert!(matches!(
            from_bvh("bad", &cmu_like("0 15.6 0 0 0 0 0 x 0 0 0 0 0 0 0")),
            Err(ImportError::Bvh(_))
        ));
        assert!(matches!(
            from_bvh("short", &cmu_like("0 15.6 0 0 0 0 0 0 0 0 0 0")),
            Err(ImportError::Bvh(_))
        ));
        let metres = from_bvh_in(
            "given",
            &cmu_like("0 15.6 0 0 0 0 0 0 0 0 0 0 0 0 0"),
            Some(0.01),
        )
        .expect("reads");
        assert!((metres.root_translations[0].y - 0.156).abs() < 1e-5);
    }

    /// A `.glb` of `nodes`, `animations`, and accessors over `bin`, written as JSON.
    fn glb(json: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = serde_json::to_vec(json).expect("json");
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let mut bin = bin.to_vec();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&bin);
        out
    }

    /// Buffer views and accessors over runs of floats laid end to end.
    struct Bin {
        bytes: Vec<u8>,
        views: Vec<serde_json::Value>,
        accessors: Vec<serde_json::Value>,
    }

    impl Bin {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                views: Vec::new(),
                accessors: Vec::new(),
            }
        }

        fn raw(
            &mut self,
            data: &[u8],
            count: usize,
            kind: &str,
            component: u32,
            normalized: bool,
        ) -> usize {
            while !self.bytes.len().is_multiple_of(4) {
                self.bytes.push(0);
            }
            self.views.push(serde_json::json!({
                "buffer": 0, "byteOffset": self.bytes.len(), "byteLength": data.len()
            }));
            self.bytes.extend_from_slice(data);
            self.accessors.push(serde_json::json!({
                "bufferView": self.views.len() - 1, "componentType": component,
                "count": count, "type": kind, "normalized": normalized
            }));
            self.accessors.len() - 1
        }

        fn floats(&mut self, values: &[f32], kind: &str, width: usize) -> usize {
            let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            self.raw(&data, values.len() / width, kind, 5126, false)
        }
    }

    #[test]
    fn a_cubic_spline_track_is_sampled_on_its_curve() {
        // One key at 0 s and one at 1 s on `x`, with tangents: the curve's middle lies off
        // the straight line between them, where a linear read would put it.
        let mut bin = Bin::new();
        let times = bin.floats(&[0.0, 1.0], "SCALAR", 1);
        // in-tangent, value, out-tangent for each key.
        let values = bin.floats(
            &[
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0,
                0.0, 0.0,
            ],
            "VEC3",
            3,
        );
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "nodes": [{ "name": "hips", "translation": [0.0, 1.0, 0.0] }],
            "buffers": [{ "byteLength": bin.bytes.len() }],
            "bufferViews": bin.views, "accessors": bin.accessors,
            "animations": [{
                "name": "slide",
                "samplers": [{ "input": times, "output": values, "interpolation": "CUBICSPLINE" }],
                "channels": [{ "sampler": 0, "target": { "node": 0, "path": "translation" } }]
            }]
        });
        let clips = from_gltf(&glb(&json, &bin.bytes), 30.0).expect("imports");
        let clip = &clips[0];
        assert_eq!(clip.frame_count, 31);
        // Hermite at s = 0.5 with v0 = 0, out-tangent 2, v1 = 1, in-tangent 0: 0.75.
        let middle = clip.root_translations[15].x;
        assert!((middle - 0.75).abs() < 1e-5, "x at the middle is {middle}");
        assert!((clip.root_translations[30].x - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_gltf_with_its_buffer_in_a_data_uri_reads_as_its_glb_does() {
        let mut bin = Bin::new();
        let times = bin.floats(&[0.5, 1.5], "SCALAR", 1);
        let values = bin.floats(&[0.0, 1.0, 0.0, 0.0, 2.0, 0.0], "VEC3", 3);
        let encode = |bytes: &[u8]| {
            const TABLE: &[u8] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::new();
            for chunk in bytes.chunks(3) {
                let word = chunk
                    .iter()
                    .enumerate()
                    .fold(0u32, |w, (i, &b)| w | (u32::from(b) << (16 - 8 * i)));
                for k in 0..=chunk.len() {
                    out.push(char::from(TABLE[((word >> (18 - 6 * k)) & 63) as usize]));
                }
            }
            while !out.len().is_multiple_of(4) {
                out.push('=');
            }
            out
        };
        let json = |buffer: serde_json::Value| {
            serde_json::json!({
                "asset": { "version": "2.0" },
                "nodes": [{ "name": "hips" }],
                "buffers": [buffer],
                "bufferViews": bin.views, "accessors": bin.accessors,
                "animations": [{
                    "samplers": [{ "input": times, "output": values }],
                    "channels": [{ "sampler": 0, "target": { "node": 0, "path": "translation" } }]
                }]
            })
        };
        let embedded = json(serde_json::json!({
            "byteLength": bin.bytes.len(),
            "uri": format!("data:application/octet-stream;base64,{}", encode(&bin.bytes))
        }));
        let text = serde_json::to_vec(&embedded).expect("json");
        let from_text = &from_gltf(&text, 10.0).expect("the .gltf reads")[0];
        let packed = glb(
            &json(serde_json::json!({ "byteLength": bin.bytes.len() })),
            &bin.bytes,
        );
        let from_glb = &from_gltf(&packed, 10.0).expect("the .glb reads")[0];
        assert_eq!(from_text.root_translations, from_glb.root_translations);
        // Time starts at the first key, half a second in.
        assert_eq!(from_text.frame_count, 11);
        assert!(from_text.root_translations[0].abs_diff_eq(Vec3::Y, 1e-6));
        assert!(from_text.root_translations[10].abs_diff_eq(Vec3::Y * 2.0, 1e-6));
    }

    #[test]
    fn a_faces_shapes_are_read_by_name_and_go_with_the_clip_onto_its_skeleton() {
        // A pelvis that turns under two meshes that name their shapes. The skin keys its
        // smile and its blink and leaves its jaw shut; the lashes key the blink again.
        let mut bin = Bin::new();
        let times = bin.floats(&[0.0, 1.0], "SCALAR", 1);
        let turn = Quat::from_rotation_y(0.4);
        let turns = bin.floats(
            &[Quat::IDENTITY.to_array(), turn.to_array()].concat(),
            "VEC4",
            4,
        );
        // A key holds every shape of the mesh in turn: smile, blink, jaw.
        let skin = bin.floats(&[0.0, 0.2, 0.0, 0.5, 1.0, 0.0], "SCALAR", 1);
        let lashes = bin.floats(&[0.2, 1.0], "SCALAR", 1);
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "nodes": [
                { "name": "pelvis", "translation": [0.0, 1.0, 0.0] },
                { "name": "skin", "mesh": 0 },
                { "name": "lashes", "mesh": 1 }
            ],
            "meshes": [
                { "primitives": [],
                  "extras": { "targetNames": ["mouthSmileLeft", "eyeBlinkLeft", "jawOpen"] } },
                { "primitives": [], "extras": { "targetNames": ["eyeBlinkLeft"] } }
            ],
            "skins": [{ "joints": [0] }],
            "buffers": [{ "byteLength": bin.bytes.len() }],
            "bufferViews": bin.views, "accessors": bin.accessors,
            "animations": [{
                "name": "smile",
                "samplers": [
                    { "input": times, "output": turns },
                    { "input": times, "output": skin },
                    { "input": times, "output": lashes }
                ],
                "channels": [
                    { "sampler": 0, "target": { "node": 0, "path": "rotation" } },
                    { "sampler": 1, "target": { "node": 1, "path": "weights" } },
                    { "sampler": 2, "target": { "node": 2, "path": "weights" } }
                ]
            }]
        });
        let source = &from_gltf(&glb(&json, &bin.bytes), 10.0).expect("imports")[0];
        let names: Vec<&str> = source.shapes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            ["mouthSmileLeft", "eyeBlinkLeft"],
            "one track a name, and none for the jaw that stays shut"
        );
        let smile = &source.shapes[0].weights;
        assert_eq!(smile.len(), source.frame_count);
        assert!(
            (smile[5] - 0.25).abs() < 1e-5,
            "half way it is {}",
            smile[5]
        );
        let blink = &source.shapes[1].weights;
        assert!((blink[0] - 0.2).abs() < 1e-6 && (blink[10] - 1.0).abs() < 1e-6);

        // Played on its own skeleton it is resampled, the shapes with the bones.
        let bones = [CookedBone {
            name: "pelvis".into(),
            parent: None,
            translation: [0.0, 1.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            relaxed: [0.0, 0.0, 0.0, 1.0],
            relaxed_offset: [0.0; 3],
            role: None,
            twist: None,
        }];
        let clip = onto_skeleton(source, &bones, false).expect("plays");
        assert_eq!(clip.frames().len(), 31);
        let smile = &clip.shapes()[0];
        assert_eq!(smile.name, "mouthSmileLeft");
        assert_eq!(smile.weights.len(), 31, "a weight a pose");
        assert!((smile.weights[15] - 0.25).abs() < 1e-5);
        assert!((smile.at(0.5, false) - 0.25).abs() < 1e-5);
        assert!((smile.at(9.0, false) - 0.5).abs() < 1e-6, "held at its end");
    }

    #[test]
    fn a_take_cut_from_a_longer_one_comes_round_to_where_it_began_when_it_loops() {
        // One bone that has turned a little further by the last frame than it began, sunk
        // a little, and whose smile has not quite gone: a take cut from a performance.
        let frames = 31;
        let turn_at = |frame: usize| {
            let round = frame as f32 / 30.0 * std::f32::consts::TAU;
            Quat::from_rotation_x(0.05 * round.sin() + 0.004 * frame as f32)
        };
        let source = GenericMotionClip {
            name: "idle".into(),
            fps: FRAMES_PER_SECOND,
            frame_count: frames,
            bone_names: vec!["pelvis".into()],
            bone_parents: vec![None],
            rest_positions: vec![Vec3::new(0.0, 0.9, 0.0)],
            rest_rotations: vec![Quat::IDENTITY],
            local_rotations: (0..frames).map(turn_at).collect(),
            motion_bone: 0,
            root_translations: (0..frames)
                .map(|frame| Vec3::new(0.0, 0.9 - 0.0002 * frame as f32, 0.0))
                .collect(),
            foot_contacts: None,
            shapes: vec![ShapeTrack {
                name: "mouthSmileLeft".into(),
                weights: (0..frames)
                    .map(|frame| 0.2 + 0.004 * frame as f32)
                    .collect(),
            }],
        };
        let bones = [CookedBone {
            name: "pelvis".into(),
            parent: None,
            translation: [0.0, 0.9, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            relaxed: [0.0, 0.0, 0.0, 1.0],
            relaxed_offset: [0.0; 3],
            role: None,
            twist: None,
        }];
        let ends_short = apart(turn_at(frames - 1), turn_at(0));
        assert!(ends_short > 0.1, "the take does not close: {ends_short}");

        // Played once it is as it was made.
        let once = onto_skeleton(&source, &bones, false).expect("plays");
        assert!(apart(once.frames()[30].rotations[0], turn_at(30)) < 1e-5);
        assert!((once.shapes()[0].weights[30] - 0.32).abs() < 1e-5);

        // Looped, the pose after its last is its first, and no step in it is larger than
        // the take's own plus a share of what it was short by.
        let looped = onto_skeleton(&source, &bones, true).expect("loops");
        let poses = looped.frames();
        assert_eq!(poses.len(), 30, "the last frame is the first come round");
        assert!(
            apart(poses[0].rotations[0], turn_at(0)) < 1e-6,
            "it starts as it was"
        );
        let step = |a: &Pose, b: &Pose| apart(a.rotations[0], b.rotations[0]);
        let seam = step(&poses[29], &poses[0]);
        let widest = (0..29)
            .map(|at| step(&poses[at], &poses[at + 1]))
            .fold(0.0, f32::max);
        assert!(
            seam <= widest * 1.5,
            "the seam {seam} against {widest} inside"
        );
        assert!(
            seam < ends_short * 0.2,
            "{seam} of {ends_short} left at the seam"
        );
        let sunk = poses[29].pelvis_offset.y - poses[0].pelvis_offset.y;
        assert!(sunk.abs() < 3e-4, "the pelvis comes back up: {sunk}");
        let smile = &looped.shapes()[0].weights;
        assert!((smile[0] - 0.2).abs() < 1e-6);
        assert!(
            (smile[29] - smile[0]).abs() < 0.01,
            "the smile too: {}",
            smile[29]
        );
    }

    #[test]
    fn a_take_that_ends_far_from_where_it_began_loops_as_it_was_made() {
        // A head that turns away over the take and never comes back, a pelvis that sinks
        // a hand's breadth and a mouth that opens: none of it a cut's leftover.
        let frames = 31;
        let turn_at = |frame: usize| Quat::from_rotation_y(0.4 * frame as f32 / 30.0);
        let source = GenericMotionClip {
            name: "turn away".into(),
            fps: FRAMES_PER_SECOND,
            frame_count: frames,
            bone_names: vec!["pelvis".into()],
            bone_parents: vec![None],
            rest_positions: vec![Vec3::new(0.0, 0.9, 0.0)],
            rest_rotations: vec![Quat::IDENTITY],
            local_rotations: (0..frames).map(turn_at).collect(),
            motion_bone: 0,
            root_translations: (0..frames)
                .map(|frame| Vec3::new(0.0, 0.9 - 0.004 * frame as f32, 0.0))
                .collect(),
            foot_contacts: None,
            shapes: vec![ShapeTrack {
                name: "jawOpen".into(),
                weights: (0..frames).map(|frame| 0.02 * frame as f32).collect(),
            }],
        };
        let bones = [CookedBone {
            name: "pelvis".into(),
            parent: None,
            translation: [0.0, 0.9, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            relaxed: [0.0, 0.0, 0.0, 1.0],
            relaxed_offset: [0.0; 3],
            role: None,
            twist: None,
        }];
        assert!(apart(turn_at(30), turn_at(0)) > SEAM_TURN);

        let looped = onto_skeleton(&source, &bones, true).expect("loops");
        let poses = looped.frames();
        assert_eq!(poses.len(), 30);
        for (frame, pose) in poses.iter().enumerate() {
            assert!(
                apart(pose.rotations[0], turn_at(frame)) < 1e-5,
                "frame {frame} turns as it was made"
            );
            assert!(
                (pose.pelvis_offset.y + 0.004 * frame as f32).abs() < 1e-5,
                "frame {frame} sinks as it was made: {}",
                pose.pelvis_offset.y
            );
            let open = looped.shapes()[0].weights[frame];
            assert!(
                (open - 0.02 * frame as f32).abs() < 1e-5,
                "frame {frame} opens as it was made: {open}"
            );
        }
    }

    #[test]
    fn a_pelvis_that_sways_under_a_root_resting_on_its_side_sways_level() {
        // A skeleton made with z up: its root rests turned a quarter about x, and the
        // pelvis under it sways a centimetre forward and sinks two millimetres.
        let side = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let rest = Vec3::new(0.0, 0.9, 0.0);
        let sway = Vec3::new(0.0, -0.002, 0.01);
        let source = GenericMotionClip {
            name: "sway".into(),
            fps: FRAMES_PER_SECOND,
            frame_count: 2,
            bone_names: vec!["root".into(), "pelvis".into()],
            bone_parents: vec![None, Some(0)],
            rest_positions: vec![Vec3::ZERO, rest],
            rest_rotations: vec![side, side.inverse()],
            local_rotations: vec![side, side.inverse(), side, side.inverse()],
            motion_bone: 1,
            root_translations: vec![rest, rest + sway],
            foot_contacts: None,
            shapes: Vec::new(),
        };
        let bone = |name: &str, parent: Option<u16>, step: Vec3, turn: Quat| CookedBone {
            name: name.into(),
            parent,
            translation: step.to_array(),
            rotation: turn.to_array(),
            relaxed: [0.0, 0.0, 0.0, 1.0],
            relaxed_offset: [0.0; 3],
            role: None,
            twist: None,
        };
        let bones = [
            bone("root", None, Vec3::ZERO, side),
            bone("pelvis", Some(0), side.inverse() * rest, side.inverse()),
        ];
        let clip = onto_skeleton(&source, &bones, false).expect("plays");
        let moved = clip.frames()[1].pelvis_offset;
        assert!(moved.abs_diff_eq(sway, 1e-6), "in character space: {moved}");
        assert!(clip.frames()[0].pelvis_offset.length() < 1e-6);
    }

    #[test]
    fn normalised_short_rotations_a_root_bone_above_the_pelvis_and_an_armature_are_read() {
        // Armature (scale 0.01, turned from Z up) -> root -> pelvis, the pelvis rising 10
        // units and turning about its own z with rotations stored as normalised shorts.
        let mut bin = Bin::new();
        let times = bin.floats(&[0.0, 1.0], "SCALAR", 1);
        let lift = bin.floats(&[0.0, 0.0, 90.0, 0.0, 0.0, 100.0], "VEC3", 3);
        let turn = Quat::from_rotation_z(0.5);
        let shorts: Vec<u8> = [Quat::IDENTITY, turn]
            .iter()
            .flat_map(Quat::to_array)
            .flat_map(|c| ((c * 32767.0).round() as i16).to_le_bytes())
            .collect();
        let rotations = bin.raw(&shorts, 2, "VEC4", 5122, true);
        let up = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "nodes": [
                { "name": "Armature", "children": [1], "scale": [0.01, 0.01, 0.01],
                  "rotation": up.to_array() },
                { "name": "root", "children": [2] },
                { "name": "pelvis", "translation": [0.0, 0.0, 90.0] }
            ],
            "skins": [{ "joints": [1, 2] }],
            "buffers": [{ "byteLength": bin.bytes.len() }],
            "bufferViews": bin.views, "accessors": bin.accessors,
            "animations": [{
                "name": "rise",
                "samplers": [
                    { "input": times, "output": lift },
                    { "input": times, "output": rotations }
                ],
                "channels": [
                    { "sampler": 0, "target": { "node": 2, "path": "translation" } },
                    { "sampler": 1, "target": { "node": 2, "path": "rotation" } }
                ]
            }]
        });
        let clip = &from_gltf(&glb(&json, &bin.bytes), 10.0).expect("imports")[0];
        assert_eq!(clip.bone_names, ["root", "pelvis"]);
        assert_eq!(clip.motion_bone, 1);
        // Z up turned to Y up, and centimetres to metres.
        assert!(clip.rest_positions[1].abs_diff_eq(Vec3::new(0.0, 0.9, 0.0), 1e-5));
        assert!(clip.root_translations[10].abs_diff_eq(Vec3::new(0.0, 1.0, 0.0), 1e-5));
        // The pelvis turns about its own z, which is the file's up and character space's z
        // turned to y.
        let world = clip.world_rotation(10, 1) * clip.rest_world_rotation(1).inverse();
        assert!(apart(world, Quat::from_rotation_y(0.5)) < 1e-4, "{world:?}");
    }

    #[test]
    fn a_t_pose_take_holds_its_arms_as_the_take_does_on_a_rig_bound_otherwise() {
        let rig = rig();
        // A take of the rig's own skeleton, its arms straight out to the sides at rest
        // where the rig's are bound otherwise.
        let n = rig.len();
        let mut rest_positions: Vec<Vec3> = (0..n).map(|b| rig.bind(b)).collect();
        let mut held = Vec::new();
        for side in Side::BOTH {
            let arm = rig.arm(side);
            let shoulder = rig.bind(arm.upper);
            let (upper, lower) = rig.arm_lengths(side);
            let out = Vec3::X * side.sign();
            let elbow = shoulder + out * upper;
            let wrist = elbow + out * lower;
            for (bone, at) in rest_positions.iter_mut().enumerate() {
                if bone == arm.lower || rig.descends(bone, arm.lower) {
                    *at += elbow - rig.bind(arm.lower);
                }
                if bone == arm.end || rig.descends(bone, arm.end) {
                    *at += wrist - elbow - (rig.bind(arm.end) - rig.bind(arm.lower));
                }
            }
            held.push((arm.upper, out));
        }
        let source = GenericMotionClip {
            name: "stand".into(),
            fps: 30.0,
            frame_count: 2,
            bone_names: (0..n).map(|b| rig.name(b).to_owned()).collect(),
            bone_parents: (0..n).map(|b| rig.parent(b)).collect(),
            rest_positions,
            rest_rotations: vec![Quat::IDENTITY; n],
            local_rotations: vec![Quat::IDENTITY; 2 * n],
            motion_bone: rig.pelvis,
            root_translations: vec![rig.bind(rig.pelvis); 2],
            foot_contacts: Some(vec![[true, true, false, false]; 2]),
            shapes: Vec::new(),
        };
        let clip = retarget_generic(&source, &rig, false).expect("retargets");
        let pose = &clip.frames()[0];
        for (upper, out) in held {
            let dir = pose.world(&rig, upper) * rig.direction(upper);
            assert!(dir.angle_between(out) < 1e-3, "{dir} against {out}");
        }
        assert!(pose.pelvis_offset.length() < 1e-5, "{}", pose.pelvis_offset);
        assert_eq!(clip.contacts().map(<[_]>::len), Some(clip.frames().len()));
        assert_eq!(clip.contacts().expect("contacts")[0], [true, false]);
    }

    /// The synthetic person, which has no fingers, with five of three joints on each hand.
    fn rig_with_hands() -> Rig {
        let plain = rig();
        let bone = |name: String, parent: Option<usize>, step: Vec3| CookedBone {
            name,
            parent: parent.map(|p| p as u16),
            translation: step.to_array(),
            rotation: [0.0, 0.0, 0.0, 1.0],
            relaxed: [0.0, 0.0, 0.0, 1.0],
            relaxed_offset: [0.0; 3],
            role: None,
            twist: None,
        };
        let mut bones: Vec<CookedBone> = (0..plain.len())
            .map(|b| {
                let from = plain.parent(b).map_or(Vec3::ZERO, |p| plain.bind(p));
                bone(
                    plain.name(b).to_owned(),
                    plain.parent(b),
                    plain.bind(b) - from,
                )
            })
            .collect();
        for side in Side::BOTH {
            let suffix = if side == Side::Left { "l" } else { "r" };
            for (finger, across) in [
                ("thumb", 0.04),
                ("index", 0.025),
                ("middle", 0.008),
                ("ring", -0.01),
                ("pinky", -0.025),
            ] {
                let mut parent = plain.arm(side).end;
                for joint in 1..=3 {
                    let step = if joint == 1 {
                        Vec3::new(side.sign() * 0.08, 0.0, across)
                    } else {
                        Vec3::new(side.sign() * 0.03, 0.0, 0.0)
                    };
                    bones.push(bone(
                        format!("{finger}_0{joint}_{suffix}"),
                        Some(parent),
                        step,
                    ));
                    parent = bones.len() - 1;
                }
            }
        }
        Rig::from_cooked(&bones).expect("rig")
    }

    #[test]
    fn a_take_that_turns_a_finger_turns_it_and_leaves_the_others_curled() {
        let rig = rig_with_hands();
        // The take has the body and the left index finger, which bends at its middle
        // knuckle; it has no other fingers.
        let kept: Vec<usize> = (0..rig.len())
            .filter(|&b| {
                !matches!(rig.role(b), Some(BoneRole::Finger { .. }))
                    || rig.name(b).starts_with("index_0") && rig.name(b).ends_with("_l")
            })
            .collect();
        let n = kept.len();
        let bent = kept
            .iter()
            .position(|&b| rig.name(b) == "index_02_l")
            .expect("the finger");
        let mut local_rotations = vec![Quat::IDENTITY; 2 * n];
        local_rotations[n + bent] = Quat::from_rotation_x(0.7);
        let source = GenericMotionClip {
            name: "point".into(),
            fps: 30.0,
            frame_count: 2,
            bone_names: kept.iter().map(|&b| rig.name(b).to_owned()).collect(),
            bone_parents: kept
                .iter()
                .map(|&b| {
                    rig.parent(b)
                        .and_then(|p| kept.iter().position(|&k| k == p))
                })
                .collect(),
            rest_positions: kept.iter().map(|&b| rig.bind(b)).collect(),
            rest_rotations: vec![Quat::IDENTITY; n],
            local_rotations,
            motion_bone: kept
                .iter()
                .position(|&b| b == rig.pelvis)
                .expect("a pelvis"),
            root_translations: vec![rig.bind(rig.pelvis); 2],
            foot_contacts: None,
            shapes: Vec::new(),
        };
        let clip = retarget_generic(&source, &rig, false).expect("retargets");
        let last = clip.frames().last().expect("a pose");
        let finger = rig.find("index_02_l").expect("on the rig");
        let parent = rig.parent(finger).expect("a parent");
        let turned = last.world(&rig, parent).inverse() * last.world(&rig, finger);
        assert!(
            apart(turned, Quat::from_rotation_x(0.7)) < 1e-3,
            "{turned:?}"
        );
        // The fingers the take does not have curl as a resting hand.
        let other = rig.find("middle_02_r").expect("on the rig");
        assert!(apart(last.rotations[other], Quat::IDENTITY) > 0.1);
    }

    #[test]
    fn a_clip_on_its_own_skeleton_plays_bone_for_bone() {
        // A tail of three bones under a root, its bind turned, played by name: the cooked
        // skeleton's rotations are the source's own, and the root's rise reaches it.
        let turn = Quat::from_rotation_x(0.3);
        let bones: Vec<CookedBone> = [("body", None), ("tail_a", Some(0)), ("tail_b", Some(1))]
            .iter()
            .map(|&(name, parent)| CookedBone {
                name: name.into(),
                parent,
                translation: if parent.is_some() {
                    [0.0, 0.0, -0.4]
                } else {
                    [0.0, 0.8, 0.0]
                },
                rotation: turn.to_array(),
                relaxed: [0.0, 0.0, 0.0, 1.0],
                relaxed_offset: [0.0; 3],
                role: None,
                twist: None,
            })
            .collect();
        let frames = 4;
        let mut local_rotations = Vec::new();
        let mut root_translations = Vec::new();
        for f in 0..frames {
            let wag = Quat::from_rotation_y(0.2 * f as f32);
            local_rotations.extend([turn, turn * wag, turn * wag]);
            root_translations.push(Vec3::new(0.0, 0.8 + 0.01 * f as f32, 0.0));
        }
        let rest_world = [turn, turn * turn, turn * turn * turn];
        let mut rest_positions = vec![Vec3::new(0.0, 0.8, 0.0)];
        rest_positions.push(rest_positions[0] + rest_world[0] * Vec3::new(0.0, 0.0, -0.4));
        rest_positions.push(rest_positions[1] + rest_world[1] * Vec3::new(0.0, 0.0, -0.4));
        let source = GenericMotionClip {
            name: "wag".into(),
            fps: 30.0,
            frame_count: frames,
            bone_names: vec!["body".into(), "tail_a".into(), "tail_b".into()],
            bone_parents: vec![None, Some(0), Some(1)],
            rest_positions,
            rest_rotations: vec![turn; 3],
            local_rotations,
            motion_bone: 0,
            root_translations,
            foot_contacts: None,
            shapes: Vec::new(),
        };
        let clip = onto_skeleton(&source, &bones, false).expect("plays");
        assert_eq!(clip.frames().len(), frames);
        let last = &clip.frames()[frames - 1];
        assert!(apart(last.rotations[0], Quat::IDENTITY) < 1e-5);
        assert!(apart(last.rotations[1], Quat::from_rotation_y(0.6)) < 1e-5);
        assert!(
            last.pelvis_offset
                .abs_diff_eq(Vec3::new(0.0, 0.03, 0.0), 1e-5)
        );
    }
}
