//! The galley's kit: counter, dispenser, oven and cold store.

use ashlar::{MaterialDefinition, Part, ValidationError};

/// This module's parts.
///
/// # Errors
///
/// None yet.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(Vec::new())
}

/// This module's material definitions.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    Vec::new()
}
