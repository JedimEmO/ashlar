//! What one streamed chunk costs to spawn, as `slice-stats` writes it and
//! `budgets` reads it.
use serde::{Deserialize, Serialize};

/// The work a chunk's spawn creates: counts of what the cooked files say and
/// the plugin spawns, and the bytes of the files it reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkWork {
    /// `AshlarBuilding` roots: the terrain, each structure and each prop.
    pub roots: u64,
    /// `AshlarPiece` entities under them, impostor quads and the loose
    /// things' pieces included.
    pub pieces: u64,
    /// `AshlarJoint` entities under them.
    pub joints: u64,
    /// Distinct material keys the chunk's files bind, splat layers included.
    pub materials: u64,
    /// The chunk's terrain file.
    pub terrain_bytes: u64,
    /// Its structure and prop files, each distinct file once, the props of
    /// its scatter file's species among them.
    pub file_bytes: u64,
    /// Loose thing roots under its structures: books, cups and the rest the
    /// houses place by reference. Missing in a file from before things, so
    /// zero there.
    #[serde(default)]
    pub things: u64,
    /// The loose things' files, each distinct file once.
    #[serde(default)]
    pub thing_bytes: u64,
    /// The points of its scatter file, every layer together: plants that are
    /// drawn as instances and are no entity. Zero for a world without strata,
    /// and in a file from before scatter.
    #[serde(default)]
    pub scatter_points: u64,
    /// Its scatter file, as written. Near and far are the same file.
    #[serde(default)]
    pub scatter_bytes: u64,
}

impl ChunkWork {
    /// Each figure the larger of the two, so a fold over chunks gives the
    /// worst of every figure, not the figures of one worst chunk.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        Self {
            roots: self.roots.max(other.roots),
            pieces: self.pieces.max(other.pieces),
            joints: self.joints.max(other.joints),
            materials: self.materials.max(other.materials),
            terrain_bytes: self.terrain_bytes.max(other.terrain_bytes),
            file_bytes: self.file_bytes.max(other.file_bytes),
            things: self.things.max(other.things),
            thing_bytes: self.thing_bytes.max(other.thing_bytes),
            scatter_points: self.scatter_points.max(other.scatter_points),
            scatter_bytes: self.scatter_bytes.max(other.scatter_bytes),
        }
    }

    /// Every figure with its name, in the order the file has them.
    pub fn fields_mut(&mut self) -> [(&'static str, &mut u64); 10] {
        [
            ("roots", &mut self.roots),
            ("pieces", &mut self.pieces),
            ("joints", &mut self.joints),
            ("materials", &mut self.materials),
            ("terrain bytes", &mut self.terrain_bytes),
            ("file bytes", &mut self.file_bytes),
            ("things", &mut self.things),
            ("thing bytes", &mut self.thing_bytes),
            ("scatter points", &mut self.scatter_points),
            ("scatter bytes", &mut self.scatter_bytes),
        ]
    }

    /// The figure as RON writes it, on one line.
    #[must_use]
    pub fn ron(&self) -> String {
        format!(
            "(roots: {}, pieces: {}, joints: {}, materials: {}, terrain_bytes: {}, file_bytes: {}, \
             things: {}, thing_bytes: {}, scatter_points: {}, scatter_bytes: {})",
            self.roots,
            self.pieces,
            self.joints,
            self.materials,
            self.terrain_bytes,
            self.file_bytes,
            self.things,
            self.thing_bytes,
            self.scatter_points,
            self.scatter_bytes
        )
    }
}

/// The worst near chunk and the worst far chunk of one world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkSpawns {
    /// Spawned in full, inside the load distance.
    pub near: ChunkWork,
    /// Spawned by the far ring, with only the pieces drawn past the load
    /// distance less the overhang.
    pub far: ChunkWork,
}

/// `chunks.ron`: what `slice-stats` measured.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunksFile {
    /// The name the budgets file holds the figures under.
    pub world: String,
    /// How many chunks the figures are the worst of.
    pub chunks: u64,
    /// See [`ChunkSpawns::near`].
    pub near: ChunkWork,
    /// See [`ChunkSpawns::far`].
    pub far: ChunkWork,
}

impl ChunksFile {
    /// The file's text: one figure to a line.
    #[must_use]
    pub fn ron(&self) -> String {
        format!(
            "(\n    world: {:?},\n    chunks: {},\n    near: {},\n    far: {},\n)\n",
            self.world,
            self.chunks,
            self.near.ron(),
            self.far.ron()
        )
    }
}
