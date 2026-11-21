//! Fixture files and a spawn wait, shared by the crate's tests.
#![allow(dead_code, reason = "each test file uses part of it")]
#![allow(
    clippy::unwrap_used,
    reason = "a fixture that fails is the test failing"
)]

use std::path::Path;

use ashlar_bevy::baked::{AshlarFailed, AshlarSpawned};
use bevy::prelude::*;

/// Write `bytes` to `key` under `root`, making its directories.
pub fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Run frames until every root is spawned or failed.
pub fn settle(app: &mut App, roots: &[Entity]) {
    for _ in 0..3000 {
        app.update();
        if roots.iter().all(|root| {
            let entity = app.world().entity(*root);
            entity.contains::<AshlarSpawned>() || entity.contains::<AshlarFailed>()
        }) {
            return;
        }
    }
    panic!("the buildings never finished spawning");
}
