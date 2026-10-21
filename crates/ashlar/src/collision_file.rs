//! The collision of a baked building, alone, as a small file of its own.
//!
//! Physics, on a server as on a client, needs a building's level-zero convex
//! proxies and nothing else, but the `.ashlar` file carries a recipe, every
//! level's structure and a mesh table beside them, and reading it means
//! parsing and revalidating all of that. A [`CollisionFile`] is what
//! [`BakedBuilding::colliders`](crate::MeshedBuilding::colliders) answers for
//! level zero, already posed per instance, written as plain little-endian
//! arrays: identifying bytes, a version, a count, then each proxy as its
//! instance id, its element id and its hull points. Points keep their `f64`
//! width, so what is read back is bit for bit what the `.ashlar` reads to.
//!
//! The file sits beside its building and is named by [`path_for`].
use glam::DVec3;

use crate::{BakedBuilding, ConvexSolid, InstanceCollider};

/// The twelve bytes every collision file starts with, shaped as the baked
/// building's identifier is.
pub const IDENTIFIER: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'C', b'O', b'L', b'L', 0x0D, 0x0A, 0x1A, 0x0A,
];

/// The format version this crate writes and the only one it reads.
pub const VERSION: u32 = 1;

/// Why a collision file could not be made or read.
#[derive(Debug, thiserror::Error)]
pub enum CollisionFileError {
    /// The baked building has no level zero to take proxies from.
    #[error("the baked building has no levels")]
    NoLevels,
    /// The bytes do not start with [`IDENTIFIER`].
    #[error("not a collision file")]
    Identifier,
    /// A version this crate does not read.
    #[error("collision file version {0}; this crate reads version {VERSION}")]
    Version(u32),
    /// A length points past the end of the file, or an id is not UTF-8.
    #[error("collision file is damaged at {0}")]
    Damaged(&'static str),
}

/// A building's level-zero collision proxies, posed in building space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CollisionFile {
    /// The proxies, in the order [`MeshedBuilding::colliders`](crate::MeshedBuilding::colliders)
    /// gives them.
    pub colliders: Vec<InstanceCollider>,
}

/// The collision file that belongs to a baked building's path: `.ashlar`
/// becomes `.collision`, and a path without that extension gains it.
#[must_use]
pub fn path_for(building: &str) -> String {
    let stem = building.strip_suffix(".ashlar").unwrap_or(building);
    format!("{stem}.collision")
}

impl CollisionFile {
    /// The collision of a baked building's level zero.
    ///
    /// # Errors
    ///
    /// [`CollisionFileError::NoLevels`] when the building has none.
    pub fn from_baked(baked: &BakedBuilding) -> Result<Self, CollisionFileError> {
        let level = baked.level(0).ok_or(CollisionFileError::NoLevels)?;
        Ok(Self {
            colliders: level.colliders(),
        })
    }

    /// The file's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let points: usize = self.colliders.iter().map(|c| c.solid.vertices.len()).sum();
        let mut bytes = Vec::with_capacity(20 + self.colliders.len() * 16 + points * 24);
        bytes.extend_from_slice(&IDENTIFIER);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        put_len(&mut bytes, self.colliders.len());
        for collider in &self.colliders {
            put_text(&mut bytes, &collider.instance);
            put_text(&mut bytes, &collider.element);
            put_len(&mut bytes, collider.solid.vertices.len());
            for point in &collider.solid.vertices {
                for axis in point.to_array() {
                    bytes.extend_from_slice(&axis.to_le_bytes());
                }
            }
        }
        bytes
    }

    /// Read a file [`write`](Self::write) produced.
    ///
    /// # Errors
    ///
    /// The identifier, the version, or a length the bytes cannot account for.
    pub fn read(bytes: &[u8]) -> Result<Self, CollisionFileError> {
        let mut cursor = Cursor { bytes, at: 0 };
        if cursor.take(IDENTIFIER.len(), "identifier")? != IDENTIFIER {
            return Err(CollisionFileError::Identifier);
        }
        let version = cursor.u32("version")?;
        if version != VERSION {
            return Err(CollisionFileError::Version(version));
        }
        let count = cursor.u32("count")? as usize;
        // Each proxy is at least three lengths, so a count past that is a lie
        // and must not size an allocation.
        if count > cursor.rest() / 12 {
            return Err(CollisionFileError::Damaged("count"));
        }
        let mut colliders = Vec::with_capacity(count);
        for _ in 0..count {
            let instance = cursor.text("instance")?;
            let element = cursor.text("element")?;
            let n = cursor.u32("point count")? as usize;
            if n > cursor.rest() / 24 {
                return Err(CollisionFileError::Damaged("point count"));
            }
            let mut vertices = Vec::with_capacity(n);
            for _ in 0..n {
                vertices.push(DVec3::new(
                    cursor.f64("point")?,
                    cursor.f64("point")?,
                    cursor.f64("point")?,
                ));
            }
            colliders.push(InstanceCollider {
                instance,
                element,
                solid: ConvexSolid { vertices },
            });
        }
        Ok(Self { colliders })
    }

    /// The bare solids, which is all physics asks.
    #[must_use]
    pub fn into_solids(self) -> Vec<ConvexSolid> {
        self.colliders.into_iter().map(|c| c.solid).collect()
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a building has far fewer than 2^32 proxies, points or id bytes"
)]
fn put_len(bytes: &mut Vec<u8>, len: usize) {
    bytes.extend_from_slice(&(len as u32).to_le_bytes());
}

fn put_text(bytes: &mut Vec<u8>, text: &str) {
    put_len(bytes, text.len());
    bytes.extend_from_slice(text.as_bytes());
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], CollisionFileError> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len())
            .ok_or(CollisionFileError::Damaged(what))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self, what: &'static str) -> Result<u32, CollisionFileError> {
        let raw = self.take(4, what)?;
        Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }

    fn f64(&mut self, what: &'static str) -> Result<f64, CollisionFileError> {
        let raw = self.take(8, what)?;
        let mut eight = [0; 8];
        eight.copy_from_slice(raw);
        Ok(f64::from_le_bytes(eight))
    }

    fn text(&mut self, what: &'static str) -> Result<String, CollisionFileError> {
        let n = self.u32(what)? as usize;
        let raw = self.take(n, what)?;
        String::from_utf8(raw.to_vec()).map_err(|_| CollisionFileError::Damaged(what))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> CollisionFile {
        CollisionFile {
            colliders: vec![
                InstanceCollider {
                    instance: "wall-a".into(),
                    element: "body".into(),
                    solid: ConvexSolid::from_bounds(
                        DVec3::new(-1.5, 0.0, 0.25),
                        DVec3::new(2.0, 3.0, 0.75),
                    ),
                },
                InstanceCollider {
                    instance: "roof".into(),
                    element: "slab".into(),
                    solid: ConvexSolid {
                        vertices: vec![DVec3::new(0.1, 1.0 / 3.0, -7.0e-9); 4],
                    },
                },
            ],
        }
    }

    #[test]
    fn a_file_reads_back_as_written() {
        let file = sample();
        assert_eq!(CollisionFile::read(&file.write()).expect("reads"), file);
        let empty = CollisionFile::default();
        assert_eq!(CollisionFile::read(&empty.write()).expect("reads"), empty);
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let bytes = sample().write();
        for cut in [0, 5, 14, 30, bytes.len() - 1] {
            assert!(CollisionFile::read(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let mut wrong = bytes.clone();
        wrong[0] = 0;
        assert!(matches!(
            CollisionFile::read(&wrong),
            Err(CollisionFileError::Identifier)
        ));
        let mut future = bytes.clone();
        future[12] = 9;
        assert!(matches!(
            CollisionFile::read(&future),
            Err(CollisionFileError::Version(9))
        ));
        let mut huge = bytes;
        huge[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(CollisionFile::read(&huge).is_err());
    }

    #[test]
    fn the_path_follows_the_building() {
        assert_eq!(
            path_for("settlements/a/b.ashlar"),
            "settlements/a/b.collision"
        );
        assert_eq!(path_for("odd"), "odd.collision");
    }
}
