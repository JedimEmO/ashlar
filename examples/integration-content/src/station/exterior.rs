//! What the viewports see outside the station: the truss, the solar wings,
//! the radiators, the dish and the docked shuttle.

use anyhow::Result;
use ashlar::Building;

/// The exterior, or `None` while it is not built.
///
/// # Errors
///
/// None yet.
pub fn build() -> Result<Option<Building>> {
    Ok(None)
}
