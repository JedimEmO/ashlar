//! Clips: poses at even intervals, for one skeleton, with zero-allocation sampling.

use glam::Vec3;

use crate::pose::Pose;
use crate::rig::{Rig, Side};

/// Poses stored for each second of a clip.
pub const FRAMES_PER_SECOND: f32 = 30.0;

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
    /// Optional ground-truth `[left, right]` foot contact flags per frame.
    contacts: Option<Vec<[bool; 2]>>,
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
        })
    }

    /// The clip with `travel`, how far along the ground it has gone at each of its poses:
    /// see [`Clip::travel`].
    #[must_use]
    pub fn with_travel(mut self, travel: Vec<f32>) -> Self {
        self.travel = travel;
        self
    }

    /// Attaches model-reported `[left, right]` foot contact flags per frame.
    #[must_use]
    pub fn with_contacts(mut self, contacts: Vec<[bool; 2]>) -> Self {
        if contacts.len() == self.frames.len() {
            self.contacts = Some(contacts);
        }
        self
    }

    /// Optional ground-truth `[left, right]` foot contact flags per frame.
    #[must_use]
    pub fn contacts(&self) -> Option<&[[bool; 2]]> {
        self.contacts.as_deref()
    }

    /// For a clip played once that travels, how far along the ground its body has gone at
    /// each pose, metres from the first, straight ahead. Empty for a clip that stays where
    /// it is, or that travels at a steady [`speed`](Clip::speed).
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
        let low = |pose: &Pose| {
            Side::BOTH
                .into_iter()
                .map(|side| pose.position(rig, rig.arm(side).end).y)
                .fold(f32::MAX, f32::min)
        };
        let lowest = self
            .frames
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| low(a).total_cmp(&low(b)))
            .map_or(0, |(index, _)| index);
        lowest as f32 / FRAMES_PER_SECOND
    }

    /// How far each hand is from the chest over the clip, left then right, each pose
    /// weighted by how fast the hands move there against the chest.
    #[must_use]
    pub fn reaches(&self, rig: &Rig) -> [f32; 2] {
        let chest = rig.spine.last().copied().unwrap_or(rig.pelvis);
        let hands: Vec<[Vec3; 2]> = self
            .frames
            .iter()
            .map(|pose| {
                let at = pose.position(rig, chest);
                Side::BOTH.map(|side| pose.position(rig, rig.arm(side).end) - at)
            })
            .collect();
        let count = hands.len();
        let mut sums = [0.0_f32; 2];
        let mut weights = 0.0_f32;
        for index in 0..count {
            let next = if self.looped {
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
            let all = count.max(1) as f32;
            return [0, 1]
                .map(|side| hands.iter().map(|hand| hand[side].length()).sum::<f32>() / all);
        }
        sums.map(|sum| sum / weights)
    }

    /// The hand further from the chest where the clip works.
    #[must_use]
    pub fn far_hand(&self, rig: &Rig) -> Side {
        let [left, right] = self.reaches(rig);
        if right >= left {
            Side::Right
        } else {
            Side::Left
        }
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
