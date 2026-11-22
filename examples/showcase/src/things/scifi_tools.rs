//! `scifi:tool`: a spanner, a driver, a meter and a cutter, each with a hook.
//! Not built yet; the role `tool` names it so the rules can already ask for
//! one.

use std::sync::Arc;

use ashlar_things::Family;

/// The tool families: none yet.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    Vec::new()
}
