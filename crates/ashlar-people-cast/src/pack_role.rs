//! Roles cast on a pack by the names it declares.
//!
//! A [`RoleProfile`](crate::RoleProfile) describes the library's own people: their
//! faces, their hair and a wardrobe cut for them. A character a game brings has none of
//! those. Its pack says what can be changed about it by name, its sliders, its shapes,
//! its dyes and the parts it wears, and a [`PackRole`] draws each of them from a seed.

use std::{collections::BTreeMap, fmt};

use ashlar_people::{BodyPack, CharacterSpec};
use ashlar_people_anim::Gait;
use serde::{Deserialize, Serialize};

use crate::{Dice, RoleId, build_gait, lerp_range, mix};

/// The values a slider of the pack is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SliderDraw {
    /// The least and the most.
    pub range: [f32; 2],
    /// Whether draws favour the middle of the range.
    #[serde(default)]
    pub centred: bool,
}

/// The colours a dye of the pack is drawn from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DyeDraw {
    /// One of `colours`, linear. `blend` is how far toward another of them a draw may be
    /// taken, from 0 to 1: at 0 a person has one of the colours as written, and at 1
    /// anything between two of them.
    Of {
        /// The colours to draw from.
        colours: Vec<[f32; 3]>,
        /// How far toward a second colour a draw may be taken.
        #[serde(default)]
        blend: f32,
    },
    /// The colour drawn for another dye of the role: brows as the hair.
    As(String),
}

/// How far shapes of the pack are held where a face rests: a share of an expression that
/// a person keeps, so two faces of one model differ. One draw is given to every shape
/// named, so a pair, a left brow and a right, moves together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeDraw {
    /// The shapes, by their names in the pack.
    pub shapes: Vec<String>,
    /// The least and the most they are held at. Below nought a shape is held the other
    /// way.
    pub range: [f32; 2],
    /// Whether draws favour the middle of the range.
    #[serde(default)]
    pub centred: bool,
}

/// What is worn in a slot of the pack.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WearDraw {
    /// The parts a draw picks from, by their names in the pack.
    pub parts: Vec<String>,
    /// The chance that nothing is worn in the slot, from 0 to 1.
    #[serde(default)]
    pub bare: f32,
}

/// One role cast on a pack: what its people's builds, faces, colours and clothes are
/// drawn from.
///
/// Every draw is fixed by the seed, the role's key and the name of what is drawn, so
/// adding a slider, a shape, a dye or a slot to a role changes nothing else of anybody
/// already cast.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackRole {
    /// Stable role identifier.
    pub id: RoleId,
    /// The sliders drawn, by name. A slider not named rests.
    #[serde(default)]
    pub sliders: BTreeMap<String, SliderDraw>,
    /// The shapes held where a face rests. A shape not named is not held.
    #[serde(default)]
    pub shapes: Vec<ShapeDraw>,
    /// The colours drawn, by the name of a dye or of a material. One not named is as
    /// the pack made it.
    #[serde(default)]
    pub dyes: BTreeMap<String, DyeDraw>,
    /// What is worn, by slot. A slot not named wears the first part the pack declares
    /// for it.
    #[serde(default)]
    pub wears: BTreeMap<String, WearDraw>,
    /// Extra gait stoop bias (e.g. field labour).
    #[serde(default)]
    pub stoop_bias: f32,
}

/// One person cast from a [`PackRole`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackPerson {
    /// Stable string role identifier.
    pub role: RoleId,
    /// Their build, their resting face and their colours: the pack's sliders, the shapes
    /// held and the dyes.
    pub spec: CharacterSpec,
    /// The parts they wear, by name, what lies on the skin first.
    pub wears: Vec<String>,
    /// How they move.
    pub gait: Gait,
}

/// A role that names something its pack does not have, or draws from nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CastError(pub String);

impl fmt::Display for CastError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CastError {}

/// Collection of [`PackRole`]s for one pack, serializable as RON or JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PackRoleTable {
    /// Roles keyed by their stable [`RoleId`].
    pub roles: BTreeMap<RoleId, PackRole>,
}

impl PackRoleTable {
    /// Insert or replace a [`PackRole`] in this table.
    pub fn insert(&mut self, role: PackRole) {
        self.roles.insert(role.id.clone(), role);
    }

    /// Look up a role by string key.
    #[must_use]
    pub fn get(&self, role: &str) -> Option<&PackRole> {
        self.roles.get(&RoleId(role.to_owned()))
    }

    /// Deterministically cast one person of `role` on `pack` from `seed`.
    ///
    /// # Errors
    ///
    /// [`CastError`] for a role the table lacks, and as [`PackRole::cast`].
    pub fn cast(&self, seed: u64, role: &str, pack: &BodyPack) -> Result<PackPerson, CastError> {
        let Some(found) = self.get(role) else {
            let known: Vec<&str> = self.roles.keys().map(RoleId::as_str).collect();
            return Err(CastError(format!(
                "`{role}` is no role of the table, whose roles are: {}",
                listed(&known)
            )));
        };
        found.cast(seed, pack)
    }
}

fn listed(names: &[&str]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}

impl PackRole {
    /// Checks the role against `pack`: every slider, dye, slot and part it names is the
    /// pack's, and every draw has something to draw from.
    ///
    /// # Errors
    ///
    /// [`CastError`] naming what is wrong and what the pack has in its place.
    pub fn check(&self, pack: &BodyPack) -> Result<(), CastError> {
        self.check_sliders(pack)?;
        self.check_shapes(pack)?;
        self.check_dyes(pack)?;
        self.check_wears(pack)
    }

    /// The sliders drawn are the pack's, each from a range.
    fn check_sliders(&self, pack: &BodyPack) -> Result<(), CastError> {
        let role = self.id.as_str();
        for (name, draw) in &self.sliders {
            if !pack.sliders.iter().any(|slider| slider.name == *name) {
                let known: Vec<&str> = pack.sliders.iter().map(|s| s.name.as_str()).collect();
                return Err(CastError(format!(
                    "the role `{role}` draws the slider `{name}`, which the pack `{}` does not \
                     have. Its sliders are: {}",
                    pack.name,
                    listed(&known)
                )));
            }
            let [least, most] = draw.range;
            if !least.is_finite() || !most.is_finite() || least > most {
                return Err(CastError(format!(
                    "the role `{role}` draws the slider `{name}` from {least} to {most}, which \
                     is no range"
                )));
            }
        }
        Ok(())
    }

    /// The shapes held are the pack's, each in one draw and from a range.
    fn check_shapes(&self, pack: &BodyPack) -> Result<(), CastError> {
        let role = self.id.as_str();
        let mut held: Vec<&str> = Vec::new();
        for draw in &self.shapes {
            let [least, most] = draw.range;
            if !least.is_finite() || !most.is_finite() || least > most {
                return Err(CastError(format!(
                    "the role `{role}` holds the shapes {:?} from {least} to {most}, which is \
                     no range",
                    draw.shapes
                )));
            }
            if draw.shapes.is_empty() {
                return Err(CastError(format!(
                    "the role `{role}` has a draw from {least} to {most} that holds no shape"
                )));
            }
            for name in &draw.shapes {
                if !pack.morphs.iter().any(|morph| morph.name == *name) {
                    let known: Vec<&str> = pack.morphs.iter().map(|m| m.name.as_str()).collect();
                    return Err(CastError(format!(
                        "the role `{role}` holds the shape `{name}`, which the pack `{}` does \
                         not have. Its shapes are: {}",
                        pack.name,
                        listed(&known)
                    )));
                }
                if held.contains(&name.as_str()) {
                    return Err(CastError(format!(
                        "the role `{role}` holds the shape `{name}` in two draws"
                    )));
                }
                held.push(name);
            }
        }
        Ok(())
    }

    /// The colours drawn are for dyes or materials of the pack, and each is a colour.
    fn check_dyes(&self, pack: &BodyPack) -> Result<(), CastError> {
        let role = self.id.as_str();
        for (name, draw) in &self.dyes {
            let colours = match draw {
                DyeDraw::Of { colours, .. } => {
                    if colours.is_empty() {
                        return Err(CastError(format!(
                            "the role `{role}` draws the dye `{name}` from no colours"
                        )));
                    }
                    colours.clone()
                }
                DyeDraw::As(other) => {
                    if !matches!(self.dyes.get(other), Some(DyeDraw::Of { .. })) {
                        return Err(CastError(format!(
                            "the role `{role}` has the dye `{name}` as `{other}`, which is no \
                             dye the role draws from colours"
                        )));
                    }
                    Vec::new()
                }
            };
            // The name is the pack's, and every colour is one.
            for colour in colours.into_iter().chain([[0.0; 3]]) {
                pack.check_dyes(&BTreeMap::from([(name.clone(), colour)]))
                    .map_err(|error| CastError(format!("the role `{role}`: {error}")))?;
            }
        }
        Ok(())
    }

    /// The slots dressed and the parts worn in them are the pack's.
    fn check_wears(&self, pack: &BodyPack) -> Result<(), CastError> {
        let role = self.id.as_str();
        for (slot, draw) in &self.wears {
            if !pack.parts.iter().any(|part| part.slot == *slot) {
                let mut known: Vec<&str> = Vec::new();
                for part in &pack.parts {
                    if !known.contains(&part.slot.as_str()) {
                        known.push(&part.slot);
                    }
                }
                return Err(CastError(format!(
                    "the role `{role}` dresses the slot `{slot}`, which no part of the pack \
                     `{}` is worn in. Its slots are: {}",
                    pack.name,
                    listed(&known)
                )));
            }
            for name in &draw.parts {
                match pack.part(name) {
                    Some(part) if part.slot == *slot => {}
                    Some(part) => {
                        return Err(CastError(format!(
                            "the role `{role}` wears `{name}` in the slot `{slot}`, and the \
                             pack `{}` has it in `{}`",
                            pack.name, part.slot
                        )));
                    }
                    None => {
                        let known: Vec<&str> = pack
                            .parts
                            .iter()
                            .filter(|part| part.slot == *slot)
                            .map(|part| part.name.as_str())
                            .collect();
                        return Err(CastError(format!(
                            "the role `{role}` wears `{name}`, which is no part of the pack \
                             `{}`. Its parts for `{slot}` are: {}",
                            pack.name,
                            listed(&known)
                        )));
                    }
                }
            }
            if draw.parts.is_empty() && draw.bare < 1.0 {
                return Err(CastError(format!(
                    "the role `{role}` dresses the slot `{slot}` from no parts. Give it parts, \
                     or `bare: 1.0` for a slot nobody wears anything in"
                )));
            }
        }
        Ok(())
    }

    /// Deterministically cast one [`PackPerson`] on `pack` from `seed`.
    ///
    /// # Errors
    ///
    /// As [`Self::check`].
    pub fn cast(&self, seed: u64, pack: &BodyPack) -> Result<PackPerson, CastError> {
        self.check(pack)?;
        let dice = |what: &str, name: &str| {
            Dice::from_key(seed, &format!("{}/{what}/{name}", self.id.as_str()))
        };
        let mut spec = CharacterSpec {
            seed,
            ..CharacterSpec::default()
        };
        for (name, draw) in &self.sliders {
            let mut dice = dice("slider", name);
            let t = if draw.centred {
                0.5 + 0.5 * dice.spread()
            } else {
                dice.unit()
            };
            spec.sliders.insert(name.clone(), lerp_range(draw.range, t));
        }
        for draw in &self.shapes {
            let mut dice = dice("shape", &draw.shapes.join("+"));
            let t = if draw.centred {
                0.5 + 0.5 * dice.spread()
            } else {
                dice.unit()
            };
            let held = lerp_range(draw.range, t);
            for name in &draw.shapes {
                spec.sculpt_overrides.insert(name.clone(), held);
            }
        }
        for (name, draw) in &self.dyes {
            if let DyeDraw::Of { colours, blend } = draw {
                let mut dice = dice("dye", name);
                let first = colours[dice.pick(colours.len())];
                let second = colours[dice.pick(colours.len())];
                let toward = blend.clamp(0.0, 1.0) * dice.unit();
                spec.dyes.insert(name.clone(), mix(first, second, toward));
            }
        }
        for (name, draw) in &self.dyes {
            if let DyeDraw::As(other) = draw
                && let Some(colour) = spec.dyes.get(other).copied()
            {
                spec.dyes.insert(name.clone(), colour);
            }
        }

        // What is worn: the role's draw for a slot it names, and the pack's first part
        // for any other, in the order the pack declares its parts.
        let mut slots: Vec<&str> = Vec::new();
        let mut wears: Vec<(u8, String)> = Vec::new();
        for part in &pack.parts {
            if slots.contains(&part.slot.as_str()) {
                continue;
            }
            slots.push(&part.slot);
            let Some(draw) = self.wears.get(&part.slot) else {
                wears.push((part.layer, part.name.clone()));
                continue;
            };
            let mut dice = dice("wear", &part.slot);
            let bare = dice.unit() < draw.bare;
            let picked = dice.pick(draw.parts.len());
            if bare || draw.parts.is_empty() {
                continue;
            }
            let name = &draw.parts[picked];
            let layer = pack.part(name).map_or(0, |part| part.layer);
            wears.push((layer, name.clone()));
        }
        wears.sort_by_key(|(layer, _)| *layer);

        let gait = build_gait(&spec, self.stoop_bias, seed, &mut dice("gait", ""));
        Ok(PackPerson {
            role: self.id.clone(),
            spec,
            wears: wears.into_iter().map(|(_, name)| name).collect(),
            gait,
        })
    }
}
