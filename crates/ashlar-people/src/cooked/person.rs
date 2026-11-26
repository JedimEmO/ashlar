//! A person's recipe: which body, which head, and what they wear.

use serde::{Deserialize, Serialize};

use super::{CookedError, read};

/// The first four bytes of a person's recipe.
pub const PERSON_MAGIC: [u8; 4] = *b"APRS";
/// The version of the layout. A file of another version is refused.
///
/// Up to version 3 a `.person` held the whole person, body and clothes baked together,
/// and in version 4 it named no head.
pub const PERSON_VERSION: u32 = 5;
/// The extension a person's recipe is written under.
pub const PERSON_EXTENSION: &str = "person";

/// A person: a body, their head on it, and the garments they wear over it.
///
/// Each is named by its file, relative to the directory the recipe is in. Nothing in it
/// says how closely the files were cooked, so one recipe serves every detail a content
/// step writes, each in a directory of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonRecipe {
    /// The body's file, such as `road-guard.body`.
    pub body: String,
    /// The head's file, such as `night-guard.head`, cut for that body.
    pub head: String,
    /// The garments' files, in the order they are put on.
    pub garments: Vec<String>,
}

impl PersonRecipe {
    /// Checks that every file named is a file beside the recipe or under its directory.
    ///
    /// # Errors
    ///
    /// [`CookedError::Name`] naming the first that is not.
    pub fn check(&self) -> Result<(), CookedError> {
        for name in [&self.body, &self.head].into_iter().chain(&self.garments) {
            let leaves = name.is_empty()
                || name.starts_with('/')
                || name.contains(['\\', '#', ':'])
                || name.split('/').any(|step| step.is_empty() || step == "..");
            if leaves {
                return Err(CookedError::Name(name.clone()));
            }
        }
        Ok(())
    }

    /// Reads a recipe from the bytes of its file.
    ///
    /// # Errors
    ///
    /// A [`CookedError`] when the bytes are not a recipe of this version, or when it names
    /// a file that is not beside it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CookedError> {
        let recipe: Self = read(bytes, PERSON_MAGIC, PERSON_VERSION, "person")?;
        recipe.check()?;
        Ok(recipe)
    }

    /// Writes the recipe as the bytes of its file.
    ///
    /// # Errors
    ///
    /// [`CookedError::Encode`] when the recipe does not encode or compress.
    #[cfg(feature = "encode")]
    pub fn to_bytes(&self) -> Result<Vec<u8>, CookedError> {
        super::write(self, PERSON_MAGIC, PERSON_VERSION)
    }
}
