//! Serializable multi-chunk world manifest shared by authoring (`ashlar-world`),
//! offline cooking (`ashlar-content`), and distance-streamed runtime playback
//! (`ashlar-bevy`).
//!
//! Keeping the manifest schema in `ashlar` lets a shipped game link only
//! `ashlar` + default-feature `ashlar-bevy` without pulling procedural terrain
//! or botanical generators into the runtime binary.

use std::collections::BTreeMap;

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
    /// How wet the thing is kept by what it stands in, `0.0..=1.0`: a rock
    /// in a waterfall's spray. A renderer darkens and glosses it by this.
    /// Zero, which is dry, is not written.
    #[serde(default, skip_serializing_if = "is_dry")]
    pub wet: f64,
    /// What its colour is multiplied by, linear RGB: no two rocks of a
    /// cliff are one grey. A renderer may keep it coarsely. All ones,
    /// which changes nothing, is not written.
    #[serde(default = "plain_tint", skip_serializing_if = "is_plain")]
    pub tint: [f64; 3],
    /// How much more worn and grimed it is than its material says,
    /// `-0.4..=1.0`. Zero is not written.
    #[serde(default, skip_serializing_if = "is_unworn")]
    pub wear: f64,
    /// The room it stands in, as `structure/room`: a structure placed in the
    /// same chunk, by its [`Self::id`], and a room of its file. A renderer
    /// draws it while that room is in sight and hides it with the room: a
    /// garden's ground and trees under a dome a portal looks into. `None`, out
    /// of doors, is not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
}

const fn plain_tint() -> [f64; 3] {
    [1.0; 3]
}

fn is_plain(tint: &[f64; 3]) -> bool {
    tint.iter().all(|channel| (channel - 1.0).abs() < 1e-9)
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
fn is_unworn(wear: &f64) -> bool {
    wear.abs() < 1e-9
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
fn is_dry(wet: &f64) -> bool {
    *wet <= 0.0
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
            wet: 0.0,
            tint: [1.0; 3],
            wear: 0.0,
            room: None,
        }
    }

    /// Stand it in `room` of the structure `structure`; see [`Self::room`].
    /// The structure's id is read back as far as the first `/`, so it holds
    /// none; the room's may. [`WorldManifest::validate`] refuses a prop whose
    /// structure is not one of its chunk's, or is one whose id holds a `/`.
    #[must_use]
    pub fn in_room(mut self, structure: &str, room: &str) -> Self {
        self.room = Some(format!("{structure}/{room}"));
        self
    }

    /// The structure and the room of [`Self::room`], or `None`.
    #[must_use]
    pub fn room_of(&self) -> Option<(&str, &str)> {
        self.room.as_deref()?.split_once('/')
    }

    /// Keep it wet by `wet`, `0.0..=1.0`; see [`Self::wet`].
    #[must_use]
    pub fn with_wet(mut self, wet: f64) -> Self {
        self.wet = wet.clamp(0.0, 1.0);
        self
    }

    /// Multiply its colour by `tint` and wear it by `wear`; see
    /// [`Self::tint`] and [`Self::wear`].
    #[must_use]
    pub fn with_look(mut self, tint: [f64; 3], wear: f64) -> Self {
        self.tint = tint.map(|channel| channel.clamp(0.0, 2.0));
        self.wear = wear.clamp(-0.4, 1.0);
        self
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
        require(
            self.wet.is_finite()
                && self.wear.is_finite()
                && self.tint.iter().all(|channel| channel.is_finite()),
            &format!("{item_path}.look"),
            "wet, tint and wear must be finite",
        )?;
        require(
            self.room.is_none()
                || self
                    .room_of()
                    .is_some_and(|(structure, room)| !structure.is_empty() && !room.is_empty()),
            &format!("{item_path}.room"),
            "must be a structure's id and a room's, as `structure/room`",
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
    /// Asset-root-relative `.scatter` path of the chunk's density-driven scatter
    /// (or a logical key before cooking), read with [`crate::scatter::ScatterFile::decode`].
    /// `None` for a world without strata, and then the field is not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter_asset: Option<String>,
    /// Asset-root-relative `.ashwater` path of the chunk's water field (or a
    /// logical key before cooking), read with
    /// [`crate::water::WaterField::decode`]. `None` for a chunk no river or
    /// lake crosses, and then the field is not written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_asset: Option<String>,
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
            let Some((structure, _)) = p.room_of() else {
                continue;
            };
            let path = format!("{label}.prop({}).room", p.id);
            // `structure/room` is read at the first `/`, so a structure whose
            // id holds one can never be found again: say so rather than
            // draw the prop out of doors without a word.
            if let Some(slashed) = self.structures.iter().find(|s| {
                s.id.contains('/')
                    && p.room
                        .as_deref()
                        .and_then(|room| room.strip_prefix(s.id.as_str()))
                        .is_some_and(|rest| rest.starts_with('/'))
            }) {
                return Err(ValidationError {
                    path,
                    reason: format!(
                        "names a room of the structure `{}`, whose id holds a `/`: \
                         `structure/room` is read at the first `/`, so a structure \
                         that holds rooms must have an id without one",
                        slashed.id
                    ),
                });
            }
            require(
                self.structures.iter().any(|s| s.id == structure),
                &path,
                &format!("names the structure `{structure}`, which this chunk does not place"),
            )?;
        }
        if let Some(scatter) = &self.scatter_asset {
            name(scatter, &format!("{label}.scatter_asset"))?;
        }
        if let Some(water) = &self.water_asset {
            name(water, &format!("{label}.water_asset"))?;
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
    /// The prop of each species the chunks' scatter files name: species key to
    /// asset-root-relative `.ashlar` path (or the logical key before cooking).
    /// Empty for a world without strata, and then the field is not written.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scatter_species: BTreeMap<String, String>,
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
        for (species, asset) in &self.scatter_species {
            name(species, "world.scatter_species")?;
            name(asset, &format!("world.scatter_species({species})"))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(id: &str) -> PlacedWorldAsset {
        PlacedWorldAsset::from_pose(id, format!("{id}.ashlar"), Pose::default(), 1.0)
    }

    fn world(structures: Vec<PlacedWorldAsset>, props: Vec<PlacedWorldAsset>) -> WorldManifest {
        WorldManifest {
            version: WORLD_MANIFEST_VERSION,
            id: "test:rooms".into(),
            chunk_size: 64.0,
            stream_load_distance: 100.0,
            stream_unload_distance: 120.0,
            chunks: vec![ChunkManifest {
                coords: [0, 0],
                center_xz: [0.0, 0.0],
                terrain_asset: "terrain.ashlar".into(),
                terrain_translation: [0.0; 3],
                structures,
                props,
                scatter_asset: None,
                water_asset: None,
            }],
            scatter_species: BTreeMap::new(),
        }
    }

    #[test]
    fn a_room_is_read_at_the_first_slash_so_the_room_may_hold_one() {
        let fern = placed("fern").in_room("keep", "east/hall");
        assert_eq!(fern.room_of(), Some(("keep", "east/hall")));
        world(vec![placed("keep")], vec![fern])
            .validate()
            .expect("a room id with a slash in a plain structure");
    }

    #[test]
    fn a_room_of_a_structure_whose_id_holds_a_slash_is_refused() {
        let fern = placed("fern").in_room("keep/east", "hall");
        let error = world(vec![placed("keep/east")], vec![fern])
            .validate()
            .expect_err("the structure could never be found again");
        assert_eq!(error.path, "chunk[0, 0].prop(fern).room");
        assert!(error.reason.contains("`keep/east`"), "{}", error.reason);
        assert!(error.reason.contains("holds a `/`"), "{}", error.reason);
    }

    #[test]
    fn a_room_of_a_structure_the_chunk_does_not_place_is_refused() {
        let fern = placed("fern").in_room("keep", "hall");
        let error = world(vec![placed("tower")], vec![fern])
            .validate()
            .expect_err("no keep in the chunk");
        assert_eq!(error.path, "chunk[0, 0].prop(fern).room");
        assert!(error.reason.contains("`keep`"), "{}", error.reason);
    }
}
