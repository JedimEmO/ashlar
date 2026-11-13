//! Serializable multi-chunk world manifest shared by authoring (`ashlar-world`),
//! offline cooking (`ashlar-content`), and distance-streamed runtime playback
//! (`ashlar-bevy`).
//!
//! Keeping the manifest schema in `ashlar` lets a shipped game link only
//! `ashlar` + default-feature `ashlar-bevy` without pulling procedural terrain
//! or botanical generators into the runtime binary.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::{Pose, ValidationError, name, require};

/// Schema version of [`WorldManifest`].
pub const WORLD_MANIFEST_VERSION: u32 = 1;

/// Canonical two-part extension matched by `ashlar-bevy`'s world manifest asset loader.
pub const WORLD_MANIFEST_EXTENSION: &str = "world.ron";

/// Minimum hysteresis ratio (`unload / load`) enforced when streaming chunks so
/// camera movement along a threshold never thrashes chunk entities.
pub const MIN_STREAM_HYSTERESIS: f32 = 1.12;

/// One structure or prop instance placed inside a [`ChunkManifest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlacedWorldAsset {
    /// Deterministic instance identifier unique within its owning chunk.
    pub id: String,
    /// Logical key before cooking, or asset-root-relative `.ashlar` path after cooking.
    pub asset: String,
    /// World-space translation in metres (right-handed, Y-up).
    pub translation: [f64; 3],
    /// World-space unit quaternion `[x, y, z, w]`.
    pub rotation: [f64; 4],
    /// Uniform scale factor (`1.0` for architectural buildings).
    pub scale: f64,
}

impl PlacedWorldAsset {
    /// Construct a placement from a world-space [`Pose`] and uniform `scale`.
    #[must_use]
    pub fn from_pose(
        id: impl Into<String>,
        asset: impl Into<String>,
        pose: Pose,
        scale: f64,
    ) -> Self {
        let q = pose.rotation.normalize();
        Self {
            id: id.into(),
            asset: asset.into(),
            translation: pose.translation.to_array(),
            rotation: [q.x, q.y, q.z, q.w],
            scale,
        }
    }

    /// Reconstruct the world-space [`Pose`] of this placement.
    pub fn pose(&self) -> Pose {
        Pose {
            translation: DVec3::from_array(self.translation),
            rotation: DQuat::from_xyzw(
                self.rotation[0],
                self.rotation[1],
                self.rotation[2],
                self.rotation[3],
            )
            .normalize(),
        }
    }

    fn validate(&self, context: &str) -> Result<(), ValidationError> {
        let item_path = format!("{context}({})", self.id);
        name(&self.id, &format!("{context}.id"))?;
        name(&self.asset, &format!("{item_path}.asset"))?;
        require(
            self.translation.iter().all(|v| v.is_finite()),
            &format!("{item_path}.translation"),
            "must be finite",
        )?;
        let q = DQuat::from_xyzw(
            self.rotation[0],
            self.rotation[1],
            self.rotation[2],
            self.rotation[3],
        );
        require(
            self.rotation.iter().all(|v| v.is_finite()) && q.length_squared() > 0.25,
            &format!("{item_path}.rotation"),
            "must be a non-zero finite quaternion",
        )?;
        require(
            self.scale.is_finite() && self.scale > 0.0,
            &format!("{item_path}.scale"),
            "must be finite and positive",
        )?;
        Ok(())
    }
}

/// One streamed chunk entry inside a [`WorldManifest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChunkManifest {
    /// Integer chunk grid coordinates `[cx, cz]`.
    pub coords: [i32; 2],
    /// World-space XZ centre `[x, z]` in metres (`[cx * chunk_size, cz * chunk_size]`).
    pub center_xz: [f64; 2],
    /// Asset-root-relative `.ashlar` terrain prop path (or logical chunk key before cooking).
    pub terrain_asset: String,
    /// World-space translation of the terrain chunk origin (`[center_xz[0], 0.0, center_xz[1]]`).
    pub terrain_translation: [f64; 3],
    /// Architectural buildings whose primary anchor lies inside this chunk.
    pub structures: Vec<PlacedWorldAsset>,
    /// Scattered or hero botanical/geological props belonging to this chunk.
    pub props: Vec<PlacedWorldAsset>,
}

impl ChunkManifest {
    fn validate(&self) -> Result<(), ValidationError> {
        let label = format!("chunk[{}, {}]", self.coords[0], self.coords[1]);
        name(&self.terrain_asset, &format!("{label}.terrain_asset"))?;
        require(
            self.center_xz.iter().all(|v| v.is_finite())
                && self.terrain_translation.iter().all(|v| v.is_finite()),
            &label,
            "coordinates must be finite",
        )?;
        for s in &self.structures {
            s.validate(&format!("{label}.structure"))?;
        }
        for p in &self.props {
            p.validate(&format!("{label}.prop"))?;
        }
        Ok(())
    }
}

/// Complete manifest for a stitched multi-chunk world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldManifest {
    /// Schema version (`WORLD_MANIFEST_VERSION`).
    pub version: u32,
    /// World identifier (for example `"showcase:river-kingdom"`).
    pub id: String,
    /// Edge length in metres of every square terrain chunk (`> 0.0`).
    pub chunk_size: f64,
    /// Horizontal distance in metres from the streaming origin to the nearest point
    /// of a chunk's square within which the chunk loads. Measuring to the square
    /// rather than the centre keeps a chunk wider than this distance loaded while
    /// the origin stands on it.
    pub stream_load_distance: f32,
    /// Horizontal distance in metres, measured the same way, beyond which a loaded
    /// chunk unloads (`>= stream_load_distance`).
    pub stream_unload_distance: f32,
    /// Ordered list of chunks comprising the world.
    pub chunks: Vec<ChunkManifest>,
}

impl WorldManifest {
    /// Validate schema version, world parameters, unique chunk coordinates, and placements.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError`] on invalid schema version, non-positive sizes or distances,
    /// duplicate chunk coordinates, or malformed placement transforms.
    pub fn validate(&self) -> Result<(), ValidationError> {
        require(
            self.version == WORLD_MANIFEST_VERSION,
            "world.version",
            &format!(
                "unsupported world manifest version {} (expected {})",
                self.version, WORLD_MANIFEST_VERSION
            ),
        )?;
        name(&self.id, "world.id")?;
        require(
            self.chunk_size.is_finite() && self.chunk_size > 0.0,
            "world.chunk_size",
            "must be finite and positive",
        )?;
        require(
            self.stream_load_distance.is_finite() && self.stream_load_distance > 0.0,
            "world.stream_load_distance",
            "must be finite and positive",
        )?;
        require(
            self.stream_unload_distance.is_finite()
                && self.stream_unload_distance >= self.stream_load_distance,
            "world.stream_unload_distance",
            "must be finite and >= stream_load_distance",
        )?;
        let mut seen = std::collections::BTreeSet::new();
        for chunk in &self.chunks {
            require(
                seen.insert(chunk.coords),
                &format!("world({}).chunks", self.id),
                &format!(
                    "duplicate chunk coordinates [{}, {}]",
                    chunk.coords[0], chunk.coords[1]
                ),
            )?;
            chunk.validate()?;
        }
        Ok(())
    }

    /// Look up a chunk manifest by its `[cx, cz]` coordinates.
    #[must_use]
    pub fn chunk(&self, coords: [i32; 2]) -> Option<&ChunkManifest> {
        self.chunks.iter().find(|c| c.coords == coords)
    }

    /// Effective `(load_distance, unload_distance)` pair with guaranteed hysteresis.
    #[must_use]
    pub fn effective_distances(
        &self,
        load_override: Option<f32>,
        unload_override: Option<f32>,
    ) -> (f32, f32) {
        let load = load_override.unwrap_or(self.stream_load_distance).max(1.0);
        let min_unload = load * MIN_STREAM_HYSTERESIS;
        let unload = unload_override
            .unwrap_or(self.stream_unload_distance)
            .max(min_unload);
        (load, unload)
    }
}
