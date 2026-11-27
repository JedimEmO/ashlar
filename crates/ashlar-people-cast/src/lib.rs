//! People by the dozen.
//!
//! A place needs more people than anyone will write by hand. [`Person::cast`] makes one
//! from a seed and a [`Role`]: a body and a face inside the range real people span, hair
//! that suits their age, clothes cut for what they do, dyed from a palette of cloth a
//! village could own, and a way of walking that follows from their years and their build.
//!
//! The roles of [`Role::CREW`] are a station's: they wear a work suit in a department's
//! colour, with a harness, a coat or a jacket over it by what they do, and come from
//! anywhere.
//!
//! The same seed and role always give the same person.

use ashlar_people::{BeardStyle, CharacterSpec};
use ashlar_people_anim::Gait;
use ashlar_people_skin::HairStyle;
use ashlar_people_wardrobe::{
    BootPattern, BrimHatPattern, CloakStyle, MetalKind, OutfitPreset, WardrobeSpec,
};
use serde::{Deserialize, Serialize};

/// What a person does, which decides what they wear and roughly who they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// Works the land: a tunic, trousers and boots, often a hat.
    Farmer,
    /// Keeps a house or a stall: a dress.
    Villager,
    /// Buys and sells: a doublet and good boots.
    Merchant,
    /// Stands watch: a padded coat.
    Guard,
    /// Passing through: a long coat, worn.
    Traveller,
    /// Old enough to be listened to: a robe.
    Elder,
    /// Has the watch on a station's bridge: a duty jacket over the suit, in command's colour.
    Officer,
    /// Keeps a station's machines going: the suit in engineering's colour, a harness and a
    /// tool belt.
    Engineer,
    /// Watches a station's reactor: as the engineer, with work gloves.
    Technician,
    /// Grows a station's food: a coat over the suit, in the sciences' colour.
    Botanist,
    /// Sees to a station's crew when they are hurt: as the botanist.
    Medic,
    /// Feeds a station: the suit in services' colour.
    Cook,
    /// Works a station's dock: the suit in services' colour, a harness, a tool belt and
    /// gloves.
    DockHand,
}

impl Role {
    /// Every role of the village.
    pub const ALL: [Self; 6] = [
        Self::Farmer,
        Self::Villager,
        Self::Merchant,
        Self::Guard,
        Self::Traveller,
        Self::Elder,
    ];

    /// Every role of a station's crew.
    pub const CREW: [Self; 7] = [
        Self::Officer,
        Self::Engineer,
        Self::Technician,
        Self::Botanist,
        Self::Medic,
        Self::Cook,
        Self::DockHand,
    ];

    /// Whether the role is a station's.
    #[must_use]
    pub fn is_crew(self) -> bool {
        Self::CREW.contains(&self)
    }

    /// The department a crew role belongs to, which is the colour of their yoke, collar and
    /// cuffs; `None` for a village role.
    #[must_use]
    pub const fn department(self) -> Option<Department> {
        match self {
            Self::Officer => Some(Department::Command),
            Self::Engineer | Self::Technician => Some(Department::Engineering),
            Self::Botanist | Self::Medic => Some(Department::Sciences),
            Self::Cook | Self::DockHand => Some(Department::Services),
            _ => None,
        }
    }
}

/// A station's departments, each with one colour, few enough to tell apart at ten metres.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Department {
    /// The bridge: a cobalt blue.
    Command,
    /// The machines: a safety orange.
    Engineering,
    /// The growing and the healing: a green.
    Sciences,
    /// The galley, the stores and the dock: a yellow.
    Services,
}

impl Department {
    /// The department's colour, linear RGB.
    #[must_use]
    pub const fn colour(self) -> [f32; 3] {
        match self {
            Self::Command => [0.030, 0.075, 0.250],
            Self::Engineering => [0.46, 0.105, 0.012],
            Self::Sciences => [0.022, 0.175, 0.105],
            Self::Services => [0.44, 0.33, 0.025],
        }
    }
}

/// One person: everything needed to build, dress and move them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Person {
    /// What they do.
    pub role: Role,
    /// Their body, face and colouring.
    pub spec: CharacterSpec,
    /// How their hair is cut.
    pub hair: HairStyle,
    /// What they wear.
    pub wardrobe: WardrobeSpec,
    /// How they move.
    pub gait: Gait,
}

/// Dyes a village could own, as linear RGB: undyed linen and wool, and the plant dyes.
const CLOTH: [[f32; 3]; 10] = [
    [0.19, 0.16, 0.11],    // undyed linen
    [0.085, 0.066, 0.045], // undyed brown wool
    [0.030, 0.050, 0.085], // woad blue
    [0.060, 0.090, 0.115], // faded woad
    [0.115, 0.028, 0.022], // madder red
    [0.060, 0.045, 0.032], // walnut brown
    [0.150, 0.115, 0.030], // weld yellow
    [0.040, 0.065, 0.035], // moss green
    [0.040, 0.038, 0.038], // charcoal
    [0.100, 0.092, 0.080], // ash grey
];

/// Hair colours, darkest first.
const HAIR: [[f32; 3]; 6] = [
    [0.02, 0.018, 0.016],
    [0.07, 0.045, 0.028],
    [0.16, 0.10, 0.055],
    [0.28, 0.13, 0.05],
    [0.38, 0.28, 0.14],
    [0.50, 0.42, 0.26],
];

/// Eye colours.
const EYES: [[f32; 3]; 5] = [
    [0.11, 0.065, 0.035],
    [0.20, 0.13, 0.06],
    [0.20, 0.27, 0.16],
    [0.22, 0.32, 0.42],
    [0.30, 0.34, 0.36],
];

impl Person {
    /// Makes the person a seed and a role describe.
    #[must_use]
    pub fn cast(seed: u64, role: Role) -> Self {
        if role.is_crew() {
            return crew(seed, role);
        }
        let mut dice = Dice::new(seed, role);
        let mut spec = CharacterSpec::random(seed);

        // A drawn sex near the middle reads as neither, so each person is moved clear of it.
        // A villager in a dress is a woman and a guard is a man; the rest are either.
        let feminine = match role {
            Role::Villager => true,
            Role::Guard => false,
            _ => spec.phenotype.sex > 0.0,
        };
        let strength = 0.62 + 0.33 * dice.unit();
        spec.phenotype.sex = if feminine { strength } else { -strength };
        spec.phenotype.height_m =
            (if feminine { 1.64 } else { 1.77 } + 0.16 * dice.spread()).clamp(1.50, 1.96);
        let (youngest, oldest) = match role {
            Role::Elder => (58.0, 78.0),
            Role::Guard => (22.0, 45.0),
            Role::Merchant => (30.0, 60.0),
            _ => (19.0, 62.0),
        };
        spec.phenotype.age = youngest + (oldest - youngest) * dice.unit();
        let age = spec.phenotype.age;
        spec.phenotype.muscle = match role {
            Role::Farmer | Role::Guard => 0.25 + 0.5 * dice.unit(),
            Role::Merchant | Role::Elder => -0.3 + 0.4 * dice.unit(),
            _ => -0.1 + 0.5 * dice.unit(),
        };
        spec.phenotype.weight = match role {
            Role::Merchant => 0.6 * dice.unit(),
            _ => 0.45 * dice.spread(),
        };
        colour(&mut spec, role, feminine, &mut dice);

        let hair = if feminine {
            [
                HairStyle::LowBun,
                HairStyle::LowBun,
                HairStyle::HighPonytail,
                HairStyle::SidePartBob,
                HairStyle::CenterPart,
                HairStyle::LongWaves,
            ][dice.pick(6)]
        } else if age > 50.0 && dice.unit() < 0.3 {
            HairStyle::Bald
        } else {
            [
                HairStyle::ShortCrop,
                HairStyle::ShortCrop,
                HairStyle::SweptMedium,
                HairStyle::CenterPart,
            ][dice.pick(4)]
        };

        let wardrobe = dress(role, feminine, &mut dice);

        let gait = gait(&spec, role, seed, &mut dice);

        Self {
            role,
            spec,
            hair,
            wardrobe,
            gait,
        }
    }
}

/// The suits a station issues: slates and greys.
const SUITS: [[f32; 3]; 4] = [
    [0.050, 0.056, 0.064], // slate
    [0.038, 0.040, 0.045], // charcoal
    [0.068, 0.070, 0.068], // mid grey
    [0.046, 0.052, 0.044], // grey-green
];

/// A coat over the suit: off-whites.
const COATS: [[f32; 3]; 2] = [[0.62, 0.63, 0.61], [0.55, 0.58, 0.59]];

/// One of a station's crew. A crew comes from anywhere, so the ancestry is drawn evenly,
/// and their years are a working life's.
fn crew(seed: u64, role: Role) -> Person {
    let mut dice = Dice::new(seed, role);
    let mut spec = CharacterSpec::random(seed);
    let feminine = spec.phenotype.sex > 0.0;
    let strength = 0.62 + 0.33 * dice.unit();
    spec.phenotype.sex = if feminine { strength } else { -strength };
    spec.phenotype.height_m =
        (if feminine { 1.65 } else { 1.78 } + 0.16 * dice.spread()).clamp(1.50, 1.96);
    let (youngest, oldest) = match role {
        Role::Officer => (34.0, 58.0),
        Role::Technician | Role::DockHand => (22.0, 45.0),
        _ => (26.0, 56.0),
    };
    spec.phenotype.age = youngest + (oldest - youngest) * dice.unit();
    spec.phenotype.muscle = match role {
        Role::DockHand | Role::Engineer | Role::Technician => 0.2 + 0.5 * dice.unit(),
        _ => -0.15 + 0.5 * dice.unit(),
    };
    spec.phenotype.weight = 0.5 * dice.spread();
    let mix = [dice.unit(), dice.unit(), dice.unit()].map(|v| v * v + 0.02);
    let total: f32 = mix.iter().sum();
    spec.phenotype.ancestry = mix.map(|v| v / total);
    let ancestry = spec.phenotype.ancestry;
    spec.appearance.melanin =
        (ancestry[1] * 0.80 + ancestry[2] * 0.38 + ancestry[0] * 0.16 + 0.12 * dice.spread())
            .clamp(0.06, 0.92);
    // Nobody here works out of doors.
    spec.appearance.skin_roughness = (0.42 + 0.004 * (spec.phenotype.age - 20.0)).clamp(0.40, 0.60);
    spec.appearance.eye_color = EYES[dice.pick(EYES.len())];
    let darkest = if spec.appearance.melanin > 0.4 {
        2
    } else {
        HAIR.len()
    };
    let pigment = HAIR[dice.pick(darkest)];
    let grey = ((spec.phenotype.age - 42.0) / 26.0).clamp(0.0, 1.0) * (0.4 + 0.6 * dice.unit());
    spec.appearance.hair_color = mix_colour(pigment, [0.42, 0.41, 0.40], grey);
    spec.appearance.beard = if feminine {
        BeardStyle::CleanShaven
    } else {
        [
            BeardStyle::CleanShaven,
            BeardStyle::CleanShaven,
            BeardStyle::LightStubble,
            BeardStyle::HeavyStubble,
            BeardStyle::ShortBeard,
        ][dice.pick(5)]
    };
    // Kept short or kept up: hair a helmet's ring or a console's lamp does not catch.
    let hair = if feminine {
        [
            HairStyle::LowBun,
            HairStyle::HighPonytail,
            HairStyle::SidePartBob,
            HairStyle::LowBun,
        ][dice.pick(4)]
    } else if spec.phenotype.age > 40.0 && dice.unit() < 0.3 {
        HairStyle::Bald
    } else {
        [
            HairStyle::ShortCrop,
            HairStyle::ShortCrop,
            HairStyle::SweptMedium,
        ][dice.pick(3)]
    };
    let preset = match role {
        Role::Officer => OutfitPreset::CrewDutyJacket,
        Role::Engineer | Role::Technician | Role::DockHand => OutfitPreset::CrewHarness,
        Role::Botanist | Role::Medic => OutfitPreset::CrewLabCoat,
        _ => OutfitPreset::CrewJumpsuit,
    };
    let mut wardrobe = preset.build();
    if let Some(department) = role.department() {
        wardrobe.trim_color = department.colour();
    }
    wardrobe.primary_dye = SUITS[dice.pick(SUITS.len())];
    if preset == OutfitPreset::CrewLabCoat {
        wardrobe.cloak_dye = COATS[dice.pick(COATS.len())];
    }
    wardrobe.metal = MetalKind::ForgedSteel;
    wardrobe.wear = match role {
        Role::Engineer | Role::Technician | Role::DockHand => 0.25 + 0.25 * dice.unit(),
        _ => 0.06 + 0.12 * dice.unit(),
    };
    // Only the engineers and the dock wear gloves; the engineer works bare-handed.
    if role == Role::Engineer {
        wardrobe.armor = ashlar_people_wardrobe::ArmorStyle::None;
    }
    let gait = gait(&spec, role, seed, &mut dice);
    Person {
        role,
        spec,
        hair,
        wardrobe,
        gait,
    }
}

fn mix_colour(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    mix(a, b, t)
}

/// Skin, eyes, hair colour and beard, which go together and with a person's years.
fn colour(spec: &mut CharacterSpec, role: Role, feminine: bool, dice: &mut Dice) {
    let age = spec.phenotype.age;
    // One valley, with a few who came from further off.
    let far = dice.unit() < 0.15;
    spec.phenotype.ancestry = if far {
        let african = 0.2 + 0.6 * dice.unit();
        [0.15, african, 0.85 - african]
    } else {
        [0.82, 0.06, 0.12]
    };
    spec.appearance.melanin = (spec.phenotype.ancestry[1] * 0.72
        + spec.phenotype.ancestry[2] * 0.34
        + spec.phenotype.ancestry[0] * 0.18
        + 0.18 * dice.spread())
    .clamp(0.06, 0.92);
    // Outdoor work and years both roughen skin.
    spec.appearance.skin_roughness = (0.44
        + 0.004 * (age - 20.0)
        + if matches!(role, Role::Farmer | Role::Traveller) {
            0.05
        } else {
            0.0
        })
    .clamp(0.40, 0.68);
    spec.appearance.eye_color = EYES[dice.pick(EYES.len())];
    // Hair darkens with skin, and greys from the forties on.
    let darkest = if spec.appearance.melanin > 0.45 {
        2
    } else {
        HAIR.len()
    };
    let pigment = HAIR[dice.pick(darkest)];
    let grey = ((age - 42.0) / 26.0).clamp(0.0, 1.0) * (0.5 + 0.5 * dice.unit());
    spec.appearance.hair_color = mix(pigment, [0.42, 0.41, 0.40], grey);
    spec.appearance.beard = if feminine {
        BeardStyle::CleanShaven
    } else {
        [
            BeardStyle::CleanShaven,
            BeardStyle::LightStubble,
            BeardStyle::HeavyStubble,
            BeardStyle::ShortBeard,
            BeardStyle::ShortBeard,
        ][dice.pick(5)]
    };
}

/// Years slow and stoop a walk; weight widens it; everyone has their own rhythm.
fn gait(spec: &CharacterSpec, role: Role, seed: u64, dice: &mut Dice) -> Gait {
    let age = spec.phenotype.age;
    let old = ((age - 50.0) / 28.0).clamp(0.0, 1.0);
    Gait {
        walk_speed: (1.32 - 0.34 * old + 0.10 * dice.spread()).clamp(0.85, 1.5),
        stride: 1.0 - 0.12 * old,
        arm_swing: 0.8 + 0.4 * dice.unit() - 0.2 * old,
        sway: 0.85 + 0.3 * dice.unit() + 0.25 * spec.phenotype.weight.max(0.0),
        stoop: 0.14 * old + if role == Role::Farmer { 0.03 } else { 0.0 },
        stance_width: 0.9 + 0.2 * spec.phenotype.weight.max(0.0),
        seed: u32::try_from(seed & 0xffff_ffff).unwrap_or(0),
        ..Gait::default()
    }
}

/// The clothes of a role, dyed from the palette.
fn dress(role: Role, feminine: bool, dice: &mut Dice) -> WardrobeSpec {
    let preset = match role {
        Role::Farmer => OutfitPreset::Commoner,
        Role::Villager => [OutfitPreset::Sundress, OutfitPreset::KeyholeDress][dice.pick(2)],
        Role::Merchant => OutfitPreset::Scholar,
        Role::Guard => OutfitPreset::Gambeson,
        Role::Traveller => OutfitPreset::Traveler,
        // The elder; a crew role is dressed by `crew` and never comes here.
        _ => OutfitPreset::Robe,
    };
    let mut wardrobe = preset.build();
    // A cloak is a cloth simulation of its own, and a street of them is a slow street.
    wardrobe.cloak = CloakStyle::None;
    wardrobe.primary_dye = CLOTH[dice.pick(CLOTH.len())];
    wardrobe.secondary_dye = CLOTH[[1, 8, 9, 0][dice.pick(4)]];
    wardrobe.skirt_dye =
        (role == Role::Villager && dice.unit() < 0.4).then(|| CLOTH[dice.pick(CLOTH.len())]);
    wardrobe.trim_color = CLOTH[dice.pick(CLOTH.len())];
    let tan = 0.7 + 0.5 * dice.unit();
    wardrobe.leather_tint = [0.10 * tan, 0.054 * tan, 0.028 * tan];
    wardrobe.wear = match role {
        Role::Merchant => 0.08 + 0.12 * dice.unit(),
        Role::Traveller | Role::Farmer => 0.35 + 0.3 * dice.unit(),
        _ => 0.15 + 0.3 * dice.unit(),
    };
    if role == Role::Villager {
        wardrobe.dress_fabric = Some("cloth:linen".into());
    }
    if matches!(role, Role::Farmer | Role::Villager) && !feminine || role == Role::Farmer {
        wardrobe.boots = Some(BootPattern::ankle());
    }
    if matches!(role, Role::Farmer | Role::Traveller) && dice.unit() < 0.5 {
        let straw = dice.unit() < 0.5;
        wardrobe.hat = Some(BrimHatPattern {
            brim_m: 0.085 + 0.03 * dice.unit(),
            crown_m: 0.10 + 0.03 * dice.unit(),
            bend_m: 0.0,
            felt: if straw {
                [0.42, 0.33, 0.16]
            } else {
                [0.10, 0.08, 0.06]
            },
        });
    }
    wardrobe
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// A stream of draws fixed by a seed and a role.
struct Dice(u64);

impl Dice {
    fn new(seed: u64, role: Role) -> Self {
        Self(seed ^ ((role as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A draw in `0..1`.
    fn unit(&mut self) -> f32 {
        f32::from(u16::try_from(self.next() >> 48).unwrap_or(0)) / 65_536.0
    }

    /// A draw in `-1..1` that favours the middle.
    fn spread(&mut self) -> f32 {
        self.unit() + self.unit() - 1.0
    }

    /// A draw in `0..count`.
    fn pick(&mut self, count: usize) -> usize {
        let count = u64::try_from(count.max(1)).unwrap_or(1);
        usize::try_from(self.next() % count).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_and_a_role_always_give_the_same_person() {
        for role in Role::ALL {
            assert_eq!(Person::cast(7, role), Person::cast(7, role));
        }
        assert_ne!(Person::cast(7, Role::Farmer), Person::cast(8, Role::Farmer));
    }

    #[test]
    fn people_stay_inside_what_the_body_can_be() {
        for seed in 0..200 {
            for role in Role::ALL {
                let person = Person::cast(seed, role);
                let body = person.spec.phenotype;
                assert!(
                    (1.50..=1.96).contains(&body.height_m),
                    "height {}",
                    body.height_m
                );
                assert!((19.0..=78.0).contains(&body.age), "age {}", body.age);
                assert!(body.sex.abs() >= 0.6, "sex {} reads as neither", body.sex);
                let total: f32 = body.ancestry.iter().sum();
                assert!((total - 1.0).abs() < 1e-3);
                assert!((0.85..=1.5).contains(&person.gait.walk_speed));
            }
        }
    }

    #[test]
    fn a_role_is_recognisable_by_its_clothes_and_years() {
        for seed in 0..50 {
            assert!(Person::cast(seed, Role::Elder).spec.phenotype.age >= 58.0);
            assert!(Person::cast(seed, Role::Villager).spec.phenotype.sex > 0.0);
            assert!(Person::cast(seed, Role::Guard).spec.phenotype.sex < 0.0);
            for role in Role::ALL {
                assert_eq!(Person::cast(seed, role).wardrobe.cloak, CloakStyle::None);
            }
        }
    }

    #[test]
    fn a_crew_wears_its_department_and_its_suit() {
        for seed in 0..40 {
            for role in Role::CREW {
                let person = Person::cast(seed, role);
                assert_eq!(person, Person::cast(seed, role));
                let body = person.spec.phenotype;
                assert!((1.50..=1.96).contains(&body.height_m));
                assert!((22.0..=58.0).contains(&body.age), "age {}", body.age);
                assert!(body.sex.abs() >= 0.6);
                assert!((body.ancestry.iter().sum::<f32>() - 1.0).abs() < 1e-3);
                assert_eq!(
                    Some(person.wardrobe.trim_color),
                    role.department().map(Department::colour)
                );
                assert_eq!(
                    person.wardrobe.torso,
                    ashlar_people_wardrobe::TorsoStyle::Jumpsuit
                );
                assert_eq!(person.wardrobe.cloak, CloakStyle::None);
            }
        }
        // The village is cast as it was.
        assert!(Role::ALL.iter().all(|role| !role.is_crew()));
    }

    #[test]
    fn a_street_of_people_is_not_one_person() {
        let heights: Vec<f32> = (0..40)
            .map(|seed| Person::cast(seed, Role::Farmer).spec.phenotype.height_m)
            .collect();
        let (low, high) = heights.iter().fold((f32::MAX, f32::MIN), |(low, high), h| {
            (low.min(*h), high.max(*h))
        });
        assert!(high - low > 0.12, "heights span only {}", high - low);
        let dyes: std::collections::BTreeSet<String> = (0..40)
            .map(|seed| {
                format!(
                    "{:?}",
                    Person::cast(seed, Role::Farmer).wardrobe.primary_dye
                )
            })
            .collect();
        assert!(dyes.len() >= 6, "only {} dyes in forty farmers", dyes.len());
    }
}
