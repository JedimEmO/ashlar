//! The baked `.strands` v2 strand set: every layer a definition grows, quantized
//! to 20 bytes per strand in columnar planes with optional Zstandard supercompression.
//!
//! [`write()`] takes the sets a definition grows and answers the stored v2 bytes
//! (20 B/strand, 4.6× smaller than raw `f32` records). `compress()` (behind the
//! `zstd` feature) supercompresses the columnar payload with Zstandard (`Compression::Zstd`),
//! while [`read()`] transparently decodes both stored and Zstandard-compressed v2
//! files in pure Rust via `ruzstd`. [`inspect()`] reads the header and directory
//! alone without decompressing or decoding a single strand.
//!
//! ```
//! use ashlar_strands::{Strand, StrandSet, StrandShape, file};
//!
//! let set = StrandSet::new(
//!     "blades".to_owned(),
//!     vec![Strand { root: [0.25, 0.75], rank: 0.5, length: 0.1, width: 0.003, ..Default::default() }],
//!     [64, 64],
//!     StrandShape::default(),
//! );
//! let bytes = file::write(std::slice::from_ref(&set))?;
//!
//! // The shallow read, which is what a startup preflight makes.
//! let info = file::inspect(&bytes)?;
//! assert_eq!(info.version, file::VERSION);
//! assert_eq!(info.layers[0].layer, "blades");
//! assert_eq!(info.layers[0].strands, 1);
//!
//! // Single-strand endpoints round-trip bit-for-bit, and any quantized set is
//! // idempotent on re-write.
//! assert_eq!(file::read(&bytes)?, vec![set]);
//! # Ok::<(), file::StrandFileError>(())
//! ```

use std::io::Read;

use crate::{FLOATS_PER_STRAND, MAX_SEGMENTS, Strand, StrandProfile, StrandSet, StrandShape};

/// The twelve bytes every baked strand set starts with.
pub const IDENTIFIER: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'S', b'T', b'R', b'D', 0x0D, 0x0A, 0x1A, 0x0A,
];

/// Format version 2: 20-byte columnar quantized strands with Stored (`0`) and
/// Zstandard (`1`) payload compression.
pub const VERSION: u32 = 2;

/// Uncompressed payload bytes per strand in `.strands` v2:
/// six `u16` columnar planes (`root_u`, `root_v`, `rank`, `clump_id`,
/// `root_color`, `tip_color` = 12 B) plus one `u64` packed attribute plane (8 B).
pub const BYTES_PER_STRAND: usize = 20;

/// Fixed 64-byte header preceding the layer directory.
pub const HEADER_BYTES: usize = 64;

/// One 144-byte directory entry per layer (48-byte metadata + 24 `f32` quantization bounds).
const ENTRY_BYTES: usize = 144;

/// Maximum number of strand layers one file may declare.
pub const MAX_LAYERS: usize = 64;

/// Maximum UTF-8 byte length of a layer name.
pub const MAX_NAME_BYTES: usize = 256;

/// Maximum scatter lattice count per axis.
pub const MAX_LATTICE: u32 = 4096;

/// Hard upper bound on uncompressed strand count (`16M` strands = `320 MB`) so
/// untrusted headers cannot trigger unbounded allocations.
const MAX_TOTAL_STRANDS: u64 = 16_777_216;

/// How the columnar quantized payload is stored on disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Compression {
    /// Uncompressed 20-byte columnar planes (`scheme = 0`).
    #[default]
    Stored,
    /// Zstandard-compressed 20-byte columnar planes (`scheme = 1`).
    Zstd,
}

impl Compression {
    /// Header scheme code.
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

/// Why a baked strand set could not be written, compressed, or decoded.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StrandFileError {
    /// The bytes do not begin with [`IDENTIFIER`].
    #[error("not a baked strand set: it does not begin with the ashlar strand identifier")]
    Identifier,
    /// A version this build does not read.
    #[error("strand set version {found}, and this build reads version {VERSION}")]
    Version {
        /// Version number found in the header.
        found: u32,
    },
    /// A supercompression scheme this build does not read.
    #[error(
        "strand set compression scheme {0}, and this build reads schemes 0 (stored) and 1 (zstd)"
    )]
    Compression(u32),
    /// Zstandard stream failed to decode or encode, or decoded to the wrong byte length.
    #[error("strand set zstd payload: {0}")]
    Decompress(String),
    /// The file ends before something its own header or directory named.
    #[error("truncated strand set: {needed} bytes are named and the file is {found}")]
    Truncated {
        /// Furthest byte offset claimed by the header or directory.
        needed: usize,
        /// Actual file byte length.
        found: usize,
    },
    /// More layers than [`MAX_LAYERS`], or none at all.
    #[error("strand set holds {found} layers, and a file holds 1..={MAX_LAYERS}")]
    Layers {
        /// Layer count declared in the header.
        found: usize,
    },
    /// A layer name that is empty, too long, or not UTF-8.
    #[error("layer {index}: {reason}")]
    Name {
        /// Layer index in directory order.
        index: usize,
        /// Reason the name was rejected.
        reason: String,
    },
    /// A shape constant or quantization range outside what a layer may declare.
    #[error("layer {layer:?}: {reason}")]
    Shape {
        /// Layer name.
        layer: String,
        /// Reason the shape was rejected.
        reason: String,
    },
    /// A strand carrying a value no scatter produces.
    #[error("layer {layer:?}, strand {strand}: {reason}")]
    Strand {
        /// Layer name.
        layer: String,
        /// Strand index in rank order.
        strand: usize,
        /// Reason the strand was rejected.
        reason: String,
    },
    /// The directory's offsets or counts do not match the header.
    #[error("strand set directory: {0}")]
    Directory(String),
}

/// Header + directory summary of one layer without decoding its strands.
#[derive(Clone, Debug, PartialEq)]
pub struct StrandLayerInfo {
    /// Layer name as declared by the material graph.
    pub layer: String,
    /// Number of strands in this layer.
    pub strands: u32,
    /// Scatter lattice dimensions `[u, v]`.
    pub count: [u32; 2],
    /// Layer-wide profile and curve constants.
    pub shape: StrandShape,
}

/// Header + directory summary of a `.strands` v2 file.
#[derive(Clone, Debug, PartialEq)]
pub struct StrandFileInfo {
    /// Format version (`2`).
    pub version: u32,
    /// Payload storage scheme (`Stored` or `Zstd`).
    pub compression: Compression,
    /// Layers in directory order.
    pub layers: Vec<StrandLayerInfo>,
}

impl StrandFileInfo {
    /// Total strand count across all layers.
    #[must_use]
    pub fn strands(&self) -> u64 {
        self.layers
            .iter()
            .map(|layer| u64::from(layer.strands))
            .sum()
    }

    /// Whether the file holds a layer named `layer`.
    #[must_use]
    pub fn holds(&self, layer: &str) -> bool {
        self.layers.iter().any(|entry| entry.layer == layer)
    }
}

/// Per-layer scalar quantization endpoints stored in each directory entry (`24 × f32 = 96 B`).
#[derive(Clone, Copy, Debug)]
struct LayerBounds {
    root_u: [f32; 2],
    root_v: [f32; 2],
    rank: [f32; 2],
    phase: [f32; 2],
    length: [f32; 2],
    width: [f32; 2],
    lean: [f32; 2],
    bend: [f32; 2],
    facing: [f32; 2],
    roughness: [f32; 2],
    max_color: f32,
    max_height_offset: f32,
    max_clump_distance: f32,
    max_clump_pull: f32,
}

impl LayerBounds {
    fn of(strands: &[Strand]) -> Self {
        if strands.is_empty() {
            return Self {
                root_u: [0.0, 0.0],
                root_v: [0.0, 0.0],
                rank: [0.0, 0.0],
                phase: [0.0, 0.0],
                length: [0.0, 0.0],
                width: [0.0, 0.0],
                lean: [0.0, 0.0],
                bend: [0.0, 0.0],
                facing: [0.0, 0.0],
                roughness: [0.0, 0.0],
                max_color: 0.0,
                max_height_offset: 0.0,
                max_clump_distance: 0.0,
                max_clump_pull: 0.0,
            };
        }
        let range = |f: fn(&Strand) -> f32| -> [f32; 2] {
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for s in strands {
                let v = f(s);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            [lo, hi]
        };
        let mut max_color = 0.0_f32;
        let mut max_height_offset = 0.0_f32;
        let mut max_clump_distance = 0.0_f32;
        let mut max_clump_pull = 0.0_f32;
        for s in strands {
            for c in s.root_color.into_iter().chain(s.tip_color) {
                max_color = max_color.max(c.max(0.0));
            }
            max_height_offset = max_height_offset.max(s.height_offset.max(0.0));
            max_clump_distance = max_clump_distance.max(s.clump_distance.max(0.0));
            max_clump_pull = max_clump_pull
                .max(s.clump_pull[0].abs())
                .max(s.clump_pull[1].abs());
        }
        Self {
            root_u: range(|s| s.root[0]),
            root_v: range(|s| s.root[1]),
            rank: range(|s| s.rank),
            phase: range(|s| s.phase),
            length: range(|s| s.length),
            width: range(|s| s.width),
            lean: range(|s| s.lean),
            bend: range(|s| s.bend),
            facing: range(|s| s.facing),
            roughness: range(|s| s.roughness),
            max_color,
            max_height_offset,
            max_clump_distance,
            max_clump_pull,
        }
    }

    fn write_to(&self, writer: &mut Writer<'_>) {
        for pair in [
            self.root_u,
            self.root_v,
            self.rank,
            self.phase,
            self.length,
            self.width,
            self.lean,
            self.bend,
            self.facing,
            self.roughness,
        ] {
            writer.f32(pair[0]);
            writer.f32(pair[1]);
        }
        writer.f32(self.max_color);
        writer.f32(self.max_height_offset);
        writer.f32(self.max_clump_distance);
        writer.f32(self.max_clump_pull);
    }

    fn read_from(reader: &mut Reader<'_>, layer: &str) -> Result<Self, StrandFileError> {
        let mut pair = || [reader.f32(), reader.f32()];
        let bounds = Self {
            root_u: pair(),
            root_v: pair(),
            rank: pair(),
            phase: pair(),
            length: pair(),
            width: pair(),
            lean: pair(),
            bend: pair(),
            facing: pair(),
            roughness: pair(),
            max_color: reader.f32(),
            max_height_offset: reader.f32(),
            max_clump_distance: reader.f32(),
            max_clump_pull: reader.f32(),
        };
        let bad = |reason: String| {
            Err(StrandFileError::Shape {
                layer: layer.to_owned(),
                reason,
            })
        };
        for (name, [lo, hi]) in [
            ("root_u", bounds.root_u),
            ("root_v", bounds.root_v),
            ("rank", bounds.rank),
            ("phase", bounds.phase),
            ("length", bounds.length),
            ("width", bounds.width),
            ("lean", bounds.lean),
            ("bend", bounds.bend),
            ("facing", bounds.facing),
            ("roughness", bounds.roughness),
        ] {
            if !lo.is_finite() || !hi.is_finite() || lo > hi {
                return bad(format!(
                    "invalid quantization bounds [{lo}, {hi}] for {name}"
                ));
            }
        }
        for (name, hi) in [
            ("max_color", bounds.max_color),
            ("max_height_offset", bounds.max_height_offset),
            ("max_clump_distance", bounds.max_clump_distance),
            ("max_clump_pull", bounds.max_clump_pull),
        ] {
            if !hi.is_finite() || hi < 0.0 {
                return bad(format!("invalid quantization bound {hi} for {name}"));
            }
        }
        if bounds.rank[0] < 0.0 || bounds.rank[1] > 1.0 {
            return bad(format!(
                "rank bounds [{}, {}] outside 0..=1",
                bounds.rank[0], bounds.rank[1]
            ));
        }
        if bounds.length[0] < 0.0 || bounds.width[0] < 0.0 {
            return bad("negative length or width bound".to_owned());
        }
        Ok(bounds)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "clamped normalized scalar mapped onto integer quantization lattice 0..=q_max"
)]
#[inline]
fn quant_range(v: f32, q_max: u32, lo: f32, hi: f32) -> u32 {
    let span = hi - lo;
    if span <= 0.0 {
        return 0;
    }
    let t = ((v - lo) / span).clamp(0.0, 1.0);
    (t * (q_max as f32)).round() as u32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "q_max <= 65535 fits losslessly in f32 mantissa"
)]
#[inline]
fn dequant_range(q: u32, q_max: u32, lo: f32, hi: f32) -> f32 {
    if q == 0 || (hi - lo).abs() <= f32::EPSILON {
        lo
    } else if q >= q_max {
        hi
    } else {
        lo + (q as f32 / q_max as f32) * (hi - lo)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "perceptual sqrt RGB565 channel codes clamped to 5/6-bit integer ranges"
)]
#[inline]
fn pack_rgb565(rgb: [f32; 3], max_color: f32) -> u16 {
    if max_color <= 0.0 {
        return 0;
    }
    let enc = |c: f32, q_max: u16| -> u16 {
        if c <= 0.0 {
            0
        } else if c >= max_color {
            q_max
        } else {
            let s = (c / max_color).clamp(0.0, 1.0).sqrt();
            (s * f32::from(q_max)).round() as u16
        }
    };
    let r = enc(rgb[0], 31);
    let g = enc(rgb[1], 63);
    let b = enc(rgb[2], 31);
    (r << 11) | (g << 5) | b
}

#[inline]
fn unpack_rgb565(packed: u16, max_color: f32) -> [f32; 3] {
    if packed == 0 || max_color <= 0.0 {
        return [0.0; 3];
    }
    let dec = |q: u16, q_max: u16| -> f32 {
        if q == 0 {
            0.0
        } else if q >= q_max {
            max_color
        } else {
            let s = f32::from(q) / f32::from(q_max);
            s * s * max_color
        }
    };
    [
        dec((packed >> 11) & 31, 31),
        dec((packed >> 5) & 63, 63),
        dec(packed & 31, 31),
    ]
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "angle mapped into 1..=255 or 0 for upright"
)]
#[inline]
fn pack_direction(dir: [f32; 2]) -> u8 {
    let len2 = dir[0] * dir[0] + dir[1] * dir[1];
    if len2 < 0.25 {
        return 0;
    }
    let angle = dir[1].atan2(dir[0]).rem_euclid(std::f32::consts::TAU);
    let step = ((angle / std::f32::consts::TAU) * 255.0).round() as u32 % 255;
    (step + 1) as u8
}

#[inline]
fn unpack_direction(code: u8) -> [f32; 2] {
    if code == 0 {
        return [0.0, 0.0];
    }
    let angle = (f32::from(code - 1) / 255.0) * std::f32::consts::TAU;
    let (s, c) = angle.sin_cos();
    [c, s]
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clump_id in (0, 1] mapped to 1..=65535"
)]
#[inline]
fn pack_clump_id(id: f32) -> u16 {
    if id <= 0.0 {
        0
    } else {
        ((id.clamp(0.0, 1.0) * 65535.0).round() as u16).max(1)
    }
}

#[inline]
fn unpack_clump_id(q: u16) -> f32 {
    if q == 0 { 0.0 } else { f32::from(q) / 65535.0 }
}

#[inline]
fn pack_sym5(v: f32, max_abs: f32) -> u64 {
    if max_abs <= 0.0 {
        return 15;
    }
    u64::from(quant_range(v, 30, -max_abs, max_abs))
}

#[inline]
fn unpack_sym5(q: u64, max_abs: f32) -> f32 {
    if max_abs <= 0.0 || q == 15 {
        0.0
    } else {
        dequant_range(u32::try_from(q).unwrap_or(15), 30, -max_abs, max_abs)
    }
}

#[inline]
fn pack_attrs(strand: &Strand, b: &LayerBounds) -> u64 {
    let length_q = u64::from(quant_range(strand.length, 255, b.length[0], b.length[1]));
    let wid_q = u64::from(quant_range(strand.width, 63, b.width[0], b.width[1]));
    let dir_q = u64::from(pack_direction(strand.direction));
    let lean_q = u64::from(quant_range(strand.lean, 31, b.lean[0], b.lean[1]));
    let bend_q = u64::from(quant_range(strand.bend, 31, b.bend[0], b.bend[1]));
    let face_q = u64::from(quant_range(strand.facing, 31, b.facing[0], b.facing[1]));
    let phase_q = u64::from(quant_range(strand.phase, 31, b.phase[0], b.phase[1]));
    let rough_q = u64::from(quant_range(
        strand.roughness,
        15,
        b.roughness[0],
        b.roughness[1],
    ));
    let hoff_q = u64::from(quant_range(
        strand.height_offset,
        15,
        0.0,
        b.max_height_offset,
    ));
    let cdist_q = u64::from(quant_range(
        strand.clump_distance,
        15,
        0.0,
        b.max_clump_distance,
    ));
    let pull_u = pack_sym5(strand.clump_pull[0], b.max_clump_pull);
    let pull_v = pack_sym5(strand.clump_pull[1], b.max_clump_pull);

    length_q
        | (wid_q << 8)
        | (dir_q << 14)
        | (lean_q << 22)
        | (bend_q << 27)
        | (face_q << 32)
        | (phase_q << 37)
        | (rough_q << 42)
        | (hoff_q << 46)
        | (cdist_q << 50)
        | (pull_u << 54)
        | (pull_v << 59)
}

#[inline]
fn unpack_attrs(word: u64, strand: &mut Strand, b: &LayerBounds) {
    let length_q = (word & 0xFF) as u32;
    let wid_q = ((word >> 8) & 0x3F) as u32;
    let dir_q = ((word >> 14) & 0xFF) as u8;
    let lean_q = ((word >> 22) & 0x1F) as u32;
    let bend_q = ((word >> 27) & 0x1F) as u32;
    let face_q = ((word >> 32) & 0x1F) as u32;
    let phase_q = ((word >> 37) & 0x1F) as u32;
    let rough_q = ((word >> 42) & 0x0F) as u32;
    let hoff_q = ((word >> 46) & 0x0F) as u32;
    let cdist_q = ((word >> 50) & 0x0F) as u32;
    let pull_u = (word >> 54) & 0x1F;
    let pull_v = (word >> 59) & 0x1F;

    strand.length = dequant_range(length_q, 255, b.length[0], b.length[1]);
    strand.width = dequant_range(wid_q, 63, b.width[0], b.width[1]);
    strand.direction = unpack_direction(dir_q);
    strand.lean = dequant_range(lean_q, 31, b.lean[0], b.lean[1]);
    strand.bend = dequant_range(bend_q, 31, b.bend[0], b.bend[1]);
    strand.facing = dequant_range(face_q, 31, b.facing[0], b.facing[1]);
    strand.phase = dequant_range(phase_q, 31, b.phase[0], b.phase[1]);
    strand.roughness = dequant_range(rough_q, 15, b.roughness[0], b.roughness[1]);
    strand.height_offset = dequant_range(hoff_q, 15, 0.0, b.max_height_offset);
    strand.clump_distance = dequant_range(cdist_q, 15, 0.0, b.max_clump_distance);
    strand.clump_pull = [
        unpack_sym5(pull_u, b.max_clump_pull),
        unpack_sym5(pull_v, b.max_clump_pull),
    ];
}

/// Write every layer of one definition as a `.strands` v2 container (`Compression::Stored`,
/// 20 bytes per strand).
///
/// # Errors
///
/// Returns [`StrandFileError`] if `sets` is empty or exceeds [`MAX_LAYERS`], or if any
/// layer name, shape constant, or strand field fails validation.
#[expect(
    clippy::cast_possible_truncation,
    reason = "quantized u16 codes are bounded to 0..=65535"
)]
pub fn write(sets: &[StrandSet]) -> Result<Vec<u8>, StrandFileError> {
    if sets.is_empty() || sets.len() > MAX_LAYERS {
        return Err(StrandFileError::Layers { found: sets.len() });
    }
    for set in sets {
        check_set(set)?;
    }

    let directory_at = HEADER_BYTES;
    let names_at = directory_at + sets.len() * ENTRY_BYTES;
    let mut names = Vec::new();
    let mut name_spans = Vec::with_capacity(sets.len());
    for set in sets {
        let at = names_at + names.len();
        names.extend_from_slice(set.layer().as_bytes());
        name_spans.push((at, set.layer().len()));
    }
    let payload_at = (names_at + names.len()).next_multiple_of(16);

    let mut layer_bounds = Vec::with_capacity(sets.len());
    let mut uncompressed_offsets = Vec::with_capacity(sets.len());
    let mut uncompressed_bytes = 0_usize;
    for set in sets {
        layer_bounds.push(LayerBounds::of(set.strands()));
        uncompressed_offsets.push(uncompressed_bytes);
        uncompressed_bytes += set.len() * BYTES_PER_STRAND;
    }

    let total_bytes = payload_at + uncompressed_bytes;
    let mut file = vec![0_u8; total_bytes];
    file[..IDENTIFIER.len()].copy_from_slice(&IDENTIFIER);
    let mut header = Writer::new(&mut file[IDENTIFIER.len()..HEADER_BYTES]);
    header.u32(VERSION);
    header.u32(Compression::Stored.scheme());
    header.u32(count(sets.len()));
    header.u32(count(sets.iter().map(StrandSet::len).sum::<usize>()));
    header.u32(0); // 8-byte alignment pad
    header.u64(directory_at as u64);
    header.u64(payload_at as u64);
    header.u64(uncompressed_bytes as u64);
    header.u64(uncompressed_bytes as u64);

    let mut directory = Writer::new(&mut file[directory_at..names_at]);
    for (index, set) in sets.iter().enumerate() {
        let shape = set.shape();
        directory.u32(count(name_spans[index].0));
        directory.u32(count(name_spans[index].1));
        directory.u32(count(set.len()));
        directory.u32(set.count()[0]);
        directory.u32(set.count()[1]);
        directory.u32(profile_code(shape.profile));
        directory.u32(shape.segments);
        directory.f32(shape.taper);
        directory.f32(shape.root_occlusion);
        directory.f32(shape.midpoint);
        directory.u64(uncompressed_offsets[index] as u64);
        layer_bounds[index].write_to(&mut directory);
    }
    file[names_at..names_at + names.len()].copy_from_slice(&names);

    for (index, set) in sets.iter().enumerate() {
        let at = payload_at + uncompressed_offsets[index];
        let span = set.len() * BYTES_PER_STRAND;
        let b = &layer_bounds[index];
        let mut lanes = Writer::new(&mut file[at..at + span]);
        for s in set.strands() {
            lanes.u16(quant_range(s.root[0], 65535, b.root_u[0], b.root_u[1]) as u16);
        }
        for s in set.strands() {
            lanes.u16(quant_range(s.root[1], 65535, b.root_v[0], b.root_v[1]) as u16);
        }
        for s in set.strands() {
            lanes.u16(quant_range(s.rank, 65535, b.rank[0], b.rank[1]) as u16);
        }
        for s in set.strands() {
            lanes.u16(pack_clump_id(s.clump_id));
        }
        for s in set.strands() {
            lanes.u16(pack_rgb565(s.root_color, b.max_color));
        }
        for s in set.strands() {
            lanes.u16(pack_rgb565(s.tip_color, b.max_color));
        }
        for s in set.strands() {
            lanes.u64(pack_attrs(s, b));
        }
    }
    Ok(file)
}

/// Zstandard-compress an already encoded `.strands` v2 container at `level`
/// (`Compression::Zstd`), keeping its header and layer directory uncompressed so
/// [`inspect()`] remains zero-decompression.
///
/// # Errors
///
/// Returns [`StrandFileError`] if `stored` is not a valid `.strands` v2 container or
/// if Zstandard compression fails.
#[cfg(feature = "zstd")]
pub fn compress(stored: &[u8], level: i32) -> Result<Vec<u8>, StrandFileError> {
    let parsed = opened(stored)?;
    if parsed.info.compression == Compression::Zstd {
        return Ok(stored.to_vec());
    }
    let raw_payload = &stored[parsed.payload_at..parsed.payload_end];
    let compressed = zstd::bulk::compress(raw_payload, level)
        .map_err(|err| StrandFileError::Decompress(err.to_string()))?;

    let mut out = Vec::with_capacity(parsed.payload_at + compressed.len());
    out.extend_from_slice(&stored[..parsed.payload_at]);
    out.extend_from_slice(&compressed);
    out[16..20].copy_from_slice(&Compression::Zstd.scheme().to_le_bytes());
    out[48..56].copy_from_slice(&(compressed.len() as u64).to_le_bytes());
    Ok(out)
}

/// Write `sets` directly with Zstandard payload supercompression (`Compression::Zstd`).
///
/// # Errors
///
/// Returns [`StrandFileError`] if validation or Zstandard compression fails.
#[cfg(feature = "zstd")]
pub fn write_zstd(sets: &[StrandSet], level: i32) -> Result<Vec<u8>, StrandFileError> {
    let stored = write(sets)?;
    compress(&stored, level)
}

/// Read a baked strand set's header and directory without decoding or
/// decompressing its strands.
///
/// # Errors
///
/// Returns [`StrandFileError`] if the identifier, version, compression scheme,
/// or directory bounds are invalid.
pub fn inspect(bytes: &[u8]) -> Result<StrandFileInfo, StrandFileError> {
    Ok(opened(bytes)?.info)
}

/// Read every layer of a baked `.strands` v2 container (`Stored` or `Zstd`).
///
/// # Errors
///
/// Returns [`StrandFileError`] if the container header, directory, Zstandard
/// stream, or decoded strand invariants fail validation.
pub fn read(bytes: &[u8]) -> Result<Vec<StrandSet>, StrandFileError> {
    let parsed = opened(bytes)?;
    let raw_slice = &bytes[parsed.payload_at..parsed.payload_end];
    let decompressed_buf: Vec<u8>;
    let payload: &[u8] = match parsed.info.compression {
        Compression::Stored => raw_slice,
        Compression::Zstd => {
            let mut decoder = ruzstd::decoding::StreamingDecoder::new(raw_slice)
                .map_err(|err| StrandFileError::Decompress(err.to_string()))?;
            let mut out = Vec::with_capacity(parsed.uncompressed_bytes);
            decoder
                .by_ref()
                .take((parsed.uncompressed_bytes as u64).saturating_add(1))
                .read_to_end(&mut out)
                .map_err(|err| StrandFileError::Decompress(err.to_string()))?;
            if out.len() != parsed.uncompressed_bytes {
                return Err(StrandFileError::Decompress(format!(
                    "expected {} uncompressed payload bytes, decoded {}",
                    parsed.uncompressed_bytes,
                    out.len()
                )));
            }
            decompressed_buf = out;
            &decompressed_buf
        }
    };

    let mut sets = Vec::with_capacity(parsed.info.layers.len());
    for ((entry, at), bounds) in parsed
        .info
        .layers
        .iter()
        .zip(parsed.spans)
        .zip(parsed.bounds)
    {
        let strands = entry.strands as usize;
        let span = strands * BYTES_PER_STRAND;
        let mut built = vec![Strand::default(); strands];
        let mut lanes = Reader::new(&payload[at..at + span]);
        for s in &mut built {
            s.root[0] = dequant_range(
                u32::from(lanes.u16()),
                65535,
                bounds.root_u[0],
                bounds.root_u[1],
            );
        }
        for s in &mut built {
            s.root[1] = dequant_range(
                u32::from(lanes.root_u16()),
                65535,
                bounds.root_v[0],
                bounds.root_v[1],
            );
        }
        for s in &mut built {
            s.rank = dequant_range(
                u32::from(lanes.u16()),
                65535,
                bounds.rank[0],
                bounds.rank[1],
            );
        }
        for s in &mut built {
            s.clump_id = unpack_clump_id(lanes.u16());
        }
        for s in &mut built {
            s.root_color = unpack_rgb565(lanes.u16(), bounds.max_color);
        }
        for s in &mut built {
            s.tip_color = unpack_rgb565(lanes.u16(), bounds.max_color);
        }
        for s in &mut built {
            unpack_attrs(lanes.u64(), s, &bounds);
        }
        for (index, strand) in built.iter().enumerate() {
            check_strand(strand, &entry.layer, index)?;
        }
        sets.push(StrandSet::new(
            entry.layer.clone(),
            built,
            entry.count,
            entry.shape,
        ));
    }
    Ok(sets)
}

struct Opened {
    info: StrandFileInfo,
    payload_at: usize,
    payload_end: usize,
    uncompressed_bytes: usize,
    spans: Vec<usize>,
    bounds: Vec<LayerBounds>,
}

#[expect(
    clippy::too_many_lines,
    reason = "validates the header, directory entries, quantization bounds, and payload spans in one sequential pass"
)]
fn opened(bytes: &[u8]) -> Result<Opened, StrandFileError> {
    let head = IDENTIFIER.len().min(bytes.len());
    if bytes[..head] != IDENTIFIER[..head] {
        return Err(StrandFileError::Identifier);
    }
    fits(HEADER_BYTES, bytes.len())?;
    let mut header = Reader::new(&bytes[IDENTIFIER.len()..HEADER_BYTES]);
    let version = header.u32();
    if version != VERSION {
        return Err(StrandFileError::Version { found: version });
    }
    let scheme = header.u32();
    let Some(compression) = Compression::of(scheme) else {
        return Err(StrandFileError::Compression(scheme));
    };
    let layers = header.u32() as usize;
    let declared_strands = u64::from(header.u32());
    let _reserved = header.u32();
    let directory_at = offset(header.u64());
    let payload_at = offset(header.u64());
    let payload_bytes = offset(header.u64());
    let uncompressed_bytes = offset(header.u64());

    if layers == 0 || layers > MAX_LAYERS {
        return Err(StrandFileError::Layers { found: layers });
    }
    if declared_strands > MAX_TOTAL_STRANDS {
        return Err(StrandFileError::Directory(format!(
            "header declares {declared_strands} strands, exceeding safety limit {MAX_TOTAL_STRANDS}"
        )));
    }
    let directory_end = directory_at.saturating_add(layers * ENTRY_BYTES);
    fits(directory_end, bytes.len())?;
    if payload_at < directory_end {
        return Err(StrandFileError::Directory(format!(
            "payload offset {payload_at} overlaps header/directory ending at {directory_end}"
        )));
    }
    let payload_end = payload_at.saturating_add(payload_bytes);
    fits(payload_end, bytes.len())?;

    let expected_uncompressed = offset(declared_strands.saturating_mul(BYTES_PER_STRAND as u64));
    if uncompressed_bytes != expected_uncompressed {
        return Err(StrandFileError::Directory(format!(
            "header declares {uncompressed_bytes} uncompressed bytes, expected {expected_uncompressed}"
        )));
    }
    if compression == Compression::Stored && payload_bytes != uncompressed_bytes {
        return Err(StrandFileError::Directory(format!(
            "stored payload claims {payload_bytes} bytes on disk for {uncompressed_bytes} uncompressed bytes"
        )));
    }

    let mut entries = Vec::with_capacity(layers);
    let mut spans = Vec::with_capacity(layers);
    let mut bounds_list = Vec::with_capacity(layers);
    let mut total = 0_u64;
    let mut directory = Reader::new(&bytes[directory_at..directory_end]);
    for index in 0..layers {
        let name_at = directory.u32() as usize;
        let name_bytes = directory.u32() as usize;
        let strands = directory.u32();
        let count = [directory.u32(), directory.u32()];
        let profile = directory.u32();
        let segments = directory.u32();
        let taper = directory.f32();
        let root_occlusion = directory.f32();
        let midpoint = directory.f32();
        let at = offset(directory.u64());

        let name_end = name_at.saturating_add(name_bytes);
        fits(name_end, bytes.len())?;
        if name_at < directory_end || name_end > payload_at {
            return Err(StrandFileError::Directory(format!(
                "layer {index} name bytes {name_at}..{name_end} fall outside name block {directory_end}..{payload_at}"
            )));
        }
        if name_bytes == 0 || name_bytes > MAX_NAME_BYTES {
            return Err(StrandFileError::Name {
                index,
                reason: format!("a layer name is 1..={MAX_NAME_BYTES} bytes, not {name_bytes}"),
            });
        }
        let layer = std::str::from_utf8(&bytes[name_at..name_end])
            .map_err(|error| StrandFileError::Name {
                index,
                reason: format!("a layer name is UTF-8: {error}"),
            })?
            .to_owned();

        let bounds = LayerBounds::read_from(&mut directory, &layer)?;

        let Some(profile) = profile_of(profile) else {
            return Err(StrandFileError::Shape {
                layer,
                reason: format!("profile {profile}, and a strand is a blade (0) or a fibre (1)"),
            });
        };
        let shape = StrandShape {
            profile,
            segments,
            taper,
            root_occlusion,
            midpoint,
        };
        check_shape(&layer, count, shape)?;

        let span = (strands as usize).saturating_mul(BYTES_PER_STRAND);
        let end = at.saturating_add(span);
        if end > uncompressed_bytes {
            return Err(StrandFileError::Directory(format!(
                "layer {layer:?} claims uncompressed bytes {at}..{end}, outside 0..{uncompressed_bytes}"
            )));
        }
        total += u64::from(strands);
        spans.push(at);
        bounds_list.push(bounds);
        entries.push(StrandLayerInfo {
            layer,
            strands,
            count,
            shape,
        });
    }
    if total != declared_strands {
        return Err(StrandFileError::Directory(format!(
            "the header declares {declared_strands} strands and the layers come to {total}"
        )));
    }
    Ok(Opened {
        info: StrandFileInfo {
            version,
            compression,
            layers: entries,
        },
        payload_at,
        payload_end,
        uncompressed_bytes,
        spans,
        bounds: bounds_list,
    })
}

fn fits(needed: usize, found: usize) -> Result<(), StrandFileError> {
    if needed > found {
        return Err(StrandFileError::Truncated { needed, found });
    }
    Ok(())
}

fn check_set(set: &StrandSet) -> Result<(), StrandFileError> {
    let layer = set.layer();
    if layer.is_empty() || layer.len() > MAX_NAME_BYTES {
        return Err(StrandFileError::Name {
            index: 0,
            reason: format!(
                "a layer name is 1..={MAX_NAME_BYTES} bytes, and {layer:?} is {}",
                layer.len()
            ),
        });
    }
    check_shape(layer, set.count(), set.shape())?;
    for (index, strand) in set.strands().iter().enumerate() {
        check_strand(strand, layer, index)?;
    }
    Ok(())
}

fn check_shape(layer: &str, count: [u32; 2], shape: StrandShape) -> Result<(), StrandFileError> {
    let refuse = |reason: String| {
        Err(StrandFileError::Shape {
            layer: layer.to_owned(),
            reason,
        })
    };
    if shape.segments == 0 || shape.segments > MAX_SEGMENTS {
        return refuse(format!(
            "{} segments, and a strand is built from 1..={MAX_SEGMENTS}",
            shape.segments
        ));
    }
    for (what, value) in [
        ("taper", shape.taper),
        ("root_occlusion", shape.root_occlusion),
        ("midpoint", shape.midpoint),
    ] {
        if !value.is_finite() {
            return refuse(format!("{what} is {value}, which is not a number"));
        }
    }
    for (axis, value) in count.iter().enumerate() {
        if *value > MAX_LATTICE {
            return refuse(format!(
                "a lattice of {value} cells on axis {axis}, and a repeat carries at most \
                 {MAX_LATTICE}"
            ));
        }
    }
    Ok(())
}

fn check_strand(strand: &Strand, layer: &str, index: usize) -> Result<(), StrandFileError> {
    let refuse = |reason: String| {
        Err(StrandFileError::Strand {
            layer: layer.to_owned(),
            strand: index,
            reason,
        })
    };
    for (field, value) in fields(strand).into_iter().enumerate() {
        if !value.is_finite() {
            return refuse(format!(
                "field {field} is {value}; a strand with a non-finite number in it breaks bounds"
            ));
        }
    }
    if !(0.0..=1.0).contains(&strand.rank) {
        return refuse(format!(
            "a rank of {}, and a rank is in 0..=1 because a level of detail is a prefix of the \
             set sorted by it",
            strand.rank
        ));
    }
    for (what, value) in [
        ("length", strand.length),
        ("width", strand.width),
        ("height_offset", strand.height_offset),
    ] {
        if value < 0.0 {
            return refuse(format!(
                "a {what} of {value}, which turns the curve inside out"
            ));
        }
    }
    Ok(())
}

fn fields(strand: &Strand) -> [f32; FLOATS_PER_STRAND] {
    [
        strand.root[0],
        strand.root[1],
        strand.rank,
        strand.phase,
        strand.length,
        strand.width,
        strand.direction[0],
        strand.direction[1],
        strand.lean,
        strand.bend,
        strand.root_color[0],
        strand.root_color[1],
        strand.root_color[2],
        strand.tip_color[0],
        strand.tip_color[1],
        strand.tip_color[2],
        strand.roughness,
        strand.facing,
        strand.height_offset,
        strand.clump_id,
        strand.clump_distance,
        strand.clump_pull[0],
        strand.clump_pull[1],
    ]
}

const fn profile_code(profile: StrandProfile) -> u32 {
    match profile {
        StrandProfile::Blade => 0,
        StrandProfile::Fibre => 1,
    }
}

const fn profile_of(code: u32) -> Option<StrandProfile> {
    match code {
        0 => Some(StrandProfile::Blade),
        1 => Some(StrandProfile::Fibre),
        _ => None,
    }
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn offset(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

struct Writer<'a> {
    bytes: &'a mut [u8],
    at: usize,
}

impl<'a> Writer<'a> {
    fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn u16(&mut self, value: u16) {
        self.bytes[self.at..self.at + 2].copy_from_slice(&value.to_le_bytes());
        self.at += 2;
    }

    fn u32(&mut self, value: u32) {
        self.bytes[self.at..self.at + 4].copy_from_slice(&value.to_le_bytes());
        self.at += 4;
    }

    fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }

    fn u64(&mut self, value: u64) {
        self.bytes[self.at..self.at + 8].copy_from_slice(&value.to_le_bytes());
        self.at += 8;
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn u16(&mut self) -> u16 {
        let mut word = [0_u8; 2];
        word.copy_from_slice(&self.bytes[self.at..self.at + 2]);
        self.at += 2;
        u16::from_le_bytes(word)
    }

    fn root_u16(&mut self) -> u16 {
        self.u16()
    }

    fn u32(&mut self) -> u32 {
        let mut word = [0_u8; 4];
        word.copy_from_slice(&self.bytes[self.at..self.at + 4]);
        self.at += 4;
        u32::from_le_bytes(word)
    }

    fn f32(&mut self) -> f32 {
        f32::from_bits(self.u32())
    }

    fn u64(&mut self) -> u64 {
        let mut word = [0_u8; 8];
        word.copy_from_slice(&self.bytes[self.at..self.at + 8]);
        self.at += 8;
        u64::from_le_bytes(word)
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        reason = "fixtures built in the test, where a failure is the test failing"
    )]
    use super::*;

    fn set(layer: &str, strands: u32, profile: StrandProfile) -> StrandSet {
        let built = (0..strands)
            .map(|index| {
                let t = f32::from(u16::try_from(index).unwrap_or(0)) / f32::from(u16::MAX);
                Strand {
                    root: [t, 1.0 - t],
                    rank: t,
                    phase: (t * 7.0).fract(),
                    length: 0.05 + t * 0.1,
                    width: 0.001 + t * 0.003,
                    direction: [t.cos(), t.sin()],
                    lean: t * 0.5,
                    bend: t * 0.25,
                    root_color: [t * 0.1, t * 0.2, t * 0.05],
                    tip_color: [t * 0.4, t * 0.5, t * 0.1],
                    roughness: 0.9 - t * 0.1,
                    facing: (t - 0.5) * 1.5,
                    height_offset: t * 0.01,
                    clump_id: (t * 3.0).fract(),
                    clump_distance: (t * 5.0).fract(),
                    clump_pull: [t * 0.01, -t * 0.01],
                }
            })
            .collect();
        StrandSet::new(
            layer.to_owned(),
            built,
            [64, 32],
            StrandShape {
                profile,
                segments: 4,
                taper: 0.8,
                root_occlusion: 0.3,
                midpoint: 0.25,
            },
        )
    }

    #[test]
    fn quantized_v2_round_trips_within_tolerance_and_is_idempotent_at_20_bytes_per_strand() {
        let sets = vec![
            set("blades", 500, StrandProfile::Blade),
            set("fibres", 1_200, StrandProfile::Fibre),
            set("stragglers", 7, StrandProfile::Blade),
        ];
        let bytes = write(&sets).unwrap();
        let total_strands = 500 + 1_200 + 7;
        // 20 B/strand + small header/directory (< 600 B), vs 92 * 1707 = 157,044 B in v1!
        assert!(bytes.len() < total_strands * BYTES_PER_STRAND + 1_024);

        let decoded = read(&bytes).unwrap();
        assert_eq!(decoded.len(), sets.len());
        for (got_set, orig_set) in decoded.iter().zip(&sets) {
            assert_eq!(got_set.layer(), orig_set.layer());
            assert_eq!(got_set.count(), orig_set.count());
            assert_eq!(got_set.shape(), orig_set.shape());
            assert_eq!(got_set.len(), orig_set.len());
            for (g, o) in got_set.strands().iter().zip(orig_set.strands()) {
                assert!((g.root[0] - o.root[0]).abs() < 2e-4);
                assert!((g.root[1] - o.root[1]).abs() < 2e-4);
                assert!((g.rank - o.rank).abs() < 2e-4);
                assert!((g.length - o.length).abs() < 1e-3);
                assert!((g.width - o.width).abs() < 2e-4);
                assert!((g.lean - o.lean).abs() < 2e-2);
                assert!((g.bend - o.bend).abs() < 2e-2);
                assert!((g.facing - o.facing).abs() < 6e-2);
                assert!((g.tip_color[1] - o.tip_color[1]).abs() < 2e-2);
                assert!((g.clump_pull[0] - o.clump_pull[0]).abs() < 1e-3);
            }
        }

        // Exact byte-for-byte idempotence on re-write of decoded quantized sets!
        let reencoded = write(&decoded).unwrap();
        assert_eq!(reencoded, bytes);
        assert_eq!(read(&reencoded).unwrap(), decoded);
    }

    #[cfg(feature = "zstd")]
    #[test]
    fn zstd_supercompressed_v2_round_trips_through_pure_rust_ruzstd() {
        let sets = vec![
            set("blades", 2_000, StrandProfile::Blade),
            set("fibres", 1_500, StrandProfile::Fibre),
        ];
        let stored = write(&sets).unwrap();
        let compressed = compress(&stored, 3).unwrap();
        assert!(
            compressed.len() < stored.len(),
            "zstd should shrink columnar v2 payload ({} >= {})",
            compressed.len(),
            stored.len()
        );
        let info = inspect(&compressed).unwrap();
        assert_eq!(info.version, VERSION);
        assert_eq!(info.compression, Compression::Zstd);
        assert_eq!(info.strands(), 3_500);
        assert_eq!(read(&compressed).unwrap(), read(&stored).unwrap());
    }

    #[test]
    fn the_shallow_read_says_what_the_deep_one_would_without_a_strand_in_it() {
        let sets = vec![
            set("blades", 64, StrandProfile::Blade),
            set("shoots", 31, StrandProfile::Fibre),
        ];
        let bytes = write(&sets).unwrap();
        let info = inspect(&bytes).unwrap();
        assert_eq!(info.version, VERSION);
        assert_eq!(info.compression, Compression::Stored);
        assert_eq!(info.strands(), 95);
        assert!(info.holds("shoots") && !info.holds("blade"));
        for (entry, set) in info.layers.iter().zip(&sets) {
            assert_eq!(entry.layer, set.layer());
            assert_eq!(entry.strands as usize, set.len());
            assert_eq!(entry.count, set.count());
            assert_eq!(entry.shape, set.shape());
        }
    }

    #[test]
    fn an_empty_layer_is_a_layer_and_writes_a_file_with_no_strands_in_it() {
        let empty = StrandSet::new(
            "blades".to_owned(),
            Vec::new(),
            [16, 16],
            StrandShape::default(),
        );
        let bytes = write(std::slice::from_ref(&empty)).unwrap();
        assert_eq!(read(&bytes).unwrap(), vec![empty]);
        assert_eq!(inspect(&bytes).unwrap().strands(), 0);
    }

    #[test]
    fn a_file_that_is_not_one_is_refused_by_what_is_wrong_with_it() {
        assert_eq!(
            read(b"not a strand set at all"),
            Err(StrandFileError::Identifier)
        );
        for short in [&IDENTIFIER[..], &[][..]] {
            assert!(
                matches!(read(short), Err(StrandFileError::Truncated { .. })),
                "{} bytes were read as a strand set",
                short.len()
            );
        }
    }

    #[test]
    fn a_version_this_build_does_not_read_is_refused_by_number() {
        let mut bytes = write(&[set("blades", 4, StrandProfile::Blade)]).unwrap();
        bytes[12..16].copy_from_slice(&(VERSION + 1).to_le_bytes());
        assert_eq!(
            read(&bytes),
            Err(StrandFileError::Version { found: VERSION + 1 })
        );
        let mut bytes = write(&[set("blades", 4, StrandProfile::Blade)]).unwrap();
        bytes[16..20].copy_from_slice(&2_u32.to_le_bytes());
        assert_eq!(read(&bytes), Err(StrandFileError::Compression(2)));
    }

    #[test]
    fn a_file_truncated_after_its_header_is_refused_rather_than_read_short() {
        let bytes = write(&[set("blades", 400, StrandProfile::Blade)]).unwrap();
        for cut in [HEADER_BYTES, HEADER_BYTES + 8, bytes.len() - 1] {
            assert!(
                matches!(read(&bytes[..cut]), Err(StrandFileError::Truncated { .. })),
                "a file cut at {cut} was read anyway"
            );
        }
    }

    #[test]
    fn a_directory_pointing_outside_the_payload_is_refused() {
        let bytes = write(&[set("blades", 4, StrandProfile::Blade)]).unwrap();
        let mut broken = bytes.clone();
        // Uncompressed offset sits at byte 40..48 inside the directory entry.
        let at = HEADER_BYTES + 40;
        broken[at..at + 8].copy_from_slice(&999_999_u64.to_le_bytes());
        assert!(matches!(read(&broken), Err(StrandFileError::Directory(_))));

        let mut broken = bytes;
        broken[HEADER_BYTES + 8..HEADER_BYTES + 12].copy_from_slice(&9_999_u32.to_le_bytes());
        assert!(matches!(
            read(&broken),
            Err(StrandFileError::Directory(_) | StrandFileError::Truncated { .. })
        ));
    }

    #[test]
    fn a_strand_a_scatter_could_not_have_produced_is_refused_at_its_own_index() {
        let broken = |mutate: fn(&mut Strand)| {
            let mut strands = vec![Strand::default(); 3];
            mutate(&mut strands[1]);
            write(&[StrandSet::new(
                "blades".to_owned(),
                strands,
                [8, 8],
                StrandShape::default(),
            )])
        };
        for mutate in [
            (|strand: &mut Strand| strand.length = f32::NAN) as fn(&mut Strand),
            |strand: &mut Strand| strand.root[1] = f32::INFINITY,
            |strand: &mut Strand| strand.rank = 1.5,
            |strand: &mut Strand| strand.width = -0.001,
        ] {
            assert!(
                matches!(broken(mutate), Err(StrandFileError::Strand { .. })),
                "a strand no scatter produces was written anyway"
            );
        }
    }

    #[test]
    fn a_shape_outside_what_a_layer_may_declare_is_refused() {
        let with = |shape: StrandShape, count: [u32; 2]| {
            write(&[StrandSet::new(
                "blades".to_owned(),
                vec![Strand::default()],
                count,
                shape,
            )])
        };
        let shape = |segments: u32| StrandShape {
            segments,
            ..Default::default()
        };
        assert!(matches!(
            with(shape(0), [8, 8]),
            Err(StrandFileError::Shape { .. })
        ));
        assert!(matches!(
            with(shape(MAX_SEGMENTS + 1), [8, 8]),
            Err(StrandFileError::Shape { .. })
        ));
        assert!(matches!(
            with(shape(3), [MAX_LATTICE + 1, 8]),
            Err(StrandFileError::Shape { .. })
        ));
        assert!(with(shape(MAX_SEGMENTS), [MAX_LATTICE, MAX_LATTICE]).is_ok());
    }

    #[test]
    fn a_file_holds_at_least_one_layer_and_at_most_the_bound() {
        assert_eq!(write(&[]), Err(StrandFileError::Layers { found: 0 }));
        let many: Vec<StrandSet> = (0..=MAX_LAYERS)
            .map(|index| {
                StrandSet::new(
                    format!("layer{index}"),
                    Vec::new(),
                    [8, 8],
                    StrandShape::default(),
                )
            })
            .collect();
        assert_eq!(
            write(&many),
            Err(StrandFileError::Layers {
                found: MAX_LAYERS + 1
            })
        );
        assert!(write(&many[..MAX_LAYERS]).is_ok());
    }
}
