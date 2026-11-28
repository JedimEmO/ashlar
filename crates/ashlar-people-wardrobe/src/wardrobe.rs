//! Declarative, Ashlar-aligned customizable wardrobe, armour, and extensible
//! [`EquipmentRegistry`] architecture.
//!
//! Design principles (matching `ashlar`):
//! 1. **Declarative, serializable specs** ([`WardrobeSpec`]) describe *what* a
//!    character wears (slot styles, dyes, metal finishes, trim, wear) cleanly
//!    decoupled from geometry generation.
//! 2. **Content-keyed material bindings** (`"cloth:gambeson"`, `"cloth:cloak"`,
//!    `"leather:brigandine"`, `"metal:forged_steel"`) carry typed
//!    [`ashlar_people::MaterialParam`] overrides (`"dye"`, `"trim"`, `"wear"`).
//! 3. **Extensible slot registry** ([`EquipmentRegistry`]) maps
//!    `(EquipmentSlot, recipe_key)` to [`EquipmentPartBuilder`] implementations
//!    so downstream games can register custom garments, cloaks, and armour sets
//!    without modifying core fitting or cloth simulation.

use std::collections::{BTreeMap, HashMap};

use ashlar_people::{
    BakedMesh, BodyPack, BodyRegion, BodyRegionMask, CharacterSpec, EvalError, HairClipMode,
    MaterialBinding, MaterialParam, generate_character,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    EquipmentLoadout, EquippedCharacter,
    tailor::{
        ArmorArchetype, BodyProfile, CloakCut, TailoredOutput, build_armor_over_surface,
        build_belt_panels, build_cloak_over_surface, build_cloth_colliders, make_material_binding,
    },
};

/// Errors produced during wardrobe resolution and character assembly.
#[derive(Debug, Error)]
pub enum WardrobeError {
    /// An outfit references a recipe missing from its registry.
    #[error("no equipment recipe {key:?} registered for slot {slot:?}")]
    UnknownRecipe {
        /// Wardrobe slot requesting the recipe.
        slot: EquipmentSlot,
        /// Missing registry key.
        key: String,
    },
    /// Underlying character evaluation failed.
    #[error(transparent)]
    Eval(#[from] EvalError),
}

/// Modular equipment slot for composable wardrobe & armour layering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EquipmentSlot {
    /// Upper torso garment + sleeves + lower skirt/coattails.
    Torso,
    /// A garment worn over the torso garment: a coat, a jacket or a harness. Only a recipe
    /// named in [`WardrobeSpec::custom_slots`] (or [`OutfitSpec::slots`]) fills it.
    Outer,
    /// Trousers / breeches.
    Legs,
    /// Waist belt, buckle, and optional hanging cloth tabard.
    Belt,
    /// Boots / armoured shin greaves.
    Footwear,
    /// Rigid / articulated chest, shoulder, and forearm armour.
    Armor,
    /// Gloves / gauntlets / handwear.
    Hands,
    /// Draped cloak, cape, or shoulder mantle (physically simulated).
    Cloak,
    /// Fitted hats and other head coverings.
    Headwear,
}

/// Upper torso garment cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TorsoStyle {
    /// Bare torso.
    None,
    /// Tailored linen tunic with laced V-neckline, rolled cuffs, and flowing split skirt.
    Tunic,
    /// Diamond-quilted padded combat gambeson with standing collar and flared skirt-tassets.
    #[default]
    Gambeson,
    /// Tailored velvet/wool noble doublet with trim collar and sweeping split coattails.
    NobleDoublet,
    /// Long wool walking coat with a folded collar and rear vent.
    TravelerCoat,
    /// Cross-front robe with wide cuffs and a calf-length skirt.
    WrapRobe,
    /// Sleeveless bodice and a skirt joined at the waist.
    Dress,
    /// The top of a one-piece work suit, zipped, with a coloured yoke and chest pockets.
    Jumpsuit,
}

impl TorsoStyle {
    /// Content key in [`EquipmentRegistry`].
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Tunic => Some("torso:tunic"),
            Self::Gambeson => Some("torso:gambeson"),
            Self::NobleDoublet => Some("torso:doublet"),
            Self::WrapRobe => Some("torso:robe"),
            Self::Dress => Some("torso:dress"),
            Self::TravelerCoat => Some("torso:traveler_coat"),
            Self::Jumpsuit => Some("torso:jumpsuit"),
        }
    }

    /// Cycle to the next torso garment style.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Gambeson => Self::Tunic,
            Self::Tunic => Self::NobleDoublet,
            Self::NobleDoublet => Self::TravelerCoat,
            Self::TravelerCoat => Self::WrapRobe,
            Self::WrapRobe => Self::Dress,
            Self::Dress => Self::Jumpsuit,
            Self::Jumpsuit => Self::None,
            Self::None => Self::Gambeson,
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Tunic => "Linen Tunic",
            Self::Gambeson => "Quilted Gambeson",
            Self::NobleDoublet => "Noble Doublet",
            Self::WrapRobe => "Wrap Robe",
            Self::Dress => "Dress",
            Self::TravelerCoat => "Traveler's Coat",
            Self::Jumpsuit => "Work Suit",
        }
    }
}

/// Legwear cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LegStyle {
    /// Bare legs.
    None,
    /// Tailored herringbone wool trousers.
    #[default]
    TailoredTrousers,
    /// Fuller-thigh adventurer riding breeches.
    RidingBreeches,
    /// The legs of a one-piece work suit, in the suit's cloth, with a pocket on each thigh.
    Coverall,
}

impl LegStyle {
    /// Content key in [`EquipmentRegistry`].
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::TailoredTrousers => Some("legs:trousers"),
            Self::RidingBreeches => Some("legs:breeches"),
            Self::Coverall => Some("legs:coverall"),
        }
    }

    /// Cycle to the next legwear style.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::TailoredTrousers => Self::RidingBreeches,
            Self::RidingBreeches => Self::Coverall,
            Self::Coverall => Self::None,
            Self::None => Self::TailoredTrousers,
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::TailoredTrousers => "Wool Trousers",
            Self::RidingBreeches => "Riding Breeches",
            Self::Coverall => "Work Suit Legs",
        }
    }
}

/// Waist belt & hanging sash/tabard style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BeltStyle {
    /// No belt.
    None,
    /// Thick contoured leather waist belt with forged metallic buckle.
    #[default]
    LeatherBelt,
    /// Leather belt with physically simulated front/back embroidered waist tabard.
    TabardBelt,
    /// A narrow woven strap with a plain buckle.
    Webbing,
    /// A woven strap with pouches at both hips and one at the back.
    ToolBelt,
}

impl BeltStyle {
    /// Content key in [`EquipmentRegistry`].
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::LeatherBelt => Some("belt:leather"),
            Self::TabardBelt => Some("belt:tabard"),
            Self::Webbing => Some("belt:webbing"),
            Self::ToolBelt => Some("belt:tool"),
        }
    }

    /// Cycle to the next belt style.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::LeatherBelt => Self::TabardBelt,
            Self::TabardBelt => Self::Webbing,
            Self::Webbing => Self::ToolBelt,
            Self::ToolBelt => Self::None,
            Self::None => Self::LeatherBelt,
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::LeatherBelt => "Leather Belt",
            Self::TabardBelt => "Belt + Tabard",
            Self::Webbing => "Webbing Belt",
            Self::ToolBelt => "Tool Belt",
        }
    }
}

/// Footwear / boot archetype.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FootwearStyle {
    /// Barefoot.
    None,
    /// Cuffed mid-calf adventurer leather boots.
    #[default]
    LeatherBoots,
    /// Leather boots reinforced with forged metal front shin greaves.
    GreaveBoots,
    /// Open two-strap leather sandals.
    Sandals,
    /// Moulded polymer deck boots to above the ankle.
    DeckBoots,
}

impl FootwearStyle {
    /// Whether this footwear cut rises up the calf.
    pub const fn has_shaft(self) -> bool {
        matches!(
            self,
            Self::LeatherBoots | Self::GreaveBoots | Self::DeckBoots
        )
    }

    /// Content key in [`EquipmentRegistry`].
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::LeatherBoots => Some("footwear:leather_boots"),
            Self::GreaveBoots => Some("footwear:greave_boots"),
            Self::Sandals => Some("footwear:sandals"),
            Self::DeckBoots => Some("footwear:deck_boots"),
        }
    }

    /// Cycle to the next footwear style.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::LeatherBoots => Self::GreaveBoots,
            Self::GreaveBoots => Self::Sandals,
            Self::Sandals => Self::DeckBoots,
            Self::DeckBoots => Self::None,
            Self::None => Self::LeatherBoots,
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Barefoot",
            Self::LeatherBoots => "Leather Boots",
            Self::GreaveBoots => "Greave Boots",
            Self::Sandals => "Leather Sandals",
            Self::DeckBoots => "Deck Boots",
        }
    }
}

/// Draped & physically simulated cloak / cape archetype.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CloakStyle {
    /// No cloak.
    None,
    /// Sweeping full-shoulder weathered ranger cloak with twin clasps.
    #[default]
    RangerCloak,
    /// Asymmetric single-shoulder adventurer half-cape.
    ShoulderHalfCape,
    /// Wide opulent noble velvet mantle with ornate gold-trimmed hem.
    RoyalMantle,
}

impl CloakStyle {
    /// Content key in [`EquipmentRegistry`].
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::RangerCloak => Some("cloak:ranger"),
            Self::ShoulderHalfCape => Some("cloak:half_cape"),
            Self::RoyalMantle => Some("cloak:royal_mantle"),
        }
    }

    /// Cycle to the next cloak style.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::RangerCloak => Self::ShoulderHalfCape,
            Self::ShoulderHalfCape => Self::RoyalMantle,
            Self::RoyalMantle => Self::None,
            Self::None => Self::RangerCloak,
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::RangerCloak => "Ranger Cloak",
            Self::ShoulderHalfCape => "Half Cape",
            Self::RoyalMantle => "Royal Mantle",
        }
    }
}

/// Rigid / articulated armour set archetype.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArmorStyle {
    /// Unarmoured clothing only.
    None,
    /// Sculpted medieval breastplate, waist faulds, 3-lame pauldrons, and vambraces.
    KnightPlate,
    /// Riveted leather brigandine torso + dark-iron spaulders + leather bracers.
    Brigandine,
    /// Asymmetric boiled-leather ranger cuirass + single shoulder guard + archery bracers.
    #[default]
    RangerLeather,
}

impl ArmorStyle {
    /// Content key in [`EquipmentRegistry`].
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::KnightPlate => Some("armor:knight_plate"),
            Self::Brigandine => Some("armor:brigandine"),
            Self::RangerLeather => Some("armor:ranger_leather"),
        }
    }

    /// Cycle to the next armour style.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::None => Self::RangerLeather,
            Self::RangerLeather => Self::Brigandine,
            Self::Brigandine => Self::KnightPlate,
            Self::KnightPlate => Self::None,
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::KnightPlate => "Knight Plate",
            Self::Brigandine => "Brigandine",
            Self::RangerLeather => "Ranger Harness",
        }
    }
}

/// Handwear / glove archetype for [`EquipmentSlot::Hands`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HandStyle {
    /// Bare hands.
    #[default]
    None,
    /// Fingerless leather gloves.
    TrainingGloves,
    /// Fingerless work gloves of a soft polymer.
    WorkGloves,
}

impl HandStyle {
    /// Content key in [`EquipmentRegistry`].
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::TrainingGloves => Some("hands:training_gloves"),
            Self::WorkGloves => Some("hands:work_gloves"),
        }
    }

    /// Cycle to the next handwear style.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::None => Self::TrainingGloves,
            Self::TrainingGloves => Self::WorkGloves,
            Self::WorkGloves => Self::None,
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::TrainingGloves => "Training Gloves",
            Self::WorkGloves => "Work Gloves",
        }
    }
}

/// Forged metallic finish applied to armour plates, buckles, clasps, and trims.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MetalKind {
    /// Bright hand-forged medieval steel.
    #[default]
    ForgedSteel,
    /// Oil-quenched dark charcoal iron.
    DarkIron,
    /// Burnished warm bronze / antique gold-steel.
    GildedBronze,
}

impl MetalKind {
    /// Cycle to the next metal finish.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::ForgedSteel => Self::DarkIron,
            Self::DarkIron => Self::GildedBronze,
            Self::GildedBronze => Self::ForgedSteel,
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::ForgedSteel => "Forged Steel",
            Self::DarkIron => "Dark Iron",
            Self::GildedBronze => "Gilded Bronze",
        }
    }

    /// Build a [`MaterialBinding`] for this metal finish with optional trim & wear.
    pub fn material_binding(self, trim: Option<[f32; 3]>, wear: f32) -> MaterialBinding {
        match self {
            Self::ForgedSteel => make_material_binding(
                "metal:forged_steel",
                [0.54, 0.57, 0.62],
                trim,
                0.92,
                0.28,
                wear,
            ),
            Self::DarkIron => make_material_binding(
                "metal:dark_iron",
                [0.14, 0.15, 0.17],
                trim,
                0.88,
                0.36,
                wear,
            ),
            Self::GildedBronze => make_material_binding(
                "metal:gilded_bronze",
                [0.56, 0.42, 0.20],
                trim,
                0.92,
                0.26,
                wear,
            ),
        }
    }
}

/// Curated full-body RPG outfit presets demonstrating customizable layering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OutfitPreset {
    /// Weathered northern ranger (Kliff-inspired: dark quilted gambeson, ranger leather
    /// + dark-iron shoulder guard, leather belt, sweeping cloak, cuffed boots).
    Ranger,
    /// Knight / Paladin (Shadowheart-inspired: dark gambeson, sculpted steel cuirass,
    /// 3-lame pauldrons, vambraces, flowing tabard & cloak, armoured greave boots).
    Paladin,
    /// Arcane Noble Scholar (Gale-inspired: rich indigo velvet doublet with gold trim,
    /// sweeping royal mantle, riding breeches, tall leather boots).
    Scholar,
    /// Grounded medieval traveller (tailored linen tunic, wool trousers, leather belt & boots).
    Commoner,
    /// Belted wool walking coat over trousers and boots.
    Traveler,
    /// An ochre wrap robe with an indigo facing and a leather sash belt.
    Robe,
    /// Quilted jacket worn with trousers, a belt, and boots.
    Gambeson,
    /// Square-neck linen day dress.
    Sundress,
    /// Narrow-strap slip with a low back.
    SlipDress,
    /// Short dress with a teardrop cutout.
    KeyholeDress,
    /// A one-piece work suit, slate with a coloured yoke, collar and cuffs, a webbing belt
    /// and deck boots.
    CrewJumpsuit,
    /// The work suit under a strap harness, with a tool belt and work gloves.
    CrewHarness,
    /// The work suit under a knee-length pale coat, open, unbelted.
    CrewLabCoat,
    /// The work suit under a waist-length jacket with a tall collar and shoulder boards,
    /// belted over it.
    CrewDutyJacket,
}

impl OutfitPreset {
    /// Build a complete customizable [`WardrobeSpec`] for this preset.
    #[allow(clippy::too_many_lines)]
    pub fn build(self) -> WardrobeSpec {
        match self {
            Self::Ranger => WardrobeSpec {
                torso: TorsoStyle::Gambeson,
                legs: LegStyle::TailoredTrousers,
                belt: BeltStyle::LeatherBelt,
                footwear: FootwearStyle::LeatherBoots,
                cloak: CloakStyle::RangerCloak,
                armor: ArmorStyle::RangerLeather,
                hands: HandStyle::None,
                primary_dye: [0.035, 0.046, 0.042], // deep weathered charcoal-pine
                secondary_dye: [0.028, 0.024, 0.022], // dark espresso wool
                cloak_dye: [0.024, 0.056, 0.036],   // northern forest cloak
                leather_tint: [0.085, 0.045, 0.024], // rich saddle-worn dark leather
                trim_color: [0.42, 0.32, 0.16],     // antique brass stitch/trim
                metal: MetalKind::DarkIron,
                wear: 0.34,
                pouch: Some(crate::PouchPattern::default()),
                boots: None,
                trousers: None,
                jacket: None,
                dress: None,
                skirt_dye: None,
                hat: None,
                dress_fabric: None,
                cape: None,
                fauld: None,
                pauldrons: None,
                custom_slots: BTreeMap::new(),
            },
            Self::Paladin => WardrobeSpec {
                torso: TorsoStyle::Gambeson,
                legs: LegStyle::TailoredTrousers,
                belt: BeltStyle::TabardBelt,
                footwear: FootwearStyle::GreaveBoots,
                cloak: CloakStyle::RangerCloak,
                armor: ArmorStyle::KnightPlate,
                hands: HandStyle::None,
                primary_dye: [0.032, 0.028, 0.048], // deep midnight-slate gambeson
                secondary_dye: [0.024, 0.024, 0.028], // charcoal hose
                cloak_dye: [0.11, 0.018, 0.026],    // deep oxblood crimson war cloak
                leather_tint: [0.068, 0.038, 0.024], // dark oiled leather
                trim_color: [0.64, 0.48, 0.19],     // burnished gold trim
                metal: MetalKind::ForgedSteel,
                wear: 0.24,
                pouch: None,
                boots: None,
                trousers: None,
                jacket: None,
                dress: None,
                skirt_dye: None,
                hat: None,
                dress_fabric: None,
                cape: None,
                fauld: None,
                pauldrons: None,
                custom_slots: BTreeMap::new(),
            },
            Self::Scholar => WardrobeSpec {
                torso: TorsoStyle::NobleDoublet,
                legs: LegStyle::RidingBreeches,
                belt: BeltStyle::LeatherBelt,
                footwear: FootwearStyle::LeatherBoots,
                cloak: CloakStyle::RoyalMantle,
                armor: ArmorStyle::None,
                hands: HandStyle::None,
                primary_dye: [0.042, 0.022, 0.095], // deep royal plum-indigo velvet
                secondary_dye: [0.024, 0.024, 0.034], // slate-black breeches
                cloak_dye: [0.022, 0.034, 0.095],   // midnight sapphire mantle
                leather_tint: [0.092, 0.046, 0.024], // rich chestnut leather
                trim_color: [0.68, 0.52, 0.20],     // ornate woven gold trim
                metal: MetalKind::GildedBronze,
                wear: 0.14,
                pouch: None,
                boots: Some(crate::BootPattern::riding()),
                trousers: None,
                jacket: None,
                dress: None,
                skirt_dye: None,
                hat: None,
                dress_fabric: None,
                cape: None,
                fauld: None,
                pauldrons: None,
                custom_slots: BTreeMap::new(),
            },
            Self::Sundress | Self::SlipDress | Self::KeyholeDress => {
                let (dress, fabric, dye, trim) = match self {
                    Self::SlipDress => (
                        crate::DressPattern::slip(),
                        "cloth:satin",
                        [0.075, 0.22, 0.19],
                        [0.045, 0.14, 0.12],
                    ),
                    Self::KeyholeDress => (
                        crate::DressPattern::keyhole(),
                        "cloth:linen",
                        [0.17, 0.046, 0.092],
                        [0.25, 0.083, 0.13],
                    ),
                    _ => (
                        crate::DressPattern::sundress(),
                        "cloth:calico",
                        [0.30, 0.093, 0.066],
                        [0.42, 0.195, 0.138],
                    ),
                };
                WardrobeSpec {
                    torso: TorsoStyle::Dress,
                    legs: LegStyle::None,
                    belt: BeltStyle::None,
                    cloak: CloakStyle::None,
                    footwear: FootwearStyle::Sandals,
                    boots: None,
                    dress: Some(dress),
                    skirt_dye: None,
                    hat: None,
                    dress_fabric: Some(fabric.into()),
                    primary_dye: dye,
                    trim_color: trim,
                    wear: 0.05,
                    ..Self::Commoner.build()
                }
            }
            Self::Robe => WardrobeSpec {
                torso: TorsoStyle::WrapRobe,
                cloak: CloakStyle::None,
                primary_dye: [0.24, 0.108, 0.042],
                trim_color: [0.059, 0.098, 0.115],
                ..Self::Commoner.build()
            },
            Self::Gambeson => WardrobeSpec {
                pouch: None,
                armor: ArmorStyle::None,
                cloak: CloakStyle::None,
                ..Self::Ranger.build()
            },
            Self::Traveler => WardrobeSpec {
                boots: Some(crate::BootPattern::field()),
                pouch: Some(crate::PouchPattern {
                    angle: 1.12,
                    ..Default::default()
                }),
                torso: TorsoStyle::TravelerCoat,
                primary_dye: [0.12, 0.17, 0.15],
                cloak: CloakStyle::None,
                ..Self::Commoner.build()
            },
            Self::CrewJumpsuit => WardrobeSpec {
                torso: TorsoStyle::Jumpsuit,
                legs: LegStyle::Coverall,
                belt: BeltStyle::Webbing,
                footwear: FootwearStyle::DeckBoots,
                cloak: CloakStyle::None,
                armor: ArmorStyle::None,
                hands: HandStyle::None,
                primary_dye: [0.050, 0.056, 0.064],   // slate suit
                secondary_dye: [0.026, 0.027, 0.030], // near-black webbing
                cloak_dye: [0.62, 0.63, 0.61],        // the coat or jacket over the suit
                leather_tint: [0.022, 0.023, 0.026],  // boots and gloves
                trim_color: [0.030, 0.075, 0.220],    // a department's colour
                metal: MetalKind::ForgedSteel,
                wear: 0.12,
                pouch: None,
                boots: None,
                trousers: None,
                jacket: None,
                dress: None,
                skirt_dye: None,
                hat: None,
                dress_fabric: None,
                cape: None,
                fauld: None,
                pauldrons: None,
                custom_slots: BTreeMap::new(),
            },
            Self::CrewHarness => WardrobeSpec {
                belt: BeltStyle::ToolBelt,
                hands: HandStyle::WorkGloves,
                custom_slots: BTreeMap::from([(EquipmentSlot::Outer, "outer:harness".into())]),
                ..Self::CrewJumpsuit.build()
            },
            Self::CrewLabCoat => WardrobeSpec {
                belt: BeltStyle::None,
                custom_slots: BTreeMap::from([(EquipmentSlot::Outer, "outer:lab_coat".into())]),
                ..Self::CrewJumpsuit.build()
            },
            Self::CrewDutyJacket => WardrobeSpec {
                cloak_dye: [0.016, 0.020, 0.036],
                custom_slots: BTreeMap::from([(EquipmentSlot::Outer, "outer:duty_jacket".into())]),
                ..Self::CrewJumpsuit.build()
            },
            Self::Commoner => WardrobeSpec {
                torso: TorsoStyle::Tunic,
                legs: LegStyle::TailoredTrousers,
                belt: BeltStyle::LeatherBelt,
                footwear: FootwearStyle::LeatherBoots,
                cloak: CloakStyle::ShoulderHalfCape,
                armor: ArmorStyle::None,
                hands: HandStyle::None,
                primary_dye: [0.045, 0.075, 0.115], // slate-navy dyed linen
                secondary_dye: [0.048, 0.036, 0.028], // warm dark wool
                cloak_dye: [0.075, 0.052, 0.036],   // earthy homespun cape
                leather_tint: [0.10, 0.054, 0.028], // tanned leather
                trim_color: [0.45, 0.36, 0.20],     // natural linen/ochre trim
                metal: MetalKind::DarkIron,
                wear: 0.26,
                pouch: None,
                boots: Some(crate::BootPattern::ankle()),
                trousers: None,
                jacket: None,
                dress: None,
                skirt_dye: None,
                hat: None,
                dress_fabric: None,
                cape: None,
                fauld: None,
                pauldrons: None,
                custom_slots: BTreeMap::new(),
            },
        }
    }
}

/// Complete declarative, serializable clothing & armour specification.
///
/// Follows Ashlar's content-key + parameter-override model: every built-in slot
/// maps to a recipe key in [`EquipmentRegistry`], and `custom_slots` allows
/// downstream crates to override any slot with a custom registered recipe key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WardrobeSpec {
    /// Upper torso garment + flowing skirt/coattails.
    pub torso: TorsoStyle,
    /// Trousers / breeches.
    pub legs: LegStyle,
    /// Waist belt & optional simulated cloth tabard.
    pub belt: BeltStyle,
    /// Boots / armoured greaves.
    pub footwear: FootwearStyle,
    /// Simulated cloak / cape / mantle.
    pub cloak: CloakStyle,
    /// Sculpted armour set.
    pub armor: ArmorStyle,
    /// Gloves / handwear.
    #[serde(default)]
    pub hands: HandStyle,
    /// Hang a leather pouch at this position on the built-in belt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pouch: Option<crate::PouchPattern>,
    /// Override shaft height, turned cuff and laces on the selected footwear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boots: Option<crate::BootPattern>,
    /// Override the thigh, calf and fold allowance of the legwear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trousers: Option<crate::TrouserPattern>,
    /// Override the selected torso recipe’s cut while keeping its materials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jacket: Option<crate::JacketPattern>,
    /// Neckline, shoulder straps and skirt dimensions for the dress slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dress: Option<crate::DressPattern>,
    /// Optional dye for a separate skirt beneath the fitted bodice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skirt_dye: Option<[f32; 3]>,
    /// Fitted felt hat with a leather band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hat: Option<crate::BrimHatPattern>,
    /// Material catalog key for the dress fabric, independent of its cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dress_fabric: Option<String>,
    /// Override the length, fullness and pleats of the selected cloak.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cape: Option<crate::CapePattern>,
    /// Waist and thigh plates for knight armour. Omit to use the Paladin cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fauld: Option<crate::FauldPattern>,
    /// Optional shoulder cut for built-in armour. Each armour style supplies its own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pauldrons: Option<crate::PauldronPattern>,
    /// Primary linear RGB cloth dye (torso garment).
    pub primary_dye: [f32; 3],
    /// Secondary linear RGB cloth dye (trousers / breeches).
    pub secondary_dye: [f32; 3],
    /// Linear RGB dye for cloak & tabard, and for a coat or jacket in the outer slot.
    pub cloak_dye: [f32; 3],
    /// Linear RGB leather colour (boots, belt, harness, brigandine).
    pub leather_tint: [f32; 3],
    /// Linear RGB accent trim / embroidery / stitching colour.
    pub trim_color: [f32; 3],
    /// Forged metal finish for armour, buckles, and cloak clasps.
    pub metal: MetalKind,
    /// Global weathering / patina intensity in `[0, 1]`.
    pub wear: f32,
    /// Optional custom recipe key overrides per [`EquipmentSlot`] (for external
    /// recipes registered in [`EquipmentRegistry`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_slots: BTreeMap<EquipmentSlot, String>,
}

impl Default for WardrobeSpec {
    fn default() -> Self {
        OutfitPreset::Ranger.build()
    }
}

/// Per-slot declarative garment specification: recipe key plus optional
/// material, dye, wear, and typed parameter overrides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GarmentSlotSpec {
    /// Content key in [`EquipmentRegistry`] (e.g. `"torso:gambeson"`, `"hands:work_gloves"`).
    pub recipe: String,
    /// Optional material catalog key override (e.g. `"cloth:linen"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Optional primary dye override (linear RGB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dye: Option<[f32; 3]>,
    /// Optional trim / accent colour override (linear RGB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<[f32; 3]>,
    /// Optional weathering override in `[0, 1]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wear: Option<f32>,
    /// Arbitrary typed recipe parameters.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, MaterialParam>,
}

impl GarmentSlotSpec {
    /// Create a slot specification referencing `recipe` with no per-slot overrides.
    pub fn new(recipe: impl Into<String>) -> Self {
        Self {
            recipe: recipe.into(),
            material: None,
            dye: None,
            trim: None,
            wear: None,
            params: BTreeMap::new(),
        }
    }
}

/// Unified slot-keyed outfit specification addressing every [`EquipmentSlot`]
/// uniformly through `slots`, paired with palette/cut defaults in `base`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutfitSpec {
    /// Active slot recipes keyed uniformly by [`EquipmentSlot`].
    #[serde(default)]
    pub slots: BTreeMap<EquipmentSlot, GarmentSlotSpec>,
    /// Shared palette, metal finish, wear, and pattern defaults.
    #[serde(default)]
    pub base: WardrobeSpec,
}

impl Default for OutfitSpec {
    fn default() -> Self {
        WardrobeSpec::default().to_outfit_spec()
    }
}

impl OutfitSpec {
    /// Build a unified [`OutfitSpec`] from a curated [`OutfitPreset`].
    #[must_use]
    pub fn from_preset(preset: OutfitPreset) -> Self {
        preset.build().to_outfit_spec()
    }

    /// Lower this unified slot map to a [`WardrobeSpec`] whose effective recipes
    /// match `self.slots` exactly (explicitly clearing any omitted slots).
    #[must_use]
    pub fn to_wardrobe_spec(&self) -> WardrobeSpec {
        let mut out = self.base.clone();
        out.custom_slots.clear();
        for slot in LAYER_ORDER {
            if let Some(entry) = self.slots.get(&slot) {
                out.custom_slots.insert(slot, entry.recipe.clone());
                if let Some(dye) = entry.dye {
                    match slot {
                        EquipmentSlot::Torso => out.primary_dye = dye,
                        EquipmentSlot::Legs => out.secondary_dye = dye,
                        EquipmentSlot::Cloak | EquipmentSlot::Outer => out.cloak_dye = dye,
                        EquipmentSlot::Footwear
                        | EquipmentSlot::Belt
                        | EquipmentSlot::Hands
                        | EquipmentSlot::Armor => out.leather_tint = dye,
                        EquipmentSlot::Headwear => {
                            if let Some(hat) = &mut out.hat {
                                hat.felt = dye;
                            }
                        }
                    }
                }
                if let Some(trim) = entry.trim {
                    out.trim_color = trim;
                }
                if let Some(wear) = entry.wear {
                    out.wear = wear;
                }
                if slot == EquipmentSlot::Torso
                    && let Some(mat) = &entry.material
                {
                    out.dress_fabric = Some(mat.clone());
                }
            } else {
                out.custom_slots.insert(slot, String::new());
            }
        }
        out
    }
}

impl WardrobeSpec {
    /// Lift this [`WardrobeSpec`] into the unified slot-keyed [`OutfitSpec`] representation.
    #[must_use]
    pub fn to_outfit_spec(&self) -> OutfitSpec {
        let mut slots = BTreeMap::new();
        for slot in LAYER_ORDER {
            if let Some(key) = self.recipe_key(slot) {
                let mut entry = GarmentSlotSpec::new(key);
                if slot == EquipmentSlot::Torso {
                    entry.material.clone_from(&self.dress_fabric);
                }
                slots.insert(slot, entry);
            }
        }
        OutfitSpec {
            slots,
            base: self.clone(),
        }
    }

    /// Whether the active footwear recipe has a calf shaft (honouring `custom_slots`).
    #[must_use]
    pub fn has_shafted_footwear(&self) -> bool {
        matches!(
            self.recipe_key(EquipmentSlot::Footwear),
            Some("footwear:leather_boots" | "footwear:greave_boots" | "footwear:deck_boots")
        )
    }

    /// Return the active torso cut, including the shortened gambeson sleeve under armour.
    pub fn jacket_pattern(&self) -> Option<crate::JacketPattern> {
        let style = match self.recipe_key(EquipmentSlot::Torso)? {
            "torso:gambeson" => TorsoStyle::Gambeson,
            "torso:tunic" => TorsoStyle::Tunic,
            "torso:traveler_coat" => TorsoStyle::TravelerCoat,
            "torso:robe" => TorsoStyle::WrapRobe,
            "torso:doublet" => TorsoStyle::NobleDoublet,
            "torso:jumpsuit" => TorsoStyle::Jumpsuit,
            _ => return None,
        };
        self.jacket_for(style)
    }

    fn jacket_for(&self, style: TorsoStyle) -> Option<crate::JacketPattern> {
        let mut pattern = match style {
            TorsoStyle::None | TorsoStyle::Dress => return None,
            TorsoStyle::Gambeson => crate::JacketPattern::gambeson(),
            TorsoStyle::Tunic => crate::JacketPattern::tunic(),
            TorsoStyle::TravelerCoat => crate::JacketPattern::traveler_coat(),
            TorsoStyle::WrapRobe => crate::JacketPattern::robe(),
            TorsoStyle::NobleDoublet => crate::JacketPattern::doublet(),
            TorsoStyle::Jumpsuit => crate::JacketPattern::jumpsuit(),
        };
        if style == TorsoStyle::Gambeson && self.pauldron_pattern().is_some() {
            pattern.sleeve_length = 0.67;
        }
        Some(self.jacket.unwrap_or(pattern))
    }

    /// The cut of the boots, as `boots` overrides it or as the active footwear recipe has it.
    pub fn boot_pattern(&self) -> crate::BootPattern {
        self.boots.unwrap_or(
            if self.recipe_key(EquipmentSlot::Footwear) == Some("footwear:deck_boots") {
                crate::BootPattern::deck()
            } else {
                crate::BootPattern::default()
            },
        )
    }

    /// Shoulder cut used by the active built-in armour recipe (honouring `custom_slots`).
    pub fn pauldron_pattern(&self) -> Option<crate::PauldronPattern> {
        let archetype = match self.recipe_key(EquipmentSlot::Armor)? {
            "armor:knight_plate" => ArmorArchetype::KnightPlate,
            "armor:ranger_leather" => ArmorArchetype::RangerLeather,
            "armor:brigandine" => ArmorArchetype::Brigandine,
            _ => return None,
        };
        Some(self.pauldrons.unwrap_or_else(|| archetype.pauldrons()))
    }

    /// Resolve the active recipe key for `slot`, honoring `custom_slots` first.
    pub fn recipe_key(&self, slot: EquipmentSlot) -> Option<&str> {
        if let Some(custom) = self.custom_slots.get(&slot) {
            return if custom.is_empty() {
                None
            } else {
                Some(custom.as_str())
            };
        }
        match slot {
            EquipmentSlot::Torso => self.torso.key(),
            EquipmentSlot::Legs => self.legs.key(),
            EquipmentSlot::Belt => self.belt.key(),
            EquipmentSlot::Footwear => self.footwear.key(),
            EquipmentSlot::Armor => self.armor.key(),
            EquipmentSlot::Hands => self.hands.key(),
            EquipmentSlot::Cloak => self.cloak.key(),
            EquipmentSlot::Headwear => self.hat.map(|_| "head:brim_hat"),
            EquipmentSlot::Outer => None,
        }
    }

    /// Compute safe [`BodyRegionMask`] occlusion so hidden skin is culled without
    /// ever opening visible holes near collars, cuffs, or ankles.
    pub fn combined_occlusion_mask(&self) -> BodyRegionMask {
        [
            EquipmentSlot::Torso,
            EquipmentSlot::Legs,
            EquipmentSlot::Footwear,
        ]
        .into_iter()
        .fold(BodyRegionMask::NONE, |mask, slot| {
            mask.union(self.covered_by(slot))
        })
    }

    /// The part of [`Self::combined_occlusion_mask`] that `slot` hides. Trousers worn
    /// into shafted boots hide the shins, which they are cut to meet.
    pub fn covered_by(&self, slot: EquipmentSlot) -> BodyRegionMask {
        match slot {
            EquipmentSlot::Torso => match self.recipe_key(EquipmentSlot::Torso) {
                Some(
                    "torso:tunic"
                    | "torso:gambeson"
                    | "torso:doublet"
                    | "torso:traveler_coat"
                    | "torso:robe"
                    | "torso:jumpsuit",
                ) => BodyRegion::Abdomen.bit().with(BodyRegion::LowerBack),
                _ => BodyRegionMask::NONE,
            },
            EquipmentSlot::Legs if self.recipe_key(EquipmentSlot::Legs).is_some() => {
                let mask = BodyRegionMask::UPPER_LEGS.with(BodyRegion::Pelvis);
                if self.has_shafted_footwear() {
                    mask.union(BodyRegionMask::LOWER_LEGS)
                } else {
                    mask
                }
            }
            EquipmentSlot::Footwear if self.has_shafted_footwear() => BodyRegion::Feet.bit(),
            _ => BodyRegionMask::NONE,
        }
    }
}

/// What one slot of a wardrobe put on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WornSlot {
    /// The slot.
    pub slot: EquipmentSlot,
    /// The regions of the body it hides.
    pub covers: BodyRegionMask,
    /// How it clips the hair.
    pub hair: HairClipMode,
}

/// Read-only context passed to every [`EquipmentPartBuilder`] during wardrobe assembly.
pub struct EquipmentBuildContext<'a> {
    /// Measured deformed body contours & skeleton landmarks.
    pub profile: &'a BodyProfile<'a>,
    /// Active wardrobe dyes, styles, and finishes.
    pub wardrobe: &'a WardrobeSpec,
    /// Cumulative radial clearance of already-layered inner garments in metres.
    pub under_clearance_m: f32,
}

/// Finished mesh surfaces published by inner layers during this assembly.
pub struct FittingSurfaces<'a> {
    meshes: &'a [BakedMesh],
    indices: &'a BTreeMap<String, usize>,
}

impl FittingSurfaces<'_> {
    /// Look up the outermost built layer publishing this surface, in body bind space.
    pub fn get(&self, surface: &str) -> Option<&BakedMesh> {
        self.indices.get(surface).and_then(|&i| self.meshes.get(i))
    }
}

/// Extensible Ashlar-style trait for any custom clothing, cloak, or armour generator.
pub trait EquipmentPartBuilder: Send + Sync {
    /// Generate skinned meshes & optional cloth simulation data for this slot.
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput;

    /// Fit this recipe over previously built surfaces. Standalone recipes use `build`.
    fn build_fitted(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        _surfaces: &FittingSurfaces<'_>,
    ) -> TailoredOutput {
        self.build(ctx)
    }

    /// Regions covered by this recipe in every pose.
    fn covered_regions(&self) -> BodyRegionMask {
        BodyRegionMask::NONE
    }

    /// Coverage after the wardrobe has chosen dimensions such as sleeve length.
    fn covered_regions_for(&self, _wardrobe: &WardrobeSpec) -> BodyRegionMask {
        self.covered_regions()
    }

    /// Publish a named fitting surface for an output mesh, e.g. `"waist"`.
    fn surface_name(&self, _mesh: &BakedMesh) -> Option<&str> {
        None
    }

    /// Radial thickness added by this layer for outer layers (belts, armour, cloaks).
    fn layer_thickness_m(&self) -> f32 {
        0.008
    }

    /// Optional hair clipping mode demanded by this piece (e.g. helmets/hoods).
    fn hair_mode(&self) -> HairClipMode {
        HairClipMode::Full
    }
}

/// Extensible registry mapping `(EquipmentSlot, recipe_key)` to procedural
/// [`EquipmentPartBuilder`] factories (Ashlar content-keyed extensibility).
pub struct EquipmentRegistry {
    builders: HashMap<(EquipmentSlot, String), Box<dyn EquipmentPartBuilder>>,
}

// Inner recipes publish their fitting surfaces before outer recipes measure them.
const LAYER_ORDER: [EquipmentSlot; 9] = [
    EquipmentSlot::Legs,
    EquipmentSlot::Torso,
    EquipmentSlot::Outer,
    EquipmentSlot::Footwear,
    EquipmentSlot::Armor,
    EquipmentSlot::Hands,
    EquipmentSlot::Belt,
    EquipmentSlot::Cloak,
    EquipmentSlot::Headwear,
];

impl Default for EquipmentRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl EquipmentRegistry {
    /// Create a registry pre-populated with all built-in tailored clothing,
    /// simulated cloaks, boots, belts, gloves, and sculpted armour sets.
    #[allow(clippy::too_many_lines, reason = "one line a recipe")]
    pub fn with_builtins() -> Self {
        let mut reg = Self {
            builders: HashMap::new(),
        };
        reg.register(
            EquipmentSlot::Hands,
            "hands:training_gloves",
            Box::new(crate::gauntlet::TrainingGloves),
        );
        reg.register(
            EquipmentSlot::Hands,
            "hands:work_gloves",
            Box::new(crate::gauntlet::WorkGloves),
        );
        let hat = Box::new(crate::hat::HatBuilder);
        reg.register(EquipmentSlot::Headwear, "head:brim_hat", hat);
        reg.register(
            EquipmentSlot::Torso,
            "torso:dress",
            Box::new(TorsoBuilder(TorsoStyle::Dress)),
        );
        reg.register(
            EquipmentSlot::Torso,
            "torso:robe",
            Box::new(TorsoBuilder(TorsoStyle::WrapRobe)),
        );
        reg.register(
            EquipmentSlot::Torso,
            "torso:tunic",
            Box::new(TorsoBuilder(TorsoStyle::Tunic)),
        );
        reg.register(
            EquipmentSlot::Torso,
            "torso:gambeson",
            Box::new(TorsoBuilder(TorsoStyle::Gambeson)),
        );
        reg.register(
            EquipmentSlot::Torso,
            "torso:doublet",
            Box::new(TorsoBuilder(TorsoStyle::NobleDoublet)),
        );

        reg.register(
            EquipmentSlot::Torso,
            "torso:traveler_coat",
            Box::new(TorsoBuilder(TorsoStyle::TravelerCoat)),
        );
        reg.register(
            EquipmentSlot::Torso,
            "torso:jumpsuit",
            Box::new(TorsoBuilder(TorsoStyle::Jumpsuit)),
        );
        for (key, cut) in [
            ("outer:lab_coat", OuterCut::LabCoat),
            ("outer:duty_jacket", OuterCut::DutyJacket),
        ] {
            reg.register(EquipmentSlot::Outer, key, Box::new(OuterBuilder(cut)));
        }
        reg.register(
            EquipmentSlot::Outer,
            "outer:harness",
            Box::new(crate::harness::HarnessBuilder),
        );
        reg.register(
            EquipmentSlot::Legs,
            "legs:coverall",
            Box::new(LegsBuilder {
                breeches: false,
                suit: true,
            }),
        );
        reg.register(
            EquipmentSlot::Legs,
            "legs:trousers",
            Box::new(LegsBuilder {
                breeches: false,
                suit: false,
            }),
        );
        reg.register(
            EquipmentSlot::Legs,
            "legs:breeches",
            Box::new(LegsBuilder {
                breeches: true,
                suit: false,
            }),
        );

        for (key, kind) in [
            ("belt:leather", BeltKind::Leather),
            ("belt:tabard", BeltKind::Tabard),
            ("belt:webbing", BeltKind::Webbing),
            ("belt:tool", BeltKind::Tool),
        ] {
            reg.register(EquipmentSlot::Belt, key, Box::new(BeltBuilder(kind)));
        }

        let sandals = Box::new(SandalBuilder);
        reg.register(EquipmentSlot::Footwear, "footwear:sandals", sandals);
        for (key, kind) in [
            ("footwear:leather_boots", BootKind::Leather),
            ("footwear:greave_boots", BootKind::Greaves),
            ("footwear:deck_boots", BootKind::Deck),
        ] {
            reg.register(
                EquipmentSlot::Footwear,
                key,
                Box::new(FootwearBuilder(kind)),
            );
        }

        reg.register(
            EquipmentSlot::Armor,
            "armor:knight_plate",
            Box::new(ArmorBuilder(ArmorArchetype::KnightPlate)),
        );
        reg.register(
            EquipmentSlot::Armor,
            "armor:brigandine",
            Box::new(ArmorBuilder(ArmorArchetype::Brigandine)),
        );
        reg.register(
            EquipmentSlot::Armor,
            "armor:ranger_leather",
            Box::new(ArmorBuilder(ArmorArchetype::RangerLeather)),
        );

        reg.register(
            EquipmentSlot::Cloak,
            "cloak:ranger",
            Box::new(CloakBuilder(CloakCut::Ranger)),
        );
        reg.register(
            EquipmentSlot::Cloak,
            "cloak:half_cape",
            Box::new(CloakBuilder(CloakCut::HalfCape)),
        );
        reg.register(
            EquipmentSlot::Cloak,
            "cloak:royal_mantle",
            Box::new(CloakBuilder(CloakCut::RoyalMantle)),
        );

        reg
    }

    /// Register or override a custom equipment builder for `(slot, recipe_key)`.
    pub fn register(
        &mut self,
        slot: EquipmentSlot,
        recipe_key: impl Into<String>,
        builder: Box<dyn EquipmentPartBuilder>,
    ) {
        self.builders.insert((slot, recipe_key.into()), builder);
    }

    /// Assemble a complete character dressed in a unified [`OutfitSpec`] plus any
    /// additional [`EquipmentLoadout`] items.
    ///
    /// # Errors
    ///
    /// Returns [`WardrobeError`] if a slot references an unregistered recipe or
    /// character evaluation fails.
    pub fn assemble_outfit(
        &self,
        pack: &BodyPack,
        spec: &CharacterSpec,
        outfit: &OutfitSpec,
        extra_loadout: &EquipmentLoadout,
    ) -> Result<EquippedCharacter, WardrobeError> {
        let wardrobe = outfit.to_wardrobe_spec();
        self.assemble_wardrobe(pack, spec, &wardrobe, extra_loadout)
    }

    /// Assemble a complete character dressed in `wardrobe` plus any additional
    /// [`EquipmentLoadout`] garments, plates, or rigid socket attachments (weapons/shields).
    ///
    /// # Errors
    ///
    /// Returns [`WardrobeError::UnknownRecipe`] for an unregistered slot key or
    /// [`WardrobeError::Eval`] when base character generation fails.
    #[allow(clippy::too_many_lines)]
    pub fn assemble_wardrobe(
        &self,
        pack: &BodyPack,
        spec: &CharacterSpec,
        wardrobe: &WardrobeSpec,
        extra_loadout: &EquipmentLoadout,
    ) -> Result<EquippedCharacter, WardrobeError> {
        let mut occlusion = wardrobe
            .combined_occlusion_mask()
            .union(extra_loadout.combined_occlusion_mask());
        let mut hair_clip_mode = extra_loadout.combined_hair_clip_mode();
        let mut layers = Vec::with_capacity(LAYER_ORDER.len());
        let mut worn = Vec::with_capacity(LAYER_ORDER.len());
        for slot in LAYER_ORDER {
            let Some(key) = wardrobe.recipe_key(slot) else {
                continue;
            };
            let builder = self.builders.get(&(slot, key.to_owned())).ok_or_else(|| {
                WardrobeError::UnknownRecipe {
                    slot,
                    key: key.to_owned(),
                }
            })?;
            hair_clip_mode = hair_clip_mode.combine(builder.hair_mode());
            let covers = builder.covered_regions_for(wardrobe);
            occlusion = occlusion.union(covers);
            worn.push(WornSlot {
                slot,
                covers: covers.union(wardrobe.covered_by(slot)),
                hair: builder.hair_mode(),
            });
            layers.push((slot, builder));
        }
        let character = generate_character(pack, spec, occlusion)?;
        let profile = BodyProfile::build(
            &pack.mesh,
            &character.deformed_canonical_positions,
            &character.skeleton,
        );

        let mut skinned_equipment = Vec::new();
        let mut simulated_cloth = Vec::new();

        let mut mesh_slots = Vec::new();
        let mut surface_indices = BTreeMap::new();
        let mut under_clearance = 0.004_f32;
        for (slot, builder) in layers {
            let ctx = EquipmentBuildContext {
                profile: &profile,
                wardrobe,
                under_clearance_m: under_clearance,
            };
            let surfaces = FittingSurfaces {
                meshes: &skinned_equipment,
                indices: &surface_indices,
            };
            let built = builder.build_fitted(&ctx, &surfaces);
            for (i, mesh) in built.meshes.iter().enumerate() {
                if let Some(name) = builder.surface_name(mesh) {
                    surface_indices.insert(name.to_owned(), skinned_equipment.len() + i);
                }
            }
            mesh_slots.extend(std::iter::repeat_n(slot, built.meshes.len()));
            skinned_equipment.extend(built.meshes);
            simulated_cloth.extend(built.cloth);
            if matches!(
                slot,
                EquipmentSlot::Torso | EquipmentSlot::Outer | EquipmentSlot::Armor
            ) {
                under_clearance += builder.layer_thickness_m();
            }
        }

        // Also fit any extra conforming garments, plates, or socket attachments (swords, shields).
        let mut garment_order: Vec<&crate::ConformingGarment> =
            extra_loadout.garments.iter().collect();
        garment_order.sort_by_key(|g| g.layer);
        for g in garment_order {
            let mesh = crate::fit_conforming_garment(
                g,
                &pack.mesh,
                &character.deformed_canonical_positions,
                g.layer.default_clearance_m(),
            );
            skinned_equipment.push(mesh);
        }
        for plate in &extra_loadout.plates {
            let mesh = crate::fit_rigid_plate(
                plate,
                &pack.mesh,
                &character.deformed_canonical_positions,
                &character.skeleton,
                under_clearance,
            );
            skinned_equipment.push(mesh);
        }
        let mut rigid_attachments = Vec::with_capacity(extra_loadout.attachments.len());
        for att in &extra_loadout.attachments {
            if let Some(fitted) = crate::fit_socket_attachment(att, &character.sockets) {
                rigid_attachments.push(fitted);
            }
        }

        let mut equipment_slots: Vec<Option<EquipmentSlot>> =
            mesh_slots.iter().copied().map(Some).collect();
        equipment_slots.resize(skinned_equipment.len(), None);

        fold_fitted_cloth(
            &mut skinned_equipment,
            &mesh_slots,
            &simulated_cloth,
            &character.skeleton,
            wardrobe.recipe_key(EquipmentSlot::Torso) == Some("torso:dress"),
            wardrobe.recipe_key(EquipmentSlot::Belt).is_some(),
        );

        let cloth_colliders = build_cloth_colliders(
            &profile,
            under_clearance,
            wardrobe.pauldron_pattern().is_some(),
            wardrobe.has_shafted_footwear(),
        );

        Ok(EquippedCharacter {
            character,
            skinned_equipment,
            equipment_slots,
            worn,
            simulated_cloth,
            cloth_colliders,
            rigid_attachments,
            hair_clip_mode,
        })
    }

    /// The strictest way the slots `wardrobe` fills clip the hair, without fitting anything.
    ///
    /// # Errors
    ///
    /// [`WardrobeError::UnknownRecipe`] for a slot whose recipe is not registered.
    pub fn hair_clip_mode(&self, wardrobe: &WardrobeSpec) -> Result<HairClipMode, WardrobeError> {
        let mut mode = HairClipMode::Full;
        for slot in LAYER_ORDER {
            let Some(key) = wardrobe.recipe_key(slot) else {
                continue;
            };
            let builder = self.builders.get(&(slot, key.to_owned())).ok_or_else(|| {
                WardrobeError::UnknownRecipe {
                    slot,
                    key: key.to_owned(),
                }
            })?;
            mode = mode.combine(builder.hair_mode());
        }
        Ok(mode)
    }
}

/// Waist gather left in a garment that hangs without a belt.
const UNBELTED_WAIST_GATHER: f32 = 0.2;

/// Folds the fitted cloth of the legs and torso, keeping it flat under every piece worn
/// over it. `slots` names the slot of the first meshes; any further meshes are extras
/// worn over everything. Simulated cloth is left to the solver, `fitted_bodice` marks a torso
/// garment cut close to the figure, and `belted` says whether a belt cinches the waist.
fn fold_fitted_cloth(
    meshes: &mut [BakedMesh],
    slots: &[EquipmentSlot],
    simulated: &[crate::ClothSimData],
    skeleton: &ashlar_people::FittedSkeleton,
    fitted_bodice: bool,
    belted: bool,
) {
    let layer = |slot: EquipmentSlot| LAYER_ORDER.iter().position(|&s| s == slot);
    for target in 0..slots.len().min(meshes.len()) {
        let slot = slots[target];
        let mesh = &meshes[target];
        let folds = match slot {
            EquipmentSlot::Legs => true,
            EquipmentSlot::Torso => mesh.name.ends_with("_upper"),
            _ => false,
        };
        // A bodice is cut to the figure and bound at its edges: it has no slack to fold.
        if fitted_bodice && slot == EquipmentSlot::Torso {
            continue;
        }
        if !folds || simulated.iter().any(|cloth| cloth.mesh_name == mesh.name) {
            continue;
        }
        let Some(mut style) = crate::FoldStyle::for_material(&mesh.material.material) else {
            continue;
        };
        if !belted {
            style.waist_gather = UNBELTED_WAIST_GATHER;
        }
        let covers: Vec<usize> = (0..meshes.len())
            .filter(|&other| {
                other != target
                    && slots
                        .get(other)
                        .is_none_or(|&other_slot| layer(other_slot) >= layer(slot))
            })
            .collect();
        crate::add_folds(meshes, target, &covers, skeleton, style);
    }
}

/// Convenience helper assembling a character with `wardrobe` using the default
/// built-in [`EquipmentRegistry`].
///
/// # Errors
///
/// Returns [`WardrobeError`] if a slot references an unregistered recipe or
/// character evaluation fails.
pub fn assemble_wardrobe(
    pack: &BodyPack,
    spec: &CharacterSpec,
    wardrobe: &WardrobeSpec,
    extra_loadout: &EquipmentLoadout,
) -> Result<EquippedCharacter, WardrobeError> {
    EquipmentRegistry::with_builtins().assemble_wardrobe(pack, spec, wardrobe, extra_loadout)
}

/// Convenience helper assembling a character with a unified [`OutfitSpec`] using
/// the default built-in [`EquipmentRegistry`].
///
/// # Errors
///
/// Returns [`WardrobeError`] if a slot references an unregistered recipe or
/// character evaluation fails.
pub fn assemble_outfit(
    pack: &BodyPack,
    spec: &CharacterSpec,
    outfit: &OutfitSpec,
    extra_loadout: &EquipmentLoadout,
) -> Result<EquippedCharacter, WardrobeError> {
    EquipmentRegistry::with_builtins().assemble_outfit(pack, spec, outfit, extra_loadout)
}

// ---------------------------------------------------------------------------
// Built-in Ashlar EquipmentPartBuilder implementations
// ---------------------------------------------------------------------------

struct TorsoBuilder(TorsoStyle);

impl EquipmentPartBuilder for TorsoBuilder {
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        self.fit(ctx, None)
    }

    fn build_fitted(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        surfaces: &FittingSurfaces<'_>,
    ) -> TailoredOutput {
        self.fit(ctx, surfaces.get("legs"))
    }

    fn covered_regions_for(&self, wardrobe: &WardrobeSpec) -> BodyRegionMask {
        let Some(pattern) = wardrobe.jacket_for(self.0) else {
            return BodyRegionMask::NONE;
        };
        let mut mask = BodyRegionMask::NONE;
        if pattern.sleeve_length >= 0.62 {
            mask = mask.union(BodyRegionMask::UPPER_ARMS);
            // A bound neck is cut wide and low, and the tops of the shoulders show in it.
            if pattern.collar == crate::CollarCut::Bound {
                mask = BodyRegionMask(
                    mask.0 & !(BodyRegion::ShoulderL.bit().0 | BodyRegion::ShoulderR.bit().0),
                );
            }
        }
        mask
    }

    fn surface_name(&self, mesh: &BakedMesh) -> Option<&str> {
        if mesh.name.ends_with("_skirt") {
            Some("skirt")
        } else {
            mesh.name.ends_with("_upper").then_some("waist")
        }
    }

    fn layer_thickness_m(&self) -> f32 {
        match self.0 {
            TorsoStyle::None => 0.0,
            TorsoStyle::Dress => 0.008,
            TorsoStyle::Tunic | TorsoStyle::Jumpsuit => 0.010,
            TorsoStyle::Gambeson => 0.015,
            TorsoStyle::NobleDoublet => 0.012,
            TorsoStyle::TravelerCoat => 0.020,
            TorsoStyle::WrapRobe => 0.024,
        }
    }
}

impl TorsoBuilder {
    fn fit(&self, ctx: &EquipmentBuildContext<'_>, legs: Option<&BakedMesh>) -> TailoredOutput {
        let w = ctx.wardrobe;

        let (name, fabric_key, facing_key, facing_color) = match self.0 {
            TorsoStyle::None => return TailoredOutput::default(),
            TorsoStyle::Dress => {
                let dress = w.dress.unwrap_or_default();
                let (name, default_key) = match dress.neckline {
                    crate::DressNeckline::Square => ("sundress", "cloth:calico"),
                    crate::DressNeckline::Plunge => ("slip_dress", "cloth:satin"),
                    crate::DressNeckline::Keyhole => ("keyhole_dress", "cloth:linen"),
                };
                let key = w.dress_fabric.as_deref().unwrap_or(default_key);
                let cloth = |key, dye| {
                    let roughness = if key == "cloth:satin" { 0.48 } else { 0.85 };
                    make_material_binding(key, dye, None, 0., roughness, w.wear)
                        .with_param("edge_trim", ashlar_people::MaterialParam::Float(0.))
                };
                return dress.build_separates(
                    name,
                    ctx.profile,
                    cloth(key, w.primary_dye),
                    cloth(key, w.skirt_dye.unwrap_or(w.primary_dye)),
                    cloth(
                        if key == "cloth:calico" {
                            "cloth:linen"
                        } else {
                            key
                        },
                        w.trim_color,
                    ),
                    legs,
                );
            }
            TorsoStyle::Gambeson => (
                "quilted_gambeson",
                "cloth:gambeson",
                "leather:cured",
                w.leather_tint,
            ),
            TorsoStyle::TravelerCoat => (
                "traveler_coat",
                "cloth:wool",
                "cloth:wool",
                w.primary_dye.map(|c| c * 0.64),
            ),
            TorsoStyle::Tunic => (
                "linen_tunic",
                "cloth:linen",
                "cloth:linen",
                w.trim_color.map(|c| c * 0.65),
            ),
            TorsoStyle::NobleDoublet => (
                "noble_doublet",
                "cloth:velvet",
                "cloth:silk",
                w.primary_dye.map(|c| c * 0.48),
            ),
            TorsoStyle::WrapRobe => ("wrap_robe", "cloth:linen", "cloth:wool", w.trim_color),
            TorsoStyle::Jumpsuit => ("work_suit", "cloth:ripstop", "cloth:ripstop", w.trim_color),
        };
        let fabric = make_material_binding(fabric_key, w.primary_dye, None, 0.0, 0.85, w.wear)
            .with_param("edge_trim", ashlar_people::MaterialParam::Float(0.0));
        let facing = make_material_binding(
            facing_key,
            facing_color,
            Some(w.trim_color),
            0.0,
            0.72,
            w.wear,
        );
        w.jacket_for(self.0)
            .map_or_else(TailoredOutput::default, |pattern| {
                pattern.build_over(name, ctx.profile, fabric, facing, legs)
            })
    }
}

struct LegsBuilder {
    breeches: bool,
    suit: bool,
}

impl EquipmentPartBuilder for LegsBuilder {
    fn surface_name(&self, mesh: &BakedMesh) -> Option<&str> {
        // The legs themselves, not the pockets on them.
        (!mesh.name.ends_with("_pockets")).then_some("legs")
    }

    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        let w = ctx.wardrobe;
        // A suit's legs are the suit's cloth and colour.
        let suit = self.suit;
        let mat = if suit {
            make_material_binding("cloth:ripstop", w.primary_dye, None, 0.0, 0.85, w.wear)
        } else {
            make_material_binding("cloth:wool", w.secondary_dye, None, 0.0, 0.89, w.wear)
        };
        let cut = w.trousers.unwrap_or_else(|| {
            if self.breeches {
                crate::TrouserPattern::breeches()
            } else {
                crate::TrouserPattern::straight()
            }
        });
        let name = if suit {
            "work_suit_legs"
        } else if self.breeches {
            "riding_breeches"
        } else {
            "wool_trousers"
        };
        let is_greaves = w.recipe_key(EquipmentSlot::Footwear) == Some("footwear:greave_boots");
        let mesh = cut.build_to_shaft(
            name,
            ctx.profile,
            w.has_shafted_footwear()
                .then(|| w.boot_pattern().shaft_fraction(is_greaves)),
            mat.clone(),
        );
        if mesh.positions.is_empty() {
            return TailoredOutput::default();
        }
        let mut meshes = Vec::new();
        if suit {
            meshes.extend(crate::pattern::thigh_pockets(ctx.profile, &mesh, mat));
        }
        meshes.insert(0, mesh);
        TailoredOutput {
            meshes,
            cloth: Vec::new(),
        }
    }
}

/// Which belt a [`BeltBuilder`] makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BeltKind {
    Leather,
    Tabard,
    Webbing,
    Tool,
}

struct BeltBuilder(BeltKind);

impl EquipmentPartBuilder for BeltBuilder {
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        self.fit(ctx, None, None)
    }

    fn build_fitted(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        surfaces: &FittingSurfaces<'_>,
    ) -> TailoredOutput {
        self.fit(ctx, surfaces.get("waist"), surfaces.get("skirt"))
    }
}

impl BeltBuilder {
    fn fit(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        support: Option<&BakedMesh>,
        skirt: Option<&BakedMesh>,
    ) -> TailoredOutput {
        let w = ctx.wardrobe;
        let with_tabard = self.0 == BeltKind::Tabard;
        let woven = matches!(self.0, BeltKind::Webbing | BeltKind::Tool);
        let leather_mat = if woven {
            make_material_binding("cloth:webbing", w.secondary_dye, None, 0.0, 0.78, w.wear)
        } else {
            make_material_binding("leather:belt", w.leather_tint, None, 0.0, 0.52, w.wear)
        };
        let buckle_mat = w.metal.material_binding(None, w.wear * 0.7);
        let tabard_mat = with_tabard.then(|| {
            make_material_binding(
                "cloth:tabard",
                w.cloak_dye,
                Some(w.trim_color),
                0.0,
                0.84,
                w.wear,
            )
        });
        let mut out = build_belt_panels(
            ctx.profile,
            support,
            ctx.under_clearance_m,
            with_tabard,
            !matches!(
                w.recipe_key(EquipmentSlot::Cloak),
                Some("cloak:ranger" | "cloak:royal_mantle")
            ),
            leather_mat.clone(),
            buckle_mat.clone(),
            tabard_mat,
        );
        let pouches: Vec<crate::PouchPattern> = if self.0 == BeltKind::Tool {
            // One at each hip and one at the back, a little to the left.
            TOOL_POUCHES
                .iter()
                .map(|&angle| crate::PouchPattern {
                    angle,
                    ..Default::default()
                })
                .collect()
        } else {
            w.pouch.into_iter().collect()
        };
        let pouch_mat = if woven {
            make_material_binding("cloth:coated", w.secondary_dye, None, 0.0, 0.6, w.wear)
        } else {
            leather_mat
        };
        if let Some(belt) = out
            .meshes
            .iter()
            .find(|m| m.name == "leather_belt")
            .cloned()
        {
            for pouch in pouches {
                let pieces = pouch.build(
                    ctx.profile,
                    &belt,
                    skirt,
                    pouch_mat.clone(),
                    buckle_mat.clone(),
                );
                out.meshes.extend(pieces);
            }
        }
        out
    }
}

struct SandalBuilder;

impl EquipmentPartBuilder for SandalBuilder {
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        let leather = make_material_binding(
            "leather:cured",
            ctx.wardrobe.leather_tint,
            None,
            0.,
            0.65,
            ctx.wardrobe.wear,
        );
        crate::build_sandals(ctx.profile, leather)
    }
}

/// Which boots a [`FootwearBuilder`] makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BootKind {
    Leather,
    Greaves,
    Deck,
}

struct FootwearBuilder(BootKind);

impl EquipmentPartBuilder for FootwearBuilder {
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        let w = ctx.wardrobe;
        let greaves = self.0 == BootKind::Greaves;
        let leather_mat = if self.0 == BootKind::Deck {
            make_material_binding("polymer:boots", w.leather_tint, None, 0.0, 0.66, w.wear)
        } else {
            make_material_binding(
                "leather:boots",
                w.leather_tint,
                None,
                0.0,
                0.54,
                w.wear + 0.12,
            )
        };
        let metal_mat = greaves.then(|| w.metal.material_binding(Some(w.trim_color), w.wear));
        w.boot_pattern()
            .build(ctx.profile, greaves, leather_mat, metal_mat)
    }
}

/// Where the tool belt's pouches hang, radians round the belt from the front, to the
/// wearer's left positive.
const TOOL_POUCHES: [f32; 3] = [-1.15, 1.2, 2.55];

/// A coat or a jacket worn in the outer slot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OuterCut {
    LabCoat,
    DutyJacket,
}

impl OuterCut {
    fn pattern(self) -> crate::JacketPattern {
        match self {
            Self::LabCoat => crate::JacketPattern::lab_coat(),
            Self::DutyJacket => crate::JacketPattern::duty_jacket(),
        }
    }
}

/// A coat or jacket over the torso garment, cut with room for it: in the wardrobe's cloak
/// dye, its facing the coat's own colour for a coat and the department's for a jacket.
struct OuterBuilder(OuterCut);

impl EquipmentPartBuilder for OuterBuilder {
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        self.fit(ctx, None)
    }

    fn build_fitted(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        surfaces: &FittingSurfaces<'_>,
    ) -> TailoredOutput {
        self.fit(ctx, surfaces.get("legs"))
    }

    fn covered_regions(&self) -> BodyRegionMask {
        BodyRegionMask::UPPER_ARMS
    }

    fn surface_name(&self, mesh: &BakedMesh) -> Option<&str> {
        if mesh.name.ends_with("_skirt") {
            Some("skirt")
        } else {
            mesh.name.ends_with("_upper").then_some("waist")
        }
    }

    fn layer_thickness_m(&self) -> f32 {
        0.012
    }
}

impl OuterBuilder {
    fn fit(&self, ctx: &EquipmentBuildContext<'_>, legs: Option<&BakedMesh>) -> TailoredOutput {
        let w = ctx.wardrobe;
        let (name, facing_color) = match self.0 {
            OuterCut::LabCoat => ("lab_coat", w.cloak_dye.map(|c| c * 0.9)),
            OuterCut::DutyJacket => ("duty_jacket", w.trim_color),
        };
        let fabric = make_material_binding("cloth:coated", w.cloak_dye, None, 0.0, 0.6, w.wear)
            .with_param("edge_trim", ashlar_people::MaterialParam::Float(0.0));
        let facing = make_material_binding(
            "cloth:coated",
            facing_color,
            Some(w.trim_color),
            0.0,
            0.6,
            w.wear,
        );
        self.0
            .pattern()
            .build_over(name, ctx.profile, fabric, facing, legs)
    }
}

struct ArmorBuilder(ArmorArchetype);

impl EquipmentPartBuilder for ArmorBuilder {
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        self.fit(ctx, None, None)
    }

    fn build_fitted(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        surfaces: &FittingSurfaces<'_>,
    ) -> TailoredOutput {
        self.fit(ctx, surfaces.get("waist"), surfaces.get("skirt"))
    }

    fn surface_name(&self, mesh: &BakedMesh) -> Option<&str> {
        mesh.name.ends_with("_cuirass").then_some("waist")
    }

    fn layer_thickness_m(&self) -> f32 {
        match self.0 {
            ArmorArchetype::KnightPlate => 0.024,
            ArmorArchetype::Brigandine => 0.018,
            ArmorArchetype::RangerLeather => 0.028,
        }
    }
}

impl ArmorBuilder {
    fn fit(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        sleeve: Option<&BakedMesh>,
        skirt: Option<&BakedMesh>,
    ) -> TailoredOutput {
        let w = ctx.wardrobe;
        let metal_mat = w.metal.material_binding(Some(w.trim_color), w.wear);
        let leather_mat =
            make_material_binding("leather:cured", w.leather_tint, None, 0.0, 0.52, w.wear);
        let brig_mat = make_material_binding(
            "leather:brigandine",
            w.leather_tint,
            Some(w.trim_color),
            0.0,
            0.50,
            w.wear,
        );
        build_armor_over_surface(
            ctx.profile,
            self.0,
            ctx.under_clearance_m,
            metal_mat,
            leather_mat,
            brig_mat,
            w.pauldrons.unwrap_or_else(|| self.0.pauldrons()),
            sleeve,
            w.fauld.unwrap_or_default(),
            skirt,
        )
    }
}

struct CloakBuilder(CloakCut);

impl EquipmentPartBuilder for CloakBuilder {
    fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
        self.fit(ctx, None)
    }

    fn build_fitted(
        &self,
        ctx: &EquipmentBuildContext<'_>,
        surfaces: &FittingSurfaces<'_>,
    ) -> TailoredOutput {
        self.fit(ctx, surfaces.get("waist"))
    }
}

impl CloakBuilder {
    fn fit(&self, ctx: &EquipmentBuildContext<'_>, support: Option<&BakedMesh>) -> TailoredOutput {
        let w = ctx.wardrobe;
        let key = if self.0 == CloakCut::RoyalMantle {
            "cloth:velvet"
        } else {
            "cloth:cloak"
        };
        let cloak_mat =
            make_material_binding(key, w.cloak_dye, Some(w.trim_color), 0.0, 0.85, w.wear);
        let clasp_mat = w.metal.material_binding(None, w.wear * 0.5);
        let name = match self.0 {
            CloakCut::Ranger => "ranger_cloak",
            CloakCut::HalfCape => "half_cape",
            CloakCut::RoyalMantle => "royal_mantle",
        };
        let has_shoulder_armor = matches!(
            w.recipe_key(EquipmentSlot::Armor),
            Some("armor:knight_plate" | "armor:brigandine")
        );
        build_cloak_over_surface(
            name,
            ctx.profile,
            self.0,
            ctx.under_clearance_m,
            has_shoulder_armor,
            cloak_mat,
            clasp_mat,
            w.cape
                .unwrap_or_else(|| crate::CapePattern::for_cut(self.0)),
            support,
        )
    }
}
