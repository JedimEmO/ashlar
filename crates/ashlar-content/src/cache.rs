//! The content step's cache: what a bake or a meshing wrote, by what went in.
//!
//! A content step is re-run whenever anything changes, and most of what it
//! writes did not. Each unit of work is keyed by a hash of everything that
//! decides its output: the cache format, this crate's version, and the unit's
//! own inputs serialised. A hit replays the files the unit wrote before; a miss
//! does the work and records it. The key never includes a time or a path on
//! disk, so two machines with the same inputs share entries, and a stale entry
//! is never wrong, only unused.
use std::path::{Path, PathBuf};

use ashlar::{MaterialLibrary, prop::ImpostorRef};
use serde::{Deserialize, Serialize};

use crate::ContentError;

/// Bumped whenever the same inputs would write different bytes: a change to
/// how a set is grouped, named or encoded that the crate version would not
/// catch during development. At 12 since the cooked file went to version 4 for
/// room outlines, so no cached version 3 file is replayed to a reader that
/// refuses it.
pub(crate) const FORMAT: u32 = 12;

/// What one building bake/cook wrote: its triangle counts alongside its
/// `.ashlar` and `.collision` payloads.
#[derive(Serialize, Deserialize)]
pub(crate) struct BuildingEntry {
    pub(crate) triangles: Vec<usize>,
}

/// A cache key: the hex of a BLAKE3 hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Key(String);

impl Key {
    /// Hash `parts` under the cache format and this crate's version. Each part
    /// is length-prefixed, so no two different part lists hash alike.
    pub(crate) fn of(kind: &str, parts: &[&[u8]]) -> Self {
        let mut hasher = blake3::Hasher::new();
        for part in [
            kind.as_bytes(),
            &FORMAT.to_le_bytes(),
            env!("CARGO_PKG_VERSION").as_bytes(),
        ]
        .into_iter()
        .chain(parts.iter().copied())
        {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part);
        }
        Self(hasher.finalize().to_hex().to_string())
    }
}

/// What one group of material definitions wrote: the files, by path under the
/// root, and the definitions naming them.
#[derive(Serialize, Deserialize)]
pub(crate) struct MaterialEntry {
    pub(crate) files: Vec<String>,
    pub(crate) library: MaterialLibrary,
}

/// What one impostor bake wrote: the two maps, by path under the root, and
/// the reference naming them.
#[derive(Serialize, Deserialize)]
pub(crate) struct ImpostorEntry {
    pub(crate) files: Vec<String>,
    pub(crate) impostor: ImpostorRef,
}

/// The cache directory.
#[derive(Clone, Debug)]
pub(crate) struct Cache {
    directory: PathBuf,
}

impl Cache {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    fn entry(&self, key: &Key) -> PathBuf {
        // Two levels, so no one directory holds every entry.
        self.directory.join(&key.0[..2]).join(&key.0)
    }

    /// A material group's files and definitions, if this key was seen.
    /// An entry that does not read is a miss, never an error: the work is
    /// simply done again.
    pub(crate) fn materials(&self, key: &Key) -> Option<(MaterialEntry, Vec<Vec<u8>>)> {
        let entry = self.entry(key);
        let manifest: MaterialEntry =
            ron::from_str(&std::fs::read_to_string(entry.join("entry.ron")).ok()?).ok()?;
        let data = manifest
            .files
            .iter()
            .map(|path| std::fs::read(entry.join("files").join(path)).ok())
            .collect::<Option<Vec<_>>>()?;
        Some((manifest, data))
    }

    /// Record what a material group wrote.
    pub(crate) fn store_materials(
        &self,
        key: &Key,
        library: &MaterialLibrary,
        files: &[(String, Vec<u8>)],
    ) -> Result<(), ContentError> {
        let manifest = MaterialEntry {
            files: files.iter().map(|(path, _)| path.clone()).collect(),
            library: library.clone(),
        };
        let text = ron::to_string(&manifest).map_err(|error| ContentError::Serialize {
            what: "a cache entry".to_owned(),
            message: error.to_string(),
        })?;
        self.publish(key, |staging| {
            for (path, data) in files {
                let target = staging.join("files").join(path);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(target, data)?;
            }
            std::fs::write(staging.join("entry.ron"), text.as_bytes())
        })
    }

    /// An impostor's two maps and the reference naming them, if this key was
    /// seen.
    pub(crate) fn impostor(&self, key: &Key) -> Option<(ImpostorEntry, Vec<Vec<u8>>)> {
        let entry = self.entry(key);
        let manifest: ImpostorEntry =
            ron::from_str(&std::fs::read_to_string(entry.join("entry.ron")).ok()?).ok()?;
        let data = manifest
            .files
            .iter()
            .map(|path| std::fs::read(entry.join("files").join(path)).ok())
            .collect::<Option<Vec<_>>>()?;
        Some((manifest, data))
    }

    /// Record what an impostor bake wrote.
    pub(crate) fn store_impostor(
        &self,
        key: &Key,
        impostor: &ImpostorRef,
        files: &[(String, Vec<u8>)],
    ) -> Result<(), ContentError> {
        let manifest = ImpostorEntry {
            files: files.iter().map(|(path, _)| path.clone()).collect(),
            impostor: impostor.clone(),
        };
        let text = ron::to_string(&manifest).map_err(|error| ContentError::Serialize {
            what: "a cache entry".to_owned(),
            message: error.to_string(),
        })?;
        self.publish(key, |staging| {
            for (path, data) in files {
                let target = staging.join("files").join(path);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(target, data)?;
            }
            std::fs::write(staging.join("entry.ron"), text.as_bytes())
        })
    }

    /// A building's written `.ashlar` bytes, `.collision` bytes and triangle
    /// counts, if this key was seen.
    pub(crate) fn building(&self, key: &Key) -> Option<(Vec<u8>, Vec<u8>, Vec<usize>)> {
        let entry = self.entry(key);
        let manifest: BuildingEntry =
            ron::from_str(&std::fs::read_to_string(entry.join("entry.ron")).ok()?).ok()?;
        let data = std::fs::read(entry.join("building.ashlar")).ok()?;
        let collision = std::fs::read(entry.join("building.collision")).ok()?;
        Some((data, collision, manifest.triangles))
    }

    /// Record a building's written `.ashlar` bytes, `.collision` bytes and
    /// triangle counts.
    pub(crate) fn store_building(
        &self,
        key: &Key,
        data: &[u8],
        collision: &[u8],
        triangles: &[usize],
    ) -> Result<(), ContentError> {
        let manifest = BuildingEntry {
            triangles: triangles.to_vec(),
        };
        let text = ron::to_string(&manifest).map_err(|error| ContentError::Serialize {
            what: "a cache entry".to_owned(),
            message: error.to_string(),
        })?;
        self.publish(key, |staging| {
            std::fs::write(staging.join("building.ashlar"), data)?;
            std::fs::write(staging.join("building.collision"), collision)?;
            std::fs::write(staging.join("entry.ron"), text.as_bytes())
        })
    }

    /// Fill a staging directory and rename it into place, so an entry is
    /// whole or absent; a concurrent writer of the same key loses the rename
    /// and its identical entry is dropped.
    fn publish(
        &self,
        key: &Key,
        fill: impl FnOnce(&Path) -> std::io::Result<()>,
    ) -> Result<(), ContentError> {
        let target = self.entry(key);
        let io = |source| ContentError::Io {
            path: target.clone(),
            source,
        };
        let parent = target.parent().unwrap_or(&self.directory);
        std::fs::create_dir_all(parent).map_err(io)?;
        let staging = tempfile::TempDir::new_in(parent).map_err(io)?;
        fill(staging.path()).map_err(io)?;
        let staged = staging.keep();
        if std::fs::rename(&staged, &target).is_err() {
            // Someone else published this key first; theirs is the same bytes.
            std::fs::remove_dir_all(&staged).map_err(io)?;
        }
        Ok(())
    }
}
