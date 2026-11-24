//! Analytical Eric Penner (2011) Pre-Integrated Subsurface Scattering 2D LUT.
//!
//! Integrates the d'Eon & Irving 6-Gaussian human skin diffusion profile over a
//! ring of curvature `1/r` for every `(N·L ∈ [-1, 1], curvature ∈ [0, 1])`,
//! producing a linear RGBA8 lookup texture with zero external image assets.

use std::f32::consts::PI;

/// Raw linear RGBA8 image buffer produced by procedural bakers.
#[derive(Clone, Debug)]
pub struct RgbaImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// True if RGB channels are sRGB-encoded (albedo); false if linear (normal, ORM, LUT).
    pub is_srgb: bool,
    /// Tightly packed row-major RGBA8 bytes (`width * height * 4`).
    pub data: Vec<u8>,
}

/// 6-Gaussian sum-of-Gaussians human skin reflectance diffusion profile
/// (d'Eon & Irving, *GPU Gems 3*, Ch. 14). Each entry is `(variance_mm2, [r, g, b])`.
const SKIN_GAUSSIANS: [(f32, [f32; 3]); 6] = [
    (0.0064, [0.233, 0.455, 0.649]),
    (0.0484, [0.100, 0.336, 0.344]),
    (0.1870, [0.118, 0.198, 0.000]),
    (0.5670, [0.113, 0.007, 0.007]),
    (1.9900, [0.358, 0.004, 0.000]),
    (7.4100, [0.078, 0.000, 0.000]),
];

fn eval_diffusion_profile(dist_mm: f32) -> [f32; 3] {
    let r2 = dist_mm * dist_mm;
    let mut rgb = [0.0_f32; 3];
    for &(var, weight) in &SKIN_GAUSSIANS {
        let g = (-r2 / (2.0 * var)).exp() / (2.0 * PI * var).sqrt();
        rgb[0] += weight[0] * g;
        rgb[1] += weight[1] * g;
        rgb[2] += weight[2] * g;
    }
    rgb
}

/// Generate a `size × size` Pre-Integrated Skin SSS lookup table.
///
/// - `u = N·L * 0.5 + 0.5` (`0..=1`)
/// - `v = curvature` (`0` = flat plane, `1` = tight 5 mm radius like nose/ear rim)
pub fn generate_preintegrated_sss_lut(size: u32) -> RgbaImage {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let steps = 48_i32;
    let inv_size = 1.0 / (size.max(2) - 1) as f32;

    for y in 0..size {
        // v = 0 -> low curvature (large radius 200mm), v = 1 -> high curvature (radius 6mm)
        let v = (y as f32) * inv_size;
        let curvature = 0.005 + v * 0.16; // 1 / radius_mm
        let radius_mm = 1.0 / curvature;

        for x in 0..size {
            let u = (x as f32) * inv_size;
            let cos_theta = (u * 2.0 - 1.0).clamp(-1.0, 1.0);
            let theta = cos_theta.acos();

            let mut num = [0.0_f32; 3];
            let mut den = [0.0_f32; 3];

            for s in -steps..=steps {
                let phi = (s as f32 / steps as f32) * (PI * 0.5);
                let dist_mm = 2.0 * radius_mm * (phi * 0.5).abs().sin();
                let profile = eval_diffusion_profile(dist_mm);
                let n_dot_l = (theta + phi).cos().max(0.0);

                for c in 0..3 {
                    num[c] += profile[c] * n_dot_l;
                    den[c] += profile[c];
                }
            }

            let idx = ((y * size + x) * 4) as usize;
            for c in 0..3 {
                let val = if den[c] > 1e-8 {
                    (num[c] / den[c]).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                data[idx + c] = (val * 255.0).round() as u8;
            }
            data[idx + 3] = 255;
        }
    }

    RgbaImage {
        width: size,
        height: size,
        is_srgb: false,
        data,
    }
}
