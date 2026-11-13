//! Block-compressed KTX2: the same container, with the levels in BC7, BC5 or
//! BC6H.
//!
//! The mip chain is [`mips`](crate::mips)' own and arrives as raw levels in an
//! [`Encoded`]; this module only changes how each level is stored. That order
//! matters: a renderer that built the chain from a compressed level 0 would
//! lose the renormalised normals and the widened roughness the bake exists to
//! produce, and a compressor that built it would do the same behind the
//! caller's back.
//!
//! # Which format for which map
//!
//! - **BC7** for colour, the packed occlusion/roughness/metal map and a map
//!   with a meaningful alpha. Eight bits a channel with a per-block partition,
//!   so flat painted colour stays flat where BC1 would band it. One byte a
//!   texel.
//! - **BC5** for a normal map: two independent 8-bit channels, which is all a
//!   unit vector needs. The loader derives z from x and y (Bevy flags a BC5
//!   normal map as two-component), so a stored z would be four wasted bytes
//!   a block.
//! - **BC6H** (unsigned) for the half-float emissive map, which is HDR and has
//!   no use for an alpha.
//!
//! The encoder is the Intel ISPC one (`ctt-intel-texture-compressor`), at its
//! `basic` presets: a bake is written once and read by everyone, but the
//! slower presets cost minutes of the content step for a difference nobody can
//! point at on a painted texture.
//!
//! Levels smaller than a block (the 2x2 and 1x1 at the end of a chain) are
//! padded to 4x4 by repeating their edge texels before encoding, which is what
//! the container expects: a block is the unit of storage, whatever the level's
//! size.

use crate::bake::PlaneFormat;

/// `VK_FORMAT_BC5_UNORM_BLOCK`.
const VK_BC5_UNORM: u32 = 141;
/// `VK_FORMAT_BC6H_UFLOAT_BLOCK`.
const VK_BC6H_UFLOAT: u32 = 143;
/// `VK_FORMAT_BC7_UNORM_BLOCK`.
const VK_BC7_UNORM: u32 = 145;
/// `VK_FORMAT_BC7_SRGB_BLOCK`.
const VK_BC7_SRGB: u32 = 146;

/// Bytes in one 4x4 block of any format here.
pub(super) const BLOCK_BYTES: usize = 16;

/// A block-compressed format a map can be written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlockFormat {
    /// BC7 over an `Rgba8Srgb` map: colour.
    Bc7Srgb,
    /// BC7 over an `Rgba8Unorm` map: packed data and alpha-carrying maps.
    Bc7Unorm,
    /// BC5 over the red and green of an `Rgba8Unorm` map: a normal map.
    Bc5Unorm,
    /// BC6H, unsigned, over an `Rgba16Float` map: emissive.
    Bc6hUfloat,
}

impl BlockFormat {
    /// The `VkFormat` a file in this format names.
    #[must_use]
    pub const fn vk_format(self) -> u32 {
        match self {
            Self::Bc7Srgb => VK_BC7_SRGB,
            Self::Bc7Unorm => VK_BC7_UNORM,
            Self::Bc5Unorm => VK_BC5_UNORM,
            Self::Bc6hUfloat => VK_BC6H_UFLOAT,
        }
    }

    /// The block format a `VkFormat` names, where this crate writes one.
    #[must_use]
    pub const fn from_vk_format(vk_format: u32) -> Option<Self> {
        match vk_format {
            VK_BC7_SRGB => Some(Self::Bc7Srgb),
            VK_BC7_UNORM => Some(Self::Bc7Unorm),
            VK_BC5_UNORM => Some(Self::Bc5Unorm),
            VK_BC6H_UFLOAT => Some(Self::Bc6hUfloat),
            _ => None,
        }
    }

    /// The raw format a map must have been baked in to be written this way.
    #[must_use]
    pub const fn source(self) -> PlaneFormat {
        match self {
            Self::Bc7Srgb => PlaneFormat::Rgba8Srgb,
            Self::Bc7Unorm | Self::Bc5Unorm => PlaneFormat::Rgba8Unorm,
            Self::Bc6hUfloat => PlaneFormat::Rgba16Float,
        }
    }

    /// Bytes a level of these dimensions takes in this format: whole blocks,
    /// 16 bytes each, however small the level.
    #[must_use]
    pub const fn level_bytes(self, width: u32, height: u32) -> usize {
        let _ = self;
        (width.div_ceil(4) as usize) * (height.div_ceil(4) as usize) * BLOCK_BYTES
    }
}

#[cfg(feature = "bc")]
pub use writer::{
    write_block, write_block_array, write_block_array_with_threads, write_block_with_threads,
};

/// Write one encoded map as a block-compressed KTX2 file.
///
/// This build has no encoder: the `bc` feature is off, so the answer is
/// always [`Ktx2Error::NoEncoder`](super::Ktx2Error::NoEncoder). The function exists either way so that a
/// caller written once reads the same with the feature on or off.
///
/// # Errors
///
/// Always, here.
#[cfg(not(feature = "bc"))]
pub fn write_block(
    _encoded: &crate::bake::Encoded,
    _resolution: u32,
    _format: BlockFormat,
    _supercompression: super::Supercompression,
) -> Result<Vec<u8>, super::Ktx2Error> {
    Err(super::Ktx2Error::NoEncoder)
}

/// Write one encoded map as a block-compressed KTX2 file, across at most
/// `threads` threads.
///
/// This build has no encoder: the `bc` feature is off, so the answer is
/// always [`Ktx2Error::NoEncoder`](super::Ktx2Error::NoEncoder).
///
/// # Errors
///
/// Always, here.
#[cfg(not(feature = "bc"))]
pub fn write_block_with_threads(
    _encoded: &crate::bake::Encoded,
    _resolution: u32,
    _format: BlockFormat,
    _supercompression: super::Supercompression,
    _threads: Option<std::num::NonZeroUsize>,
) -> Result<Vec<u8>, super::Ktx2Error> {
    Err(super::Ktx2Error::NoEncoder)
}

/// Write several equally sized maps as one block-compressed 2D array.
///
/// This build has no encoder: the `bc` feature is off, so the answer is
/// always [`Ktx2Error::NoEncoder`](super::Ktx2Error::NoEncoder).
///
/// # Errors
///
/// Always, here.
#[cfg(not(feature = "bc"))]
pub fn write_block_array(
    _layers: &[crate::bake::Encoded],
    _resolution: u32,
    _format: BlockFormat,
    _supercompression: super::Supercompression,
) -> Result<Vec<u8>, super::Ktx2Error> {
    Err(super::Ktx2Error::NoEncoder)
}

/// Write several equally sized maps as one block-compressed 2D array, across
/// at most `threads` threads.
///
/// This build has no encoder: the `bc` feature is off, so the answer is
/// always [`Ktx2Error::NoEncoder`](super::Ktx2Error::NoEncoder).
///
/// # Errors
///
/// Always, here.
#[cfg(not(feature = "bc"))]
pub fn write_block_array_with_threads(
    _layers: &[crate::bake::Encoded],
    _resolution: u32,
    _format: BlockFormat,
    _supercompression: super::Supercompression,
    _threads: Option<std::num::NonZeroUsize>,
) -> Result<Vec<u8>, super::Ktx2Error> {
    Err(super::Ktx2Error::NoEncoder)
}

#[cfg(feature = "bc")]
mod writer {
    use std::num::NonZeroUsize;

    use super::{BLOCK_BYTES, BlockFormat};
    use crate::bake::Encoded;
    use crate::ktx2::{Container, Ktx2Error, Supercompression, assemble, level_size};
    use crate::mips::levels;
    use crate::planes::{run_jobs, spans, take};
    use ctt_intel_texture_compressor::{RgSurface, RgbaF16Surface, RgbaSurface, bc5, bc6h, bc7};

    /// Whether the descriptor records the sRGB transfer function.
    const fn srgb(format: BlockFormat) -> bool {
        matches!(format, BlockFormat::Bc7Srgb)
    }

    /// The Khronos data format colour model of the format.
    const fn colour_model(format: BlockFormat) -> u8 {
        match format {
            BlockFormat::Bc5Unorm => 132,
            BlockFormat::Bc6hUfloat => 133,
            BlockFormat::Bc7Srgb | BlockFormat::Bc7Unorm => 134,
        }
    }

    /// The data format descriptor of a block format, with its length in front.
    ///
    /// The compressed variant of the basic block the raw writer fills: a 4x4 block
    /// of 16 bytes, and one sample covering all 128 bits (two of 64 for BC5, one a
    /// channel), with the range the specification gives compressed formats.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "descriptor field widths; the block is under a hundred bytes"
    )]
    pub(super) fn descriptor(format: BlockFormat) -> Vec<u8> {
        const BLOCK_PREFIX: usize = 24;
        const SAMPLE: usize = 16;
        /// `KHR_DF_SAMPLE_DATATYPE_FLOAT`, the qualifier BC6H's sample carries.
        const FLOAT: u8 = 1 << 3;
        let samples: Vec<(u16, u8, u8)> = match format {
            BlockFormat::Bc5Unorm => vec![(0, 63, 0), (64, 63, 1)],
            BlockFormat::Bc6hUfloat => vec![(0, 127, FLOAT << 4)],
            BlockFormat::Bc7Srgb | BlockFormat::Bc7Unorm => vec![(0, 127, 0)],
        };
        let block = BLOCK_PREFIX + samples.len() * SAMPLE;
        let mut bytes = Vec::with_capacity(4 + block);
        bytes.extend_from_slice(&((4 + block) as u32).to_le_bytes());
        // Vendor Khronos, basic block; version 2 and the block's size.
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&(block as u16).to_le_bytes());
        // Colour model, BT.709 primaries, transfer function, straight alpha.
        bytes.extend_from_slice(&[colour_model(format), 1, if srgb(format) { 2 } else { 1 }, 0]);
        // A 4x4x1x1 block, stored one less.
        bytes.extend_from_slice(&[3, 3, 0, 0]);
        // One plane of sixteen bytes; the other seven are zero.
        bytes.extend_from_slice(&[BLOCK_BYTES as u8, 0, 0, 0, 0, 0, 0, 0]);
        for (offset, length_minus_one, channel_and_qualifiers) in samples {
            bytes.extend_from_slice(&offset.to_le_bytes());
            bytes.push(length_minus_one);
            bytes.push(channel_and_qualifiers);
            bytes.extend_from_slice(&[0, 0, 0, 0]);
            bytes.extend_from_slice(&0_u32.to_le_bytes());
            bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        }
        bytes
    }

    /// Write one encoded map as a block-compressed KTX2 file.
    ///
    /// `encoded` must be in [`BlockFormat::source`] and carry the level sizes
    /// [`write_with`](crate::ktx2::write_with) would require; the answer has the same
    /// levels, each in blocks, under `supercompression`.
    ///
    /// The encoder divides each level's block rows across one thread per core,
    /// bounded as a bake's rows are; [`write_block_with_threads`] names the
    /// count.
    ///
    /// # Errors
    ///
    /// [`Ktx2Error::Resolution`], [`Ktx2Error::Levels`] and [`Ktx2Error::Level`]
    /// as for a raw write, [`Ktx2Error::Source`] if the map is not in the format
    /// this one compresses, and [`Ktx2Error::Compress`] if the supercompression
    /// refuses a level.
    pub fn write_block(
        encoded: &Encoded,
        resolution: u32,
        format: BlockFormat,
        supercompression: Supercompression,
    ) -> Result<Vec<u8>, Ktx2Error> {
        write_block_with_threads(encoded, resolution, format, supercompression, None)
    }

    /// [`write_block`], dividing each level's block rows across at most
    /// `threads` threads.
    ///
    /// `None` is what it is for a [`BakeRequest`](crate::bake::BakeRequest):
    /// one thread per core, never so many that a thread gets fewer than
    /// [`MIN_ROWS_PER_THREAD`](crate::bake::MIN_ROWS_PER_THREAD) rows, here of
    /// blocks. A count is honoured as given. The bytes are the same either
    /// way, because a block's encoding depends on its sixteen texels alone.
    ///
    /// # Errors
    ///
    /// As [`write_block`].
    pub fn write_block_with_threads(
        encoded: &Encoded,
        resolution: u32,
        format: BlockFormat,
        supercompression: Supercompression,
        threads: Option<NonZeroUsize>,
    ) -> Result<Vec<u8>, Ktx2Error> {
        if resolution == 0 {
            return Err(Ktx2Error::Resolution(resolution));
        }
        if encoded.format != format.source() {
            return Err(Ktx2Error::Source {
                expected: format.source(),
                found: encoded.format,
            });
        }
        let most = levels(resolution);
        let count = encoded.mips.len();
        if count == 0 || count > most {
            return Err(Ktx2Error::Levels {
                levels: count,
                most,
                resolution,
            });
        }
        let texel = encoded.format.bytes_per_texel();
        for (level, bytes) in encoded.mips.iter().enumerate() {
            let size = level_size(resolution, level) as usize;
            let expected = size * size * texel;
            if bytes.len() != expected {
                return Err(Ktx2Error::Level {
                    level,
                    expected,
                    found: bytes.len(),
                });
            }
        }
        // Alpha is encoded only where the map has one: an opaque block spends its
        // bits on colour. Decided once, from the largest level, so every level of
        // a map is encoded the same way.
        let alpha = format != BlockFormat::Bc6hUfloat
            && format != BlockFormat::Bc5Unorm
            && encoded.mips[0]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|texel| texel[3] != 255);

        let blocks: Vec<Vec<u8>> = encoded
            .mips
            .iter()
            .enumerate()
            .map(|(level, bytes)| {
                encode_level(bytes, level_size(resolution, level), format, alpha, threads)
            })
            .collect();
        let stored = blocks
            .iter()
            .enumerate()
            .map(|(level, bytes)| {
                supercompression
                    .store(bytes)
                    .map_err(|reason| Ktx2Error::Compress { level, reason })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(assemble(
            &container(format),
            resolution,
            0,
            supercompression,
            &stored,
            &blocks,
        ))
    }

    /// The container facts of a block format.
    fn container(format: BlockFormat) -> Container {
        Container {
            vk_format: format.vk_format(),
            type_size: 1,
            descriptor: descriptor(format),
            // The least common multiple of the block size and four.
            alignment: BLOCK_BYTES,
        }
    }

    /// Write equally sized maps as one block-compressed 2D array, layer `n`
    /// of the file being `layers[n]`.
    ///
    /// Each map carries its own mip chain, which is kept: a level of the file
    /// holds that level of every layer in order, which is the container's
    /// layout for an array and what Bevy's loader uploads as a `2d_array`.
    /// Whether alpha is encoded is decided once over every layer, so the
    /// layers of an array are all compressed the same way.
    ///
    /// # Errors
    ///
    /// As [`write_block`], and [`Ktx2Error::Layers`] for no layers or layers
    /// that carry different numbers of levels.
    pub fn write_block_array(
        layers: &[Encoded],
        resolution: u32,
        format: BlockFormat,
        supercompression: Supercompression,
    ) -> Result<Vec<u8>, Ktx2Error> {
        write_block_array_with_threads(layers, resolution, format, supercompression, None)
    }

    /// [`write_block_array`], dividing each level's block rows across at most
    /// `threads` threads, as [`write_block_with_threads`] does.
    ///
    /// # Errors
    ///
    /// As [`write_block_array`].
    pub fn write_block_array_with_threads(
        layers: &[Encoded],
        resolution: u32,
        format: BlockFormat,
        supercompression: Supercompression,
        threads: Option<NonZeroUsize>,
    ) -> Result<Vec<u8>, Ktx2Error> {
        let Some(first) = layers.first() else {
            return Err(Ktx2Error::Layers("an array needs a layer".to_owned()));
        };
        if resolution == 0 {
            return Err(Ktx2Error::Resolution(resolution));
        }
        let most = levels(resolution);
        let count = first.mips.len();
        if count == 0 || count > most {
            return Err(Ktx2Error::Levels {
                levels: count,
                most,
                resolution,
            });
        }
        let texel = first.format.bytes_per_texel();
        for (index, layer) in layers.iter().enumerate() {
            if layer.format != format.source() {
                return Err(Ktx2Error::Source {
                    expected: format.source(),
                    found: layer.format,
                });
            }
            if layer.mips.len() != count {
                return Err(Ktx2Error::Layers(format!(
                    "layer {index} has {} levels and layer 0 has {count}",
                    layer.mips.len()
                )));
            }
            for (level, bytes) in layer.mips.iter().enumerate() {
                let size = level_size(resolution, level) as usize;
                let expected = size * size * texel;
                if bytes.len() != expected {
                    return Err(Ktx2Error::Level {
                        level,
                        expected,
                        found: bytes.len(),
                    });
                }
            }
        }
        let alpha = format != BlockFormat::Bc6hUfloat
            && format != BlockFormat::Bc5Unorm
            && layers.iter().any(|layer| {
                layer.mips[0]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|texel| texel[3] != 255)
            });
        let blocks: Vec<Vec<u8>> = (0..count)
            .map(|level| {
                layers
                    .iter()
                    .flat_map(|layer| {
                        encode_level(
                            &layer.mips[level],
                            level_size(resolution, level),
                            format,
                            alpha,
                            threads,
                        )
                    })
                    .collect()
            })
            .collect();
        let stored = blocks
            .iter()
            .enumerate()
            .map(|(level, bytes)| {
                supercompression
                    .store(bytes)
                    .map_err(|reason| Ktx2Error::Compress { level, reason })
            })
            .collect::<Result<Vec<_>, _>>()?;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "an array of a few dozen layers"
        )]
        let layer_count = layers.len() as u32;
        Ok(assemble(
            &container(format),
            resolution,
            layer_count,
            supercompression,
            &stored,
            &blocks,
        ))
    }

    /// One level's blocks.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a level is at most the resolution of a bake, far under u32"
    )]
    fn encode_level(
        bytes: &[u8],
        size: u32,
        format: BlockFormat,
        alpha: bool,
        threads: Option<NonZeroUsize>,
    ) -> Vec<u8> {
        let padded_size = size.next_multiple_of(4);
        let (channels, source) = match format {
            BlockFormat::Bc6hUfloat => (8, bytes),
            BlockFormat::Bc7Srgb | BlockFormat::Bc7Unorm => (4, bytes),
            BlockFormat::Bc5Unorm => (2, bytes),
        };
        let pixels: Vec<u8> = if format == BlockFormat::Bc5Unorm {
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|texel| [texel[0], texel[1]])
                .collect()
        } else {
            source.to_vec()
        };
        let padded = pad(&pixels, size, padded_size, channels);
        let stride = padded_size as usize * channels;
        let mut out = vec![0_u8; format.level_bytes(padded_size, padded_size)];
        // Spans of whole block rows, one thread each, divided as a bake divides
        // its rows: a block's encoding depends on its sixteen texels alone, so
        // the answer is the bytes a single call would give, whatever the split.
        let block_row_bytes = format.level_bytes(padded_size, 4);
        let mut rest = out.as_mut_slice();
        let jobs: Vec<(u32, u32, &mut [u8])> = spans(padded_size / 4, threads)
            .into_iter()
            .map(|(first, count)| {
                let chunk = take(&mut rest, count as usize * block_row_bytes);
                (first * 4, count * 4, chunk)
            })
            .collect();
        let encoded: Result<(), std::convert::Infallible> =
            run_jobs(jobs, |(first, height, chunk)| {
                let data = &padded[first as usize * stride..];
                encode_band(chunk, data, padded_size, height, format, alpha);
                Ok(())
            });
        if let Err(never) = encoded {
            match never {}
        }
        out
    }

    /// Encode `height` rows of an already padded surface into `blocks`.
    fn encode_band(
        blocks: &mut [u8],
        data: &[u8],
        width: u32,
        height: u32,
        format: BlockFormat,
        alpha: bool,
    ) {
        match format {
            BlockFormat::Bc7Srgb | BlockFormat::Bc7Unorm => {
                let settings = if alpha {
                    bc7::alpha_basic_settings()
                } else {
                    bc7::opaque_basic_settings()
                };
                let surface = RgbaSurface::new(data, width, height, width * 4);
                bc7::compress_blocks_into(&settings, &surface, blocks);
            }
            BlockFormat::Bc5Unorm => {
                let surface = RgSurface::new(data, width, height, width * 2);
                bc5::compress_blocks_into(&surface, blocks);
            }
            BlockFormat::Bc6hUfloat => {
                let surface = RgbaF16Surface::new(data, width, height, width * 8);
                bc6h::compress_blocks_into(&bc6h::basic_settings(), &surface, blocks);
            }
        }
    }

    /// A square level grown to a multiple of four by repeating its last row and
    /// column, so a block that overhangs the level reads texels that belong to it.
    fn pad(pixels: &[u8], size: u32, padded: u32, channels: usize) -> Vec<u8> {
        if size == padded {
            return pixels.to_vec();
        }
        let (size, padded) = (size as usize, padded as usize);
        let mut out = Vec::with_capacity(padded * padded * channels);
        for y in 0..padded {
            let row = &pixels[y.min(size - 1) * size * channels..][..size * channels];
            out.extend_from_slice(row);
            let last = &row[(size - 1) * channels..];
            for _ in size..padded {
                out.extend_from_slice(last);
            }
        }
        out
    }
}

#[cfg(all(test, feature = "bc"))]
mod tests {
    use std::num::NonZeroUsize;

    use super::{BlockFormat, write_block_array_with_threads, write_block_with_threads};
    use crate::{
        bake::{Encoded, PlaneFormat},
        ktx2::Supercompression,
    };

    /// One level of pseudo-random texels, so every block is its own fit and a
    /// band written twice or into the wrong rows cannot hide.
    fn noise(size: usize, seed: u32) -> Encoded {
        let mut state = seed | 1;
        let level = (0..size * size * 4)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                state.to_le_bytes()[3]
            })
            .collect();
        Encoded {
            format: PlaneFormat::Rgba8Unorm,
            mips: vec![level],
        }
    }

    /// The encoder takes the thread budget it is handed, and the bytes do not
    /// depend on it: one thread, an awkward three and the default all write
    /// the same file.
    #[test]
    fn a_block_file_is_the_same_bytes_under_any_thread_budget() {
        let map = noise(256, 9);
        let write = |threads: Option<usize>| {
            write_block_with_threads(
                &map,
                256,
                BlockFormat::Bc7Unorm,
                Supercompression::None,
                threads.and_then(NonZeroUsize::new),
            )
            .expect("a BC7 file")
        };
        let one = write(Some(1));
        assert_eq!(write(Some(3)), one);
        assert_eq!(write(None), one);

        let layers = [noise(128, 3), noise(128, 4)];
        let array = |threads: Option<usize>| {
            write_block_array_with_threads(
                &layers,
                128,
                BlockFormat::Bc7Unorm,
                Supercompression::None,
                threads.and_then(NonZeroUsize::new),
            )
            .expect("a BC7 array")
        };
        assert_eq!(array(Some(2)), array(Some(1)));
    }
}
