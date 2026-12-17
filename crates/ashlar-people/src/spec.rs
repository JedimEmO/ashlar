//! Declarative character specification (`CharacterSpec`, DNA descriptor).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::species::Species;

/// High-level anthropometric phenotype sliders.
///
/// Ranges are normalized so `0.0` is a neutral adult baseline, while negative
/// and positive values span realistic human variation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Phenotype {
    /// Target standing height in metres (`1.35..=2.15`, default `1.75`).
    pub height_m: f32,
    /// Body mass / adiposity in `-1.0..=1.0` (slender → heavy).
    pub weight: f32,
    /// Muscularity in `-1.0..=1.0` (lean → athletic/muscular).
    pub muscle: f32,
    /// Biological age in years (`12.0..=85.0`, default `28.0`).
    pub age: f32,
    /// Masculine (`-1.0`) to feminine (`+1.0`) dimorphism spectrum (`0.0` neutral).
    pub sex: f32,
    /// Shoulder breadth modifier in `-1.0..=1.0`.
    pub shoulder_width: f32,
    /// Hip breadth modifier in `-1.0..=1.0`.
    pub hip_width: f32,
    /// Anthropometric ancestry blend weights `[caucasian, african, asian]` (normalized to sum 1.0).
    pub ancestry: [f32; 3],
    /// Subtle left/right facial & body asymmetry in `0.0..=1.0`.
    pub asymmetry: f32,
}

impl Default for Phenotype {
    fn default() -> Self {
        Self {
            height_m: 1.75,
            weight: 0.0,
            muscle: 0.20,
            age: 28.0,
            sex: 0.0,
            shoulder_width: 0.0,
            hip_width: 0.0,
            ancestry: [0.5, 0.25, 0.25],
            asymmetry: 0.15,
        }
    }
}

/// Regional body proportions from -1 to 1. Zero keeps the current phenotype.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BodySculptSpec {
    /// Breast volume relative to the base chest.
    pub bust_volume: f32,
    /// Vertical position of the breasts on the rib cage.
    pub bust_lift: f32,
    /// Distance between the breasts.
    pub bust_spacing: f32,
    /// Distribution of fullness between the upper and lower breast.
    pub bust_firmness: f32,
    /// Waist circumference independent of overall body mass.
    pub waist: f32,
    /// Posterior volume at the hips.
    pub seat: f32,
    /// Circumference of the upper legs.
    pub thigh: f32,
}

impl BodySculptSpec {
    pub(crate) fn controls(&self) -> [(&'static str, f32); 7] {
        [
            ("bust_volume", self.bust_volume),
            ("bust_lift", self.bust_lift),
            ("bust_spacing", self.bust_spacing),
            ("bust_firmness", self.bust_firmness),
            ("waist", self.waist),
            ("seat", self.seat),
            ("thigh", self.thigh),
        ]
    }
}

/// Fine anatomical facial sculpt sliders (all normalized in `-1.0..=1.0`, `0.0` = neutral).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceSculptSpec {
    /// Width of the chin below the jaw.
    pub chin_width: f32,
    /// Vertical position of the cheek prominence.
    pub cheek_height: f32,
    /// Definition of the dip at the centre of the upper lip.
    pub cupids_bow: f32,

    /// Overall face / skull width (`-1.0` narrow → `+1.0` broad).
    pub face_width: f32,
    /// Jawline / mandibular breadth (`-1.0` tapered → `+1.0` square/broad).
    pub jaw_width: f32,
    /// Chin forward projection (`-1.0` recessed → `+1.0` prominent).
    pub chin_prominence: f32,
    /// Chin vertical length (`-1.0` short → `+1.0` tall).
    pub chin_height: f32,
    /// Zygomatic cheekbone prominence (`-1.0` soft → `+1.0` high/sharp).
    pub cheekbones: f32,
    /// Mid-cheek fullness (`-1.0` gaunt/hollow → `+1.0` full).
    pub cheek_fullness: f32,
    /// Nose overall width & nostril breadth (`-1.0` narrow → `+1.0` broad).
    pub nose_width: f32,
    /// Nose vertical length & projection (`-1.0` short → `+1.0` long).
    pub nose_length: f32,
    /// Nose bridge contour (`-1.0` upturned/scooped → `+1.0` aquiline/hump).
    pub nose_bridge: f32,
    /// Eye aperture scale (`-1.0` smaller → `+1.0` larger).
    pub eye_size: f32,
    /// Outer eye corner cant/tilt (`-1.0` downturned → `+1.0` upturned).
    pub eye_tilt: f32,
    /// Supraorbital brow ridge prominence (`-1.0` smooth/high → `+1.0` heavy/deep-set).
    pub brow_ridge: f32,
    /// Upper & lower lip fullness (`-1.0` thin → `+1.0` full).
    pub lip_fullness: f32,
    /// Mouth horizontal width (`-1.0` narrow → `+1.0` wide).
    pub mouth_width: f32,
}

/// Facial hair / stubble style preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BeardStyle {
    /// Clean-shaven face.
    #[default]
    CleanShaven,
    /// Subtle 2-day shadow stubble.
    LightStubble,
    /// Dense designer stubble across jaw, chin, and upper lip.
    HeavyStubble,
    /// Short trimmed full beard (skin shading + 3D layered beard cards).
    ShortBeard,
}

impl BeardStyle {
    /// Cycle to the next facial hair preset.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::CleanShaven => Self::LightStubble,
            Self::LightStubble => Self::HeavyStubble,
            Self::HeavyStubble => Self::ShortBeard,
            Self::ShortBeard => Self::CleanShaven,
        }
    }

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::CleanShaven => "Clean Shaven",
            Self::LightStubble => "Light Stubble",
            Self::HeavyStubble => "Heavy Stubble",
            Self::ShortBeard => "Short Beard",
        }
    }
}

/// Biophysical skin, eye, and hair appearance controls.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSpec {
    /// Epidermal melanin concentration in `0.0..=1.0` (very fair → deep dark).
    pub melanin: f32,
    /// Dermal hemoglobin / blood warmth in `0.0..=1.0`.
    pub hemoglobin: f32,
    /// Skin surface roughness baseline (`0.35..=0.70`).
    pub skin_roughness: f32,
    /// Nose & cheek freckle density in `0.0..=1.0`.
    pub freckles: f32,
    /// Facial hair / stubble preset.
    pub beard: BeardStyle,
    /// Iris colour tint.
    pub eye_color: [f32; 3],
    /// Hair pigment tint.
    pub hair_color: [f32; 3],
    /// A pigment in the skin that melanin and hemoglobin cannot make, such as the green
    /// or grey of a species that is not human. `None` is human skin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pigment: Option<SkinPigment>,
}

impl Default for AppearanceSpec {
    fn default() -> Self {
        Self {
            melanin: 0.35,
            hemoglobin: 0.35,
            skin_roughness: 0.48,
            freckles: 0.20,
            beard: BeardStyle::CleanShaven,
            eye_color: [0.22, 0.36, 0.45],
            hair_color: [0.22, 0.13, 0.07],
            pigment: None,
        }
    }
}

/// A pigment laid over human skin. It sets the hue; melanin still sets how dark the skin
/// is, and hemoglobin how much blood shows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkinPigment {
    /// Linear RGB colour of the pigment. Only its hue and saturation count: it is scaled
    /// to the brightness of the skin under it.
    pub color: [f32; 3],
    /// How much of the skin's colour is the pigment's, `0.0..=1.0`.
    pub share: f32,
}

/// Rec. 709 luminance of a linear RGB colour.
fn luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

impl AppearanceSpec {
    /// Compute an approximate linear RGB skin albedo from melanin and hemoglobin
    /// (Fitzpatrick-spanning analytical model for Milestone 1 fallback PBR).
    pub fn skin_albedo_linear(&self) -> [f32; 4] {
        let m = self.melanin.clamp(0.0, 1.0);
        let h = self.hemoglobin.clamp(0.0, 1.0);
        // Physically calibrated linear RGB human skin reflectance (Macbeth scale):
        // Fair (m=0) -> medium olive/tan (m=0.5) -> deep (m=1.0).
        // Prevents blown-out porcelain doll highlights under PBR + AgX!
        let fair = [0.52_f32, 0.335, 0.26];
        let mid = [0.29_f32, 0.172, 0.118];
        let deep = [0.070_f32, 0.039, 0.027];
        let base = if m < 0.5 {
            let t = m * 2.0;
            [
                fair[0] + (mid[0] - fair[0]) * t,
                fair[1] + (mid[1] - fair[1]) * t,
                fair[2] + (mid[2] - fair[2]) * t,
            ]
        } else {
            let t = (m - 0.5) * 2.0;
            [
                mid[0] + (deep[0] - mid[0]) * t,
                mid[1] + (deep[1] - mid[1]) * t,
                mid[2] + (deep[2] - mid[2]) * t,
            ]
        };
        // Dermal blood adds subtle reddish warmth, attenuated naturally at higher melanin.
        let blood_weight = h * 0.14 * (1.0 - 0.65 * m);
        let human = [
            (base[0] * (1.0 - blood_weight) + 0.62 * blood_weight).clamp(0.01, 0.95),
            (base[1] * (1.0 - blood_weight) + 0.11 * blood_weight).clamp(0.01, 0.95),
            (base[2] * (1.0 - blood_weight) + 0.08 * blood_weight).clamp(0.01, 0.95),
        ];
        let Some(pigment) = self.pigment else {
            return [human[0], human[1], human[2], 1.0];
        };
        // The pigment's hue at the brightness of the human skin under it.
        let share = pigment.share.clamp(0.0, 1.0);
        let hue = pigment.color.map(|c| c.max(0.0));
        let scale = luminance(human) / luminance(hue).max(1e-4);
        let mixed =
            [0, 1, 2].map(|i| (human[i] + (hue[i] * scale - human[i]) * share).clamp(0.01, 0.95));
        [mixed[0], mixed[1], mixed[2], 1.0]
    }
}

/// Skeleton complexity preset (all strictly `<= 256` joints for Bevy compatibility).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RigProfile {
    /// Standard gameplay humanoid skeleton (Mixamo / VRM compatible).
    #[default]
    GameStandard,
    /// The skeleton with a twist bone on each upper arm, forearm, thigh and calf, and an
    /// eye bone on each side, where the pack has none.
    HeroRig,
}

/// Target mesh detail level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LodLevel {
    /// Hero close-up (subdivided).
    Lod0Hero,
    /// Gameplay standard (canonical cage density).
    #[default]
    Lod1Gameplay,
    /// Mid-range decimated mesh.
    Lod2Mid,
    /// Distant crowd mesh.
    Lod3Crowd,
}

/// Complete deterministic specification of a procedural human character.
///
/// Read from a file, it names only what differs from [`CharacterSpec::default`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterSpec {
    /// Deterministic RNG seed (drives subtle asymmetry and procedural variation).
    pub seed: u64,
    /// Macro anthropometric sliders.
    pub phenotype: Phenotype,
    /// Local adjustments to the chest, waist, seat and thighs.
    #[serde(default)]
    pub body_sculpt: BodySculptSpec,
    /// Fine anatomical facial sculpt sliders.
    #[serde(default)]
    pub face: FaceSculptSpec,
    /// Pack-declared arbitrary sliders (slider name → value in the pack's declared range,
    /// e.g. `"ear_length"`, `"snout_depth"`, `"tail_thickness"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sliders: BTreeMap<String, f32>,
    /// Fine per-morph sculpt overrides (morph target name → weight in `-1.0..=1.0`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sculpt_overrides: BTreeMap<String, f32>,
    /// Skin, eye, and hair appearance controls.
    pub appearance: AppearanceSpec,
    /// The colours of a character whose pack has materials of its own: for each name, a
    /// dye its pack declares (`hair`, `dress`) or one of its materials, the linear colour
    /// its surfaces are to be on average. See
    /// [`BodyPack::recolors`](crate::BodyPack::recolors). The library's own people are
    /// coloured by [`Self::appearance`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dyes: BTreeMap<String, [f32; 3]>,
    /// Skeleton preset.
    #[serde(default)]
    pub rig: RigProfile,
    /// Target mesh LOD.
    #[serde(default)]
    pub lod: LodLevel,
    /// The species the person is, with the anatomy, colours and parts it gives them.
    /// `None` is a human as the library makes one. See [`Species`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub species: Option<Species>,
}

impl Default for CharacterSpec {
    fn default() -> Self {
        Self {
            seed: 1,
            phenotype: Phenotype::default(),
            face: FaceSculptSpec::default(),
            body_sculpt: BodySculptSpec::default(),
            sliders: BTreeMap::new(),
            sculpt_overrides: BTreeMap::new(),
            appearance: AppearanceSpec::default(),
            dyes: BTreeMap::new(),
            rig: RigProfile::GameStandard,
            lod: LodLevel::Lod1Gameplay,
            species: None,
        }
    }
}

/// Lists the library's named controls once, and makes from the list the table of their
/// names and the two ways of reaching a control by name.
macro_rules! library_controls {
    ($($name:literal => $($field:ident).+),* $(,)?) => {
        /// The names of the library's own controls, as a [`Species`] and
        /// [`CharacterSpec::control`] name them. Any other name is a slider the pack declares.
        pub const LIBRARY_CONTROLS: &[&str] = &[$($name),*];

        impl CharacterSpec {
            fn library_control(&self, name: &str) -> Option<f32> {
                match name {
                    $($name => Some(self.$($field).+),)*
                    _ => None,
                }
            }

            fn library_control_mut(&mut self, name: &str) -> Option<&mut f32> {
                match name {
                    $($name => Some(&mut self.$($field).+),)*
                    _ => None,
                }
            }
        }
    };
}

library_controls! {
    "phenotype.height_m" => phenotype.height_m,
    "phenotype.weight" => phenotype.weight,
    "phenotype.muscle" => phenotype.muscle,
    "phenotype.age" => phenotype.age,
    "phenotype.sex" => phenotype.sex,
    "phenotype.shoulder_width" => phenotype.shoulder_width,
    "phenotype.hip_width" => phenotype.hip_width,
    "phenotype.asymmetry" => phenotype.asymmetry,
    "body.bust_volume" => body_sculpt.bust_volume,
    "body.bust_lift" => body_sculpt.bust_lift,
    "body.bust_spacing" => body_sculpt.bust_spacing,
    "body.bust_firmness" => body_sculpt.bust_firmness,
    "body.waist" => body_sculpt.waist,
    "body.seat" => body_sculpt.seat,
    "body.thigh" => body_sculpt.thigh,
    "face.chin_width" => face.chin_width,
    "face.cheek_height" => face.cheek_height,
    "face.cupids_bow" => face.cupids_bow,
    "face.face_width" => face.face_width,
    "face.jaw_width" => face.jaw_width,
    "face.chin_prominence" => face.chin_prominence,
    "face.chin_height" => face.chin_height,
    "face.cheekbones" => face.cheekbones,
    "face.cheek_fullness" => face.cheek_fullness,
    "face.nose_width" => face.nose_width,
    "face.nose_length" => face.nose_length,
    "face.nose_bridge" => face.nose_bridge,
    "face.eye_size" => face.eye_size,
    "face.eye_tilt" => face.eye_tilt,
    "face.brow_ridge" => face.brow_ridge,
    "face.lip_fullness" => face.lip_fullness,
    "face.mouth_width" => face.mouth_width,
    "appearance.melanin" => appearance.melanin,
    "appearance.hemoglobin" => appearance.hemoglobin,
    "appearance.skin_roughness" => appearance.skin_roughness,
    "appearance.freckles" => appearance.freckles,
}

impl CharacterSpec {
    /// The value of the control `name`: one of [`LIBRARY_CONTROLS`], or a slider the pack
    /// declares, read from [`Self::sliders`]. `None` for a pack slider the spec leaves at
    /// the pack's default.
    #[must_use]
    pub fn control(&self, name: &str) -> Option<f32> {
        self.library_control(name)
            .or_else(|| self.sliders.get(name).copied())
    }

    /// Sets the control `name`. A name that is not one of [`LIBRARY_CONTROLS`] sets the
    /// pack slider of that name in [`Self::sliders`].
    pub fn set_control(&mut self, name: &str, value: f32) {
        match self.library_control_mut(name) {
            Some(slot) => *slot = value,
            None => {
                self.sliders.insert(name.to_owned(), value);
            }
        }
    }

    /// Whether `name` is one of [`LIBRARY_CONTROLS`].
    #[must_use]
    pub fn is_library_control(name: &str) -> bool {
        LIBRARY_CONTROLS.contains(&name)
    }
}

/// Adult starting shapes for the canonical body and facial sculpt controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdultBase {
    /// Broad rib cage, straighter hips, and a squarer jaw.
    Male,
    /// Fuller hips and cheeks, a softer brow, and a tapered jaw.
    Female,
}

impl AdultBase {
    /// Set the body proportions and face. Pigmentation, ancestry, grooming,
    /// rig, and explicit per-morph overrides belong to the caller.
    pub fn apply(self, spec: &mut CharacterSpec) {
        for (name, weight) in [
            ("eyeBlinkLeft", 0.036),
            ("eyeBlinkRight", 0.036),
            ("eyeSquintLeft", 0.035),
            ("eyeSquintRight", 0.035),
        ] {
            spec.sculpt_overrides.entry(name.into()).or_insert(weight);
        }
        spec.body_sculpt = BodySculptSpec::default();
        let body = &mut spec.phenotype;
        body.age = 28.0;
        match self {
            Self::Male => {
                body.sex = -1.0;
                body.height_m = 1.80;
                body.shoulder_width = 0.32;
                body.hip_width = -0.12;
                body.muscle = 0.36;
                body.weight = 0.05;
                spec.face = FaceSculptSpec {
                    jaw_width: 0.32,
                    chin_prominence: 0.18,
                    brow_ridge: 0.26,
                    cheekbones: 0.16,
                    nose_bridge: 0.12,
                    ..Default::default()
                };
            }
            Self::Female => {
                body.sex = 1.0;
                body.height_m = 1.68;
                body.shoulder_width = -0.16;
                body.hip_width = 0.28;
                body.muscle = 0.10;
                body.weight = 0.04;
                spec.face = FaceSculptSpec {
                    jaw_width: -0.22,
                    chin_height: -0.12,
                    cheekbones: 0.26,
                    cheek_fullness: 0.22,
                    brow_ridge: -0.23,
                    eye_tilt: 0.13,
                    lip_fullness: 0.28,
                    mouth_width: 0.08,
                    ..Default::default()
                };
            }
        }
    }
}

impl CharacterSpec {
    /// Deterministically generate a realistic, demographically varied character
    /// from `seed` with correlated anthropometric bounds (no broken sliders).
    pub fn random(seed: u64) -> Self {
        let mut rng = SplitMix64(seed.wrapping_add(0x9E37_79B9_7F4A_7C15));
        let sex = rng.next_f32() * 2.0 - 1.0;
        // Correlate mean height/shoulders/hips gently with dimorphism while keeping wide overlap.
        let base_height = 1.78 - 0.08 * sex;
        let height_m =
            (base_height + (rng.next_f32() + rng.next_f32() - 1.0) * 0.18).clamp(1.48, 2.05);
        let weight = (rng.next_f32() + rng.next_f32() - 1.0) * 0.85;
        let muscle = (rng.next_f32() * 1.4 - 0.5 - 0.15 * sex).clamp(-0.7, 0.95);
        let age = 18.0 + rng.next_f32() * 52.0;
        let shoulder_width = (-0.25 * sex + (rng.next_f32() - 0.5) * 0.8).clamp(-0.85, 0.85);
        let hip_width = (0.25 * sex + (rng.next_f32() - 0.5) * 0.8).clamp(-0.85, 0.85);

        let a0 = rng.next_f32() + 0.05;
        let a1 = rng.next_f32() + 0.05;
        let a2 = rng.next_f32() + 0.05;
        let asum = a0 + a1 + a2;
        let ancestry = [a0 / asum, a1 / asum, a2 / asum];
        // Correlate skin melanin loosely with ancestry while allowing full natural diversity.
        let melanin = (ancestry[1] * 0.72
            + ancestry[2] * 0.34
            + ancestry[0] * 0.14
            + (rng.next_f32() - 0.5) * 0.35)
            .clamp(0.04, 0.96);
        let hemoglobin = 0.28 + rng.next_f32() * 0.42;
        let skin_roughness = 0.42 + rng.next_f32() * 0.14;

        let freckles = if rng.next_f32() < 0.45 {
            rng.next_f32() * 0.75 * (1.0 - melanin * 0.75)
        } else {
            0.05
        };
        let beard = if sex < -0.10 {
            match (rng.next_u64() % 4) as u8 {
                0 => BeardStyle::CleanShaven,
                1 => BeardStyle::LightStubble,
                2 => BeardStyle::HeavyStubble,
                _ => BeardStyle::ShortBeard,
            }
        } else {
            BeardStyle::CleanShaven
        };
        let mut s_rand = || (rng.next_f32() + rng.next_f32() - 1.0) * 0.78;
        let face = FaceSculptSpec {
            chin_width: s_rand() * 0.75,
            cheek_height: s_rand() * 0.75,
            cupids_bow: s_rand() * 0.75,
            face_width: s_rand(),
            jaw_width: (s_rand() - 0.22 * sex).clamp(-0.9, 0.9),
            chin_prominence: s_rand(),
            chin_height: s_rand() * 0.85,
            cheekbones: s_rand(),
            cheek_fullness: (s_rand() * 0.7 + weight * 0.35).clamp(-0.9, 0.9),
            nose_width: s_rand(),
            nose_length: s_rand() * 0.85,
            nose_bridge: s_rand(),
            eye_size: s_rand() * 0.75,
            eye_tilt: s_rand() * 0.80,
            brow_ridge: (s_rand() - 0.25 * sex).clamp(-0.9, 0.9),
            lip_fullness: (s_rand() + 0.18 * sex).clamp(-0.9, 0.9),
            mouth_width: s_rand() * 0.80,
        };

        Self {
            seed,
            phenotype: Phenotype {
                height_m,
                weight,
                muscle,
                age,
                sex,
                shoulder_width,
                hip_width,
                ancestry,
                asymmetry: 0.08 + rng.next_f32() * 0.22,
            },
            face,
            body_sculpt: BodySculptSpec::default(),
            sliders: BTreeMap::new(),
            sculpt_overrides: BTreeMap::new(),
            dyes: BTreeMap::new(),
            appearance: AppearanceSpec {
                melanin,
                hemoglobin,
                skin_roughness,
                freckles,
                beard,
                eye_color: [
                    0.12 + rng.next_f32() * 0.25,
                    0.16 + rng.next_f32() * 0.30,
                    0.10 + rng.next_f32() * 0.38,
                ],
                hair_color: [
                    0.06 + rng.next_f32() * 0.42,
                    0.04 + rng.next_f32() * 0.30,
                    0.02 + rng.next_f32() * 0.18,
                ],
                pigment: None,
            },
            rig: RigProfile::GameStandard,
            lod: LodLevel::Lod1Gameplay,
            species: None,
        }
    }
}

/// Tiny deterministic PRNG (zero extra crate dependency).
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}
