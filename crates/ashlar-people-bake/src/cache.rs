//! Content-addressed BLAKE3 cooking cache, atomic temp-file publish, and 16 MiB cook
//! thread runner (matching `ashlar-content`'s durability and cache semantics).

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::COOK_REVISION;

/// Stack size for background cooking threads (16 MiB, matching `ashlar-content`).
pub const COOK_STACK_BYTES: usize = 16 << 20;

/// Execute `f` on a dedicated thread with a [`COOK_STACK_BYTES`] (16 MiB) stack so deep
/// subdivision, cloth fitting, and material evaluation never overflow a 2 MiB default stack.
///
/// # Panics
///
/// Propagates any panic raised by `f` or OS thread creation failure.
pub fn run_on_cook_thread<T: Send + 'static>(
    name: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> T {
    let handle = std::thread::Builder::new()
        .name(name.to_owned())
        .stack_size(COOK_STACK_BYTES)
        .spawn(f)
        .expect("spawn cook thread");
    match handle.join() {
        Ok(value) => value,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// Write `bytes` to `path` atomically (temp file in the same directory + rename), skipping
/// the write completely if `path` already holds byte-identical contents so file watchers are
/// never disturbed on warm runs.
///
/// Returns `Ok(true)` if the file was written, `Ok(false)` if it was already up to date.
///
/// # Errors
///
/// Returns any underlying filesystem I/O error.
pub fn write_atomic_if_changed(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    if let Ok(existing) = fs::read(path)
        && existing == bytes
    {
        return Ok(false);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.flush()?;
    temp.persist(path).map_err(|err| err.error)?;
    Ok(true)
}

/// Content-addressed BLAKE3 key for one cooking unit.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CookCacheKey(String);

impl CookCacheKey {
    /// Hash `kind`, [`COOK_REVISION`], crate version, and each length-prefixed input slice.
    #[must_use]
    pub fn of(kind: &str, parts: &[&[u8]]) -> Self {
        let mut hasher = blake3::Hasher::new();
        for part in [
            kind.as_bytes(),
            &COOK_REVISION.to_le_bytes(),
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

    /// Hex digest string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Serialize, Deserialize)]
struct CacheManifest {
    files: Vec<String>,
}

/// Two-level hex-sharded BLAKE3 disk cache with atomic staging-directory publish.
#[derive(Clone, Debug)]
pub struct CookCache {
    directory: PathBuf,
}

impl CookCache {
    /// Open or create a cache rooted at `directory`.
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    fn entry_dir(&self, key: &CookCacheKey) -> PathBuf {
        self.directory.join(&key.0[..2]).join(&key.0)
    }

    /// Retrieve cached `(relative_path, bytes)` entries for `key`, or `None` on miss or
    /// unreadable/corrupt entry.
    #[must_use]
    pub fn get(&self, key: &CookCacheKey) -> Option<Vec<(String, Vec<u8>)>> {
        let dir = self.entry_dir(key);
        let manifest: CacheManifest =
            ron::from_str(&fs::read_to_string(dir.join("entry.ron")).ok()?).ok()?;
        let mut out = Vec::with_capacity(manifest.files.len());
        for rel in manifest.files {
            let bytes = fs::read(dir.join("files").join(&rel)).ok()?;
            out.push((rel, bytes));
        }
        Some(out)
    }

    /// Atomically publish `(relative_path, bytes)` under `key`.
    ///
    /// # Errors
    ///
    /// Returns any filesystem I/O error.
    pub fn store(&self, key: &CookCacheKey, files: &[(String, Vec<u8>)]) -> io::Result<()> {
        let target = self.entry_dir(key);
        let parent = target.parent().unwrap_or(&self.directory);
        fs::create_dir_all(parent)?;
        let manifest = CacheManifest {
            files: files.iter().map(|(rel, _)| rel.clone()).collect(),
        };
        let manifest_text = ron::to_string(&manifest)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;
        let staging = tempfile::TempDir::new_in(parent)?;
        for (rel, bytes) in files {
            let dst = staging.path().join("files").join(rel);
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p)?;
            }
            fs::write(dst, bytes)?;
        }
        fs::write(staging.path().join("entry.ron"), manifest_text.as_bytes())?;
        let staged = staging.keep();
        if fs::rename(&staged, &target).is_err() {
            // Concurrent writer already published identical bytes.
            let _ = fs::remove_dir_all(&staged);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_round_trips_and_atomic_write_skips_unchanged() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = CookCache::new(dir.path().join("cache"));
        let key = CookCacheKey::of("body", &[b"spec-bytes", b"pack-hash"]);
        assert!(cache.get(&key).is_none());

        let payload = vec![
            ("guard.body".to_owned(), vec![1, 2, 3, 4]),
            ("maps/a.ktx2".to_owned(), vec![9, 8, 7]),
        ];
        cache.store(&key, &payload).expect("store");
        assert_eq!(cache.get(&key), Some(payload));

        let out_file = dir.path().join("out/test.bin");
        assert!(write_atomic_if_changed(&out_file, b"hello").expect("write"));
        assert!(!write_atomic_if_changed(&out_file, b"hello").expect("unchanged"));
        assert!(write_atomic_if_changed(&out_file, b"world").expect("changed"));
        assert_eq!(fs::read(&out_file).expect("read"), b"world");
    }
}
