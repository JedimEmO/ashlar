//! Texture mipmap generation and KTX2 / block-compressed encoding routed directly through
//! `ashlar-material` (`mips` Toksvig roughness widening + exact cutout coverage, and `ktx2`
//! Raw / BC7+BC5 / ASTC 4×4 writers).

use std::{
    collections::{HashMap, HashSet},
    num::NonZeroUsize,
};

use ashlar_material::{
    bake::{Dither, Encoded, PlaneFormat, Planes},
    ktx2::{self, BlockFormat},
};
pub use ashlar_material::{export::TextureEncoding, ktx2::Supercompression};
use ashlar_people::cooked::{CookedDrawn, CookedImage, MapEncoding};
use ashlar_people_skin::{RgbaImage, make_planes};

use crate::CookError;

/// The alpha cutoff coverage is preserved at for hair cards and eyelashes.
pub const CUTOUT_ALPHA: f32 = ashlar_material::mips::COVERAGE_CUTOFF;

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

/// Convert an `ashlar-material` [`Encoded`] mip chain into an inline `Rgba8` [`CookedImage`].
#[must_use]
pub fn encoded_to_cooked_image(
    encoded: &Encoded,
    resolution: u32,
    wrap: TextureWrap,
) -> CookedImage {
    let total: usize = encoded.mips.iter().map(Vec::len).sum();
    let mut data = Vec::with_capacity(total);
    for mip in &encoded.mips {
        data.extend_from_slice(mip);
    }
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
        16,
    )
}

/// Filter and encode a full PBR triplet `(albedo, normal, orm)` from `ashlar-material`
/// [`Planes`] using `ashlar_material::mips` (Toksvig roughness widening + renormalised
/// normals + exact cutout alpha coverage when `planes.opacity` is `Some`).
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

fn srgb_u8_to_linear(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn rgba_to_planes(albedo: &RgbaImage, normal_img: Option<&RgbaImage>, cutout: bool) -> Planes {
    let n = (albedo.width as usize) * (albedo.height as usize);
    let mut base_color = Vec::with_capacity(n);
    let mut opacity = cutout.then(|| Vec::with_capacity(n));
    for px in albedo.data.as_chunks::<4>().0 {
        let rgb = if albedo.is_srgb {
            [
                srgb_u8_to_linear(px[0]),
                srgb_u8_to_linear(px[1]),
                srgb_u8_to_linear(px[2]),
            ]
        } else {
            [
                f32::from(px[0]) / 255.0,
                f32::from(px[1]) / 255.0,
                f32::from(px[2]) / 255.0,
            ]
        };
        base_color.push(rgb);
        if let Some(op) = &mut opacity {
            op.push(f32::from(px[3]) / 255.0);
        }
    }
    let normal = if let Some(norm) = normal_img {
        norm.data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| {
                let x = f32::from(px[0]) / 127.5 - 1.0;
                let y = f32::from(px[1]) / 127.5 - 1.0;
                let z = f32::from(px[2]) / 127.5 - 1.0;
                let len = (x * x + y * y + z * z).sqrt();
                if len > 1e-6 {
                    [x / len, y / len, z / len]
                } else {
                    [0.0, 0.0, 1.0]
                }
            })
            .collect()
    } else {
        vec![[0.0, 0.0, 1.0]; n]
    };
    make_planes(
        albedo.width,
        0.0,
        base_color,
        normal,
        vec![1.0; n],
        vec![0.5; n],
        vec![0.0; n],
        opacity,
    )
}

/// Filter and encode a full PBR triplet `(albedo, normal, orm)` from `ashlar-material`
/// [`Planes`] at `target_size` (using the exact Toksvig mip level if `target_size < planes.resolution`).
#[must_use]
pub fn planes_to_cooked_pbr_at(
    planes: &Planes,
    target_size: u32,
    wrap: TextureWrap,
) -> (CookedImage, CookedImage, CookedImage) {
    if target_size > 0 && target_size < planes.resolution {
        let chain = planes.mips();
        if let Some(level) = chain.iter().find(|p| p.resolution <= target_size) {
            return planes_to_cooked_pbr(level, wrap);
        }
    }
    planes_to_cooked_pbr(planes, wrap)
}

/// Filter and encode a single color or cutout [`RgbaImage`] through `ashlar_material::mips`
/// (with a rectangular linear-light fallback when `width != height`).
#[must_use]
pub fn color_rgba_to_cooked(src: &RgbaImage, cutout: bool, wrap: TextureWrap) -> CookedImage {
    if src.width != src.height {
        return rect_rgba_to_cooked(src, wrap);
    }
    let planes = rgba_to_planes(src, None, cutout);
    let set = planes.encode_mips(Dither::Ordered);
    if !cutout {
        // Keep exact box-filtered alpha channel for alpha-blended maps (brows, beard).
        let alpha_mips = alpha_box_mips(src);
        let mut combined = Vec::with_capacity(src.data.len() * 4 / 3 + 16);
        for (rgb_mip, a_mip) in set.base_color.mips.iter().zip(&alpha_mips) {
            for (px, &a) in rgb_mip.as_chunks::<4>().0.iter().zip(a_mip) {
                combined.extend_from_slice(&[px[0], px[1], px[2], a]);
            }
        }
        return CookedImage::inline(
            src.width,
            src.height,
            src.is_srgb,
            u32::try_from(set.base_color.mips.len()).unwrap_or(1),
            MapEncoding::Rgba8,
            combined,
            wrap.repeat_u,
            wrap.repeat_v,
            true,
            16,
        );
    }
    encoded_to_cooked_image(&set.base_color, set.resolution, wrap)
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let enc = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (enc * 255.0 + 0.5) as u8
}

/// Linear-light 2×2 box-filtered mip chain for non-square RGBA images (e.g. rectangular brow maps).
fn rect_rgba_to_cooked(src: &RgbaImage, wrap: TextureWrap) -> CookedImage {
    let mut w = src.width as usize;
    let mut h = src.height as usize;
    let mut current: Vec<[f32; 4]> = src
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| {
            let c = |b: u8| {
                if src.is_srgb {
                    srgb_u8_to_linear(b)
                } else {
                    f32::from(b) / 255.0
                }
            };
            [c(px[0]), c(px[1]), c(px[2]), f32::from(px[3]) / 255.0]
        })
        .collect();
    let mut data = Vec::with_capacity(src.data.len() * 4 / 3 + 16);
    data.extend_from_slice(&src.data);
    let mut mip_levels = 1u32;
    while w > 1 || h > 1 {
        let nw = (w / 2).max(1);
        let nh = (h / 2).max(1);
        let mut next = Vec::with_capacity(nw * nh);
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0.0_f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(w - 1);
                    let sy = (y * 2 + dy).min(h - 1);
                    let p = current[sy * w + sx];
                    for c in 0..4 {
                        acc[c] += p[c] * 0.25;
                    }
                }
                for &val in acc.iter().take(3) {
                    data.push(if src.is_srgb {
                        linear_to_srgb_u8(val)
                    } else {
                        (val.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                    });
                }
                data.push((acc[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                next.push(acc);
            }
        }
        current = next;
        w = nw;
        h = nh;
        mip_levels += 1;
    }
    CookedImage::inline(
        src.width,
        src.height,
        src.is_srgb,
        mip_levels,
        MapEncoding::Rgba8,
        data,
        wrap.repeat_u,
        wrap.repeat_v,
        true,
        16,
    )
}

/// Filter and encode an albedo + tangent-normal pair (such as hair or beard textures) through
/// `ashlar_material::mips`.
#[must_use]
pub fn hair_rgba_to_cooked(
    albedo: &RgbaImage,
    normal: &RgbaImage,
    cutout: bool,
    wrap: TextureWrap,
) -> (CookedImage, CookedImage) {
    let planes = rgba_to_planes(albedo, Some(normal), cutout);
    let set = planes.encode_mips(Dither::Ordered);
    let res = set.resolution;
    let color = if cutout {
        encoded_to_cooked_image(&set.base_color, res, wrap)
    } else {
        let alpha_mips = alpha_box_mips(albedo);
        let mut combined = Vec::with_capacity(albedo.data.len() * 4 / 3 + 16);
        for (rgb_mip, a_mip) in set.base_color.mips.iter().zip(&alpha_mips) {
            for (px, &a) in rgb_mip.as_chunks::<4>().0.iter().zip(a_mip) {
                combined.extend_from_slice(&[px[0], px[1], px[2], a]);
            }
        }
        CookedImage::inline(
            albedo.width,
            albedo.height,
            albedo.is_srgb,
            u32::try_from(set.base_color.mips.len()).unwrap_or(1),
            MapEncoding::Rgba8,
            combined,
            wrap.repeat_u,
            wrap.repeat_v,
            true,
            16,
        )
    };
    let norm = encoded_to_cooked_image(&set.normal, res, wrap);
    (color, norm)
}

/// Box-filter the linear alpha channel for alpha-blended (non-cutout) maps.
fn alpha_box_mips(src: &RgbaImage) -> Vec<Vec<u8>> {
    let mut w = src.width as usize;
    let mut h = src.height as usize;
    let mut current: Vec<f32> = src
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| f32::from(px[3]) / 255.0)
        .collect();
    let mut out = vec![
        current
            .iter()
            .map(|&a| (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect(),
    ];
    while w > 1 || h > 1 {
        let nw = (w / 2).max(1);
        let nh = (h / 2).max(1);
        let mut next = vec![0.0_f32; nw * nh];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = 0.0_f32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(w - 1);
                    let sy = (y * 2 + dy).min(h - 1);
                    sum += current[sy * w + sx];
                }
                next[y * nw + x] = sum * 0.25;
            }
        }
        out.push(
            next.iter()
                .map(|&a| (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
                .collect(),
        );
        current = next;
        w = nw;
        h = nh;
    }
    out
}

/// Convert an inline `Rgba8` [`CookedImage`] into an `ashlar_material::bake::Encoded` mip stack.
pub(crate) fn cooked_image_to_encoded(image: &CookedImage) -> Result<Encoded, CookError> {
    if image.encoding != MapEncoding::Rgba8 || image.external_path.is_some() {
        return Err(CookError::Part {
            part: "map".into(),
            why: "expected an inline Rgba8 map".into(),
        });
    }
    if image.width != image.height {
        return Err(CookError::Part {
            part: "map".into(),
            why: format!(
                "KTX2 requires square maps, got {}x{}",
                image.width, image.height
            ),
        });
    }
    let format = if image.srgb {
        PlaneFormat::Rgba8Srgb
    } else {
        PlaneFormat::Rgba8Unorm
    };
    let mut mips = Vec::with_capacity(image.mip_levels.max(1) as usize);
    let mut rest = image.data.as_slice();
    for level in 0..image.mip_levels.max(1) {
        let (w, h) = image.level_size(level);
        let bytes = MapEncoding::Rgba8.level_bytes(w, h);
        let (head, tail) = rest
            .split_at_checked(bytes)
            .ok_or_else(|| CookError::Part {
                part: "map".into(),
                why: format!("truncated mip level {level}"),
            })?;
        mips.push(head.to_vec());
        rest = tail;
    }
    Ok(Encoded { format, mips })
}

/// Which image indices in `drawn` are sampled as normal maps.
fn normal_image_indices(drawn: &CookedDrawn) -> HashSet<usize> {
    drawn
        .materials
        .iter()
        .filter_map(|mat| mat.base.normal_map_texture.map(|idx| idx as usize))
        .collect()
}

/// Encode every inline map in `drawn` as an external `.ktx2` file via `ashlar-material::ktx2`,
/// deduplicated by BLAKE3 hash under `directory` (e.g. `"maps"`).
///
/// Updates each [`CookedImage`] in `drawn` in-place to set `external_path`, update `encoding`
/// (`Rgba8`, `Bc7` + `Bc5` normals, or `Astc4x4`), and clear inline `data`.
///
/// # Errors
///
/// Returns [`CookError`] if an encoder feature (`bc`/`astc`) is missing or KTX2 writing fails.
pub fn externalize_maps(
    drawn: &mut CookedDrawn,
    directory: &str,
    encoding: TextureEncoding,
    supercompression: Supercompression,
    threads: Option<NonZeroUsize>,
) -> Result<Vec<(String, Vec<u8>)>, CookError> {
    let normals = normal_image_indices(drawn);
    let mut written: HashMap<String, Vec<u8>> = HashMap::new();
    let prefix = directory.trim_matches('/');

    for (idx, image) in drawn.images.iter_mut().enumerate() {
        if image.external_path.is_some() {
            continue;
        }
        let encoded = cooked_image_to_encoded(image)?;
        let is_normal = normals.contains(&idx);
        let (bytes, target_encoding) = encode_ktx2(
            &encoded,
            image.width,
            image.srgb,
            is_normal,
            encoding,
            supercompression,
            threads,
        )?;
        let hash = blake3::hash(&bytes).to_hex();
        let rel_path = if prefix.is_empty() {
            format!("{}.ktx2", &hash[..16])
        } else {
            format!("{prefix}/{}.ktx2", &hash[..16])
        };
        written.entry(rel_path.clone()).or_insert(bytes);
        image.encoding = target_encoding;
        image.external_path = Some(rel_path);
        image.data.clear();
    }

    let mut files: Vec<(String, Vec<u8>)> = written.into_iter().collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

fn encode_ktx2(
    encoded: &Encoded,
    resolution: u32,
    srgb: bool,
    is_normal: bool,
    encoding: TextureEncoding,
    supercompression: Supercompression,
    threads: Option<NonZeroUsize>,
) -> Result<(Vec<u8>, MapEncoding), CookError> {
    let map_err = |err: ktx2::Ktx2Error| CookError::Part {
        part: "ktx2".into(),
        why: err.to_string(),
    };
    let can_block = resolution.is_multiple_of(4);
    match encoding {
        TextureEncoding::BlockCompressed if can_block => {
            let (fmt, out_enc) = if is_normal {
                (BlockFormat::Bc5Unorm, MapEncoding::Bc5)
            } else if srgb {
                (BlockFormat::Bc7Srgb, MapEncoding::Bc7)
            } else {
                (BlockFormat::Bc7Unorm, MapEncoding::Bc7)
            };
            let bytes =
                ktx2::write_block_with_threads(encoded, resolution, fmt, supercompression, threads)
                    .map_err(map_err)?;
            Ok((bytes, out_enc))
        }
        TextureEncoding::Astc if can_block => {
            let fmt = if is_normal {
                BlockFormat::Astc4x4Normal
            } else if srgb {
                BlockFormat::Astc4x4Srgb
            } else {
                BlockFormat::Astc4x4Unorm
            };
            let bytes =
                ktx2::write_block_with_threads(encoded, resolution, fmt, supercompression, threads)
                    .map_err(map_err)?;
            Ok((bytes, MapEncoding::Astc4x4))
        }
        _ => {
            let bytes = ktx2::write_with(encoded, resolution, supercompression).map_err(map_err)?;
            Ok((bytes, MapEncoding::Rgba8))
        }
    }
}

/// Transcode inline maps in `drawn` to BC7 (color/ORM) and BC5 (normals) via
/// `ashlar-material`'s parallel block encoder. Maps whose dimensions are not multiples of 4
/// or already externalized are left unchanged.
#[cfg(feature = "bc")]
#[must_use]
pub fn block_compressed(drawn: &CookedDrawn) -> CookedDrawn {
    let normals = normal_image_indices(drawn);
    let mut out = drawn.clone();
    for (idx, image) in out.images.iter_mut().enumerate() {
        if image.encoding != MapEncoding::Rgba8
            || image.external_path.is_some()
            || !image.width.is_multiple_of(4)
            || image.width != image.height
        {
            continue;
        }
        let Ok(encoded) = cooked_image_to_encoded(image) else {
            continue;
        };
        let is_normal = normals.contains(&idx);
        let (fmt, target_enc) = if is_normal {
            (BlockFormat::Bc5Unorm, MapEncoding::Bc5)
        } else if image.srgb {
            (BlockFormat::Bc7Srgb, MapEncoding::Bc7)
        } else {
            (BlockFormat::Bc7Unorm, MapEncoding::Bc7)
        };
        let Ok(ktx_bytes) = ktx2::write_block_with_threads(
            &encoded,
            image.width,
            fmt,
            Supercompression::None,
            None,
        ) else {
            continue;
        };
        if let Some(raw_levels) = extract_uncompressed_ktx2_levels(&ktx_bytes, image.mip_levels) {
            image.encoding = target_enc;
            image.data = raw_levels;
        }
    }
    out
}

/// Extract concatenated mip level bytes (largest first) from an uncompressed KTX2 container
/// written by `ashlar_material::ktx2::write_block_with_threads`.
#[cfg(feature = "bc")]
fn extract_uncompressed_ktx2_levels(ktx2: &[u8], levels: u32) -> Option<Vec<u8>> {
    let count = levels.max(1) as usize;
    let index_end = ktx2::HEADER_BYTES.checked_add(count.checked_mul(24)?)?;
    if ktx2.len() < index_end {
        return None;
    }
    let mut out = Vec::new();
    for level in 0..count {
        let base = ktx2::HEADER_BYTES + level * 24;
        let offset = u64::from_le_bytes(ktx2[base..base + 8].try_into().ok()?) as usize;
        let byte_len = u64::from_le_bytes(ktx2[base + 8..base + 16].try_into().ok()?) as usize;
        let slice = ktx2.get(offset..offset.checked_add(byte_len)?)?;
        out.extend_from_slice(slice);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn externalize_maps_writes_valid_deduplicated_ktx2() {
        let src = RgbaImage {
            width: 16,
            height: 16,
            is_srgb: true,
            data: [180, 140, 120, 255].repeat(16 * 16),
        };
        let cooked = color_rgba_to_cooked(&src, false, TextureWrap::CLAMP);
        assert_eq!(cooked.mip_levels, 5);
        assert_eq!(cooked.data.len(), cooked.expected_bytes());

        let mut drawn = CookedDrawn {
            images: vec![cooked.clone(), cooked],
            ..CookedDrawn::default()
        };
        let files = externalize_maps(
            &mut drawn,
            "maps",
            TextureEncoding::Raw,
            Supercompression::Zstd,
            NonZeroUsize::new(1),
        )
        .expect("externalize");
        assert_eq!(files.len(), 1, "identical images deduplicate to one ktx2");
        assert_eq!(drawn.images[0].external_path, drawn.images[1].external_path);
        assert_eq!(drawn.images[0].data, [] as [u8; 0]);
        let info = ktx2::inspect(&files[0].1).expect("valid ktx2");
        assert_eq!((info.width, info.height, info.levels), (16, 16, 5));
        assert_eq!(info.supercompression, ktx2::ZSTD_SCHEME);
    }
}
