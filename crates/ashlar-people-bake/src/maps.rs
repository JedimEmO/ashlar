//! A cooked person's maps, each with its whole mip chain.
//!
//! A person is seen from a portrait distance and from across a street. Without mips the
//! weave of a coat and the strands of a hair card shimmer at range, so every map is
//! filtered here before it is written.
//!
//! What the skin, the eyes, the garments and the cards bake as `f32` [`Planes`] takes
//! `ashlar-material`'s chain: renormalised normals, roughness widened for the normal
//! variance a level loses, and the planes quantised once a level. What the face and hair
//! bakes make as eight-bit [`RgbaImage`]s keeps its bytes as level 0 and is filtered
//! below it by [`TextureRole`], at any size, square or not.
//!
//! With the `bc` feature, `block_compressed` makes the BC7 and BC5 copy of a cooked
//! person's maps.

use ashlar_material::bake::{Dither, Encoded, PlaneFormat, Planes};
use ashlar_people::cooked::{CookedImage, MapEncoding};
use ashlar_people_skin::RgbaImage;
use glam::Vec3;

/// The alpha cutoff the coverage of a [`TextureRole::Cutout`] map is preserved at, and
/// the cutoff the lashes and the cards are drawn at.
pub const CUTOUT_ALPHA: f32 = ashlar_material::mips::COVERAGE_CUTOFF;

/// The largest anisotropy a cooked map is sampled with.
const ANISOTROPY: u16 = 16;

/// How a map repeats along each UV axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextureWrap {
    /// Repeat along U.
    pub repeat_u: bool,
    /// Repeat along V.
    pub repeat_v: bool,
}

impl TextureWrap {
    /// Clamp on both axes.
    pub const CLAMP: Self = Self {
        repeat_u: false,
        repeat_v: false,
    };
    /// Repeat on both axes.
    pub const REPEAT: Self = Self {
        repeat_u: true,
        repeat_v: true,
    };
    /// Repeat around the head or limb, clamp along its length.
    pub const REPEAT_U: Self = Self {
        repeat_u: true,
        repeat_v: false,
    };
}

/// What an [`RgbaImage`] holds, which decides how its mips are filtered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureRole {
    /// Base colour. Averaged in linear light when the source is sRGB; alpha averaged.
    Color,
    /// Base colour whose alpha is tested against [`CUTOUT_ALPHA`], as on lashes. Each mip
    /// keeps the coverage of the full-size map so thin strands survive at range.
    Cutout,
    /// Tangent-space normals. Averaged and renormalised.
    Normal,
    /// Occlusion, roughness, metallic or any other linear data. Averaged as stored.
    Data,
}

/// An encoded mip chain of a square map as a cooked image, in eight bits a texel.
fn encoded_to_cooked_image(encoded: &Encoded, resolution: u32, wrap: TextureWrap) -> CookedImage {
    let data: Vec<u8> = encoded.mips.concat();
    CookedImage::inline(
        resolution,
        resolution,
        encoded.format == PlaneFormat::Rgba8Srgb,
        u32::try_from(encoded.mips.len()).unwrap_or(1),
        MapEncoding::Rgba8,
        data,
        wrap.repeat_u,
        wrap.repeat_v,
        true,
        ANISOTROPY,
    )
}

/// `planes` as its colour, normal and ORM maps, each with `ashlar-material`'s chain.
#[must_use]
pub fn planes_to_cooked_pbr(
    planes: &Planes,
    wrap: TextureWrap,
) -> (CookedImage, CookedImage, CookedImage) {
    let set = planes.encode_mips(Dither::Ordered);
    let res = set.resolution;
    (
        encoded_to_cooked_image(&set.base_color, res, wrap),
        encoded_to_cooked_image(&set.normal, res, wrap),
        encoded_to_cooked_image(&set.orm, res, wrap),
    )
}

/// [`planes_to_cooked_pbr`] from the level of `planes`' chain that is `target` across, or
/// from `planes` itself when they are no larger. A graph bakes at no less than
/// `ashlar-material`'s smallest resolution, and a garment asks for less at low detail.
#[must_use]
pub fn planes_to_cooked_pbr_at(
    planes: &Planes,
    target: u32,
    wrap: TextureWrap,
) -> (CookedImage, CookedImage, CookedImage) {
    if target > 0 && target < planes.resolution {
        let chain = planes.mips();
        if let Some(level) = chain.iter().find(|level| level.resolution <= target) {
            return planes_to_cooked_pbr(level, wrap);
        }
    }
    planes_to_cooked_pbr(planes, wrap)
}

/// A card atlas's colour and normal maps from its `planes`.
///
/// The cards are drawn with hashed alpha, so a level's alpha is what share of its
/// footprint is strand: the plain average of the opacity, not a coverage held at a
/// cutoff. The colour is averaged plainly beside it, as it is for any colour map.
#[must_use]
pub fn card_planes_to_cooked(planes: &Planes, wrap: TextureWrap) -> (CookedImage, CookedImage) {
    let opaque = Planes {
        opacity: None,
        ..planes.clone()
    };
    let set = opaque.encode_mips(Dither::Ordered);
    let res = set.resolution;
    let mut colour = encoded_to_cooked_image(&set.base_color, res, wrap);
    if let Some(opacity) = &planes.opacity {
        let below = box_chain(opacity, res as usize, res as usize);
        let levels = std::iter::once(opacity.as_slice()).chain(below.iter().map(Vec::as_slice));
        let mut texels = colour.data.as_chunks_mut::<4>().0.iter_mut();
        for level in levels {
            // The level first: a zip that runs out on its first side takes nothing from
            // the second, so the next level starts where this one ended.
            for (value, texel) in level.iter().zip(texels.by_ref()) {
                texel[3] = unorm8(*value);
            }
        }
    }
    (colour, encoded_to_cooked_image(&set.normal, res, wrap))
}

/// `src` as a cooked image with its mips below it, filtered as `role` says. Level 0 is
/// `src`'s bytes as they are.
#[must_use]
pub fn rgba_to_cooked(src: &RgbaImage, role: TextureRole, wrap: TextureWrap) -> CookedImage {
    let levels = mip_chain(src, role);
    let mut data = Vec::with_capacity(src.data.len() * 4 / 3 + 16);
    data.extend_from_slice(&src.data);
    for level in &levels {
        data.extend_from_slice(level);
    }
    CookedImage::inline(
        src.width,
        src.height,
        src.is_srgb,
        u32::try_from(levels.len() + 1).unwrap_or(1),
        MapEncoding::Rgba8,
        data,
        wrap.repeat_u,
        wrap.repeat_v,
        true,
        ANISOTROPY,
    )
}

/// An sRGB-encoded byte as linear light.
#[must_use]
pub fn srgb_to_linear(c: u8) -> f32 {
    static TABLE: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| srgb_channel_to_linear(i as f32 / 255.0))
    });
    TABLE[usize::from(c)]
}

/// An sRGB-encoded value in `0..=1` as linear light.
#[must_use]
pub fn srgb_channel_to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light as an sRGB-encoded byte, rounded.
#[must_use]
pub fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let encoded = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    unorm8(encoded)
}

/// A value in `0..=1` as a byte, rounded.
fn unorm8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// The plain 2x2 box filter of a `width` by `height` plane down to 1x1, every level below
/// the first, largest first. A side stops halving at one.
fn box_chain(plane: &[f32], width: usize, height: usize) -> Vec<Vec<f32>> {
    let (mut w, mut h) = (width, height);
    let mut levels: Vec<Vec<f32>> = Vec::new();
    while w > 1 || h > 1 {
        let previous = levels.last().map_or(plane, Vec::as_slice);
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = Vec::with_capacity(nw * nh);
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = 0.0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(w - 1);
                    let sy = (y * 2 + dy).min(h - 1);
                    sum += previous[sy * w + sx].clamp(0.0, 1.0);
                }
                next.push(sum * 0.25);
            }
        }
        levels.push(next);
        (w, h) = (nw, nh);
    }
    levels
}

fn coverage(level: &[u8], scale: f32) -> f32 {
    let passing = level
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| f32::from(px[3]) / 255.0 * scale >= CUTOUT_ALPHA)
        .count();
    passing as f32 / (level.len() / 4).max(1) as f32
}

/// Scales the alpha of `level` until as much of it passes the cutoff as `target` asks for.
fn preserve_coverage(level: &mut [u8], target: f32) {
    let (mut lo, mut hi) = (0.25_f32, 8.0_f32);
    for _ in 0..12 {
        let mid = f32::midpoint(lo, hi);
        if coverage(level, mid) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    // Coverage moves in steps, so take whichever side of the last step lands closer.
    let miss = |scale: f32| (coverage(level, scale) - target).abs();
    let scale = if miss(lo) <= miss(hi) { lo } else { hi };
    // Rounding up keeps a texel that passed in the search passing once it is stored
    // in eight bits.
    for px in level.as_chunks_mut::<4>().0 {
        px[3] = (f32::from(px[3]) * scale).ceil().min(255.0) as u8;
    }
}

fn downsample(src: &[u8], w: usize, h: usize, role: TextureRole, srgb: bool) -> Vec<u8> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0.0_f32; 4];
            let mut weight = 0.0_f32;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let sx = (x * 2 + dx).min(w - 1);
                let sy = (y * 2 + dy).min(h - 1);
                let px = &src[(sy * w + sx) * 4..][..4];
                let alpha = f32::from(px[3]) / 255.0;
                // Colour under a cutout is weighted by alpha, so the empty texels
                // around a strand do not bleed their colour into it.
                let k = if role == TextureRole::Cutout {
                    alpha + 1e-3
                } else {
                    1.0
                };
                for c in 0..3 {
                    let v = match role {
                        TextureRole::Normal => f32::from(px[c]) / 127.5 - 1.0,
                        _ if srgb => srgb_to_linear(px[c]),
                        _ => f32::from(px[c]) / 255.0,
                    };
                    sum[c] += v * k;
                }
                sum[3] += alpha;
                weight += k;
            }
            let dst = &mut out[(y * nw + x) * 4..][..4];
            if role == TextureRole::Normal {
                let n = Vec3::new(sum[0], sum[1], sum[2]).normalize_or(Vec3::Z);
                for c in 0..3 {
                    dst[c] = unorm8(n[c] * 0.5 + 0.5);
                }
            } else {
                for c in 0..3 {
                    let v = sum[c] / weight;
                    dst[c] = if srgb { linear_to_srgb(v) } else { unorm8(v) };
                }
            }
            dst[3] = unorm8(sum[3] * 0.25);
        }
    }
    out
}

/// Every mip of `src` below the full-size level, largest first.
fn mip_chain(src: &RgbaImage, role: TextureRole) -> Vec<Vec<u8>> {
    let target = (role == TextureRole::Cutout).then(|| coverage(&src.data, 1.0));
    let (mut w, mut h) = (src.width as usize, src.height as usize);
    let mut levels: Vec<Vec<u8>> = Vec::new();
    while w > 1 || h > 1 {
        let previous = levels.last().map_or(src.data.as_slice(), Vec::as_slice);
        let level = downsample(previous, w, h, role, src.is_srgb);
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        levels.push(level);
    }
    if let Some(target) = target {
        for level in &mut levels {
            preserve_coverage(level, target);
        }
    }
    levels
}

#[cfg(feature = "bc")]
pub use compress::block_compressed;

#[cfg(feature = "bc")]
mod compress {
    use std::{collections::HashSet, num::NonZeroUsize};

    use ashlar_people::cooked::{CookedDrawn, CookedImage, MapEncoding};
    use ctt_intel_texture_compressor::{RgSurface, RgbaSurface, bc5, bc7};

    use crate::CookError;

    /// `drawn` with every map an adapter takes block compressed so held: BC5 for a normal
    /// map, BC7 for any other, in the same levels.
    ///
    /// A map whose first level is not a multiple of four on both sides stays as it was:
    /// an adapter refuses a block-compressed texture of such a size. Each map's block rows
    /// are divided across at most `threads` threads; the bytes are the same however many.
    ///
    /// # Errors
    ///
    /// [`CookError::Part`] for a map that does not hold the bytes its size and levels come
    /// to.
    pub fn block_compressed(
        drawn: &CookedDrawn,
        threads: NonZeroUsize,
    ) -> Result<CookedDrawn, CookError> {
        let normals: HashSet<usize> = drawn
            .materials
            .iter()
            .filter_map(|material| material.base.normal_map_texture.map(|index| index as usize))
            .collect();
        let mut out = drawn.clone();
        for (index, image) in out.images.iter_mut().enumerate() {
            // A map held in a file of its own was compressed, or not, before it went.
            if image.shared.is_some()
                || image.encoding != MapEncoding::Rgba8
                || !image.width.is_multiple_of(4)
                || !image.height.is_multiple_of(4)
            {
                continue;
            }
            *image = compressed(image, index, normals.contains(&index), threads)?;
        }
        Ok(out)
    }

    fn compressed(
        image: &CookedImage,
        index: usize,
        normal: bool,
        threads: NonZeroUsize,
    ) -> Result<CookedImage, CookError> {
        if image.data.len() != image.expected_bytes() {
            return Err(CookError::Part {
                part: format!("map {index}"),
                why: format!(
                    "it holds {} bytes and its levels come to {}",
                    image.data.len(),
                    image.expected_bytes()
                ),
            });
        }
        let encoding = if normal {
            MapEncoding::Bc5
        } else {
            MapEncoding::Bc7
        };
        // The encoder spends its modes on alpha only when told there is some.
        let alpha = image.data.as_chunks::<4>().0.iter().any(|t| t[3] != 255);
        let mut data = Vec::with_capacity(image.data.len() / 4);
        let mut rest = image.data.as_slice();
        for level in 0..image.mip_levels.max(1) {
            let (width, height) = image.level_size(level);
            let (texels, after) = rest.split_at(MapEncoding::Rgba8.level_bytes(width, height));
            rest = after;
            let (padded_width, padded_height) =
                (width.next_multiple_of(4), height.next_multiple_of(4));
            let padded = pad(texels, width, height, padded_width, padded_height);
            data.extend(level_blocks(
                &padded,
                padded_width,
                padded_height,
                normal,
                alpha,
                threads,
            ));
        }
        Ok(CookedImage {
            encoding,
            data,
            ..image.clone()
        })
    }

    /// The blocks of one padded level, its block rows split across up to `threads`
    /// threads. A block's encoding depends on its sixteen texels alone.
    fn level_blocks(
        texels: &[u8],
        width: u32,
        height: u32,
        normal: bool,
        alpha: bool,
        threads: NonZeroUsize,
    ) -> Vec<u8> {
        let block_rows = (height / 4) as usize;
        let per = block_rows.div_ceil(threads.get().min(block_rows).max(1));
        let row_texels = width as usize * 4 * 4;
        let bands: Vec<&[u8]> = texels.chunks(per * row_texels).collect();
        let encode = |band: &[u8]| -> Vec<u8> {
            let rows = u32::try_from(band.len() / (width as usize * 4)).unwrap_or(0);
            if normal {
                let rg: Vec<u8> = band
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|t| [t[0], t[1]])
                    .collect();
                bc5::compress_blocks(&RgSurface::new(&rg, width, rows, width * 2))
            } else {
                let settings = if alpha {
                    bc7::alpha_basic_settings()
                } else {
                    bc7::opaque_basic_settings()
                };
                bc7::compress_blocks(&settings, &RgbaSurface::new(band, width, rows, width * 4))
            }
        };
        if bands.len() <= 1 {
            return bands.first().map_or_else(Vec::new, |band| encode(band));
        }
        std::thread::scope(|scope| {
            let jobs: Vec<_> = bands
                .iter()
                .map(|band| scope.spawn(|| encode(band)))
                .collect();
            jobs.into_iter()
                .flat_map(|job| job.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
                .collect()
        })
    }

    /// A level grown to whole blocks by repeating its last row and column, so a block that
    /// overhangs the level reads texels that belong to it.
    fn pad(
        texels: &[u8],
        width: u32,
        height: u32,
        padded_width: u32,
        padded_height: u32,
    ) -> Vec<u8> {
        if (width, height) == (padded_width, padded_height) {
            return texels.to_vec();
        }
        let (width, height) = (width as usize, height as usize);
        let mut out = Vec::with_capacity(padded_width as usize * padded_height as usize * 4);
        for y in 0..padded_height as usize {
            let row = &texels[y.min(height - 1) * width * 4..][..width * 4];
            out.extend_from_slice(row);
            for _ in width..padded_width as usize {
                out.extend_from_slice(&row[(width - 1) * 4..]);
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use ashlar_people::cooked::{CookedMaterial, MaterialKind};

        use super::*;
        use crate::recipe::standard_default;

        fn map(width: u32, height: u32, levels: u32, texel: [u8; 4]) -> CookedImage {
            let mut image = CookedImage::inline(
                width,
                height,
                true,
                levels,
                MapEncoding::Rgba8,
                Vec::new(),
                true,
                false,
                true,
                4,
            );
            image.data = texel.repeat(image.expected_bytes() / 4);
            image
        }

        fn drawn(images: Vec<CookedImage>, normal: Option<u32>) -> CookedDrawn {
            CookedDrawn {
                materials: vec![CookedMaterial {
                    kind: MaterialKind::Standard,
                    base: ashlar_people::cooked::CookedStandard {
                        normal_map_texture: normal,
                        ..standard_default()
                    },
                }],
                images,
                ..CookedDrawn::default()
            }
        }

        const ONE: NonZeroUsize = NonZeroUsize::MIN;

        #[test]
        fn a_map_with_all_its_levels_comes_out_a_quarter_the_size_or_a_block_a_level() {
            // Not square: a brow map is twice as wide as it is tall.
            let plain = drawn(vec![map(16, 8, 5, [200, 120, 40, 255])], None);
            let out = block_compressed(&plain, ONE).expect("it compresses");
            let compressed = &out.images[0];
            assert_eq!(compressed.encoding, MapEncoding::Bc7);
            // 16x8, 8x4, 4x2, 2x1, 1x1: eight blocks, two, and one each for the last three.
            assert_eq!(compressed.data.len(), (8 + 2 + 1 + 1 + 1) * 16);
            assert_eq!(compressed.data.len(), compressed.expected_bytes());
            assert_eq!(
                (
                    compressed.repeat_u,
                    compressed.repeat_v,
                    compressed.anisotropy
                ),
                (true, false, 4)
            );
            compressed.check(0).expect("a valid map");
        }

        #[test]
        fn a_normal_map_is_bc5_and_the_threads_change_no_byte() {
            let images = vec![
                map(64, 32, 7, [200, 120, 40, 255]),
                map(64, 32, 7, [128, 140, 250, 255]),
            ];
            let plain = drawn(images, Some(1));
            let one = block_compressed(&plain, ONE).expect("it compresses");
            let four =
                block_compressed(&plain, NonZeroUsize::new(4).expect("four")).expect("again");
            assert_eq!(one.images[0].encoding, MapEncoding::Bc7);
            assert_eq!(one.images[1].encoding, MapEncoding::Bc5);
            assert_eq!(one, four);
        }

        #[test]
        fn a_map_no_adapter_would_take_compressed_stays_plain() {
            let plain = drawn(vec![map(6, 6, 1, [0, 0, 0, 255])], None);
            assert_eq!(block_compressed(&plain, ONE).expect("nothing to do"), plain);
        }

        #[test]
        fn a_map_short_of_its_bytes_is_an_error() {
            let mut image = map(16, 16, 5, [0, 0, 0, 255]);
            image.data.truncate(100);
            let error = block_compressed(&drawn(vec![image], None), ONE)
                .expect_err("a short map is refused");
            assert!(error.to_string().contains("map 0"), "{error}");
        }

        #[test]
        fn a_short_level_is_padded_with_its_own_edge() {
            let texels = [[1, 1, 1, 1], [2, 2, 2, 2]].concat();
            let padded = pad(&texels, 2, 1, 4, 4);
            assert_eq!(padded.len(), 64);
            for row in padded.chunks(16) {
                assert_eq!(row, [[1; 4], [2; 4], [2; 4], [2; 4]].concat());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ashlar_people_skin::make_planes;

    use super::*;

    fn strands(width: u32, height: u32) -> RgbaImage {
        // Soft-edged strands of uneven width and spacing, like a combed hair card.
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let along = x as f32 + 0.3 * y as f32;
                let wave = 0.5 + 0.5 * (along * 1.3).sin() * (along * 0.37 + 1.0).sin();
                let alpha = ((wave - 0.55) * 4.0).clamp(0.0, 1.0);
                data.extend_from_slice(&[200, 120, 60, (alpha * 255.0) as u8]);
            }
        }
        RgbaImage {
            width,
            height,
            is_srgb: true,
            data,
        }
    }

    #[test]
    fn mips_run_down_to_one_texel_and_fill_the_image() {
        let image = rgba_to_cooked(&strands(64, 64), TextureRole::Color, TextureWrap::CLAMP);
        assert_eq!(image.mip_levels, 7);
        let texels: usize = (0..7).map(|level| (64usize >> level).pow(2)).sum();
        assert_eq!(image.data.len(), texels * 4);
        image.check(0).expect("a valid map");
        // A map twice as wide as it is tall halves to 1x1 as well.
        let wide = rgba_to_cooked(&strands(64, 32), TextureRole::Color, TextureWrap::CLAMP);
        assert_eq!(wide.mip_levels, 7);
        wide.check(0).expect("a valid map");
    }

    #[test]
    fn level_zero_is_the_bake_as_it_was() {
        let src = strands(32, 16);
        let image = rgba_to_cooked(&src, TextureRole::Color, TextureWrap::CLAMP);
        assert_eq!(&image.data[..src.data.len()], src.data.as_slice());
    }

    #[test]
    fn cutout_mips_keep_the_strand_coverage_a_plain_average_loses() {
        for (width, height) in [(64, 64), (64, 32)] {
            let src = strands(width, height);
            let full = coverage(&src.data, 1.0);
            let plain = mip_chain(&src, TextureRole::Color);
            let cutout = mip_chain(&src, TextureRole::Cutout);
            // Averaging thins the strands until the card is empty. The cutout mips hold
            // the share of texels that pass the cutoff close to the full-size map's.
            assert!(coverage(&plain[3], 1.0) < full * 0.25);
            // The wide map's fourth level is 8x4, where one texel is three per cent.
            let checked = if width == height { 4 } else { 3 };
            for (level, mip) in cutout.iter().take(checked).enumerate() {
                let kept = (coverage(mip, 1.0) - full).abs();
                assert!(kept < 0.08, "{width}x{height} mip {level} is off by {kept}");
            }
            // The strand keeps its own colour and does not darken towards the empty texels.
            assert!(cutout[2][0].abs_diff(200) <= 2);
        }
    }

    #[test]
    fn normal_mips_stay_unit_length() {
        for (width, height) in [(4, 4), (8, 2)] {
            let mut data = Vec::new();
            for i in 0..width * height {
                let tilt = if i % 2 == 0 { 200 } else { 56 };
                data.extend_from_slice(&[tilt, 128, 200, 255]);
            }
            let src = RgbaImage {
                width,
                height,
                is_srgb: false,
                data,
            };
            for level in mip_chain(&src, TextureRole::Normal) {
                for px in level.as_chunks::<4>().0 {
                    let n = Vec3::new(
                        f32::from(px[0]) / 127.5 - 1.0,
                        f32::from(px[1]) / 127.5 - 1.0,
                        f32::from(px[2]) / 127.5 - 1.0,
                    );
                    assert!((n.length() - 1.0).abs() < 0.03, "{width}x{height}: {n}");
                }
            }
        }
    }

    #[test]
    fn data_maps_are_stored_as_they_are_and_not_as_colour() {
        let n = 256 * 256;
        let planes = make_planes(
            256,
            0.0,
            vec![[0.5; 3]; n],
            vec![[0.0, 0.0, 1.0]; n],
            vec![0.5; n],
            vec![0.5; n],
            vec![0.0; n],
            None,
        );
        let (colour, _, orm) = planes_to_cooked_pbr(&planes, TextureWrap::CLAMP);
        assert!(colour.srgb);
        assert!(!orm.srgb, "the ORM map is data");
        // Occlusion and roughness of a half are stored as a half at every level, with no
        // sRGB curve and no dither on them.
        for texel in orm.data.as_chunks::<4>().0 {
            assert_eq!(texel[..3], [128, 128, 0]);
        }
        let data = rgba_to_cooked(
            &RgbaImage {
                width: 8,
                height: 4,
                is_srgb: false,
                data: [128, 64, 0, 255].repeat(32),
            },
            TextureRole::Data,
            TextureWrap::CLAMP,
        );
        assert!(!data.srgb);
        for texel in data.data.as_chunks::<4>().0 {
            assert_eq!(*texel, [128, 64, 0, 255]);
        }
    }

    #[test]
    fn a_card_atlas_keeps_its_strands_alpha_averaged_down_the_chain() {
        let n = 256 * 256;
        let opacity: Vec<f32> = (0..n).map(|i| if i % 2 == 0 { 1.0 } else { 0.0 }).collect();
        let planes = make_planes(
            256,
            0.0,
            vec![[0.2, 0.1, 0.05]; n],
            vec![[0.0, 0.0, 1.0]; n],
            vec![1.0; n],
            vec![0.5; n],
            vec![0.0; n],
            Some(opacity),
        );
        let (colour, normal) = card_planes_to_cooked(&planes, TextureWrap::CLAMP);
        colour.check(0).expect("a valid map");
        normal.check(1).expect("a valid map");
        let texels = colour.data.as_chunks::<4>().0;
        assert_eq!(texels[0][3], 255);
        assert_eq!(texels[1][3], 0);
        // Every level below the first is half strand.
        for texel in &texels[n..] {
            assert_eq!(texel[3], 128);
        }
    }
}
