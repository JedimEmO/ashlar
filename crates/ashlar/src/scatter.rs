//! The cooked `.scatter` file: the plants of one world chunk as compact points.
//!
//! A content step places plants with `ashlar_terrain::TerrainSpec::place_scatter`
//! and writes one file a chunk. A game reads the file back with [`ScatterFile::decode`]
//! and links neither the terrain generator nor an encoder: decoding is this module and
//! the pure-Rust `ruzstd`. `compress` sits behind the `zstd` feature, which only a
//! content step turns on.
//!
//! ```
//! use ashlar::scatter::{ScatterFile, ScatterFileLayer, ScatterFileStratum, ScatterInstance};
//!
//! let file = ScatterFile {
//!     coords: [0, -1],
//!     chunk_size: 64.0,
//!     strata: vec![ScatterFileStratum { id: "trees".into(), footprint: 2.5 }],
//!     layers: vec![ScatterFileLayer {
//!         stratum: 0,
//!         id: "pine".into(),
//!         species: "pine-a".into(),
//!         scale_range: [0.8, 1.2],
//!         points: vec![ScatterInstance {
//!             position: [3.0, 12.5, -20.0],
//!             yaw: 1.0,
//!             scale: 1.1,
//!             rank: 0.25,
//!             seed: 77,
//!             ..ScatterInstance::default()
//!         }],
//!     }],
//! };
//! let bytes = file.encode()?;
//! let back = ScatterFile::decode(&bytes)?;
//! assert_eq!(back.layers[0].species, "pine-a");
//! // The point stands at world `[3.0, -84.0]`, in cell `[1, -34]` of a 2.5 m lattice.
//! assert_eq!(back.cell(0, 0), Some([1, -34]));
//! assert_eq!(back.id(0, 0), file.id(0, 0));
//! # Ok::<(), ashlar::scatter::ScatterFileError>(())
//! ```
//!
//! # What a point keeps
//!
//! A point is 16 bytes before compression. `x` and `z` are `u16` over the chunk's
//! square, so a step is 1 mm on a 64 m chunk. `y` is `u16` over the layer's own height
//! range while that range is at most 65.535 m, which keeps a step at or under 1 mm,
//! and `f32` for a taller layer, at 18 bytes a point. The turn is `u16` over a full
//! circle, the scale `u16` over the layer's `scale_range`, the rank `u16` over
//! `0.0..1.0`, and the seed is 16 bits. The ground's normal is two signed bytes, an
//! octahedral pair over the upper hemisphere ([`encode_normal`]), which is within
//! about half a degree of the normal it was given.
//!
//! A point's lattice cell is not stored. A candidate lies in the middle 80 % of its
//! cell, so `floor(world_xz / footprint)` still names the cell after the position is
//! quantised, and [`ScatterFile::cell`] works it out. [`ScatterFile::encode`] refuses
//! a stratum whose footprint is too fine for that to hold on the chunk.
//!
//! # The container
//!
//! All integers and floats are little-endian.
//!
//! | Bytes | Field |
//! |---|---|
//! | 0..12 | [`IDENTIFIER`] |
//! | 12..16 | [`VERSION`], `u32` |
//! | 16..20 | compression scheme, `u32`: `0` stored, `1` Zstandard |
//! | 20..28 | chunk `coords`, two `i32` |
//! | 28..36 | `chunk_size`, `f64` |
//! | 36..40 | strata count, `u32` |
//! | 40..44 | layer count, `u32` |
//! | 44..48 | directory length in bytes, `u32` |
//! | 48..56 | payload length before compression, `u64` |
//! | 56..64 | payload length in the file, `u64` |
//!
//! The directory follows the header and is never compressed. It lists each stratum as
//! a name and an `f64` footprint, then each layer as a `u32` stratum index, two names
//! (id, species), the `f64` scale range, a `u32` point count, a `u32` height mode
//! (`0` for `u16`, `1` for `f32`) and the `f32` height range. A name is a `u16` byte
//! length and that many UTF-8 bytes.
//!
//! The payload holds, for each layer in directory order, nine planes of one value a
//! point: `x`, `z`, `y`, turn, scale, rank, seed and the two bytes of the normal. The
//! rank plane stores each rank as its difference from the one before, which is small
//! because points are in rank order.
//!
//! # Versions
//!
//! [`ScatterFile::encode`] writes version 2. [`ScatterFile::decode`] also reads
//! version 1, which has no normal planes and is 14 or 16 bytes a point; its points
//! come back with the normal straight up.
//!
//! Compression gains little, because every plane but the ranks is hash noise. On a
//! 64 m chunk, Zstandard at level 19 took 65,536 version 1 points at a 0.25 m
//! footprint from 14.0 to 12.3 bytes a point, and 9,665 points at 0.5 m to 12.8.

use std::io::Read;

use serde::{Deserialize, Serialize};

mod field;

pub use field::{
    FIELD_SQUARE, ScatterCollider, ScatterField, ScatterHit, ScatterPlant, ScatterSolid,
};

/// The twelve bytes every scatter file starts with, shaped as the baked building's
/// and the strand set's identifiers are.
pub const IDENTIFIER: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'S', b'C', b'A', b'T', 0x0D, 0x0A, 0x1A, 0x0A,
];

/// The format version [`ScatterFile::encode`] writes. [`ScatterFile::decode`] reads
/// it and [`FIRST_VERSION`].
pub const VERSION: u32 = 2;

/// The oldest format version [`ScatterFile::decode`] reads: a point without a normal.
pub const FIRST_VERSION: u32 = 1;

/// The file extension, without the dot.
pub const EXTENSION: &str = "scatter";

/// Length in bytes of the fixed header before the directory.
pub const HEADER_BYTES: usize = 64;

/// Most strata one file may list.
pub const MAX_STRATA: usize = 256;

/// Most layers one file may list.
pub const MAX_LAYERS: usize = 1024;

/// Longest id or species name in UTF-8 bytes.
pub const MAX_NAME_BYTES: usize = 256;

/// Most points one file may hold over all its layers, so a header read from an
/// untrusted file cannot ask for an unbounded allocation.
pub const MAX_POINTS: u64 = 16_777_216;

/// Share of a lattice cell's side, at either edge, that no candidate lands in.
const CELL_MARGIN: f64 = 0.1;

/// Steps a `u16` plane divides its range into.
const STEPS: f64 = 65_535.0;

/// Coarsest height step in metres the `u16` height plane may have.
const HEIGHT_STEP: f64 = 0.001;

const HEIGHT_U16: u32 = 0;
const HEIGHT_F32: u32 = 1;

/// How the payload is stored in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Compression {
    /// The planes as they are (`scheme = 0`).
    #[default]
    Stored,
    /// The planes as one Zstandard frame (`scheme = 1`).
    Zstd,
}

impl Compression {
    /// The scheme code in the header.
    #[must_use]
    pub const fn scheme(self) -> u32 {
        match self {
            Self::Stored => 0,
            Self::Zstd => 1,
        }
    }

    const fn of(scheme: u32) -> Option<Self> {
        match scheme {
            0 => Some(Self::Stored),
            1 => Some(Self::Zstd),
            _ => None,
        }
    }
}

/// Why a scatter file could not be encoded, compressed or decoded.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ScatterFileError {
    /// The bytes do not begin with [`IDENTIFIER`].
    #[error("not a scatter file: it does not begin with the ashlar scatter identifier")]
    Identifier,
    /// A version this build does not read.
    #[error(
        "scatter file version {found}, and this build reads versions {FIRST_VERSION} to {VERSION}"
    )]
    Version {
        /// Version number found in the header.
        found: u32,
    },
    /// A compression scheme this build does not read.
    #[error(
        "scatter file compression scheme {0}, and this build reads schemes 0 (stored) and 1 (zstd)"
    )]
    Compression(u32),
    /// The Zstandard frame did not encode or decode, or decoded to the wrong length.
    #[error("scatter file zstd payload: {0}")]
    Decompress(String),
    /// The file ends before something its own header or directory named.
    #[error("truncated scatter file: {needed} bytes are named and the file is {found}")]
    Truncated {
        /// Furthest byte offset the header or directory claimed.
        needed: usize,
        /// Length of the file in bytes.
        found: usize,
    },
    /// The header or directory names something a scatter file cannot hold.
    #[error("scatter file directory: {0}")]
    Directory(String),
    /// A value [`ScatterFile::encode`] cannot store, with the path of the field.
    #[error("{path}: {reason}")]
    Invalid {
        /// Path of the field, for example `layers[2].points[17].position`.
        path: String,
        /// What is wrong with it.
        reason: String,
    },
}

fn invalid(path: impl Into<String>, reason: impl Into<String>) -> ScatterFileError {
    ScatterFileError::Invalid {
        path: path.into(),
        reason: reason.into(),
    }
}

/// The stable name of one scattered point: its stratum and its cell on that
/// stratum's world lattice.
///
/// A stratum has one candidate a cell, so the pair names a point whichever chunk
/// holds it, in whatever order its layer lists it and however densities are tuned
/// afterwards. A save game stores these to remember which plants are gone.
///
/// The stratum is held as [`stratum_hash`] of its id and not as its index in a file,
/// because an index moves when a world gains or reorders strata and the id does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ScatterId {
    /// [`stratum_hash`] of the stratum's id.
    pub stratum: u64,
    /// The point's cell `[ix, iz]` on the stratum's world lattice.
    pub cell: [i64; 2],
}

impl ScatterId {
    /// Name the point in `cell` of the stratum called `stratum_id`.
    #[must_use]
    pub fn new(stratum_id: &str, cell: [i64; 2]) -> Self {
        Self {
            stratum: stratum_hash(stratum_id),
            cell,
        }
    }
}

/// 64-bit FNV-1a over a stratum's id, the same on every machine and toolchain.
#[must_use]
pub fn stratum_hash(stratum_id: &str) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325_u64;
    for byte in stratum_id.bytes() {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// One lattice of candidate points, as a scatter file records it.
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterFileStratum {
    /// The stratum's id, which [`ScatterId`] hashes.
    pub id: String,
    /// Side of a lattice cell in metres.
    pub footprint: f64,
}

/// One species' points on the chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterFileLayer {
    /// Index of the layer's stratum in [`ScatterFile::strata`].
    pub stratum: u32,
    /// The layer's id within its stratum.
    pub id: String,
    /// Asset key of what stands at each point.
    pub species: String,
    /// Uniform scale range `[min_scale, max_scale]` every point's scale lies in.
    pub scale_range: [f64; 2],
    /// Points in ascending `rank`, so a prefix is an even thinning over the chunk.
    pub points: Vec<ScatterInstance>,
}

/// One point of a [`ScatterFileLayer`].
///
/// The default stands at the chunk's centre with the ground's normal straight up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterInstance {
    /// Chunk-local position in metres, `Y` on the terrain surface.
    pub position: [f32; 3],
    /// Turn about `Y` in radians, `0.0..TAU`.
    pub yaw: f32,
    /// Uniform scale within the layer's `scale_range`.
    pub scale: f32,
    /// Thinning order in `0.0..1.0`.
    pub rank: f32,
    /// Per-point value for a renderer's variation.
    pub seed: u16,
    /// The unit normal of the ground at the point, `Y` above zero. A renderer
    /// tilts a plant by it where the plant follows the slope.
    pub normal: [f32; 3],
}

impl Default for ScatterInstance {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            yaw: 0.0,
            scale: 0.0,
            rank: 0.0,
            seed: 0,
            normal: [0.0, 1.0, 0.0],
        }
    }
}

/// A ground normal as two signed bytes: an octahedral pair over the upper
/// hemisphere, each in `-127..=127`.
///
/// Straight up is `[0, 0]` exactly. A normal that points below the horizon is
/// stored as its direction along the ground, and one with no length as straight up.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "a value held to -127..=127 before it narrows"
)]
pub fn encode_normal(normal: [f32; 3]) -> [i8; 2] {
    let [x, y, z] = normal.map(f64::from);
    let y = y.max(0.0);
    let sum = x.abs() + y + z.abs();
    if !sum.is_finite() || sum <= 0.0 {
        return [0, 0];
    }
    let (px, pz) = (x / sum, z / sum);
    let byte = |v: f64| (v * 127.0).round().clamp(-127.0, 127.0) as i8;
    [byte(px + pz), byte(px - pz)]
}

/// The unit normal [`encode_normal`] stored.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "a unit vector narrows to the f32 a renderer draws with"
)]
pub fn decode_normal([u, v]: [i8; 2]) -> [f32; 3] {
    let (u, v) = (f64::from(u) / 127.0, f64::from(v) / 127.0);
    let (px, pz) = (f64::midpoint(u, v), f64::midpoint(u, -v));
    let y = (1.0 - px.abs() - pz.abs()).max(0.0);
    let length = (px * px + y * y + pz * pz).sqrt();
    if length <= 0.0 {
        return [0.0, 1.0, 0.0];
    }
    [
        (px / length) as f32,
        (y / length) as f32,
        (pz / length) as f32,
    ]
}

/// The scattered points of one world chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterFile {
    /// Integer chunk grid coordinates `[cx, cz]`.
    pub coords: [i32; 2],
    /// Side of the square chunk in metres. The chunk's centre is `coords * chunk_size`.
    pub chunk_size: f64,
    /// The strata the layers belong to.
    pub strata: Vec<ScatterFileStratum>,
    /// Layers in placement order, a layer without points included.
    pub layers: Vec<ScatterFileLayer>,
}

impl ScatterFile {
    /// Number of points over all layers.
    #[must_use]
    pub fn points(&self) -> usize {
        self.layers.iter().map(|layer| layer.points.len()).sum()
    }

    /// World XZ in metres of a point of this chunk.
    #[must_use]
    pub fn world_xz(&self, instance: &ScatterInstance) -> [f64; 2] {
        [
            f64::from(instance.position[0]) + f64::from(self.coords[0]) * self.chunk_size,
            f64::from(instance.position[2]) + f64::from(self.coords[1]) * self.chunk_size,
        ]
    }

    /// The lattice cell of point `point` of layer `layer`, or `None` when either
    /// index is out of range.
    ///
    /// This is the `cell` placement gave the point, both before and after the file
    /// round trip.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a cell index of a finite world position over a positive footprint fits an i64"
    )]
    pub fn cell(&self, layer: usize, point: usize) -> Option<[i64; 2]> {
        let layer = self.layers.get(layer)?;
        let stratum = self.strata.get(layer.stratum as usize)?;
        let [wx, wz] = self.world_xz(layer.points.get(point)?);
        Some([
            (wx / stratum.footprint).floor() as i64,
            (wz / stratum.footprint).floor() as i64,
        ])
    }

    /// The stable id of point `point` of layer `layer`, or `None` when either index
    /// is out of range.
    #[must_use]
    pub fn id(&self, layer: usize, point: usize) -> Option<ScatterId> {
        let cell = self.cell(layer, point)?;
        let stratum = self.strata.get(self.layers.get(layer)?.stratum as usize)?;
        Some(ScatterId::new(&stratum.id, cell))
    }

    /// The same plants moved by `offset` and filed as the chunk `coords` of a
    /// world of `chunk_size` chunks: a world generated on its own, a garden
    /// say, set down inside a chunk of another world, a station's hull.
    ///
    /// Every point keeps its turn, scale, rank, seed and normal, and stands
    /// `offset` from where it stood. The offset's `X` and `Z` must be a whole
    /// number of every stratum's footprint, so each point keeps its own cell
    /// of the lattice and [`Self::id`] still names one point a cell; its `Y` is
    /// free.
    ///
    /// # Errors
    ///
    /// [`ScatterFileError::Invalid`] at `offset` for an offset that is not a
    /// whole number of a stratum's footprint, and at the point's position for
    /// a point that lands outside the new chunk's square.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a chunk-local position is held in f32, as the file holds it"
    )]
    pub fn rebased(
        &self,
        coords: [i32; 2],
        chunk_size: f64,
        offset: [f64; 3],
    ) -> Result<Self, ScatterFileError> {
        if !chunk_size.is_finite() || chunk_size <= 0.0 {
            return Err(invalid("chunk_size", "must be finite and > 0"));
        }
        for stratum in &self.strata {
            for axis in [0, 2] {
                let steps = offset[axis] / stratum.footprint;
                if !steps.is_finite() || (steps - steps.round()).abs() > 1.0e-6 {
                    return Err(invalid(
                        "offset",
                        format!(
                            "{} m is not a whole number of stratum {}'s footprint of {} m",
                            offset[axis], stratum.id, stratum.footprint
                        ),
                    ));
                }
            }
        }
        let shift = [
            f64::from(self.coords[0]) * self.chunk_size + offset[0]
                - f64::from(coords[0]) * chunk_size,
            offset[1],
            f64::from(self.coords[1]) * self.chunk_size + offset[2]
                - f64::from(coords[1]) * chunk_size,
        ];
        let half = chunk_size * 0.5;
        let mut out = Self {
            coords,
            chunk_size,
            strata: self.strata.clone(),
            layers: self.layers.clone(),
        };
        for (l, layer) in out.layers.iter_mut().enumerate() {
            for (p, point) in layer.points.iter_mut().enumerate() {
                let moved: [f64; 3] =
                    std::array::from_fn(|axis| f64::from(point.position[axis]) + shift[axis]);
                if moved[0].abs() > half || moved[2].abs() > half {
                    return Err(invalid(
                        format!("layers[{l}].points[{p}].position"),
                        format!("lands outside the {chunk_size} m chunk {coords:?}"),
                    ));
                }
                point.position = moved.map(|v| v as f32);
            }
        }
        Ok(out)
    }

    /// Write the file with its payload stored. The same input gives the same bytes.
    ///
    /// # Errors
    ///
    /// [`ScatterFileError::Invalid`], with the field's path, for a count over the
    /// format's limits, an empty or overlong name, a non-finite value, a position
    /// outside the chunk's square, a scale outside its layer's range, ranks out of
    /// order, a normal that is not a unit vector pointing up, or a footprint under `chunk_size / 6553.5`, which is too fine for
    /// [`Self::cell`] to survive quantisation.
    pub fn encode(&self) -> Result<Vec<u8>, ScatterFileError> {
        self.validate()?;
        let heights: Vec<Heights> = self.layers.iter().map(Heights::of).collect();

        let mut directory = Vec::new();
        for stratum in &self.strata {
            put_name(&mut directory, &stratum.id);
            directory.extend_from_slice(&stratum.footprint.to_le_bytes());
        }
        for (layer, heights) in self.layers.iter().zip(&heights) {
            directory.extend_from_slice(&layer.stratum.to_le_bytes());
            put_name(&mut directory, &layer.id);
            put_name(&mut directory, &layer.species);
            directory.extend_from_slice(&layer.scale_range[0].to_le_bytes());
            directory.extend_from_slice(&layer.scale_range[1].to_le_bytes());
            directory.extend_from_slice(&count_u32(layer.points.len()).to_le_bytes());
            directory.extend_from_slice(&heights.mode.to_le_bytes());
            directory.extend_from_slice(&heights.low.to_le_bytes());
            directory.extend_from_slice(&heights.high.to_le_bytes());
        }

        let payload_bytes: usize = self
            .layers
            .iter()
            .zip(&heights)
            .map(|(layer, heights)| layer.points.len() * heights.bytes_per_point(VERSION))
            .sum();
        let mut out = Vec::with_capacity(HEADER_BYTES + directory.len() + payload_bytes);
        out.extend_from_slice(&IDENTIFIER);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&Compression::Stored.scheme().to_le_bytes());
        out.extend_from_slice(&self.coords[0].to_le_bytes());
        out.extend_from_slice(&self.coords[1].to_le_bytes());
        out.extend_from_slice(&self.chunk_size.to_le_bytes());
        out.extend_from_slice(&count_u32(self.strata.len()).to_le_bytes());
        out.extend_from_slice(&count_u32(self.layers.len()).to_le_bytes());
        out.extend_from_slice(&count_u32(directory.len()).to_le_bytes());
        out.extend_from_slice(&(payload_bytes as u64).to_le_bytes());
        out.extend_from_slice(&(payload_bytes as u64).to_le_bytes());
        out.extend_from_slice(&directory);

        for (layer, heights) in self.layers.iter().zip(&heights) {
            let points = &layer.points;
            let mut plane = |value: &dyn Fn(&ScatterInstance) -> u16| {
                for point in points {
                    out.extend_from_slice(&value(point).to_le_bytes());
                }
            };
            plane(&|p| quantise_local(p.position[0], self.chunk_size));
            plane(&|p| quantise_local(p.position[2], self.chunk_size));
            if heights.mode == HEIGHT_U16 {
                plane(&|p| heights.quantise(p.position[1]));
            } else {
                for point in points {
                    out.extend_from_slice(&point.position[1].to_le_bytes());
                }
            }
            let mut plane = |value: &dyn Fn(&ScatterInstance) -> u16| {
                for point in points {
                    out.extend_from_slice(&value(point).to_le_bytes());
                }
            };
            plane(&|p| quantise_yaw(p.yaw));
            plane(&|p| quantise_scale(p.scale, layer.scale_range));
            let mut before = 0_u16;
            for point in points {
                let rank = quantise_rank(point.rank);
                out.extend_from_slice(&rank.wrapping_sub(before).to_le_bytes());
                before = rank;
            }
            for point in points {
                out.extend_from_slice(&point.seed.to_le_bytes());
            }
            for axis in 0..2 {
                for point in points {
                    out.extend_from_slice(&encode_normal(point.normal)[axis].to_le_bytes());
                }
            }
        }
        Ok(out)
    }

    /// [`Self::encode`], then [`compress`] at `level`.
    ///
    /// # Errors
    ///
    /// As [`Self::encode`] and [`compress`].
    #[cfg(feature = "zstd")]
    pub fn encode_zstd(&self, level: i32) -> Result<Vec<u8>, ScatterFileError> {
        compress(&self.encode()?, level)
    }

    /// Read a scatter file, stored or Zstandard-compressed.
    ///
    /// Every value comes back within half a quantisation step of what was encoded,
    /// and the points of a layer in the order they were given. A file of
    /// [`FIRST_VERSION`] holds no normals, and its points come back with theirs
    /// straight up.
    ///
    /// # Errors
    ///
    /// [`ScatterFileError::Identifier`] for bytes that are not a scatter file,
    /// [`ScatterFileError::Version`] for another version,
    /// [`ScatterFileError::Truncated`] for a file shorter than its header or
    /// directory says, and [`ScatterFileError::Directory`],
    /// [`ScatterFileError::Compression`] or [`ScatterFileError::Decompress`] for a
    /// file that names something this format cannot hold.
    pub fn decode(bytes: &[u8]) -> Result<Self, ScatterFileError> {
        let opened = Opened::read(bytes)?;
        let on_disk = &bytes[opened.payload_at..opened.payload_at + opened.payload_bytes];
        let inflated: Vec<u8>;
        let payload: &[u8] = match opened.compression {
            Compression::Stored => on_disk,
            Compression::Zstd => {
                let mut decoder = ruzstd::decoding::StreamingDecoder::new(on_disk)
                    .map_err(|err| ScatterFileError::Decompress(err.to_string()))?;
                // The header's length is the most that is read and not what
                // is reserved: the buffer grows with what the frame holds.
                let mut out = Vec::new();
                decoder
                    .by_ref()
                    .take((opened.stored_bytes as u64).saturating_add(1))
                    .read_to_end(&mut out)
                    .map_err(|err| ScatterFileError::Decompress(err.to_string()))?;
                if out.len() != opened.stored_bytes {
                    return Err(ScatterFileError::Decompress(format!(
                        "expected {} payload bytes, decoded {}",
                        opened.stored_bytes,
                        out.len()
                    )));
                }
                inflated = out;
                &inflated
            }
        };

        // Only now, with the payload in hand and as long as the directory
        // says, are the points allocated.
        let chunk_size = opened.file.chunk_size;
        let mut file = opened.file;
        let mut planes = Planes { payload, at: 0 };
        for ((layer, heights), &count) in file
            .layers
            .iter_mut()
            .zip(&opened.heights)
            .zip(&opened.counts)
        {
            layer.points = vec![ScatterInstance::default(); count];
            for point in &mut layer.points {
                point.position[0] = dequantise_local(planes.u16(), chunk_size);
            }
            for point in &mut layer.points {
                point.position[2] = dequantise_local(planes.u16(), chunk_size);
            }
            if heights.mode == HEIGHT_U16 {
                for point in &mut layer.points {
                    point.position[1] = heights.dequantise(planes.u16());
                }
            } else {
                for point in &mut layer.points {
                    let y = planes.f32();
                    if !y.is_finite() {
                        return Err(ScatterFileError::Directory(format!(
                            "layer {:?} holds a height that is not finite",
                            layer.id
                        )));
                    }
                    point.position[1] = y;
                }
            }
            for point in &mut layer.points {
                point.yaw = dequantise_yaw(planes.u16());
            }
            for point in &mut layer.points {
                point.scale = dequantise_scale(planes.u16(), layer.scale_range);
            }
            let mut rank = 0_u16;
            for point in &mut layer.points {
                rank = rank.wrapping_add(planes.u16());
                point.rank = dequantise_rank(rank);
            }
            for point in &mut layer.points {
                point.seed = planes.u16();
            }
            if opened.version >= 2 {
                let at = planes.at;
                for (index, point) in layer.points.iter_mut().enumerate() {
                    let pair = [
                        planes.payload[at + index],
                        planes.payload[at + count + index],
                    ];
                    point.normal = decode_normal(pair.map(|byte| i8::from_le_bytes([byte])));
                }
                planes.at += 2 * count;
            }
            debug_assert_eq!(layer.points.len(), count);
        }
        Ok(file)
    }

    fn validate(&self) -> Result<(), ScatterFileError> {
        if !self.chunk_size.is_finite() || self.chunk_size <= 0.0 {
            return Err(invalid("chunk_size", "must be finite and > 0"));
        }
        if self.strata.len() > MAX_STRATA {
            return Err(invalid(
                "strata",
                format!("a scatter file holds at most {MAX_STRATA} strata"),
            ));
        }
        if self.layers.len() > MAX_LAYERS {
            return Err(invalid(
                "layers",
                format!("a scatter file holds at most {MAX_LAYERS} layers"),
            ));
        }
        if self.points() as u64 > MAX_POINTS {
            return Err(invalid(
                "layers",
                format!("a scatter file holds at most {MAX_POINTS} points"),
            ));
        }
        for (s, stratum) in self.strata.iter().enumerate() {
            let at = format!("strata[{s}]");
            check_name(&stratum.id, &format!("{at}.id"))?;
            if !stratum.footprint.is_finite() || stratum.footprint <= 0.0 {
                return Err(invalid(format!("{at}.footprint"), "must be finite and > 0"));
            }
            // Half a step is the most a position moves. A whole step is asked for,
            // which leaves the other half for the `f32` a position is held in.
            if stratum.footprint * CELL_MARGIN < self.chunk_size / STEPS {
                return Err(invalid(
                    format!("{at}.footprint"),
                    format!(
                        "{} m is too fine for a {} m chunk: a point's cell would not survive quantisation",
                        stratum.footprint, self.chunk_size
                    ),
                ));
            }
        }
        for (l, layer) in self.layers.iter().enumerate() {
            let at = format!("layers[{l}]");
            if layer.stratum as usize >= self.strata.len() {
                return Err(invalid(
                    format!("{at}.stratum"),
                    format!(
                        "index {} names none of the {} strata",
                        layer.stratum,
                        self.strata.len()
                    ),
                ));
            }
            check_name(&layer.id, &format!("{at}.id"))?;
            check_name(&layer.species, &format!("{at}.species"))?;
            let [small, large] = layer.scale_range;
            if !(small.is_finite() && large.is_finite() && small > 0.0 && small <= large) {
                return Err(invalid(
                    format!("{at}.scale_range"),
                    "must be finite, > 0 and not reversed",
                ));
            }
            self.validate_points(layer, &at)?;
        }
        Ok(())
    }

    fn validate_points(&self, layer: &ScatterFileLayer, at: &str) -> Result<(), ScatterFileError> {
        let half = self.chunk_size * 0.5;
        let reach = half + self.chunk_size * 1.0e-6;
        let [small, large] = layer.scale_range;
        let slack = large.abs() * 1.0e-6;
        let mut before = 0.0_f32;
        for (p, point) in layer.points.iter().enumerate() {
            let at = || format!("{at}.points[{p}]");
            let [x, y, z] = point.position.map(f64::from);
            if !(x.abs() <= reach && z.abs() <= reach && y.is_finite()) {
                return Err(invalid(
                    format!("{}.position", at()),
                    format!("must be finite and within {half} m of the chunk's centre in X and Z"),
                ));
            }
            if !point.yaw.is_finite() {
                return Err(invalid(format!("{}.yaw", at()), "must be finite"));
            }
            let scale = f64::from(point.scale);
            if !(scale >= small - slack && scale <= large + slack) {
                return Err(invalid(
                    format!("{}.scale", at()),
                    format!("must lie in the layer's scale_range {small}..={large}"),
                ));
            }
            let [nx, ny, nz] = point.normal.map(f64::from);
            let length = (nx * nx + ny * ny + nz * nz).sqrt();
            if !((length - 1.0).abs() <= 1.0e-3 && ny > 0.0) {
                return Err(invalid(
                    format!("{}.normal", at()),
                    "must be a unit vector with Y above zero",
                ));
            }
            if !(0.0..=1.0).contains(&point.rank) {
                return Err(invalid(format!("{}.rank", at()), "must lie in 0..=1"));
            }
            if point.rank < before {
                return Err(invalid(
                    format!("{}.rank", at()),
                    "points must be in ascending rank",
                ));
            }
            before = point.rank;
        }
        Ok(())
    }
}

/// Compress the payload of a stored scatter file with Zstandard at `level`.
///
/// A file that is already compressed comes back unchanged. The directory stays
/// readable either way.
///
/// # Errors
///
/// Whatever [`ScatterFile::decode`] says of the header and directory, and
/// [`ScatterFileError::Decompress`] if the encoder fails.
#[cfg(feature = "zstd")]
pub fn compress(stored: &[u8], level: i32) -> Result<Vec<u8>, ScatterFileError> {
    let opened = Opened::read(stored)?;
    if opened.compression == Compression::Zstd {
        return Ok(stored.to_vec());
    }
    let payload = &stored[opened.payload_at..opened.payload_at + opened.payload_bytes];
    let compressed = zstd::bulk::compress(payload, level)
        .map_err(|err| ScatterFileError::Decompress(err.to_string()))?;
    let mut out = Vec::with_capacity(opened.payload_at + compressed.len());
    out.extend_from_slice(&stored[..opened.payload_at]);
    out.extend_from_slice(&compressed);
    out[16..20].copy_from_slice(&Compression::Zstd.scheme().to_le_bytes());
    out[56..64].copy_from_slice(&(compressed.len() as u64).to_le_bytes());
    Ok(out)
}

/// How one layer's heights are stored.
#[derive(Clone, Copy, Debug)]
struct Heights {
    mode: u32,
    low: f32,
    high: f32,
}

impl Heights {
    fn of(layer: &ScatterFileLayer) -> Self {
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for point in &layer.points {
            low = low.min(point.position[1]);
            high = high.max(point.position[1]);
        }
        if layer.points.is_empty() {
            (low, high) = (0.0, 0.0);
        }
        let step = (f64::from(high) - f64::from(low)) / STEPS;
        Self {
            mode: if step <= HEIGHT_STEP {
                HEIGHT_U16
            } else {
                HEIGHT_F32
            },
            low,
            high,
        }
    }

    /// Bytes a point of the layer takes in a file of `version`: the normal's two
    /// came with version 2.
    const fn bytes_per_point(self, version: u32) -> usize {
        let normal = if version >= 2 { 2 } else { 0 };
        normal + if self.mode == HEIGHT_U16 { 14 } else { 16 }
    }

    fn quantise(self, y: f32) -> u16 {
        let span = f64::from(self.high) - f64::from(self.low);
        if span <= 0.0 {
            return 0;
        }
        to_u16((f64::from(y) - f64::from(self.low)) / span * STEPS)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a height between two f32 bounds narrows back to f32"
    )]
    fn dequantise(self, q: u16) -> f32 {
        let span = f64::from(self.high) - f64::from(self.low);
        (f64::from(self.low) + span * f64::from(q) / STEPS) as f32
    }
}

/// Round `value` to the nearest step of a `u16` plane, held to the plane's range.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=65535 before it narrows"
)]
fn to_u16(value: f64) -> u16 {
    value.round().clamp(0.0, STEPS) as u16
}

fn quantise_local(v: f32, chunk_size: f64) -> u16 {
    to_u16((f64::from(v) / chunk_size + 0.5) * STEPS)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a chunk-local position narrows to the f32 a renderer draws with"
)]
fn dequantise_local(q: u16, chunk_size: f64) -> f32 {
    ((f64::from(q) / STEPS - 0.5) * chunk_size) as f32
}

/// A full circle is 65,536 steps, so the turn wraps where the `u16` does.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a fraction of a circle in 0..=1 times 65536, wrapped to 16 bits on purpose"
)]
fn quantise_yaw(yaw: f32) -> u16 {
    let turn = (f64::from(yaw) / std::f64::consts::TAU).rem_euclid(1.0);
    ((turn * 65_536.0).round() as u32 & 0xFFFF) as u16
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "an angle under TAU narrows to f32"
)]
fn dequantise_yaw(q: u16) -> f32 {
    (f64::from(q) / 65_536.0 * std::f64::consts::TAU) as f32
}

fn quantise_scale(scale: f32, [small, large]: [f64; 2]) -> u16 {
    if large <= small {
        return 0;
    }
    to_u16((f64::from(scale) - small) / (large - small) * STEPS)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a scale within its layer's range narrows to f32"
)]
fn dequantise_scale(q: u16, [small, large]: [f64; 2]) -> f32 {
    (small + (large - small) * f64::from(q) / STEPS) as f32
}

/// Ranks round down, so points in ascending rank stay in ascending steps.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=65535 before it narrows"
)]
fn quantise_rank(rank: f32) -> u16 {
    (f64::from(rank) * 65_536.0).floor().clamp(0.0, STEPS) as u16
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a rank in 0..1 narrows to f32"
)]
fn dequantise_rank(q: u16) -> f32 {
    ((f64::from(q) + 0.5) / 65_536.0) as f32
}

fn check_name(name: &str, path: &str) -> Result<(), ScatterFileError> {
    if name.is_empty() {
        return Err(invalid(path, "is empty"));
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(invalid(
            path,
            format!("is longer than {MAX_NAME_BYTES} bytes"),
        ));
    }
    Ok(())
}

/// A count [`ScatterFile::validate`] has already held under the format's limits.
fn count_u32(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a name is held to MAX_NAME_BYTES before it is written"
)]
fn put_name(out: &mut Vec<u8>, name: &str) {
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
}

/// A file's header and directory. The layers of `file` hold no points yet:
/// `counts` says how many each has, and [`ScatterFile::decode`] allocates them
/// once it holds a payload of the length they need, so a header cannot ask
/// for more memory than its file's bytes inflate to.
struct Opened {
    version: u32,
    compression: Compression,
    file: ScatterFile,
    heights: Vec<Heights>,
    counts: Vec<usize>,
    payload_at: usize,
    payload_bytes: usize,
    stored_bytes: usize,
}

impl Opened {
    fn read(bytes: &[u8]) -> Result<Self, ScatterFileError> {
        let found = bytes.len();
        let shared = found.min(IDENTIFIER.len());
        if bytes[..shared] != IDENTIFIER[..shared] {
            return Err(ScatterFileError::Identifier);
        }
        if found < 16 {
            return Err(ScatterFileError::Truncated {
                needed: HEADER_BYTES,
                found,
            });
        }
        let mut header = Cursor {
            bytes,
            at: IDENTIFIER.len(),
            end: found.min(HEADER_BYTES),
        };
        let version = header.u32()?;
        if !(FIRST_VERSION..=VERSION).contains(&version) {
            return Err(ScatterFileError::Version { found: version });
        }
        if found < HEADER_BYTES {
            return Err(ScatterFileError::Truncated {
                needed: HEADER_BYTES,
                found,
            });
        }
        let scheme = header.u32()?;
        let compression = Compression::of(scheme).ok_or(ScatterFileError::Compression(scheme))?;
        let coords = [header.i32()?, header.i32()?];
        let chunk_size = header.f64()?;
        let strata_count = header.u32()? as usize;
        let layer_count = header.u32()? as usize;
        let directory_bytes = header.u32()? as usize;
        let stored_bytes = header.u64()?;
        let payload_bytes = header.u64()?;

        let bad = |reason: String| Err(ScatterFileError::Directory(reason));
        if !chunk_size.is_finite() || chunk_size <= 0.0 {
            return bad(format!("chunk_size {chunk_size} is not finite and > 0"));
        }
        if strata_count > MAX_STRATA || layer_count > MAX_LAYERS {
            return bad(format!(
                "{strata_count} strata and {layer_count} layers, and a file holds at most {MAX_STRATA} and {MAX_LAYERS}"
            ));
        }
        let payload_at = HEADER_BYTES.saturating_add(directory_bytes);
        if found < payload_at {
            return Err(ScatterFileError::Truncated {
                needed: payload_at,
                found,
            });
        }

        let mut directory = Cursor {
            bytes,
            at: HEADER_BYTES,
            end: payload_at,
        };
        let Directory {
            strata,
            layers,
            heights,
            expected_bytes,
        } = Directory::read(&mut directory, strata_count, layer_count, version)?;
        if stored_bytes != expected_bytes {
            return bad(format!(
                "the layers need {expected_bytes} payload bytes and the header names {stored_bytes}"
            ));
        }
        if compression == Compression::Stored && payload_bytes != stored_bytes {
            return bad(format!(
                "a stored payload of {stored_bytes} bytes is listed as {payload_bytes} in the file"
            ));
        }
        let payload_bytes = usize::try_from(payload_bytes).unwrap_or(usize::MAX);
        let needed = payload_at.saturating_add(payload_bytes);
        if found < needed {
            return Err(ScatterFileError::Truncated { needed, found });
        }
        if found > needed {
            return bad(format!("{} bytes follow the payload", found - needed));
        }

        let counts = layers.iter().map(|layer| layer.4 as usize).collect();
        let layers = layers.into_iter().map(unread).collect();
        Ok(Self {
            version,
            compression,
            file: ScatterFile {
                coords,
                chunk_size,
                strata,
                layers,
            },
            heights,
            counts,
            payload_at,
            payload_bytes,
            stored_bytes: usize::try_from(stored_bytes).unwrap_or(usize::MAX),
        })
    }
}

/// A layer of the directory, its points not yet read.
fn unread(
    (stratum, id, species, scale_range, _): (u32, String, String, [f64; 2], u32),
) -> ScatterFileLayer {
    ScatterFileLayer {
        stratum,
        id,
        species,
        scale_range,
        points: Vec::new(),
    }
}

/// The directory as read: every stratum, and every layer with its point count.
struct Directory {
    strata: Vec<ScatterFileStratum>,
    layers: Vec<(u32, String, String, [f64; 2], u32)>,
    heights: Vec<Heights>,
    expected_bytes: u64,
}

impl Directory {
    fn read(
        directory: &mut Cursor<'_>,
        strata_count: usize,
        layer_count: usize,
        version: u32,
    ) -> Result<Self, ScatterFileError> {
        let bad = |reason: String| Err(ScatterFileError::Directory(reason));
        let mut strata = Vec::with_capacity(strata_count);
        for s in 0..strata_count {
            let id = directory.name(&format!("stratum {s}"))?;
            let footprint = directory.f64()?;
            if !footprint.is_finite() || footprint <= 0.0 {
                return bad(format!("stratum {id:?} has footprint {footprint}"));
            }
            strata.push(ScatterFileStratum { id, footprint });
        }
        let mut layers = Vec::with_capacity(layer_count);
        let mut heights = Vec::with_capacity(layer_count);
        let mut total_points = 0_u64;
        let mut expected_bytes = 0_u64;
        for l in 0..layer_count {
            let stratum = directory.u32()?;
            let id = directory.name(&format!("layer {l}"))?;
            let species = directory.name(&format!("layer {id:?} species"))?;
            let scale_range = [directory.f64()?, directory.f64()?];
            let points = directory.u32()?;
            let layer_heights = Heights {
                mode: directory.u32()?,
                low: directory.f32()?,
                high: directory.f32()?,
            };
            if stratum as usize >= strata_count {
                return bad(format!(
                    "layer {id:?} names stratum {stratum} of {strata_count}"
                ));
            }
            let [small, large] = scale_range;
            if !(small.is_finite() && large.is_finite() && small > 0.0 && small <= large) {
                return bad(format!("layer {id:?} has scale range {small}..={large}"));
            }
            if layer_heights.mode > HEIGHT_F32
                || !(layer_heights.low.is_finite()
                    && layer_heights.high.is_finite()
                    && layer_heights.low <= layer_heights.high)
            {
                return bad(format!("layer {id:?} has a height range it cannot decode"));
            }
            total_points += u64::from(points);
            expected_bytes += u64::from(points) * layer_heights.bytes_per_point(version) as u64;
            if total_points > MAX_POINTS {
                return bad(format!(
                    "more than {MAX_POINTS} points are named, which no scatter file holds"
                ));
            }
            layers.push((stratum, id, species, scale_range, points));
            heights.push(layer_heights);
        }
        if directory.at != directory.end {
            return bad(format!(
                "{} bytes are left over after the last layer",
                directory.end - directory.at
            ));
        }
        Ok(Self {
            strata,
            layers,
            heights,
            expected_bytes,
        })
    }
}

/// A reader over `bytes[at..end]` that answers `Truncated` for a read past `end`.
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
    end: usize,
}

impl Cursor<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], ScatterFileError> {
        let needed = self.at + N;
        if needed > self.end {
            return Err(ScatterFileError::Truncated {
                needed,
                found: self.bytes.len().min(self.end),
            });
        }
        let mut word = [0_u8; N];
        word.copy_from_slice(&self.bytes[self.at..needed]);
        self.at = needed;
        Ok(word)
    }

    fn u16(&mut self) -> Result<u16, ScatterFileError> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, ScatterFileError> {
        self.take().map(u32::from_le_bytes)
    }

    fn i32(&mut self) -> Result<i32, ScatterFileError> {
        self.take().map(i32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, ScatterFileError> {
        self.take().map(u64::from_le_bytes)
    }

    fn f32(&mut self) -> Result<f32, ScatterFileError> {
        self.take().map(f32::from_le_bytes)
    }

    fn f64(&mut self) -> Result<f64, ScatterFileError> {
        self.take().map(f64::from_le_bytes)
    }

    fn name(&mut self, what: &str) -> Result<String, ScatterFileError> {
        let length = usize::from(self.u16()?);
        let needed = self.at + length;
        if needed > self.end {
            return Err(ScatterFileError::Truncated {
                needed,
                found: self.bytes.len().min(self.end),
            });
        }
        let text = std::str::from_utf8(&self.bytes[self.at..needed]).ok();
        self.at = needed;
        match text {
            Some(text) if !text.is_empty() && length <= MAX_NAME_BYTES => Ok(text.to_owned()),
            _ => Err(ScatterFileError::Directory(format!(
                "{what}: a name must be 1..={MAX_NAME_BYTES} bytes of UTF-8"
            ))),
        }
    }
}

/// The payload's planes, whose length [`Opened::read`] has already checked.
struct Planes<'a> {
    payload: &'a [u8],
    at: usize,
}

impl Planes<'_> {
    fn u16(&mut self) -> u16 {
        let word = [self.payload[self.at], self.payload[self.at + 1]];
        self.at += 2;
        u16::from_le_bytes(word)
    }

    fn f32(&mut self) -> f32 {
        let mut word = [0_u8; 4];
        word.copy_from_slice(&self.payload[self.at..self.at + 4]);
        self.at += 4;
        f32::from_le_bytes(word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `SplitMix64` finalizer, as a source of fixed test values in `0.0..1.0`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "53 bits of a hash as a unit fraction"
    )]
    fn unit(n: u64) -> f64 {
        let mut h = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 30;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
        h ^= h >> 31;
        (h >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// The unit normal of ground that slopes `degrees` and faces `heading`.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a unit vector narrows to the f32 an instance holds"
    )]
    fn slope(degrees: f64, heading: f64) -> [f32; 3] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [
            (sin * heading.cos()) as f32,
            cos as f32,
            (sin * heading.sin()) as f32,
        ]
    }

    /// Degrees between two unit vectors.
    fn degrees_between(a: [f32; 3], b: [f32; 3]) -> f32 {
        let dot: f32 = (0..3).map(|i| a[i] * b[i]).sum();
        dot.clamp(-1.0, 1.0).acos().to_degrees()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "test values narrow to the f32 and the u16 an instance holds"
    )]
    fn layer(stratum: u32, id: &str, count: u64, relief: f64) -> ScatterFileLayer {
        let scale_range = [0.6, 1.4];
        let mut points: Vec<ScatterInstance> = (0..count)
            .map(|i| {
                let v = |k: u64| unit(i * 8 + k + u64::from(stratum) * 7919);
                ScatterInstance {
                    position: [
                        ((v(0) - 0.5) * 64.0) as f32,
                        (10.0 + v(1) * relief) as f32,
                        ((v(2) - 0.5) * 64.0) as f32,
                    ],
                    yaw: (v(3) * std::f64::consts::TAU) as f32,
                    scale: (scale_range[0] + (scale_range[1] - scale_range[0]) * v(4)) as f32,
                    rank: v(5) as f32,
                    seed: (i * 40_503 % 65_536) as u16,
                    normal: slope(v(6) * 60.0, v(7) * std::f64::consts::TAU),
                }
            })
            .collect();
        points.sort_by(|a, b| a.rank.total_cmp(&b.rank));
        ScatterFileLayer {
            stratum,
            id: id.into(),
            species: format!("plants/{id}"),
            scale_range,
            points,
        }
    }

    fn file() -> ScatterFile {
        ScatterFile {
            coords: [-3, 2],
            chunk_size: 64.0,
            strata: vec![
                ScatterFileStratum {
                    id: "floor".into(),
                    footprint: 0.25,
                },
                ScatterFileStratum {
                    id: "trees".into(),
                    footprint: 2.5,
                },
            ],
            layers: vec![
                layer(0, "fern", 900, 12.0),
                layer(0, "bare", 0, 0.0),
                layer(1, "pine", 120, 300.0),
            ],
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a quantisation step in metres narrows to f32 to compare"
    )]
    fn assert_close(original: &ScatterFile, decoded: &ScatterFile) {
        assert_eq!(original.coords, decoded.coords);
        assert_eq!(original.chunk_size.to_bits(), decoded.chunk_size.to_bits());
        assert_eq!(original.strata, decoded.strata);
        assert_eq!(original.layers.len(), decoded.layers.len());
        for (a, b) in original.layers.iter().zip(&decoded.layers) {
            assert_eq!(
                (a.stratum, &a.id, &a.species, a.scale_range),
                (b.stratum, &b.id, &b.species, b.scale_range)
            );
            assert_eq!(a.points.len(), b.points.len());
            let step = (original.chunk_size / STEPS) as f32;
            for (p, q) in a.points.iter().zip(&b.points) {
                assert!((p.position[0] - q.position[0]).abs() <= step * 0.51);
                assert!((p.position[2] - q.position[2]).abs() <= step * 0.51);
                assert!((p.position[1] - q.position[1]).abs() <= 0.000_51);
                assert!((p.yaw - q.yaw).abs() <= 0.000_05);
                assert!((p.scale - q.scale).abs() <= 0.000_01);
                assert!((p.rank - q.rank).abs() <= 1.0 / 65_536.0);
                assert_eq!(p.seed, q.seed);
                assert!(degrees_between(p.normal, q.normal) <= 0.6);
            }
            assert!(b.points.windows(2).all(|pair| pair[0].rank <= pair[1].rank));
        }
    }

    #[test]
    fn a_file_round_trips_within_quantisation_in_both_height_modes() {
        let original = file();
        let bytes = original.encode().expect("encodes");
        // The fern layer's 12 m of relief is stored as u16, the pine's 300 m as f32.
        let points = 900 * 16 + 120 * 18;
        let directory = bytes.len() - HEADER_BYTES - points;
        assert!(directory > 0 && directory < 256, "directory is {directory}");
        let decoded = ScatterFile::decode(&bytes).expect("decodes");
        assert_close(&original, &decoded);
        for (a, b) in original.layers[2]
            .points
            .iter()
            .zip(&decoded.layers[2].points)
        {
            assert_eq!(a.position[1].to_bits(), b.position[1].to_bits());
        }
    }

    #[test]
    fn a_normal_round_trips_within_half_a_degree_and_up_is_exact() {
        assert_eq!(encode_normal([0.0, 1.0, 0.0]), [0, 0]);
        assert_eq!(decode_normal([0, 0]), [0.0, 1.0, 0.0]);
        let mut worst = 0.0_f32;
        for step in 0..2000_u64 {
            let normal = slope(unit(step) * 89.0, unit(step + 5000) * std::f64::consts::TAU);
            let back = decode_normal(encode_normal(normal));
            let length: f32 = back.iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!((length - 1.0).abs() < 1.0e-5 && back[1] >= 0.0);
            worst = worst.max(degrees_between(normal, back));
        }
        assert!(worst <= 0.6, "the worst normal is {worst} degrees off");
        // No length, and below the horizon, are stored as something drawable.
        assert_eq!(encode_normal([0.0, 0.0, 0.0]), [0, 0]);
        let under = decode_normal(encode_normal([0.6, -0.8, 0.0]));
        assert!(under[1] >= 0.0 && under[0] > 0.99);
    }

    /// `file` as version 1 wrote it: the same header and directory, and the
    /// planes without the two of the normal.
    fn as_version_one(file: &ScatterFile) -> Vec<u8> {
        let bytes = file.encode().expect("encodes");
        let directory = u32::from_le_bytes(bytes[44..48].try_into().expect("four bytes")) as usize;
        let mut at = HEADER_BYTES + directory;
        let mut out = bytes[..at].to_vec();
        for layer in &file.layers {
            let with = Heights::of(layer).bytes_per_point(2) * layer.points.len();
            let without = Heights::of(layer).bytes_per_point(1) * layer.points.len();
            out.extend_from_slice(&bytes[at..at + without]);
            at += with;
        }
        let payload = (out.len() - HEADER_BYTES - directory) as u64;
        out[12..16].copy_from_slice(&FIRST_VERSION.to_le_bytes());
        out[48..56].copy_from_slice(&payload.to_le_bytes());
        out[56..64].copy_from_slice(&payload.to_le_bytes());
        out
    }

    #[test]
    fn a_version_one_file_decodes_with_every_normal_straight_up() {
        let original = file();
        let old = as_version_one(&original);
        assert_eq!(
            original.encode().expect("encodes").len() - old.len(),
            2 * original.points()
        );
        let decoded = ScatterFile::decode(&old).expect("version 1 decodes");
        let mut upright = original.clone();
        for point in upright.layers.iter_mut().flat_map(|l| l.points.iter_mut()) {
            point.normal = [0.0, 1.0, 0.0];
        }
        assert_close(&upright, &decoded);
        // A point has the id either version gives it: the planes before the
        // normal's are the same bytes.
        let current = ScatterFile::decode(&original.encode().expect("encodes")).expect("decodes");
        for (layer, held) in original.layers.iter().enumerate() {
            for point in 0..held.points.len() {
                assert_eq!(decoded.id(layer, point), current.id(layer, point));
            }
        }
        assert!(
            current.layers[0]
                .points
                .iter()
                .any(|point| point.normal[1] < 0.9),
            "version 2 keeps the slopes"
        );
    }

    #[test]
    fn the_same_file_encodes_to_the_same_bytes() {
        assert_eq!(
            file().encode().expect("encodes"),
            file().encode().expect("encodes")
        );
    }

    #[cfg(feature = "zstd")]
    #[test]
    fn a_compressed_file_decodes_to_what_the_stored_one_does() {
        let original = file();
        let stored = original.encode().expect("encodes");
        let packed = original.encode_zstd(19).expect("compresses");
        assert!(packed.len() < stored.len());
        assert_eq!(packed, compress(&stored, 19).expect("compresses"));
        assert_eq!(compress(&packed, 19).expect("is left alone"), packed);
        assert_eq!(
            ScatterFile::decode(&packed).expect("decodes"),
            ScatterFile::decode(&stored).expect("decodes"),
        );
    }

    /// A compressed file's header may name the most points a file holds over
    /// a payload of a few bytes. Nothing is allocated for them until the
    /// payload has inflated to the length they need, which it has not.
    #[test]
    fn a_header_s_point_count_allocates_nothing_before_its_payload_inflates() {
        let mut empty = file();
        empty.layers.truncate(1);
        empty.layers[0].points.clear();
        let mut bytes = empty.encode().expect("encodes");
        let count_at = bytes.len() - 16;
        let points = u32::try_from(MAX_POINTS).expect("fits");
        bytes[count_at..count_at + 4].copy_from_slice(&points.to_le_bytes());
        // An empty Zstandard frame: the magic, a single-segment header of no
        // content, and one last raw block of no bytes.
        let frame = [0x28, 0xB5, 0x2F, 0xFD, 0x20, 0x00, 0x01, 0x00, 0x00];
        bytes[16..20].copy_from_slice(&Compression::Zstd.scheme().to_le_bytes());
        bytes[48..56].copy_from_slice(&(MAX_POINTS * 16).to_le_bytes());
        bytes[56..64].copy_from_slice(&(frame.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&frame);

        let opened = Opened::read(&bytes).expect("the header and directory are sound");
        assert_eq!(opened.counts, [points as usize]);
        assert_eq!(opened.file.points(), 0, "points wait for the payload");
        assert!(matches!(
            ScatterFile::decode(&bytes),
            Err(ScatterFileError::Decompress(_))
        ));
    }

    #[test]
    fn a_truncated_file_says_how_much_is_missing() {
        let bytes = file().encode().expect("encodes");
        for cut in [13, 40, HEADER_BYTES, HEADER_BYTES + 9, bytes.len() - 1] {
            let err = ScatterFile::decode(&bytes[..cut]).expect_err("is truncated");
            assert!(
                matches!(err, ScatterFileError::Truncated { needed, found } if found == cut && needed > cut),
                "cut at {cut}: {err}"
            );
        }
        let mut longer = bytes;
        longer.push(0);
        assert!(matches!(
            ScatterFile::decode(&longer),
            Err(ScatterFileError::Directory(_))
        ));
    }

    #[test]
    fn another_version_or_identifier_is_refused() {
        let mut bytes = file().encode().expect("encodes");
        bytes[12..16].copy_from_slice(&(VERSION + 1).to_le_bytes());
        assert_eq!(
            ScatterFile::decode(&bytes),
            Err(ScatterFileError::Version { found: VERSION + 1 })
        );
        bytes[1] = b'X';
        assert_eq!(
            ScatterFile::decode(&bytes),
            Err(ScatterFileError::Identifier)
        );
        assert_eq!(
            ScatterFile::decode(b"nope"),
            Err(ScatterFileError::Identifier)
        );

        let mut bytes = file().encode().expect("encodes");
        bytes[16..20].copy_from_slice(&7_u32.to_le_bytes());
        assert_eq!(
            ScatterFile::decode(&bytes),
            Err(ScatterFileError::Compression(7))
        );
    }

    #[test]
    fn encode_names_the_field_it_cannot_store() {
        let path = |file: &ScatterFile| match file.encode() {
            Err(ScatterFileError::Invalid { path, .. }) => path,
            other => panic!("expected an invalid field, got {other:?}"),
        };
        let mut outside = file();
        outside.layers[0].points[4].position[0] = 40.0;
        assert_eq!(path(&outside), "layers[0].points[4].position");

        let mut unordered = file();
        unordered.layers[0].points.swap(0, 899);
        assert_eq!(path(&unordered), "layers[0].points[1].rank");

        let mut scaled = file();
        scaled.layers[2].points[0].scale = 2.0;
        assert_eq!(path(&scaled), "layers[2].points[0].scale");

        let mut flat = file();
        flat.layers[0].points[3].normal = [0.0, 0.0, 0.0];
        assert_eq!(path(&flat), "layers[0].points[3].normal");

        let mut orphan = file();
        orphan.layers[1].stratum = 2;
        assert_eq!(path(&orphan), "layers[1].stratum");

        // 64 m in 65,535 steps moves a point up to 0.5 mm, a tenth of a 5 mm cell.
        let mut fine = file();
        fine.strata[0].footprint = 0.005;
        assert_eq!(path(&fine), "strata[0].footprint");
    }

    #[test]
    fn an_id_is_its_strata_name_and_cell_wherever_the_chunk_lies() {
        let mut file = file();
        file.layers[2].points = vec![ScatterInstance {
            position: [-31.0, 0.0, 31.9],
            scale: 1.0,
            ..ScatterInstance::default()
        }];
        // World X is -31 - 3 * 64 = -223, and Z is 31.9 + 2 * 64 = 159.9.
        assert_eq!(file.cell(2, 0), Some([-90, 63]));
        assert_eq!(file.id(2, 0), Some(ScatterId::new("trees", [-90, 63])));
        assert_ne!(file.id(2, 0), Some(ScatterId::new("floor", [-90, 63])));
        assert_eq!(file.cell(2, 1), None);
        assert_eq!(file.cell(9, 0), None);
    }

    #[test]
    fn a_rebased_file_moves_every_plant_and_keeps_one_a_cell() {
        let file = file();
        // Twenty cells of the floor's and two of the trees' along X, forty and
        // four along Z.
        let offset = [5.0, -2.0, -10.0];
        let moved = file
            .rebased([0, 0], 512.0, offset)
            .expect("a whole number of cells");
        assert_eq!((moved.coords, moved.chunk_size), ([0, 0], 512.0));
        for (l, layer) in file.layers.iter().enumerate() {
            let stratum = &file.strata[layer.stratum as usize];
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a few cells of a test offset"
            )]
            let cells = [
                (offset[0] / stratum.footprint).round() as i64,
                (offset[2] / stratum.footprint).round() as i64,
            ];
            for (p, point) in layer.points.iter().enumerate() {
                let [x, z] = file.world_xz(point);
                let [mx, mz] = moved.world_xz(&moved.layers[l].points[p]);
                assert!((mx - x - offset[0]).abs() < 1e-3 && (mz - z - offset[2]).abs() < 1e-3);
                let lifted = moved.layers[l].points[p].position[1] - point.position[1];
                assert!((f64::from(lifted) - offset[1]).abs() < 1e-3);
                // Placement stands a point in the middle 80 % of its cell; the
                // test's points stand anywhere, so only those are held.
                let inner = |v: f64| (0.1..0.9).contains(&(v / stratum.footprint).rem_euclid(1.0));
                if inner(x) && inner(z) {
                    let [cx, cz] = file.cell(l, p).expect("a cell");
                    assert_eq!(moved.cell(l, p), Some([cx + cells[0], cz + cells[1]]));
                }
            }
        }
        // The moved file writes and reads back as any other.
        let back = ScatterFile::decode(&moved.encode().expect("encodes")).expect("decodes");
        assert_eq!(back.points(), file.points());

        let path = |result: Result<ScatterFile, ScatterFileError>| match result {
            Err(ScatterFileError::Invalid { path, .. }) => path,
            other => panic!("expected a refusal, got {other:?}"),
        };
        // A tenth of a metre is not a whole number of 0.25 m cells.
        assert_eq!(path(file.rebased([0, 0], 512.0, [0.1, 0.0, 0.0])), "offset");
        // The plants stand round world (-192, 128), outside a 256 m chunk at
        // the origin.
        assert!(path(file.rebased([0, 0], 256.0, [0.0; 3])).ends_with(".position"));
    }
}
