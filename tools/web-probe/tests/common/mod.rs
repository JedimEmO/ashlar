//! The cooked settlement the walks and the room fixtures read, shared by the crate's tests.
#![allow(dead_code, reason = "each test file uses part of it")]
#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    reason = "a loader over cooked files, where a failure is the test failing, in renderer \
              coordinates"
)]

use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use ashlar::{CookedBuilding, Pose, world::WorldManifest};
use ashlar_content::Content;
use bevy::math::{Affine3A, Vec3};
use integration_content::CookOptions;

pub fn target() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
}

/// The asset root of a cooked settlement: the one `slice-stats` cooked under
/// `target/budgets/slice/assets` when its manifest names `marker`, so it is the
/// settlement as it is now, and otherwise one cooked under `target/<own>`.
pub fn cooked_root(marker: &str, own: &str) -> PathBuf {
    let shared = target().join("budgets/slice/assets");
    let manifest = Path::new(integration_content::WORLD_DIR).join("manifest.world.ron");
    let current =
        std::fs::read_to_string(shared.join(&manifest)).is_ok_and(|text| text.contains(marker));
    if current {
        return shared;
    }
    let own = target().join(own);
    let content = Content::new(&own)
        .threads(NonZeroUsize::new(3))
        .cache(Some(target().join("budgets/slice-cache")));
    integration_content::cook(
        &content,
        &CookOptions {
            outputs: &[],
            impostors: false,
        },
    )
    .unwrap();
    own
}

/// The cooked settlement: its manifest and every file it names, read once.
pub struct Settlement {
    pub manifest: WorldManifest,
    pub files: BTreeMap<String, CookedBuilding>,
}

/// The settlement with its houses and their yards, cooked under
/// `target/web-probe/slice-walk/assets` when the shared cook is older.
pub fn settlement() -> &'static Settlement {
    static COOKED: OnceLock<Settlement> = OnceLock::new();
    COOKED.get_or_init(|| {
        let root = cooked_root("house-baker-yard", "web-probe/slice-walk/assets");
        let manifest = Path::new(integration_content::WORLD_DIR).join("manifest.world.ron");
        read_world(&root, &manifest)
    })
}

/// The manifest at `manifest` under `root` and every file it names, its
/// structures' loose things among them, each read once.
fn read_world(root: &Path, manifest: &Path) -> Settlement {
    let text = std::fs::read_to_string(root.join(manifest)).unwrap();
    let manifest = ashlar_world::parse_manifest_ron(&text).unwrap();
    let mut files = BTreeMap::new();
    for chunk in &manifest.chunks {
        let paths = std::iter::once(&chunk.terrain_asset).chain(
            chunk
                .structures
                .iter()
                .chain(&chunk.props)
                .map(|p| &p.asset),
        );
        for path in paths {
            files.entry(path.clone()).or_insert_with(|| {
                CookedBuilding::read(&std::fs::read(root.join(path)).unwrap()).unwrap()
            });
        }
    }
    let things: Vec<String> = files
        .values()
        .flat_map(|cooked| cooked.things.iter().map(|thing| thing.asset.clone()))
        .collect();
    for path in things {
        files.entry(path.clone()).or_insert_with(|| {
            CookedBuilding::read(&std::fs::read(root.join(&path)).unwrap()).unwrap()
        });
    }
    Settlement { manifest, files }
}

/// The cooked station: its manifest and every file it names, read once.
///
/// The station is cooked afresh under `target/web-probe/station-walk/assets`
/// on every run, with no maps and through the cache `slice-stats` shares, so
/// a run after a change to a section cooks only that section. A station
/// cooked earlier by someone else could be any wave's.
pub fn station() -> &'static Settlement {
    static COOKED: OnceLock<Settlement> = OnceLock::new();
    COOKED.get_or_init(|| {
        let root = target().join("web-probe/station-walk/assets");
        let content = Content::new(&root)
            .threads(NonZeroUsize::new(3))
            .cache(Some(target().join("budgets/slice-cache")));
        integration_content::station::cook(&content, &[], NonZeroUsize::new(3).unwrap()).unwrap();
        let manifest =
            Path::new(integration_content::station::WORLD_DIR).join(ashlar_content::WORLD_FILE);
        read_world(&root, &manifest)
    })
}

/// The cooked metropolis: its manifest and every file it names, read once.
///
/// Cooked afresh under `target/web-probe/metropolis-walk/assets` on every
/// run, with no maps and through the cache `slice-stats` shares, as the
/// station is.
pub fn metropolis() -> &'static Settlement {
    static COOKED: OnceLock<Settlement> = OnceLock::new();
    COOKED.get_or_init(|| {
        let root = target().join("web-probe/metropolis-walk/assets");
        let content = Content::new(&root)
            .threads(NonZeroUsize::new(3))
            .cache(Some(target().join("budgets/slice-cache")));
        integration_content::metropolis::cook(&content, &[], NonZeroUsize::new(3).unwrap())
            .unwrap();
        let manifest =
            Path::new(integration_content::metropolis::WORLD_DIR).join(ashlar_content::WORLD_FILE);
        read_world(&root, &manifest)
    })
}

pub fn affine(pose: &Pose, scale: f64) -> Affine3A {
    Affine3A::from_scale_rotation_translation(
        Vec3::splat(scale as f32),
        pose.rotation.as_quat(),
        pose.translation.as_vec3(),
    )
}

/// The file stem of a structure's asset path: `timber-cottage`.
pub fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".ashlar").unwrap_or(name)
}
