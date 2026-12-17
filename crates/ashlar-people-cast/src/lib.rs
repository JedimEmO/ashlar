//! Data-driven population casting: people by the dozen from serializable [`RoleTable`]s.
//!
//! A place needs more people than anyone will write by hand. A [`RoleTable`] holds
//! open-schema, RON/JSON-serializable [`RoleProfile`] entries keyed by stable string
//! [`RoleId`]s — describing age, stature, build, ancestry distribution, hair, outfits,
//! dye palettes, and gait modifiers for any setting (medieval village, orbital station,
//! cyberpunk district, fantasy guild, etc.).
//!
//! A person is drawn from their seed and the FNV-1a hash of their role's key, so adding
//! or reordering roles in a table changes nobody already cast.
//!
//! A role casts on any pack, the library's own or a character a game brings
//! ([`RoleProfile::cast_on`]). The person is the same on each, and a role also draws
//! what a pack declares by name: its sliders, its dyes and the parts it wears.

use std::{collections::BTreeMap, fmt};

use ashlar_people::{BeardStyle, CharacterSpec};
use ashlar_people_anim::Gait;
use ashlar_people_skin::HairStyle;
use ashlar_people_wardrobe::{
    BootPattern, BrimHatPattern, CloakStyle, HandStyle, MetalKind, OutfitPreset, WardrobeSpec,
};
use serde::{Deserialize, Serialize};

mod pack_role;
pub use pack_role::{CastError, DyeDraw, ShapeDraw, SliderDraw, WearDraw};

/// Open-schema string identifier for a population role (e.g. `"farmer"`, `"officer"`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RoleId(pub String);

impl RoleId {
    /// Borrow the underlying role key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for RoleId {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

impl From<String> for RoleId {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl fmt::Display for RoleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Sex presentation distribution for a [`RoleProfile`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SexPolicy {
    /// Draw according to the base seed's natural variation.
    #[default]
    Any,
    /// Always feminine presentation.
    Feminine,
    /// Always masculine presentation.
    Masculine,
}

/// Regional ancestry distribution model for a [`RoleProfile`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum AncestryMix {
    /// Mostly a local regional blend `[eu, af, as]` with `visitor_chance` of outsiders.
    LocalWithVisitors {
        /// Predominant local ancestry weights `[eu, af, as]`.
        local: [f32; 3],
        /// Probability in `[0, 1]` of drawing a visitor from afar.
        visitor_chance: f32,
    },
    /// Cosmopolitan population drawn evenly across ancestry axes.
    #[default]
    Cosmopolitan,
}

/// When to swap footwear to ankle boots on a cast individual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnkleBootsPolicy {
    /// Keep the preset's footwear pattern.
    #[default]
    KeepPreset,
    /// Use ankle boots on masculine individuals.
    MasculineOnly,
    /// Always use ankle boots.
    Always,
}

/// Optional fitted-hat rule for a [`RoleProfile`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HatRule {
    /// Probability in `[0, 1]` that a cast individual wears a hat.
    pub chance: f32,
    /// Brim width range `[min_m, max_m]`.
    pub brim_m: [f32; 2],
    /// Crown height range `[min_m, max_m]`.
    pub crown_m: [f32; 2],
    /// Linear RGB felt colours to draw from.
    pub felt_palette: Vec<[f32; 3]>,
}

/// Declarative outfit & palette rule for a [`RoleProfile`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutfitRule {
    /// Candidate [`OutfitPreset`]s to pick from. With none, nothing of the wardrobe is
    /// worn: the people of such a role wear parts of their pack.
    #[serde(default)]
    pub presets: Vec<OutfitPreset>,
    /// Disable cloaks for crowd performance (individual cloaks can be layered later).
    #[serde(default = "default_true")]
    pub disable_cloak: bool,
    /// Linear RGB palette for `primary_dye` (empty keeps the preset's dye).
    #[serde(default)]
    pub primary_palette: Vec<[f32; 3]>,
    /// Linear RGB palette for `secondary_dye` (empty keeps the preset's dye).
    #[serde(default)]
    pub secondary_palette: Vec<[f32; 3]>,
    /// Linear RGB palette for `cloak_dye` / outer coat dye (empty keeps preset).
    #[serde(default)]
    pub coat_palette: Vec<[f32; 3]>,
    /// Probability in `[0, 1]` of giving a dress a contrasting `skirt_dye` from `primary_palette`.
    #[serde(default)]
    pub skirt_dye_chance: f32,
    /// Fixed accent trim colour (e.g. a department or faction colour).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_trim: Option<[f32; 3]>,
    /// If `fixed_trim` is `None`, draw `trim_color` from `primary_palette`.
    #[serde(default)]
    pub trim_from_primary: bool,
    /// Optional dress fabric catalog key override (e.g. `"cloth:linen"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dress_fabric: Option<String>,
    /// Optional leather tint tan multiplier `[min, max]` applied to `[0.10, 0.054, 0.028]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leather_tan_range: Option<[f32; 2]>,
    /// Optional fixed metal finish override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metal_override: Option<MetalKind>,
    /// Weathering / wear range `[min, max]`.
    #[serde(default = "default_wear_range")]
    pub wear_range: [f32; 2],
    /// Policy for replacing boot height with ankle boots.
    #[serde(default)]
    pub ankle_boots: AnkleBootsPolicy,
    /// Strip handwear (`wardrobe.hands = HandStyle::None`) even if the chosen preset includes gloves.
    #[serde(default)]
    pub bare_hands: bool,
    /// Optional hat generation rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hat: Option<HatRule>,
}

impl Default for OutfitRule {
    fn default() -> Self {
        Self {
            presets: Vec::new(),
            disable_cloak: true,
            primary_palette: Vec::new(),
            secondary_palette: Vec::new(),
            coat_palette: Vec::new(),
            skirt_dye_chance: 0.0,
            fixed_trim: None,
            trim_from_primary: false,
            dress_fabric: None,
            leather_tan_range: None,
            metal_override: None,
            wear_range: default_wear_range(),
            ankle_boots: AnkleBootsPolicy::default(),
            bare_hands: false,
            hat: None,
        }
    }
}

const fn default_true() -> bool {
    true
}

const fn default_wear_range() -> [f32; 2] {
    [0.15, 0.45]
}

/// Complete data-driven casting profile for one role.
///
/// A field left out of a file is as [`RoleProfile::default`] has it, so a role says only
/// what sets its people apart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleProfile {
    /// Stable role identifier.
    pub id: RoleId,
    /// Sex presentation policy.
    #[serde(default)]
    pub sex: SexPolicy,
    /// Mean feminine stature in metres.
    pub female_height_m: f32,
    /// Mean masculine stature in metres.
    pub male_height_m: f32,
    /// Age range `[min_years, max_years]`.
    pub age_range: [f32; 2],
    /// Muscularity range `[min, max]`.
    pub muscle_range: [f32; 2],
    /// Weight distribution: when `weight_spread` is true, draws `weight_range[1] * spread()`,
    /// otherwise draws uniformly in `weight_range`.
    pub weight_range: [f32; 2],
    /// Use bell-shaped centered weight distribution instead of uniform `[min, max]`.
    #[serde(default = "default_true")]
    pub weight_spread: bool,
    /// Ancestry mix.
    #[serde(default)]
    pub ancestry: AncestryMix,
    /// Base skin roughness at age 20.
    pub base_skin_roughness: f32,
    /// Maximum skin roughness clamp.
    pub max_skin_roughness: f32,
    /// Candidate feminine hairstyles.
    pub hair_feminine: Vec<HairStyle>,
    /// Candidate masculine hairstyles.
    pub hair_masculine: Vec<HairStyle>,
    /// Age above which masculine baldness may occur.
    pub bald_age: f32,
    /// Probability of baldness past `bald_age`.
    pub bald_chance: f32,
    /// Candidate masculine beard styles.
    pub beards_masculine: Vec<BeardStyle>,
    /// Skin darker than this melanin has hair from the two darkest colours only.
    pub dark_hair_melanin: f32,
    /// How grey hair goes by the age it is greyest, the least and the most: a person's
    /// share is drawn between the two. Greying starts at 42 and is full at 68.
    pub greying: [f32; 2],
    /// Outfit & palette rules.
    pub outfit: OutfitRule,
    /// Extra gait stoop bias (e.g. field labour).
    pub stoop_bias: f32,
    /// The pack's sliders drawn, by name. A slider not named stands where the pack puts
    /// it for the person.
    pub sliders: BTreeMap<String, SliderDraw>,
    /// The pack's shapes held where a face rests. A shape not named is not held.
    pub shapes: Vec<ShapeDraw>,
    /// The colours drawn, by the name of a dye or of a material of the pack. One not
    /// named is as the pack has it for the person.
    pub dyes: BTreeMap<String, DyeDraw>,
    /// The parts of the pack worn, by slot. A slot not named wears the first part the
    /// pack declares for it.
    pub wears: BTreeMap<String, WearDraw>,
}

impl Default for RoleProfile {
    /// Grown people of any sex and ancestry, of middling build, with no hair cut for
    /// them and nothing of the wardrobe on.
    fn default() -> Self {
        Self {
            id: RoleId::from("person"),
            sex: SexPolicy::Any,
            female_height_m: 1.64,
            male_height_m: 1.77,
            age_range: [18.0, 65.0],
            muscle_range: [-0.3, 0.3],
            weight_range: [-0.5, 0.5],
            weight_spread: true,
            ancestry: AncestryMix::Cosmopolitan,
            base_skin_roughness: 0.5,
            max_skin_roughness: 0.62,
            hair_feminine: Vec::new(),
            hair_masculine: Vec::new(),
            bald_age: 45.0,
            bald_chance: 0.0,
            beards_masculine: Vec::new(),
            dark_hair_melanin: 0.55,
            greying: [0.0, 1.0],
            outfit: OutfitRule::default(),
            stoop_bias: 0.0,
            sliders: BTreeMap::new(),
            shapes: Vec::new(),
            dyes: BTreeMap::new(),
            wears: BTreeMap::new(),
        }
    }
}

/// One cast person produced from a [`RoleTable`] + [`RoleId`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CastPerson {
    /// Stable string role identifier.
    pub role: RoleId,
    /// Their body, face and colouring.
    pub spec: CharacterSpec,
    /// How their hair is cut.
    pub hair: HairStyle,
    /// What they wear.
    pub wardrobe: WardrobeSpec,
    /// The parts of their pack they wear, by name, what lies on the skin first. Empty
    /// for a person cast on no pack.
    #[serde(default)]
    pub wears: Vec<String>,
    /// How they move.
    pub gait: Gait,
}

/// Collection of data-driven [`RoleProfile`]s serializable as RON or JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoleTable {
    /// Role profiles keyed by their stable [`RoleId`].
    pub roles: BTreeMap<RoleId, RoleProfile>,
}

impl RoleTable {
    /// Insert or replace a [`RoleProfile`] in this table.
    pub fn insert(&mut self, profile: RoleProfile) {
        self.roles.insert(profile.id.clone(), profile);
    }

    /// Look up a role profile by string key.
    #[must_use]
    pub fn get(&self, role: &str) -> Option<&RoleProfile> {
        self.roles.get(&RoleId(role.to_owned()))
    }

    /// Deterministically cast one person from `seed` and `role`.
    #[must_use]
    pub fn cast(&self, seed: u64, role: &str) -> Option<CastPerson> {
        self.get(role).map(|profile| profile.cast(seed))
    }

    /// Merge all roles from `other` into `self` (overwriting matching keys).
    pub fn extend_from(&mut self, other: Self) {
        self.roles.extend(other.roles);
    }
}

impl RoleProfile {
    /// Deterministically cast one [`CastPerson`] from `seed` using this profile.
    #[must_use]
    pub fn cast(&self, seed: u64) -> CastPerson {
        let mut dice = Dice::from_key(seed, self.id.as_str());
        let mut spec = CharacterSpec::random(seed);

        let feminine = match self.sex {
            SexPolicy::Feminine => true,
            SexPolicy::Masculine => false,
            SexPolicy::Any => spec.phenotype.sex > 0.0,
        };
        let strength = 0.62 + 0.33 * dice.unit();
        spec.phenotype.sex = if feminine { strength } else { -strength };
        let mean_h = if feminine {
            self.female_height_m
        } else {
            self.male_height_m
        };
        spec.phenotype.height_m = (mean_h + 0.16 * dice.spread()).clamp(1.50, 1.96);

        let age = lerp_range(self.age_range, dice.unit());
        spec.phenotype.age = age;
        spec.phenotype.muscle = lerp_range(self.muscle_range, dice.unit());
        spec.phenotype.weight = if self.weight_spread {
            self.weight_range[1] * dice.spread()
        } else {
            lerp_range(self.weight_range, dice.unit())
        };

        apply_colouring(&mut spec, self, feminine, &mut dice);

        let hair = if feminine {
            pick_or(&self.hair_feminine, HairStyle::LowBun, &mut dice)
        } else if age > self.bald_age && dice.unit() < self.bald_chance {
            HairStyle::Bald
        } else {
            pick_or(&self.hair_masculine, HairStyle::ShortCrop, &mut dice)
        };

        let wardrobe = build_outfit(&self.outfit, feminine, &mut dice);
        let gait = build_gait(&spec, self.stoop_bias, seed, &mut dice);

        CastPerson {
            role: self.id.clone(),
            spec,
            hair,
            wardrobe,
            wears: Vec::new(),
            gait,
        }
    }
}

fn lerp_range(range: [f32; 2], t: f32) -> f32 {
    range[0] + (range[1] - range[0]) * t
}

fn pick_or<T: Copy>(items: &[T], fallback: T, dice: &mut Dice) -> T {
    if items.is_empty() {
        fallback
    } else {
        items[dice.pick(items.len())]
    }
}

fn apply_colouring(
    spec: &mut CharacterSpec,
    profile: &RoleProfile,
    feminine: bool,
    dice: &mut Dice,
) {
    let age = spec.phenotype.age;
    match profile.ancestry {
        AncestryMix::LocalWithVisitors {
            local,
            visitor_chance,
        } => {
            if dice.unit() < visitor_chance {
                let african = 0.2 + 0.6 * dice.unit();
                spec.phenotype.ancestry = [0.15, african, 0.85 - african];
            } else {
                spec.phenotype.ancestry = local;
            }
            spec.appearance.melanin = (spec.phenotype.ancestry[1] * 0.72
                + spec.phenotype.ancestry[2] * 0.34
                + spec.phenotype.ancestry[0] * 0.18
                + 0.18 * dice.spread())
            .clamp(0.06, 0.92);
        }
        AncestryMix::Cosmopolitan => {
            let mix = [dice.unit(), dice.unit(), dice.unit()].map(|v| v * v + 0.02);
            let total: f32 = mix.iter().sum();
            spec.phenotype.ancestry = mix.map(|v| v / total);
            let a = spec.phenotype.ancestry;
            spec.appearance.melanin =
                (a[1] * 0.80 + a[2] * 0.38 + a[0] * 0.16 + 0.12 * dice.spread()).clamp(0.06, 0.92);
        }
    }

    spec.appearance.skin_roughness = (profile.base_skin_roughness + 0.004 * (age - 20.0))
        .clamp(0.40, profile.max_skin_roughness);
    spec.appearance.eye_color = EYES[dice.pick(EYES.len())];

    let darkest = if spec.appearance.melanin > profile.dark_hair_melanin {
        2
    } else {
        HAIR.len()
    };
    let pigment = HAIR[dice.pick(darkest)];
    let grey = ((age - 42.0) / 26.0).clamp(0.0, 1.0) * lerp_range(profile.greying, dice.unit());
    spec.appearance.hair_color = mix(pigment, [0.42, 0.41, 0.40], grey);

    spec.appearance.beard = if feminine {
        BeardStyle::CleanShaven
    } else {
        pick_or(&profile.beards_masculine, BeardStyle::CleanShaven, dice)
    };
}

fn build_outfit(rule: &OutfitRule, feminine: bool, dice: &mut Dice) -> WardrobeSpec {
    if rule.presets.is_empty() {
        return WardrobeSpec::nothing();
    }
    let preset = rule.presets[dice.pick(rule.presets.len())];
    let mut wardrobe = preset.build();
    if rule.disable_cloak {
        wardrobe.cloak = CloakStyle::None;
    }
    if !rule.primary_palette.is_empty() {
        wardrobe.primary_dye = rule.primary_palette[dice.pick(rule.primary_palette.len())];
    }
    if !rule.secondary_palette.is_empty() {
        wardrobe.secondary_dye = rule.secondary_palette[dice.pick(rule.secondary_palette.len())];
    }
    if !rule.coat_palette.is_empty() {
        wardrobe.cloak_dye = rule.coat_palette[dice.pick(rule.coat_palette.len())];
    }
    if rule.skirt_dye_chance > 0.0 && !rule.primary_palette.is_empty() {
        wardrobe.skirt_dye = (dice.unit() < rule.skirt_dye_chance)
            .then(|| rule.primary_palette[dice.pick(rule.primary_palette.len())]);
    }
    if let Some(trim) = rule.fixed_trim {
        wardrobe.trim_color = trim;
    } else if rule.trim_from_primary && !rule.primary_palette.is_empty() {
        wardrobe.trim_color = rule.primary_palette[dice.pick(rule.primary_palette.len())];
    }
    if let Some(tan_range) = rule.leather_tan_range {
        let tan = lerp_range(tan_range, dice.unit());
        wardrobe.leather_tint = [0.10 * tan, 0.054 * tan, 0.028 * tan];
    }
    if let Some(metal) = rule.metal_override {
        wardrobe.metal = metal;
    }
    wardrobe.wear = lerp_range(rule.wear_range, dice.unit());
    if let Some(fabric) = &rule.dress_fabric {
        wardrobe.dress_fabric = Some(fabric.clone());
    }
    if matches!(
        (rule.ankle_boots, feminine),
        (AnkleBootsPolicy::Always, _) | (AnkleBootsPolicy::MasculineOnly, false)
    ) {
        wardrobe.boots = Some(BootPattern::ankle());
    }
    if rule.bare_hands {
        wardrobe.hands = HandStyle::None;
    }
    if let Some(hat) = &rule.hat
        && dice.unit() < hat.chance
        && !hat.felt_palette.is_empty()
    {
        let felt = hat.felt_palette[dice.pick(hat.felt_palette.len())];
        wardrobe.hat = Some(BrimHatPattern {
            brim_m: lerp_range(hat.brim_m, dice.unit()),
            crown_m: lerp_range(hat.crown_m, dice.unit()),
            bend_m: 0.0,
            felt,
        });
    }
    wardrobe
}

fn build_gait(spec: &CharacterSpec, stoop_bias: f32, seed: u64, dice: &mut Dice) -> Gait {
    let age = spec.phenotype.age;
    let old = ((age - 50.0) / 28.0).clamp(0.0, 1.0);
    Gait {
        walk_speed: (1.32 - 0.34 * old + 0.10 * dice.spread()).clamp(0.85, 1.5),
        stride: 1.0 - 0.12 * old,
        arm_swing: 0.8 + 0.4 * dice.unit() - 0.2 * old,
        sway: 0.85 + 0.3 * dice.unit() + 0.25 * spec.phenotype.weight.max(0.0),
        stoop: 0.14 * old + stoop_bias,
        stance_width: 0.9 + 0.2 * spec.phenotype.weight.max(0.0),
        seed: u32::try_from(seed & 0xffff_ffff).unwrap_or(0),
        ..Gait::default()
    }
}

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

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// Stable 64-bit FNV-1a hash of a role key string so reordering roles never shifts seeds.
const fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    hash
}

/// A deterministic stream of draws fixed by a seed and a stable string role key.
struct Dice(u64);

impl Dice {
    fn from_key(seed: u64, key: &str) -> Self {
        let key_hash = fnv1a_64(key.as_bytes());
        Self(seed ^ key_hash.wrapping_mul(0x9e37_79b9_7f4a_7c15))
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

    #[allow(clippy::too_many_lines, reason = "explicit test fixture table")]
    fn sample_role_table() -> RoleTable {
        let mut table = RoleTable::default();
        table.insert(RoleProfile {
            id: RoleId::from("worker"),
            sex: SexPolicy::Any,
            female_height_m: 1.64,
            male_height_m: 1.77,
            age_range: [20.0, 62.0],
            muscle_range: [0.2, 0.7],
            weight_range: [-0.4, 0.4],
            weight_spread: true,
            ancestry: AncestryMix::LocalWithVisitors {
                local: [0.80, 0.08, 0.12],
                visitor_chance: 0.15,
            },
            base_skin_roughness: 0.48,
            max_skin_roughness: 0.68,
            hair_feminine: vec![HairStyle::LowBun, HairStyle::HighPonytail],
            hair_masculine: vec![HairStyle::ShortCrop, HairStyle::SweptMedium],
            bald_age: 50.0,
            bald_chance: 0.3,
            beards_masculine: vec![BeardStyle::CleanShaven, BeardStyle::ShortBeard],
            dark_hair_melanin: 0.45,
            greying: [0.5, 1.0],
            outfit: OutfitRule {
                presets: vec![OutfitPreset::Commoner],
                disable_cloak: true,
                primary_palette: vec![
                    [0.19, 0.16, 0.11],
                    [0.085, 0.066, 0.045],
                    [0.030, 0.050, 0.085],
                    [0.115, 0.028, 0.022],
                    [0.150, 0.115, 0.030],
                    [0.040, 0.065, 0.035],
                    [0.040, 0.038, 0.038],
                ],
                secondary_palette: vec![[0.085, 0.066, 0.045], [0.10, 0.09, 0.08]],
                coat_palette: Vec::new(),
                skirt_dye_chance: 0.0,
                fixed_trim: None,
                trim_from_primary: true,
                dress_fabric: None,
                leather_tan_range: Some([0.7, 1.2]),
                metal_override: None,
                wear_range: [0.30, 0.60],
                ankle_boots: AnkleBootsPolicy::Always,
                bare_hands: false,
                hat: Some(HatRule {
                    chance: 0.5,
                    brim_m: [0.085, 0.115],
                    crown_m: [0.10, 0.13],
                    felt_palette: vec![[0.42, 0.33, 0.16], [0.10, 0.08, 0.06]],
                }),
            },
            stoop_bias: 0.03,
            ..RoleProfile::default()
        });
        table.insert(RoleProfile {
            id: RoleId::from("technician"),
            sex: SexPolicy::Any,
            female_height_m: 1.65,
            male_height_m: 1.78,
            age_range: [22.0, 52.0],
            muscle_range: [0.1, 0.6],
            weight_range: [-0.45, 0.45],
            weight_spread: true,
            ancestry: AncestryMix::Cosmopolitan,
            base_skin_roughness: 0.42,
            max_skin_roughness: 0.60,
            hair_feminine: vec![HairStyle::LowBun, HairStyle::SidePartBob],
            hair_masculine: vec![HairStyle::ShortCrop],
            bald_age: 42.0,
            bald_chance: 0.25,
            beards_masculine: vec![BeardStyle::CleanShaven, BeardStyle::LightStubble],
            dark_hair_melanin: 0.40,
            greying: [0.4, 1.0],
            outfit: OutfitRule {
                presets: vec![OutfitPreset::CrewHarness],
                disable_cloak: true,
                primary_palette: vec![[0.050, 0.056, 0.064], [0.038, 0.040, 0.045]],
                secondary_palette: Vec::new(),
                coat_palette: Vec::new(),
                skirt_dye_chance: 0.0,
                fixed_trim: Some([0.46, 0.105, 0.012]),
                trim_from_primary: false,
                dress_fabric: None,
                leather_tan_range: None,
                metal_override: Some(MetalKind::ForgedSteel),
                wear_range: [0.25, 0.50],
                ankle_boots: AnkleBootsPolicy::KeepPreset,
                bare_hands: false,
                hat: None,
            },
            stoop_bias: 0.0,
            ..RoleProfile::default()
        });
        table.insert(RoleProfile {
            id: RoleId::from("engineer"),
            outfit: OutfitRule {
                bare_hands: true,
                ..table.get("technician").expect("technician").outfit.clone()
            },
            ..table.get("technician").expect("technician").clone()
        });
        table
    }

    #[test]
    fn a_role_is_the_same_person_on_the_library_s_pack_as_on_none() {
        let pack = ashlar_people::build_synthetic_pack();
        let table = sample_role_table();
        for seed in 0..16 {
            let on = table.cast_on(seed, "worker", &pack).expect("cast");
            assert_eq!(Some(on), table.cast(seed, "worker"));
        }
        // A role that draws what the pack does not have is refused by that name.
        let mut role = table.get("worker").expect("the role").clone();
        role.wears.insert("hair".into(), WearDraw::default());
        let refused = role.cast_on(0, &pack).expect_err("refused").to_string();
        assert!(refused.contains("hair"), "{refused}");
        assert!(table.cast_on(0, "nobody", &pack).is_err());
    }

    #[test]
    fn a_role_says_only_what_sets_its_people_apart() {
        let role: RoleProfile =
            ron::from_str(r#"(id: "elder", age_range: (60.0, 80.0))"#).expect("a short role");
        assert_eq!(
            role,
            RoleProfile {
                id: RoleId::from("elder"),
                age_range: [60.0, 80.0],
                ..RoleProfile::default()
            }
        );
        // With no outfit to pick from, nothing of the wardrobe is worn.
        assert_eq!(role.cast(3).wardrobe, WardrobeSpec::nothing());
    }

    #[test]
    fn a_seed_and_a_role_always_give_the_same_person() {
        let table = sample_role_table();
        for role in ["worker", "technician", "engineer"] {
            assert_eq!(table.cast(7, role), table.cast(7, role));
        }
        assert_ne!(table.cast(7, "worker"), table.cast(8, "worker"));
        assert!(table.cast(7, "missing_role").is_none());
    }

    #[test]
    fn role_table_round_trips_json_and_ron_and_respects_hand_policy() {
        let table = sample_role_table();
        let json = serde_json::to_string(&table).expect("serialize JSON RoleTable");
        let loaded_json: RoleTable =
            serde_json::from_str(&json).expect("deserialize JSON RoleTable");
        assert_eq!(table, loaded_json);

        let ron = ron::to_string(&table).expect("serialize RON RoleTable");
        let loaded_ron: RoleTable = ron::from_str(&ron).expect("deserialize RON RoleTable");
        assert_eq!(table, loaded_ron);

        let eng = loaded_ron.cast(42, "engineer").expect("engineer");
        let tech = loaded_ron.cast(42, "technician").expect("technician");
        assert_eq!(eng.wardrobe.hands, HandStyle::None);
        assert_eq!(tech.wardrobe.hands, HandStyle::WorkGloves);
        assert_eq!(tech.wardrobe.trim_color, [0.46, 0.105, 0.012]);
        assert_eq!(eng.wardrobe.cloak, CloakStyle::None);
    }

    #[test]
    fn how_dark_and_how_grey_hair_goes_is_the_roles_own() {
        let table = sample_role_table();
        let worker = table.get("worker").expect("worker").clone();
        let old = |greying: [f32; 2]| RoleProfile {
            age_range: [70.0, 78.0],
            greying,
            ..worker.clone()
        };
        for seed in 0..40 {
            let grey = old([1.0, 1.0]).cast(seed).spec.appearance.hair_color;
            let off = (0..3).map(|i| (grey[i] - [0.42, 0.41, 0.40][i]).abs());
            assert!(
                off.fold(0.0, f32::max) < 1e-5,
                "greyest at the most: {grey:?}"
            );
            let hair = old([0.0, 0.0]).cast(seed).spec.appearance.hair_color;
            assert!(HAIR.contains(&hair), "no grey at all: {hair:?}");
            // With the threshold under every skin, everybody's hair is one of the darkest two.
            let dark = RoleProfile {
                age_range: [20.0, 30.0],
                dark_hair_melanin: 0.0,
                ..worker.clone()
            };
            let hair = dark.cast(seed).spec.appearance.hair_color;
            assert!(HAIR[..2].contains(&hair), "{hair:?}");
        }
    }

    #[test]
    fn people_stay_inside_physical_bounds_and_vary_across_seeds() {
        let table = sample_role_table();
        let mut heights = Vec::new();
        let mut dyes = std::collections::BTreeSet::new();
        for seed in 0..80 {
            let person = table.cast(seed, "worker").expect("worker");
            let body = person.spec.phenotype;
            assert!((1.50..=1.96).contains(&body.height_m));
            assert!((20.0..=62.0).contains(&body.age));
            assert!(body.sex.abs() >= 0.6);
            let total: f32 = body.ancestry.iter().sum();
            assert!((total - 1.0).abs() < 1e-3);
            assert!((0.85..=1.5).contains(&person.gait.walk_speed));
            heights.push(body.height_m);
            dyes.insert(format!("{:?}", person.wardrobe.primary_dye));
        }
        let (low, high) = heights
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), h| (lo.min(*h), hi.max(*h)));
        assert!(high - low > 0.12, "heights span only {}", high - low);
        assert!(
            dyes.len() >= 6,
            "only {} dyes in eighty workers",
            dyes.len()
        );
    }
}
