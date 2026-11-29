//! A person's recipe (`.person`): UTF-8 RON naming which body, head and garments
//! assemble one character.

use serde::{Deserialize, Serialize};

use super::{CookedError, container::validate_relative_path};

/// The extension a person's recipe is written under.
pub const PERSON_EXTENSION: &str = "person";
/// The version of the recipe's layout, written into every `.person` as `version`. A file
/// of another version is refused.
pub const PERSON_VERSION: u32 = 8;

/// A person: a body, their head on it, and the garments they wear over it.
///
/// Written as UTF-8 RON that can be read and diffed, like `.materials.ron` and
/// `.world.ron`, with [`PERSON_VERSION`] first. Each path is relative to the directory
/// the `.person` file is in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonRecipe {
    /// The body's file, such as `road-guard.body`.
    pub body: String,
    /// The head's file, such as `night-guard.head`, cut for that body. `None` for a
    /// character cooked whole, whose head is part of its body.
    pub head: Option<String>,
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
        for name in std::iter::once(&self.body)
            .chain(&self.head)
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
    /// [`CookedError::Version`] if the file names another version than
    /// [`PERSON_VERSION`], [`CookedError::Decode`] if the bytes are not UTF-8 RON for a
    /// recipe, or [`CookedError::Name`] if any referenced path leaves its directory.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let decode = |why: String| CookedError::Decode {
            what: "person",
            why,
        };
        let text = std::str::from_utf8(bytes).map_err(|err| decode(err.to_string()))?;
        // The version is read on its own first, so a file of another layout is refused by
        // its version and not by whichever field it lacks.
        let Versioned { version } = ron::from_str(text).map_err(|err| decode(err.to_string()))?;
        if version != PERSON_VERSION {
            return Err(CookedError::Version {
                what: "person",
                found: version,
                expected: PERSON_VERSION,
            });
        }
        let file: PersonFile = ron::from_str(text).map_err(|err| decode(err.to_string()))?;
        let recipe = Self {
            body: file.body,
            head: file.head,
            garments: file.garments,
        };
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
        let file = PersonFile {
            version: PERSON_VERSION,
            body: self.body.clone(),
            head: self.head.clone(),
            garments: self.garments.clone(),
        };
        let text = ron::ser::to_string_pretty(&file, pretty)
            .map_err(|err| CookedError::Encode(err.to_string()))?;
        Ok(text.into_bytes())
    }
}

/// A recipe as it is written: the version, then the recipe's fields.
#[derive(Serialize, Deserialize)]
struct PersonFile {
    version: u32,
    body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<String>,
    #[serde(default)]
    garments: Vec<String>,
}

/// Only the version of a recipe, read before the rest of it.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe() -> PersonRecipe {
        PersonRecipe {
            body: "watch.body".into(),
            head: Some("night-watch.head".into()),
            garments: vec!["watch.legs.garment".into()],
        }
    }

    #[test]
    fn a_recipe_names_its_version() {
        let bytes = recipe().to_bytes().expect("it encodes");
        let text = std::str::from_utf8(&bytes).expect("UTF-8");
        assert!(
            text.contains(&format!("version: {PERSON_VERSION}")),
            "{text}"
        );
        assert_eq!(
            PersonRecipe::from_bytes(&bytes).expect("it decodes"),
            recipe()
        );
        // A character cooked whole names no head.
        let whole = PersonRecipe {
            head: None,
            ..recipe()
        };
        let bytes = whole.to_bytes().expect("it encodes");
        assert!(!std::str::from_utf8(&bytes).expect("UTF-8").contains("head"));
        assert_eq!(PersonRecipe::from_bytes(&bytes).expect("it decodes"), whole);
    }

    #[test]
    fn a_recipe_of_another_version_or_none_is_refused() {
        let text = String::from_utf8(recipe().to_bytes().expect("it encodes")).expect("UTF-8");
        let older = text.replace(
            &format!("version: {PERSON_VERSION}"),
            &format!("version: {}", PERSON_VERSION - 1),
        );
        assert!(matches!(
            PersonRecipe::from_bytes(older.as_bytes()),
            Err(CookedError::Version {
                what: "person",
                found,
                expected: PERSON_VERSION,
            }) if found == PERSON_VERSION - 1
        ));
        let unversioned = r#"(body: "watch.body", head: "night-watch.head", garments: [])"#;
        assert!(matches!(
            PersonRecipe::from_bytes(unversioned.as_bytes()),
            Err(CookedError::Decode { what: "person", .. })
        ));
    }
}
