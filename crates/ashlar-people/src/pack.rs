//! Open-schema binary `.bodypack` format (v3) for arbitrary parametric
//! character packs (humanoids, stylized characters, non-humanoid species,
//! robots, and legacy MakeHuman/ANNY v2 packs).
//!
//! # Layout (v3)
//! - Magic: `b"ASHBDPK\0\0\0\0\0"` (12 bytes)
//! - Format version: `u32` LE (`3`)
//! - Compression flag: `u8` (`0` = raw, `1` = zstd)
//! - BLAKE3 digest of uncompressed payload (32 bytes)
//! - Uncompressed payload length: `u32` LE (bounded by [`MAX_BODYPACK_BYTES`])
//! - Payload:
//!   - `manifest_len: u32` LE + UTF-8 RON manifest (schema, bones, regions,
//!     sockets, landmarks, sliders, head-swap & height policies)
//!   - `binary_len: u32` LE + deterministic LE binary geometry & morph tables
//!
//! Legacy `.bodypack` v2 files (`b"MHPK"`, version 2) are decoded with the same
//! bounded-allocation and BLAKE3 integrity guarantees and upgraded in memory to
//! the v3 open schema via [`upgrade_v2_to_v3`].
//!
//! Runtime decoding uses pure-Rust `ruzstd` so game binaries never pull C zstd.
//! Writing compressed packs is gated behind the `encode` feature.

use std::{collections::BTreeMap, io::Read};

use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    MAX_JOINTS,
    hero_rig::infer_bone_role,
    mask::{BodyRegion, BodyRegionMask, HairClipMode, MAX_REGIONS, RegionDef},
    material::PbrFallback,
};

/// File magic header for `.bodypack` v3 open-schema archives.
pub const BODY_PACK_V3_MAGIC: [u8; 12] = *b"ASHBDPK\0\0\0\0\0";
/// Legacy magic header for `.bodypack` v2 archives (`MHPK`).
pub const BODY_PACK_MAGIC: [u8; 4] = *b"MHPK";
/// Current `.bodypack` binary format version.
pub const BODY_PACK_VERSION: u32 = 3;
/// Legacy v2 `.bodypack` format version still accepted on read.
pub const BODY_PACK_V2_VERSION: u32 = 2;
/// Hard upper bound on decompressed `.bodypack` payload size (256 MiB) to
/// prevent decompression-bomb OOMs on untrusted inputs.
pub const MAX_BODYPACK_BYTES: usize = 256 * 1024 * 1024;

/// Errors returned when decoding, validating, or encoding a `.bodypack` archive.
#[derive(Debug, Error)]
pub enum PackError {
    /// Header magic did not match `ASHBDPK` (v3) or `MHPK` (legacy v2).
    #[error("invalid .bodypack magic header")]
    InvalidMagic,
    /// Format version is unsupported.
    #[error("unsupported .bodypack version {0} (expected {BODY_PACK_VERSION})")]
    UnsupportedVersion(u32),
    /// Unknown compression mode tag.
    #[error("unsupported .bodypack compression tag {0}")]
    UnsupportedCompression(u8),
    /// Stored BLAKE3 digest did not match decoded payload.
    #[error("corrupted .bodypack payload: BLAKE3 checksum mismatch")]
    ChecksumMismatch,
    /// Decompression failed or exceeded [`MAX_BODYPACK_BYTES`].
    #[error("failed to decompress .bodypack payload: {0}")]
    Decompress(String),
    /// Truncated, oversized, or structurally invalid archive.
    #[error("malformed .bodypack payload: {0}")]
    Malformed(String),
}

/// Semantic bone role used by retargeting, IK, look-at, twist solvers, and
/// procedural accessories across arbitrary skeletons.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BoneRole {
    /// Character ground/root node.
    Root,
    /// Pelvis / hips center of mass.
    Pelvis,
    /// Spine chain segment (`0` = lowest lumbar, `1` = mid, `2` = chest/upper).
    Spine(u8),
    /// Neck chain segment (`0` = base).
    Neck(u8),
    /// Cranium / head bone.
    Head,
    /// Mandible / jaw hinge.
    Jaw,
    /// Left eyeball pivot.
    EyeLeft,
    /// Right eyeball pivot.
    EyeRight,
    /// Left clavicle / shoulder girdle.
    ClavicleLeft,
    /// Right clavicle / shoulder girdle.
    ClavicleRight,
    /// Left upper arm / humerus.
    UpperArmLeft,
    /// Right upper arm / humerus.
    UpperArmRight,
    /// Left forearm / radius-ulna.
    LowerArmLeft,
    /// Right forearm / radius-ulna.
    LowerArmRight,
    /// Left hand / wrist.
    HandLeft,
    /// Right hand / wrist.
    HandRight,
    /// Left thigh / femur.
    ThighLeft,
    /// Right thigh / femur.
    ThighRight,
    /// Left shin / tibia.
    CalfLeft,
    /// Right shin / tibia.
    CalfRight,
    /// Left ankle / foot.
    FootLeft,
    /// Right ankle / foot.
    FootRight,
    /// Left ball / toe segment.
    ToeLeft,
    /// Right ball / toe segment.
    ToeRight,
    /// Roll/twist helper bone driven automatically from its [`TwistDriver`].
    Twist,
    /// Articulated digit (`finger`: `0` = thumb .. `4` = pinky; `phalanx`: `0..=2`).
    Finger {
        /// `true` for left hand, `false` for right.
        left: bool,
        /// Finger index (`0` = thumb .. `4` = pinky).
        finger: u8,
        /// Phalanx index (`0` = proximal, `1` = intermediate, `2` = distal).
        phalanx: u8,
    },
    /// Tail chain segment (`0` = root).
    Tail(u8),
    /// Wing chain segment.
    Wing {
        /// `true` for left wing, `false` for right.
        left: bool,
        /// Segment index (`0` = proximal).
        segment: u8,
    },
    /// Articulated ear segment (e.g. animal / fantasy ears).
    Ear {
        /// `true` for left ear, `false` for right.
        left: bool,
        /// Segment index.
        segment: u8,
    },
    /// Arbitrary additional limb segment (quadruped legs, extra arms, tentacles).
    Limb {
        /// Pack-defined limb identifier.
        id: String,
        /// Segment index (`0` = proximal).
        segment: u8,
    },
    /// Any custom semantic role declared by a pack.
    Custom(String),
}

/// Rule driving a twist/roll helper bone from another bone's axial twist.
///
/// The twist bone turns about the length of the bone it hangs from by `weight` of the roll
/// its source has. A source below it (the hand under a forearm twist bone) rolls on its
/// own, and the twist bone takes `weight` of that. A source that is the bone it hangs from
/// (an upper arm under its own twist bone) carries the twist bone round with it, so the
/// twist bone turns back by the rest, and is left with `weight` of the roll.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TwistDriver {
    /// Skeleton bone index whose axial twist drives this twist bone.
    pub source_bone: u16,
    /// Fraction of axial twist applied (`0.0..=1.0`, typically `0.5`).
    pub weight: f32,
}

/// Declarative mapping from a named slider parameter to pack morph targets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SliderDef {
    /// Slider name (e.g. `"ear_length"`, `"snout_depth"`, `"face.jaw_width"`).
    pub name: String,
    /// Minimum slider value.
    pub min: f32,
    /// Maximum slider value.
    pub max: f32,
    /// Default slider value when unspecified.
    #[serde(default)]
    pub default: f32,
    /// How this slider maps to pack morph targets.
    pub rule: SliderRule,
}

/// How a [`SliderDef`] maps its numeric value onto pack morph targets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SliderRule {
    /// Direct signed weight on a single morph target (`weight = value + bias`).
    Direct {
        /// Morph target name in [`BodyPack::morphs`].
        target: String,
        /// Optional resting bias added to `value`.
        #[serde(default)]
        bias: f32,
    },
    /// Positive values drive `pos`, negative values drive `neg`.
    Bipolar {
        /// Morph target for positive values.
        pos: String,
        /// Morph target for negative values.
        neg: String,
        /// Optional resting offset added before splitting sign (e.g. `+0.3` for neutral eyes).
        #[serde(default)]
        bias: f32,
    },
    /// Grows and shrinks pieces of the body about their bones, for a character whose
    /// maker gave it no shape for a longer leg or a broader shoulder.
    ///
    /// A piece is a bone and the bones under it that are no piece of their own. A bone
    /// is a piece of its own when its role is of the trunk or a limb, or when any reshape
    /// slider of the pack names it: a finger grows with its hand and a twist bone with
    /// its arm. The piece is scaled about its bone's head where the body rests, and what
    /// hangs from it is carried: a longer thigh puts the knee lower and leaves the calf
    /// the length it was. Every vertex follows the bones it is skinned to by its weights,
    /// so skin, hair and clothes are reshaped together, and the skeleton has the new
    /// lengths.
    Reshape {
        /// What each unit of the slider adds to each bone's piece.
        bones: Vec<BoneGrowth>,
    },
    /// Weigh the measured shape of the same name. Carry its displacement
    /// through expression endpoints on the face, including brows and lashes.
    Facial {
        /// Measurements used to generate the neutral shape.
        frame: crate::FaceFrame,
    },
    /// A measured complexion control. The texture bake reads the value.
    Complexion,
    /// Shape the skin around an already fitted skeleton. The signed
    /// weight drives the identity morph of the same name. Surface
    /// landmarks and clothing see the shape, joint pivots do not.
    Contour,
}

/// What a unit of a [`SliderRule::Reshape`] slider adds to the piece of the body about
/// one bone, as shares of the piece's own size: `0.1` on a slider at `1.0` makes it a
/// tenth more, and at `-1.0` a tenth less.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoneGrowth {
    /// The bone, by name.
    pub bone: String,
    /// Added to the piece's length: along the bone, from its head to its tail.
    #[serde(default)]
    pub length: f32,
    /// Added to its width: across the bone toward the character's side, or up and down
    /// for a bone that itself runs sideways, a collar bone or an arm held out.
    #[serde(default)]
    pub width: f32,
    /// Added to its depth: across the bone the other way.
    #[serde(default)]
    pub depth: f32,
}

/// Pack-declared policy for swapping one character's head onto another body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeadSwapSpec {
    /// Pack region indices belonging to the swappable head + neck assembly.
    pub head_regions: Vec<u16>,
    /// Bone index anchoring the head shift (optional; defaults to `BoneRole::Head`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_bone: Option<u16>,
    /// Distance past the first held ring along the neck that remains 100% body shape (metres).
    pub held_m: f32,
    /// Distance along the neck where the shape becomes 100% head shape (metres).
    pub free_m: f32,
}

/// How a pack normalizes character height and ground contact during evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum HeightPolicy {
    /// Scale the deformed mesh so its vertical span equals `spec.phenotype.height_m`
    /// clamped to `[min_m, max_m]`, and shift min-Y to `0.0`.
    Normalize {
        /// Minimum allowed target height in metres.
        min_m: f32,
        /// Maximum allowed target height in metres.
        max_m: f32,
    },
    /// Keep the pack's authored physical dimensions, optionally grounding min-Y at `0.0`.
    PreserveAuthored {
        /// When `true`, shifts min-Y to `0.0`.
        ground_y: bool,
    },
}

impl Default for HeightPolicy {
    fn default() -> Self {
        Self::Normalize {
            min_m: 0.5,
            max_m: 3.0,
        }
    }
}

/// How runtime expression morph targets transfer onto an [`AuxSubmeshTemplate`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuxMorphPolicy {
    /// Transfer every runtime morph target whose sparse deltas touch this aux mesh.
    #[default]
    PackMatched,
    /// Keep this aux mesh rigid (no runtime morph targets).
    None,
}

/// How a [`PackMaterial`] uses the alpha of its base colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum PackAlpha {
    /// Alpha is ignored.
    #[default]
    Opaque,
    /// Texels under the cutoff are not drawn.
    Mask(f32),
    /// Blended over what is behind.
    Blend,
}

/// A single iris on a colour map. Coordinates locate the pupil in UV
/// space and the limbus by its radius as a fraction of the image width.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Iris {
    /// Pupil centre measured from the top left of the image.
    pub centre: [f32; 2],
    /// Outer radius including the dark rim.
    pub radius: f32,
}

impl Iris {
    fn fits(self, map: &PackImage) -> bool {
        let [u, v] = self.centre;
        let rx = self.radius;
        let ry = rx * map.width as f32 / map.height as f32;
        rx > 0. && u >= rx && v >= ry && u + rx <= 1. && v + ry <= 1.
    }
}

/// A material a pack's own source gave part of its body or an auxiliary part, in glTF's
/// metallic-roughness model. A pack with none is drawn in the library's human skin, its
/// maps baked for the canonical UV layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackMaterial {
    /// The material's name in the source.
    pub name: String,
    /// Drawn with the people's skin shader, with this material's own maps and factors.
    /// Otherwise it is drawn with the standard material.
    #[serde(default)]
    pub skin: bool,
    /// For skin with a unique UV layout, where to bake fine facial details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complexion: Option<crate::FaceFrame>,
    /// The part of this material whose iris the character's eye colour supplies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris: Option<Iris>,
    /// Drawn with the people's hair shader, as the cards of a head of hair made
    /// elsewhere: cut out softly by this material's own alpha, and lit as the mass of hair
    /// the cards make up, not card by card. See
    /// [`HAIR_MADE_ELSEWHERE`](crate::cooked::HAIR_MADE_ELSEWHERE).
    #[serde(default)]
    pub hair: bool,
    /// Linear base colour factor, multiplied with the base colour map.
    pub base_color: [f32; 4],
    /// Metallic factor, multiplied with the blue channel of the metallic-roughness map.
    pub metallic: f32,
    /// Perceptual roughness factor, multiplied with the green channel of that map.
    pub roughness: f32,
    /// Linear emissive factor.
    #[serde(default)]
    pub emissive: [f32; 3],
    /// How the base colour's alpha is used.
    #[serde(default)]
    pub alpha: PackAlpha,
    /// Whether back faces are drawn.
    #[serde(default)]
    pub double_sided: bool,
    /// The base colour map, an index into [`BodyPack::images`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_color_map: Option<u32>,
    /// The tangent-space normal map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<u32>,
    /// The metallic-roughness map: roughness in green, metallic in blue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_roughness_map: Option<u32>,
    /// The occlusion map, read from its red channel. Often the same image as the
    /// metallic-roughness map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_map: Option<u32>,
    /// The emissive map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_map: Option<u32>,
    /// How its maps are laid over the surface's UVs: the 2 by 2 matrix by columns, then
    /// the translation. A fine weave is one small tile, repeated by a scale here. glTF
    /// gives each map a transform of its own; a material has the base colour map's.
    #[serde(default = "uv_identity", skip_serializing_if = "is_uv_identity")]
    pub uv_transform: [f32; 6],
}

/// A colour of a pack's own that a character is given by name: some of its materials,
/// dyed together.
///
/// A [`CharacterSpec`](crate::CharacterSpec) names a dye and the colour its surfaces are
/// to be on average. Each of its materials is scaled by the same amount, so a hem stays
/// as much lighter than its cloth as it was made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackDye {
    /// Its name, such as `hair`, `skin` or `dress`.
    pub name: String,
    /// The materials it colours, by name.
    pub materials: Vec<String>,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes the field by reference"
)]
const fn covers_nothing(covers: &BodyRegionMask) -> bool {
    covers.is_empty()
}

/// The most a dye lightens a material: a pale colour asked of a dark map brightens it
/// this many times and no more.
const MOST_DYE: f32 = 64.0;

/// What a dye does to the colours of one material: see [`BodyPack::recolors`].
///
/// Every colour of the material keeps its lightness against the rest and its tint
/// against the rest, and their average moves to the colour asked for. A colour is given
/// the difference between the tint asked for and the tint the material was made in, by
/// as much as the colour is light, and is then made lighter or darker by one amount.
/// Scaling red, green and blue each by its own amount comes to the same average, and
/// turns a wine cloth with a little green in it blotched when it is dyed green.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recolor {
    /// How many times lighter every colour of the material becomes.
    pub gain: f32,
    /// What is added to a colour for each unit of its luminance, before the gain: the
    /// tint asked for less the tint the material was made in. It adds no luminance.
    pub shift: [f32; 3],
    /// How much of red, green and blue the material has on average after the dye,
    /// against before: what a colour that follows the material's, such as the highlight
    /// of its hair, is multiplied by.
    pub ratio: [f32; 3],
}

impl Recolor {
    /// How light a linear colour is.
    #[must_use]
    pub fn luminance(colour: [f32; 3]) -> f32 {
        0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2]
    }

    /// What takes surfaces that are `made` on average to `wanted`, both linear. None
    /// when `made` is black, which has no tint to change and nothing to make lighter.
    fn between(made: [f32; 3], wanted: [f32; 3]) -> Option<Self> {
        let (was, light) = (Self::luminance(made), Self::luminance(wanted));
        if was <= 1e-6 {
            return None;
        }
        let shift = if light > 0.0 {
            std::array::from_fn(|channel| wanted[channel] / light - made[channel] / was)
        } else {
            [0.0; 3]
        };
        Some(Self {
            gain: (light / was).min(MOST_DYE),
            shift,
            ratio: [1.0; 3],
        })
    }

    /// This for one material, which is `own` on average as it was made.
    fn for_one(mut self, own: [f32; 3]) -> Self {
        let dyed = self.of(own);
        self.ratio = std::array::from_fn(|channel| {
            if own[channel] > 1e-4 {
                dyed[channel] / own[channel]
            } else {
                1.0
            }
        });
        self
    }

    /// The linear `colour` in the tint asked for and as light as it was: [`Self::of`]
    /// before the gain. A map is dyed with this, and the gain goes to the colour the
    /// map is multiplied by.
    #[must_use]
    pub fn shifted(&self, colour: [f32; 3]) -> [f32; 3] {
        let light = Self::luminance(colour);
        let shifted: [f32; 3] =
            std::array::from_fn(|channel| (colour[channel] + light * self.shift[channel]).max(0.0));
        // A colour with less of a channel than the shift takes away has none of it, and
        // is as light as it was all the same.
        let now = Self::luminance(shifted);
        if now > light && now > 0.0 {
            shifted.map(|channel| channel * light / now)
        } else {
            shifted
        }
    }

    /// The linear `colour` of the material as the dye leaves it.
    #[must_use]
    pub fn of(&self, colour: [f32; 3]) -> [f32; 3] {
        self.shifted(colour).map(|channel| channel * self.gain)
    }
}

/// The texture transform that leaves UVs as they are.
#[must_use]
pub const fn uv_identity() -> [f32; 6] {
    [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes the field by reference"
)]
#[allow(
    clippy::float_cmp,
    reason = "the transform a material without one is given, exactly"
)]
fn is_uv_identity(transform: &[f32; 6]) -> bool {
    *transform == uv_identity()
}

impl PackMaterial {
    /// The maps the material reads, in the order base colour, normal, metallic-roughness,
    /// occlusion, emissive.
    #[must_use]
    pub fn maps(&self) -> [Option<u32>; 5] {
        [
            self.base_color_map,
            self.normal_map,
            self.metallic_roughness_map,
            self.occlusion_map,
            self.emissive_map,
        ]
    }
}

/// A map a pack's materials read: RGBA8, as decoded from the source.
#[derive(Clone, Debug, PartialEq)]
pub struct PackImage {
    /// The image's name in the source.
    pub name: String,
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// Whether the colour channels are sRGB-encoded (base colour and emissive maps).
    pub srgb: bool,
    /// Whether it repeats along `u`.
    pub repeat_u: bool,
    /// Whether it repeats along `v`.
    pub repeat_v: bool,
    /// Row-major RGBA8 texels, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl PackImage {
    /// The texel at `u`, `v`, the nearest one, repeating or held at the edge as the image
    /// is. `None` for an image with no texels.
    fn texel(&self, u: f32, v: f32) -> Option<&[u8]> {
        let wrap = |value: f32, repeat: bool, size: u32| {
            let value = if repeat {
                value.rem_euclid(1.0)
            } else {
                value.clamp(0.0, 1.0)
            };
            ((value * size as f32) as u32).min(size.saturating_sub(1)) as usize
        };
        let at = (wrap(v, self.repeat_v, self.height) * self.width as usize
            + wrap(u, self.repeat_u, self.width))
            * 4;
        self.rgba.get(at..at + 4)
    }
}

/// Complete canonical parametric character pack loaded from a `.bodypack`.
#[derive(Clone, Debug)]
pub struct BodyPack {
    /// Human-readable pack identifier (e.g. `"makehuman-hm08-anny-v3"` or `"stylized-fox-v1"`).
    pub name: String,
    /// License metadata string (e.g. `"CC0-1.0 AND Apache-2.0"`).
    pub license: String,
    /// Canonical neutral rest mesh (topological cage + optional split-seam UV pool).
    pub mesh: CanonicalMesh,
    /// Pack-declared region table (indexed by `CanonicalMesh::face_region_ids`).
    pub regions: Vec<RegionDef>,
    /// Sparse quantized morph targets (identity phenotypes, expressions, correctives).
    pub morphs: Vec<MorphTargetDef>,
    /// Landmark-driven skeleton definition (supporting arbitrary non-identity bind poses).
    pub bones: Vec<BoneTemplate>,
    /// Canonical and pack-declared equipment attachment sockets.
    pub sockets: Vec<SocketTemplate>,
    /// Auto-fitted capsule collider definitions.
    pub colliders: Vec<ColliderTemplate>,
    /// Optional left & right eyeball landmark definitions.
    pub eyes: Option<[EyeTemplate; 2]>,
    /// Auxiliary canonical submeshes sharing `mesh.positions` (e.g. teeth, tongue, eyes, claws).
    pub aux_submeshes: Vec<AuxSubmeshTemplate>,
    /// Pack-declared named anatomical landmarks (e.g. `"eye_l"`, `"mouth_center"`, `"scalp_crown"`).
    pub landmarks: BTreeMap<String, LandmarkRule>,
    /// Pack-declared custom slider definitions.
    pub sliders: Vec<SliderDef>,
    /// Optional head-swap seam specification for shared-body character composition.
    pub head_swap: Option<HeadSwapSpec>,
    /// Height normalization & grounding policy.
    pub height_policy: HeightPolicy,
    /// The materials the pack's own source gave its body and auxiliary parts. Empty for a
    /// pack drawn in the library's human skin.
    pub materials: Vec<PackMaterial>,
    /// The maps [`Self::materials`] read.
    pub images: Vec<PackImage>,
    /// What of the pack's own surfaces hangs loose and swings behind the bone it hangs
    /// from. Empty for a pack none of whose surfaces do.
    pub sways: Vec<PackSway>,
    /// What of the pack's own is put on and taken off: a head of hair, a dress, a pair of
    /// boots. Empty for a pack that is all one body.
    pub parts: Vec<PackPart>,
    /// The colours of the pack's own that a character is given by name: its hair, its
    /// skin, a dress. Empty for a pack whose materials are dyed by their own names only.
    pub dyes: Vec<PackDye>,
    /// What of the pack follows the person a [`CharacterSpec`](crate::CharacterSpec)
    /// describes: a slider their weight moves, a dye their hair's colour sets. Empty for
    /// a pack that takes only what a spec names.
    pub traits: Vec<PackTrait>,
}

/// A measure of a person that a pack's slider can follow: a field of
/// [`Phenotype`](crate::Phenotype), in that field's own unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PersonMeasure {
    /// Standing height, in metres.
    Height,
    /// Slender to heavy, from -1 to 1.
    Weight,
    /// Lean to muscular, from -1 to 1.
    Muscle,
    /// Age, in years.
    Age,
    /// Masculine to feminine, from -1 to 1.
    Sex,
    /// Shoulder breadth, from -1 to 1.
    ShoulderWidth,
    /// Hip breadth, from -1 to 1.
    HipWidth,
}

impl PersonMeasure {
    /// The measure as `spec` has it.
    #[must_use]
    pub const fn of(self, spec: &crate::CharacterSpec) -> f32 {
        let person = &spec.phenotype;
        match self {
            Self::Height => person.height_m,
            Self::Weight => person.weight,
            Self::Muscle => person.muscle,
            Self::Age => person.age,
            Self::Sex => person.sex,
            Self::ShoulderWidth => person.shoulder_width,
            Self::HipWidth => person.hip_width,
        }
    }
}

/// A colour of a person that a pack's dye can follow: one
/// [`AppearanceSpec`](crate::AppearanceSpec) gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PersonColour {
    /// The skin, as its melanin and its blood make it.
    Skin,
    /// The hair.
    Hair,
    /// The iris.
    Eyes,
}

impl PersonColour {
    /// The colour as `spec` has it, linear.
    #[must_use]
    pub fn of(self, spec: &crate::CharacterSpec) -> [f32; 3] {
        match self {
            Self::Skin => {
                let [r, g, b, _] = spec.appearance.skin_albedo_linear();
                [r, g, b]
            }
            Self::Hair => spec.appearance.hair_color,
            Self::Eyes => spec.appearance.eye_color,
        }
    }
}

/// Something of a pack that follows the person a spec describes, so that a person
/// described once, by their height, their weight and their colouring, is that person on
/// any pack. What a spec names itself, in its sliders or its dyes, is taken as named and
/// follows nothing.
///
/// A pack as it was made is the person [`CharacterSpec::default`](crate::CharacterSpec)
/// describes: a trait moves a slider or sets a dye only as far as a person differs from
/// that one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PackTrait {
    /// A slider follows a measure: where the measure is `from[0]` the slider is moved by
    /// `to[0]`, where it is `from[1]` by `to[1]`, between them in proportion and past
    /// them no further. Several traits of one slider add up, onto the slider's default.
    Slider {
        /// The measure followed.
        follows: PersonMeasure,
        /// The slider moved, one of [`BodyPack::sliders`].
        slider: String,
        /// The measure where the slider is moved by each end of `to`.
        from: [f32; 2],
        /// How far the slider is moved at each end of `from`.
        to: [f32; 2],
    },
    /// A dye follows a colour: its surfaces come to that colour on average, for a person
    /// whose colour is not the default's.
    Dye {
        /// The colour followed.
        follows: PersonColour,
        /// The dye set, one of [`BodyPack::dyes`].
        dye: String,
    },
}

/// Something of a pack's own that a character puts on and takes off: a head of hair, a
/// dress, a pair of boots.
///
/// It is made of some of the pack's auxiliary submeshes, and it is not part of the body
/// the pack cooks: the cook writes it as a garment, which fits every body cooked from
/// the pack with the same sliders, and a character wears it or does not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackPart {
    /// Its name, which names its file: lower-case letters, digits and hyphens.
    pub name: String,
    /// The slot it is worn in, such as `hair`, `torso` or `feet`. The pack says what its
    /// slots are; a character wears at most one part in each.
    pub slot: String,
    /// What it is worn over: 0 lies on the skin, and a larger number is worn over a
    /// smaller.
    #[serde(default)]
    pub layer: u8,
    /// The auxiliary submeshes it is made of, by name.
    pub meshes: Vec<String>,
    /// The regions of the body's skin it hides.
    #[serde(default, skip_serializing_if = "covers_nothing")]
    pub covers: BodyRegionMask,
    /// How it clips the hair under it.
    #[serde(default)]
    pub hair: HairClipMode,
}

/// Something of a pack's own surfaces that hangs loose: a head of hair, the hem of a
/// skirt, soft flesh.
///
/// The cook gives the surfaces it names shapes that move them, and a runtime swings them
/// behind the bone they hang from: see [`CookedSway`](crate::cooked::CookedSway). What it
/// moves is moved whole, by one weight on a spring, so it suits what swings together and
/// a few centimetres, and is no cloth.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackSway {
    /// Its name. Two sways of one pack have different names, and a name has no colon.
    pub name: String,
    /// The materials whose surfaces it moves, by name.
    pub materials: Vec<String>,
    /// The bone it hangs from, by name: what it lags behind.
    pub bone: String,
    /// Which of those surfaces are held and which are loose.
    pub loose: Looseness,
    /// How many times a second it swings to and fro when let go.
    pub rate: f32,
    /// How fast the swing dies: at 1 it comes to rest without swinging past, and nearer 0
    /// it swings longer.
    pub damping: f32,
    /// The furthest its loosest point is moved from where it rests, in metres.
    pub reach: f32,
}

/// Which of a [`PackSway`]'s surfaces are held and which are loose, measured from the
/// bone it hangs from as that bone rests, in the character's own axes and in metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Looseness {
    /// It hangs: held `top` above the bone and higher, and loosest `drop` below that and
    /// lower. Hair is held at the crown and a skirt at the waist. What hangs hangs round
    /// the body and is as long as it is: it swings level, out from the upright line
    /// through its bone and round that line, and is not pushed in toward it.
    Hanging {
        /// How far above the bone it is still held; below the bone if negative.
        top: f32,
        /// How far below that it is loosest.
        drop: f32,
    },
    /// It is soft round some points: loosest at each of `middles` and held `radius` from
    /// the nearest of them.
    Round {
        /// The points, each as far from the bone.
        middles: Vec<[f32; 3]>,
        /// How far from a point it is held.
        radius: f32,
    },
}

impl Looseness {
    /// How loose the surface at `at` is, from 0 held to 1 loosest, with the bone it hangs
    /// from resting at `bone`.
    #[must_use]
    pub fn at(&self, at: Vec3, bone: Vec3) -> f32 {
        let along = match self {
            Self::Hanging { top, drop } => (bone.y + top - at.y) / drop.max(1e-6),
            Self::Round { middles, radius } => {
                let nearest = middles
                    .iter()
                    .map(|middle| at.distance(bone + Vec3::from_array(*middle)))
                    .fold(f32::INFINITY, f32::min);
                1.0 - nearest / radius.max(1e-6)
            }
        }
        .clamp(0.0, 1.0);
        along * along * (3.0 - 2.0 * along)
    }
}

impl BodyPack {
    /// Checks that each sway names a bone and materials the pack has, that no two share
    /// a name, and that each can swing.
    fn validate_sways(&self) -> Result<(), PackError> {
        for (at, sway) in self.sways.iter().enumerate() {
            let wrong = |why: String| {
                Err(PackError::Malformed(format!(
                    "the sway `{}` {why}",
                    sway.name
                )))
            };
            if sway.name.is_empty() || sway.name.contains(':') {
                return wrong("needs a name with no colon in it".into());
            }
            if self.sways[..at].iter().any(|other| other.name == sway.name) {
                return wrong("shares its name with another".into());
            }
            if !self.bones.iter().any(|bone| bone.name == sway.bone) {
                return wrong(format!("hangs from `{}`, which is no bone", sway.bone));
            }
            if let Some(lost) = sway.materials.iter().find(|name| {
                !self
                    .materials
                    .iter()
                    .any(|material| material.name == **name)
            }) {
                return wrong(format!("moves `{lost}`, which is no material"));
            }
            let swings = [sway.rate, sway.damping, sway.reach]
                .iter()
                .all(|value| value.is_finite())
                && sway.rate > 0.0
                && sway.damping >= 0.0
                && sway.reach >= 0.0;
            let lies = match &sway.loose {
                Looseness::Hanging { top, drop } => top.is_finite() && *drop > 0.0,
                Looseness::Round { middles, radius } => {
                    !middles.is_empty()
                        && *radius > 0.0
                        && middles.iter().flatten().all(|at| at.is_finite())
                }
            };
            if !swings || !lies {
                return wrong("cannot swing as it is given".into());
            }
        }
        Ok(())
    }

    /// Checks that each part has a name a file can carry and a slot, that no two share a
    /// name, and that each is made of submeshes the pack has and no other part is made of.
    fn validate_parts(&self) -> Result<(), PackError> {
        let mut taken: BTreeMap<&str, &str> = BTreeMap::new();
        for (at, part) in self.parts.iter().enumerate() {
            let wrong = |why: String| {
                Err(PackError::Malformed(format!(
                    "the part `{}` {why}",
                    part.name
                )))
            };
            let named = !part.name.is_empty()
                && part
                    .name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if !named {
                return wrong("needs a name of lower-case letters, digits and hyphens".into());
            }
            if part.slot.is_empty() {
                return wrong("is worn in no slot".into());
            }
            if self.parts[..at].iter().any(|other| other.name == part.name) {
                return wrong("shares its name with another".into());
            }
            if part.meshes.is_empty() {
                return wrong("is made of nothing".into());
            }
            for mesh in &part.meshes {
                if !self.aux_submeshes.iter().any(|aux| aux.name == *mesh) {
                    return wrong(format!("is made of `{mesh}`, which the pack does not have"));
                }
                if let Some(other) = taken.insert(mesh, &part.name) {
                    return wrong(format!("is made of `{mesh}`, which `{other}` is made of"));
                }
            }
        }
        Ok(())
    }

    fn validate_face(&self) -> Result<(), PackError> {
        let mut measured = None;
        for slider in &self.sliders {
            if slider.rule == SliderRule::Complexion {
                let skin = self
                    .materials
                    .iter()
                    .any(|m| m.skin && m.complexion.is_some());
                if !skin || !crate::FaceFrame::finishes().any(|control| control.name == slider.name)
                {
                    return Err(PackError::Malformed(format!(
                        "the slider {} needs measured skin and a known finish",
                        slider.name
                    )));
                }
            }
            let SliderRule::Facial { frame } = slider.rule else {
                continue;
            };
            let known = slider
                .name
                .strip_prefix("face.")
                .is_some_and(|key| frame.controls().any(|(name, _)| name == key));
            let found = self
                .morphs
                .iter()
                .any(|m| m.name == slider.name && m.category == MorphCategory::Identity);
            if !frame.valid() || measured.is_some_and(|other| other != frame) || !known || !found {
                return Err(PackError::Malformed(format!(
                    "the measured slider {} needs a known face control, matching shape and common frame",
                    slider.name
                )));
            }
            measured = Some(frame);
        }
        Ok(())
    }

    /// Checks that each reshape slider grows bones the pack has, by amounts that are
    /// numbers.
    fn validate_reshapes(&self) -> Result<(), PackError> {
        for slider in &self.sliders {
            if slider.rule == SliderRule::Contour
                && !self
                    .morphs
                    .iter()
                    .any(|m| m.name == slider.name && m.category == MorphCategory::Identity)
            {
                return Err(PackError::Malformed(format!(
                    "the contour {} needs a matching identity shape",
                    slider.name
                )));
            }
            let SliderRule::Reshape { bones } = &slider.rule else {
                continue;
            };
            for grows in bones {
                let wrong = |why: String| {
                    Err(PackError::Malformed(format!(
                        "the slider `{}` {why}",
                        slider.name
                    )))
                };
                if !self.bones.iter().any(|bone| bone.name == grows.bone) {
                    return wrong(format!("grows `{}`, which is no bone", grows.bone));
                }
                if ![grows.length, grows.width, grows.depth]
                    .iter()
                    .all(|by| by.is_finite())
                {
                    return wrong(format!("grows `{}` by what is no number", grows.bone));
                }
            }
        }
        Ok(())
    }

    /// Checks that each trait moves a slider or sets a dye the pack has, a slider over
    /// a range of its measure and a dye from one colour.
    fn validate_traits(&self) -> Result<(), PackError> {
        let mut dyed: Vec<&str> = Vec::new();
        for trait_ in &self.traits {
            match trait_ {
                PackTrait::Slider {
                    follows,
                    slider,
                    from,
                    to,
                } => {
                    let wrong = |why: String| {
                        Err(PackError::Malformed(format!(
                            "the trait that moves `{slider}` by {follows:?} {why}"
                        )))
                    };
                    if !self.sliders.iter().any(|own| own.name == *slider) {
                        return wrong("moves no slider of the pack".into());
                    }
                    if from.iter().chain(to).any(|value| !value.is_finite()) {
                        return wrong("has an end that is no number".into());
                    }
                    if (from[1] - from[0]).abs() < 1e-6 {
                        return wrong(format!("runs from {} to {}, no range", from[0], from[1]));
                    }
                }
                PackTrait::Dye { follows, dye } => {
                    let wrong = |why: &str| {
                        Err(PackError::Malformed(format!(
                            "the trait that sets `{dye}` by {follows:?} {why}"
                        )))
                    };
                    if !self.dyes.iter().any(|own| own.name == *dye) {
                        return wrong("sets no dye of the pack");
                    }
                    if dyed.contains(&dye.as_str()) {
                        return wrong("sets a dye another trait sets");
                    }
                    dyed.push(dye);
                }
            }
        }
        Ok(())
    }

    /// Where `slider` stands for the person `spec` describes: as the spec names it, or
    /// else at its default moved by the traits that follow the person
    /// ([`Self::traits`]). Within the slider's own range.
    #[must_use]
    pub fn slider_value(&self, slider: &SliderDef, spec: &crate::CharacterSpec) -> f32 {
        let named = spec
            .sliders
            .get(slider.name.as_str())
            .copied()
            .filter(|value| value.is_finite());
        let value = named.unwrap_or_else(|| {
            let followed: f32 = self
                .traits
                .iter()
                .filter_map(|trait_| match trait_ {
                    PackTrait::Slider {
                        follows,
                        slider: moved,
                        from,
                        to,
                    } if *moved == slider.name => {
                        let along =
                            ((follows.of(spec) - from[0]) / (from[1] - from[0])).clamp(0.0, 1.0);
                        Some(to[0] + (to[1] - to[0]) * along)
                    }
                    _ => None,
                })
                .sum();
            slider.default + followed
        });
        value.clamp(slider.min, slider.max)
    }

    /// The colours the person `spec` describes has on this pack: those the spec names,
    /// and for a dye it does not name the colour the dye follows ([`Self::traits`]).
    ///
    /// The pack as it was made is the person a spec describes when it says nothing, so
    /// a colour that is as [`CharacterSpec::default`](crate::CharacterSpec) has it dyes
    /// nothing.
    #[must_use]
    pub fn dyes_of(&self, spec: &crate::CharacterSpec) -> BTreeMap<String, [f32; 3]> {
        let mut dyes = spec.dyes.clone();
        if self.traits.is_empty() {
            return dyes;
        }
        let nobody = crate::CharacterSpec::default();
        for trait_ in &self.traits {
            let PackTrait::Dye { follows, dye } = trait_ else {
                continue;
            };
            let (theirs, made) = (follows.of(spec), follows.of(&nobody));
            let differs = theirs
                .iter()
                .zip(made)
                .any(|(theirs, made)| (theirs - made).abs() > 1e-6);
            if differs && !dyes.contains_key(dye) {
                dyes.insert(dye.clone(), theirs);
            }
        }
        dyes
    }

    /// Checks that each dye has a name of its own and colours materials the pack has.
    fn validate_dyes(&self) -> Result<(), PackError> {
        for (at, dye) in self.dyes.iter().enumerate() {
            let wrong = |why: String| {
                Err(PackError::Malformed(format!(
                    "the dye `{}` {why}",
                    dye.name
                )))
            };
            if dye.name.is_empty() {
                return wrong("needs a name".into());
            }
            if self.dyes[..at].iter().any(|other| other.name == dye.name) {
                return wrong("shares its name with another".into());
            }
            if dye.materials.is_empty() {
                return wrong("colours nothing".into());
            }
            if let Some(lost) = dye.materials.iter().find(|name| {
                !self
                    .materials
                    .iter()
                    .any(|material| material.name == **name)
            }) {
                return wrong(format!("colours `{lost}`, which is no material"));
            }
        }
        Ok(())
    }

    /// What the dyes of a character do to each of the pack's materials, on its body or
    /// on the part `part`: for each name in `dyes`, a dye of the pack or one of its
    /// materials, the linear colour the surfaces drawn in it are to be on average. A
    /// material no dye colours has none.
    ///
    /// The average is taken over the faces drawn in the material, by their area: the
    /// base colour map read across each, times the material's own colour, and where the
    /// material is cut out or blended, by how much of the face is there. It is taken
    /// over what is worn together: the body with what no part is made of, or one part.
    /// There each material of a dye comes to the tint asked for, and the materials are
    /// together as light as the colour asked for, each as light against the others as it
    /// was made: a hem stays lighter than its cloth, and two heads of hair in one dye
    /// each come to the colour asked. A dye named after a material colours that material
    /// in place of the pack's dyes, whatever dye it is also in.
    ///
    /// A black material takes no dye, and a name [`Self::check_dyes`] refuses colours
    /// nothing.
    #[must_use]
    pub fn recolors(
        &self,
        dyes: &BTreeMap<String, [f32; 3]>,
        part: Option<&PackPart>,
    ) -> Vec<Option<Recolor>> {
        let mut recolors = vec![None; self.materials.len()];
        if dyes.is_empty() {
            return recolors;
        }
        let means = self.material_means(part);
        let mean = |(sum, weight): ([f64; 3], f64)| {
            (weight > 0.0).then(|| sum.map(|channel| (channel / weight) as f32))
        };
        // The pack's dyes first, then those named after one material.
        for by_material in [false, true] {
            for (name, wanted) in dyes {
                let materials = self.dyed_by(name, by_material);
                let mut all = ([0.0f64; 3], 0.0f64);
                for &material in &materials {
                    let (of, by) = means[material];
                    all.1 += by;
                    for (sum, of) in all.0.iter_mut().zip(of) {
                        *sum += of;
                    }
                }
                let Some(together) = mean(all).and_then(|made| Recolor::between(made, *wanted))
                else {
                    // None of them is drawn here, or what is drawn is black.
                    continue;
                };
                for &material in &materials {
                    let Some(own) = mean(means[material]) else {
                        continue;
                    };
                    // Its own tint to the tint asked for, and as much lighter as all of
                    // the dye is made.
                    let shift = Recolor::between(own, *wanted).map_or([0.0; 3], |own| own.shift);
                    recolors[material] = Some(Recolor { shift, ..together }.for_one(own));
                }
            }
        }
        recolors
    }

    /// The colour each of the pack's materials is on average as it was made, on its
    /// body or on the part `part`: what a dye of that material is asked for in place of.
    /// None for a material nothing there is drawn in.
    #[must_use]
    pub fn made_colors(&self, part: Option<&PackPart>) -> Vec<Option<[f32; 3]>> {
        self.material_means(part)
            .into_iter()
            .map(|(sum, weight)| {
                (weight > 0.0).then(|| sum.map(|channel| (channel / weight) as f32))
            })
            .collect()
    }

    /// The materials `name` dyes: those of the pack's dye of that name, or with
    /// `by_material` the materials of that name when no dye has it.
    fn dyed_by(&self, name: &str, by_material: bool) -> Vec<usize> {
        let of = |names: &[String]| -> Vec<usize> {
            (0..self.materials.len())
                .filter(|&at| names.contains(&self.materials[at].name))
                .collect()
        };
        match self.dyes.iter().find(|dye| dye.name == name) {
            Some(dye) if !by_material => of(&dye.materials),
            None if by_material => of(&[name.to_owned()]),
            _ => Vec::new(),
        }
    }

    /// Checks the colours a character is given: each name is a dye or a material of the
    /// pack, and each colour is one.
    ///
    /// # Errors
    ///
    /// [`PackError::Malformed`] for a name that is neither a dye nor a material of the
    /// pack, and for a colour that is not a number or is below nought.
    pub fn check_dyes(&self, dyes: &BTreeMap<String, [f32; 3]>) -> Result<(), PackError> {
        for (name, wanted) in dyes {
            if wanted
                .iter()
                .any(|channel| !channel.is_finite() || *channel < 0.0)
            {
                return Err(PackError::Malformed(format!(
                    "the dye `{name}` is given a colour that is no colour: {wanted:?}"
                )));
            }
            if self.dyed_by(name, false).is_empty() && self.dyed_by(name, true).is_empty() {
                let mut known: Vec<&str> = self.dyes.iter().map(|dye| dye.name.as_str()).collect();
                for material in &self.materials {
                    if !known.contains(&material.name.as_str()) {
                        known.push(&material.name);
                    }
                }
                return Err(PackError::Malformed(format!(
                    "`{name}` is no dye and no material of the pack `{}`, which has: {}",
                    self.name,
                    if known.is_empty() {
                        "none".to_owned()
                    } else {
                        known.join(", ")
                    }
                )));
            }
        }
        Ok(())
    }

    /// For each material, the sum of the colours of the surfaces drawn in it on `part`,
    /// or with none on the body and what no part is made of, and what they were weighed
    /// by: see [`Self::recolors`].
    fn material_means(&self, part: Option<&PackPart>) -> Vec<([f64; 3], f64)> {
        let mesh = &self.mesh;
        let mut means = vec![([0.0f64; 3], 0.0f64); self.materials.len()];
        let own = mesh
            .quads
            .iter()
            .zip(&mesh.face_uvs)
            .zip(&mesh.face_materials)
            .filter(|_| part.is_none())
            .map(|((quad, uvs), material)| (quad, uvs, usize::from(*material)));
        let worn = |aux: &&AuxSubmeshTemplate| match (part, self.part_of(&aux.name)) {
            (None, of) => of.is_none(),
            (Some(part), Some(of)) => part.name == of.name,
            (Some(_), None) => false,
        };
        let aux = self.aux_submeshes.iter().filter(worn).flat_map(|aux| {
            let material = aux.material.map_or(usize::MAX, usize::from);
            aux.quads
                .iter()
                .zip(&aux.face_uvs)
                .map(move |(quad, uvs)| (quad, uvs, material))
        });
        let decode: Vec<f32> = (0..256)
            .map(|byte| {
                let c = byte as f32 / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            })
            .collect();
        for (quad, uvs, at) in own.chain(aux) {
            let (Some(material), Some(mean)) = (self.materials.get(at), means.get_mut(at)) else {
                continue;
            };
            let corner = |k: usize| mesh.positions.get(quad[k] as usize).copied();
            let (Some(first), Some(second), Some(third), Some(fourth)) =
                (corner(0), corner(1), corner(2), corner(3))
            else {
                continue;
            };
            let area = f64::from((third - first).cross(fourth - second).length() * 0.5);
            if area <= 0.0 {
                continue;
            }
            let factor = material.base_color;
            let image = material
                .base_color_map
                .and_then(|map| self.images.get(map as usize));
            let Some(image) = image.filter(|image| image.width > 0 && image.height > 0) else {
                for (sum, of) in mean.0.iter_mut().zip(factor) {
                    *sum += f64::from(of) * area;
                }
                mean.1 += area;
                continue;
            };
            let laid_at = |k: usize| {
                mesh.uv_pool
                    .get(uvs[k] as usize)
                    .copied()
                    .unwrap_or_default()
            };
            let corners = [laid_at(0), laid_at(1), laid_at(2), laid_at(3)];
            let laid = material.uv_transform;
            // The face read at its middle and midway to each corner.
            for (along, across) in [
                (0.5, 0.5),
                (0.25, 0.25),
                (0.75, 0.25),
                (0.75, 0.75),
                (0.25, 0.75),
            ] {
                let at = corners[0]
                    .lerp(corners[1], along)
                    .lerp(corners[3].lerp(corners[2], along), across);
                let u = laid[0] * at.x + laid[2] * at.y + laid[4];
                let v = laid[1] * at.x + laid[3] * at.y + laid[5];
                let Some(texel) = image.texel(u, v) else {
                    continue;
                };
                let seen = match material.alpha {
                    PackAlpha::Opaque => 1.0,
                    PackAlpha::Mask(_) | PackAlpha::Blend => f32::from(texel[3]) / 255.0,
                };
                let weight = f64::from(seen) * area / 5.0;
                for channel in 0..3 {
                    let read = if image.srgb {
                        decode[usize::from(texel[channel])]
                    } else {
                        f32::from(texel[channel]) / 255.0
                    };
                    mean.0[channel] += f64::from(read * factor[channel]) * weight;
                }
                mean.1 += weight;
            }
        }
        means
    }

    /// The part the auxiliary submesh called `mesh` belongs to, if it is one that is put
    /// on and taken off.
    #[must_use]
    pub fn part_of(&self, mesh: &str) -> Option<&PackPart> {
        self.parts
            .iter()
            .find(|part| part.meshes.iter().any(|name| name == mesh))
    }

    /// The part called `name`.
    #[must_use]
    pub fn part(&self, name: &str) -> Option<&PackPart> {
        self.parts.iter().find(|part| part.name == name)
    }

    /// The parts a character of this pack wears: those called `asked`, or with none
    /// asked for the first the pack declares for each slot. They come in the order they
    /// are put on, what lies on the skin first.
    ///
    /// # Errors
    ///
    /// [`PackError::Malformed`] for a name that is no part of the pack, and for two parts
    /// worn in one slot.
    pub fn worn<S: AsRef<str>>(&self, asked: &[S]) -> Result<Vec<&PackPart>, PackError> {
        let mut worn: Vec<&PackPart> = Vec::new();
        if asked.is_empty() {
            for part in &self.parts {
                if !worn.iter().any(|other| other.slot == part.slot) {
                    worn.push(part);
                }
            }
        }
        for name in asked {
            let name = name.as_ref();
            let Some(part) = self.part(name) else {
                let known: Vec<&str> = self.parts.iter().map(|part| part.name.as_str()).collect();
                return Err(PackError::Malformed(format!(
                    "`{name}` is no part of the pack `{}`, whose parts are: {}",
                    self.name,
                    if known.is_empty() {
                        "none".to_owned()
                    } else {
                        known.join(", ")
                    }
                )));
            };
            if let Some(other) = worn.iter().find(|other| other.slot == part.slot) {
                return Err(PackError::Malformed(format!(
                    "`{name}` and `{}` are both worn in the slot `{}`",
                    other.name, part.slot
                )));
            }
            worn.push(part);
        }
        worn.sort_by_key(|part| part.layer);
        Ok(worn)
    }

    /// Whether the pack has `ability`: what a step of the cook asks of a body before it
    /// works on it. No step asks where a pack came from.
    #[must_use]
    pub fn has(&self, ability: PackAbility) -> bool {
        match ability {
            PackAbility::HumanoidRegions => self.has_humanoid_regions(),
            PackAbility::HeadSeam => self.head_swap.is_some(),
            PackAbility::FigureShapes | PackAbility::GeneratedFace => self.is_drawn_generated(),
            PackAbility::Measures => {
                self.is_drawn_generated()
                    || (self.has_humanoid_regions()
                        && MEASURED_BY.iter().all(|role| {
                            self.bones
                                .iter()
                                .any(|bone| bone.role.as_ref() == Some(role))
                        }))
            }
        }
    }

    /// `Ok` when the pack has `ability`, and otherwise what it lacks, in words a refusal
    /// can end with.
    ///
    /// # Errors
    ///
    /// [`PackAbility::lacking`] of `ability` when the pack does not have it.
    pub fn needs(&self, ability: PackAbility) -> Result<(), &'static str> {
        if self.has(ability) {
            Ok(())
        } else {
            Err(ability.lacking())
        }
    }

    /// Whether the pack is drawn in what the cook generates for it: it brings no
    /// materials of its own, and says where its head leaves its body. Skin, a face and
    /// hair are made for such a pack, on the shapes of the library's figure.
    fn is_drawn_generated(&self) -> bool {
        self.materials.is_empty() && self.head_swap.is_some()
    }

    /// Whether every face of the body is in a region that is one of the 24 humanoid
    /// [`BodyRegion`]s.
    #[must_use]
    pub fn has_humanoid_regions(&self) -> bool {
        let ids = &self.mesh.face_region_ids;
        if ids.is_empty() {
            return true;
        }
        ids.iter().all(|&id| {
            self.regions
                .get(usize::from(id))
                .is_some_and(|region| region.legacy.is_some())
        })
    }

    /// The size of the pack's figure in its own units: the height of the body's vertices.
    #[must_use]
    pub fn figure_height(&self) -> f32 {
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        for quad in &self.mesh.quads {
            for &v in quad {
                if let Some(p) = self.mesh.positions.get(v as usize) {
                    low = low.min(p.y);
                    high = high.max(p.y);
                }
            }
        }
        if high > low { high - low } else { 0.0 }
    }

    /// Look up a pack region index by name.
    #[must_use]
    pub fn region_index(&self, name: &str) -> Option<u16> {
        self.regions
            .iter()
            .position(|r| r.name == name)
            .map(|i| i as u16)
    }

    /// Look up a bone index by semantic [`BoneRole`].
    #[must_use]
    pub fn bone_by_role(&self, role: &BoneRole) -> Option<u16> {
        self.bones
            .iter()
            .position(|b| b.role.as_ref() == Some(role))
            .map(|i| i as u16)
    }

    /// Evaluate a pack-declared named landmark on `positions`, if present.
    #[must_use]
    pub fn landmark(&self, name: &str, positions: &[Vec3]) -> Option<Vec3> {
        self.landmarks
            .get(name)
            .map(|rule| rule.evaluate(positions))
    }

    /// Verify every index bound, array length, float finiteness, bone hierarchy
    /// acyclicity, and region/morph/aux invariant.
    #[allow(clippy::too_many_lines)]
    pub fn validate(&self) -> Result<(), PackError> {
        self.validate_sways()?;
        self.validate_parts()?;
        self.validate_dyes()?;
        self.validate_traits()?;
        self.validate_reshapes()?;
        self.validate_face()?;
        let m = &self.mesh;
        let v_count = m.positions.len();
        let q_count = m.quads.len();

        if m.uvs.len() != v_count
            || m.joint_indices.len() != v_count
            || m.joint_weights.len() != v_count
            || (!m.normals.is_empty() && m.normals.len() != v_count)
            || (!m.colors.is_empty() && m.colors.len() != v_count)
        {
            return Err(PackError::Malformed(
                "canonical mesh vertex attribute arrays have unequal lengths".into(),
            ));
        }
        if m.normals.iter().any(|normal| !normal.is_finite())
            || m.colors
                .iter()
                .flatten()
                .any(|channel| !channel.is_finite())
        {
            return Err(PackError::Malformed(
                "a vertex normal or colour of the canonical mesh is not a number".into(),
            ));
        }
        if m.face_regions.len() != q_count {
            return Err(PackError::Malformed(
                "quad count does not match face_regions count".into(),
            ));
        }
        if !m.face_region_ids.is_empty() && m.face_region_ids.len() != q_count {
            return Err(PackError::Malformed(
                "quad count does not match face_region_ids count".into(),
            ));
        }
        if !m.face_uvs.is_empty() && m.face_uvs.len() != q_count {
            return Err(PackError::Malformed(
                "quad count does not match face_uvs count".into(),
            ));
        }
        if !m.face_materials.is_empty() && m.face_materials.len() != q_count {
            return Err(PackError::Malformed(
                "quad count does not match face_materials count".into(),
            ));
        }
        if let Some(&material) = m
            .face_materials
            .iter()
            .find(|&&material| usize::from(material) >= self.materials.len())
        {
            return Err(PackError::Malformed(format!(
                "face_materials names material {material} of {}",
                self.materials.len()
            )));
        }
        for material in &self.materials {
            if let Some(iris) = material.iris {
                let colour = material
                    .base_color_map
                    .and_then(|index| self.images.get(index as usize));
                if material.skin
                    || material.hair
                    || !colour.is_some_and(|map| map.srgb && iris.fits(map))
                {
                    return Err(PackError::Malformed(format!(
                        "iris of {} needs a colour map containing the entire iris",
                        material.name
                    )));
                }
            }
            if material.complexion.is_some_and(|f| {
                !material.skin
                    || !f.valid()
                    || material.base_color_map.is_none()
                    || !is_uv_identity(&material.uv_transform)
            }) {
                return Err(PackError::Malformed(format!(
                    "material {} needs skin, measured landmarks and a base colour map with untransformed UVs for complexion",
                    material.name
                )));
            }
            if let Some(map) = material
                .maps()
                .into_iter()
                .flatten()
                .find(|&map| map as usize >= self.images.len())
            {
                return Err(PackError::Malformed(format!(
                    "material {} reads image {map} of {}",
                    material.name,
                    self.images.len()
                )));
            }
            let factors = material
                .base_color
                .iter()
                .chain(&material.emissive)
                .chain([&material.metallic, &material.roughness]);
            if factors.into_iter().any(|value| !value.is_finite()) {
                return Err(PackError::Malformed(format!(
                    "material {} has a non-finite factor",
                    material.name
                )));
            }
        }
        for image in &self.images {
            let texels = u64::from(image.width) * u64::from(image.height) * 4;
            if image.width == 0 || image.height == 0 || texels != image.rgba.len() as u64 {
                return Err(PackError::Malformed(format!(
                    "image {} is {}x{} with {} bytes",
                    image.name,
                    image.width,
                    image.height,
                    image.rgba.len()
                )));
            }
        }
        if self.regions.len() > MAX_REGIONS {
            return Err(PackError::Malformed(format!(
                "region count {} exceeds MAX_REGIONS ({MAX_REGIONS})",
                self.regions.len()
            )));
        }
        if self.bones.len() > MAX_JOINTS {
            return Err(PackError::Malformed(format!(
                "bone count {} exceeds MAX_JOINTS ({MAX_JOINTS})",
                self.bones.len()
            )));
        }

        // Finite vertex data & valid joint indices.
        let b_count = self.bones.len();
        for (i, &p) in m.positions.iter().enumerate() {
            if !p.is_finite() {
                return Err(PackError::Malformed(format!("non-finite position at {i}")));
            }
        }
        for (i, &uv) in m.uvs.iter().enumerate() {
            if !uv.is_finite() {
                return Err(PackError::Malformed(format!("non-finite uv at {i}")));
            }
        }
        for (i, &uv) in m.uv_pool.iter().enumerate() {
            if !uv.is_finite() {
                return Err(PackError::Malformed(format!("non-finite uv_pool at {i}")));
            }
        }
        for (i, (&ji, &jw)) in m.joint_indices.iter().zip(&m.joint_weights).enumerate() {
            for k in 0..4 {
                if !jw[k].is_finite() {
                    return Err(PackError::Malformed(format!(
                        "non-finite joint weight at vertex {i}"
                    )));
                }
                if jw[k] > 0.0 && b_count > 0 && usize::from(ji[k]) >= b_count {
                    return Err(PackError::Malformed(format!(
                        "joint index {} out of range ({b_count}) at vertex {i}",
                        ji[k]
                    )));
                }
            }
        }
        for (fi, &q) in m.quads.iter().enumerate() {
            for &vi in &q {
                if (vi as usize) >= v_count {
                    return Err(PackError::Malformed(format!(
                        "quad {fi} references vertex {vi} >= {v_count}"
                    )));
                }
            }
        }
        for (fi, &fq) in m.face_uvs.iter().enumerate() {
            for &ui in &fq {
                if (ui as usize) >= m.uv_pool.len() {
                    return Err(PackError::Malformed(format!(
                        "face_uvs[{fi}] references uv {ui} >= {}",
                        m.uv_pool.len()
                    )));
                }
            }
        }
        if !self.regions.is_empty() {
            for (fi, &rid) in m.face_region_ids.iter().enumerate() {
                if usize::from(rid) >= self.regions.len() {
                    return Err(PackError::Malformed(format!(
                        "face_region_ids[{fi}] = {rid} >= {}",
                        self.regions.len()
                    )));
                }
            }
        }

        // Bones: topological parent-before-child order guarantees acyclicity and valid parents.
        for (bi, bone) in self.bones.iter().enumerate() {
            if let Some(p) = bone.parent
                && usize::from(p) >= bi
            {
                return Err(PackError::Malformed(format!(
                    "bone {bi} ({}) has invalid or non-topological parent {p}",
                    bone.name
                )));
            }
            if !bone.world_bind_rotation.is_finite()
                || bone.world_bind_rotation.length_squared() < 1e-6
            {
                return Err(PackError::Malformed(format!(
                    "bone {bi} ({}) has invalid bind rotation",
                    bone.name
                )));
            }
            if let Some(tw) = bone.twist
                && (usize::from(tw.source_bone) >= b_count || !tw.weight.is_finite())
            {
                return Err(PackError::Malformed(format!(
                    "bone {bi} ({}) has invalid twist driver",
                    bone.name
                )));
            }
            validate_landmark(&bone.head, v_count, "bone.head")?;
            validate_landmark(&bone.tail, v_count, "bone.tail")?;
        }

        // Morphs
        for morph in &self.morphs {
            if !morph.scale.is_finite() || morph.scale < 0.0 {
                return Err(PackError::Malformed(format!(
                    "morph {} has invalid scale {}",
                    morph.name, morph.scale
                )));
            }
            for &d in &morph.deltas {
                if (d.vertex as usize) >= v_count {
                    return Err(PackError::Malformed(format!(
                        "morph {} references vertex {} >= {v_count}",
                        morph.name, d.vertex
                    )));
                }
            }
        }

        // Sockets
        for sock in &self.sockets {
            if b_count > 0 && usize::from(sock.parent_bone) >= b_count {
                return Err(PackError::Malformed(format!(
                    "socket {} parent_bone {} >= {b_count}",
                    sock.name, sock.parent_bone
                )));
            }
            validate_landmark(&sock.origin, v_count, "socket.origin")?;
            validate_landmark(&sock.frame.forward_target, v_count, "socket.forward_target")?;
            if !sock.frame.up_hint.is_finite() {
                return Err(PackError::Malformed(format!(
                    "socket {} has non-finite up_hint",
                    sock.name
                )));
            }
        }

        // Colliders
        for col in &self.colliders {
            if b_count > 0 && usize::from(col.bone) >= b_count {
                return Err(PackError::Malformed(format!(
                    "collider {} bone {} >= {b_count}",
                    col.name, col.bone
                )));
            }
            for &v in &col.sample_vertices {
                if (v as usize) >= v_count {
                    return Err(PackError::Malformed(format!(
                        "collider {} references vertex {v} >= {v_count}",
                        col.name
                    )));
                }
            }
        }

        // Eyes
        if let Some(eyes) = &self.eyes {
            for (ei, eye) in eyes.iter().enumerate() {
                if b_count > 0 && usize::from(eye.bone) >= b_count {
                    return Err(PackError::Malformed(format!(
                        "eye[{ei}] bone {} >= {b_count}",
                        eye.bone
                    )));
                }
                for &v in &eye.vertices {
                    if (v as usize) >= v_count {
                        return Err(PackError::Malformed(format!(
                            "eye[{ei}] references vertex {v} >= {v_count}"
                        )));
                    }
                }
            }
        }

        // Auxiliary submeshes
        for aux in &self.aux_submeshes {
            if let Some(b) = aux.default_bone
                && b_count > 0
                && usize::from(b) >= b_count
            {
                return Err(PackError::Malformed(format!(
                    "aux {} default_bone {b} >= {b_count}",
                    aux.name
                )));
            }
            if let Some(material) = aux.material
                && usize::from(material) >= self.materials.len()
            {
                return Err(PackError::Malformed(format!(
                    "aux {} names material {material} of {}",
                    aux.name,
                    self.materials.len()
                )));
            }
            if !aux.face_uvs.is_empty() && aux.face_uvs.len() != aux.quads.len() {
                return Err(PackError::Malformed(format!(
                    "aux {} face_uvs length mismatch",
                    aux.name
                )));
            }
            for &q in &aux.quads {
                for &vi in &q {
                    if (vi as usize) >= v_count {
                        return Err(PackError::Malformed(format!(
                            "aux {} references vertex {vi} >= {v_count}",
                            aux.name
                        )));
                    }
                }
            }
            for &fq in &aux.face_uvs {
                for &ui in &fq {
                    if (ui as usize) >= m.uv_pool.len() {
                        return Err(PackError::Malformed(format!(
                            "aux {} face_uvs references uv {ui} >= {}",
                            aux.name,
                            m.uv_pool.len()
                        )));
                    }
                }
            }
        }

        // Named landmarks
        for (name, rule) in &self.landmarks {
            validate_landmark(rule, v_count, name)?;
        }

        Ok(())
    }
}

fn validate_landmark(rule: &LandmarkRule, v_count: usize, label: &str) -> Result<(), PackError> {
    if !rule.offset.is_finite() {
        return Err(PackError::Malformed(format!(
            "landmark {label} has non-finite offset"
        )));
    }
    for &v in &rule.vertices {
        if (v as usize) >= v_count {
            return Err(PackError::Malformed(format!(
                "landmark {label} references vertex {v} >= {v_count}"
            )));
        }
    }
    Ok(())
}

/// Landmark rule computing an eyeball's deformed center and radius.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EyeTemplate {
    /// Parent skeleton bone index (typically `eye_l`/`eye_r` or `head`).
    pub bone: u16,
    /// Canonical vertex indices belonging to the eyeball helper sphere.
    pub vertices: Vec<u32>,
}

/// Auxiliary anatomical submesh sharing `CanonicalMesh::positions` (teeth,
/// tongue, horns, claws, eyes).
#[derive(Clone, Debug)]
pub struct AuxSubmeshTemplate {
    /// Submesh name (e.g. `"teeth"`, `"tongue"`, `"eye_l"`, `"eye_r"`).
    pub name: String,
    /// Material key (e.g. `"anatomy:teeth"`, `"anatomy:tongue"`).
    pub material_key: String,
    /// Quad indices referencing `CanonicalMesh::positions`.
    pub quads: Vec<[u32; 4]>,
    /// Optional per-quad corner indices into `CanonicalMesh::uv_pool` (preserves UV seams).
    pub face_uvs: Vec<[u32; 4]>,
    /// Default fallback bone when vertex weights sum to zero (`None` falls back to `Head` or `0`).
    pub default_bone: Option<u16>,
    /// Optional Z recess in metres (e.g. `0.002` for closed-mouth teeth clearance).
    pub recess_z: f32,
    /// PBR fallback material properties.
    pub fallback: PbrFallback,
    /// Whether runtime expression morph targets transfer onto this submesh.
    pub morph_policy: AuxMorphPolicy,
    /// The pack material it is drawn with, an index into [`BodyPack::materials`]. `None`
    /// draws it from `material_key` and `fallback`, as the canonical pack's teeth are.
    pub material: Option<u16>,
}

impl AuxSubmeshTemplate {
    /// Create an auxiliary submesh with explicit material fallback and defaults
    /// for recess/morph policy.
    pub fn simple(
        name: impl Into<String>,
        material_key: impl Into<String>,
        quads: Vec<[u32; 4]>,
    ) -> Self {
        let name = name.into();
        let is_teeth = name.contains("teeth");
        Self {
            name,
            material_key: material_key.into(),
            quads,
            face_uvs: Vec::new(),
            default_bone: None,
            recess_z: if is_teeth { 0.002 } else { 0.0 },
            fallback: if is_teeth {
                PbrFallback {
                    base_color: [0.78, 0.70, 0.50, 1.0],
                    metallic: 0.0,
                    roughness: 0.16,
                    ior: 1.5,
                    clearcoat: 0.65,
                    clearcoat_roughness: 0.08,
                }
            } else {
                PbrFallback {
                    base_color: [0.46, 0.16, 0.15, 1.0],
                    metallic: 0.0,
                    roughness: 0.28,
                    ior: 1.4,
                    clearcoat: 0.45,
                    clearcoat_roughness: 0.14,
                }
            },
            morph_policy: AuxMorphPolicy::PackMatched,
            material: None,
        }
    }
}

/// Canonical neutral base cage (topology shared by all morphs and garments).
#[derive(Clone, Debug)]
pub struct CanonicalMesh {
    /// Neutral rest positions (Y-up, +Z forward, metres; feet at `y = 0`).
    pub positions: Vec<Vec3>,
    /// Per-vertex fallback UV0 coordinates (one per topological vertex).
    pub uvs: Vec<Vec2>,
    /// Split-seam UV pool (non-empty for `.bodypack` v3 packs; preserves UV
    /// seams cleanly without cross-island smearing).
    pub uv_pool: Vec<Vec2>,
    /// Per-quad corner indices into [`Self::uv_pool`]. Empty only on legacy v2
    /// packs that had 1 UV per vertex.
    pub face_uvs: Vec<[u32; 4]>,
    /// Quad indices (`[a, b, c, d]`, CCW). Degenerate quads (`c == d`) are triangles.
    pub quads: Vec<[u32; 4]>,
    /// Standard humanoid [`BodyRegion`] tag per quad face (legacy / humanoid convenience).
    pub face_regions: Vec<BodyRegion>,
    /// Pack-declared region index per quad face (indexes `BodyPack::regions`).
    pub face_region_ids: Vec<u16>,
    /// Per-vertex skinning joint indices (up to 4 influences).
    pub joint_indices: Vec<[u16; 4]>,
    /// Per-vertex skinning joint weights (normalized to sum to 1.0).
    pub joint_weights: Vec<[f32; 4]>,
    /// The [`BodyPack::materials`] index of each quad face. Empty for a pack drawn in the
    /// library's human skin.
    pub face_materials: Vec<u16>,
    /// The normals a pack's source drew its auxiliary parts with, one a vertex, where
    /// they are not the ones its faces give: hair cards lit as the scalp under them. A
    /// vertex left at zero has its normal worked out from the faces round it, as every
    /// vertex has when this is empty.
    pub normals: Vec<Vec3>,
    /// Vertex colours, linear with alpha, one a vertex: a material's base colour is
    /// multiplied by them. Empty for a pack with none.
    pub colors: Vec<[f32; 4]>,
}

/// Semantic category of a morph target.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MorphCategory {
    /// Baked once on CPU during character generation (phenotypes, facial sculpt).
    Identity = 0,
    /// Preserved as live GPU / glTF runtime morph target (`ARKit` / facial shapes).
    Expression = 1,
    /// Pose-space corrective shape (shoulders, elbows, knees, hips).
    Corrective = 2,
}

impl MorphCategory {
    fn from_u8(v: u8) -> Result<Self, PackError> {
        match v {
            0 => Ok(Self::Identity),
            1 => Ok(Self::Expression),
            2 => Ok(Self::Corrective),
            other => Err(PackError::Malformed(format!(
                "invalid morph category {other}"
            ))),
        }
    }
}

/// Quantized sparse vertex displacement (`dx = d[0] * scale / 32767.0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SparseDelta {
    /// Index into `CanonicalMesh::positions`.
    pub vertex: u32,
    /// Signed 16-bit quantized displacement along XYZ.
    pub d: [i16; 3],
}

/// One named sparse morph target.
#[derive(Clone, Debug)]
pub struct MorphTargetDef {
    /// Canonical name (e.g. `"phenotype.weight"`, `"jawOpen"`).
    pub name: String,
    /// Whether this target is baked at generation time or kept live at runtime.
    pub category: MorphCategory,
    /// Peak displacement magnitude in metres corresponding to `i16::MAX`.
    pub scale: f32,
    /// Non-zero vertex displacements.
    pub deltas: Vec<SparseDelta>,
}

impl MorphTargetDef {
    /// Quantize dense vertex deltas into a compact [`MorphTargetDef`], skipping
    /// any non-finite inputs cleanly so NaN/Inf deltas never corrupt the target.
    pub fn from_dense(
        name: impl Into<String>,
        category: MorphCategory,
        dense_deltas: &[Vec3],
        epsilon: f32,
    ) -> Self {
        let mut max_abs = 0.0_f32;
        for &d in dense_deltas {
            if !d.is_finite() {
                continue;
            }
            max_abs = max_abs.max(d.x.abs()).max(d.y.abs()).max(d.z.abs());
        }
        let scale = if max_abs > epsilon { max_abs } else { 1.0 };
        let inv = f32::from(i16::MAX) / scale;
        let mut deltas = Vec::new();
        for (idx, &d) in dense_deltas.iter().enumerate() {
            if d.is_finite() && d.length_squared() > epsilon * epsilon {
                let qx = (d.x * inv).round().clamp(-32767.0, 32767.0) as i16;
                let qy = (d.y * inv).round().clamp(-32767.0, 32767.0) as i16;
                let qz = (d.z * inv).round().clamp(-32767.0, 32767.0) as i16;
                if qx != 0 || qy != 0 || qz != 0 {
                    deltas.push(SparseDelta {
                        vertex: idx as u32,
                        d: [qx, qy, qz],
                    });
                }
            }
        }
        Self {
            name: name.into(),
            category,
            scale,
            deltas,
        }
    }

    /// Decode one sparse delta back to a metres-space [`Vec3`].
    #[inline]
    pub fn decode_delta(&self, delta: SparseDelta) -> Vec3 {
        let factor = self.scale / f32::from(i16::MAX);
        Vec3::new(
            f32::from(delta.d[0]) * factor,
            f32::from(delta.d[1]) * factor,
            f32::from(delta.d[2]) * factor,
        )
    }
}

/// Rule computing a 3D landmark position from deformed mesh vertices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LandmarkRule {
    /// Canonical vertex indices averaged to locate the landmark.
    pub vertices: Vec<u32>,
    /// Optional fixed offset (metres) added after averaging.
    #[serde(default)]
    pub offset: Vec3,
}

impl LandmarkRule {
    /// Mean position of the referenced vertices plus `offset`.
    pub fn evaluate(&self, positions: &[Vec3]) -> Vec3 {
        self.evaluate_scaled(positions, 1.0)
    }

    /// Mean position of the referenced vertices plus `offset` taken `scale` times: the
    /// landmark on a mesh `scale` times the pack's own size, as the height policy makes
    /// it, where the offset was authored at the pack's size.
    pub fn evaluate_scaled(&self, positions: &[Vec3], scale: f32) -> Vec3 {
        let offset = self.offset * scale;
        if self.vertices.is_empty() {
            return offset;
        }
        let mut sum = Vec3::ZERO;
        let mut count = 0u32;
        for &v in &self.vertices {
            if let Some(&p) = positions.get(v as usize) {
                sum += p;
                count += 1;
            }
        }
        if count == 0 {
            offset
        } else {
            sum / (count as f32) + offset
        }
    }
}

/// Template describing one bone in the auto-fitted skeleton.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoneTemplate {
    /// Bone name (e.g. `"pelvis"`, `"spine_01"`, `"tail_01"`).
    pub name: String,
    /// Parent bone index (`None` for root; must be `< bone_index`).
    pub parent: Option<u16>,
    /// Landmark rule computing the joint head (pivot) position.
    pub head: LandmarkRule,
    /// Landmark rule computing the joint tail (used for bone length & colliders).
    pub tail: LandmarkRule,
    /// World-space rest-pose orientation of this bone (`Quat::IDENTITY` for
    /// axis-aligned bind rigs; non-identity for Mixamo/Rigify/UE/VRM/glTF rigs).
    #[serde(default = "default_identity_quat")]
    pub world_bind_rotation: Quat,
    /// Optional semantic role for retargeting, IK, look-at, and accessories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<BoneRole>,
    /// Optional twist-bone driver rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist: Option<TwistDriver>,
}

fn default_identity_quat() -> Quat {
    Quat::IDENTITY
}

/// Canonical humanoid equipment attachment socket identifiers.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SocketId {
    /// Right-hand weapon / tool grip.
    HandGripR = 0,
    /// Left-hand weapon / off-hand grip.
    HandGripL = 1,
    /// Left forearm shield strap mount.
    ForearmShieldL = 2,
    /// Right forearm buckler/bracer mount.
    ForearmShieldR = 3,
    /// Primary back weapon / scabbard mount.
    BackPrimary = 4,
    /// Secondary crossed back weapon mount.
    BackSecondary = 5,
    /// Backpack / cloak clasp center on upper back.
    BackPack = 6,
    /// Left hip scabbard / pouch.
    HipLeft = 7,
    /// Right hip scabbard / pouch.
    HipRight = 8,
    /// Front belt buckle / sporran.
    BeltFront = 9,
    /// Rear belt pouch / quiver.
    BeltBack = 10,
    /// Head crown / helmet / hat anchor.
    HeadCrown = 11,
    /// Face visor / glasses bridge.
    FaceVisor = 12,
    /// Neck amulet / collar clasp.
    NeckPendant = 13,
    /// Left shoulder pauldron / mantle anchor.
    ShoulderL = 14,
    /// Right shoulder pauldron / mantle anchor.
    ShoulderR = 15,
    /// Front chest emblem / brooch.
    ChestEmblem = 16,
}

impl SocketId {
    /// All 17 standard humanoid socket IDs.
    pub const ALL: [Self; 17] = [
        Self::HandGripR,
        Self::HandGripL,
        Self::ForearmShieldL,
        Self::ForearmShieldR,
        Self::BackPrimary,
        Self::BackSecondary,
        Self::BackPack,
        Self::HipLeft,
        Self::HipRight,
        Self::BeltFront,
        Self::BeltBack,
        Self::HeadCrown,
        Self::FaceVisor,
        Self::NeckPendant,
        Self::ShoulderL,
        Self::ShoulderR,
        Self::ChestEmblem,
    ];

    /// Convert raw `u8` tag into a [`SocketId`].
    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(usize::from(v)).copied()
    }

    /// Look up a standard [`SocketId`] by its canonical node name (with or
    /// without `"socket_"` prefix).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let bare = name.strip_prefix("socket_").unwrap_or(name);
        Self::ALL.into_iter().find(|id| {
            id.node_name() == name || id.node_name().strip_prefix("socket_") == Some(bare)
        })
    }

    /// Canonical glTF/Bevy node name for this socket.
    pub const fn node_name(self) -> &'static str {
        match self {
            Self::HandGripR => "socket_hand_grip_r",
            Self::HandGripL => "socket_hand_grip_l",
            Self::ForearmShieldL => "socket_forearm_shield_l",
            Self::ForearmShieldR => "socket_forearm_shield_r",
            Self::BackPrimary => "socket_back_primary",
            Self::BackSecondary => "socket_back_secondary",
            Self::BackPack => "socket_backpack",
            Self::HipLeft => "socket_hip_l",
            Self::HipRight => "socket_hip_r",
            Self::BeltFront => "socket_belt_front",
            Self::BeltBack => "socket_belt_back",
            Self::HeadCrown => "socket_head_crown",
            Self::FaceVisor => "socket_face_visor",
            Self::NeckPendant => "socket_neck_pendant",
            Self::ShoulderL => "socket_shoulder_l",
            Self::ShoulderR => "socket_shoulder_r",
            Self::ChestEmblem => "socket_chest_emblem",
        }
    }
}

/// Orientation rule for a socket frame computed from body landmarks.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FrameRule {
    /// Forward (+Z) hint landmark (direction from origin to this landmark).
    pub forward_target: LandmarkRule,
    /// Up (+Y) hint vector in character space.
    pub up_hint: Vec3,
}

/// Template defining one landmark-anchored rigid attachment socket (either a
/// standard humanoid [`SocketId`] or any custom pack-declared socket name).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SocketTemplate {
    /// Pack-unique socket name (e.g. `"socket_hand_grip_r"`, `"socket_horn_l"`).
    pub name: String,
    /// Optional standard humanoid [`SocketId`] alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<SocketId>,
    /// Skeleton bone index this socket attaches to.
    pub parent_bone: u16,
    /// Surface/joint landmark computing the socket's rest-pose world origin.
    pub origin: LandmarkRule,
    /// Orientation basis rule.
    pub frame: FrameRule,
}

impl SocketTemplate {
    /// Construct a socket template for a standard humanoid [`SocketId`].
    pub fn standard(
        id: SocketId,
        parent_bone: u16,
        origin: LandmarkRule,
        frame: FrameRule,
    ) -> Self {
        Self {
            name: id.node_name().to_owned(),
            id: Some(id),
            parent_bone,
            origin,
            frame,
        }
    }

    /// Construct an arbitrary pack-declared named socket template.
    pub fn named(
        name: impl Into<String>,
        parent_bone: u16,
        origin: LandmarkRule,
        frame: FrameRule,
    ) -> Self {
        let name = name.into();
        let id = SocketId::from_name(&name);
        Self {
            name,
            id,
            parent_bone,
            origin,
            frame,
        }
    }
}

/// The bones the wardrobe measures a body by and skins a garment to.
const MEASURED_BY: [BoneRole; 18] = [
    BoneRole::Pelvis,
    BoneRole::Spine(0),
    BoneRole::Spine(2),
    BoneRole::Neck(0),
    BoneRole::Head,
    BoneRole::UpperArmLeft,
    BoneRole::UpperArmRight,
    BoneRole::LowerArmLeft,
    BoneRole::LowerArmRight,
    BoneRole::HandLeft,
    BoneRole::HandRight,
    BoneRole::ThighLeft,
    BoneRole::ThighRight,
    BoneRole::CalfLeft,
    BoneRole::CalfRight,
    BoneRole::FootLeft,
    BoneRole::FootRight,
    BoneRole::Spine(1),
];

/// Something a step of the cook asks of a [`BodyPack`] before it works on it. A pack
/// says what it has with [`BodyPack::has`], whether it is the library's own body or a
/// character brought from a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackAbility {
    /// Every face of the skin is in one of the 24 humanoid [`BodyRegion`]s, so what is
    /// worn can hide the skin under it and a socket can be placed on the surface.
    HumanoidRegions,
    /// The pack says where its head and neck leave its body ([`BodyPack::head_swap`]),
    /// so a head can be cooked apart from the body and another put in its place.
    HeadSeam,
    /// The pack carries the shapes the library's figure controls move: weight, muscle,
    /// age and the rest of a [`crate::Phenotype`], and the seeded asymmetry. A pack
    /// that brings no materials of its own and has a [`Self::HeadSeam`] is that figure.
    FigureShapes,
    /// The pack's face is one the cook gives eyes, lashes, brows, teeth and grown hair,
    /// and whose expressions a detail may leave out: that of a pack that brings no
    /// materials of its own and has a [`Self::HeadSeam`]. A pack with materials has its
    /// own face in them.
    GeneratedFace,
    /// The pack has the measures the wardrobe's patterns are cut to: its skin in the
    /// humanoid regions, and a pelvis, a spine, a neck, a head, arms and legs among its
    /// bones' roles, whatever the bones are called.
    Measures,
}

impl PackAbility {
    /// What a pack without this lacks, in words a refusal can end with.
    #[must_use]
    pub const fn lacking(self) -> &'static str {
        match self {
            Self::HumanoidRegions => {
                "its skin is not in the humanoid regions: its skeleton has no pelvis, arms \
                 and legs to give them, or its manifest names regions of its own"
            }
            Self::HeadSeam => {
                "it does not say where its head and neck leave its body, so its head is \
                 part of its body, which `cook_body` cooks whole"
            }
            Self::FigureShapes => "it does not carry the shapes of the library's figure",
            Self::GeneratedFace => "its face is its own, with nothing generated on it",
            Self::Measures => {
                "it does not have the measures the wardrobe's garments are cut to, a skin in \
                 the humanoid regions on a skeleton with a trunk and limbs; it wears the \
                 parts its own pack declares"
            }
        }
    }
}

/// Template defining an auto-fitted body capsule collider along a bone segment.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ColliderTemplate {
    /// Human-readable collider name (e.g. `"torso_upper"`, `"thigh_l"`).
    pub name: String,
    /// Parent skeleton bone index.
    pub bone: u16,
    /// Vertices sampled around the segment to measure deformed body radius.
    pub sample_vertices: Vec<u32>,
}

// ============================================================================
// Binary Serialization (`.bodypack` v3 + hardened legacy v2 reader)
// ============================================================================

/// RON manifest embedded at the start of a `.bodypack` v3 payload.
#[derive(Serialize, Deserialize)]
struct PackManifestV3 {
    name: String,
    license: String,
    #[serde(default)]
    regions: Vec<RegionDef>,
    #[serde(default)]
    bones: Vec<BoneTemplate>,
    #[serde(default)]
    sockets: Vec<SocketTemplate>,
    #[serde(default)]
    colliders: Vec<ColliderTemplate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    eyes: Option<[EyeTemplate; 2]>,
    #[serde(default)]
    landmarks: BTreeMap<String, LandmarkRule>,
    #[serde(default)]
    sliders: Vec<SliderDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head_swap: Option<HeadSwapSpec>,
    #[serde(default)]
    height_policy: HeightPolicy,
    #[serde(default)]
    morphs: Vec<MorphMetaV3>,
    #[serde(default)]
    aux_submeshes: Vec<AuxMetaV3>,
    #[serde(default)]
    materials: Vec<PackMaterial>,
    #[serde(default)]
    images: Vec<ImageMetaV3>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sways: Vec<PackSway>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parts: Vec<PackPart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dyes: Vec<PackDye>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    traits: Vec<PackTrait>,
    /// Whether the table ends with a normal a vertex, and then a colour a vertex. A pack
    /// written before it had either says nothing and reads as it did.
    #[serde(default, skip_serializing_if = "is_false")]
    vertex_normals: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    vertex_colors: bool,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes the field by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Serialize, Deserialize)]
struct ImageMetaV3 {
    name: String,
    width: u32,
    height: u32,
    srgb: bool,
    repeat_u: bool,
    repeat_v: bool,
}

#[derive(Serialize, Deserialize)]
struct MorphMetaV3 {
    name: String,
    category: MorphCategory,
    scale: f32,
    delta_count: u32,
}

#[derive(Serialize, Deserialize)]
struct AuxMetaV3 {
    name: String,
    material_key: String,
    quad_count: u32,
    has_face_uvs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_bone: Option<u16>,
    #[serde(default)]
    recess_z: f32,
    #[serde(default)]
    fallback: PbrFallback,
    #[serde(default)]
    morph_policy: AuxMorphPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    material: Option<u16>,
}

/// Encode a [`BodyPack`] into deterministic `.bodypack` v3 binary bytes.
///
/// Validates the pack before writing. Pass `compress = true` (requires the
/// `encode` feature) to Zstandard-compress the payload.
pub fn encode_body_pack(pack: &BodyPack, compress: bool) -> Result<Vec<u8>, PackError> {
    pack.validate()?;
    let raw = serialize_v3_payload(pack)?;
    if raw.len() > MAX_BODYPACK_BYTES {
        return Err(PackError::Malformed(format!(
            "encoded payload {} bytes exceeds MAX_BODYPACK_BYTES ({MAX_BODYPACK_BYTES})",
            raw.len()
        )));
    }
    let digest = blake3::hash(&raw);

    let (comp_tag, body) = if compress {
        #[cfg(feature = "encode")]
        {
            let compressed =
                zstd::bulk::compress(&raw, 9).map_err(|e| PackError::Decompress(e.to_string()))?;
            (1u8, compressed)
        }
        #[cfg(not(feature = "encode"))]
        {
            return Err(PackError::UnsupportedCompression(1));
        }
    } else {
        (0u8, raw.clone())
    };

    let mut out = Vec::with_capacity(BODY_PACK_V3_MAGIC.len() + 4 + 1 + 32 + 4 + body.len());
    out.extend_from_slice(&BODY_PACK_V3_MAGIC);
    out.extend_from_slice(&BODY_PACK_VERSION.to_le_bytes());
    out.push(comp_tag);
    out.extend_from_slice(digest.as_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Decode and integrity-check a `.bodypack` v3 (or legacy v2) binary archive.
///
/// Enforces [`MAX_BODYPACK_BYTES`], bounded zstd streaming, BLAKE3 verification
/// prior to parsing, checked capacities, and full structural validation.
pub fn decode_body_pack(bytes: &[u8]) -> Result<BodyPack, PackError> {
    if bytes.len() >= 12 && bytes[0..12] == BODY_PACK_V3_MAGIC {
        decode_v3(bytes)
    } else if bytes.len() >= 4 && bytes[0..4] == BODY_PACK_MAGIC {
        decode_v2(bytes)
    } else {
        Err(PackError::InvalidMagic)
    }
}

fn decompress_verified(
    comp_tag: u8,
    expected_hash: &[u8],
    uncompressed_len: usize,
    payload_slice: &[u8],
) -> Result<Vec<u8>, PackError> {
    if uncompressed_len > MAX_BODYPACK_BYTES {
        return Err(PackError::Malformed(format!(
            "declared uncompressed length {uncompressed_len} exceeds limit {MAX_BODYPACK_BYTES}"
        )));
    }
    let raw: Vec<u8> = match comp_tag {
        0 => {
            if payload_slice.len() != uncompressed_len {
                return Err(PackError::Malformed(format!(
                    "raw payload length mismatch: got {}, header says {uncompressed_len}",
                    payload_slice.len()
                )));
            }
            payload_slice.to_vec()
        }
        1 => {
            let stream = ruzstd::decoding::StreamingDecoder::new(payload_slice)
                .map_err(|e| PackError::Decompress(format!("{e:?}")))?;
            // Cap initial allocation to avoid trusting a crafted header prior to reading.
            let mut decoded = Vec::with_capacity(uncompressed_len.min(1024 * 1024));
            let limit = (uncompressed_len as u64).saturating_add(1);
            stream
                .take(limit)
                .read_to_end(&mut decoded)
                .map_err(|e| PackError::Decompress(e.to_string()))?;
            if decoded.len() != uncompressed_len {
                return Err(PackError::Malformed(format!(
                    "uncompressed length mismatch: got {}, header says {uncompressed_len}",
                    decoded.len()
                )));
            }
            decoded
        }
        other => return Err(PackError::UnsupportedCompression(other)),
    };
    let actual_hash = blake3::hash(&raw);
    if actual_hash.as_bytes() != expected_hash {
        return Err(PackError::ChecksumMismatch);
    }
    Ok(raw)
}

fn decode_v3(bytes: &[u8]) -> Result<BodyPack, PackError> {
    const HEADER: usize = 12 + 4 + 1 + 32 + 4;
    if bytes.len() < HEADER {
        return Err(PackError::Malformed("file shorter than v3 header".into()));
    }
    let version = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    if version != BODY_PACK_VERSION {
        return Err(PackError::UnsupportedVersion(version));
    }
    let comp_tag = bytes[16];
    let expected_hash = &bytes[17..49];
    let uncompressed_len =
        u32::from_le_bytes([bytes[49], bytes[50], bytes[51], bytes[52]]) as usize;
    let raw = decompress_verified(comp_tag, expected_hash, uncompressed_len, &bytes[HEADER..])?;
    let pack = deserialize_v3_payload(&raw)?;
    pack.validate()?;
    Ok(pack)
}

fn decode_v2(bytes: &[u8]) -> Result<BodyPack, PackError> {
    const HEADER: usize = 4 + 4 + 1 + 32 + 4;
    if bytes.len() < HEADER {
        return Err(PackError::Malformed("file shorter than v2 header".into()));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != BODY_PACK_V2_VERSION {
        return Err(PackError::UnsupportedVersion(version));
    }
    let comp_tag = bytes[8];
    let expected_hash = &bytes[9..41];
    let uncompressed_len =
        u32::from_le_bytes([bytes[41], bytes[42], bytes[43], bytes[44]]) as usize;
    let raw = decompress_verified(comp_tag, expected_hash, uncompressed_len, &bytes[HEADER..])?;
    let mut pack = deserialize_v2_payload(&raw)?;
    upgrade_v2_to_v3(&mut pack);
    pack.validate()?;
    Ok(pack)
}

#[allow(clippy::too_many_lines)]
fn serialize_v3_payload(pack: &BodyPack) -> Result<Vec<u8>, PackError> {
    let manifest = PackManifestV3 {
        name: pack.name.clone(),
        license: pack.license.clone(),
        regions: pack.regions.clone(),
        bones: pack.bones.clone(),
        sockets: pack.sockets.clone(),
        colliders: pack.colliders.clone(),
        eyes: pack.eyes.clone(),
        landmarks: pack.landmarks.clone(),
        sliders: pack.sliders.clone(),
        head_swap: pack.head_swap.clone(),
        height_policy: pack.height_policy,
        morphs: pack
            .morphs
            .iter()
            .map(|m| MorphMetaV3 {
                name: m.name.clone(),
                category: m.category,
                scale: m.scale,
                delta_count: m.deltas.len() as u32,
            })
            .collect(),
        aux_submeshes: pack
            .aux_submeshes
            .iter()
            .map(|a| AuxMetaV3 {
                name: a.name.clone(),
                material_key: a.material_key.clone(),
                quad_count: a.quads.len() as u32,
                has_face_uvs: !a.face_uvs.is_empty(),
                default_bone: a.default_bone,
                recess_z: a.recess_z,
                fallback: a.fallback,
                morph_policy: a.morph_policy,
                material: a.material,
            })
            .collect(),
        materials: pack.materials.clone(),
        images: pack
            .images
            .iter()
            .map(|image| ImageMetaV3 {
                name: image.name.clone(),
                width: image.width,
                height: image.height,
                srgb: image.srgb,
                repeat_u: image.repeat_u,
                repeat_v: image.repeat_v,
            })
            .collect(),
        sways: pack.sways.clone(),
        parts: pack.parts.clone(),
        dyes: pack.dyes.clone(),
        traits: pack.traits.clone(),
        vertex_normals: !pack.mesh.normals.is_empty(),
        vertex_colors: !pack.mesh.colors.is_empty(),
    };
    let manifest_text =
        ron::to_string(&manifest).map_err(|e| PackError::Malformed(e.to_string()))?;

    let mut bin = Vec::new();
    let m = &pack.mesh;
    bin.extend_from_slice(&(m.positions.len() as u32).to_le_bytes());
    for &p in &m.positions {
        write_vec3(&mut bin, p);
    }
    for &uv in &m.uvs {
        bin.extend_from_slice(&uv.x.to_le_bytes());
        bin.extend_from_slice(&uv.y.to_le_bytes());
    }
    for &ji in &m.joint_indices {
        for j in ji {
            bin.extend_from_slice(&j.to_le_bytes());
        }
    }
    for &jw in &m.joint_weights {
        for w in jw {
            bin.extend_from_slice(&w.to_le_bytes());
        }
    }
    bin.extend_from_slice(&(m.uv_pool.len() as u32).to_le_bytes());
    for &uv in &m.uv_pool {
        bin.extend_from_slice(&uv.x.to_le_bytes());
        bin.extend_from_slice(&uv.y.to_le_bytes());
    }
    bin.extend_from_slice(&(m.quads.len() as u32).to_le_bytes());
    for &q in &m.quads {
        for idx in q {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
    }
    bin.push(u8::from(!m.face_uvs.is_empty()));
    for &fq in &m.face_uvs {
        for idx in fq {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
    }
    for &r in &m.face_regions {
        bin.push(r as u8);
    }
    bin.push(u8::from(!m.face_region_ids.is_empty()));
    for &rid in &m.face_region_ids {
        bin.extend_from_slice(&rid.to_le_bytes());
    }
    bin.push(u8::from(!m.face_materials.is_empty()));
    for &material in &m.face_materials {
        bin.extend_from_slice(&material.to_le_bytes());
    }

    // Morph sparse deltas
    for morph in &pack.morphs {
        for d in &morph.deltas {
            bin.extend_from_slice(&d.vertex.to_le_bytes());
            bin.extend_from_slice(&d.d[0].to_le_bytes());
            bin.extend_from_slice(&d.d[1].to_le_bytes());
            bin.extend_from_slice(&d.d[2].to_le_bytes());
        }
    }

    // Aux submesh quads & optional face_uvs
    for aux in &pack.aux_submeshes {
        for &q in &aux.quads {
            for idx in q {
                bin.extend_from_slice(&idx.to_le_bytes());
            }
        }
        for &fq in &aux.face_uvs {
            for idx in fq {
                bin.extend_from_slice(&idx.to_le_bytes());
            }
        }
    }

    for image in &pack.images {
        bin.extend_from_slice(&image.rgba);
    }
    for &normal in &m.normals {
        write_vec3(&mut bin, normal);
    }
    for color in &m.colors {
        for channel in color {
            bin.extend_from_slice(&channel.to_le_bytes());
        }
    }

    let mut payload = Vec::with_capacity(8 + manifest_text.len() + bin.len());
    payload.extend_from_slice(&(manifest_text.len() as u32).to_le_bytes());
    payload.extend_from_slice(manifest_text.as_bytes());
    payload.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    payload.extend_from_slice(&bin);
    Ok(payload)
}

#[allow(clippy::too_many_lines)]
fn deserialize_v3_payload(raw: &[u8]) -> Result<BodyPack, PackError> {
    let mut top = Reader::new(raw);
    let manifest_len = top.u32()? as usize;
    let manifest_bytes = top.take(manifest_len)?;
    let manifest_str = std::str::from_utf8(manifest_bytes)
        .map_err(|e| PackError::Malformed(format!("invalid manifest UTF-8: {e}")))?;
    let manifest: PackManifestV3 = ron::from_str(manifest_str)
        .map_err(|e| PackError::Malformed(format!("invalid v3 manifest RON: {e}")))?;
    let bin_len = top.u32()? as usize;
    let bin_bytes = top.take(bin_len)?;
    if top.remaining() != 0 {
        return Err(PackError::Malformed(
            "trailing bytes after v3 payload".into(),
        ));
    }

    let mut r = Reader::new(bin_bytes);
    let v_count = r.u32()? as usize;
    r.require_bytes(v_count, 12 + 8 + 8 + 16)?;
    let mut positions = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        positions.push(r.vec3()?);
    }
    let mut uvs = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        uvs.push(Vec2::new(r.f32()?, r.f32()?));
    }
    let mut joint_indices = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        joint_indices.push([r.u16()?, r.u16()?, r.u16()?, r.u16()?]);
    }
    let mut joint_weights = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        joint_weights.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
    }

    let uv_pool_len = r.u32()? as usize;
    r.require_bytes(uv_pool_len, 8)?;
    let mut uv_pool = Vec::with_capacity(uv_pool_len);
    for _ in 0..uv_pool_len {
        uv_pool.push(Vec2::new(r.f32()?, r.f32()?));
    }

    let q_count = r.u32()? as usize;
    r.require_bytes(q_count, 16)?;
    let mut quads = Vec::with_capacity(q_count);
    for _ in 0..q_count {
        quads.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
    }
    let has_face_uvs = r.u8()? != 0;
    let face_uvs = if has_face_uvs {
        r.require_bytes(q_count, 16)?;
        let mut out = Vec::with_capacity(q_count);
        for _ in 0..q_count {
            out.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
        }
        out
    } else {
        Vec::new()
    };
    r.require_bytes(q_count, 1)?;
    let mut face_regions = Vec::with_capacity(q_count);
    for _ in 0..q_count {
        let tag = r.u8()?;
        let region = BodyRegion::from_u8(tag)
            .ok_or_else(|| PackError::Malformed(format!("invalid body region {tag}")))?;
        face_regions.push(region);
    }
    let has_region_ids = r.u8()? != 0;
    let face_region_ids = if has_region_ids {
        r.require_bytes(q_count, 2)?;
        let mut out = Vec::with_capacity(q_count);
        for _ in 0..q_count {
            out.push(r.u16()?);
        }
        out
    } else {
        face_regions
            .iter()
            .map(|&reg| u16::from(reg as u8))
            .collect()
    };
    let has_face_materials = r.u8()? != 0;
    let face_materials = if has_face_materials {
        r.require_bytes(q_count, 2)?;
        let mut out = Vec::with_capacity(q_count);
        for _ in 0..q_count {
            out.push(r.u16()?);
        }
        out
    } else {
        Vec::new()
    };

    let mut morphs = Vec::with_capacity(manifest.morphs.len());
    for meta in manifest.morphs {
        let d_count = meta.delta_count as usize;
        r.require_bytes(d_count, 10)?;
        let mut deltas = Vec::with_capacity(d_count);
        for _ in 0..d_count {
            deltas.push(SparseDelta {
                vertex: r.u32()?,
                d: [r.i16()?, r.i16()?, r.i16()?],
            });
        }
        morphs.push(MorphTargetDef {
            name: meta.name,
            category: meta.category,
            scale: meta.scale,
            deltas,
        });
    }

    let mut aux_submeshes = Vec::with_capacity(manifest.aux_submeshes.len());
    for meta in manifest.aux_submeshes {
        let qn = meta.quad_count as usize;
        r.require_bytes(qn, 16)?;
        let mut aux_quads = Vec::with_capacity(qn);
        for _ in 0..qn {
            aux_quads.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
        }
        let aux_face_uvs = if meta.has_face_uvs {
            r.require_bytes(qn, 16)?;
            let mut u = Vec::with_capacity(qn);
            for _ in 0..qn {
                u.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
            }
            u
        } else {
            Vec::new()
        };
        aux_submeshes.push(AuxSubmeshTemplate {
            name: meta.name,
            material_key: meta.material_key,
            quads: aux_quads,
            face_uvs: aux_face_uvs,
            default_bone: meta.default_bone,
            recess_z: meta.recess_z,
            fallback: meta.fallback,
            morph_policy: meta.morph_policy,
            material: meta.material,
        });
    }

    let mut images = Vec::with_capacity(manifest.images.len());
    for meta in manifest.images {
        let texels = u64::from(meta.width) * u64::from(meta.height) * 4;
        let len = usize::try_from(texels)
            .ok()
            .filter(|&len| len <= r.remaining())
            .ok_or_else(|| {
                PackError::Malformed(format!(
                    "image {} of {}x{} does not fit the table",
                    meta.name, meta.width, meta.height
                ))
            })?;
        images.push(PackImage {
            name: meta.name,
            width: meta.width,
            height: meta.height,
            srgb: meta.srgb,
            repeat_u: meta.repeat_u,
            repeat_v: meta.repeat_v,
            rgba: r.take(len)?.to_vec(),
        });
    }

    let mut normals = Vec::new();
    if manifest.vertex_normals {
        r.require_bytes(v_count, 12)?;
        normals.reserve_exact(v_count);
        for _ in 0..v_count {
            normals.push(r.vec3()?);
        }
    }
    let mut colors = Vec::new();
    if manifest.vertex_colors {
        r.require_bytes(v_count, 16)?;
        colors.reserve_exact(v_count);
        for _ in 0..v_count {
            colors.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
        }
    }

    if r.remaining() != 0 {
        return Err(PackError::Malformed(
            "trailing bytes in v3 binary table".into(),
        ));
    }

    Ok(BodyPack {
        name: manifest.name,
        license: manifest.license,
        mesh: CanonicalMesh {
            positions,
            uvs,
            uv_pool,
            face_uvs,
            quads,
            face_regions,
            face_region_ids,
            joint_indices,
            joint_weights,
            face_materials,
            normals,
            colors,
        },
        regions: manifest.regions,
        morphs,
        bones: manifest.bones,
        sockets: manifest.sockets,
        colliders: manifest.colliders,
        eyes: manifest.eyes,
        aux_submeshes,
        landmarks: manifest.landmarks,
        sliders: manifest.sliders,
        head_swap: manifest.head_swap,
        height_policy: manifest.height_policy,
        materials: manifest.materials,
        images,
        sways: manifest.sways,
        parts: manifest.parts,
        dyes: manifest.dyes,
        traits: manifest.traits,
    })
}

/// Upgrade an in-memory legacy `.bodypack` v2 structure with v3 open-schema
/// metadata: the humanoid regions, bone roles from the bones' names, the head-swap seam
/// rules the canonical pack has always had, and the standard landmarks. It adds no
/// sliders; the library's controls reach a v2 pack's targets by their names.
pub fn upgrade_v2_to_v3(pack: &mut BodyPack) {
    if pack.regions.is_empty() {
        pack.regions = RegionDef::standard_humanoid();
    }
    if pack.mesh.face_region_ids.len() != pack.mesh.quads.len() {
        pack.mesh.face_region_ids = pack
            .mesh
            .face_regions
            .iter()
            .map(|&r| u16::from(r as u8))
            .collect();
    }
    for bone in &mut pack.bones {
        if bone.role.is_none() {
            bone.role = infer_bone_role(&bone.name);
        }
    }
    if pack.head_swap.is_none() {
        let head_bone = pack.bone_by_role(&BoneRole::Head);
        pack.head_swap = Some(HeadSwapSpec {
            head_regions: vec![
                u16::from(BodyRegion::Scalp as u8),
                u16::from(BodyRegion::Face as u8),
                u16::from(BodyRegion::Ears as u8),
                u16::from(BodyRegion::Neck as u8),
            ],
            head_bone,
            held_m: 0.015,
            free_m: 0.07,
        });
    }
    populate_standard_landmarks(pack);
}

/// Populate standard anatomical landmarks (`eye_l`, `eye_r`, `head`, `pelvis`,
/// `scalp_crown`, `mouth_center`) from existing bone, eye, aux, and region data
/// when not explicitly provided by a pack manifest.
pub fn populate_standard_landmarks(pack: &mut BodyPack) {
    if let Some([left, right]) = &pack.eyes {
        pack.landmarks
            .entry("eye_l".into())
            .or_insert_with(|| LandmarkRule {
                vertices: left.vertices.clone(),
                offset: Vec3::ZERO,
            });
        pack.landmarks
            .entry("eye_r".into())
            .or_insert_with(|| LandmarkRule {
                vertices: right.vertices.clone(),
                offset: Vec3::ZERO,
            });
    }
    if let Some(head_idx) = pack.bone_by_role(&BoneRole::Head) {
        let head_rule = pack.bones[head_idx as usize].head.clone();
        pack.landmarks.entry("head".into()).or_insert(head_rule);
    }
    if let Some(pelvis_idx) = pack.bone_by_role(&BoneRole::Pelvis) {
        let pelvis_rule = pack.bones[pelvis_idx as usize].head.clone();
        pack.landmarks.entry("pelvis".into()).or_insert(pelvis_rule);
    }
    if !pack.landmarks.contains_key("scalp_crown") {
        let mut best: Option<(u32, f32)> = None;
        for (quad, &region) in pack.mesh.quads.iter().zip(&pack.mesh.face_regions) {
            if region == BodyRegion::Scalp {
                for &vi in quad {
                    if let Some(p) = pack.mesh.positions.get(vi as usize)
                        && best.is_none_or(|(_, y)| p.y > y)
                    {
                        best = Some((vi, p.y));
                    }
                }
            }
        }
        if let Some((vi, _)) = best {
            pack.landmarks.insert(
                "scalp_crown".into(),
                LandmarkRule {
                    vertices: vec![vi],
                    offset: Vec3::ZERO,
                },
            );
        }
    }
    if !pack.landmarks.contains_key("mouth_center")
        && let Some(teeth) = pack
            .aux_submeshes
            .iter()
            .find(|a| a.name.contains("teeth") || a.name.contains("tongue"))
    {
        let mut verts: Vec<u32> = teeth.quads.iter().flatten().copied().collect();
        verts.sort_unstable();
        verts.dedup();
        if !verts.is_empty() {
            pack.landmarks.insert(
                "mouth_center".into(),
                LandmarkRule {
                    vertices: verts,
                    offset: Vec3::ZERO,
                },
            );
        }
    }
}

fn write_vec3(buf: &mut Vec<u8>, v: Vec3) {
    buf.extend_from_slice(&v.x.to_le_bytes());
    buf.extend_from_slice(&v.y.to_le_bytes());
    buf.extend_from_slice(&v.z.to_le_bytes());
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn require_bytes(&self, count: usize, elem_bytes: usize) -> Result<(), PackError> {
        let need = count
            .checked_mul(elem_bytes)
            .ok_or_else(|| PackError::Malformed("element byte count overflow".into()))?;
        if need > self.remaining() {
            return Err(PackError::Malformed(format!(
                "truncated stream: need {need} bytes, only {} remaining",
                self.remaining()
            )));
        }
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], PackError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| PackError::Malformed("offset overflow".into()))?;
        if end > self.bytes.len() {
            return Err(PackError::Malformed("unexpected EOF".into()));
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, PackError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, PackError> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn i16(&mut self) -> Result<i16, PackError> {
        let s = self.take(2)?;
        Ok(i16::from_le_bytes([s[0], s[1]]))
    }

    fn u32(&mut self) -> Result<u32, PackError> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn f32(&mut self) -> Result<f32, PackError> {
        let s = self.take(4)?;
        Ok(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn vec3(&mut self) -> Result<Vec3, PackError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn string(&mut self) -> Result<String, PackError> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|e| PackError::Malformed(format!("invalid UTF-8: {e}")))
    }

    fn landmark(&mut self) -> Result<LandmarkRule, PackError> {
        let n = self.u32()? as usize;
        self.require_bytes(n, 4)?;
        let mut vertices = Vec::with_capacity(n);
        for _ in 0..n {
            vertices.push(self.u32()?);
        }
        let offset = self.vec3()?;
        Ok(LandmarkRule { vertices, offset })
    }
}

#[allow(clippy::too_many_lines)]
fn deserialize_v2_payload(raw: &[u8]) -> Result<BodyPack, PackError> {
    let mut r = Reader::new(raw);
    let name = r.string()?;
    let license = r.string()?;

    let v_count = r.u32()? as usize;
    r.require_bytes(v_count, 12 + 8 + 8 + 16)?;
    let mut positions = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        positions.push(r.vec3()?);
    }
    let mut uvs = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        uvs.push(Vec2::new(r.f32()?, r.f32()?));
    }
    let mut joint_indices = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        joint_indices.push([r.u16()?, r.u16()?, r.u16()?, r.u16()?]);
    }
    let mut joint_weights = Vec::with_capacity(v_count);
    for _ in 0..v_count {
        joint_weights.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
    }

    let q_count = r.u32()? as usize;
    r.require_bytes(q_count, 16 + 1)?;
    let mut quads = Vec::with_capacity(q_count);
    for _ in 0..q_count {
        quads.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
    }
    let mut face_regions = Vec::with_capacity(q_count);
    for _ in 0..q_count {
        let tag = r.u8()?;
        let region = BodyRegion::from_u8(tag)
            .ok_or_else(|| PackError::Malformed(format!("invalid body region {tag}")))?;
        face_regions.push(region);
    }

    let m_count = r.u32()? as usize;
    r.require_bytes(m_count, 13)?;
    let mut morphs = Vec::with_capacity(m_count);
    for _ in 0..m_count {
        let m_name = r.string()?;
        let category = MorphCategory::from_u8(r.u8()?)?;
        let scale = r.f32()?;
        let d_count = r.u32()? as usize;
        r.require_bytes(d_count, 10)?;
        let mut deltas = Vec::with_capacity(d_count);
        for _ in 0..d_count {
            deltas.push(SparseDelta {
                vertex: r.u32()?,
                d: [r.i16()?, r.i16()?, r.i16()?],
            });
        }
        morphs.push(MorphTargetDef {
            name: m_name,
            category,
            scale,
            deltas,
        });
    }

    let b_count = r.u32()? as usize;
    r.require_bytes(b_count, 38)?;
    let mut bones = Vec::with_capacity(b_count);
    for _ in 0..b_count {
        let b_name = r.string()?;
        let raw_parent = r.u16()?;
        let parent = if raw_parent == u16::MAX {
            None
        } else {
            Some(raw_parent)
        };
        let head = r.landmark()?;
        let tail = r.landmark()?;
        let role = infer_bone_role(&b_name);
        bones.push(BoneTemplate {
            name: b_name,
            parent,
            head,
            tail,
            world_bind_rotation: Quat::IDENTITY,
            role,
            twist: None,
        });
    }

    let s_count = r.u32()? as usize;
    r.require_bytes(s_count, 47)?;
    let mut sockets = Vec::with_capacity(s_count);
    for _ in 0..s_count {
        let tag = r.u8()?;
        let id = SocketId::from_u8(tag)
            .ok_or_else(|| PackError::Malformed(format!("invalid socket id {tag}")))?;
        let parent_bone = r.u16()?;
        let origin = r.landmark()?;
        let forward_target = r.landmark()?;
        let up_hint = r.vec3()?;
        sockets.push(SocketTemplate::standard(
            id,
            parent_bone,
            origin,
            FrameRule {
                forward_target,
                up_hint,
            },
        ));
    }

    let c_count = r.u32()? as usize;
    r.require_bytes(c_count, 10)?;
    let mut colliders = Vec::with_capacity(c_count);
    for _ in 0..c_count {
        let c_name = r.string()?;
        let bone = r.u16()?;
        let sample_count = r.u32()? as usize;
        r.require_bytes(sample_count, 4)?;
        let mut sample_vertices = Vec::with_capacity(sample_count);
        for _ in 0..sample_count {
            sample_vertices.push(r.u32()?);
        }
        colliders.push(ColliderTemplate {
            name: c_name,
            bone,
            sample_vertices,
        });
    }

    let has_eyes = r.u8()? != 0;
    let eyes = if has_eyes {
        let mut pair = Vec::with_capacity(2);
        for _ in 0..2 {
            let bone = r.u16()?;
            let vn = r.u32()? as usize;
            r.require_bytes(vn, 4)?;
            let mut vertices = Vec::with_capacity(vn);
            for _ in 0..vn {
                vertices.push(r.u32()?);
            }
            pair.push(EyeTemplate { bone, vertices });
        }
        let right = pair
            .pop()
            .ok_or_else(|| PackError::Malformed("missing right eye".into()))?;
        let left = pair
            .pop()
            .ok_or_else(|| PackError::Malformed("missing left eye".into()))?;
        Some([left, right])
    } else {
        None
    };

    let aux_count = r.u32()? as usize;
    r.require_bytes(aux_count, 12)?;
    let mut aux_submeshes = Vec::with_capacity(aux_count);
    for _ in 0..aux_count {
        let aux_name = r.string()?;
        let material_key = r.string()?;
        let qn = r.u32()? as usize;
        r.require_bytes(qn, 16)?;
        let mut aux_quads = Vec::with_capacity(qn);
        for _ in 0..qn {
            aux_quads.push([r.u32()?, r.u32()?, r.u32()?, r.u32()?]);
        }
        aux_submeshes.push(AuxSubmeshTemplate::simple(
            aux_name,
            material_key,
            aux_quads,
        ));
    }

    if r.remaining() != 0 {
        return Err(PackError::Malformed("trailing bytes in v2 payload".into()));
    }

    let face_region_ids = face_regions
        .iter()
        .map(|&reg| u16::from(reg as u8))
        .collect();
    Ok(BodyPack {
        name,
        license,
        mesh: CanonicalMesh {
            positions,
            uvs,
            uv_pool: Vec::new(),
            face_uvs: Vec::new(),
            quads,
            face_regions,
            face_region_ids,
            joint_indices,
            joint_weights,
            face_materials: Vec::new(),
            normals: Vec::new(),
            colors: Vec::new(),
        },
        regions: RegionDef::standard_humanoid(),
        morphs,
        bones,
        sockets,
        colliders,
        eyes,
        aux_submeshes,
        landmarks: BTreeMap::new(),
        sliders: Vec::new(),
        head_swap: None,
        height_policy: HeightPolicy::default(),
        materials: Vec::new(),
        images: Vec::new(),
        sways: Vec::new(),
        parts: Vec::new(),
        dyes: Vec::new(),
        traits: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_synthetic_pack;

    /// The synthetic pack drawn in a material of its own, with a map.
    fn with_a_material() -> BodyPack {
        let mut pack = build_synthetic_pack();
        pack.images.push(PackImage {
            name: "fur".into(),
            width: 2,
            height: 1,
            srgb: true,
            repeat_u: true,
            repeat_v: false,
            rgba: vec![10, 20, 30, 255, 40, 50, 60, 255],
        });
        pack.materials.push(PackMaterial {
            name: "fur".into(),
            skin: true,
            complexion: None,
            iris: None,
            hair: false,
            base_color: [0.8, 0.7, 0.6, 1.0],
            metallic: 0.0,
            roughness: 0.7,
            emissive: [0.0; 3],
            alpha: PackAlpha::Mask(0.4),
            double_sided: true,
            base_color_map: Some(0),
            normal_map: None,
            metallic_roughness_map: None,
            occlusion_map: Some(0),
            emissive_map: None,
            uv_transform: [2.0, 0.0, 0.0, 3.0, 0.25, 0.5],
        });
        pack.mesh.face_materials = vec![0; pack.mesh.quads.len()];
        pack
    }

    #[test]
    fn a_packs_own_materials_and_maps_read_back_as_written() {
        let pack = with_a_material();
        let back =
            decode_body_pack(&encode_body_pack(&pack, false).expect("encodes")).expect("decodes");
        assert_eq!(back.materials, pack.materials);
        assert_eq!(back.images, pack.images);
        assert_eq!(back.mesh.face_materials, pack.mesh.face_materials);
    }

    #[test]
    fn a_packs_own_normals_and_colours_read_back_and_a_pack_with_neither_is_as_it_was() {
        let plain = build_synthetic_pack();
        let before = encode_body_pack(&plain, false).expect("encodes");
        assert!(
            !before.windows(7).any(|bytes| bytes == b"vertex_"),
            "a pack with neither says nothing of them"
        );
        let mut pack = plain.clone();
        let vertices = pack.mesh.positions.len();
        pack.mesh.normals = (0..vertices)
            .map(|v| if v % 2 == 0 { Vec3::ZERO } else { Vec3::X })
            .collect();
        pack.mesh.colors = (0..vertices)
            .map(|v| [1.0, 0.5, 0.25, v as f32 / vertices as f32])
            .collect();
        let back =
            decode_body_pack(&encode_body_pack(&pack, false).expect("encodes")).expect("decodes");
        assert_eq!(back.mesh.normals, pack.mesh.normals);
        assert_eq!(back.mesh.colors, pack.mesh.colors);
        assert_eq!(back.mesh.positions, pack.mesh.positions);

        // One for every vertex, or none.
        pack.mesh.colors.pop();
        assert!(matches!(pack.validate(), Err(PackError::Malformed(_))));
    }

    #[test]
    fn a_material_that_reads_a_map_the_pack_lacks_or_a_short_map_is_refused() {
        let mut pack = with_a_material();
        pack.materials[0].normal_map = Some(3);
        assert!(matches!(pack.validate(), Err(PackError::Malformed(_))));
        let mut pack = with_a_material();
        pack.images[0].rgba.pop();
        assert!(matches!(pack.validate(), Err(PackError::Malformed(_))));
        let mut pack = with_a_material();
        pack.mesh.face_materials[0] = 1;
        assert!(matches!(pack.validate(), Err(PackError::Malformed(_))));
    }

    #[test]
    fn a_landmarks_offset_grows_with_the_mesh() {
        let rule = LandmarkRule {
            vertices: vec![0, 1],
            offset: Vec3::new(0.0, 0.1, 0.0),
        };
        let positions = [Vec3::ZERO, Vec3::X * 2.0];
        assert_eq!(rule.evaluate(&positions), Vec3::new(1.0, 0.1, 0.0));
        assert_eq!(
            rule.evaluate_scaled(&positions, 1.5),
            Vec3::new(1.0, 0.15, 0.0)
        );
    }
}
