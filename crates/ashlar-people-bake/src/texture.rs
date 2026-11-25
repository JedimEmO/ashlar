//! Uploads baked [`RgbaImage`]s with a full mip chain and anisotropic sampling.
//!
//! A character is seen from a portrait distance and from across a room. Without
//! mips the weave of a coat and the strands of a hair card shimmer at range, so
//! every map is filtered here on the way to the GPU.

use ashlar_people_skin::RgbaImage;
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

/// What a map holds, which decides how its mips are filtered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureRole {
    /// Base colour. Averaged in linear light when the source is sRGB.
    Color,
    /// Base colour whose alpha is tested against a cutoff, as on hair cards and lashes.
    /// Each mip keeps the coverage of the full-size map so thin strands survive at range.
    Cutout,
    /// Tangent-space normals. Averaged and renormalised.
    Normal,
    /// Occlusion, roughness, metallic or any other linear data.
    Data,
}

/// How a map repeats along each axis.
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

/// The alpha cutoff the coverage of a [`TextureRole::Cutout`] map is preserved at.
pub const CUTOUT_ALPHA: f32 = 0.5;

fn srgb_to_linear(c: u8) -> f32 {
    static TABLE: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    TABLE[usize::from(c)]
}

fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let encoded = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0 + 0.5) as u8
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
                    dst[c] = ((n[c] * 0.5 + 0.5) * 255.0 + 0.5) as u8;
                }
            } else {
                for c in 0..3 {
                    let v = sum[c] / weight;
                    dst[c] = if srgb {
                        linear_to_srgb(v)
                    } else {
                        (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                    };
                }
            }
            dst[3] = (sum[3] * 0.25 * 255.0 + 0.5) as u8;
        }
    }
    out
}

/// Builds every mip of `src` below the full-size level, largest first.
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

/// Trilinear, 16× anisotropic sampler for a baked map.
pub fn filtered_sampler(wrap: TextureWrap) -> ImageSampler {
    let address = |repeat| {
        if repeat {
            ImageAddressMode::Repeat
        } else {
            ImageAddressMode::ClampToEdge
        }
    };
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: address(wrap.repeat_u),
        address_mode_v: address(wrap.repeat_v),
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 16,
        ..default()
    })
}

/// Converts a baked map into a Bevy [`Image`] with mips and a filtered sampler.
pub fn texture_image(src: &RgbaImage, role: TextureRole, wrap: TextureWrap) -> Image {
    let mips = mip_chain(src, role);
    let mut data = Vec::with_capacity(src.data.len() * 4 / 3 + 16);
    data.extend_from_slice(&src.data);
    for level in &mips {
        data.extend_from_slice(level);
    }
    let mut image = Image::new(
        Extent3d {
            width: src.width,
            height: src.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        src.data.clone(),
        if src.is_srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = mips.len() as u32 + 1;
    image.data = Some(data);
    image.sampler = filtered_sampler(wrap);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strands() -> RgbaImage {
        // Soft-edged strands of uneven width and spacing, like a combed hair card.
        let size = 64u32;
        let mut data = Vec::new();
        for y in 0..size {
            for x in 0..size {
                let along = x as f32 + 0.3 * y as f32;
                let wave = 0.5 + 0.5 * (along * 1.3).sin() * (along * 0.37 + 1.0).sin();
                let alpha = ((wave - 0.55) * 4.0).clamp(0.0, 1.0);
                data.extend_from_slice(&[200, 120, 60, (alpha * 255.0) as u8]);
            }
        }
        RgbaImage {
            width: size,
            height: size,
            is_srgb: true,
            data,
        }
    }

    #[test]
    fn mips_run_down_to_one_texel_and_fill_the_image() {
        let image = texture_image(&strands(), TextureRole::Color, TextureWrap::CLAMP);
        assert_eq!(image.texture_descriptor.mip_level_count, 7);
        let texels: usize = (0..7).map(|level| (64usize >> level).pow(2)).sum();
        assert_eq!(image.data.as_ref().map(Vec::len), Some(texels * 4));
    }

    #[test]
    fn cutout_mips_keep_the_strand_coverage_a_plain_average_loses() {
        let src = strands();
        let full = coverage(&src.data, 1.0);
        let plain = mip_chain(&src, TextureRole::Color);
        let cutout = mip_chain(&src, TextureRole::Cutout);
        // Averaging thins the strands until the card is empty. The cutout mips hold the
        // share of texels that pass the cutoff close to the full-size map's.
        assert!(coverage(&plain[3], 1.0) < full * 0.25);
        for (level, mip) in cutout.iter().take(4).enumerate() {
            let kept = (coverage(mip, 1.0) - full).abs();
            assert!(kept < 0.08, "mip {level} is off by {kept}");
        }
        // The strand keeps its own colour and does not darken towards the empty texels.
        assert!(cutout[2][0].abs_diff(200) <= 2);
    }

    #[test]
    fn normal_mips_stay_unit_length() {
        let mut data = Vec::new();
        for i in 0..16u32 {
            let tilt = if i % 2 == 0 { 200 } else { 56 };
            data.extend_from_slice(&[tilt, 128, 200, 255]);
        }
        let src = RgbaImage {
            width: 4,
            height: 4,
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
                assert!((n.length() - 1.0).abs() < 0.03, "{n}");
            }
        }
    }
}
