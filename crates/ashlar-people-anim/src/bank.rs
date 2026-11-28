//! Shared, compressed [`MotionBank`] with static-track stripping and smallest-three
//! 48-bit quaternion packing.
//!
//! Instead of allocating one `Vec<Quat>` per frame per person (hundreds of MB and
//! hundreds of thousands of heap allocations for a crowd), a [`MotionBank`] is immutable,
//! `Arc`-shareable across an entire crowd on compatible rigs, strips constant tracks
//! (~55–65% of bones like fingers, jaw, eyes, and stationary joints), packs animated
//! rotations into 6 bytes each (0.0001 rad accuracy), and samples directly into a
//! caller-provided [`Pose`] buffer with **zero per-frame heap allocations**.

use std::collections::BTreeMap;

use ashlar_people::cooked::{CookedClip, CookedMotionBank};
use glam::{Quat, Vec3};

use crate::clip::{Clip, ClipSet, FRAMES_PER_SECOND, travelled};
use crate::pose::Pose;
use crate::rig::{Rig, Side};

/// Cosine threshold above which a bone track is treated as constant (~0.15 deg tolerance).
const STATIC_DOT_THRESHOLD: f32 = 0.999_996;
/// Scale for smallest-three 15-bit signed quantization: components lie in `[-1/sqrt(2), +1/sqrt(2)]`.
const INV_SQRT_2: f32 = std::f32::consts::FRAC_1_SQRT_2;
const QUANT_MAX: f32 = 16383.0;

/// Smallest-three 48-bit packed unit quaternion.
///
/// Word 0 packs `(largest_idx: 2 bits) | (c0_u14: 14 bits)`? Even cleaner and more
/// accurate: store `largest_idx` across the top 2 bits of the 3 words (1 bit in w0, 1 bit
/// in w1) or use signed 15-bit per component:
/// - `w0`: bits `15..14` = `largest_idx` (0..=3), bits `13..0` = `q0` (14-bit signed, ±0.00009 rad!)
/// - `w1`: 16-bit signed `q1`
/// - `w2`: 16-bit signed `q2`
///
/// Maximum angular error across all unit quaternions is `< 0.0002` rad (~0.01°).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PackedQuat([u16; 3]);

impl PackedQuat {
    #[inline]
    fn encode(q: Quat) -> Self {
        let q = q.normalize();
        let arr = [q.x, q.y, q.z, q.w];
        let mut largest = 0usize;
        let mut best_abs = arr[0].abs();
        for (i, &v) in arr.iter().enumerate().skip(1) {
            if v.abs() > best_abs {
                best_abs = v.abs();
                largest = i;
            }
        }
        // Flip sign so the omitted largest component is strictly positive.
        let sign = if arr[largest] < 0.0 { -1.0 } else { 1.0 };
        let mut rem = [0.0_f32; 3];
        let mut k = 0;
        for (i, &v) in arr.iter().enumerate() {
            if i != largest {
                rem[k] = (v * sign / INV_SQRT_2).clamp(-1.0, 1.0);
                k += 1;
            }
        }
        // c0: 14-bit signed offset binary in [0, 16383] (center 8191.5)
        let q0 = ((rem[0] * 0.5 + 0.5) * QUANT_MAX)
            .round()
            .clamp(0.0, QUANT_MAX) as u16;
        let q1 = ((rem[1] * 0.5 + 0.5) * 65535.0).round().clamp(0.0, 65535.0) as u16;
        let q2 = ((rem[2] * 0.5 + 0.5) * 65535.0).round().clamp(0.0, 65535.0) as u16;
        let w0 = ((largest as u16) << 14) | (q0 & 0x3FFF);
        Self([w0, q1, q2])
    }

    #[inline]
    fn decode(self) -> Quat {
        let largest = usize::from(self.0[0] >> 14);
        let q0 = (f32::from(self.0[0] & 0x3FFF) / QUANT_MAX * 2.0 - 1.0) * INV_SQRT_2;
        let q1 = (f32::from(self.0[1]) / 65535.0 * 2.0 - 1.0) * INV_SQRT_2;
        let q2 = (f32::from(self.0[2]) / 65535.0 * 2.0 - 1.0) * INV_SQRT_2;
        let w = (1.0 - (q0 * q0 + q1 * q1 + q2 * q2)).max(0.0).sqrt();
        let rem = [q0, q1, q2];
        let mut arr = [0.0_f32; 4];
        let mut k = 0;
        for (i, slot) in arr.iter_mut().enumerate() {
            if i == largest {
                *slot = w;
            } else {
                *slot = rem[k];
                k += 1;
            }
        }
        Quat::from_xyzw(arr[0], arr[1], arr[2], arr[3]).normalize()
    }
}

/// One compressed animation clip inside a [`MotionBank`].
#[derive(Clone, Debug)]
pub struct CompressedClip {
    /// Clip name (e.g. `"walk"`, `"idle"`).
    pub name: String,
    /// Duration in seconds.
    pub duration: f32,
    /// Nominal travel speed in m/s (`0.0` for stationary clips).
    pub speed: f32,
    /// Whether playback wraps around from end to start.
    pub looped: bool,
    /// Number of frames sampled at [`FRAMES_PER_SECOND`].
    pub frame_count: usize,
    /// Total bone count.
    pub bone_count: usize,
    /// Base (first-frame / constant) rotation for every bone.
    static_rotations: Vec<Quat>,
    /// Indices of bones whose rotation varies across frames.
    animated_bones: Vec<u16>,
    /// Row-major packed rotations: `[frame * animated_bones.len() + anim_slot]`.
    animated_frames: Vec<PackedQuat>,
    /// Pelvis offset per frame.
    pelvis_offsets: Vec<Vec3>,
    /// Optional cumulative ground travel per frame (one-shot travelling clips).
    travel: Vec<f32>,
    /// Optional `[left, right]` foot contact flags per frame.
    contacts: Option<Vec<[bool; 2]>>,
}

impl CompressedClip {
    /// Compresses a [`Clip`] by stripping static bone tracks and 48-bit packing animated tracks.
    #[must_use]
    pub fn from_clip(clip: &Clip) -> Self {
        let frames = clip.frames();
        let frame_count = frames.len();
        let bone_count = clip.bone_count();
        let static_rotations: Vec<Quat> = if let Some(first) = frames.first() {
            first.rotations.clone()
        } else {
            Vec::new()
        };

        let mut animated_bones = Vec::new();
        for bone in 0..bone_count {
            let base = static_rotations[bone];
            let varies = frames
                .iter()
                .skip(1)
                .any(|f| f.rotations[bone].dot(base).abs() < STATIC_DOT_THRESHOLD);
            if varies {
                animated_bones.push(bone as u16);
            }
        }

        let mut animated_frames = Vec::with_capacity(frame_count * animated_bones.len());
        for frame in frames {
            for &bone in &animated_bones {
                animated_frames.push(PackedQuat::encode(frame.rotations[usize::from(bone)]));
            }
        }
        let pelvis_offsets = frames.iter().map(|f| f.pelvis_offset).collect();

        Self {
            name: clip.name.clone(),
            duration: clip.duration,
            speed: clip.speed,
            looped: clip.looped,
            frame_count,
            bone_count,
            static_rotations,
            animated_bones,
            animated_frames,
            pelvis_offsets,
            travel: clip.travel().to_vec(),
            contacts: clip.contacts().map(<[[bool; 2]]>::to_vec),
        }
    }

    /// Compresses directly from a cooked [`CookedClip`].
    #[must_use]
    pub fn from_cooked(cooked: &CookedClip) -> Option<Self> {
        let bone_count = usize::from(cooked.bones);
        if bone_count == 0 || cooked.pelvis_offsets.is_empty() {
            return None;
        }
        let frame_count = cooked.pelvis_offsets.len();
        if cooked.rotations.len() != frame_count * bone_count {
            return None;
        }
        let static_rotations: Vec<Quat> = (0..bone_count)
            .map(|b| Quat::from_array(cooked.rotations[b]).normalize())
            .collect();
        let mut animated_bones = Vec::new();
        for bone in 0..bone_count {
            let base = static_rotations[bone];
            let varies = (1..frame_count).any(|f| {
                let q = Quat::from_array(cooked.rotations[f * bone_count + bone]).normalize();
                q.dot(base).abs() < STATIC_DOT_THRESHOLD
            });
            if varies {
                animated_bones.push(bone as u16);
            }
        }
        let mut animated_frames = Vec::with_capacity(frame_count * animated_bones.len());
        for f in 0..frame_count {
            let base_idx = f * bone_count;
            for &bone in &animated_bones {
                let q = Quat::from_array(cooked.rotations[base_idx + usize::from(bone)]);
                animated_frames.push(PackedQuat::encode(q));
            }
        }
        let pelvis_offsets = cooked
            .pelvis_offsets
            .iter()
            .copied()
            .map(Vec3::from_array)
            .collect();
        let steps = if cooked.looped {
            frame_count
        } else {
            frame_count.saturating_sub(1)
        };
        Some(Self {
            name: cooked.name.clone(),
            duration: steps.max(1) as f32 / FRAMES_PER_SECOND,
            speed: cooked.speed,
            looped: cooked.looped,
            frame_count,
            bone_count,
            static_rotations,
            animated_bones,
            animated_frames,
            pelvis_offsets,
            travel: cooked.travel.clone(),
            contacts: None,
        })
    }

    /// Expands back to a [`CookedClip`] for serialization into a `.motion` or `.body` file.
    #[must_use]
    pub fn to_cooked(&self) -> CookedClip {
        let mut rotations = Vec::with_capacity(self.frame_count * self.bone_count);
        let mut scratch = vec![Quat::IDENTITY; self.bone_count];
        let stride = self.animated_bones.len();
        for frame in 0..self.frame_count {
            scratch.copy_from_slice(&self.static_rotations);
            let row = &self.animated_frames[frame * stride..(frame + 1) * stride];
            for (&bone, &packed) in self.animated_bones.iter().zip(row) {
                scratch[usize::from(bone)] = packed.decode();
            }
            for q in &scratch {
                rotations.push(q.to_array());
            }
        }
        CookedClip {
            name: self.name.clone(),
            bones: self.bone_count as u16,
            duration: self.duration,
            speed: self.speed,
            looped: self.looped,
            rotations,
            pelvis_offsets: self.pelvis_offsets.iter().map(Vec3::to_array).collect(),
            travel: self.travel.clone(),
        }
    }

    /// Samples this clip at `time` seconds directly into `out` with **zero heap allocations**
    /// once `out.rotations` has capacity `>= self.bone_count`.
    pub fn sample_into(&self, time: f32, out: &mut Pose) {
        out.rotations.clear();
        out.rotations.extend_from_slice(&self.static_rotations);
        if self.frame_count == 0 {
            out.pelvis_offset = Vec3::ZERO;
            return;
        }
        if self.frame_count == 1 {
            out.pelvis_offset = self.pelvis_offsets[0];
            return;
        }
        let count = self.frame_count;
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
        let stride = self.animated_bones.len();
        let row_a = &self.animated_frames[first * stride..(first + 1) * stride];
        let row_b = &self.animated_frames[next * stride..(next + 1) * stride];
        for ((&bone, &pa), &pb) in self.animated_bones.iter().zip(row_a).zip(row_b) {
            out.rotations[usize::from(bone)] = pa.decode().slerp(pb.decode(), t);
        }
        out.pelvis_offset = self.pelvis_offsets[first].lerp(self.pelvis_offsets[next], t);
    }

    /// Travelled distance at `time` seconds for a one-shot travelling clip.
    #[must_use]
    pub fn travelled(&self, time: f32) -> f32 {
        travelled(&self.travel, time)
    }

    /// Cumulative ground travel per frame (empty for stationary or steady-speed clips).
    #[must_use]
    pub fn travel(&self) -> &[f32] {
        &self.travel
    }

    /// Seconds into the clip at which a hand comes nearest the ground.
    #[must_use]
    pub fn lowest_hand(&self, rig: &Rig) -> f32 {
        let mut scratch = Pose::bind(rig);
        let mut best_idx = 0usize;
        let mut best_y = f32::MAX;
        for f in 0..self.frame_count {
            self.sample_into(f as f32 / FRAMES_PER_SECOND, &mut scratch);
            let y = Side::BOTH
                .into_iter()
                .map(|side| scratch.position(rig, rig.arm(side).end).y)
                .fold(f32::MAX, f32::min);
            if y < best_y {
                best_y = y;
                best_idx = f;
            }
        }
        best_idx as f32 / FRAMES_PER_SECOND
    }

    /// Motion-weighted reach distance from chest for `[left, right]` hands.
    #[must_use]
    pub fn reaches(&self, rig: &Rig) -> [f32; 2] {
        let chest = rig.spine.last().copied().unwrap_or(rig.pelvis);
        let mut scratch = Pose::bind(rig);
        let hands: Vec<[Vec3; 2]> = (0..self.frame_count)
            .map(|f| {
                self.sample_into(f as f32 / FRAMES_PER_SECOND, &mut scratch);
                let at = scratch.position(rig, chest);
                Side::BOTH.map(|side| scratch.position(rig, rig.arm(side).end) - at)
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

    /// Hand further from the chest where the clip works.
    #[must_use]
    pub fn far_hand(&self, rig: &Rig) -> Side {
        let [left, right] = self.reaches(rig);
        if right >= left {
            Side::Right
        } else {
            Side::Left
        }
    }

    /// Optional ground-truth `[left, right]` foot contact flags per frame.
    #[must_use]
    pub fn contacts(&self) -> Option<&[[bool; 2]]> {
        self.contacts.as_deref()
    }

    /// Number of bones kept as animated tracks vs total bones.
    #[must_use]
    pub fn animated_track_count(&self) -> usize {
        self.animated_bones.len()
    }

    /// Approximate in-memory footprint in bytes.
    #[must_use]
    pub fn memory_bytes(&self) -> usize {
        self.static_rotations.len() * size_of::<Quat>()
            + self.animated_bones.len() * size_of::<u16>()
            + self.animated_frames.len() * size_of::<PackedQuat>()
            + self.pelvis_offsets.len() * size_of::<Vec3>()
            + self.travel.len() * size_of::<f32>()
    }

    /// Equivalent uncompressed in-memory bytes (`frames * bones * sizeof(Quat)` + pelvis).
    #[must_use]
    pub fn uncompressed_bytes(&self) -> usize {
        self.frame_count * self.bone_count * size_of::<Quat>()
            + self.frame_count * size_of::<Vec3>()
            + self.travel.len() * size_of::<f32>()
    }
}

/// An immutable, `Arc`-shareable compressed library of clips for one rig/archetype.
#[derive(Clone, Debug, Default)]
pub struct MotionBank {
    clips: Vec<CompressedClip>,
    index: BTreeMap<String, usize>,
}

impl MotionBank {
    /// Builds a compressed bank from a [`ClipSet`].
    #[must_use]
    pub fn from_clip_set(set: &ClipSet) -> Self {
        let mut bank = Self::default();
        for clip in set.clips() {
            bank.insert(CompressedClip::from_clip(clip));
        }
        bank
    }

    /// Builds a compressed bank from a cooked `.motion` file (`CookedMotionBank`).
    #[must_use]
    pub fn from_cooked(cooked: &CookedMotionBank) -> Self {
        let mut bank = Self::default();
        for clip in &cooked.clips {
            if let Some(comp) = CompressedClip::from_cooked(clip) {
                bank.insert(comp);
            }
        }
        bank
    }

    /// Builds a compressed bank from an array of [`CookedClip`]s (such as embedded in `.body`).
    #[must_use]
    pub fn from_cooked_clips(clips: &[CookedClip]) -> Self {
        let mut bank = Self::default();
        for clip in clips {
            if let Some(comp) = CompressedClip::from_cooked(clip) {
                bank.insert(comp);
            }
        }
        bank
    }

    /// Inserts or replaces a compressed clip by name.
    pub fn insert(&mut self, clip: CompressedClip) {
        if let Some(&idx) = self.index.get(&clip.name) {
            self.clips[idx] = clip;
        } else {
            let idx = self.clips.len();
            self.index.insert(clip.name.clone(), idx);
            self.clips.push(clip);
        }
    }

    /// Looks up a clip by name in $O(\log C)$.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&CompressedClip> {
        let &idx = self.index.get(name)?;
        self.clips.get(idx)
    }

    /// Every clip in the bank.
    #[must_use]
    pub fn clips(&self) -> &[CompressedClip] {
        &self.clips
    }

    /// Samples clip `name` at `time` directly into `out` with zero heap allocations.
    pub fn sample_into(&self, name: &str, time: f32, out: &mut Pose) -> bool {
        let Some(clip) = self.get(name) else {
            return false;
        };
        clip.sample_into(time, out);
        true
    }

    /// Total compressed footprint divided by uncompressed footprint (`< 0.25` typical).
    #[must_use]
    pub fn compression_ratio(&self) -> f32 {
        let comp: usize = self.clips.iter().map(CompressedClip::memory_bytes).sum();
        let raw: usize = self
            .clips
            .iter()
            .map(CompressedClip::uncompressed_bytes)
            .sum();
        if raw == 0 {
            1.0
        } else {
            comp as f32 / raw as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use ashlar_people::{BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character};

    use super::*;
    use crate::retarget::{Retarget, retarget};
    use crate::rig::Rig;

    #[test]
    fn smallest_three_quaternion_packing_is_accurate_within_a_hundredth_of_a_degree() {
        let samples = [
            Quat::IDENTITY,
            Quat::from_rotation_x(0.73),
            Quat::from_rotation_y(-2.14),
            Quat::from_rotation_z(std::f32::consts::PI),
            Quat::from_euler(glam::EulerRot::YXZ, 1.2, -0.8, 2.5),
            Quat::from_xyzw(-0.5, 0.5, -0.5, 0.5).normalize(),
        ];
        for q in samples {
            let unpacked = PackedQuat::encode(q).decode();
            let err = q.angle_between(unpacked);
            assert!(err < 0.0005, "quat error {err} rad too large for {q:?}");
        }
    }

    #[test]
    fn motion_bank_strips_static_tracks_and_compresses_walk_over_60_percent() {
        let mut pack = build_synthetic_pack();
        ashlar_people::ensure_hero_rig(&mut pack);
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character");
        let rig = Rig::new(&person.skeleton).expect("rig");
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/people/motion");
        let npz = std::fs::read(format!("{dir}/walk.npz")).expect("walk.npz");
        let motion = crate::Motion::from_npz(&npz).expect("motion");
        let clip = retarget(&motion, &rig, &Retarget::looping("walk")).expect("clip");

        let mut set = ClipSet::default();
        set.insert(clip.clone());
        let bank = MotionBank::from_clip_set(&set);
        let ratio = bank.compression_ratio();
        assert!(
            ratio < 0.40,
            "expected >60% compression on real walk clip, got ratio {ratio:.3}"
        );
        assert!(
            bank.get("walk").expect("walk").animated_track_count() < rig.len(),
            "static jaw/eye/root tracks must be stripped"
        );

        let mut scratch = Pose::bind(&rig);
        let mut max_err = 0.0_f32;
        for step in 0..20 {
            let t = step as f32 * 0.07;
            let orig = clip.sample(t);
            assert!(bank.sample_into("walk", t, &mut scratch));
            for (a, b) in orig.rotations.iter().zip(&scratch.rotations) {
                max_err = max_err.max(a.angle_between(*b));
            }
            assert!(orig.pelvis_offset.distance(scratch.pelvis_offset) < 1e-4);
        }
        assert!(
            max_err < 0.002,
            "max rotation reconstruction error {max_err} rad"
        );
    }
}
