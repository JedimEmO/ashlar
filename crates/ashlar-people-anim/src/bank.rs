//! A shared, compressed [`MotionBank`]: clips held as 48-bit rotations, with each bone that
//! does not move stored once.
//!
//! A [`Clip`] holds a full rotation for every bone of every pose. A bank holds a clip as
//! [`PackedQuat`] codes, the same codes a cooked `.body` file stores, so a clip read
//! from a file and one compressed from a live [`ClipSet`] hold the same values. A bone
//! whose every pose packs to the same code is stored once: it moves less than the codec
//! can show, about `1e-4` rad (0.006°) at most. A bank is immutable, so one `Arc` serves a
//! crowd, and [`CompressedClip::sample_into`] fills a caller's [`Pose`] without allocating.

use std::collections::BTreeMap;

#[cfg(test)]
use ashlar_people::cooked::CookedShapeTrack;
use ashlar_people::cooked::{CookedClip, PackedQuat};
use glam::{Quat, Vec3};

use crate::clip::{
    Clip, ClipSet, FRAMES_PER_SECOND, ShapeTrack, far_hand_of, lowest_hand_over, reaches_over,
    travelled,
};
use crate::pose::Pose;
use crate::rig::{Rig, Side};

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
    /// Each bone's rotation where it does not move, and its first frame's where it does,
    /// decoded from its code.
    static_rotations: Vec<Quat>,
    /// Bones whose rotation varies across frames.
    animated_bones: Vec<u16>,
    /// Their codes, frame by frame: `[frame * animated_bones.len() + slot]`.
    animated_frames: Vec<PackedQuat>,
    /// Pelvis offset per frame.
    pelvis_offsets: Vec<Vec3>,
    /// Cumulative ground travel per frame, for a one-shot that travels; empty otherwise.
    travel: Vec<f32>,
    /// The take's `[left, right]` foot contacts per frame, when it reported them.
    contacts: Option<Vec<[bool; 2]>>,
    /// The shapes it moves, each with a weight a frame.
    shapes: Vec<ShapeTrack>,
}

/// What a clip is, for [`CompressedClip::pack`], whatever holds it.
struct Source<'a> {
    name: &'a str,
    duration: f32,
    speed: f32,
    looped: bool,
    frames: usize,
    bones: usize,
    travel: &'a [f32],
    contacts: Option<&'a [[bool; 2]]>,
    shapes: Vec<ShapeTrack>,
}

impl CompressedClip {
    /// Packs a clip whose bone `bone` in frame `frame` turns by `rotation(frame, bone)`.
    fn pack(
        source: Source<'_>,
        rotation: impl Fn(usize, usize) -> Quat,
        pelvis_offsets: Vec<Vec3>,
    ) -> Self {
        let (frames, bones) = (source.frames, source.bones);
        let mut codes = Vec::with_capacity(frames * bones);
        for frame in 0..frames {
            for bone in 0..bones {
                codes.push(PackedQuat::encode(rotation(frame, bone)));
            }
        }
        let code = |frame: usize, bone: usize| codes[frame * bones + bone];
        let static_rotations = (0..bones)
            .map(|bone| {
                if frames == 0 {
                    Quat::IDENTITY
                } else {
                    code(0, bone).decode()
                }
            })
            .collect();
        let animated_bones: Vec<u16> = (0..bones)
            .filter(|&bone| (1..frames).any(|frame| code(frame, bone) != code(0, bone)))
            .map(|bone| bone as u16)
            .collect();
        let mut animated_frames = Vec::with_capacity(frames * animated_bones.len());
        for frame in 0..frames {
            for &bone in &animated_bones {
                animated_frames.push(code(frame, usize::from(bone)));
            }
        }
        Self {
            name: source.name.to_owned(),
            duration: source.duration,
            speed: source.speed,
            looped: source.looped,
            frame_count: frames,
            bone_count: bones,
            static_rotations,
            animated_bones,
            animated_frames,
            pelvis_offsets,
            travel: source.travel.to_vec(),
            contacts: source
                .contacts
                .filter(|contacts| contacts.len() == frames)
                .map(<[[bool; 2]]>::to_vec),
            shapes: source
                .shapes
                .into_iter()
                .filter(|track| track.weights.len() == frames)
                .collect(),
        }
    }

    /// Compresses a [`Clip`].
    #[must_use]
    pub fn from_clip(clip: &Clip) -> Self {
        let frames = clip.frames();
        let source = Source {
            name: &clip.name,
            duration: clip.duration,
            speed: clip.speed,
            looped: clip.looped,
            frames: frames.len(),
            bones: clip.bone_count(),
            travel: clip.travel(),
            contacts: clip.contacts(),
            shapes: clip.shapes().to_vec(),
        };
        Self::pack(
            source,
            |frame, bone| frames[frame].rotations[bone],
            frames.iter().map(|f| f.pelvis_offset).collect(),
        )
    }

    /// Compresses a [`CookedClip`], or returns `None` for one with no bones or no frames,
    /// or whose rotations do not fill its frames.
    #[must_use]
    pub fn from_cooked(cooked: &CookedClip) -> Option<Self> {
        let bones = usize::from(cooked.bones);
        let frames = cooked.pelvis_offsets.len();
        if bones == 0 || frames == 0 || cooked.rotations.len() != frames * bones {
            return None;
        }
        // As `Clip::new` counts it: a loop's last pose is one step short of its first.
        let steps = if cooked.looped { frames } else { frames - 1 };
        let source = Source {
            name: &cooked.name,
            duration: steps.max(1) as f32 / FRAMES_PER_SECOND,
            speed: cooked.speed,
            looped: cooked.looped,
            frames,
            bones,
            travel: &cooked.travel,
            contacts: (!cooked.contacts.is_empty()).then_some(cooked.contacts.as_slice()),
            shapes: cooked
                .shapes
                .iter()
                .map(|track| ShapeTrack {
                    name: track.name.clone(),
                    weights: track.weights.clone(),
                })
                .collect(),
        };
        Some(Self::pack(
            source,
            |frame, bone| Quat::from_array(cooked.rotations[frame * bones + bone]),
            cooked
                .pelvis_offsets
                .iter()
                .copied()
                .map(Vec3::from_array)
                .collect(),
        ))
    }

    /// Expands back to a [`CookedClip`] for a `.body` file. Its rotations are
    /// the decoded codes, so writing it packs each to the code it came from. The tests
    /// write a live clip through a file with it.
    #[cfg(test)]
    fn to_cooked(&self) -> CookedClip {
        let mut rotations = Vec::with_capacity(self.frame_count * self.bone_count);
        let mut scratch = vec![Quat::IDENTITY; self.bone_count];
        let stride = self.animated_bones.len();
        for frame in 0..self.frame_count {
            scratch.copy_from_slice(&self.static_rotations);
            let row = &self.animated_frames[frame * stride..(frame + 1) * stride];
            for (&bone, &packed) in self.animated_bones.iter().zip(row) {
                scratch[usize::from(bone)] = packed.decode();
            }
            rotations.extend(scratch.iter().map(Quat::to_array));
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
            contacts: self.contacts.clone().unwrap_or_default(),
            shapes: self
                .shapes
                .iter()
                .map(|track| CookedShapeTrack {
                    name: track.name.clone(),
                    weights: track.weights.clone(),
                })
                .collect(),
        }
    }

    /// Samples this clip at `time` seconds into `out`, without allocating once
    /// `out.rotations` has room for [`Self::bone_count`] bones.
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

    /// The shapes it moves, a face's smile or blink, each with a weight a frame; none
    /// for a clip that moves bones alone.
    #[must_use]
    pub fn shapes(&self) -> &[ShapeTrack] {
        &self.shapes
    }

    /// How far the shape `name` is in at `time` seconds, or `None` when the clip does
    /// not move it and whoever plays it is free to.
    #[must_use]
    pub fn shape(&self, name: &str, time: f32) -> Option<f32> {
        let track = self.shapes.iter().find(|track| track.name == name)?;
        Some(track.at(time, self.looped))
    }

    /// Cumulative ground travel per frame (empty for stationary or steady-speed clips).
    #[must_use]
    pub fn travel(&self) -> &[f32] {
        &self.travel
    }

    /// Fills `out` with frame `frame`'s pose.
    fn frame_into(&self, frame: usize, out: &mut Pose) {
        self.sample_into(frame as f32 / FRAMES_PER_SECOND, out);
    }

    /// Seconds into the clip at which a hand comes nearest the ground, as
    /// [`Clip::lowest_hand`] says.
    #[must_use]
    pub fn lowest_hand(&self, rig: &Rig) -> f32 {
        lowest_hand_over(rig, self.frame_count, |frame, out| {
            self.frame_into(frame, out);
        })
    }

    /// How far each hand is from the chest over the clip, as [`Clip::reaches`] says.
    #[must_use]
    pub fn reaches(&self, rig: &Rig) -> [f32; 2] {
        reaches_over(rig, self.frame_count, self.looped, |frame, out| {
            self.frame_into(frame, out);
        })
    }

    /// The hand further from the chest where the clip works, as [`Clip::far_hand`] says.
    #[must_use]
    pub fn far_hand(&self, rig: &Rig) -> Side {
        far_hand_of(self.reaches(rig))
    }

    /// The take's `[left, right]` foot contacts per frame, when it reported them.
    #[must_use]
    pub fn contacts(&self) -> Option<&[[bool; 2]]> {
        self.contacts.as_deref()
    }

    /// Number of bones kept as animated tracks.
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

    /// Builds a compressed bank from a cooked body's [`CookedClip`]s.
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
    use ashlar_people::{
        BodyRegionMask, CharacterSpec, build_synthetic_pack,
        cooked::{CookedBody, CookedBone, CookedDrawn},
        generate_character,
    };

    use super::*;
    use crate::feet::Contacts;
    use crate::retarget::{Retarget, retarget};

    /// The angle between two rotations, radians, without the loss `acos` has near nought.
    fn apart(a: Quat, b: Quat) -> f32 {
        let d = a.inverse() * b;
        2.0 * glam::Vec3::new(d.x, d.y, d.z).length().atan2(d.w.abs())
    }

    /// The most a rotation moves through the codec, radians.
    const CODEC_ERROR: f32 = 1.2e-4;

    fn rig() -> Rig {
        let mut pack = build_synthetic_pack();
        ashlar_people::ensure_hero_rig(&mut pack);
        let person = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic character");
        Rig::new(&person.skeleton).expect("rig")
    }

    fn walk(rig: &Rig) -> Clip {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/people/motion");
        let npz = std::fs::read(format!("{dir}/walk.npz")).expect("walk.npz");
        let motion = crate::Motion::from_npz(&npz).expect("motion");
        retarget(&motion, rig, &Retarget::looping("walk")).expect("clip")
    }

    #[test]
    fn a_walk_compresses_and_plays_back_within_the_codecs_error() {
        let rig = rig();
        let clip = walk(&rig);
        let mut set = ClipSet::default();
        set.insert(clip.clone());
        let bank = MotionBank::from_clip_set(&set);
        let ratio = bank.compression_ratio();
        assert!(ratio < 0.40, "compressed to {ratio:.3} of its size");
        assert!(
            bank.get("walk").expect("walk").animated_track_count() < rig.len(),
            "bones that do not move, the eyes and the fingers, are stored once"
        );

        let mut scratch = Pose::bind(&rig);
        let mut worst = 0.0_f32;
        for step in 0..40 {
            let t = step as f32 * 0.037;
            let orig = clip.sample(t);
            assert!(bank.sample_into("walk", t, &mut scratch));
            for (a, b) in orig.rotations.iter().zip(&scratch.rotations) {
                worst = worst.max(apart(*a, *b));
            }
            assert!(orig.pelvis_offset.distance(scratch.pelvis_offset) < 1e-6);
        }
        assert!(worst < CODEC_ERROR, "worst rotation error {worst} rad");
    }

    /// A clip of `frames` poses in which one bone sways by `amplitude` radians about `X`.
    fn sway(rig: &Rig, bone: usize, amplitude: f32, frames: usize) -> Clip {
        let poses = (0..frames)
            .map(|f| {
                let mut pose = Pose::bind(rig);
                let t = f as f32 / frames as f32 * std::f32::consts::TAU;
                pose.rotations[bone] = Quat::from_rotation_x(amplitude * t.sin());
                pose
            })
            .collect();
        Clip::new("idle", poses, 0.0, true).expect("poses")
    }

    #[test]
    fn a_breath_of_a_few_hundredths_of_a_degree_is_kept() {
        let rig = rig();
        let chest = *rig.spine.last().expect("a spine");
        // A twentieth of a degree each way, slower than a breath over four seconds; a
        // threshold of 0.32° judged against the first frame flattened it.
        for amplitude in [0.05_f32.to_radians(), 0.02_f32.to_radians()] {
            let clip = sway(&rig, chest, amplitude, 120);
            let packed = CompressedClip::from_clip(&clip);
            assert_eq!(packed.animated_track_count(), 1, "the chest is kept moving");
            let mut pose = Pose::bind(&rig);
            let mut most = 0.0_f32;
            for f in 0..120 {
                let t = f as f32 / FRAMES_PER_SECOND;
                packed.sample_into(t, &mut pose);
                let want = clip.sample(t).rotations[chest];
                assert!(apart(pose.rotations[chest], want) < CODEC_ERROR);
                most = most.max(apart(pose.rotations[chest], Quat::IDENTITY));
            }
            assert!(most > amplitude * 0.9, "it sways {most} of {amplitude} rad");
        }
        // A drift that never moves far from where it was the frame before still counts
        // against the whole clip.
        let poses = (0..300)
            .map(|f| {
                let mut pose = Pose::bind(&rig);
                pose.rotations[chest] = Quat::from_rotation_z(f as f32 * 2e-6);
                pose
            })
            .collect();
        let drift =
            CompressedClip::from_clip(&Clip::new("drift", poses, 0.0, false).expect("poses"));
        assert_eq!(drift.animated_track_count(), 1, "a slow drift is kept");
    }

    #[test]
    fn a_clips_shapes_come_back_from_a_body_file_and_play_between_their_poses() {
        let rig = rig();
        let poses = 6;
        let smile: Vec<f32> = (0..poses).map(|f| f as f32 * 0.1).collect();
        let clip = Clip::new("smile", vec![Pose::bind(&rig); poses], 0.0, true)
            .expect("poses")
            .with_shapes(vec![
                ShapeTrack {
                    name: "mouthSmileLeft".into(),
                    weights: smile.clone(),
                },
                // One weight short of a pose: not this clip's, so not kept.
                ShapeTrack {
                    name: "jawOpen".into(),
                    weights: vec![1.0; poses - 1],
                },
            ]);
        let live = CompressedClip::from_clip(&clip);
        assert_eq!(live.shapes().len(), 1);
        let file = CookedBody {
            bones: (0..rig.len())
                .map(|b| CookedBone {
                    name: rig.name(b).to_owned(),
                    parent: rig.parent(b).and_then(|p| u16::try_from(p).ok()),
                    translation: [0.0; 3],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    relaxed: [0.0, 0.0, 0.0, 1.0],
                    relaxed_offset: [0.0; 3],
                    role: None,
                    twist: None,
                })
                .collect(),
            inverse_bindposes: vec![glam::Mat4::IDENTITY.to_cols_array(); rig.len()],
            sockets: Vec::new(),
            envelope_hash: 0,
            drawn: CookedDrawn::default(),
            clips: vec![live.to_cooked()],
            distant: Vec::new(),
        };
        let bytes = file.to_bytes().expect("it encodes");
        let read = MotionBank::from_cooked_clips(
            &CookedBody::from_bytes(&bytes).expect("it decodes").clips,
        );
        let cooked = read.get("smile").expect("smile");
        assert_eq!(cooked.shapes(), live.shapes());
        assert_eq!(
            cooked.shape("jawOpen", 0.0),
            None,
            "the clip leaves the jaw be"
        );
        let at = |time: f32| cooked.shape("mouthSmileLeft", time).expect("it smiles");
        assert!((at(0.0) - 0.0).abs() < 1e-6);
        assert!((at(2.5 / FRAMES_PER_SECOND) - 0.25).abs() < 1e-6);
        // A loop's last pose leads back into its first.
        assert!((at(5.5 / FRAMES_PER_SECOND) - 0.25).abs() < 1e-6);
        assert!((at(6.0 / FRAMES_PER_SECOND) - 0.0).abs() < 1e-6);
    }

    #[test]
    fn a_clip_read_from_a_body_file_is_the_clip_compressed_live() {
        let rig = rig();
        let clip = walk(&rig);
        assert!(
            clip.contacts().is_some(),
            "the walk's take reports its feet"
        );
        let live = CompressedClip::from_clip(&clip);
        let file = CookedBody {
            bones: (0..rig.len())
                .map(|b| CookedBone {
                    name: rig.name(b).to_owned(),
                    parent: rig.parent(b).and_then(|p| u16::try_from(p).ok()),
                    translation: [0.0; 3],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    relaxed: [0.0, 0.0, 0.0, 1.0],
                    relaxed_offset: [0.0; 3],
                    role: None,
                    twist: None,
                })
                .collect(),
            inverse_bindposes: vec![glam::Mat4::IDENTITY.to_cols_array(); rig.len()],
            sockets: Vec::new(),
            envelope_hash: 0,
            drawn: CookedDrawn::default(),
            clips: vec![live.to_cooked()],
            distant: Vec::new(),
        };
        let bytes = file.to_bytes().expect("it encodes");
        let read = MotionBank::from_cooked_clips(
            &CookedBody::from_bytes(&bytes).expect("it decodes").clips,
        );
        let cooked = read.get("walk").expect("walk");
        assert_eq!(
            cooked.contacts(),
            live.contacts(),
            "the take's feet survive cooking"
        );
        assert_eq!(cooked.animated_track_count(), live.animated_track_count());
        let (mut a, mut b) = (Pose::bind(&rig), Pose::bind(&rig));
        for f in 0..live.frame_count {
            let t = f as f32 / FRAMES_PER_SECOND;
            live.sample_into(t, &mut a);
            cooked.sample_into(t, &mut b);
            assert_eq!(a, b, "frame {f}");
        }
        assert_eq!(
            Contacts::of_compressed(&rig, cooked),
            Contacts::of_compressed(&rig, &live),
            "the feet lock on the same frames"
        );
        assert_eq!(
            Contacts::of_compressed(&rig, &live),
            Contacts::of(&rig, &clip)
        );
    }
}
