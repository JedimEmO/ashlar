//! Shared image buffer and [`ashlar_material::bake::Planes`] conversion helpers.

use ashlar_material::bake::{Dither, Planes, TextureSet};

/// Raw RGBA8 image buffer produced by procedural bakers.
#[derive(Clone, Debug)]
pub struct RgbaImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// True if RGB channels are sRGB-encoded (albedo); false if linear (normal, ORM).
    pub is_srgb: bool,
    /// Tightly packed row-major RGBA8 bytes (`width * height * 4`).
    pub data: Vec<u8>,
}

/// Convert a baked [`TextureSet`] (level 0) into `(albedo, normal, orm)` [`RgbaImage`]s.
///
/// Note: `ashlar-material` bakes UV-space normals `(-dH/du, -dH/dv, 1)` where image rows
/// increase in `+V`; `flip_normal_y` can flip the green channel when targeting OpenGL/Mikk
/// tangent space directly (the Bevy runtime flips it via `NormalMap` / material convention,
/// whereas software renderers / glTF expect `+Y` OpenGL convention).
#[must_use]
pub fn texture_set_to_rgba(
    set: &TextureSet,
    flip_normal_y: bool,
) -> (RgbaImage, RgbaImage, RgbaImage) {
    let size = set.resolution;
    let albedo = RgbaImage {
        width: size,
        height: size,
        is_srgb: true,
        data: set.base_color.mips[0].clone(),
    };
    let mut normal_data = set.normal.mips[0].clone();
    if flip_normal_y {
        for px in normal_data.as_chunks_mut::<4>().0 {
            px[1] = 255 - px[1];
        }
    }
    let normal = RgbaImage {
        width: size,
        height: size,
        is_srgb: false,
        data: normal_data,
    };
    let orm = RgbaImage {
        width: size,
        height: size,
        is_srgb: false,
        data: set.orm.mips[0].clone(),
    };
    (albedo, normal, orm)
}

/// Encode `f32` [`Planes`] to level-0 `(albedo, normal, orm)` [`RgbaImage`]s.
#[must_use]
pub fn planes_to_rgba(planes: &Planes, flip_normal_y: bool) -> (RgbaImage, RgbaImage, RgbaImage) {
    let set = planes.encode(Dither::Ordered);
    texture_set_to_rgba(&set, flip_normal_y)
}

/// Build an [`ashlar_material::bake::Planes`] from linear albedo, tangent-space normal,
/// ORM, and optional alpha opacity planes (ready for `ashlar-material` Toksvig mipmaps & KTX2).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn make_planes(
    resolution: u32,
    normal_strength: f32,
    base_color: Vec<[f32; 3]>,
    normal: Vec<[f32; 3]>,
    occlusion: Vec<f32>,
    roughness: Vec<f32>,
    metallic: Vec<f32>,
    opacity: Option<Vec<f32>>,
) -> Planes {
    Planes {
        resolution,
        normal_strength,
        base_color,
        roughness,
        metallic,
        occlusion,
        normal,
        height: None,
        emissive: None,
        opacity,
    }
}

/// Downsample an RGBA8 image cleanly by an exact power-of-two factor (used only when a
/// caller asks for a preview thumbnail smaller than `ashlar-material`'s `MIN_RESOLUTION = 256`).
#[must_use]
pub fn downsample_rgba(src: &RgbaImage, target_size: u32) -> RgbaImage {
    if src.width == target_size && src.height == target_size {
        return src.clone();
    }
    let sw = src.width as usize;
    let sh = src.height as usize;
    let tw = target_size.max(1) as usize;
    let th = target_size.max(1) as usize;
    let mut data = vec![0u8; tw * th * 4];
    for ty in 0..th {
        let sy0 = (ty * sh) / th;
        let sy1 = (((ty + 1) * sh) / th).max(sy0 + 1).min(sh);
        for tx in 0..tw {
            let sx0 = (tx * sw) / tw;
            let sx1 = (((tx + 1) * sw) / tw).max(sx0 + 1).min(sw);
            let mut acc = [0.0_f32; 4];
            let mut count = 0.0_f32;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let o = (sy * sw + sx) * 4;
                    for c in 0..4 {
                        let v = f32::from(src.data[o + c]) / 255.0;
                        acc[c] += if src.is_srgb && c < 3 {
                            srgb_to_linear(v)
                        } else {
                            v
                        };
                    }
                    count += 1.0;
                }
            }
            let inv = 1.0 / count.max(1.0);
            let out_o = (ty * tw + tx) * 4;
            for c in 0..4 {
                let v = acc[c] * inv;
                let enc = if src.is_srgb && c < 3 {
                    linear_to_srgb_f32(v)
                } else {
                    v
                };
                data[out_o + c] = (enc.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    RgbaImage {
        width: tw as u32,
        height: th as u32,
        is_srgb: src.is_srgb,
        data,
    }
}

#[inline]
pub(crate) fn srgb_to_linear(s: f32) -> f32 {
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub(crate) fn linear_to_srgb_f32(x: f32) -> f32 {
    let c = x.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}
