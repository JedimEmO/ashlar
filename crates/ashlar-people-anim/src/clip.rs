//! Clips: poses at even intervals, for one skeleton.

use glam::Vec3;

use crate::pose::Pose;
use crate::rig::{Rig, Side};

/// Poses stored for each second of a clip.
pub const FRAMES_PER_SECOND: f32 = 30.0;

/// One shape's weights over a clip: how far a morph target of that name is in at each
/// pose, a face's smile or blink. The meshes name their shapes, and a mesh with none of
/// the name is left as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeTrack {
    /// The shape's name, as the meshes name it: `mouthSmileLeft`.
    pub name: String,
    /// Its weight at each pose.
    pub weights: Vec<f32>,
}

impl ShapeTrack {
    /// The weight `time` seconds into a clip of [`FRAMES_PER_SECOND`], between the poses
    /// either side: round a loop, held at the ends of a clip played once.
    #[must_use]
    pub fn at(&self, time: f32, looped: bool) -> f32 {
        let count = self.weights.len();
        if count < 2 {
            return self.weights.first().copied().unwrap_or(0.0);
        }
        let at = if looped {
            (time * FRAMES_PER_SECOND).rem_euclid(count as f32)
        } else {
            (time * FRAMES_PER_SECOND).clamp(0.0, (count - 1) as f32)
        };
        let first = (at.floor() as usize).min(count - 1);
        let next = if looped {
            (first + 1) % count
        } else {
            (first + 1).min(count - 1)
        };
        self.weights[first] + (self.weights[next] - self.weights[first]) * at.fract()
    }
}

/// An animation for one skeleton: poses at even intervals.
#[derive(Clone, Debug)]
pub struct Clip {
    /// What the clip is called, such as `walk`.
    pub name: String,
    /// Length in seconds. For a looping clip, the length of one cycle.
    pub duration: f32,
    /// Speed in metres a second at which the body must travel for its feet not to slide.
    /// Zero for a clip that stays in place.
    pub speed: f32,
    /// Whether the last pose leads back into the first.
    pub looped: bool,
    frames: Vec<Pose>,
    travel: Vec<f32>,
    /// The feet the take reported down at each pose, `[left, right]`.
    contacts: Option<Vec<[bool; 2]>>,
    /// The shapes it moves, each with a weight a pose.
    shapes: Vec<ShapeTrack>,
}

impl Clip {
    /// Builds a clip from its poses, which are [`FRAMES_PER_SECOND`] apart.
    ///
    /// Returns `None` for no poses at all.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        frames: Vec<Pose>,
        speed: f32,
        looped: bool,
    ) -> Option<Self> {
        if frames.is_empty() {
            return None;
        }
        // A loop's last pose is one step short of its first; a one-shot ends on its last.
        let steps = if looped {
            frames.len()
        } else {
            frames.len() - 1
        };
        Some(Self {
            name: name.into(),
            duration: steps.max(1) as f32 / FRAMES_PER_SECOND,
            speed,
            looped,
            frames,
            travel: Vec::new(),
            contacts: None,
            shapes: Vec::new(),
        })
    }

    /// The clip with the shapes it moves, a face's smile or blink, each with a weight a
    /// pose; a track without one weight a pose is left out.
    #[must_use]
    pub fn with_shapes(mut self, shapes: Vec<ShapeTrack>) -> Self {
        let poses = self.frames.len();
        self.shapes = shapes
            .into_iter()
            .filter(|track| track.weights.len() == poses)
            .collect();
        self
    }

    /// The shapes it moves, each with a weight a pose; none for a clip that moves bones
    /// alone.
    #[must_use]
    pub fn shapes(&self) -> &[ShapeTrack] {
        &self.shapes
    }

    /// The clip with `travel`, how far along the ground it has gone at each of its poses:
    /// see [`Clip::travel`].
    #[must_use]
    pub fn with_travel(mut self, travel: Vec<f32>) -> Self {
        self.travel = travel;
        self
    }

    /// The clip with the feet its take reported down at each pose, `[left, right]`; ignored
    /// unless there is one pair a pose. [`Contacts`](crate::Contacts) fuses them with what
    /// the poses themselves show.
    #[must_use]
    pub fn with_contacts(mut self, contacts: Vec<[bool; 2]>) -> Self {
        if contacts.len() == self.frames.len() {
            self.contacts = Some(contacts);
        }
        self
    }

    /// The feet its take reported down at each pose, `[left, right]`, when it reported them.
    #[must_use]
    pub fn contacts(&self) -> Option<&[[bool; 2]]> {
        self.contacts.as_deref()
    }

    /// For a clip played once that travels, how far along the ground its body has gone at
    /// each pose, metres from the first, straight ahead: its path, taken out of its poses
    /// so the body can be moved along it and the feet agree with the ground however fast
    /// it goes. Empty for a clip that stays where it is, or that travels at a steady
    /// [`speed`](Clip::speed).
    #[must_use]
    pub fn travel(&self) -> &[f32] {
        &self.travel
    }

    /// How far along the ground its body has gone `time` seconds in, by [`Clip::travel`];
    /// nought for a clip with none.
    #[must_use]
    pub fn travelled(&self, time: f32) -> f32 {
        travelled(&self.travel, time)
    }

    /// The stored poses.
    #[must_use]
    pub fn frames(&self) -> &[Pose] {
        &self.frames
    }

    /// Number of bones per frame.
    #[must_use]
    pub fn bone_count(&self) -> usize {
        self.frames.first().map_or(0, |f| f.rotations.len())
    }

    /// Seconds into the clip at which a hand comes nearest the ground: where a clip of
    /// picking a thing up takes hold of it, and one of putting it down lets it go.
    #[must_use]
    pub fn lowest_hand(&self, rig: &Rig) -> f32 {
        lowest_hand_over(rig, self.frames.len(), |frame, out| {
            out.copy_from(&self.frames[frame]);
        })
    }

    /// How far each hand is from the chest over the clip, left then right, each pose
    /// weighted by how fast the hands move there against the chest: where the clip works,
    /// not where it rests between strokes.
    #[must_use]
    pub fn reaches(&self, rig: &Rig) -> [f32; 2] {
        reaches_over(rig, self.frames.len(), self.looped, |frame, out| {
            out.copy_from(&self.frames[frame]);
        })
    }

    /// The hand further from the chest where the clip works, as [`Clip::reaches`] says:
    /// past it lies the head of a tool held in both, the far end of a rake on the ground or
    /// of an axe swung. One clip has one, so the tool does not turn end for end mid-stroke.
    #[must_use]
    pub fn far_hand(&self, rig: &Rig) -> Side {
        far_hand_of(self.reaches(rig))
    }

    /// The pose at `time` seconds. A looping clip wraps round; a one-shot holds its ends.
    #[must_use]
    pub fn sample(&self, time: f32) -> Pose {
        let mut out = Pose {
            rotations: Vec::with_capacity(self.bone_count()),
            pelvis_offset: Vec3::ZERO,
        };
        self.sample_into(time, &mut out);
        out
    }

    /// Samples the pose at `time` seconds into `out` without allocating when `out` has capacity.
    pub fn sample_into(&self, time: f32, out: &mut Pose) {
        let count = self.frames.len();
        if count == 1 {
            out.copy_from(&self.frames[0]);
            return;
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
        self.frames[first].blend_into(&self.frames[next], at.fract(), out);
    }
}

/// How far along the ground a path sampled `FRAMES_PER_SECOND` times a second has gone
/// `time` seconds in, held at its ends; nought for no path.
#[must_use]
pub fn travelled(path: &[f32], time: f32) -> f32 {
    let Some(&last) = path.last() else {
        return 0.0;
    };
    let at = (time * FRAMES_PER_SECOND).clamp(0.0, (path.len() - 1) as f32);
    let lower = at.floor() as usize;
    let upper = (lower + 1).min(path.len() - 1);
    if lower >= path.len() {
        return last;
    }
    path[lower] + (path[upper] - path[lower]) * at.fract()
}

/// Seconds into `count` poses, which `pose_at` fills in turn, at which a hand comes
/// nearest the ground.
pub(crate) fn lowest_hand_over(
    rig: &Rig,
    count: usize,
    mut pose_at: impl FnMut(usize, &mut Pose),
) -> f32 {
    let mut pose = Pose::bind(rig);
    let mut lowest = (0, f32::MAX);
    for frame in 0..count {
        pose_at(frame, &mut pose);
        let low = Side::BOTH
            .into_iter()
            .map(|side| pose.position(rig, rig.arm(side).end).y)
            .fold(f32::MAX, f32::min);
        if low < lowest.1 {
            lowest = (frame, low);
        }
    }
    lowest.0 as f32 / FRAMES_PER_SECOND
}

/// How far each hand is from the chest over `count` poses, which `pose_at` fills in turn,
/// left then right, each pose weighted by how fast the hands move there against the chest.
pub(crate) fn reaches_over(
    rig: &Rig,
    count: usize,
    looped: bool,
    mut pose_at: impl FnMut(usize, &mut Pose),
) -> [f32; 2] {
    let chest = rig.spine.last().copied().unwrap_or(rig.pelvis);
    let mut pose = Pose::bind(rig);
    let hands: Vec<[Vec3; 2]> = (0..count)
        .map(|frame| {
            pose_at(frame, &mut pose);
            let at = pose.position(rig, chest);
            Side::BOTH.map(|side| pose.position(rig, rig.arm(side).end) - at)
        })
        .collect();
    let mut sums = [0.0_f32; 2];
    let mut weights = 0.0_f32;
    for index in 0..count {
        let next = if looped {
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
        // A clip that never moves its hands: each pose alike.
        let all = count.max(1) as f32;
        return [0, 1].map(|side| hands.iter().map(|hand| hand[side].length()).sum::<f32>() / all);
    }
    sums.map(|sum| sum / weights)
}

/// The hand of `[left, right]` reaches that is further, the right on a tie.
pub(crate) fn far_hand_of([left, right]: [f32; 2]) -> Side {
    if right >= left {
        Side::Right
    } else {
        Side::Left
    }
}

/// One person's clips, by name.
#[derive(Clone, Debug, Default)]
pub struct ClipSet {
    clips: Vec<Clip>,
}

impl ClipSet {
    /// Adds a clip, replacing one of the same name.
    pub fn insert(&mut self, clip: Clip) {
        self.clips.retain(|held| held.name != clip.name);
        self.clips.push(clip);
    }

    /// The clip of this name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Clip> {
        self.clips.iter().find(|clip| clip.name == name)
    }

    /// Every clip, in the order they were added.
    #[must_use]
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }
}

#[cfg(test)]
mod tests {
    use glam::{Quat, Vec3};

    use super::*;

    fn pose(height: f32) -> Pose {
        Pose {
            rotations: vec![Quat::IDENTITY],
            pelvis_offset: Vec3::new(0.0, height, 0.0),
        }
    }

    #[test]
    fn a_loop_wraps_and_a_one_shot_holds_its_end() {
        let frames = vec![pose(0.0), pose(1.0), pose(2.0)];
        let looped = Clip::new("loop", frames.clone(), 0.0, true).expect("frames");
        assert!((looped.duration - 0.1).abs() < 1e-6);
        // Half a frame past the last pose is halfway back to the first.
        let wrapped = looped.sample(2.5 / FRAMES_PER_SECOND);
        assert!((wrapped.pelvis_offset.y - 1.0).abs() < 1e-5);

        let once = Clip::new("once", frames, 0.0, false).expect("frames");
        assert!((once.duration - 2.0 / FRAMES_PER_SECOND).abs() < 1e-6);
        assert!((once.sample(10.0).pelvis_offset.y - 2.0).abs() < 1e-6);
        assert!((once.sample(-1.0).pelvis_offset.y).abs() < 1e-6);
    }

    #[test]
    fn a_set_holds_one_clip_of_a_name() {
        let mut set = ClipSet::default();
        set.insert(Clip::new("walk", vec![pose(0.0)], 1.0, true).expect("frames"));
        set.insert(Clip::new("walk", vec![pose(0.0)], 1.4, true).expect("frames"));
        assert_eq!(set.clips().len(), 1);
        assert!((set.get("walk").expect("walk").speed - 1.4).abs() < 1e-6);
        assert!(set.get("run").is_none());
    }
}
