//! Species: the anatomy, colours and parts a kind of person has, as data a game owns.
//!
//! A species keeps the canonical body's topology and skeleton, so garments, heads, hair
//! and clips fit every species alike. What it changes is where the controls rest and how
//! far they go, the skin's pigment, the colours of eyes and hair, and parts the human body
//! has no shape for, such as tusks.
//!
//! The library knows one species, [`Species::human`], which changes nothing. A game brings
//! its own in a [`SpeciesTable`], read from RON or JSON like its role tables.

use std::{borrow::Cow, collections::BTreeMap};

use serde::{Deserialize, Serialize};

use crate::{BeardStyle, CharacterSpec, SkinPigment};

/// Where one control of a species rests and how far it may go.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlRange {
    /// The value a person of the species has who is otherwise the standard human.
    pub neutral: f32,
    /// The least value the species allows.
    pub min: f32,
    /// The greatest value the species allows.
    pub max: f32,
}

impl ControlRange {
    /// `value` inside the range.
    #[must_use]
    pub fn clamp(&self, value: f32) -> f32 {
        let (low, high) = if self.min <= self.max {
            (self.min, self.max)
        } else {
            (self.max, self.min)
        };
        if value.is_finite() {
            value.clamp(low, high)
        } else {
            self.neutral.clamp(low, high)
        }
    }
}

/// A box of linear RGB colours between two corners.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColourRange {
    /// One corner of the box.
    pub low: [f32; 3],
    /// The opposite corner.
    pub high: [f32; 3],
}

impl ColourRange {
    /// The colour in the box nearest `rgb`, channel by channel.
    #[must_use]
    pub fn clamp(&self, rgb: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|i| {
            let (a, b) = (self.low[i], self.high[i]);
            let value = if rgb[i].is_finite() {
                rgb[i]
            } else {
                f32::midpoint(a, b)
            };
            value.clamp(a.min(b), a.max(b))
        })
    }

    /// The colour halfway between the corners.
    #[must_use]
    pub fn middle(&self) -> [f32; 3] {
        [0, 1, 2].map(|i| f32::midpoint(self.low[i], self.high[i]))
    }
}

/// The skin pigment a species has: its hues, and how much of the skin it colours.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PigmentRange {
    /// The hues the pigment may have.
    pub color: ColourRange,
    /// How much of the skin's colour is the pigment's.
    pub share: ControlRange,
}

/// A part a species grows that the human body has no shape for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SpeciesPart {
    /// Two tusks from the lower jaw, out between the lips and up in front of the upper lip.
    Tusks(Tusks),
}

/// Tusks from the lower jaw. Sizes are for a person 1.75 m tall and scale with height.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tusks {
    /// The pack's landmarks the tusks grow from, left then right. The canonical pack puts
    /// `canine_lower_l` and `canine_lower_r` on the tips of the lower canines.
    #[serde(default = "default_tusk_roots")]
    pub roots: [String; 2],
    /// How far a tusk rises above the root, in metres.
    pub length_m: f32,
    /// A tusk's radius at the lips, in metres.
    pub radius_m: f32,
    /// How far the tip leans out from the midline, in metres.
    #[serde(default)]
    pub spread_m: f32,
    /// How far the tip leans forward, in metres.
    #[serde(default)]
    pub lean_m: f32,
    /// Linear RGB colour of the ivory.
    pub color: [f32; 3],
}

fn default_tusk_roots() -> [String; 2] {
    ["canine_lower_l".to_owned(), "canine_lower_r".to_owned()]
}

const fn yes() -> bool {
    true
}

/// A kind of person: the anatomy, colours and parts the species gives everyone of it.
///
/// Controls are named as [`CharacterSpec::control`] names them: the library's own
/// ([`crate::LIBRARY_CONTROLS`], such as `face.brow_ridge` or `phenotype.height_m`) and the
/// sliders the pack declares (such as `ears.pointed` in the canonical pack).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Species {
    /// The key a game names the species by, such as `"orc"`.
    pub key: String,
    /// The name shown to a person choosing one.
    #[serde(default)]
    pub label: String,
    /// The controls the species sets, by name. A control the species does not name keeps
    /// the range the library or the pack gives it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub controls: BTreeMap<String, ControlRange>,
    /// The skin's pigment. `None` is human skin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pigment: Option<PigmentRange>,
    /// The colours eyes may have. `None` allows any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_color: Option<ColourRange>,
    /// The colours hair may have. `None` allows any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hair_color: Option<ColourRange>,
    /// Whether people of the species grow beards.
    #[serde(default = "yes")]
    pub beards: bool,
    /// Parts the species grows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<SpeciesPart>,
}

impl Species {
    /// The library's human: it names no control, colour or part, so a person of it is
    /// made exactly as one with no species.
    #[must_use]
    pub fn human() -> Self {
        Self {
            key: "human".to_owned(),
            label: "Human".to_owned(),
            controls: BTreeMap::new(),
            pigment: None,
            eye_color: None,
            hair_color: None,
            beards: true,
            parts: Vec::new(),
        }
    }

    /// The range the species gives the control `name`, if it names it.
    #[must_use]
    pub fn range(&self, name: &str) -> Option<ControlRange> {
        self.controls.get(name).copied()
    }

    /// The names of the controls this species sets that are neither the library's nor in
    /// `pack_sliders`. A name here is most likely misspelt, and changes nothing.
    #[must_use]
    pub fn unknown_controls<'a>(&'a self, pack_sliders: &[&str]) -> Vec<&'a str> {
        self.controls
            .keys()
            .map(String::as_str)
            .filter(|name| !CharacterSpec::is_library_control(name) && !pack_sliders.contains(name))
            .collect()
    }

    /// Makes `spec`, drawn as a human, a person of this species: every control the species
    /// names moves by as far as its neutral is from the standard human's
    /// ([`CharacterSpec::default`], or 0 for a pack slider), and is then held inside the
    /// species' range. A spec that was already of another species leaves it first
    /// ([`CharacterSpec::leave_species`]).
    pub fn adopt(&self, spec: &mut CharacterSpec) {
        spec.leave_species();
        let standard = CharacterSpec::default();
        for (name, range) in &self.controls {
            let human = standard.control(name).unwrap_or(0.0);
            let own = spec.control(name).unwrap_or(human);
            spec.set_control(name, range.neutral + (own - human));
        }
        spec.species = Some(self.clone());
        hold_to_species(spec, self);
    }
}

impl CharacterSpec {
    /// The spec as its species makes it: every control the species names held inside its
    /// range, a pack slider the spec leaves unset at the species' neutral, the skin's
    /// pigment, eye and hair colours inside the species' ranges, and no beard on a species
    /// that grows none. A spec with no species comes back as it is.
    ///
    /// Taking it twice gives what taking it once does.
    #[must_use]
    pub fn shaped(&self) -> Cow<'_, Self> {
        let Some(species) = &self.species else {
            return Cow::Borrowed(self);
        };
        let mut shaped = self.clone();
        hold_to_species(&mut shaped, species);
        Cow::Owned(shaped)
    }

    /// Makes the spec a human again: the reverse of [`Species::adopt`], each control the
    /// species names moved back by as far as its neutral is from the standard human's, and
    /// the pigment taken off. A value the species' range held in is not given back.
    pub fn leave_species(&mut self) {
        let Some(species) = self.species.take() else {
            return;
        };
        let standard = Self::default();
        for (name, range) in &species.controls {
            let human = standard.control(name);
            let own = self.control(name).unwrap_or(range.neutral);
            let back = own - range.neutral;
            match human {
                Some(human) => self.set_control(name, human + back),
                None if back.abs() < 1e-6 => {
                    self.sliders.remove(name);
                }
                None => self.set_control(name, back),
            }
        }
        self.appearance.pigment = None;
    }
}

/// Holds `spec` inside what `species` allows.
fn hold_to_species(spec: &mut CharacterSpec, species: &Species) {
    for (name, range) in &species.controls {
        let value = spec.control(name).unwrap_or(range.neutral);
        spec.set_control(name, range.clamp(value));
    }
    if let Some(pigment) = &species.pigment {
        let own = spec.appearance.pigment.unwrap_or(SkinPigment {
            color: pigment.color.middle(),
            share: pigment.share.neutral,
        });
        spec.appearance.pigment = Some(SkinPigment {
            color: pigment.color.clamp(own.color),
            share: pigment.share.clamp(own.share).clamp(0.0, 1.0),
        });
    }
    if let Some(range) = &species.eye_color {
        spec.appearance.eye_color = range.clamp(spec.appearance.eye_color);
    }
    if let Some(range) = &species.hair_color {
        spec.appearance.hair_color = range.clamp(spec.appearance.hair_color);
    }
    if !species.beards {
        spec.appearance.beard = BeardStyle::CleanShaven;
    }
}

/// The species a game has, by key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpeciesTable {
    /// Every species, in the order a game lists them.
    pub species: Vec<Species>,
}

impl SpeciesTable {
    /// A table of the library's human alone.
    #[must_use]
    pub fn human_only() -> Self {
        Self {
            species: vec![Species::human()],
        }
    }

    /// The species of key `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Species> {
        self.species.iter().find(|species| species.key == key)
    }

    /// Adds `species`, in place of one with the same key.
    pub fn insert(&mut self, species: Species) {
        match self.species.iter_mut().find(|own| own.key == species.key) {
            Some(own) => *own = species,
            None => self.species.push(species),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orc() -> Species {
        let mut controls = BTreeMap::new();
        controls.insert(
            "face.brow_ridge".to_owned(),
            ControlRange {
                neutral: 0.8,
                min: 0.4,
                max: 1.3,
            },
        );
        controls.insert(
            "phenotype.height_m".to_owned(),
            ControlRange {
                neutral: 1.9,
                min: 1.75,
                max: 2.1,
            },
        );
        controls.insert(
            "ears.pointed".to_owned(),
            ControlRange {
                neutral: 0.5,
                min: 0.2,
                max: 0.9,
            },
        );
        Species {
            key: "orc".into(),
            label: "Orc".into(),
            controls,
            pigment: Some(PigmentRange {
                color: ColourRange {
                    low: [0.2, 0.4, 0.1],
                    high: [0.3, 0.5, 0.2],
                },
                share: ControlRange {
                    neutral: 0.8,
                    min: 0.6,
                    max: 0.9,
                },
            }),
            eye_color: None,
            hair_color: Some(ColourRange {
                low: [0.01, 0.01, 0.01],
                high: [0.1, 0.08, 0.06],
            }),
            beards: false,
            parts: Vec::new(),
        }
    }

    #[test]
    fn shaping_twice_is_shaping_once() {
        let mut spec = CharacterSpec::random(5);
        spec.species = Some(orc());
        let once = spec.shaped().into_owned();
        let twice = once.shaped().into_owned();
        assert_eq!(once, twice);
        assert_eq!(once.sliders.get("ears.pointed"), Some(&0.5));
        assert!(once.phenotype.height_m >= 1.75);
        assert!(once.appearance.pigment.is_some());
        assert_eq!(once.appearance.beard, BeardStyle::CleanShaven);
    }

    #[test]
    fn a_spec_with_no_species_or_the_human_is_not_changed() {
        let spec = CharacterSpec::random(9);
        assert!(matches!(spec.shaped(), Cow::Borrowed(_)));
        let mut human = spec.clone();
        human.species = Some(Species::human());
        let shaped = human.shaped();
        assert_eq!(shaped.phenotype, spec.phenotype);
        assert_eq!(shaped.face, spec.face);
        assert_eq!(shaped.appearance, spec.appearance);
        assert_eq!(shaped.sliders, spec.sliders);
    }

    #[test]
    fn adopting_moves_a_human_to_the_species_neutral_and_leaving_moves_back() {
        let mut spec = CharacterSpec::default();
        let human = spec.clone();
        orc().adopt(&mut spec);
        assert!((spec.face.brow_ridge - 0.8).abs() < 1e-6);
        assert!((spec.phenotype.height_m - 1.9).abs() < 1e-6);
        assert_eq!(spec.sliders.get("ears.pointed"), Some(&0.5));
        spec.leave_species();
        assert!((spec.face.brow_ridge - human.face.brow_ridge).abs() < 1e-6);
        assert!((spec.phenotype.height_m - human.phenotype.height_m).abs() < 1e-6);
        assert!(spec.sliders.is_empty());
        assert_eq!(spec.appearance.pigment, None);
        assert_eq!(spec.species, None);
    }

    #[test]
    fn a_table_reads_back_from_ron() {
        let mut table = SpeciesTable::human_only();
        table.insert(orc());
        let text = ron::to_string(&table).expect("write");
        let back: SpeciesTable = ron::from_str(&text).expect("read");
        assert_eq!(back, table);
        assert_eq!(back.get("orc").map(|s| s.label.as_str()), Some("Orc"));
        assert_eq!(orc().unknown_controls(&[]), vec!["ears.pointed"]);
    }
}
