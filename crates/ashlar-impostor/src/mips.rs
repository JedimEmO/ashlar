//! The mip chain, and the two KTX2 files an impostor ships in.
//!
//! An impostor is seen small almost by definition, so its lower levels are
//! what a game draws most. Two things go wrong with a plain box filter, and
//! the chain here answers both.
//!
//! - **Colour darkens at the silhouette.** A transparent texel's colour
//!   counts for nothing, so each level averages colour *weighted by alpha*,
//!   and a block with no alpha at all averages plainly, which carries the
//!   bake's padding down the chain.
//! - **A cut-out thins.** Averaging alpha halves it along every edge, and at
//!   a fixed cutoff each level draws less of the prop than the one above. So
//!   each frame's alpha, at each level, is scaled until the share of its
//!   texels at or above [`CUTOFF`] is the share level 0 had; the same answer
//!   `ashlar-bevy`'s card atlases use. Every level is still filtered from the
//!   unscaled level above, so the scale corrects the threshold without
//!   compounding down the chain.
//!
//! The normal is averaged weighted by alpha and renormalised; depth is
//! averaged weighted by alpha. The chain stops when a frame is
//! [`SMALLEST_FRAME`] texels across: below that a frame is a smear, and the
//! next level would average neighbouring frames into each other.

use ashlar_material::bake::{Encoded, PlaneFormat, linear_to_srgb};
use ashlar_material::{
    export::TextureEncoding,
    ktx2::{self, BlockFormat, Ktx2Error, Supercompression},
};

use crate::raster::{byte, srgb_to_linear};
use crate::{CUTOFF, ImpostorAtlas};

/// The smallest frame the chain goes down to, in texels across.
pub const SMALLEST_FRAME: u32 = 4;

/// An impostor's two maps with their mip chains, encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImpostorMaps {
    /// RGBA8 sRGB colour with straight, coverage-preserving alpha.
    pub albedo: Encoded,
    /// RGBA8 linear: normal in `RGB`, depth in `A`.
    pub normal_depth: Encoded,
}

/// The two KTX2 files an impostor ships as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImpostorFiles {
    /// The albedo map, `VK_FORMAT_R8G8B8A8_SRGB`.
    pub albedo: Vec<u8>,
    /// The normal and depth map, `VK_FORMAT_R8G8B8A8_UNORM`.
    pub normal_depth: Vec<u8>,
}

/// One level, decoded to linear floats.
struct Level {
    size: usize,
    /// Linear colour and alpha.
    albedo: Vec<[f32; 4]>,
    /// Normal in `-1..1` and depth.
    normal_depth: Vec<[f32; 4]>,
}

impl ImpostorAtlas {
    /// Both maps with every level down to [`SMALLEST_FRAME`] texels a frame.
    ///
    /// Level 0 is [`Self::albedo`] and [`Self::normal_depth`] unchanged.
    pub fn mips(&self) -> ImpostorMaps {
        let frames = self.layout.frames as usize;
        let px = self.layout.frame_px as usize;
        let decode: [f32; 256] = std::array::from_fn(|code| {
            #[allow(clippy::cast_possible_truncation, reason = "code is a byte")]
            srgb_to_linear(f32::from(code as u8) / 255.0)
        });
        let mut level = Level {
            size: frames * px,
            albedo: self
                .albedo
                .as_chunks::<4>()
                .0
                .iter()
                .map(|t| {
                    [
                        decode[usize::from(t[0])],
                        decode[usize::from(t[1])],
                        decode[usize::from(t[2])],
                        f32::from(t[3]) / 255.0,
                    ]
                })
                .collect(),
            normal_depth: self
                .normal_depth
                .as_chunks::<4>()
                .0
                .iter()
                .map(|t| {
                    let lane = |b: u8| f32::from(b) / 255.0 * 2.0 - 1.0;
                    [lane(t[0]), lane(t[1]), lane(t[2]), f32::from(t[3]) / 255.0]
                })
                .collect(),
        };
        let targets = frame_coverage(&level.albedo, level.size, frames);
        let mut albedo = vec![self.albedo.clone()];
        let mut normal_depth = vec![self.normal_depth.clone()];
        let mut frame = px;
        while frame / 2 >= SMALLEST_FRAME as usize {
            level = halve(&level);
            frame /= 2;
            let scales = preserve(&level.albedo, level.size, frames, &targets);
            albedo.push(encode_albedo(&level, frames, &scales));
            normal_depth.push(encode_normal_depth(&level));
        }
        ImpostorMaps {
            albedo: Encoded {
                format: PlaneFormat::Rgba8Srgb,
                mips: albedo,
            },
            normal_depth: Encoded {
                format: PlaneFormat::Rgba8Unorm,
                mips: normal_depth,
            },
        }
    }

    /// Both maps with their chains as KTX2 files, stored under
    /// `supercompression`; `Supercompression::Zstd` needs this crate's `zstd`
    /// feature.
    pub fn ktx2(&self, supercompression: Supercompression) -> Result<ImpostorFiles, Ktx2Error> {
        self.ktx2_encoded(supercompression, TextureEncoding::Raw)
    }

    /// The same, with the maps stored as `encoding` says.
    ///
    /// `BlockCompressed` writes both as BC7: the albedo in sRGB with its
    /// coverage alpha, and the normal and depth map linear with the depth in
    /// alpha. Not BC5 for the normal, because the depth rides in the fourth
    /// channel and BC7 keeps all four at eight bits. Needs this crate's `bc`
    /// feature, and answers [`Ktx2Error::NoEncoder`] without it.
    pub fn ktx2_encoded(
        &self,
        supercompression: Supercompression,
        encoding: TextureEncoding,
    ) -> Result<ImpostorFiles, Ktx2Error> {
        let maps = self.mips();
        let size = self.size();
        let write = |map: &Encoded, block: BlockFormat| match encoding {
            TextureEncoding::BlockCompressed => {
                ktx2::write_block(map, size, block, supercompression)
            }
            _ => ktx2::write_with(map, size, supercompression),
        };
        Ok(ImpostorFiles {
            albedo: write(&maps.albedo, BlockFormat::Bc7Srgb)?,
            normal_depth: write(&maps.normal_depth, BlockFormat::Bc7Unorm)?,
        })
    }
}

/// The share of texels whose alpha byte is at or above `cutoff`.
#[allow(
    clippy::cast_precision_loss,
    reason = "a texel count of a texture, as a share"
)]
pub(crate) fn coverage_of(rgba: &[u8], cutoff: f32) -> f32 {
    let texels = rgba.len() / 4;
    if texels == 0 {
        return 0.0;
    }
    let over = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| f32::from(t[3]) / 255.0 >= cutoff)
        .count();
    over as f32 / texels as f32
}

/// Each frame's share of texels at or above the cutoff, row-major by frame.
#[allow(
    clippy::cast_precision_loss,
    reason = "a texel count of a texture, as a share"
)]
fn frame_coverage(albedo: &[[f32; 4]], size: usize, frames: usize) -> Vec<f32> {
    let px = size / frames;
    (0..frames * frames)
        .map(|index| {
            let over = frame_texels(index, size, frames)
                .filter(|at| albedo[*at][3] >= CUTOFF)
                .count();
            over as f32 / (px * px) as f32
        })
        .collect()
}

/// The indices of one frame's texels in a level `size` across.
fn frame_texels(index: usize, size: usize, frames: usize) -> impl Iterator<Item = usize> {
    let px = size / frames;
    let (column, row) = (index % frames, index / frames);
    (0..px).flat_map(move |y| (0..px).map(move |x| (row * px + y) * size + column * px + x))
}

/// One level, box filtered into the next, before any alpha is scaled.
fn halve(level: &Level) -> Level {
    let size = level.size / 2;
    let mut albedo = Vec::with_capacity(size * size);
    let mut normal_depth = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            let corners = [
                2 * y * level.size + 2 * x,
                2 * y * level.size + 2 * x + 1,
                (2 * y + 1) * level.size + 2 * x,
                (2 * y + 1) * level.size + 2 * x + 1,
            ];
            let alpha: f32 = corners.iter().map(|at| level.albedo[*at][3]).sum();
            // Weighted by alpha where anything is covered, plainly where
            // nothing is, which is what carries the padding down the chain.
            let weight = |at: usize| {
                if alpha > 0.0 {
                    level.albedo[at][3]
                } else {
                    1.0
                }
            };
            let total: f32 = corners.iter().map(|at| weight(*at)).sum();
            let mut colour = [0.0_f32; 3];
            let mut nd = [0.0_f32; 4];
            for at in corners {
                let w = weight(at);
                for (sum, lane) in colour.iter_mut().zip(level.albedo[at]) {
                    *sum += lane * w;
                }
                for (sum, lane) in nd.iter_mut().zip(level.normal_depth[at]) {
                    *sum += lane * w;
                }
            }
            let length = (nd[0] * nd[0] + nd[1] * nd[1] + nd[2] * nd[2]).sqrt();
            let normal = if length > 1e-6 {
                [nd[0] / length, nd[1] / length, nd[2] / length]
            } else {
                [0.0, 1.0, 0.0]
            };
            albedo.push([
                colour[0] / total,
                colour[1] / total,
                colour[2] / total,
                alpha * 0.25,
            ]);
            normal_depth.push([normal[0], normal[1], normal[2], nd[3] / total]);
        }
    }
    Level {
        size,
        albedo,
        normal_depth,
    }
}

/// The alpha scale per frame that brings its coverage back to its target.
///
/// A bisection over the scale rather than a formula, for `ashlar-bevy`'s
/// cards' reason: coverage is a step function of the scale, and twelve
/// halvings of a range from nothing to sixteen land within a thousandth of the
/// scale that answers.
#[allow(
    clippy::cast_precision_loss,
    reason = "a texel count of a texture, as a share"
)]
fn preserve(albedo: &[[f32; 4]], size: usize, frames: usize, targets: &[f32]) -> Vec<f32> {
    let px = size / frames;
    targets
        .iter()
        .enumerate()
        .map(|(index, target)| {
            if *target <= 0.0 {
                return 1.0;
            }
            let alpha: Vec<f32> = frame_texels(index, size, frames)
                .map(|at| albedo[at][3])
                .collect();
            let covered = |scale: f32| {
                let over = alpha
                    .iter()
                    .filter(|a| (*a * scale).min(1.0) >= CUTOFF)
                    .count();
                over as f32 / (px * px) as f32
            };
            let (mut low, mut high) = (0.0_f32, 16.0_f32);
            let mut best = 1.0_f32;
            let mut closest = (covered(1.0) - target).abs();
            for _ in 0..12 {
                let middle = f32::midpoint(low, high);
                let coverage = covered(middle);
                let error = (coverage - target).abs();
                if error < closest {
                    closest = error;
                    best = middle;
                }
                if coverage < *target {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            best
        })
        .collect()
}

fn encode_albedo(level: &Level, frames: usize, scales: &[f32]) -> Vec<u8> {
    let px = level.size / frames;
    let mut bytes = Vec::with_capacity(level.albedo.len() * 4);
    for (at, texel) in level.albedo.iter().enumerate() {
        let (x, y) = (at % level.size, at / level.size);
        let scale = scales[(y / px) * frames + x / px];
        bytes.extend_from_slice(&[
            byte(linear_to_srgb(texel[0])),
            byte(linear_to_srgb(texel[1])),
            byte(linear_to_srgb(texel[2])),
            byte((texel[3] * scale).min(1.0)),
        ]);
    }
    bytes
}

fn encode_normal_depth(level: &Level) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(level.normal_depth.len() * 4);
    for texel in &level.normal_depth {
        bytes.extend_from_slice(&[
            byte(texel[0].mul_add(0.5, 0.5)),
            byte(texel[1].mul_add(0.5, 0.5)),
            byte(texel[2].mul_add(0.5, 0.5)),
            byte(texel[3]),
        ]);
    }
    bytes
}
