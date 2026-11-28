//! A person's recipe (`.person`): pure UTF-8 RON naming which body, head, optional shared
//! motion bank, and garments assemble one character.

use serde::{Deserialize, Serialize};

use super::{CookedError, container::validate_relative_path};

/// The extension a person's recipe is written under.
pub const PERSON_EXTENSION: &str = "person";
/// Logical schema version of the RON `.person` recipe.
pub const PERSON_VERSION: u32 = 6;

/// A person: a body, their head on it, an optional shared motion bank, and the garments
/// they wear over it.
///
/// Serialized as plain, human-readable, diffable UTF-8 RON (matching `.materials.ron` and
/// `.world.ron` across Ashlar). Each path is relative to the directory containing the
/// `.person` file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonRecipe {
    /// The body's file, such as `road-guard.body`.
    pub body: String,
    /// The head's file, such as `night-guard.head`, cut for that body.
    pub head: String,
    /// Optional shared `.motion` bank beside the recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_bank: Option<String>,
    /// The garments' files, in the order they are put on.
    #[serde(default)]
    pub garments: Vec<String>,
}

impl PersonRecipe {
    /// Checks that every file named is a safe relative path beside or beneath the recipe
    /// directory (rejecting empty, leading `/`, `\`, `#`, `:`, `.`, and `..`).
    ///
    /// # Errors
    ///
    /// [`CookedError::Name`] naming the first invalid path.
    pub fn check(&self) -> Result<(), CookedError> {
        for name in [&self.body, &self.head]
            .into_iter()
            .chain(self.motion_bank.iter())
            .chain(&self.garments)
        {
            validate_relative_path(name)?;
        }
        Ok(())
    }

    /// Reads a `.person` RON recipe from UTF-8 bytes.
    ///
    /// # Errors
    ///
    /// [`CookedError::Decode`] if the bytes are not valid UTF-8 RON for [`PersonRecipe`],
    /// or [`CookedError::Name`] if any referenced path leaves its directory.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let text = std::str::from_utf8(bytes).map_err(|err| CookedError::Decode {
            what: "person",
            why: err.to_string(),
        })?;
        let recipe: Self = ron::from_str(text).map_err(|err| CookedError::Decode {
            what: "person",
            why: err.to_string(),
        })?;
        recipe.check()?;
        Ok(recipe)
    }

    /// Serializes the recipe as human-readable UTF-8 RON bytes.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] if serialization fails.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        let pretty = ron::ser::PrettyConfig::default()
            .indentor(" ")
            .compact_arrays(true);
        let text = ron::ser::to_string_pretty(self, pretty)
            .map_err(|err| CookedError::Encode(err.to_string()))?;
        Ok(text.into_bytes())
    }
}
