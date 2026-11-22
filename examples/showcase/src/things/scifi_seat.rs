//! `scifi:seat`: a fixed console seat on a pedestal and a mess bench seat,
//! padded, with a `top` socket on the seat. Not built yet; the role `seat`
//! names it so the rules can already ask for one.

use std::sync::Arc;

use ashlar_things::Family;

/// The seat families: none yet.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    Vec::new()
}
