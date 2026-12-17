//! Interactive Bevy 0.20 Character Creator Studio UI for `people-studio`.

use ashlar_people::{AdultBase, BeardStyle, CharacterSpec, LodLevel, SliderDef};
use ashlar_people_cast::{
    AncestryMix, AnkleBootsPolicy, HatRule, OutfitRule, RoleId, RoleProfile, RoleTable, SexPolicy,
};
use ashlar_people_skin::HairStyle;
use ashlar_people_wardrobe::{MetalKind, OutfitPreset, PauldronPattern, WardrobeSpec};
use bevy::{picking::hover::Hovered, prelude::*, ui::UiGlobalTransform};

use crate::ViewerState;

/// Active tab in the Character Creator sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CreatorTab {
    /// Macro anthropometric sliders (height, age, sex, weight, muscle, ancestry).
    Body,
    /// Regional torso and leg proportions.
    Figure,
    /// Anatomical face and feature controls.
    #[default]
    Face,
    /// Skin tone, rosiness, freckles, roughness, hair/beard styles & color swatches.
    Look,
    /// Outfits, single pieces and dyes.
    Gear,
    /// Camera framing, animation, expression, wind and mesh detail.
    Scene,
    /// The species, and the sliders the pack declares.
    Species,
}

impl CreatorTab {
    pub const ALL: [Self; 7] = [
        Self::Species,
        Self::Body,
        Self::Figure,
        Self::Face,
        Self::Look,
        Self::Gear,
        Self::Scene,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Body => "Body",
            Self::Figure => "Figure",
            Self::Face => "Face",
            Self::Look => "Look",
            Self::Gear => "Gear",
            Self::Scene => "Scene",
            Self::Species => "Kind",
        }
    }
}

/// Typed identifier for every continuous slider in the creator UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SliderId {
    Height,
    Age,
    Sex,
    Weight,
    Muscle,
    Shoulders,
    Hips,
    BustVolume,
    BustLift,
    BustSpacing,
    BustFirmness,
    Waist,
    Seat,
    Thigh,
    AncCaucasian,
    AncAfrican,
    AncAsian,
    ChinWidth,
    CheekHeight,
    CupidsBow,
    FaceWidth,
    JawWidth,
    ChinProm,
    ChinHeight,
    Cheekbones,
    CheekFull,
    NoseWidth,
    NoseLength,
    NoseBridge,
    EyeSize,
    EyeTilt,
    BrowRidge,
    LipFull,
    MouthWidth,
    Melanin,
    Hemoglobin,
    Freckles,
    SkinRoughness,
    /// The slider the pack declares at this index of `BodyPack::sliders`.
    Pack(u16),
}

impl SliderId {
    /// `(label, min, max, step)` of a library slider. A pack slider's come from its
    /// [`SliderDef`].
    pub const fn meta(self) -> (&'static str, f32, f32, f32) {
        // (label, min, max, step)
        match self {
            Self::Pack(_) => ("", -1.0, 1.0, 0.10),
            Self::Height => ("Height", 1.45, 2.08, 0.04),
            Self::Age => ("Age", 18.0, 80.0, 4.0),
            Self::Sex => ("Dimorphism", -1.0, 1.0, 0.15),
            Self::Weight => ("Body mass", -1.0, 1.0, 0.15),
            Self::Muscle => ("Muscle", -1.0, 1.0, 0.15),
            Self::Shoulders => ("Shoulders", -1.0, 1.0, 0.15),
            Self::BustVolume => ("Volume", -1., 1., 0.15),
            Self::BustLift => ("Lift", -1., 1., 0.15),
            Self::BustSpacing => ("Spacing", -1., 1., 0.15),
            Self::BustFirmness => ("Firmness", -1., 1., 0.15),
            Self::Waist => ("Waist", -1., 1., 0.15),
            Self::Seat => ("Seat", -1., 1., 0.15),
            Self::Thigh => ("Thighs", -1., 1., 0.15),
            Self::Hips => ("Hips", -1.0, 1.0, 0.15),
            Self::AncCaucasian => ("European", 0.05, 1.0, 0.10),
            Self::AncAfrican => ("African", 0.05, 1.0, 0.10),
            Self::AncAsian => ("Asian", 0.05, 1.0, 0.10),
            Self::ChinWidth => ("Chin width", -1., 1., 0.10),
            Self::CheekHeight => ("Cheek height", -1., 1., 0.10),
            Self::CupidsBow => ("Cupid's bow", -1., 1., 0.10),
            Self::FaceWidth => ("Face width", -1.0, 1.0, 0.20),
            Self::JawWidth => ("Jaw width", -1.0, 1.0, 0.20),
            Self::ChinProm => ("Chin depth", -1.0, 1.0, 0.20),
            Self::ChinHeight => ("Chin height", -1.0, 1.0, 0.20),
            Self::Cheekbones => ("Cheekbones", -1.0, 1.0, 0.20),
            Self::CheekFull => ("Cheek fullness", -1.0, 1.0, 0.20),
            Self::NoseWidth => ("Nose width", -1.0, 1.0, 0.20),
            Self::NoseLength => ("Nose length", -1.0, 1.0, 0.20),
            Self::NoseBridge => ("Nose bridge", -1.0, 1.0, 0.20),
            Self::EyeSize => ("Eye size", -1.0, 1.0, 0.20),
            Self::EyeTilt => ("Eye tilt", -1.0, 1.0, 0.20),
            Self::BrowRidge => ("Brow ridge", -1.0, 1.0, 0.20),
            Self::LipFull => ("Lip fullness", -1.0, 1.0, 0.20),
            Self::MouthWidth => ("Mouth width", -1.0, 1.0, 0.20),
            Self::Melanin => ("Melanin", 0.02, 0.98, 0.08),
            Self::Hemoglobin => ("Rosiness", 0.0, 1.0, 0.10),
            Self::Freckles => ("Freckles", 0.0, 1.0, 0.12),
            Self::SkinRoughness => ("Roughness", 0.32, 0.68, 0.04),
        }
    }

    /// The name [`CharacterSpec::control`] gives the control, if it has one.
    pub fn control_name(self, sliders: &[SliderDef]) -> Option<&str> {
        Some(match self {
            Self::Pack(index) => return sliders.get(usize::from(index)).map(|s| s.name.as_str()),
            Self::Height => "phenotype.height_m",
            Self::Age => "phenotype.age",
            Self::Sex => "phenotype.sex",
            Self::Weight => "phenotype.weight",
            Self::Muscle => "phenotype.muscle",
            Self::Shoulders => "phenotype.shoulder_width",
            Self::Hips => "phenotype.hip_width",
            Self::BustVolume => "body.bust_volume",
            Self::BustLift => "body.bust_lift",
            Self::BustSpacing => "body.bust_spacing",
            Self::BustFirmness => "body.bust_firmness",
            Self::Waist => "body.waist",
            Self::Seat => "body.seat",
            Self::Thigh => "body.thigh",
            Self::AncCaucasian | Self::AncAfrican | Self::AncAsian => return None,
            Self::ChinWidth => "face.chin_width",
            Self::CheekHeight => "face.cheek_height",
            Self::CupidsBow => "face.cupids_bow",
            Self::FaceWidth => "face.face_width",
            Self::JawWidth => "face.jaw_width",
            Self::ChinProm => "face.chin_prominence",
            Self::ChinHeight => "face.chin_height",
            Self::Cheekbones => "face.cheekbones",
            Self::CheekFull => "face.cheek_fullness",
            Self::NoseWidth => "face.nose_width",
            Self::NoseLength => "face.nose_length",
            Self::NoseBridge => "face.nose_bridge",
            Self::EyeSize => "face.eye_size",
            Self::EyeTilt => "face.eye_tilt",
            Self::BrowRidge => "face.brow_ridge",
            Self::LipFull => "face.lip_fullness",
            Self::MouthWidth => "face.mouth_width",
            Self::Melanin => "appearance.melanin",
            Self::Hemoglobin => "appearance.hemoglobin",
            Self::Freckles => "appearance.freckles",
            Self::SkinRoughness => "appearance.skin_roughness",
        })
    }

    /// The label the panel shows: a pack slider's name without its group, as `pointed`
    /// for `ears.pointed`.
    pub fn label(self, sliders: &[SliderDef]) -> String {
        match self {
            Self::Pack(_) => {
                let name = self.control_name(sliders).unwrap_or_default();
                let (group, rest) = name.split_once('.').unwrap_or(("", name));
                let mut text = format!("{group} {}", rest.replace('_', " "));
                if let Some(first) = text.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                text
            }
            _ => self.meta().0.to_owned(),
        }
    }

    /// The slider's range: the species' range where the person's species names the
    /// control, else the pack's or the panel's own.
    pub fn range(self, spec: &CharacterSpec, sliders: &[SliderDef]) -> (f32, f32) {
        let own = if let Self::Pack(index) = self {
            sliders
                .get(usize::from(index))
                .map_or((-1.0, 1.0), |s| (s.min, s.max))
        } else {
            let (_, lo, hi, _) = self.meta();
            (lo, hi)
        };
        let species = self
            .control_name(sliders)
            .and_then(|name| spec.species.as_ref()?.range(name));
        species.map_or(own, |range| (range.min, range.max))
    }

    pub fn get(self, spec: &CharacterSpec, sliders: &[SliderDef]) -> f32 {
        match self {
            Self::Pack(index) => {
                let Some(def) = sliders.get(usize::from(index)) else {
                    return 0.0;
                };
                spec.control(&def.name).unwrap_or_else(|| {
                    spec.species
                        .as_ref()
                        .and_then(|species| species.range(&def.name))
                        .map_or(def.default, |range| range.neutral)
                })
            }
            Self::Height => spec.phenotype.height_m,
            Self::Age => spec.phenotype.age,
            Self::Sex => spec.phenotype.sex,
            Self::Weight => spec.phenotype.weight,
            Self::Muscle => spec.phenotype.muscle,
            Self::Shoulders => spec.phenotype.shoulder_width,
            Self::BustVolume => spec.body_sculpt.bust_volume,
            Self::BustLift => spec.body_sculpt.bust_lift,
            Self::BustSpacing => spec.body_sculpt.bust_spacing,
            Self::BustFirmness => spec.body_sculpt.bust_firmness,
            Self::Waist => spec.body_sculpt.waist,
            Self::Seat => spec.body_sculpt.seat,
            Self::Thigh => spec.body_sculpt.thigh,
            Self::Hips => spec.phenotype.hip_width,
            Self::AncCaucasian => spec.phenotype.ancestry[0],
            Self::AncAfrican => spec.phenotype.ancestry[1],
            Self::AncAsian => spec.phenotype.ancestry[2],
            Self::ChinWidth => spec.face.chin_width,
            Self::CheekHeight => spec.face.cheek_height,
            Self::CupidsBow => spec.face.cupids_bow,
            Self::FaceWidth => spec.face.face_width,
            Self::JawWidth => spec.face.jaw_width,
            Self::ChinProm => spec.face.chin_prominence,
            Self::ChinHeight => spec.face.chin_height,
            Self::Cheekbones => spec.face.cheekbones,
            Self::CheekFull => spec.face.cheek_fullness,
            Self::NoseWidth => spec.face.nose_width,
            Self::NoseLength => spec.face.nose_length,
            Self::NoseBridge => spec.face.nose_bridge,
            Self::EyeSize => spec.face.eye_size,
            Self::EyeTilt => spec.face.eye_tilt,
            Self::BrowRidge => spec.face.brow_ridge,
            Self::LipFull => spec.face.lip_fullness,
            Self::MouthWidth => spec.face.mouth_width,
            Self::Melanin => spec.appearance.melanin,
            Self::Hemoglobin => spec.appearance.hemoglobin,
            Self::Freckles => spec.appearance.freckles,
            Self::SkinRoughness => spec.appearance.skin_roughness,
        }
    }

    /// Moves the value one step up or down.
    pub fn step(self, spec: &mut CharacterSpec, sliders: &[SliderDef], dir: f32) {
        let (_, _, _, step) = self.meta();
        self.set(spec, sliders, self.get(spec, sliders) + dir * step);
    }

    /// Sets the value from a position along the slider, 0 at its low end and 1 at its high end.
    pub fn set_fraction(self, spec: &mut CharacterSpec, sliders: &[SliderDef], fraction: f32) {
        let (lo, hi) = self.range(spec, sliders);
        self.set(spec, sliders, lo + (hi - lo) * fraction);
    }

    /// Sets the value, clamped to the slider's range.
    pub fn set(self, spec: &mut CharacterSpec, sliders: &[SliderDef], value: f32) {
        let (lo, hi) = self.range(spec, sliders);
        let next = value.clamp(lo.min(hi), hi.max(lo));
        match self {
            Self::Pack(index) => {
                if let Some(def) = sliders.get(usize::from(index)) {
                    spec.set_control(&def.name, next);
                }
            }
            Self::Height => spec.phenotype.height_m = next,
            Self::Age => spec.phenotype.age = next,
            Self::Sex => spec.phenotype.sex = next,
            Self::Weight => spec.phenotype.weight = next,
            Self::Muscle => spec.phenotype.muscle = next,
            Self::Shoulders => spec.phenotype.shoulder_width = next,
            Self::BustVolume => spec.body_sculpt.bust_volume = next,
            Self::BustLift => spec.body_sculpt.bust_lift = next,
            Self::BustSpacing => spec.body_sculpt.bust_spacing = next,
            Self::BustFirmness => spec.body_sculpt.bust_firmness = next,
            Self::Waist => spec.body_sculpt.waist = next,
            Self::Seat => spec.body_sculpt.seat = next,
            Self::Thigh => spec.body_sculpt.thigh = next,
            Self::Hips => spec.phenotype.hip_width = next,
            Self::AncCaucasian => {
                spec.phenotype.ancestry[0] = next;
                normalize_ancestry(&mut spec.phenotype.ancestry);
            }
            Self::AncAfrican => {
                spec.phenotype.ancestry[1] = next;
                normalize_ancestry(&mut spec.phenotype.ancestry);
            }
            Self::AncAsian => {
                spec.phenotype.ancestry[2] = next;
                normalize_ancestry(&mut spec.phenotype.ancestry);
            }
            Self::ChinWidth => spec.face.chin_width = next,
            Self::CheekHeight => spec.face.cheek_height = next,
            Self::CupidsBow => spec.face.cupids_bow = next,
            Self::FaceWidth => spec.face.face_width = next,
            Self::JawWidth => spec.face.jaw_width = next,
            Self::ChinProm => spec.face.chin_prominence = next,
            Self::ChinHeight => spec.face.chin_height = next,
            Self::Cheekbones => spec.face.cheekbones = next,
            Self::CheekFull => spec.face.cheek_fullness = next,
            Self::NoseWidth => spec.face.nose_width = next,
            Self::NoseLength => spec.face.nose_length = next,
            Self::NoseBridge => spec.face.nose_bridge = next,
            Self::EyeSize => spec.face.eye_size = next,
            Self::EyeTilt => spec.face.eye_tilt = next,
            Self::BrowRidge => spec.face.brow_ridge = next,
            Self::LipFull => spec.face.lip_fullness = next,
            Self::MouthWidth => spec.face.mouth_width = next,
            Self::Melanin => spec.appearance.melanin = next,
            Self::Hemoglobin => spec.appearance.hemoglobin = next,
            Self::Freckles => spec.appearance.freckles = next,
            Self::SkinRoughness => spec.appearance.skin_roughness = next,
        }
    }
}

fn normalize_ancestry(a: &mut [f32; 3]) {
    let sum = (a[0] + a[1] + a[2]).max(0.01);
    a[0] /= sum;
    a[1] /= sum;
    a[2] /= sum;
}

/// Interactive button actions handled by `handle_creator_ui`.
#[derive(Component, Clone, Debug)]
pub enum UiAction {
    SelectTab(CreatorTab),
    SliderStep(SliderId, f32),
    SliderSet(SliderId, f32),
    ApplyBase(AdultBase),
    CycleHair,
    ToggleHat,
    CycleBeard,
    SetHairColor([f32; 3]),
    SetEyeColor([f32; 3]),
    ApplyOutfitPreset(OutfitPreset),
    CycleTorso,
    CycleLegs,
    CycleCloak,
    CycleArmor,
    CycleGuards,
    CycleBelt,
    CycleHands,
    CycleFootwear,
    CycleMetal,
    CycleWind,
    SetPrimaryDye([f32; 3]),
    SetCloakDye([f32; 3]),
    ToggleWeapons,
    ToggleLod,
    CycleCamera,
    CycleAnim,
    CycleExpression,
    Randomize,
    ResetSpec,
    ApplyHeroPreset(HeroPreset),
    /// Stand a person made from a seed and a data-driven role key in the studio.
    ApplyCast(u64, String),
    /// Make the person one of the species table's, by key.
    SetSpecies(String),
    /// Make the person the next species in the table.
    CycleSpecies,
    /// Take every garment off.
    Undress,
    SavePreset,
    LoadPreset,
    ExportGlb,
}

/// Curated look-dev character archetypes demonstrating facial sculpts, hair grooms, and outfits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeroPreset {
    /// Wide-brimmed hat portrait study.
    Sylvia,
    /// Martial brawler with training gloves.
    Brawler,
    /// Draped half-cape hoplite study.
    Hoplite,
    /// Rugged weathered frontier warden.
    Warden,
    /// Refined bearded scholar.
    Scholar,
    /// Sharp-featured dark-haired acolyte.
    Acolyte,
    /// Printed sundress and auburn bob.
    June,
    /// Satin slip and high ponytail.
    Mira,
    /// Keyhole day dress and a low bun.
    Imani,
}

impl HeroPreset {
    /// Build `(CharacterSpec, HairStyle)` for this look-dev archetype.
    #[allow(clippy::too_many_lines)]
    pub fn build(self) -> (CharacterSpec, HairStyle) {
        let mut s = CharacterSpec {
            lod: LodLevel::Lod0Hero,
            ..Default::default()
        };
        match self {
            Self::June
            | Self::Mira
            | Self::Imani
            | Self::Sylvia
            | Self::Brawler
            | Self::Hoplite => {
                let (json, groom) = match self {
                    Self::Sylvia => (
                        include_str!("../../../assets/people/portraits/sylvia.json"),
                        HairStyle::CenterPart,
                    ),
                    Self::Brawler => (
                        include_str!("../../../assets/people/portraits/brawler.json"),
                        HairStyle::CenterPart,
                    ),
                    Self::Hoplite => (
                        include_str!("../../../assets/people/portraits/hoplite.json"),
                        HairStyle::HighPonytail,
                    ),
                    Self::June => (
                        include_str!("../../../assets/people/portraits/june.json"),
                        HairStyle::SidePartBob,
                    ),
                    Self::Mira => (
                        include_str!("../../../assets/people/portraits/mira.json"),
                        HairStyle::HighPonytail,
                    ),
                    _ => (
                        include_str!("../../../assets/people/portraits/imani.json"),
                        HairStyle::LowBun,
                    ),
                };
                (
                    serde_json::from_str(json).expect("built-in character recipe"),
                    groom,
                )
            }
            Self::Warden => {
                s.seed = 42;
                s.phenotype.height_m = 1.84;
                s.phenotype.age = 44.0;
                s.phenotype.sex = -0.85;
                s.phenotype.muscle = 0.65;
                s.phenotype.weight = 0.10;
                s.phenotype.ancestry = [0.78, 0.08, 0.14];
                s.phenotype.asymmetry = 0.30;
                // Broad, weathered face: heavy jaw, a nose broken once, narrow pale eyes.
                s.face.face_width = 0.25;
                s.face.jaw_width = 0.60;
                s.face.chin_width = 0.35;
                s.face.chin_prominence = 0.40;
                s.face.cheekbones = 0.35;
                s.face.cheek_fullness = -0.20;
                s.face.brow_ridge = 0.30;
                s.face.nose_bridge = 0.55;
                s.face.nose_width = 0.25;
                s.face.nose_length = 0.15;
                s.face.eye_size = -0.25;
                s.face.eye_tilt = -0.15;
                s.face.lip_fullness = -0.30;
                s.face.mouth_width = 0.20;
                s.appearance.melanin = 0.38;
                s.appearance.hemoglobin = 0.50;
                s.appearance.skin_roughness = 0.64;
                s.appearance.freckles = 0.30;
                s.appearance.beard = BeardStyle::ShortBeard;
                s.appearance.hair_color = [0.11, 0.08, 0.06];
                s.appearance.eye_color = [0.26, 0.29, 0.3];
                s.sculpt_overrides.insert("eyeBlinkLeft".into(), 0.036);
                s.sculpt_overrides.insert("eyeBlinkRight".into(), 0.036);
                s.sculpt_overrides.insert("eyeSquintLeft".into(), 0.13);
                s.sculpt_overrides.insert("eyeSquintRight".into(), 0.13);
                s.sculpt_overrides.insert("browDownLeft".into(), 0.07);
                s.sculpt_overrides.insert("browDownRight".into(), 0.07);
                (s, HairStyle::ShortCrop)
            }
            Self::Scholar => {
                s.seed = 108;
                s.phenotype.height_m = 1.80;
                s.phenotype.age = 39.0;
                s.phenotype.sex = -0.75;
                s.phenotype.muscle = 0.20;
                s.phenotype.weight = -0.05;
                s.phenotype.ancestry = [0.85, 0.05, 0.10];
                s.phenotype.asymmetry = 0.12;
                // Long, narrow scholar's face: high forehead, long nose, hollow cheeks, an easy half-smile.
                s.face.face_width = -0.30;
                s.face.jaw_width = 0.05;
                s.face.chin_width = -0.15;
                s.face.chin_height = 0.30;
                s.face.chin_prominence = 0.15;
                s.face.cheekbones = 0.30;
                s.face.cheek_fullness = -0.30;
                s.face.brow_ridge = 0.05;
                s.face.nose_length = 0.50;
                s.face.nose_bridge = 0.25;
                s.face.nose_width = -0.20;
                s.face.eye_size = 0.15;
                s.face.eye_tilt = -0.05;
                s.face.mouth_width = 0.10;
                s.appearance.melanin = 0.20;
                s.appearance.hemoglobin = 0.40;
                s.appearance.skin_roughness = 0.44;
                s.appearance.freckles = 0.05;
                s.appearance.beard = BeardStyle::LightStubble;
                s.appearance.hair_color = [0.15, 0.09, 0.05];
                s.appearance.eye_color = [0.32, 0.2, 0.09];
                s.sculpt_overrides.insert("eyeBlinkLeft".into(), 0.033);
                s.sculpt_overrides.insert("eyeBlinkRight".into(), 0.033);
                s.sculpt_overrides.insert("eyeSquintLeft".into(), 0.09);
                s.sculpt_overrides.insert("eyeSquintRight".into(), 0.09);
                s.sculpt_overrides.insert("mouthSmileLeft".into(), 0.14);
                s.sculpt_overrides.insert("mouthSmileRight".into(), 0.09);
                (s, HairStyle::CenterPart)
            }
            Self::Acolyte => {
                s.seed = 256;
                s.phenotype.height_m = 1.69;
                s.phenotype.age = 28.0;
                s.phenotype.sex = 0.90;
                s.phenotype.muscle = 0.18;
                s.phenotype.weight = -0.15;
                s.phenotype.ancestry = [0.82, 0.04, 0.14];
                s.phenotype.asymmetry = 0.10;
                // Sharp, pale face: high cheekbones over hollow cheeks, pointed chin, upturned eyes.
                s.face.face_width = -0.30;
                s.face.jaw_width = -0.35;
                s.face.chin_width = -0.50;
                s.face.chin_height = 0.15;
                s.face.chin_prominence = 0.25;
                s.face.cheekbones = 0.55;
                s.face.cheek_height = 0.40;
                s.face.cheek_fullness = -0.16;
                s.face.brow_ridge = -0.10;
                s.face.nose_width = -0.40;
                s.face.nose_bridge = 0.15;
                s.face.nose_length = 0.10;
                s.face.eye_size = 0.20;
                s.face.eye_tilt = 0.45;
                s.face.lip_fullness = 0.30;
                s.face.cupids_bow = 0.50;
                s.appearance.melanin = 0.12;
                s.appearance.hemoglobin = 0.30;
                s.appearance.skin_roughness = 0.40;
                s.appearance.freckles = 0.02;
                s.appearance.beard = BeardStyle::CleanShaven;
                s.appearance.hair_color = [0.06, 0.055, 0.055];
                s.appearance.eye_color = [0.24, 0.34, 0.3];
                s.sculpt_overrides.insert("eyeBlinkLeft".into(), 0.036);
                s.sculpt_overrides.insert("eyeBlinkRight".into(), 0.036);
                s.sculpt_overrides.insert("eyeSquintLeft".into(), 0.06);
                s.sculpt_overrides.insert("eyeSquintRight".into(), 0.06);
                (s, HairStyle::LongWaves)
            }
        }
    }

    /// Signature wardrobe preset for this archetype.
    pub fn outfit(self) -> WardrobeSpec {
        match self {
            Self::Sylvia => serde_json::from_str(include_str!(
                "../../../assets/people/portraits/sylvia-wardrobe.json"
            ))
            .expect("built-in wardrobe"),
            Self::Brawler => serde_json::from_str(include_str!(
                "../../../assets/people/portraits/brawler-wardrobe.json"
            ))
            .expect("built-in wardrobe"),
            Self::Hoplite => serde_json::from_str(include_str!(
                "../../../assets/people/portraits/hoplite-wardrobe.json"
            ))
            .expect("built-in wardrobe"),
            Self::June => OutfitPreset::Sundress.build(),
            Self::Mira => OutfitPreset::SlipDress.build(),
            Self::Imani => OutfitPreset::KeyholeDress.build(),
            Self::Warden => OutfitPreset::Ranger.build(),
            Self::Scholar => OutfitPreset::Scholar.build(),
            Self::Acolyte => OutfitPreset::Paladin.build(),
        }
    }

    /// Every look, in the order the panel lists them.
    pub const ALL: [Self; 9] = [
        Self::Warden,
        Self::Scholar,
        Self::Acolyte,
        Self::June,
        Self::Mira,
        Self::Imani,
        Self::Sylvia,
        Self::Brawler,
        Self::Hoplite,
    ];

    /// Finds a look by its label, ignoring case.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|look| look.label().eq_ignore_ascii_case(name))
    }

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sylvia => "Sylvia",
            Self::Brawler => "Brawler",
            Self::Hoplite => "Hoplite",
            Self::June => "June",
            Self::Mira => "Mira",
            Self::Imani => "Imani",
            Self::Warden => "Warden",
            Self::Scholar => "Scholar",
            Self::Acolyte => "Acolyte",
        }
    }
}

/// Built-in sample [`RoleTable`] for `people-studio --cast SEED:ROLE` when no `--cast-table`
/// file is supplied.
#[must_use]
pub fn default_studio_role_table() -> RoleTable {
    let mut table = RoleTable::default();
    let village_cloth = vec![
        [0.19, 0.16, 0.11],
        [0.085, 0.066, 0.045],
        [0.030, 0.050, 0.085],
        [0.115, 0.028, 0.022],
        [0.150, 0.115, 0.030],
        [0.040, 0.065, 0.035],
    ];
    let suit_palette = vec![[0.050, 0.056, 0.064], [0.038, 0.040, 0.045]];
    let roles: [(&str, OutfitPreset, Option<[f32; 3]>, bool); 5] = [
        ("farmer", OutfitPreset::Commoner, None, false),
        ("guard", OutfitPreset::Gambeson, None, false),
        (
            "officer",
            OutfitPreset::CrewDutyJacket,
            Some([0.030, 0.075, 0.250]),
            false,
        ),
        (
            "engineer",
            OutfitPreset::CrewHarness,
            Some([0.46, 0.105, 0.012]),
            true,
        ),
        (
            "technician",
            OutfitPreset::CrewHarness,
            Some([0.46, 0.105, 0.012]),
            false,
        ),
    ];
    for (name, preset, trim, bare_hands) in roles {
        let is_crew = trim.is_some();
        table.insert(RoleProfile {
            id: RoleId::from(name),
            sex: SexPolicy::Any,
            dark_hair_melanin: if is_crew { 0.40 } else { 0.45 },
            greying: if is_crew { [0.4, 1.0] } else { [0.5, 1.0] },
            female_height_m: 1.65,
            male_height_m: 1.78,
            age_range: [22.0, 56.0],
            muscle_range: [0.0, 0.6],
            weight_range: [-0.4, 0.4],
            weight_spread: true,
            ancestry: if is_crew {
                AncestryMix::Cosmopolitan
            } else {
                AncestryMix::LocalWithVisitors {
                    local: [0.82, 0.06, 0.12],
                    visitor_chance: 0.15,
                }
            },
            base_skin_roughness: 0.44,
            max_skin_roughness: 0.64,
            hair_feminine: vec![
                HairStyle::LowBun,
                HairStyle::HighPonytail,
                HairStyle::SidePartBob,
            ],
            hair_masculine: vec![HairStyle::ShortCrop, HairStyle::SweptMedium],
            bald_age: 48.0,
            bald_chance: 0.25,
            beards_masculine: vec![
                BeardStyle::CleanShaven,
                BeardStyle::LightStubble,
                BeardStyle::ShortBeard,
            ],
            outfit: OutfitRule {
                presets: vec![preset],
                disable_cloak: true,
                primary_palette: if is_crew {
                    suit_palette.clone()
                } else {
                    village_cloth.clone()
                },
                secondary_palette: vec![[0.085, 0.066, 0.045], [0.10, 0.09, 0.08]],
                coat_palette: Vec::new(),
                skirt_dye_chance: 0.0,
                fixed_trim: trim,
                trim_from_primary: !is_crew,
                dress_fabric: None,
                leather_tan_range: (!is_crew).then_some([0.7, 1.2]),
                metal_override: is_crew.then_some(MetalKind::ForgedSteel),
                wear_range: [0.15, 0.45],
                ankle_boots: AnkleBootsPolicy::KeepPreset,
                bare_hands,
                hat: (name == "farmer").then(|| HatRule {
                    chance: 0.5,
                    brim_m: [0.085, 0.115],
                    crown_m: [0.10, 0.13],
                    felt_palette: vec![[0.42, 0.33, 0.16], [0.10, 0.08, 0.06]],
                }),
            },
            stoop_bias: 0.0,
            ..RoleProfile::default()
        });
    }
    table
}

/// Marker on the entire right-hand creator panel (toggled by `Tab`).
#[derive(Component)]
pub struct CreatorPanelRoot;

/// Width of the creator panel and its margin, which the camera frames around.
pub const PANEL_FOOTPRINT_PX: f32 = 360.0;

/// Marker on each tab's content container so switching tabs only toggles `Display`.
#[derive(Component)]
pub struct TabPage(pub CreatorTab);

/// Marker on each tab header button so active styling updates cleanly.
#[derive(Component)]
pub struct TabButton(pub CreatorTab);

/// Marker on a slider's numeric text readout.
#[derive(Component)]
pub struct SliderValueText(pub SliderId);

/// Marker on a slider's progress bar fill node.
#[derive(Component)]
pub struct SliderFillBar(pub SliderId);

/// Marker on a slider's track. A click on it sets the value under the pointer.
#[derive(Component)]
pub struct SliderTrack(pub SliderId);

/// Resting and hovered colours of a button.
#[derive(Component, Clone, Copy)]
pub struct ButtonTone {
    rest: Color,
    hover: Color,
}

/// Which colour choice a swatch belongs to, with the value it applies.
#[derive(Component, Clone, Copy)]
pub enum Swatch {
    Hair([f32; 3]),
    Eye([f32; 3]),
    PrimaryDye([f32; 3]),
    CloakDye([f32; 3]),
}

impl Swatch {
    fn action(self) -> UiAction {
        match self {
            Self::Hair(rgb) => UiAction::SetHairColor(rgb),
            Self::Eye(rgb) => UiAction::SetEyeColor(rgb),
            Self::PrimaryDye(rgb) => UiAction::SetPrimaryDye(rgb),
            Self::CloakDye(rgb) => UiAction::SetCloakDye(rgb),
        }
    }

    fn is_selected(self, state: &ViewerState) -> bool {
        let (rgb, current) = match self {
            Self::Hair(rgb) => (rgb, state.spec.appearance.hair_color),
            Self::Eye(rgb) => (rgb, state.spec.appearance.eye_color),
            Self::PrimaryDye(rgb) => (rgb, state.wardrobe.primary_dye),
            Self::CloakDye(rgb) => (rgb, state.wardrobe.cloak_dye),
        };
        rgb.iter().zip(current).all(|(a, b)| (a - b).abs() < 1e-4)
    }
}

/// Marker on dynamic label text inside cycle/toggle buttons.
#[derive(Component, Clone, Copy)]
pub enum DynamicLabel {
    Species,
    Hat,
    Hair,
    Beard,
    Torso,
    Legs,
    Cloak,
    Armor,
    Guards,
    Belt,
    Hands,
    Footwear,
    Metal,
    Wind,
    Weapons,
    Lod,
    Camera,
    Anim,
    Expression,
}

/// The panel's palette: warm neutrals with one amber accent.
mod theme {
    use bevy::prelude::Color;

    pub const PANEL: Color = Color::srgba(0.075, 0.073, 0.072, 0.94);
    pub const PANEL_EDGE: Color = Color::srgba(1.0, 0.96, 0.9, 0.09);
    pub const SURFACE: Color = Color::srgb(0.135, 0.132, 0.13);
    pub const SURFACE_HOVER: Color = Color::srgb(0.2, 0.195, 0.19);
    pub const TRACK: Color = Color::srgb(0.17, 0.166, 0.162);
    pub const ACCENT: Color = Color::srgb(0.86, 0.62, 0.31);
    pub const ACCENT_HOVER: Color = Color::srgb(0.95, 0.72, 0.42);
    pub const ON_ACCENT: Color = Color::srgb(0.1, 0.08, 0.05);
    pub const TEXT: Color = Color::srgb(0.92, 0.9, 0.87);
    pub const TEXT_MUTED: Color = Color::srgb(0.6, 0.58, 0.55);
    pub const SWATCH_EDGE: Color = Color::srgba(1.0, 1.0, 1.0, 0.14);

    pub const RADIUS: f32 = 6.0;
}

const FABRIC_DYE_SWATCHES: &[([f32; 3], Color)] = &[
    ([0.035, 0.046, 0.042], Color::srgb(0.18, 0.24, 0.22)), // Ranger Pine
    ([0.045, 0.075, 0.115], Color::srgb(0.20, 0.30, 0.42)), // Slate Navy
    ([0.042, 0.022, 0.095], Color::srgb(0.24, 0.16, 0.38)), // Royal Plum
    ([0.110, 0.018, 0.026], Color::srgb(0.42, 0.12, 0.15)), // Oxblood Crimson
    ([0.085, 0.058, 0.032], Color::srgb(0.34, 0.25, 0.16)), // Weathered Umber
    ([0.030, 0.030, 0.034], Color::srgb(0.16, 0.16, 0.18)), // Obsidian Charcoal
];

const CLOAK_DYE_SWATCHES: &[([f32; 3], Color)] = &[
    ([0.024, 0.056, 0.036], Color::srgb(0.14, 0.28, 0.20)), // Forest Moss
    ([0.110, 0.018, 0.026], Color::srgb(0.42, 0.12, 0.15)), // War Crimson
    ([0.022, 0.034, 0.095], Color::srgb(0.14, 0.20, 0.38)), // Midnight Sapphire
    ([0.075, 0.052, 0.036], Color::srgb(0.30, 0.22, 0.16)), // Homespun Brown
    ([0.032, 0.032, 0.036], Color::srgb(0.16, 0.16, 0.18)), // Nightwatch Black
    ([0.160, 0.135, 0.095], Color::srgb(0.46, 0.41, 0.32)), // Winter Cream
];

const HAIR_SWATCHES: &[([f32; 3], Color)] = &[
    ([0.06, 0.05, 0.045], Color::srgb(0.08, 0.07, 0.07)), // Jet Black
    ([0.14, 0.09, 0.055], Color::srgb(0.18, 0.12, 0.08)), // Espresso
    ([0.24, 0.14, 0.075], Color::srgb(0.32, 0.19, 0.11)), // Chestnut
    ([0.38, 0.16, 0.070], Color::srgb(0.48, 0.21, 0.10)), // Auburn
    ([0.55, 0.44, 0.240], Color::srgb(0.68, 0.56, 0.34)), // Warm Blonde
    ([0.52, 0.52, 0.540], Color::srgb(0.62, 0.63, 0.66)), // Silver Grey
];

const EYE_SWATCHES: &[([f32; 3], Color)] = &[
    ([0.18, 0.11, 0.06], Color::srgb(0.28, 0.17, 0.10)), // Dark Brown
    ([0.30, 0.24, 0.10], Color::srgb(0.42, 0.34, 0.16)), // Hazel
    ([0.46, 0.30, 0.09], Color::srgb(0.62, 0.42, 0.15)), // Amber
    ([0.14, 0.36, 0.22], Color::srgb(0.20, 0.52, 0.34)), // Emerald
    ([0.16, 0.34, 0.52], Color::srgb(0.24, 0.48, 0.72)), // Steel Blue
    ([0.36, 0.52, 0.62], Color::srgb(0.50, 0.70, 0.82)), // Ice Blue
];

/// The outfit preset of a panel label, ignoring case.
pub fn outfit_by_label(name: &str) -> Option<OutfitPreset> {
    OUTFITS
        .iter()
        .find(|(label, _)| label.eq_ignore_ascii_case(name))
        .map(|&(_, preset)| preset)
}

const OUTFITS: &[(&str, OutfitPreset)] = &[
    ("Traveler", OutfitPreset::Traveler),
    ("Gambeson", OutfitPreset::Gambeson),
    ("Ranger", OutfitPreset::Ranger),
    ("Paladin", OutfitPreset::Paladin),
    ("Scholar", OutfitPreset::Scholar),
    ("Robe", OutfitPreset::Robe),
    ("Tunic", OutfitPreset::Commoner),
    ("Sundress", OutfitPreset::Sundress),
    ("Slip", OutfitPreset::SlipDress),
    ("Keyhole", OutfitPreset::KeyholeDress),
];

fn label(text: &str, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    )
}

fn row(gap: f32) -> Node {
    Node {
        width: Val::Percent(100.0),
        column_gap: Val::Px(gap),
        row_gap: Val::Px(gap),
        align_items: AlignItems::Center,
        ..default()
    }
}

/// Spawn the collapsible right-hand creator panel, with a row for each slider in
/// `sliders`, the pack's own.
#[allow(clippy::too_many_lines)]
pub fn spawn_creator_ui(commands: &mut Commands, initial_tab: CreatorTab, sliders: &[SliderDef]) {
    commands
        .spawn((
            CreatorPanelRoot,
            Hovered::default(),
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(14.0),
                right: Val::Px(14.0),
                bottom: Val::Px(14.0),
                width: Val::Px(PANEL_FOOTPRINT_PX - 28.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(14.0)),
                row_gap: Val::Px(12.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(12.0)),
                ..default()
            },
            BackgroundColor(theme::PANEL),
            BorderColor::all(theme::PANEL_EDGE),
        ))
        .with_children(|root| {
            root.spawn(Node {
                width: Val::Percent(100.0),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Baseline,
                ..default()
            })
            .with_children(|header| {
                header.spawn(label("Character studio", 16.0, theme::TEXT));
                header.spawn(label("Tab hides", 10.5, theme::TEXT_MUTED));
            });

            // Tabs: one segmented control.
            root.spawn((
                Node {
                    padding: UiRect::all(Val::Px(3.0)),
                    border_radius: BorderRadius::all(Val::Px(theme::RADIUS + 2.0)),
                    ..row(2.0)
                },
                BackgroundColor(theme::SURFACE),
            ))
            .with_children(|tabs| {
                for tab in CreatorTab::ALL {
                    tabs.spawn((
                        TabButton(tab),
                        UiAction::SelectTab(tab),
                        Hovered::default(),
                        Node {
                            flex_grow: 1.0,
                            flex_basis: Val::Px(0.0),
                            height: Val::Px(26.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border_radius: BorderRadius::all(Val::Px(theme::RADIUS)),
                            ..default()
                        },
                        BackgroundColor(Color::NONE),
                    ))
                    .with_child(label(tab.label(), 11.5, theme::TEXT));
                }
            });

            root.spawn(Node {
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::clip(),
                ..default()
            })
            .with_children(|pages| {
                spawn_tab_page(pages, CreatorTab::Species, initial_tab, |p| {
                    spawn_cycle_row(p, "Species", DynamicLabel::Species, UiAction::CycleSpecies);
                    // The pack's sliders in two columns: the head's, then the face's and
                    // the body's.
                    let is_head = |name: &str| {
                        ["ears.", "head.", "forehead.", "brows.", "eyes.", "jaw."]
                            .iter()
                            .any(|group| name.starts_with(group))
                    };
                    let ids: Vec<(SliderId, bool)> = (0..sliders.len())
                        .filter_map(|i| {
                            let id = SliderId::Pack(u16::try_from(i).ok()?);
                            Some((id, is_head(&sliders[i].name)))
                        })
                        .collect();
                    if ids.is_empty() {
                        section(p, "This pack declares no sliders");
                        return;
                    }
                    p.spawn(Node {
                        align_items: AlignItems::FlexStart,
                        ..row(10.0)
                    })
                    .with_children(|columns| {
                        for (title, head) in [("Head", true), ("Face and body", false)] {
                            columns
                                .spawn(Node {
                                    flex_basis: Val::Px(0.0),
                                    flex_grow: 1.0,
                                    min_width: Val::Px(0.0),
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(2.0),
                                    ..default()
                                })
                                .with_children(|column| {
                                    section(column, title);
                                    for &(id, _) in ids.iter().filter(|(_, h)| *h == head) {
                                        spawn_compact_slider_row(column, id, &id.label(sliders));
                                    }
                                });
                        }
                    });
                });

                spawn_tab_page(pages, CreatorTab::Body, initial_tab, |p| {
                    section(p, "Start from");
                    p.spawn(row(6.0)).with_children(|r| {
                        button(r, "Adult male", UiAction::ApplyBase(AdultBase::Male), false);
                        button(
                            r,
                            "Adult female",
                            UiAction::ApplyBase(AdultBase::Female),
                            false,
                        );
                    });
                    section(p, "Build");
                    for id in [
                        SliderId::Height,
                        SliderId::Age,
                        SliderId::Sex,
                        SliderId::Weight,
                        SliderId::Muscle,
                        SliderId::Shoulders,
                        SliderId::Hips,
                    ] {
                        spawn_slider_row(p, id);
                    }
                    section(p, "Ancestry");
                    for id in [
                        SliderId::AncCaucasian,
                        SliderId::AncAfrican,
                        SliderId::AncAsian,
                    ] {
                        spawn_slider_row(p, id);
                    }
                });

                spawn_tab_page(pages, CreatorTab::Figure, initial_tab, |p| {
                    section(p, "Bust");
                    for id in [
                        SliderId::BustVolume,
                        SliderId::BustLift,
                        SliderId::BustSpacing,
                        SliderId::BustFirmness,
                    ] {
                        spawn_slider_row(p, id);
                    }
                    section(p, "Waist and legs");
                    for id in [SliderId::Waist, SliderId::Seat, SliderId::Thigh] {
                        spawn_slider_row(p, id);
                    }
                });

                spawn_tab_page(pages, CreatorTab::Face, initial_tab, |p| {
                    let structure = [
                        SliderId::FaceWidth,
                        SliderId::JawWidth,
                        SliderId::ChinWidth,
                        SliderId::ChinHeight,
                        SliderId::ChinProm,
                        SliderId::CheekHeight,
                        SliderId::Cheekbones,
                        SliderId::CheekFull,
                    ];
                    let features = [
                        SliderId::EyeSize,
                        SliderId::EyeTilt,
                        SliderId::BrowRidge,
                        SliderId::NoseWidth,
                        SliderId::NoseLength,
                        SliderId::NoseBridge,
                        SliderId::MouthWidth,
                        SliderId::LipFull,
                        SliderId::CupidsBow,
                    ];
                    p.spawn(Node {
                        align_items: AlignItems::FlexStart,
                        ..row(12.0)
                    })
                    .with_children(|columns| {
                        for (title, controls) in [
                            ("Structure", structure.as_slice()),
                            ("Features", features.as_slice()),
                        ] {
                            columns
                                .spawn(Node {
                                    flex_basis: Val::Px(0.0),
                                    flex_grow: 1.0,
                                    min_width: Val::Px(0.0),
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(6.0),
                                    ..default()
                                })
                                .with_children(|column| {
                                    section(column, title);
                                    for id in controls {
                                        spawn_slider_row(column, *id);
                                    }
                                });
                        }
                    });
                });

                spawn_tab_page(pages, CreatorTab::Look, initial_tab, |p| {
                    section(p, "Skin");
                    for id in [
                        SliderId::Melanin,
                        SliderId::Hemoglobin,
                        SliderId::Freckles,
                        SliderId::SkinRoughness,
                    ] {
                        spawn_slider_row(p, id);
                    }
                    section(p, "Hair");
                    spawn_cycle_row(p, "Style", DynamicLabel::Hair, UiAction::CycleHair);
                    spawn_cycle_row(p, "Facial hair", DynamicLabel::Beard, UiAction::CycleBeard);
                    spawn_cycle_row(p, "Brimmed hat", DynamicLabel::Hat, UiAction::ToggleHat);
                    spawn_swatch_row(p, "Colour", HAIR_SWATCHES, Swatch::Hair);
                    section(p, "Eyes");
                    spawn_swatch_row(p, "Iris", EYE_SWATCHES, Swatch::Eye);
                });

                spawn_tab_page(pages, CreatorTab::Gear, initial_tab, |p| {
                    section(p, "Outfits");
                    p.spawn(Node {
                        flex_wrap: FlexWrap::Wrap,
                        ..row(4.0)
                    })
                    .with_children(|grid| {
                        for &(name, preset) in OUTFITS {
                            grid.spawn(Node {
                                width: Val::Percent(18.4),
                                ..default()
                            })
                            .with_children(|cell| {
                                button(cell, name, UiAction::ApplyOutfitPreset(preset), false);
                            });
                        }
                    });
                    section(p, "Pieces");
                    spawn_cycle_row(p, "Torso", DynamicLabel::Torso, UiAction::CycleTorso);
                    spawn_cycle_row(p, "Legs", DynamicLabel::Legs, UiAction::CycleLegs);
                    spawn_cycle_row(p, "Cloak", DynamicLabel::Cloak, UiAction::CycleCloak);
                    spawn_cycle_controls(
                        p,
                        "Armour",
                        &[
                            (DynamicLabel::Armor, UiAction::CycleArmor, 98.0),
                            (DynamicLabel::Guards, UiAction::CycleGuards, 98.0),
                        ],
                    );
                    spawn_cycle_controls(
                        p,
                        "Belt / Hands",
                        &[
                            (DynamicLabel::Belt, UiAction::CycleBelt, 98.0),
                            (DynamicLabel::Hands, UiAction::CycleHands, 98.0),
                        ],
                    );
                    spawn_cycle_row(
                        p,
                        "Footwear",
                        DynamicLabel::Footwear,
                        UiAction::CycleFootwear,
                    );
                    spawn_cycle_row(p, "Metal", DynamicLabel::Metal, UiAction::CycleMetal);
                    spawn_cycle_row(p, "Weapons", DynamicLabel::Weapons, UiAction::ToggleWeapons);
                    section(p, "Dye");
                    spawn_swatch_row(p, "Fabric", FABRIC_DYE_SWATCHES, Swatch::PrimaryDye);
                    spawn_swatch_row(p, "Cloak", CLOAK_DYE_SWATCHES, Swatch::CloakDye);
                });

                spawn_tab_page(pages, CreatorTab::Scene, initial_tab, |p| {
                    section(p, "Shot");
                    spawn_cycle_row(p, "Framing", DynamicLabel::Camera, UiAction::CycleCamera);
                    section(p, "Motion");
                    spawn_cycle_row(p, "Animation", DynamicLabel::Anim, UiAction::CycleAnim);
                    spawn_cycle_row(
                        p,
                        "Expression",
                        DynamicLabel::Expression,
                        UiAction::CycleExpression,
                    );
                    spawn_cycle_row(p, "Cloth wind", DynamicLabel::Wind, UiAction::CycleWind);
                    section(p, "Mesh");
                    spawn_cycle_row(p, "Detail", DynamicLabel::Lod, UiAction::ToggleLod);
                });
            });

            // Footer: complete looks, then file actions.
            root.spawn(Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..default()
            })
            .with_children(|footer| {
                section(footer, "Looks");
                footer
                    .spawn(Node {
                        flex_wrap: FlexWrap::Wrap,
                        ..row(4.0)
                    })
                    .with_children(|grid| {
                        for look in HeroPreset::ALL {
                            grid.spawn(Node {
                                width: Val::Percent(30.0),
                                flex_grow: 1.0,
                                ..default()
                            })
                            .with_children(|cell| {
                                button(cell, look.label(), UiAction::ApplyHeroPreset(look), false);
                            });
                        }
                    });
                footer
                    .spawn(Node {
                        margin: UiRect::top(Val::Px(6.0)),
                        ..row(6.0)
                    })
                    .with_children(|r| {
                        button(r, "Randomize", UiAction::Randomize, true);
                        button(r, "Reset", UiAction::ResetSpec, false);
                    });
                footer.spawn(row(6.0)).with_children(|r| {
                    button(r, "Save", UiAction::SavePreset, false);
                    button(r, "Load", UiAction::LoadPreset, false);
                    button(r, "Export GLB", UiAction::ExportGlb, false);
                });
            });
        });
}

fn spawn_tab_page(
    parent: &mut ChildSpawnerCommands<'_>,
    tab: CreatorTab,
    initial_tab: CreatorTab,
    build: impl FnOnce(&mut ChildSpawnerCommands<'_>),
) {
    parent
        .spawn((
            TabPage(tab),
            Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                display: if tab == initial_tab {
                    Display::Flex
                } else {
                    Display::None
                },
                ..default()
            },
        ))
        .with_children(build);
}

/// A small heading over a group of controls.
fn section(parent: &mut ChildSpawnerCommands<'_>, title: &str) {
    parent
        .spawn(Node {
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        })
        .with_child(label(&title.to_uppercase(), 9.5, theme::TEXT_MUTED));
}

/// A text button. `primary` marks the one action a row leads with.
fn button(parent: &mut ChildSpawnerCommands<'_>, text: &str, action: UiAction, primary: bool) {
    let (tone, text_color) = if primary {
        (
            ButtonTone {
                rest: theme::ACCENT,
                hover: theme::ACCENT_HOVER,
            },
            theme::ON_ACCENT,
        )
    } else {
        (
            ButtonTone {
                rest: theme::SURFACE,
                hover: theme::SURFACE_HOVER,
            },
            theme::TEXT,
        )
    };
    parent
        .spawn((
            action,
            tone,
            Hovered::default(),
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                height: Val::Px(27.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(theme::RADIUS)),
                ..default()
            },
            BackgroundColor(tone.rest),
        ))
        .with_child(label(text, 11.5, text_color));
}

/// A one-line slider: its name, the track and the value, with no step buttons.
fn spawn_compact_slider_row(parent: &mut ChildSpawnerCommands<'_>, id: SliderId, name: &str) {
    parent.spawn(row(4.0)).with_children(|line| {
        line.spawn(Node {
            width: Val::Px(74.0),
            overflow: Overflow::clip(),
            ..default()
        })
        .with_child((label(name, 9.0, theme::TEXT), TextLayout::no_wrap()));
        line.spawn((
            SliderTrack(id),
            Node {
                flex_grow: 1.0,
                height: Val::Px(14.0),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .with_children(|track| {
            track
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(4.0),
                        border_radius: BorderRadius::all(Val::Px(2.0)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(theme::TRACK),
                    Pickable::IGNORE,
                ))
                .with_child((
                    SliderFillBar(id),
                    Node {
                        width: Val::Percent(50.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(theme::ACCENT),
                    Pickable::IGNORE,
                ));
        });
        line.spawn(Node {
            width: Val::Px(28.0),
            justify_content: JustifyContent::FlexEnd,
            ..default()
        })
        .with_child((SliderValueText(id), label("0.00", 9.5, theme::TEXT_MUTED)));
    });
}

fn spawn_slider_row(parent: &mut ChildSpawnerCommands<'_>, id: SliderId) {
    let (name, _, _, _) = id.meta();
    parent
        .spawn(Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(3.0),
            ..default()
        })
        .with_children(|slider| {
            slider
                .spawn(Node {
                    justify_content: JustifyContent::SpaceBetween,
                    ..row(0.0)
                })
                .with_children(|header| {
                    header.spawn(label(name, 11.0, theme::TEXT));
                    header.spawn((SliderValueText(id), label("0.00", 11.0, theme::TEXT_MUTED)));
                });
            slider.spawn(row(6.0)).with_children(|controls| {
                spawn_step_btn(controls, "-", UiAction::SliderStep(id, -1.0));
                // The track is taller than the bar drawn in it, so it is easy to hit.
                controls
                    .spawn((
                        SliderTrack(id),
                        Node {
                            flex_grow: 1.0,
                            height: Val::Px(16.0),
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ))
                    .with_children(|track| {
                        track
                            .spawn((
                                Node {
                                    width: Val::Percent(100.0),
                                    height: Val::Px(5.0),
                                    border_radius: BorderRadius::all(Val::Px(2.5)),
                                    overflow: Overflow::clip(),
                                    ..default()
                                },
                                BackgroundColor(theme::TRACK),
                                Pickable::IGNORE,
                            ))
                            .with_child((
                                SliderFillBar(id),
                                Node {
                                    width: Val::Percent(50.0),
                                    height: Val::Percent(100.0),
                                    ..default()
                                },
                                BackgroundColor(theme::ACCENT),
                                Pickable::IGNORE,
                            ));
                    });
                spawn_step_btn(controls, "+", UiAction::SliderStep(id, 1.0));
            });
        });
}

fn spawn_step_btn(parent: &mut ChildSpawnerCommands<'_>, sym: &str, action: UiAction) {
    let tone = ButtonTone {
        rest: theme::SURFACE,
        hover: theme::SURFACE_HOVER,
    };
    parent
        .spawn((
            action,
            tone,
            Hovered::default(),
            Node {
                width: Val::Px(20.0),
                height: Val::Px(18.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(tone.rest),
        ))
        .with_child(label(sym, 12.0, theme::TEXT_MUTED));
}

fn spawn_cycle_row(
    parent: &mut ChildSpawnerCommands<'_>,
    name: &str,
    dyn_label: DynamicLabel,
    action: UiAction,
) {
    spawn_cycle_controls(parent, name, &[(dyn_label, action, 200.0)]);
}

/// A named row of buttons that each step through the options of one choice.
fn spawn_cycle_controls(
    parent: &mut ChildSpawnerCommands<'_>,
    name: &str,
    controls: &[(DynamicLabel, UiAction, f32)],
) {
    let tone = ButtonTone {
        rest: theme::SURFACE,
        hover: theme::SURFACE_HOVER,
    };
    parent
        .spawn(Node {
            justify_content: JustifyContent::SpaceBetween,
            ..row(4.0)
        })
        .with_children(|cycle| {
            cycle
                .spawn(Node {
                    flex_grow: 1.0,
                    ..default()
                })
                .with_child(label(name, 11.5, theme::TEXT));
            for (dyn_label, action, width) in controls {
                cycle
                    .spawn((
                        action.clone(),
                        tone,
                        Hovered::default(),
                        Node {
                            width: Val::Px(*width),
                            height: Val::Px(25.0),
                            padding: UiRect::horizontal(Val::Px(9.0)),
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            border_radius: BorderRadius::all(Val::Px(theme::RADIUS)),
                            ..default()
                        },
                        BackgroundColor(tone.rest),
                    ))
                    .with_children(|b| {
                        b.spawn((*dyn_label, label("", 11.5, theme::TEXT)));
                        b.spawn(label(">", 11.0, theme::TEXT_MUTED));
                    });
            }
        });
}

fn spawn_swatch_row(
    parent: &mut ChildSpawnerCommands<'_>,
    name: &str,
    swatches: &[([f32; 3], Color)],
    kind: fn([f32; 3]) -> Swatch,
) {
    parent
        .spawn(Node {
            justify_content: JustifyContent::SpaceBetween,
            ..row(4.0)
        })
        .with_children(|line| {
            line.spawn(Node {
                flex_grow: 1.0,
                ..default()
            })
            .with_child(label(name, 11.5, theme::TEXT));
            line.spawn(Node {
                width: Val::Px(200.0),
                column_gap: Val::Px(5.0),
                ..default()
            })
            .with_children(|chips| {
                for &(rgb, shown) in swatches {
                    let swatch = kind(rgb);
                    chips.spawn((
                        swatch,
                        swatch.action(),
                        Node {
                            flex_grow: 1.0,
                            height: Val::Px(22.0),
                            border: UiRect::all(Val::Px(2.0)),
                            border_radius: BorderRadius::all(Val::Px(theme::RADIUS)),
                            ..default()
                        },
                        BackgroundColor(shown),
                        BorderColor::all(theme::SWATCH_EDGE),
                    ));
                }
            });
        });
}

/// Sets a slider to the value under a click on its track.
pub fn on_slider_track_click(
    click: On<PointerClick>,
    tracks: Query<(&SliderTrack, &ComputedNode, &UiGlobalTransform)>,
    mut pending: ResMut<crate::PendingUiActions>,
) {
    let Ok((track, node, transform)) = tracks.get(click.entity) else {
        return;
    };
    if click.button != PointerButton::Primary {
        return;
    }
    let physical = click.pointer.position / node.inverse_scale_factor;
    if let Some(local) = node.normalize_point(*transform, physical) {
        let fraction = (local.x + 0.5).clamp(0.0, 1.0);
        pending.0.push(UiAction::SliderSet(track.0, fraction));
    }
}

/// Lightens a button under the pointer.
pub fn tint_hovered_buttons(
    mut buttons: Query<(&Hovered, &ButtonTone, &mut BackgroundColor), Changed<Hovered>>,
) {
    for (hovered, tone, mut background) in &mut buttons {
        background.0 = if hovered.get() { tone.hover } else { tone.rest };
    }
}

/// Refresh all slider readouts, fill bars, tab visibility, and dynamic button labels.
#[allow(clippy::too_many_arguments)]
pub fn sync_creator_ui(
    state: Res<ViewerState>,
    mut panel_q: Query<&mut Node, With<CreatorPanelRoot>>,
    mut pages_q: Query<(&TabPage, &mut Node), Without<CreatorPanelRoot>>,
    mut tab_btns: Query<(&TabButton, &Hovered, &Children, &mut BackgroundColor)>,
    mut text_colors: Query<&mut TextColor>,
    mut val_texts: Query<(&SliderValueText, &mut Text)>,
    mut fill_bars: Query<
        (&SliderFillBar, &mut Node),
        (Without<CreatorPanelRoot>, Without<TabPage>),
    >,
    mut dyn_labels: Query<(&DynamicLabel, &mut Text), Without<SliderValueText>>,
    mut swatches: Query<(&Swatch, &mut BorderColor)>,
) {
    for mut node in &mut panel_q {
        node.display = if state.show_ui {
            Display::Flex
        } else {
            Display::None
        };
    }
    for (page, mut node) in &mut pages_q {
        node.display = if page.0 == state.active_tab {
            Display::Flex
        } else {
            Display::None
        };
    }
    for (btn, hovered, children, mut bg) in &mut tab_btns {
        let active = btn.0 == state.active_tab;
        bg.0 = if active {
            theme::ACCENT
        } else if hovered.get() {
            theme::SURFACE_HOVER
        } else {
            Color::NONE
        };
        for child in children {
            if let Ok(mut color) = text_colors.get_mut(*child) {
                color.0 = if active {
                    theme::ON_ACCENT
                } else {
                    theme::TEXT_MUTED
                };
            }
        }
    }
    let sliders = &state.pack_sliders;
    for (sv, mut text) in &mut val_texts {
        let v = sv.0.get(&state.spec, sliders);
        text.0 = match sv.0 {
            SliderId::Height => format!("{v:.2} m"),
            SliderId::Age => format!("{v:.0}"),
            _ => format!("{v:+.2}"),
        };
    }
    for (bar, mut node) in &mut fill_bars {
        let (lo, hi) = bar.0.range(&state.spec, sliders);
        let span = (hi - lo).abs().max(1e-6);
        let pct = ((bar.0.get(&state.spec, sliders) - lo) / span).clamp(0.0, 1.0) * 100.0;
        node.width = Val::Percent(pct);
    }
    for (swatch, mut border) in &mut swatches {
        *border = BorderColor::all(if swatch.is_selected(&state) {
            theme::TEXT
        } else {
            theme::SWATCH_EDGE
        });
    }
    for (lbl, mut text) in &mut dyn_labels {
        text.0 = match *lbl {
            DynamicLabel::Species => state
                .spec
                .species
                .as_ref()
                .map_or("Human (library)", |species| species.label.as_str())
                .into(),
            DynamicLabel::Hat => on_off(state.wardrobe.hat.is_some()).into(),
            DynamicLabel::Hair => state.hair_style.label().into(),
            DynamicLabel::Beard => state.spec.appearance.beard.label().into(),
            DynamicLabel::Torso => state.wardrobe.torso.label().into(),
            DynamicLabel::Legs => state.wardrobe.legs.label().into(),
            DynamicLabel::Cloak => state.wardrobe.cloak.label().into(),
            DynamicLabel::Armor => state.wardrobe.armor.label().into(),
            DynamicLabel::Guards => match state.wardrobe.pauldron_pattern() {
                None => "No guards",
                Some(p) if p == PauldronPattern::compact() => "Compact",
                Some(p) if p == PauldronPattern::heavy() => "Heavy",
                Some(_) => "Custom",
            }
            .into(),
            DynamicLabel::Belt => state.wardrobe.belt.label().into(),
            DynamicLabel::Hands => state.wardrobe.hands.label().into(),
            DynamicLabel::Footwear => state.wardrobe.footwear.label().into(),
            DynamicLabel::Metal => state.wardrobe.metal.label().into(),
            DynamicLabel::Wind => state.wind_mode.label().into(),
            DynamicLabel::Weapons => on_off(state.show_weapons).into(),
            DynamicLabel::Lod => if state.spec.lod == LodLevel::Lod0Hero {
                "Hero"
            } else {
                "Gameplay cage"
            }
            .into(),
            DynamicLabel::Camera => state.camera_preset.label().into(),
            DynamicLabel::Anim => state.anim_mode.label().into(),
            DynamicLabel::Expression => state.expression.label().into(),
        };
    }
}

const fn on_off(b: bool) -> &'static str {
    if b { "On" } else { "Off" }
}

/// Serializable preset bundle saved to `out/preset.json`.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedPreset {
    /// Complete deterministic character specification.
    pub spec: CharacterSpec,
    /// Selected hairstyle.
    pub hair_style: HairStyle,
    /// Complete customizable Ashlar wardrobe & armour specification.
    #[serde(default)]
    pub wardrobe: WardrobeSpec,
    /// Weapons toggle.
    pub show_weapons: bool,
}

/// Helper to cycle `BeardStyle` cleanly on the spec.
pub fn cycle_beard(spec: &mut CharacterSpec) -> BeardStyle {
    spec.appearance.beard = spec.appearance.beard.next();
    spec.appearance.beard
}

/// Helper to reset `CharacterSpec` to a flattering studio hero baseline.
pub fn default_studio_spec() -> CharacterSpec {
    let mut spec = CharacterSpec {
        lod: LodLevel::Lod0Hero,
        ..Default::default()
    };
    spec.phenotype.sex = 0.15;
    spec.phenotype.muscle = 0.28;
    spec.face.cheekbones = 0.25;
    spec.face.jaw_width = 0.15;
    spec.appearance.melanin = 0.28;
    spec.appearance.hemoglobin = 0.44;
    spec.appearance.freckles = 0.18;
    spec.appearance.hair_color = [0.20, 0.12, 0.065];
    spec
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_looks_round_trip_and_fit_their_signature_pieces() {
        let pack = ashlar_people::build_synthetic_pack();
        for (preset, piece) in [
            (HeroPreset::Sylvia, "brim_hat"),
            (HeroPreset::Brawler, "training_gloves"),
            (HeroPreset::Hoplite, "half_cape_sash"),
        ] {
            let (mut spec, _) = preset.build();
            let starting_volume = spec.body_sculpt.bust_volume;
            SliderId::BustVolume.step(&mut spec, &[], 1.);
            assert!(SliderId::BustVolume.get(&spec, &[]) > starting_volume);
            let json = serde_json::to_string(&spec).expect("serialize character");
            assert_eq!(spec, serde_json::from_str(&json).expect("reload character"));
            let dressed = ashlar_people_wardrobe::assemble_wardrobe(
                &pack,
                &spec,
                &preset.outfit(),
                &ashlar_people_wardrobe::EquipmentLoadout::default(),
            )
            .expect("fit complete look");
            if matches!(preset, HeroPreset::Sylvia) {
                assert_eq!(
                    dressed.hair_clip_mode,
                    ashlar_people::HairClipMode::UnderBrim
                );
            }
            let mesh = dressed
                .skinned_equipment
                .iter()
                .find(|m| m.name == piece)
                .expect("signature piece");
            assert!(!mesh.positions.is_empty() && mesh.positions.iter().all(|p| p.is_finite()));
        }
    }
}
