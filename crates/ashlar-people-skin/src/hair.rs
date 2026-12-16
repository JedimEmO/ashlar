//! Procedural AAA-style hair & beard grooming: rasterized individual-strand
//! card atlases, 3D vector-flow spline hairstyles with Normal Transfer, and
//! multi-strand directional beard tufts.

mod tied;

use std::{
    collections::HashMap,
    f32::consts::{PI, TAU},
};

use ashlar_material::bake::Planes;
use ashlar_people::{
    AppearanceSpec, BakedMesh, BeardStyle, BodyRegion, BoneRole, CanonicalMesh, FittedSkeleton,
    HairClipMode, MaterialBinding, PbrFallback, compute_mikktspace_tangents,
    compute_smooth_normals, normalize_weights,
};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    eyes::transfer_nearest_morphs,
    image::{RgbaImage, make_planes, planes_to_rgba},
    skin_tex::linear_to_srgb_u8,
};

#[inline]
fn hash_u32(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 0x00FF_FFFF) as f32 / 16_777_215.0
}

/// Seamless periodic 2D value noise in `u` (period `freq_u`) and smooth in `v`.
fn periodic_hair_noise(u: f32, v: f32, freq_u: i32, freq_v: f32, seed: u32) -> f32 {
    let fu = u.rem_euclid(1.0) * (freq_u as f32);
    let fv = v * freq_v;
    let x0 = (fu.floor() as i32).rem_euclid(freq_u);
    let x1 = (x0 + 1).rem_euclid(freq_u);
    let y0 = fv.floor() as i32;
    let y1 = y0 + 1;
    let tx = fu.fract();
    let ty = fv.fract();
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);

    let sample = |gx: i32, gy: i32| -> f32 {
        let key = (gx as u32)
            .wrapping_mul(374_761_393)
            .wrapping_add((gy as u32).wrapping_mul(668_265_263))
            .wrapping_add(seed.wrapping_mul(1_442_695_041));
        hash_u32(key)
    };
    let row0 = sample(x0, y0) * (1.0 - sx) + sample(x1, y0) * sx;
    let row1 = sample(x0, y1) * (1.0 - sx) + sample(x1, y1) * sx;
    row0 * (1.0 - sy) + row1 * sy
}

/// Procedural hairstyle presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HairStyle {
    /// Tapered short textured crop hugging the skull cleanly.
    #[default]
    ShortCrop,
    /// Swept-back off-center parted layered medium waves.
    SweptMedium,
    /// Sleek glossy pulled-back crown, soft curtain fringe & cascading shoulder waves.
    LongWaves,
    /// No hair geometry.
    Bald,
    /// Side-parted bob cut to the jaw.
    SidePartBob,
    /// Gathered crown with an arched, tapered tail.
    HighPonytail,
    /// Gathered hair wound into a knot at the nape.
    LowBun,
    /// Long lengths parted at the brow and swept past the temples.
    CenterPart,
}

impl HairStyle {
    /// Cycle to the next preset.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::ShortCrop => Self::SweptMedium,
            Self::SweptMedium => Self::LongWaves,
            Self::LongWaves => Self::CenterPart,
            Self::CenterPart => Self::SidePartBob,
            Self::SidePartBob => Self::HighPonytail,
            Self::HighPonytail => Self::LowBun,
            Self::LowBun => Self::Bald,
            Self::Bald => Self::ShortCrop,
        }
    }

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::ShortCrop => "Short Crop",
            Self::SweptMedium => "Swept Medium",
            Self::LongWaves => "Long Waves",
            Self::CenterPart => "Long Center Part",
            Self::SidePartBob => "Side-Part Bob",
            Self::HighPonytail => "High Ponytail",
            Self::LowBun => "Low Bun",
            Self::Bald => "Bald",
        }
    }
}

/// Data-driven serializable hair groom descriptor (allowing RON/JSON packs or
/// character recipes to customize hair silhouette, part offset, and volume on
/// top of the built-in [`HairStyle`] families).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroomSpec {
    /// Base structural groom family.
    pub style: HairStyle,
    /// Optional length multiplier (`1.0` = default preset length).
    #[serde(default = "default_one")]
    pub length_scale: f32,
    /// Optional crown volume lift multiplier (`1.0` = default preset lift).
    #[serde(default = "default_one")]
    pub volume_scale: f32,
}

fn default_one() -> f32 {
    1.0
}

impl GroomSpec {
    /// Construct a default [`GroomSpec`] for `style`.
    #[must_use]
    pub const fn from_style(style: HairStyle) -> Self {
        Self {
            style,
            length_scale: 1.0,
            volume_scale: 1.0,
        }
    }
}

impl From<HairStyle> for GroomSpec {
    fn from(style: HairStyle) -> Self {
        Self::from_style(style)
    }
}

/// Procedural combed hair texture set (albedo + strand-groove normal map).
#[derive(Clone, Debug)]
pub struct HairTextureSet {
    /// sRGB RGBA8 combed hair-strand albedo map.
    pub albedo: RgbaImage,
    /// Linear RGBA8 tangent-space directional hair-fiber normal map.
    pub normal: RgbaImage,
}

#[inline]
fn linear_hair_pigment(appearance: &AppearanceSpec) -> Vec3 {
    let raw = Vec3::from_array(appearance.hair_color).clamp(Vec3::splat(0.02), Vec3::splat(0.95));
    Vec3::new(raw.x.powf(2.15), raw.y.powf(2.15), raw.z.powf(2.15))
        .clamp(Vec3::splat(0.004), Vec3::splat(0.75))
}

/// Synthesize a procedural `size × size` combed base scalp hair texture set
/// (deep root shadow under-bed so layered hair cards have zero bald gaps).
#[allow(clippy::many_single_char_names, clippy::similar_names)]
pub fn generate_hair_textures(appearance: &AppearanceSpec, size: u32) -> HairTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo_data = vec![0u8; total * 4];
    let mut normal_data = vec![0u8; total * 4];
    let mut strand_h = vec![0.0_f32; total];
    let base = linear_hair_pigment(appearance);

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let wave = (v * 9.0 + u * 6.0).sin() * 0.010;
            let uw = (u + wave).rem_euclid(1.0);

            let lock = periodic_hair_noise(uw, v, 48, 4.0, 1);
            let medium = periodic_hair_noise(uw, v, 150, 7.0, 2);
            let fine = periodic_hair_noise(uw, v, 320, 12.0, 3);
            let fiber = lock * 0.45 + medium * 0.35 + fine * 0.20;
            strand_h[py * w + px] = fiber;

            // Rich dark root under-shadow so base scalp grounds layered cards naturally
            let root_ao = 0.38 + 0.34 * (v * 1.3).min(1.0);
            let tone = 0.52 + 0.72 * fiber;
            let warm_shift = Vec3::new(1.05, 0.98, 0.92);
            let col = base * root_ao * tone * warm_shift;

            let out_i = (py * w + px) * 4;
            albedo_data[out_i] = linear_to_srgb_u8(col.x);
            albedo_data[out_i + 1] = linear_to_srgb_u8(col.y);
            albedo_data[out_i + 2] = linear_to_srgb_u8(col.z);
            albedo_data[out_i + 3] = 255;
        }
    }

    let strength = 0.55_f32;
    for py in 0..h {
        let ym = py.saturating_sub(1);
        let yp = (py + 1).min(h - 1);
        for px in 0..w {
            let xm = if px == 0 { w - 1 } else { px - 1 };
            let xp = (px + 1) % w;
            let gx = (strand_h[py * w + xp] - strand_h[py * w + xm]) * strength;
            let gy = (strand_h[yp * w + px] - strand_h[ym * w + px]) * strength * 0.25;
            let n = Vec3::new(-gx, -gy, 1.0).normalize();
            let out_i = (py * w + px) * 4;
            normal_data[out_i] = ((n.x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_data[out_i + 1] = ((n.y * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_data[out_i + 2] = ((n.z * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_data[out_i + 3] = 255;
        }
    }

    HairTextureSet {
        albedo: RgbaImage {
            width: size,
            height: size,
            is_srgb: true,
            data: albedo_data,
        },
        normal: RgbaImage {
            width: size,
            height: size,
            is_srgb: false,
            data: normal_data,
        },
    }
}

/// Synthesize a subtle feathered inner beard root-bed texture (soft chin/jaw
/// depth grounding beneath our normal-transferred multi-strand 3D beard cards).
#[allow(clippy::many_single_char_names, clippy::similar_names)]
pub fn generate_beard_texture(appearance: &AppearanceSpec, size: u32) -> HairTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo_data = vec![0u8; total * 4];
    let mut normal_data = vec![0u8; total * 4];
    let mut height_field = vec![0.0_f32; total];
    let base = linear_hair_pigment(appearance);

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let wave = (v * 7.0 + u * 5.0).sin() * 0.008;
            let uw = (u + wave).rem_euclid(1.0);

            let b1 = periodic_hair_noise(uw, v, 72, 16.0, 41);
            let b2 = periodic_hair_noise(uw, v, 190, 30.0, 67);
            let b3 = periodic_hair_noise(uw, v, 360, 48.0, 89);
            let bristle = b1 * 0.35 + b2 * 0.40 + b3 * 0.25;
            height_field[py * w + px] = bristle;

            // Rich root-shadow foundation across chin/jaw/mustache interior with a silky
            // progressive fade along the upper cheek margin into the 2048px skin stubble!
            let density = ((v - 0.10) / 0.62).clamp(0.0, 1.0);
            let alpha = (density.powf(1.30) * (0.68 + 0.32 * bristle) * 0.94).clamp(0.0, 0.94);

            let tone = 0.50 + 0.50 * bristle;
            let col = base * tone * Vec3::new(1.04, 0.97, 0.90);

            let out_i = (py * w + px) * 4;
            albedo_data[out_i] = linear_to_srgb_u8(col.x);
            albedo_data[out_i + 1] = linear_to_srgb_u8(col.y);
            albedo_data[out_i + 2] = linear_to_srgb_u8(col.z);
            albedo_data[out_i + 3] = (alpha * 255.0).round() as u8;
        }
    }

    let strength = 0.55_f32;
    for py in 0..h {
        let ym = py.saturating_sub(1);
        let yp = (py + 1).min(h - 1);
        for px in 0..w {
            let xm = if px == 0 { w - 1 } else { px - 1 };
            let xp = (px + 1) % w;
            let gx = (height_field[py * w + xp] - height_field[py * w + xm]) * strength;
            let gy = (height_field[yp * w + px] - height_field[ym * w + px]) * strength * 0.45;
            let n = Vec3::new(-gx, -gy, 1.0).normalize();
            let out_i = (py * w + px) * 4;
            normal_data[out_i] = ((n.x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_data[out_i + 1] = ((n.y * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_data[out_i + 2] = ((n.z * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal_data[out_i + 3] = 255;
        }
    }

    HairTextureSet {
        albedo: RgbaImage {
            width: size,
            height: size,
            is_srgb: true,
            data: albedo_data,
        },
        normal: RgbaImage {
            width: size,
            height: size,
            is_srgb: false,
            data: normal_data,
        },
    }
}

/// Sub-clump parameters for one atlas column in [`rasterize_strand_card_atlas`].
#[derive(Clone, Copy)]
struct CardColSpec {
    strand_count: usize,
    base_radius_px: f32,
    sub_clumps: usize,
    spread_u: f32,
    tip_converge: f32,
    wave_amp_u: f32,
    root_fade_end: f32,
    backing_alpha: f32,
    seed_off: u32,
}

/// Core parametric multi-fiber rasterizer shared by head hair cards and beard cards.
///
/// Renders hundreds of crisp cylindrical hair fibers sorted **back-to-front**
/// with true Porter-Duff Over compositing over a soft dark-cavity under-bed
/// (eliminates stringy see-through gaps in bangs/crowns while preserving razor-sharp
/// individual gleaming fibers, dark inter-strand valleys, cylindrical fiber normals,
/// and silky pointed sub-clump tips — ZERO barcode comb-teeth!).
#[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::similar_names
)]
fn rasterize_strand_card_planes(
    appearance: &AppearanceSpec,
    size: u32,
    col_specs: &[CardColSpec; 4],
    salt_fleck_prob: f32,
    is_beard: bool,
) -> Planes {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let col_w = w / 4;
    let base = linear_hair_pigment(appearance);

    let mut out_rgb = vec![base * 0.28; total];
    let mut out_n = vec![Vec3::Z; total];
    let mut out_a = vec![0.0_f32; total];

    for (col_idx, spec) in col_specs.iter().enumerate() {
        let x_start = col_idx * col_w;
        let col_wf = col_w as f32;
        let sc = spec.sub_clumps.max(1);

        // Precompute cohesive sub-clump centers, tip targets, and tip lengths so each
        // hair card terminates in graceful silky pointed locks (NOT uniform barcode teeth!).
        let mut clump_u_root = [0.5_f32; 4];
        let mut clump_u_tip = [0.5_f32; 4];
        let mut clump_v_end = [0.95_f32; 4];
        let mut clump_wave_phase = [0.0_f32; 4];
        for ci in 0..sc.min(4) {
            let ct = if sc == 1 {
                0.5
            } else {
                (ci as f32 + 0.5) / (sc as f32)
            };
            let cid = spec.seed_off.wrapping_add(ci as u32 * 997 + 31);
            let cr0 = hash_u32(cid);
            let cr1 = hash_u32(cid ^ 0x6A09_E667);
            let cr2 = hash_u32(cid ^ 0xBB67_AE85);
            let base_u = 0.5 + (ct - 0.5) * spec.spread_u * 0.84;
            clump_u_root[ci] = (base_u + (cr0 - 0.5) * 0.05).clamp(0.16, 0.84);
            clump_u_tip[ci] = (0.5
                + (clump_u_root[ci] - 0.5) * (1.0 - spec.tip_converge * 0.52)
                + (cr1 - 0.5) * 0.08)
                .clamp(0.14, 0.86);
            let edge_dist = ((clump_u_root[ci] - 0.5) * 2.0).abs();
            clump_v_end[ci] = (0.98 - edge_dist * 0.08 - cr2 * 0.06).clamp(0.80, 0.99);
            clump_wave_phase[ci] = cr0 * TAU;
        }

        // Optional soft dark-cavity fiber backing across the dense mid-body (`v = 0.05..0.72`)
        // so base/clump cards (Col 0/1/2) NEVER look stringy or let pale skin peek through
        // bangs/crown, while still feathering to 100% wispy individual strands at roots & tips!
        if spec.backing_alpha > 0.01 {
            let half_u = (spec.spread_u * 0.48).clamp(0.24, 0.46);
            for py in 0..h {
                let v = (py as f32 + 0.5) / (h as f32);
                let root_env = ((v - 0.02) / spec.root_fade_end.max(0.06))
                    .clamp(0.0, 1.0)
                    .powf(1.25);
                let tip_env = (1.0 - ((v - 0.56) / 0.28).clamp(0.0, 1.0)).powf(1.35);
                let v_env = root_env * tip_env;
                if v_env < 0.01 {
                    continue;
                }
                let width_taper = (1.0 - 0.38 * v.powf(1.6)).max(0.45);
                let hw_here = half_u * width_taper;
                let wave_shift = (v * 4.2 + clump_wave_phase[0]).sin() * spec.wave_amp_u * 0.5 * v;
                let root_ao = 0.24 + 0.22 * (v * 1.4).min(1.0);
                for lx in 1..(col_w - 1) {
                    let u = (lx as f32 + 0.5) / col_wf;
                    let du = ((u - (0.5 + wave_shift)) / hw_here).abs();
                    if du >= 1.0 {
                        continue;
                    }
                    let u_env = (1.0 - du * du).powf(1.35);
                    let a_bg = (spec.backing_alpha * v_env * u_env).clamp(0.0, 0.94);
                    if a_bg < 0.01 {
                        continue;
                    }
                    // Subtle vertical groove modulation even in the deep backing layer
                    let groove = 0.78 + 0.22 * (u * 85.0 + v * 3.0).sin();
                    let idx = py * w + x_start + lx;
                    out_rgb[idx] = base * root_ao * groove;
                    let lock_du = ((u - 0.5) * 2.0).clamp(-0.9, 0.9);
                    out_n[idx] = Vec3::new(lock_du * 0.35, 0.0, 0.94).normalize();
                    out_a[idx] = a_bg;
                }
            }
        }

        // Rasterize back-to-front (`si = 0` deep cavity -> `si = N-1` sunlit top fibers)
        for si in 0..spec.strand_count {
            let z_layer = (si as f32) / (spec.strand_count.saturating_sub(1).max(1) as f32);
            let s_id = spec.seed_off.wrapping_add(si as u32 * 131 + 17);
            let r0 = hash_u32(s_id);
            let r1 = hash_u32(s_id ^ 0x4A13_9B21);
            let r2 = hash_u32(s_id ^ 0x9E37_79B9);
            let r3 = hash_u32(s_id ^ 0x71C5_3E8D);
            let r4 = hash_u32(s_id ^ 0x2F49_A1C7);
            let r5 = hash_u32(s_id ^ 0xC3A5_C85C);

            let is_stray = r5 > 0.86;
            let ci = si % sc.min(4);
            let clump_half_w = (spec.spread_u / (sc as f32)) * 0.66;
            let local_off = (r0 + r1 - 1.0) * clump_half_w;

            let u_root = if is_stray {
                (0.5 + (r0 - 0.5) * spec.spread_u * 1.04).clamp(0.05, 0.95)
            } else {
                (clump_u_root[ci] + local_off).clamp(0.06, 0.94)
            };
            let u_tip_target = if is_stray {
                (u_root + (r2 - 0.5) * 0.22).clamp(0.05, 0.95)
            } else {
                (clump_u_tip[ci] + local_off * (1.0 - spec.tip_converge) + (r2 - 0.5) * 0.05)
                    .clamp(0.06, 0.94)
            };

            let edge_from_center = ((u_root - 0.5) * 2.0).abs();
            let v_start = if is_beard {
                (0.03 + edge_from_center * edge_from_center * 0.22 + r3 * 0.20).clamp(0.02, 0.42)
            } else {
                (0.005 + edge_from_center * edge_from_center * 0.08 + r3 * 0.08).clamp(0.004, 0.20)
            };
            let clump_edge = (local_off / clump_half_w.max(0.05)).abs().clamp(0.0, 1.0);
            let v_end = if is_stray {
                (0.58 + r4 * 0.40).clamp(0.45, 0.99)
            } else {
                (clump_v_end[ci] - clump_edge * clump_edge * 0.14 - r4 * 0.08).clamp(0.54, 0.99)
            };

            let clump_wave_freq = 4.2 + (ci as f32) * 0.7;
            let micro_wave_freq = 7.2 + r2 * 6.0;
            let micro_wave_phase = r5 * TAU;
            let clump_wave_amp = spec.wave_amp_u * 0.65;
            let micro_wave_amp =
                spec.wave_amp_u * (if is_stray { 1.15 } else { 0.40 }) * (0.5 + 0.7 * r3);

            // Deep stratified fiber AO + authentic per-strand melanin variation:
            // dark shadowed crevices underneath, rich gleaming individual hairs on top!
            let depth_ao = if is_beard {
                0.46 + 0.58 * z_layer.powf(0.85)
            } else {
                0.30 + 0.88 * z_layer.powf(0.90)
            };
            let melanin_var = 0.82 + 0.40 * r1;
            let warm_var = Vec3::new(
                1.0 + (r4 - 0.44) * 0.22,
                1.0 + (r4 - 0.48) * 0.13,
                1.0 - (r4 - 0.42) * 0.14,
            );
            let mut strand_col = base * depth_ao * melanin_var * warm_var;
            if salt_fleck_prob > 0.0 && r5 > (1.0 - salt_fleck_prob) {
                strand_col *= Vec3::new(1.32, 1.24, 1.14);
            }
            if !is_beard && z_layer > 0.72 && r3 > 0.76 {
                strand_col *= Vec3::new(1.28, 1.20, 1.10);
            }

            let radius_px = spec.base_radius_px
                * (size as f32 / 1024.0)
                * (if is_stray { 0.80 } else { 0.82 + 0.38 * r2 });
            let py_min = ((v_start * h as f32).floor() as usize).min(h - 1);
            let py_max = ((v_end * h as f32).ceil() as usize).min(h - 1);

            for py in py_min..=py_max {
                let v = (py as f32 + 0.5) / (h as f32);
                let t = ((v - v_start) / (v_end - v_start).max(0.02)).clamp(0.0, 1.0);
                let tip_taper = (1.0 - t.powf(3.2)).clamp(0.0, 1.0);
                let root_fade = (t / spec.root_fade_end.max(0.04))
                    .clamp(0.0, 1.0)
                    .powf(1.20);
                let tip_alpha = (1.0 - ((t - 0.78) / 0.22).clamp(0.0, 1.0)).powf(0.85);
                let r_here = (radius_px * (0.44 + 0.56 * tip_taper)).max(0.60);

                let s_curve = t * t * (3.0 - 2.0 * t);
                let u_wave = (v * clump_wave_freq + clump_wave_phase[ci]).sin()
                    * clump_wave_amp
                    * (0.20 + 0.80 * t)
                    + (v * micro_wave_freq + micro_wave_phase).sin()
                        * micro_wave_amp
                        * (0.25 + 0.75 * t);
                let u_c = u_root * (1.0 - s_curve) + u_tip_target * s_curve + u_wave;
                let cx = u_c * col_wf;

                let du_dv = (u_tip_target - u_root) * 6.0 * t * (1.0 - t)
                    + (v * clump_wave_freq + clump_wave_phase[ci]).cos()
                        * clump_wave_freq
                        * clump_wave_amp
                        * 0.6;

                let root_ao = if is_beard {
                    0.76 + 0.24 * (v * 1.25).min(1.0)
                } else {
                    0.48 + 0.52 * (v * 1.50).min(1.0)
                };

                let span = (r_here * 1.35).ceil() as i32;
                let cx_i = cx.round() as i32;
                for ox in -span..=span {
                    let lx = cx_i + ox;
                    if lx < 1 || lx >= (col_w as i32 - 1) {
                        continue;
                    }
                    let dist_x = (lx as f32 + 0.5) - cx;
                    let norm_d = dist_x / r_here;
                    let ad = norm_d.abs();
                    if ad >= 1.25 {
                        continue;
                    }
                    let edge_cov = if ad <= 0.48 {
                        1.0
                    } else {
                        (1.0 - ((ad - 0.48) / 0.77).clamp(0.0, 1.0)).powf(1.35)
                    };
                    let cov = (edge_cov * root_fade * tip_alpha).clamp(0.0, 1.0);
                    if cov < 0.01 {
                        continue;
                    }

                    let cyl_h = (1.0 - (norm_d * 0.80).clamp(-0.98, 0.98).powi(2))
                        .max(0.0)
                        .sqrt();
                    let fiber_shade = 0.54 + 0.54 * cyl_h;
                    let col_here = strand_col * root_ao * fiber_shade;

                    let nx = (norm_d * 0.82).clamp(-0.92, 0.92);
                    let ny = (-nx * du_dv * 0.30).clamp(-0.30, 0.30);
                    let nz = (1.0 - (nx * nx + ny * ny).min(0.90)).sqrt();
                    let lock_du = ((lx as f32 / col_wf) - 0.5) * 2.0;
                    let n_strand = Vec3::new(nx * 0.72 + lock_du * 0.28, ny, nz).normalize();

                    let idx = py * w + x_start + lx as usize;
                    let a_prev = out_a[idx];
                    let a_next = (cov + a_prev * (1.0 - cov)).min(1.0);
                    let w_new = if a_next > 1e-5 { cov / a_next } else { 1.0 };
                    out_rgb[idx] = out_rgb[idx].lerp(col_here, w_new);
                    out_n[idx] = out_n[idx].lerp(n_strand, w_new).normalize_or(Vec3::Z);
                    out_a[idx] = a_next;
                }
            }
        }
    }

    let mut base_color = Vec::with_capacity(total);
    let mut normals = Vec::with_capacity(total);
    let mut opacity = Vec::with_capacity(total);
    for idx in 0..total {
        let rgb = out_rgb[idx];
        base_color.push([
            rgb.x.clamp(0.0, 1.0),
            rgb.y.clamp(0.0, 1.0),
            rgb.z.clamp(0.0, 1.0),
        ]);
        normals.push(out_n[idx].normalize_or(Vec3::Z).to_array());
        opacity.push(out_a[idx].clamp(0.0, 1.0));
    }
    let rough_val = if is_beard { 0.64 } else { 0.44 };
    make_planes(
        size,
        0.5,
        base_color,
        normals,
        vec![1.0; total],
        vec![rough_val; total],
        vec![0.0; total],
        Some(opacity),
    )
}

fn hair_card_col_specs() -> [CardColSpec; 4] {
    [
        CardColSpec {
            strand_count: 260,
            base_radius_px: 1.85,
            sub_clumps: 2,
            spread_u: 0.88,
            tip_converge: 0.62,
            wave_amp_u: 0.016,
            root_fade_end: 0.14,
            backing_alpha: 0.92,
            seed_off: 11,
        },
        CardColSpec {
            strand_count: 230,
            base_radius_px: 1.65,
            sub_clumps: 2,
            spread_u: 0.84,
            tip_converge: 0.68,
            wave_amp_u: 0.022,
            root_fade_end: 0.18,
            backing_alpha: 0.78,
            seed_off: 37,
        },
        CardColSpec {
            strand_count: 180,
            base_radius_px: 1.48,
            sub_clumps: 2,
            spread_u: 0.76,
            tip_converge: 0.78,
            wave_amp_u: 0.018,
            root_fade_end: 0.24,
            backing_alpha: 0.56,
            seed_off: 71,
        },
        CardColSpec {
            strand_count: 88,
            base_radius_px: 1.18,
            sub_clumps: 3,
            spread_u: 0.86,
            tip_converge: 0.45,
            wave_amp_u: 0.034,
            root_fade_end: 0.28,
            backing_alpha: 0.0,
            seed_off: 113,
        },
    ]
}

fn beard_card_col_specs() -> [CardColSpec; 4] {
    [
        CardColSpec {
            strand_count: 155,
            base_radius_px: 1.35,
            sub_clumps: 3,
            spread_u: 0.86,
            tip_converge: 0.42,
            wave_amp_u: 0.028,
            root_fade_end: 0.34,
            backing_alpha: 0.0,
            seed_off: 211,
        },
        CardColSpec {
            strand_count: 210,
            base_radius_px: 1.62,
            sub_clumps: 3,
            spread_u: 0.84,
            tip_converge: 0.48,
            wave_amp_u: 0.024,
            root_fade_end: 0.28,
            backing_alpha: 0.0,
            seed_off: 307,
        },
        CardColSpec {
            strand_count: 255,
            base_radius_px: 1.78,
            sub_clumps: 2,
            spread_u: 0.82,
            tip_converge: 0.56,
            wave_amp_u: 0.020,
            root_fade_end: 0.26,
            backing_alpha: 0.0,
            seed_off: 419,
        },
        CardColSpec {
            strand_count: 215,
            base_radius_px: 1.56,
            sub_clumps: 2,
            spread_u: 0.80,
            tip_converge: 0.52,
            wave_amp_u: 0.016,
            root_fade_end: 0.26,
            backing_alpha: 0.0,
            seed_off: 523,
        },
    ]
}

/// Rasterize the 4-column hair-card atlas directly into linear `f32` [`Planes`]
/// (carrying `opacity` for `ashlar-material`'s coverage-preserving cutout mip chain).
#[must_use]
pub fn generate_hair_card_planes(appearance: &AppearanceSpec, size: u32) -> Planes {
    rasterize_strand_card_planes(appearance, size, &hair_card_col_specs(), 0.0, false)
}

/// Rasterize the 4-column beard-card atlas directly into linear `f32` [`Planes`].
#[must_use]
pub fn generate_beard_card_planes(appearance: &AppearanceSpec, size: u32) -> Planes {
    rasterize_strand_card_planes(appearance, size, &beard_card_col_specs(), 0.06, true)
}

/// Synthesize a `size × size` **4-column Z-layered individual-fiber hair-card atlas**
/// (Col 0: dense volume root lock, Col 1: sculpted 2-clump wavy lock, Col 2: tapered
/// fringe & face-framing lock, Col 3: delicate flyaway & baby-hair micro-strands).
pub fn generate_hair_card_atlas(appearance: &AppearanceSpec, size: u32) -> HairTextureSet {
    let planes = generate_hair_card_planes(appearance, size);
    let (albedo, normal, _) = planes_to_rgba(&planes, false);
    HairTextureSet { albedo, normal }
}

/// Synthesize a `size × size` **4-column individual-whisker rasterized beard-card atlas**
/// (Col 0: delicate cheek fade wisps, Col 1: medium jaw whiskers, Col 2: full sculpted
/// chin locks, Col 3: dense fine mustache strands) with feathery wispy fiber silhouettes!
pub fn generate_beard_card_atlas(appearance: &AppearanceSpec, size: u32) -> HairTextureSet {
    let planes = generate_beard_card_planes(appearance, size);
    let (albedo, normal, _) = planes_to_rgba(&planes, false);
    HairTextureSet { albedo, normal }
}

const HEAD_PHI_BINS: usize = 48;
const HEAD_AZ_BINS: usize = 96;
const HEAD_PHI_MAX: f32 = 2.25;
const BODY_Y_BINS: usize = 24;
const BODY_AZ_BINS: usize = 48;

/// Deformed head/ear/neck/trapezius/shoulder collision hull measured directly from the character mesh.
///
/// Combines a `48 × 96` exact spherical head radius heightfield (`r_grid`) with a `24 × 48`
/// exact cylindrical neck/trapezius/clavicle/shoulder radius map (`body_r_grid`) so hair roots,
/// bangs, temples, and cascading shoulder waves hug the real anatomy with ZERO skin clipping!
struct BodyCollisionHull {
    skull_center: Vec3,
    r_grid: Vec<f32>,
    body_r_grid: Vec<f32>,
    body_y_max: f32,
    body_y_min: f32,
    forehead_phi: f32,
    brow_phi: f32,
    ear_y: f32,
    ear_z: f32,
    rx: f32,
    neck_x: f32,
    neck_z: f32,
    neck_r: f32,
}

impl BodyCollisionHull {
    #[allow(clippy::too_many_lines)]
    fn from_mesh(
        canonical: &CanonicalMesh,
        deformed_positions: &[Vec3],
        skeleton: &FittedSkeleton,
    ) -> Option<Self> {
        let head_bone = skeleton.find_any_bone(&["head", "neck_01"]).unwrap_or(0);
        let head_pos = skeleton
            .bones
            .get(head_bone as usize)
            .map_or(Vec3::new(0.0, 1.62, 0.0), |b| b.world_position);

        let mut scalp_min = Vec3::splat(f32::INFINITY);
        let mut scalp_max = Vec3::splat(f32::NEG_INFINITY);
        let mut has_scalp = false;

        let mut ear_sum = Vec3::ZERO;
        let mut ear_cnt = 0usize;

        let mut neck_sum = Vec3::ZERO;
        let mut neck_cnt = 0usize;
        let mut neck_min_y = f32::INFINITY;
        let mut neck_max_y = f32::NEG_INFINITY;
        let mut neck_pts = Vec::new();

        let mut sh_min = Vec3::splat(f32::INFINITY);
        let mut sh_max = Vec3::splat(f32::NEG_INFINITY);
        let mut has_sh = false;

        for (&q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
            let c = (deformed_positions[q[0] as usize]
                + deformed_positions[q[1] as usize]
                + deformed_positions[q[2] as usize]
                + deformed_positions[q[3] as usize])
                * 0.25;
            match r {
                BodyRegion::Scalp if c.y >= head_pos.y + 0.015 => {
                    scalp_min = scalp_min.min(c);
                    scalp_max = scalp_max.max(c);
                    has_scalp = true;
                }
                BodyRegion::Ears => {
                    ear_sum += c;
                    ear_cnt += 1;
                }
                BodyRegion::Neck => {
                    neck_sum += c;
                    neck_cnt += 1;
                    neck_min_y = neck_min_y.min(c.y);
                    neck_max_y = neck_max_y.max(c.y);
                    neck_pts.push(c);
                }
                BodyRegion::ShoulderL
                | BodyRegion::ShoulderR
                | BodyRegion::Chest
                | BodyRegion::UpperBack
                    if c.y >= head_pos.y - 0.28 =>
                {
                    sh_min = sh_min.min(c);
                    sh_max = sh_max.max(c);
                    has_sh = true;
                }
                _ => {}
            }
        }
        if !has_scalp {
            return None;
        }

        let skull_center = Vec3::new(
            f32::midpoint(scalp_min.x, scalp_max.x),
            scalp_min.y + (scalp_max.y - scalp_min.y) * 0.28,
            f32::midpoint(scalp_min.z, scalp_max.z),
        );
        let rx = ((scalp_max.x - scalp_min.x) * 0.5).max(0.065);
        let ry = (scalp_max.y - skull_center.y).max(0.085);
        let rz = ((scalp_max.z - scalp_min.z) * 0.5).max(0.078);

        let (ear_y, ear_z) = if ear_cnt > 0 {
            let avg = ear_sum / (ear_cnt as f32);
            (avg.y, avg.z)
        } else {
            (skull_center.y - 0.52 * ry, skull_center.z - 0.008)
        };

        // Build exact 48×96 spherical radius heightfield from ALL deformed Scalp + Face quads
        // (vertices, edge midpoints, and centroids) so hair NEVER clips into the forehead or temples!
        let mut r_grid = vec![0.0_f32; HEAD_PHI_BINS * HEAD_AZ_BINS];
        let mut splat_pt = |p: Vec3| {
            let rel = p - skull_center;
            let dist = rel.length();
            if dist < 0.03 {
                return;
            }
            let phi = (rel.y / dist).clamp(-1.0, 1.0).acos();
            if phi > HEAD_PHI_MAX {
                return;
            }
            let az = rel.x.atan2(rel.z);
            let fp = (phi / HEAD_PHI_MAX) * ((HEAD_PHI_BINS - 1) as f32);
            let fa = ((az + PI) / TAU).rem_euclid(1.0) * (HEAD_AZ_BINS as f32);
            let ip0 = fp.round() as i32;
            let ia0 = fa.round() as i32;
            for dp in -1..=1i32 {
                let ip = (ip0 + dp).clamp(0, (HEAD_PHI_BINS - 1) as i32) as usize;
                for da in -1..=1i32 {
                    let ia = (ia0 + da).rem_euclid(HEAD_AZ_BINS as i32) as usize;
                    let idx = ip * HEAD_AZ_BINS + ia;
                    if dist > r_grid[idx] {
                        r_grid[idx] = dist;
                    }
                }
            }
        };

        for (&q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
            if r != BodyRegion::Scalp
                && r != BodyRegion::Face
                && r != BodyRegion::Ears
                && r != BodyRegion::Neck
            {
                continue;
            }
            let p0 = deformed_positions[q[0] as usize];
            let p1 = deformed_positions[q[1] as usize];
            let p2 = deformed_positions[q[2] as usize];
            let p3 = deformed_positions[q[3] as usize];
            let c = (p0 + p1 + p2 + p3) * 0.25;
            if c.y < head_pos.y - 0.06 {
                continue;
            }
            splat_pt(p0);
            splat_pt(p1);
            splat_pt(p2);
            splat_pt(p3);
            splat_pt(c);
            splat_pt(p0.lerp(p1, 0.5));
            splat_pt(p1.lerp(p2, 0.5));
            splat_pt(p2.lerp(p3, 0.5));
            splat_pt(p3.lerp(p0, 0.5));
        }

        // Fill any untouched bins with ellipsoid fallback, then smooth upward (never shrinking inside skin!)
        for ip in 0..HEAD_PHI_BINS {
            let phi = (ip as f32 / (HEAD_PHI_BINS - 1) as f32) * HEAD_PHI_MAX;
            for ia in 0..HEAD_AZ_BINS {
                let idx = ip * HEAD_AZ_BINS + ia;
                if r_grid[idx] < 0.04 {
                    let az = (ia as f32 / HEAD_AZ_BINS as f32) * TAU - PI;
                    let d = Vec3::new(phi.sin() * az.sin(), phi.cos(), phi.sin() * az.cos());
                    let ell = Vec3::new(d.x * rx, d.y * ry, d.z * rz).length();
                    r_grid[idx] = ell;
                }
            }
        }
        let raw_grid = r_grid.clone();
        let mut tmp_grid = r_grid.clone();
        for _ in 0..2 {
            for ip in 0..HEAD_PHI_BINS {
                let pm = ip.saturating_sub(1);
                let pp = (ip + 1).min(HEAD_PHI_BINS - 1);
                for ia in 0..HEAD_AZ_BINS {
                    let am = (ia + HEAD_AZ_BINS - 1) % HEAD_AZ_BINS;
                    let ap = (ia + 1) % HEAD_AZ_BINS;
                    let avg = (r_grid[ip * HEAD_AZ_BINS + ia] * 4.0
                        + r_grid[pm * HEAD_AZ_BINS + ia]
                        + r_grid[pp * HEAD_AZ_BINS + ia]
                        + r_grid[ip * HEAD_AZ_BINS + am]
                        + r_grid[ip * HEAD_AZ_BINS + ap])
                        / 8.0;
                    // Never shrink beneath raw max mesh radius!
                    tmp_grid[ip * HEAD_AZ_BINS + ia] = avg.max(raw_grid[ip * HEAD_AZ_BINS + ia]);
                }
            }
            r_grid.copy_from_slice(&tmp_grid);
        }

        // Measure exact anatomical hairline & eyebrow elevation angles directly from the deformed head!
        let head_h = (scalp_max.y - ear_y).max(0.10);
        let y_hairline = ear_y + 0.56 * head_h;
        let y_brow = ear_y + 0.23 * head_h;
        let r_front = rz.max(0.092);
        let forehead_phi = ((y_hairline - skull_center.y) / r_front)
            .clamp(-0.85, 0.85)
            .acos()
            .clamp(0.96, 1.34);
        let brow_phi = ((y_brow - skull_center.y) / r_front)
            .clamp(-0.92, 0.85)
            .acos()
            .clamp(1.32, 1.78);

        let (neck_x, neck_z, neck_r, neck_top_y) = if neck_cnt > 0 {
            let avg = neck_sum / (neck_cnt as f32);
            let avg_r = neck_pts
                .iter()
                .map(|p| ((p.x - avg.x).powi(2) + (p.z - avg.z).powi(2)).sqrt())
                .sum::<f32>()
                / (neck_cnt as f32);
            (avg.x, avg.z, avg_r.clamp(0.048, 0.076), neck_max_y)
        } else {
            (
                skull_center.x,
                skull_center.z - 0.012,
                0.058,
                skull_center.y - 0.095,
            )
        };

        // Build exact 24×48 cylindrical body radius map (`body_r_grid`) covering the entire
        // lower-jaw -> neck -> trapezius slope -> clavicle -> chest -> upper-back -> shoulder zone!
        // Guarantees long hair glides cleanly OVER the exact trapezius & shoulders with ZERO clipping!
        let body_y_max = (neck_top_y + 0.05).max(skull_center.y - 0.04);
        let body_y_min = (if has_sh { sh_min.y } else { neck_min_y - 0.24 }).min(body_y_max - 0.34);
        let mut body_r_grid = vec![neck_r; BODY_Y_BINS * BODY_AZ_BINS];
        let mut splat_body = |p: Vec3| {
            if p.y > body_y_max || p.y < body_y_min {
                return;
            }
            let dx = p.x - neck_x;
            let dz = p.z - neck_z;
            let dist = (dx * dx + dz * dz).sqrt();
            if dist < 0.02 {
                return;
            }
            let fy = ((body_y_max - p.y) / (body_y_max - body_y_min).max(0.05)).clamp(0.0, 1.0)
                * ((BODY_Y_BINS - 1) as f32);
            let az = dx.atan2(dz);
            let fa = ((az + PI) / TAU).rem_euclid(1.0) * (BODY_AZ_BINS as f32);
            let iy0 = fy.round() as i32;
            let ia0 = fa.round() as i32;
            for dy in -1..=1i32 {
                let iy = (iy0 + dy).clamp(0, (BODY_Y_BINS - 1) as i32) as usize;
                for da in -1..=1i32 {
                    let ia = (ia0 + da).rem_euclid(BODY_AZ_BINS as i32) as usize;
                    let idx = iy * BODY_AZ_BINS + ia;
                    if dist > body_r_grid[idx] {
                        body_r_grid[idx] = dist;
                    }
                }
            }
        };
        for (&q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
            if !matches!(
                r,
                BodyRegion::Neck
                    | BodyRegion::Chest
                    | BodyRegion::UpperBack
                    | BodyRegion::ShoulderL
                    | BodyRegion::ShoulderR
            ) {
                continue;
            }
            let p0 = deformed_positions[q[0] as usize];
            let p1 = deformed_positions[q[1] as usize];
            let p2 = deformed_positions[q[2] as usize];
            let p3 = deformed_positions[q[3] as usize];
            let c = (p0 + p1 + p2 + p3) * 0.25;
            if c.y < body_y_min - 0.03 || c.y > body_y_max + 0.03 {
                continue;
            }
            splat_body(p0);
            splat_body(p1);
            splat_body(p2);
            splat_body(p3);
            splat_body(c);
            splat_body(p0.lerp(p1, 0.5));
            splat_body(p1.lerp(p2, 0.5));
            splat_body(p2.lerp(p3, 0.5));
            splat_body(p3.lerp(p0, 0.5));
        }
        // Smooth body_r_grid upward (never shrinking inside the deformed torso/trapezius!)
        let raw_body = body_r_grid.clone();
        let mut tmp_body = body_r_grid.clone();
        for _ in 0..2 {
            for iy in 0..BODY_Y_BINS {
                let ym = iy.saturating_sub(1);
                let yp = (iy + 1).min(BODY_Y_BINS - 1);
                for ia in 0..BODY_AZ_BINS {
                    let am = (ia + BODY_AZ_BINS - 1) % BODY_AZ_BINS;
                    let ap = (ia + 1) % BODY_AZ_BINS;
                    let avg = (body_r_grid[iy * BODY_AZ_BINS + ia] * 4.0
                        + body_r_grid[ym * BODY_AZ_BINS + ia]
                        + body_r_grid[yp * BODY_AZ_BINS + ia]
                        + body_r_grid[iy * BODY_AZ_BINS + am]
                        + body_r_grid[iy * BODY_AZ_BINS + ap])
                        / 8.0;
                    tmp_body[iy * BODY_AZ_BINS + ia] = avg.max(raw_body[iy * BODY_AZ_BINS + ia]);
                }
            }
            body_r_grid.copy_from_slice(&tmp_body);
        }

        Some(Self {
            skull_center,
            r_grid,
            body_r_grid,
            body_y_max,
            body_y_min,
            forehead_phi,
            brow_phi,
            ear_y,
            ear_z,
            rx,
            neck_x,
            neck_z,
            neck_r,
        })
    }

    /// Bilinearly sample exact neck/trapezius/shoulder radius at height `y` and azimuth `az`.
    #[inline]
    fn sample_body_r(&self, y: f32, az: f32) -> f32 {
        let fy = ((self.body_y_max - y) / (self.body_y_max - self.body_y_min).max(0.05))
            .clamp(0.0, 1.0)
            * ((BODY_Y_BINS - 1) as f32);
        let fa = ((az + PI) / TAU).rem_euclid(1.0) * (BODY_AZ_BINS as f32);
        let iy0 = (fy.floor() as usize).min(BODY_Y_BINS - 2);
        let iy1 = iy0 + 1;
        let ia0 = (fa.floor() as usize) % BODY_AZ_BINS;
        let ia1 = (ia0 + 1) % BODY_AZ_BINS;
        let ty = fy - iy0 as f32;
        let ta = fa - fa.floor();
        let r00 = self.body_r_grid[iy0 * BODY_AZ_BINS + ia0];
        let r10 = self.body_r_grid[iy0 * BODY_AZ_BINS + ia1];
        let r01 = self.body_r_grid[iy1 * BODY_AZ_BINS + ia0];
        let r11 = self.body_r_grid[iy1 * BODY_AZ_BINS + ia1];
        (r00 * (1.0 - ta) + r10 * ta) * (1.0 - ty) + (r01 * (1.0 - ta) + r11 * ta) * ty
    }

    /// Bilinearly sample exact head surface radius at spherical direction `(phi, az)`.
    #[inline]
    fn sample_head_r(&self, phi: f32, az: f32) -> f32 {
        let fp = (phi.clamp(0.0, HEAD_PHI_MAX) / HEAD_PHI_MAX) * ((HEAD_PHI_BINS - 1) as f32);
        let fa = ((az + PI) / TAU).rem_euclid(1.0) * (HEAD_AZ_BINS as f32);
        let ip0 = (fp.floor() as usize).min(HEAD_PHI_BINS - 2);
        let ip1 = ip0 + 1;
        let ia0 = (fa.floor() as usize) % HEAD_AZ_BINS;
        let ia1 = (ia0 + 1) % HEAD_AZ_BINS;
        let tp = fp - ip0 as f32;
        let ta = fa - fa.floor();
        let r00 = self.r_grid[ip0 * HEAD_AZ_BINS + ia0];
        let r10 = self.r_grid[ip0 * HEAD_AZ_BINS + ia1];
        let r01 = self.r_grid[ip1 * HEAD_AZ_BINS + ia0];
        let r11 = self.r_grid[ip1 * HEAD_AZ_BINS + ia1];
        (r00 * (1.0 - ta) + r10 * ta) * (1.0 - tp) + (r01 * (1.0 - ta) + r11 * ta) * tp
    }

    /// Exact deformed scalp/forehead surface point at `(phi, az)` + radial `lift` (ZERO clipping!).
    #[inline]
    fn skull_pt(&self, phi: f32, az: f32, lift: f32) -> (Vec3, Vec3) {
        let dir = Vec3::new(phi.sin() * az.sin(), phi.cos(), phi.sin() * az.cos());
        let r_surf = self.sample_head_r(phi, az);
        (self.skull_center + dir * (r_surf + lift), dir)
    }

    /// Push a 3D strand point smoothly outside the EXACT deformed head surface (`r_grid`)
    /// AND the exact neck/trapezius/clavicle/shoulder surface (`body_r_grid`) with zero clipping!
    fn project_outside(&self, mut p: Vec3, clearance: f32) -> (Vec3, Vec3) {
        // 1. Exact spherical head heightfield pushout — blends smoothly over `phi ∈ [1.54..1.86]`
        let rel = p - self.skull_center;
        let dist = rel.length();
        if dist > 0.02 {
            let phi = (rel.y / dist).clamp(-1.0, 1.0).acos();
            if phi < 1.88 {
                let az = rel.x.atan2(rel.z);
                let min_r = self.sample_head_r(phi, az) + clearance;
                if dist < min_r {
                    let fade = 1.0 - ((phi - 1.54) / 0.34).clamp(0.0, 1.0);
                    let smooth_fade = fade * fade * (3.0 - 2.0 * fade);
                    let target_d = dist + (min_r - dist) * smooth_fade;
                    p = self.skull_center + (rel / dist) * target_d;
                }
            }
        }

        // 2. Exact cylindrical neck / trapezius / clavicle / shoulder / chest pushout.
        //    When hair lands on the wide lateral shoulders (`|dx| > neck_r + 0.02`), slide
        //    naturally FORWARD over the collarbone (`+Z`) or BACKWARD down the upper back (`-Z`)
        //    instead of splaying sideways out along the arms!
        if p.y < self.body_y_max && p.y > self.body_y_min - 0.05 {
            let dx = p.x - self.neck_x;
            let dz = p.z - self.neck_z;
            let dist_b = (dx * dx + dz * dz).sqrt();
            let az = dx.atan2(dz);
            let min_r = self.sample_body_r(p.y, az) + clearance + 0.008;
            if dist_b > 1e-4 && dist_b < min_r {
                let fade = ((self.body_y_max - p.y) / 0.045).clamp(0.0, 1.0);
                let smooth_fade = fade * fade * (3.0 - 2.0 * fade);
                let shoulder_zone = ((self.body_y_max - 0.06 - p.y) / 0.12).clamp(0.0, 1.0);
                // Check front/back chest thickness at this `x` rather than wide lateral deltoid span
                let z_sign = if dz >= -0.008 { 1.0_f32 } else { -1.0_f32 };
                let fb_az = if z_sign > 0.0 {
                    dx.signum() * 0.42
                } else {
                    dx.signum() * (PI - 0.42)
                };
                let fb_r = self.sample_body_r(p.y, fb_az) + clearance + 0.010;
                // Blend radial neck push (upper neck) -> anterior/posterior clavicle slide (shoulders)
                let push_x = dx / dist_b;
                let push_z = dz / dist_b;
                let slide_x = push_x * (1.0 - 0.72 * shoulder_zone);
                let slide_z =
                    push_z * (1.0 - 0.72 * shoulder_zone) + z_sign * (0.72 * shoulder_zone);
                let slide_dir = Vec2::new(slide_x, slide_z).normalize_or(Vec2::new(0.0, z_sign));
                let target_dist =
                    (min_r * (1.0 - shoulder_zone) + fb_r * shoulder_zone).max(dist_b);
                let delta = (target_dist - dist_b) * smooth_fade;
                p.x += slide_dir.x * delta;
                p.z += slide_dir.y * delta;
            }
        }

        let macro_n = if p.y >= self.skull_center.y - 0.035 {
            (p - self.skull_center).normalize_or(Vec3::Y)
        } else {
            Vec3::new(p.x - self.neck_x, 0.18, p.z - self.neck_z).normalize_or(Vec3::Z)
        };
        (p, macro_n)
    }

    /// Exact anatomical scalp hairline elevation angle `phi(az)` calibrated to `forehead_phi`:
    /// gentle natural forehead arch -> soft temple curve -> smooth tapered sideburn ->
    /// clean arch OVER the ear -> nape (zero jagged temple notches!).
    #[inline]
    fn hairline_phi(&self, az: f32, soft_female: bool) -> f32 {
        let a = az.abs();
        let base_forehead = self.forehead_phi + if soft_female { 0.03 } else { 0.0 };
        let widow = 0.026 * (-((a / 0.28).powi(2))).exp();
        let temple_recess =
            (if soft_female { -0.015 } else { -0.042 }) * (-(((a - 0.62) / 0.30).powi(2))).exp();
        let sideburn_drop =
            (if soft_female { 0.18 } else { 0.26 }) * (-(((a - 1.24) / 0.26).powi(2))).exp();
        let ear_arch = -0.11 * (-(((a - 1.62) / 0.24).powi(2))).exp();
        let nape_t = ((a - 1.80) / 0.70).clamp(0.0, 1.0);
        let nape_drop = 0.44 * nape_t * nape_t * (3.0 - 2.0 * nape_t);
        (base_forehead + widow + temple_recess + sideburn_drop + ear_arch + nape_drop)
            .clamp(0.95, 1.72)
    }
}

/// Internal guide-curve & clumped-ribbon hair builder for [`build_hair_cards_mesh`].
struct HairGroomBuilder {
    hull: BodyCollisionHull,
    clip_scale: f32,
    positions: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
    macro_normals: Vec<Vec3>,
}

impl HairGroomBuilder {
    // Break up the straight edge of the broadest card. The short hairs
    // at the temple start inside the part and end just ahead of the ear.
    fn temple_locks(&mut self, seed: u32, long: bool) {
        for (side, salt) in [(-1_f32, 2999_u32), (1_f32, 5987_u32)] {
            for i in 0..16_u32 {
                let id = seed ^ (salt + i * 211);
                let drift = hash_u32(id);
                let reach = hash_u32(id ^ 0xC151_3A8D);
                let t = (i as f32 + drift) / 16.;
                let az = if long {
                    0.54 + t * 0.27
                } else {
                    0.80 + t * 0.39
                };
                let start = self.hull.hairline_phi(az, long) - 0.25;
                let end = self.hull.brow_phi + reach * 0.18 + if long { 0.05 } else { -0.045 };
                self.push_short_tapered_lock(
                    start,
                    side * az,
                    end,
                    side * if long {
                        0.58 + 0.23 * t + 0.05 * reach
                    } else {
                        1.07 + 0.37 * t + 0.07 * reach
                    },
                    0.,
                    0.005 + drift * 0.007,
                    if long {
                        0.005 + 0.052 * drift
                    } else {
                        0.016 * drift * t
                    },
                    0.004 + 0.004 * reach,
                    drift * TAU,
                    0.0032 + 0.0027 * reach,
                    if i % 3 == 0 { 2 } else { 3 },
                    (reach - 0.5) * 0.38,
                    10,
                );
            }
        }
    }

    /// Trace ONE unified coherent swept-back medium-wave strand:
    /// ALL hairs on the scalp follow ONE continuous off-center parted swept-back flow field
    /// (ZERO crossing basket-weave angles!), sweeping smoothly over the temples & behind the
    /// ears before cascading into neck-hugging layered collar waves!
    #[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
    fn push_swept_medium_lock(
        &mut self,
        phi_root: f32,
        az_root: f32,
        part_az: f32,
        lift_peak: f32,
        length_m: f32,
        width: f32,
        wave_phase: f32,
        wave_amp: f32,
        atlas_col: u32,
        twist: f32,
        segs: usize,
    ) {
        let mut spine = Vec::with_capacity(segs + 1);
        let side_sign = if az_root < part_az { -1.0_f32 } else { 1.0_f32 };
        let front_w = (1.0 - (az_root.abs() / 1.55).clamp(0.0, 1.0)).powf(1.2);
        let temple_w = (-(((az_root.abs() - 1.05) / 0.38).powi(2))).exp();
        let back_w = ((az_root.abs() - 1.70) / 0.80).clamp(0.0, 1.0);

        // Cohesive azimuth sweep target: front & temple locks sweep cleanly behind the ear (`|az| >= 1.85`)
        // without crossing the crown at perpendicular angles!
        let az_sweep = if az_root.abs() < 1.85 {
            let sweep_mag = (0.85 + 0.92 * front_w + 0.36 * temple_w)
                * (1.0 - 0.28 * (1.0 - (phi_root / 1.2).min(1.0)));
            (az_root + side_sign * sweep_mag).clamp(-2.85, 2.85)
        } else {
            az_root + side_sign * 0.14 * (1.0 - back_w)
        };

        // Quadratic Bezier elevation curve: front forehead locks sweep cleanly UP & BACK over
        // the upper forehead & temples (`phi_ctrl` stays HIGH!) and respect the analytic
        // face-clear envelope so ZERO locks ever droop across the eyes or cheekbones!
        let phi_ctrl =
            (phi_root - 0.68 * front_w - 0.28 * temple_w + 0.14 * back_w).clamp(0.14, 1.12);
        let phi_drop_end = (1.36 + 0.22 * (1.0 - front_w * 0.45)).clamp(1.26, 1.58);

        for is in 0..=segs {
            let v = (is as f32) / (segs as f32);
            let u1 = 1.0 - v;

            let az_ease = if front_w > 0.18 {
                v.powf(0.72)
            } else {
                v * (1.16 - 0.16 * v)
            };
            let az_here = az_root + (az_sweep - az_root) * az_ease;

            let mut phi_here =
                (u1 * u1 * phi_root + 2.0 * u1 * v * phi_ctrl + v * v * phi_drop_end)
                    .clamp(0.06, 1.62);
            // Analytic face-clear envelope: any lock currently sweeping across the forehead/brows
            // (`|az_here| < 1.32`) MUST stay strictly above the hairline arch (NEVER over eyes!).
            if az_here.abs() < 1.32 {
                let max_phi_face = self.hull.hairline_phi(az_here, false) - 0.03 * (1.0 - v * 0.5);
                if phi_here > max_phi_face {
                    phi_here = max_phi_face;
                }
            }

            let lift = (0.0025
                + lift_peak
                    * (v * PI).sin().max(0.0).powf(0.68)
                    * (0.58 + 0.42 * (1.0 - back_w * 0.10)))
                * self.clip_scale;
            let (mut p, n_skull) = self.hull.skull_pt(phi_here, az_here, lift);

            // Ear-tuck clearance: gently lift locks passing directly above/behind the ear helix
            let d_ear_y = (p.y - self.hull.ear_y) / 0.038;
            let d_ear_z = (p.z - self.hull.ear_z) / 0.036;
            let ear_prox = (-0.5 * (d_ear_y * d_ear_y + d_ear_z * d_ear_z)).exp();
            if ear_prox > 0.05 && p.x.abs() > self.hull.rx * 0.72 {
                let sign_x = p.x.signum();
                p.x += sign_x * 0.011 * ear_prox * self.clip_scale;
                p.z -= 0.012 * ear_prox * self.clip_scale;
            }

            // Phase 2: gravity drape & lush collar-length 3D S-waves — ONLY engages once the lock
            // has swept safely past the cheekbones (`|az_here| > 1.24`), eliminating stray eye strands!
            let side_clear = ((az_here.abs() - 1.22) / 0.42).clamp(0.0, 1.0);
            let side_clear_s = side_clear * side_clear * (3.0 - 2.0 * side_clear);
            let drape_start = 0.42 + 0.16 * front_w;
            if v > drape_start && side_clear_s > 0.01 {
                let dt = ((v - drape_start) / (1.0 - drape_start)).clamp(0.0, 1.0);
                let drop = length_m * dt.powf(1.40) * side_clear_s * self.clip_scale;
                p.y -= drop;

                // Gently curve INWARD toward neck silhouette while preserving lush wavy collar volume
                let to_neck = Vec3::new(self.hull.neck_x - p.x, 0.0, self.hull.neck_z - p.z);
                let dist_neck = to_neck.length();
                if dist_neck > self.hull.neck_r + 0.036 {
                    // The nape turns under the occiput. Keep the wider
                    // silhouette above the ears and follow the neck below.
                    let at_nape = ((az_here.abs() - 1.65) / 0.9).clamp(0., 1.);
                    let target = self.hull.neck_r + 0.030 - 0.017 * at_nape;
                    let pull = ((dist_neck - target) * (0.34 + 0.59 * at_nape) * dt * side_clear_s)
                        .min(0.038);
                    p += (to_neck / dist_neck) * pull;
                }

                // Coherent 3D S-wave curl shared across clump children
                let lat = Vec3::new(n_skull.z, 0.0, -n_skull.x).normalize_or(Vec3::X);
                let rad = Vec3::new(n_skull.x, 0.0, n_skull.z).normalize_or(Vec3::Z);
                let env = dt * side_clear_s * (0.35 + 0.65 * (dt * PI).sin().max(0.0).powf(0.5));
                let wave_l = (v * 9.5 + wave_phase).sin() * wave_amp * env;
                let wave_r = (v * 7.0 + wave_phase * 1.3).cos() * wave_amp * 0.58 * env;
                let tip_curl = -rad * (0.006 * dt.powf(2.4) * side_clear_s * self.clip_scale);
                p += lat * wave_l + rad * wave_r + tip_curl;
            }

            let min_clear = (0.0022 + 0.008 * v * (1.0 - back_w * v)) * self.clip_scale;
            let (p_safe, macro_n) = self.hull.project_outside(p, min_clear);
            spine.push((p_safe, macro_n));
        }

        append_spine_ribbon(
            &spine,
            width,
            atlas_col,
            twist,
            &mut self.positions,
            &mut self.uvs,
            &mut self.indices,
            &mut self.macro_normals,
        );
    }

    /// Trace ONE coherent long shoulder-draping wave lock (`LongWaves`):
    /// hugs the rounded crown, curves smoothly INWARD around the neck (ZERO A-frame flaps!),
    /// and drapes organically over the clavicle/shoulder collision capsule with cohesive S-waves!
    #[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
    fn push_long_wave_lock(
        &mut self,
        phi_root: f32,
        az_root: f32,
        lift_peak: f32,
        length_m: f32,
        width: f32,
        wave_phase: f32,
        wave_amp: f32,
        forward_shoulder_bias: f32,
        atlas_col: u32,
        twist: f32,
        segs: usize,
    ) {
        let mut spine = Vec::with_capacity(segs + 1);
        let side_sign = if az_root >= 0.0 { 1.0_f32 } else { -1.0_f32 };
        let is_side = az_root.abs() < 1.85;
        // Pull temples gracefully back behind cheeks/ears before cascading over shoulders
        let az_end = if is_side {
            (az_root + side_sign * (0.42 + 0.30 * (1.0 - az_root.abs() / 1.85))).clamp(-2.85, 2.85)
        } else {
            az_root + side_sign * 0.06
        };

        for is in 0..=segs {
            let v = (is as f32) / (segs as f32);
            let s = v * v * (3.0 - 2.0 * v);
            let phi_here = (phi_root + (1.50 - phi_root) * (s * 1.15).min(1.0)).clamp(0.03, 1.54);
            let az_here = az_root + (az_end - az_root) * (v * (1.20 - 0.20 * v));

            let lift = (0.0018 + lift_peak * (v * PI).sin().max(0.0).powf(0.68)) * self.clip_scale;
            let (mut p, n_skull) = self.hull.skull_pt(phi_here, az_here, lift);

            if v > 0.24 {
                let dt = ((v - 0.24) / 0.76).clamp(0.0, 1.0);
                p.y -= length_m * dt.powf(1.42) * self.clip_scale;

                // Curve smoothly INWARD toward a graceful neck-clearing envelope (ZERO sudden
                // snap into the neck cylinder!) so profile silhouette flows unbroken to the shoulders!
                let target_r = self.hull.neck_r + 0.028 + 0.016 * (1.0 - dt * 0.40);
                let dx = p.x - self.hull.neck_x;
                let dz = p.z - self.hull.neck_z;
                let cur_r = (dx * dx + dz * dz).sqrt();
                if cur_r > target_r {
                    let pull_t = (dt * dt * (3.0 - 2.0 * dt)) * 0.52;
                    let new_r = cur_r + (target_r - cur_r) * pull_t;
                    p.x = self.hull.neck_x + dx * (new_r / cur_r);
                    p.z = self.hull.neck_z + dz * (new_r / cur_r);
                }

                // Front-side locks gently drape forward over collarbones; back locks flow down upper back
                if forward_shoulder_bias.abs() > 0.001 && dt > 0.35 {
                    let st = ((dt - 0.35) / 0.65).clamp(0.0, 1.0);
                    p.z += forward_shoulder_bias * st * st * self.clip_scale;
                }

                // Lush cohesive 3D S-wave curl + gentle inward curl at the tips
                let lat = Vec3::new(n_skull.z, 0.0, -n_skull.x).normalize_or(Vec3::X);
                let rad = Vec3::new(n_skull.x, 0.0, n_skull.z).normalize_or(Vec3::Z);
                let wave_env = dt * (0.30 + 0.70 * dt);
                let wave_l = (v * 11.5 + wave_phase).sin() * wave_amp * wave_env;
                let wave_r = (v * 8.5 + wave_phase * 1.25).cos() * wave_amp * 0.55 * wave_env;
                let inward_tip = -rad * (0.010 * dt.powf(2.6) * self.clip_scale);
                p += lat * wave_l + rad * wave_r + inward_tip;
            }

            let min_clear = (0.002 + 0.010 * v) * self.clip_scale;
            let (p_safe, macro_n) = self.hull.project_outside(p, min_clear);
            spine.push((p_safe, macro_n));
        }

        append_spine_ribbon(
            &spine,
            width,
            atlas_col,
            twist,
            &mut self.positions,
            &mut self.uvs,
            &mut self.indices,
            &mut self.macro_normals,
        );
    }

    /// Trace a short close-hugging tapered strand (hairline baby-hairs, sideburns, or `ShortCrop`).
    #[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
    fn push_short_tapered_lock(
        &mut self,
        phi_root: f32,
        az_root: f32,
        phi_end: f32,
        az_end: f32,
        arch_phi: f32,
        lift_peak: f32,
        drop_y: f32,
        width: f32,
        wave_phase: f32,
        wave_amp: f32,
        atlas_col: u32,
        twist: f32,
        segs: usize,
    ) {
        let mut spine = Vec::with_capacity(segs + 1);
        for is in 0..=segs {
            let v = (is as f32) / (segs as f32);
            let s = v * v * (3.0 - 2.0 * v);
            let phi_here =
                (phi_root + (phi_end - phi_root) * s - arch_phi * (v * PI).sin()).clamp(0.05, 1.72);
            let az_here = az_root + (az_end - az_root) * s;
            let lift = (0.0025 + lift_peak * (v * PI).sin().max(0.0).powf(0.75)) * self.clip_scale;
            let (mut p, n_skull) = self.hull.skull_pt(phi_here, az_here, lift);
            if drop_y > 0.0005 {
                p.y -= drop_y * v.powf(1.55) * self.clip_scale;
            }
            let lat = Vec3::new(n_skull.z, 0.0, -n_skull.x).normalize_or(Vec3::X);
            p += lat * ((v * 8.0 + wave_phase).sin() * wave_amp * v);
            let (p_safe, macro_n) = self.hull.project_outside(p, 0.0024 * self.clip_scale);
            spine.push((p_safe, macro_n));
        }

        append_spine_ribbon(
            &spine,
            width,
            atlas_col,
            twist,
            &mut self.positions,
            &mut self.uvs,
            &mut self.indices,
            &mut self.macro_normals,
        );
    }
}

/// Build natural 3D guide-curve clumped hair-card ribbons with **Body Collision Draping**
/// and **Hybrid Normal Transfer** (cohesive skull macro-normals blended with arched 3D lock
/// curvature so hair reads like sculpted real human locks rather than flat crossing tape!).
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::many_single_char_names
)]
pub fn build_hair_cards_mesh(
    style: HairStyle,
    clip_mode: HairClipMode,
    canonical: &CanonicalMesh,
    deformed_positions: &[Vec3],
    skeleton: &FittedSkeleton,
    appearance: &AppearanceSpec,
    seed: u64,
) -> Option<BakedMesh> {
    if style == HairStyle::Bald || clip_mode == HairClipMode::Hidden {
        return None;
    }
    let head_bone = skeleton.find_any_bone(&["head", "neck_01"]).unwrap_or(0);
    let hull = BodyCollisionHull::from_mesh(canonical, deformed_positions, skeleton)?;

    let clip_scale = match clip_mode {
        HairClipMode::Full | HairClipMode::UnderBrim => 1.0,
        HairClipMode::CrownCompressed => 0.45,
        HairClipMode::TuckedUnderHood => 0.20,
        HairClipMode::Hidden => return None,
    };

    let mut gb = HairGroomBuilder {
        hull,
        clip_scale,
        positions: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
        macro_normals: Vec::new(),
    };

    let seed32 = (seed as u32).wrapping_mul(2_654_435_761);

    match style {
        HairStyle::SweptMedium => {
            // ── UNIFIED OFF-CENTER PARTED SWEPT-BACK LAYERED WAVES ──
            let part_az = -0.34_f32;

            // Tier 1: Close-hugging under-volume root bed recessed cleanly `0.11 rad` INSIDE
            //         the exposed front/temple hairline (rule: NEVER put opaque Col 0
            //         root edges directly on the visible forehead/temple skin — ZERO bricky steps!)
            let base_rows = 7usize;
            for r in 0..base_rows {
                let rt = (r as f32 + 0.5) / (base_rows as f32);
                let cols = 16 + r * 3;
                for c in 0..cols {
                    let ct = (c as f32 + 0.5) / (cols as f32);
                    let id = seed32 ^ (r as u32 * 409 + c as u32 * 97 + 19);
                    let j1 = hash_u32(id);
                    let j2 = hash_u32(id ^ 0x5A17_9C31);
                    let az0 = -PI + ct * TAU + (j1 - 0.5) * 0.10;
                    let h_phi = gb.hull.hairline_phi(az0, false);
                    let recess = if az0.abs() < 1.35 { 0.05 } else { 0.02 };
                    let phi0 = (0.08 + rt * (h_phi - recess - 0.06) + (j2 - 0.5) * 0.04)
                        .clamp(0.06, h_phi - recess);
                    let is_back = az0.abs() > 1.35;
                    let len = (if is_back { 0.118 } else { 0.090 })
                        + 0.064 * (phi0 / 1.5).clamp(0.2, 1.0)
                        + 0.028 * j1;
                    gb.push_swept_medium_lock(
                        phi0,
                        az0,
                        part_az,
                        (if is_back { 0.013 } else { 0.007 }) + 0.005 * j2,
                        len,
                        0.0205 + 0.0045 * j1,
                        j2 * TAU,
                        0.0044,
                        u32::from(az0.abs() < 1.35 && phi0 > h_phi - 0.12),
                        (j1 - 0.5) * 0.18,
                        10,
                    );
                }
            }

            // Tier 1b: Lush Front-Crest & Part-Line Bridge (uses soft-rooted Col 1/2 overlapping
            //          across `part_az` + dedicated straight-back crown crest locks -> ZERO bare wedge!)
            for i in 0..72usize {
                let it = (i as f32) / 71.0;
                let pid = seed32 ^ (i as u32 * 151 + 881);
                let p0 = hash_u32(pid);
                let p1 = hash_u32(pid ^ 0x4A13_9B21);
                let p2 = hash_u32(pid ^ 0x9E37_79B9);
                let az0 = -1.12 + it * 2.24;
                let h_phi = gb.hull.hairline_phi(az0, false);
                let phi0 = (h_phi - 0.01 - p0 * 0.38).clamp(0.54, h_phi + 0.01);
                let eff_part = if (az0 - part_az).abs() < 0.28 {
                    if i % 3 == 0 { az0 + 0.06 } else { az0 - 0.06 }
                } else {
                    part_az
                };
                gb.push_swept_medium_lock(
                    phi0,
                    az0,
                    eff_part,
                    0.012 + 0.007 * p2,
                    0.115 + 0.058 * p1,
                    0.0155 + 0.0042 * p0,
                    p2 * TAU,
                    0.0054,
                    if phi0 > h_phi - 0.09 { 2 } else { 1 },
                    (p1 - 0.5) * 0.22,
                    11,
                );
            }
            // Dedicated brushed-back crown crest locks right across the front parting zone
            // (sweeps cleanly UP & BACK over the forehead arch -> completely closes Gale's part wedge!)
            for k in 0..28usize {
                let kt = (k as f32) / 27.0;
                let cid = seed32 ^ (k as u32 * 197 + 1601);
                let c0 = hash_u32(cid);
                let c1 = hash_u32(cid ^ 0x6A09_E667);
                let az0 = part_az - 0.28 + kt * 0.72;
                let h_phi = gb.hull.hairline_phi(az0, false);
                let phi0 = (h_phi + 0.01 - c0 * 0.22).clamp(0.84, h_phi + 0.02);
                let phi_end = (0.24 + c1 * 0.24).clamp(0.18, 0.56);
                let az_end = az0 + 0.26 + 0.24 * c1;
                gb.push_short_tapered_lock(
                    phi0,
                    az0,
                    phi_end,
                    az_end,
                    0.08,
                    0.009 + 0.005 * c0,
                    0.0,
                    0.0135 + 0.0038 * c1,
                    c0 * TAU,
                    0.0026,
                    if k % 3 == 0 { 2 } else { 1 },
                    (c1 - 0.5) * 0.20,
                    9,
                );
            }

            // Tier 2: Sculpted Clumped Guide Waves (~32 coherent guide clumps × 6 narrow child locks)
            let guide_count = 32usize;
            for g in 0..guide_count {
                let gt = (g as f32 + 0.5) / (guide_count as f32);
                let gid = seed32 ^ (g as u32 * 313 + 701);
                let gr0 = hash_u32(gid);
                let gr1 = hash_u32(gid ^ 0x9E37_79B9);
                let gr2 = hash_u32(gid ^ 0x7F4A_7C15);

                let az_g = if g < 18 {
                    let ft = (g as f32 + 0.5) / 18.0;
                    -1.26 + ft * 2.52
                } else {
                    let bt = ((g - 18) as f32 + 0.5) / 14.0;
                    let raw = 1.24 + bt * (TAU - 2.48);
                    if raw > PI { raw - TAU } else { raw }
                };
                let h_phi = gb.hull.hairline_phi(az_g, false);
                let phi_g = if g < 18 {
                    (h_phi - 0.04 - 0.42 * gr0).clamp(0.32, h_phi - 0.01)
                } else {
                    (0.14 + 0.78 * gt * 0.45 + gr0 * 0.55).clamp(0.12, h_phi - 0.06)
                };
                let g_wave_phase = gr1 * TAU;
                let g_lift = 0.013 + 0.008 * gr2;
                let g_len = 0.095 + 0.060 * gr0;

                let children = 6usize;
                for ch in 0..children {
                    let cid = gid.wrapping_add(ch as u32 * 137 + 41);
                    let cr0 = hash_u32(cid);
                    let cr1 = hash_u32(cid ^ 0x4C19_0601);
                    let cr2 = hash_u32(cid ^ 0xD1B5_4A32);
                    let az0 = az_g + (cr0 - 0.5) * 0.16;
                    let h_local = gb.hull.hairline_phi(az0, false);
                    let phi0 = (phi_g + (cr1 - 0.5) * 0.16).clamp(0.08, h_local - 0.06);
                    let near_front_edge = az0.abs() < 1.35 && phi0 > h_local - 0.14;
                    let col = if near_front_edge {
                        if ch % 2 == 0 { 2 } else { 3 }
                    } else {
                        match ch {
                            0 | 1 => 0,
                            4 => 2,
                            _ => 1,
                        }
                    };
                    let is_back = az0.abs() > 1.35;
                    gb.push_swept_medium_lock(
                        phi0,
                        az0,
                        part_az,
                        g_lift + (if is_back { 0.005 } else { 0.0 }) + (cr2 - 0.4) * 0.005,
                        (g_len + if is_back { 0.030 } else { 0.0 }) * (0.86 + 0.28 * cr1),
                        0.0130 + 0.0044 * cr0,
                        g_wave_phase + (cr2 - 0.5) * 0.55,
                        0.0062 + 0.0028 * cr1,
                        col,
                        (cr0 - 0.5) * 0.34,
                        11,
                    );
                }
            }

            // Tier 3: Outer Silhouette Breakup & Airy Rim-Lit Flyaway Strands
            let wisp_count = 68usize;
            for i in 0..wisp_count {
                let it = (i as f32 + 0.5) / (wisp_count as f32);
                let wid = seed32 ^ (i as u32 * 227 + 2111);
                let w0 = hash_u32(wid);
                let w1 = hash_u32(wid ^ 0x3C6E_F372);
                let w2 = hash_u32(wid ^ 0xA54F_F53A);
                let az0 = -PI + it * TAU;
                let h_phi = gb.hull.hairline_phi(az0, false);
                let phi0 = (0.15 + w0 * (h_phi - 0.18)).clamp(0.10, h_phi - 0.01);
                gb.push_swept_medium_lock(
                    phi0,
                    az0,
                    part_az,
                    0.018 + 0.007 * w1,
                    0.098 + 0.065 * w2,
                    0.0072 + 0.0034 * w0,
                    w1 * TAU,
                    0.0085 + 0.0035 * w2,
                    if i % 3 == 0 { 2 } else { 3 },
                    (w2 - 0.5) * 0.46,
                    11,
                );
            }

            // Tier 4: Plush Feathered Forehead Hairline Baby-Hairs & Smooth Temple-to-Sideburn Blend!
            let baby_count = 64usize;
            for i in 0..baby_count {
                let bt = (i as f32) / ((baby_count - 1) as f32);
                let bid = seed32 ^ (i as u32 * 179 + 4099);
                let b0 = hash_u32(bid);
                let b1 = hash_u32(bid ^ 0x510E_527F);
                let az0 = -1.24 + bt * 2.48;
                let side_sign = if az0 < part_az - 0.06 {
                    -1.0_f32
                } else {
                    1.0_f32
                };
                let h_phi = gb.hull.hairline_phi(az0, false);
                let phi0 = (h_phi + 0.01 - 0.05 * b0).clamp(0.95, 1.50);
                let phi_end = (phi0 - 0.36 - 0.14 * b1).clamp(0.45, 1.15);
                let az_end = az0 + side_sign * (0.48 + 0.24 * b1);
                gb.push_short_tapered_lock(
                    phi0,
                    az0,
                    phi_end,
                    az_end,
                    0.06,
                    0.0038 + 0.0030 * b0,
                    0.0,
                    0.0105 + 0.0036 * b1,
                    b0 * TAU,
                    0.0022,
                    if i % 3 == 0 { 3 } else { 2 },
                    (b1 - 0.5) * 0.22,
                    7,
                );
            }
            // Soft continuous temple-corner & sideburn sweep (bridges temple corner smoothly over ear!)
            for &side_sign in &[-1.0_f32, 1.0_f32] {
                for k in 0..28usize {
                    let kt = (k as f32) / 27.0;
                    let sid = seed32 ^ (k as u32 * 83 + if side_sign > 0.0 { 5209 } else { 5779 });
                    let s0 = hash_u32(sid);
                    let s1 = hash_u32(sid ^ 0x1F83_D9AB);
                    let az0 = side_sign * (0.68 + kt * 0.72);
                    let h_phi = gb.hull.hairline_phi(az0, false);
                    let phi0 =
                        (h_phi - 0.24 + kt * 0.22 + (s0 - 0.5) * 0.08).clamp(0.84, h_phi + 0.02);
                    let is_upper = k < 18;
                    let (phi_end, az_end, drop) = if is_upper {
                        (
                            phi0 + 0.20,
                            az0 + side_sign * (0.62 + 0.20 * s0),
                            0.024 * s1,
                        )
                    } else {
                        (
                            phi0 + 0.22 + 0.08 * s0,
                            az0 + side_sign * 0.12,
                            0.018 + 0.012 * s1,
                        )
                    };
                    gb.push_short_tapered_lock(
                        phi0,
                        az0,
                        phi_end,
                        az_end,
                        0.02,
                        0.0035 + 0.0025 * s0,
                        drop,
                        if is_upper {
                            0.0120 + 0.0034 * s1
                        } else {
                            0.0072 + 0.0028 * s1
                        },
                        s1 * TAU,
                        0.0020,
                        if is_upper && k % 2 == 0 { 2 } else { 3 },
                        (s0 - 0.5) * 0.20,
                        7,
                    );
                }
            }
        }
        HairStyle::LongWaves | HairStyle::CenterPart => {
            let parted = style == HairStyle::CenterPart;
            let extra_length = if parted { 0.120 } else { 0. };
            // ── SLEEK CROWN + LUSH CURTAIN BANGS + NECK/SHOULDER WAVES ──
            let part_az = -0.04_f32;
            let brow_phi = gb.hull.brow_phi;

            // Tier 1: Dense inner crown & behind-neck volume (eliminates hollow see-through slits!)
            let inner_count = 104usize;
            for i in 0..inner_count {
                let it = (i as f32 + 0.5) / (inner_count as f32);
                let id = seed32 ^ (i as u32 * 127 + 311);
                let j0 = hash_u32(id);
                let j1 = hash_u32(id ^ 0x6A09_E667);
                let raw = 0.52 + it * (TAU - 1.04);
                let az0 = if raw > PI { raw - TAU } else { raw };
                let phi0 = 0.06 + j0 * 0.38;
                let fwd_bias = if az0.abs() < 1.65 { 0.022 } else { -0.012 };
                gb.push_long_wave_lock(
                    phi0,
                    az0,
                    0.007 + 0.004 * j1,
                    0.230 + 0.060 * j0 + extra_length,
                    0.0210 + 0.0048 * j1,
                    j1 * TAU,
                    0.0048,
                    fwd_bias,
                    0,
                    (j0 - 0.5) * 0.18,
                    12,
                );
            }

            // Tier 2: Sculpted Long S-Wave Clumps (~30 guides × 6 child locks)
            let guide_count = 30usize;
            for g in 0..guide_count {
                let gt = (g as f32 + 0.5) / (guide_count as f32);
                let gid = seed32 ^ (g as u32 * 281 + 911);
                let gr0 = hash_u32(gid);
                let gr1 = hash_u32(gid ^ 0xBB67_AE85);
                let gr2 = hash_u32(gid ^ 0x3C6E_F372);
                let raw = 0.44 + gt * (TAU - 0.88);
                let az_g = if raw > PI { raw - TAU } else { raw };
                let phi_g = 0.04 + gr0 * 0.22;
                let g_phase = gr1 * TAU;
                let g_len = 0.240 + 0.072 * gr2 + extra_length;
                let is_front_drape = az_g.abs() < 1.55;
                let fwd_bias = if is_front_drape {
                    0.036 + 0.018 * gr0
                } else {
                    -0.014
                };

                for ch in 0..6usize {
                    let cid = gid.wrapping_add(ch as u32 * 109 + 29);
                    let cr0 = hash_u32(cid);
                    let cr1 = hash_u32(cid ^ 0xA54F_F53A);
                    let cr2 = hash_u32(cid ^ 0x510E_527F);
                    let az0 = az_g + (cr0 - 0.5) * 0.14;
                    let phi0 = (phi_g + (cr1 - 0.5) * 0.12).clamp(0.03, 0.42);
                    let col = match ch {
                        0 | 1 => 0,
                        4 => 2,
                        _ => 1,
                    };
                    gb.push_long_wave_lock(
                        phi0,
                        az0,
                        0.012 + 0.006 * cr2,
                        g_len * (0.88 + 0.24 * cr1),
                        0.0142 + 0.0044 * cr0,
                        g_phase + (cr2 - 0.5) * 0.50,
                        0.0074 + 0.0030 * cr1,
                        fwd_bias + (cr0 - 0.5) * 0.012,
                        col,
                        (cr0 - 0.5) * 0.30,
                        13,
                    );
                }
            }

            // Fan the crown locks into two curtains across the forehead.
            let fringe_clumps = 14usize;
            for fc in 0..fringe_clumps {
                let ft = (fc as f32 + 0.5) / (fringe_clumps as f32);
                let fcid = seed32 ^ (fc as u32 * 193 + 2207);
                let f0 = hash_u32(fcid);
                let f1 = hash_u32(fcid ^ 0x9B05_688C);
                let az_c = -0.72 + ft * 1.44;
                let dist_part = (az_c - part_az).abs();
                let side_s = if az_c < part_az { -1.0_f32 } else { 1.0_f32 };

                for sub in 0..6usize {
                    let sid = fcid.wrapping_add(sub as u32 * 73 + 17);
                    let s0 = hash_u32(sid);
                    let s1 = hash_u32(sid ^ 0x1F83_D9AB);
                    let s2 = hash_u32(sid ^ 0x5BE0_CD19);
                    let az0 = az_c + (s0 - 0.5) * 0.095;
                    let phi0 = 0.04 + s1 * 0.14;
                    let outer_t = ((dist_part - 0.24) / 0.50).clamp(0.0, 1.0);
                    let (phi0, az0, az_end) = if parted {
                        // Roots run along the part. Their tips fan out along the temple.
                        let across = ((fc * 6 + sub) as f32 + 0.5) / (fringe_clumps * 6) as f32;
                        // A centre part grows outwards. Bias the exits to the
                        // temples so the locks sweep across the forehead instead
                        // of ending in a straight row above it.
                        let reach = (2.0 * across - 1.0).abs();
                        let tip = part_az + side_s * (0.49 + reach * 1.09 + 0.07 * (f1 - 0.5));
                        (
                            gb.hull.hairline_phi(part_az, true)
                                * (1.02 - 0.90 * reach + 0.029 * (s1 - 0.5)),
                            part_az - 0.015 * side_s + 0.04 * (s2 - 0.5),
                            tip,
                        )
                    } else {
                        (
                            phi0,
                            az0,
                            az0 + side_s * 0.20 * outer_t * outer_t + (s2 - 0.5) * 0.032,
                        )
                    };
                    // The curtain parts above the brow and lengthens toward the temples.
                    // Adjacent locks share a guide, with a softer, staggered tip line.
                    let open_part = (1. - (dist_part / 0.48).min(1.)).powi(2);
                    let phi_end = if parted {
                        gb.hull.hairline_phi(az_end, true) + 0.06 - 0.08 * open_part
                            + 0.085 * (f0 - 0.5)
                            + 0.045 * (s0 - 0.5)
                    } else {
                        (brow_phi - 0.09 - 0.24 * open_part
                            + 0.18 * outer_t
                            + 0.085 * (f0 - 0.5)
                            + 0.042 * (s0 - 0.5))
                            .min(1.60)
                    };
                    let drop = (0.004 + 0.030 * outer_t * outer_t) * (0.88 + 0.24 * s1);
                    let col = match sub {
                        0 | 1 => 0,
                        2 | 3 => 1,
                        4 => 2,
                        _ => 3,
                    };
                    let width = match sub {
                        0 | 1 => 0.0190 + 0.0040 * s0,
                        2 | 3 => 0.0145 + 0.0036 * s0,
                        4 => 0.0110 + 0.0030 * s0,
                        _ => 0.0078 + 0.0024 * s0,
                    };
                    let lift = match sub {
                        0 | 1 => 0.0068 + 0.0035 * s1,
                        2 | 3 => 0.0108 + 0.0045 * s2,
                        _ => 0.0145 + 0.0045 * s2,
                    };
                    gb.push_short_tapered_lock(
                        phi0,
                        az0,
                        phi_end,
                        az_end,
                        0.018,
                        if parted { lift * 0.78 } else { lift },
                        if parted { drop * 0.81 } else { drop },
                        if parted { width * 0.74 } else { width },
                        f0 * TAU + (s2 - 0.5) * 0.35,
                        0.0026 + 0.0014 * f1,
                        col,
                        (s0 - 0.5) * 0.16,
                        11,
                    );
                }
            }

            // Tier 4: Delicate Cheekbone Tendrils & Outer Rim-Lit Flyaway Wisps
            for &side_sign in &[-1.0_f32, 1.0_f32] {
                for k in 0..10usize {
                    let kt = (k as f32) / 9.0;
                    let tid = seed32 ^ (k as u32 * 67 + if side_sign > 0.0 { 4409 } else { 4903 });
                    let t0 = hash_u32(tid);
                    let t1 = hash_u32(tid ^ 0x6A09_E667);
                    let az0 = side_sign * (0.62 + kt * 0.38);
                    gb.push_long_wave_lock(
                        0.12 + kt * 0.14,
                        az0,
                        0.014 + 0.005 * t0,
                        0.140 + 0.088 * kt,
                        0.0092 + 0.0034 * t1,
                        t0 * TAU,
                        0.0068 + 0.0028 * t1,
                        0.024 + 0.014 * (1.0 - kt),
                        if k % 2 == 0 { 2 } else { 3 },
                        (t1 - 0.5) * 0.34,
                        11,
                    );
                }
            }
            for i in 0..42usize {
                let it = (i as f32 + 0.5) / 42.0;
                let wid = seed32 ^ (i as u32 * 199 + 6131);
                let w0 = hash_u32(wid);
                let w1 = hash_u32(wid ^ 0xBB67_AE85);
                let raw = 0.52 + it * (TAU - 1.04);
                let az0 = if raw > PI { raw - TAU } else { raw };
                gb.push_long_wave_lock(
                    0.06 + w0 * 0.28,
                    az0,
                    0.018 + 0.007 * w1,
                    0.22 + 0.08 * w0,
                    0.0068 + 0.0028 * w1,
                    w1 * TAU,
                    0.0105,
                    if az0.abs() < 1.5 { 0.032 } else { -0.010 },
                    3,
                    (w0 - 0.5) * 0.44,
                    12,
                );
            }
        }
        HairStyle::ShortCrop => {
            // ── MODERN TAPERED TEXTURED SHORT CROP (CONTINUOUS FLOW + TAPERED TEMPLES/SIDEBURNS) ──
            let part_az = -0.34_f32;

            // Tier 1: Continuous close-hugging scalp & tapered sides/temples/nape carpet
            //         (smooth blend across `|az|` — ZERO discontinuous temple gap above the ear!)
            let base_rows = 8usize;
            for r in 0..base_rows {
                let rt = (r as f32 + 0.5) / (base_rows as f32);
                let cols = 18 + r * 4;
                for c in 0..cols {
                    let ct = (c as f32 + 0.5) / (cols as f32);
                    let id = seed32 ^ (r as u32 * 431 + c as u32 * 89 + 1103);
                    let j0 = hash_u32(id);
                    let j1 = hash_u32(id ^ 0x3C6E_F372);
                    let az0 = -PI + ct * TAU + (j0 - 0.5) * 0.09;
                    let h_phi = gb.hull.hairline_phi(az0, false);
                    let recess = if az0.abs() < 1.30 { 0.04 } else { 0.02 };
                    let phi0 = (0.06 + rt * (h_phi - recess - 0.04)).clamp(0.05, h_phi - recess);
                    let side_s = if az0 < part_az { -1.0_f32 } else { 1.0_f32 };
                    let front_blend = (1.0 - ((az0.abs() - 0.55) / 0.85).clamp(0.0, 1.0)).powf(1.2);
                    let d_phi = -0.14 * front_blend + 0.24 * (1.0 - front_blend);
                    let phi_end = (phi0 + d_phi + (j1 - 0.5) * 0.08).clamp(0.24, h_phi + 0.08);
                    let az_end = az0 + side_s * (0.12 + 0.22 * front_blend);
                    let near_edge = az0.abs() < 1.30 && phi0 > h_phi - 0.10;
                    gb.push_short_tapered_lock(
                        phi0,
                        az0,
                        phi_end,
                        az_end,
                        0.03 * front_blend,
                        0.0040 + 0.0030 * j1,
                        0.005 * (1.0 - front_blend) * j0,
                        0.0170 + 0.0040 * j0,
                        j1 * TAU,
                        0.0018,
                        if near_edge {
                            2
                        } else {
                            u32::from((r + c) % 3 != 0)
                        },
                        (j0 - 0.5) * 0.18,
                        7,
                    );
                }
            }

            // Tier 1b: Dedicated close-tapered temple & sideburn blend wrapping cleanly around both ears!
            for &side_sign in &[-1.0_f32, 1.0_f32] {
                for r in 0..4usize {
                    let rt = (r as f32) / 3.0;
                    for k in 0..14usize {
                        let kt = (k as f32) / 13.0;
                        let tid = seed32
                            ^ (r as u32 * 317
                                + k as u32 * 79
                                + if side_sign > 0.0 { 6101 } else { 6421 });
                        let t0 = hash_u32(tid);
                        let t1 = hash_u32(tid ^ 0x510E_527F);
                        let az0 = side_sign * (0.82 + kt * 0.96);
                        let h_phi = gb.hull.hairline_phi(az0, false);
                        let phi0 = (h_phi - 0.36 + rt * 0.36).clamp(0.70, h_phi + 0.02);
                        let phi_end = (phi0 + 0.18 + 0.08 * t0).min(h_phi + 0.12);
                        let az_end = az0 + side_sign * (0.10 + 0.10 * t1);
                        gb.push_short_tapered_lock(
                            phi0,
                            az0,
                            phi_end,
                            az_end,
                            0.01,
                            0.0025 + 0.0020 * t0,
                            0.008 * rt,
                            0.0125 + 0.0032 * t1,
                            t0 * TAU,
                            0.0015,
                            if rt > 0.7 { 2 } else { 1 },
                            (t1 - 0.5) * 0.16,
                            6,
                        );
                    }
                }
            }

            // A short crop follows the contour behind the ear into the
            // nape. Comb overlapping, increasingly fine locks down the
            // side instead of leaving the edge of the cap exposed.
            for sign in [-1.0_f32, 1.] {
                for i in 0..48_u32 {
                    let u = i as f32 / 47.;
                    let seed = seed32 ^ (i * 157 + if sign > 0. { 5311 } else { 7291 });
                    let a = hash_u32(seed);
                    let b = hash_u32(seed ^ 0x4ead_0105);
                    let az = sign * (1.02 + u * 2.14 + 0.038 * (a - 0.5));
                    let edge = gb.hull.hairline_phi(az, false);
                    let temple = (-((az.abs() - 1.21) / 0.185).powi(2)).exp();
                    let back = ((az.abs() - 1.70) / 0.64).clamp(0., 1.);
                    for row in 0..2 {
                        let t = row as f32;
                        gb.push_short_tapered_lock(
                            edge - 0.22 + 0.16 * t,
                            az,
                            (edge + 0.22 + temple * 0.15 + back * 0.10 + 0.07 * (b - 0.5))
                                .min(1.72),
                            az + sign * (0.10 + 0.055 * a - 0.11 * temple),
                            0.,
                            0.003 + 0.0015 * b,
                            0.005 + 0.012 * t + 0.013 * back + (a - 0.5) * 0.005,
                            0.0135 - 0.004 * t + 0.002 * b,
                            a * TAU,
                            0.0012,
                            if row == 0 { 1 } else { 2 },
                            0.16 * (b - 0.5),
                            6,
                        );
                    }
                }
            }

            // Tier 2: Textured tousled crown & subtly lifted swept-side front quiff (26 guides × 6 locks)
            let guide_count = 26usize;
            for g in 0..guide_count {
                let gt = (g as f32 + 0.5) / (guide_count as f32);
                let gid = seed32 ^ (g as u32 * 257 + 3109);
                let gr0 = hash_u32(gid);
                let gr1 = hash_u32(gid ^ 0xA54F_F53A);
                let az_g = -PI + gt * TAU;
                let h_phi = gb.hull.hairline_phi(az_g, false);
                let phi_g = (0.08 + gr0 * (h_phi - 0.24).max(0.55)).clamp(0.08, h_phi - 0.04);
                let side_s = if az_g < part_az { -1.0_f32 } else { 1.0_f32 };
                let front_w = (1.0 - (az_g.abs() / 1.45).clamp(0.0, 1.0)).powf(1.1);

                for ch in 0..6usize {
                    let cid = gid.wrapping_add(ch as u32 * 97 + 13);
                    let c0 = hash_u32(cid);
                    let c1 = hash_u32(cid ^ 0x510E_527F);
                    let c2 = hash_u32(cid ^ 0x1F83_D9AB);
                    let az0 = az_g + (c0 - 0.5) * 0.16;
                    let h_loc = gb.hull.hairline_phi(az0, false);
                    let phi0 = (phi_g + (c1 - 0.5) * 0.15).clamp(0.05, h_loc - 0.02);
                    let d_phi = -0.18 * front_w + 0.30 * (1.0 - front_w);
                    let phi_end = (phi0 + d_phi + (c2 - 0.5) * 0.10).clamp(0.18, h_loc + 0.06);
                    let az_end = az0 + side_s * (0.20 + 0.30 * front_w) + (c2 - 0.5) * 0.12;
                    let col = match ch {
                        0 | 1 => 0,
                        2 | 3 => 1,
                        4 => 2,
                        _ => 3,
                    };
                    gb.push_short_tapered_lock(
                        phi0,
                        az0,
                        phi_end,
                        az_end,
                        0.03 + 0.07 * front_w,
                        0.0075 + 0.0075 * front_w + 0.0035 * c2,
                        0.005 * (1.0 - front_w),
                        0.0130 + 0.0040 * c0,
                        gr1 * TAU + (c2 - 0.5) * 0.6,
                        0.0026 + 0.0014 * c1,
                        col,
                        (c0 - 0.5) * 0.30,
                        8,
                    );
                }
            }

            // Tier 3: Soft feathered hairline micro-strands sweeping naturally WITH the front crop
            for i in 0..52usize {
                let bt = (i as f32) / 51.0;
                let bid = seed32 ^ (i as u32 * 163 + 7207);
                let b0 = hash_u32(bid);
                let b1 = hash_u32(bid ^ 0x9B05_688C);
                let az0 = -1.24 + bt * 2.48;
                let side_s = if az0 < part_az - 0.06 {
                    -1.0_f32
                } else {
                    1.0_f32
                };
                let h_phi = gb.hull.hairline_phi(az0, false);
                let phi0 = (h_phi + 0.01 - 0.04 * b0).clamp(0.95, 1.50);
                let phi_end = (phi0 - 0.18 + 0.08 * (az0.abs() / 1.24)).clamp(0.65, 1.45);
                let az_end = az0 + side_s * (0.28 + 0.14 * b1);
                gb.push_short_tapered_lock(
                    phi0,
                    az0,
                    phi_end,
                    az_end,
                    0.03,
                    0.0035 + 0.0025 * b0,
                    0.0,
                    0.0078 + 0.0028 * b1,
                    b0 * TAU,
                    0.0016,
                    if i % 2 == 0 { 2 } else { 3 },
                    (b1 - 0.5) * 0.18,
                    6,
                );
            }
        }
        HairStyle::SidePartBob => gb.side_parted_bob(seed32),
        HairStyle::HighPonytail | HairStyle::LowBun => {
            gb.gathered_hair(seed32, style == HairStyle::LowBun);
        }
        HairStyle::Bald => return None,
    }

    if matches!(style, HairStyle::CenterPart | HairStyle::SweptMedium) {
        gb.temple_locks(seed32, style == HairStyle::CenterPart);
    }

    let HairGroomBuilder {
        hull,
        mut positions,
        uvs,
        indices,
        mut macro_normals,
        ..
    } = gb;
    tuck_under_brim(
        clip_mode,
        canonical,
        deformed_positions,
        Some(&hull),
        &mut positions,
        Some(&mut macro_normals),
    );
    let local_normals = compute_smooth_normals(&positions, &indices);
    // Hybrid Normal Transfer: 54% smooth skull/neck macro-normal + 46% tubular lock curvature!
    let normals: Vec<Vec3> = local_normals
        .iter()
        .zip(&macro_normals)
        .map(|(&ln, &mn)| (mn * 0.54 + ln * 0.46).normalize_or(mn))
        .collect();
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let (joint_indices, joint_weights) = skin_hair_cards(&positions, &hull, skeleton, head_bone);

    Some(BakedMesh {
        name: "human_hair_cards".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets: Vec::new(),
        material: MaterialBinding::new(
            "hair:cards",
            PbrFallback {
                base_color: [
                    appearance.hair_color[0],
                    appearance.hair_color[1],
                    appearance.hair_color[2],
                    1.0,
                ],
                metallic: 0.0,
                roughness: 0.44,
                ior: 1.55,
                clearcoat: 0.0,
                clearcoat_roughness: 0.38,
            },
        )
        .with_param("strand_atlas", ashlar_people::MaterialParam::Bool(true)),
        colors: Vec::new(),
    })
}

/// Append one 4-across strongly U-arched tubular spline lock directly from an explicit 3D spine
/// curve with natural root pinch, graceful tip taper, and smooth Normal Transfer metadata.
#[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
fn append_spine_ribbon(
    spine: &[(Vec3, Vec3)],
    width: f32,
    atlas_col: u32,
    twist_amp: f32,
    positions: &mut Vec<Vec3>,
    uvs: &mut Vec<Vec2>,
    indices: &mut Vec<u32>,
    macro_normals: &mut Vec<Vec3>,
) {
    if spine.len() < 2 {
        return;
    }
    let segs = spine.len() - 1;
    let base_v = positions.len() as u32;
    let u_min = ((atlas_col & 3) as f32) * 0.25 + 0.004;
    let u_span = 0.242_f32;

    for (is, &(center, macro_n)) in spine.iter().enumerate() {
        let v = (is as f32) / (segs as f32);
        let tang = if is == 0 {
            (spine[1].0 - spine[0].0).normalize_or(-Vec3::Y)
        } else if is == segs {
            (spine[segs].0 - spine[segs - 1].0).normalize_or(-Vec3::Y)
        } else {
            (spine[is + 1].0 - spine[is - 1].0).normalize_or(-Vec3::Y)
        };
        let side_base = macro_n.cross(tang).normalize_or(Vec3::X);
        let twist = twist_amp * v;
        let (st, ct) = twist.sin_cos();
        let side = (side_base * ct + macro_n * st).normalize_or(side_base);
        let n_rot = (macro_n * ct - side_base * st).normalize_or(macro_n);

        // Soft root pinch -> full sculpted mid-body -> graceful tapered tip
        let tip = ((v - 0.58) / 0.42).clamp(0.0, 1.0);
        let w_here =
            width * (0.72 + 0.34 * (v * PI).sin()) * (1.0 - 0.30 * v) * (1.0 - 0.70 * tip * tip);
        // Stronger tubular dome (`0.26`) so narrow locks have real 3D volume even edge-on!
        let dome = w_here * 0.26;

        for ix in 0..4usize {
            let u_local = (ix as f32) / 3.0;
            let du = (u_local - 0.5) * 2.0;
            let offset = (u_local - 0.5) * w_here;
            let bulge = (1.0 - du * du).max(0.0).sqrt() * dome;
            positions.push(center + side * offset + n_rot * bulge);
            uvs.push(Vec2::new(u_min + u_local * u_span, v));
            macro_normals.push(macro_n);
        }
    }
    for is in 0..segs {
        let r0 = base_v + (is as u32) * 4;
        let r1 = r0 + 4;
        for k in 0..3u32 {
            indices.extend_from_slice(&[
                r0 + k,
                r1 + k,
                r1 + k + 1,
                r0 + k,
                r1 + k + 1,
                r0 + k + 1,
            ]);
        }
    }
}

/// Margin inside the groom in metres. All three layers (skin tint,
/// root mesh and tufts) share this outline. In profile the cheek and
/// the throat turn at different depths, even at the same distance from
/// the centre of the face.
#[inline]
pub(crate) fn eval_beard_sdf(c: Vec3, mouth_y: f32, chin_y: f32, head_scale: f32) -> f32 {
    // Work in millimetres on the canonical head, relative to the lip seam.
    let unit = 0.001 * head_scale;
    let x = c.x.abs() / unit;
    let y = (c.y - mouth_y) / unit;
    let z = c.z / unit;
    let chin = (chin_y - mouth_y) / unit;
    let rise = ((136. - z) / 66.).clamp(0., 1.);
    let blend = |a: f32, b: f32, radius: f32| {
        let lap = (radius - (a - b).abs()).max(0.);
        a.max(b) + lap * lap / (4. * radius)
    };
    let cheek = 8. + 0.25 * (x - 25.).max(0.) + 24. * rise * rise;
    let moustache = 15. - 0.011 * x * x;
    let upper = blend(cheek, moustache, 6.) - y;
    // From the underside of the chin follow the jaw up toward the ear.
    let throat = chin - 12. + (127. - z).max(0.) * 0.62;
    let lower = y - throat;
    let corner = z - 61. + 0.76 * y;
    let jaw = upper.min(lower).min(z - 58.).min(76. - x).min(corner);
    // Leave a narrow bridge in front of the ear where the temples end.
    let width = 13. + (50. - y).clamp(0., 45.) * 0.20;
    let temple = (width - (z - 70. - (50. - y) * 0.28).abs())
        .min(x - 46.)
        .min(82. - x)
        .min(80. - y)
        .min(y - 4.);
    let lip = Vec2::new(x / 22.2, (y + 1.2) / 6.1);
    let opening = (lip.length() - 1.) * 10.;
    blend(jaw, temple, 19.).min(opening) * unit
}

/// Build the feathered beard root-shadow mesh and transfer jaw/mouth facial morph
/// targets from `body_mesh` so the beard tracks speech and expressions.
#[allow(clippy::too_many_lines, clippy::similar_names)]
#[must_use]
pub fn build_beard_mesh_with_morphs(
    beard: BeardStyle,
    canonical: &CanonicalMesh,
    deformed_positions: &[Vec3],
    skeleton: &FittedSkeleton,
    appearance: &AppearanceSpec,
    seed: u64,
    body_mesh: Option<&BakedMesh>,
) -> Option<BakedMesh> {
    if beard != BeardStyle::ShortBeard {
        return None;
    }
    let head_bone = skeleton.find_any_bone(&["head", "neck_01"]).unwrap_or(0);

    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for q in &canonical.quads {
        for &vi in q {
            let y = canonical.positions[vi as usize].y;
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let height_span = (max_y - min_y).max(0.1);
    let head_scale = height_span / 1.6659;
    let eye_y = min_y + 0.9275 * height_span;
    let mouth_y = eye_y - 0.0665 * head_scale;
    let chin_y = eye_y - 0.1015 * head_scale;

    let mut body_tris = Vec::with_capacity(canonical.quads.len() * 6);
    for q in &canonical.quads {
        body_tris.extend_from_slice(&[q[0], q[1], q[2]]);
        if q[2] != q[3] {
            body_tris.extend_from_slice(&[q[0], q[2], q[3]]);
        }
    }
    let def_normals = compute_smooth_normals(deformed_positions, &body_tris);

    let pad = 0.012 * head_scale;
    let mut beard_quads: Vec<[u32; 4]> = Vec::new();
    for (&q, &region) in canonical.quads.iter().zip(&canonical.face_regions) {
        if region != BodyRegion::Face && region != BodyRegion::Neck {
            continue;
        }
        let max_sd = q
            .iter()
            .map(|&vi| {
                eval_beard_sdf(
                    canonical.positions[vi as usize],
                    mouth_y,
                    chin_y,
                    head_scale,
                )
            })
            .fold(f32::NEG_INFINITY, f32::max);
        if max_sd > -pad {
            beard_quads.push(q);
        }
    }
    if beard_quads.is_empty() {
        return None;
    }

    let mut edge_counts: HashMap<(u32, u32), u32> = HashMap::new();
    for &q in &beard_quads {
        let corners: &[u32] = if q[2] == q[3] { &q[0..3] } else { &q[0..4] };
        for k in 0..corners.len() {
            let a = corners[k];
            let b = corners[(k + 1) % corners.len()];
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut is_boundary = vec![false; deformed_positions.len()];
    for (&(a, b), &cnt) in &edge_counts {
        if cnt == 1 {
            is_boundary[a as usize] = true;
            is_boundary[b as usize] = true;
        }
    }

    let mut remap = vec![None::<u32>; deformed_positions.len()];
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();
    let seed_phase = ((seed & 0xFFFF) as f32) * 0.019;

    let mut get_v = |vi: u32| -> u32 {
        if let Some(existing) = remap[vi as usize] {
            return existing;
        }
        let p = deformed_positions[vi as usize];
        let c = canonical.positions[vi as usize];
        let n = def_normals[vi as usize];
        let sd = eval_beard_sdf(c, mouth_y, chin_y, head_scale);
        let is_mustache = c.y > mouth_y + 0.003 * head_scale && c.x.abs() < 0.028 * head_scale;
        let bt = if is_boundary[vi as usize] {
            0.0
        } else if is_mustache {
            ((sd + 0.002 * head_scale) / (0.007 * head_scale)).clamp(0.0, 1.0)
        } else {
            ((sd + 0.001 * head_scale) / (0.013 * head_scale)).clamp(0.0, 1.0)
        };
        let smooth_t = bt * bt * (3.0 - 2.0 * bt);
        let chin_w = ((mouth_y - 0.012 * head_scale - c.y) / (0.042 * head_scale)).clamp(0.0, 1.0);
        let grain = (c.x * 260.0 + seed_phase).sin() * 0.0003;
        let lift = 0.0006 + (0.0015 + 0.0022 * chin_w + grain) * smooth_t;

        // Wrap the grain around the jaw. Projecting only x stretches
        // the texture into horizontal bands at the side of the face.
        let azimuth = c.x.atan2(c.z - 0.042 * head_scale);
        let u_coord = 2. + azimuth * 1.16;
        let out_i = positions.len() as u32;
        remap[vi as usize] = Some(out_i);
        positions.push(p + n * lift);
        uvs.push(Vec2::new(u_coord, smooth_t));
        joint_indices.push(
            canonical
                .joint_indices
                .get(vi as usize)
                .copied()
                .unwrap_or([head_bone, 0, 0, 0]),
        );
        joint_weights.push(
            canonical
                .joint_weights
                .get(vi as usize)
                .copied()
                .unwrap_or([1.0, 0.0, 0.0, 0.0]),
        );
        out_i
    };

    for &q in &beard_quads {
        let v0 = get_v(q[0]);
        let v1 = get_v(q[1]);
        let v2 = get_v(q[2]);
        indices.extend_from_slice(&[v0, v1, v2]);
        if q[2] != q[3] {
            let v3 = get_v(q[3]);
            indices.extend_from_slice(&[v0, v2, v3]);
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let morph_targets = body_mesh
        .map(|body| {
            transfer_nearest_morphs(&positions, body, BEARD_MORPH_NAMES, 0.025 * head_scale)
        })
        .unwrap_or_default();

    Some(BakedMesh {
        name: "human_beard".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets,
        material: MaterialBinding::new(
            "hair:beard",
            PbrFallback {
                base_color: [
                    appearance.hair_color[0],
                    appearance.hair_color[1],
                    appearance.hair_color[2],
                    1.0,
                ],
                metallic: 0.0,
                roughness: 0.78,
                ior: 1.55,
                clearcoat: 0.0,
                clearcoat_roughness: 0.5,
            },
        ),
        colors: Vec::new(),
    })
}

/// Build layered directional 3D beard & mustache hair-card tufts and transfer
/// jaw/mouth facial morph targets from `body_mesh`.
#[allow(clippy::too_many_lines, clippy::similar_names)]
#[must_use]
pub fn build_beard_cards_mesh_with_morphs(
    beard: BeardStyle,
    canonical: &CanonicalMesh,
    deformed_positions: &[Vec3],
    skeleton: &FittedSkeleton,
    appearance: &AppearanceSpec,
    seed: u64,
    body_mesh: Option<&BakedMesh>,
) -> Option<BakedMesh> {
    const SEGMENTS: usize = 3;
    const TUFT_VERTICES: usize = (SEGMENTS + 1) * 3;
    if beard != BeardStyle::ShortBeard {
        return None;
    }
    let head_bone = skeleton.find_any_bone(&["head", "neck_01"]).unwrap_or(0);

    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for q in &canonical.quads {
        for &vi in q {
            let y = canonical.positions[vi as usize].y;
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let height_span = (max_y - min_y).max(0.1);
    let head_scale = height_span / 1.6659;
    let eye_y = min_y + 0.9275 * height_span;
    let mouth_y = eye_y - 0.0665 * head_scale;
    let chin_y = eye_y - 0.1015 * head_scale;

    let mut body_tris = Vec::with_capacity(canonical.quads.len() * 6);
    for q in &canonical.quads {
        body_tris.extend_from_slice(&[q[0], q[1], q[2]]);
        if q[2] != q[3] {
            body_tris.extend_from_slice(&[q[0], q[2], q[3]]);
        }
    }
    let def_normals = compute_smooth_normals(deformed_positions, &body_tris);

    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    // Sample speech at the four vertices of the skin patch under a
    // tuft. The tip can be nearest the opposite lip during speech.
    let mut patches = Vec::new();
    let mut roots = Vec::new();
    let mut face_normals = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();
    let seed32 = (seed as u32).wrapping_mul(1_664_525).wrapping_add(7_717);

    for (qi, (&q, &region)) in canonical
        .quads
        .iter()
        .zip(&canonical.face_regions)
        .enumerate()
    {
        if region != BodyRegion::Face && region != BodyRegion::Neck {
            continue;
        }
        let c_mid = (canonical.positions[q[0] as usize]
            + canonical.positions[q[1] as usize]
            + canonical.positions[q[2] as usize]
            + canonical.positions[q[3] as usize])
            * 0.25;
        let sd = eval_beard_sdf(c_mid, mouth_y, chin_y, head_scale);
        if sd < -0.002 * head_scale {
            continue;
        }
        let p0 = deformed_positions[q[0] as usize];
        let p1 = deformed_positions[q[1] as usize];
        let p2 = deformed_positions[q[2] as usize];
        let p3 = deformed_positions[q[3] as usize];
        let n_mid = (def_normals[q[0] as usize]
            + def_normals[q[1] as usize]
            + def_normals[q[2] as usize]
            + def_normals[q[3] as usize])
            .normalize_or(Vec3::Z);

        // Keep upper cheek & sideburn-back border 100% smooth & speck-free (owned by 2048px
        // stubble + feathered `human_beard`), layering 3D whisker cards cleanly across the
        // lush chin, jawline silhouette, and mustache!
        let is_mustache =
            c_mid.y > mouth_y + 0.003 * head_scale && c_mid.x.abs() < 0.028 * head_scale;
        let q_core_t = if is_mustache {
            ((sd + 0.002 * head_scale) / (0.007 * head_scale)).clamp(0.0, 1.0)
        } else {
            ((sd - 0.001 * head_scale) / (0.014 * head_scale)).clamp(0.0, 1.0)
        };
        if q_core_t <= 0.12 && !is_mustache {
            continue;
        }
        if is_mustache && q_core_t <= 0.14 {
            continue;
        }
        let c0 = canonical.positions[q[0] as usize];
        let c1 = canonical.positions[q[1] as usize];
        let c2 = canonical.positions[q[2] as usize];
        let c3 = canonical.positions[q[3] as usize];
        let chin_w =
            ((mouth_y - 0.012 * head_scale - c_mid.y) / (0.038 * head_scale)).clamp(0.0, 1.0);
        let count_here = if is_mustache || chin_w > 0.30 {
            4usize
        } else if q_core_t > 0.55 {
            3usize
        } else {
            2usize
        };

        for sub in 0..count_here {
            let h1 = hash_u32(seed32 ^ (qi as u32 * 53 + sub as u32 * 97 + 13));
            let h2 = hash_u32(seed32 ^ (qi as u32 * 107 + sub as u32 * 193 + 41));
            let h3 = hash_u32(seed32 ^ (qi as u32 * 179 + sub as u32 * 251 + 79));
            let bu = 0.06 + 0.88 * h1;
            let bv = 0.06 + 0.88 * h2;
            // Evaluate exact per-card SDF at the card's true root (eliminates quad-level cheek spots!)
            let canon_pt = (c0.lerp(c1, bu)).lerp(c3.lerp(c2, bu), bv);
            let sd_pt = eval_beard_sdf(canon_pt, mouth_y, chin_y, head_scale);
            let core_t = if is_mustache {
                ((sd_pt + 0.002 * head_scale) / (0.007 * head_scale)).clamp(0.0, 1.0)
            } else {
                ((sd_pt - 0.001 * head_scale) / (0.015 * head_scale)).clamp(0.0, 1.0)
            };
            // A quad may cross the mouth. Reject individual roots
            // inside the opening and feather the edge of the moustache.
            if core_t
                < (if is_mustache {
                    0.13 + 0.16 * h3
                } else {
                    0.13 + 0.23 * h3
                })
            {
                continue;
            }
            if body_mesh.is_some() {
                patches.extend([p0, p1, p2, p3]);
                roots.push((bu, bv));
            }
            let base_lift = (0.0004 + 0.0012 * core_t + 0.0009 * chin_w) * head_scale;
            let root = (p0.lerp(p1, bu)).lerp(p3.lerp(p2, bu), bv) + n_mid * base_lift;

            let raw_flow = if is_mustache {
                Vec3::new(canon_pt.x.signum() * (0.67 + 0.30 * h3), -0.66, 0.08)
            } else {
                let side_drag = c_mid.x.signum() * (0.14 + 0.08 * (1.0 - chin_w));
                let back_drag =
                    -0.18 * (c_mid.x.abs() / (0.065 * head_scale)).min(1.0) + 0.14 * chin_w;
                Vec3::new(side_drag + (h3 - 0.5) * 0.14, -1.0, back_drag)
            };
            let tang_flow = (raw_flow - n_mid * raw_flow.dot(n_mid)).normalize_or(-Vec3::Y);
            let loft = 0.08 + 0.14 * core_t + 0.10 * chin_w;
            let growth_dir = (tang_flow + n_mid * loft).normalize_or(-Vec3::Y);
            let side = n_mid.cross(growth_dir).normalize_or(Vec3::X);

            let tuft_len = if is_mustache {
                (0.0030 + 0.0025 * core_t + 0.0021 * h2) * head_scale
            } else {
                (0.0028 + 0.0055 * core_t + 0.0028 * chin_w) * (0.71 + 0.52 * h3) * head_scale
            };
            let tuft_w = (0.0012 + 0.0020 * core_t) * (0.86 + 0.28 * h1) * head_scale;
            let atlas_col = if is_mustache {
                3u32
            } else if core_t < 0.56 {
                0u32
            } else if core_t < 0.76 {
                1u32
            } else {
                2u32
            };
            // A whisker tuft is a few millimetres wide. A whole atlas column on it
            // shrinks a hundred strands into a solid blob, so each tuft takes a
            // narrow slice of its column, a dozen strands or so.
            let u_span = 0.055_f32;
            let u_min = (atlas_col as f32) * 0.25 + 0.03 + (0.19 - u_span) * h2;

            let q_ji = canonical
                .joint_indices
                .get(q[0] as usize)
                .copied()
                .unwrap_or([head_bone, 0, 0, 0]);
            let q_jw = canonical
                .joint_weights
                .get(q[0] as usize)
                .copied()
                .unwrap_or([1.0, 0.0, 0.0, 0.0]);
            let base_v = positions.len() as u32;
            let segs = SEGMENTS;
            for is in 0..=segs {
                let v = (is as f32) / (segs as f32);
                let curl_down = Vec3::new(0.0, -0.20 * v * v * tuft_len, 0.0);
                let out_arch = n_mid * ((v * PI).sin() * 0.0012 * core_t * head_scale);
                let center = root + growth_dir * (v * tuft_len) + curl_down + out_arch;
                // Smoothly taper width at BOTH root & tip so zero flat rectangular card tops ever appear!
                let w_here = tuft_w * (0.45 + 0.65 * (v * PI).sin().max(0.0)) * (1.0 - 0.55 * v);

                for ix in 0..3usize {
                    let u_local = (ix as f32) * 0.5;
                    let off = (u_local - 0.5) * w_here;
                    let b = if ix == 1 { w_here * 0.06 } else { 0.0 };
                    positions.push(center + side * off + n_mid * b);
                    uvs.push(Vec2::new(u_min + u_local * u_span, v));
                    face_normals.push(n_mid);
                    joint_indices.push(q_ji);
                    joint_weights.push(q_jw);
                }
            }
            for is in 0..segs {
                let r0 = base_v + (is as u32) * 3;
                let r1 = r0 + 3;
                indices.extend_from_slice(&[
                    r0,
                    r1,
                    r1 + 1,
                    r0,
                    r1 + 1,
                    r0 + 1,
                    r0 + 1,
                    r1 + 1,
                    r1 + 2,
                    r0 + 1,
                    r1 + 2,
                    r0 + 2,
                ]);
            }
        }
    }

    if positions.is_empty() {
        return None;
    }
    let local_normals = compute_smooth_normals(&positions, &indices);
    // Normal Transfer (78% smooth deformed jaw/chin normal + 22% local tuft normal):
    // eliminates pebbled caviar specular dots and makes beard shade like real cohesive hair!
    let normals: Vec<Vec3> = local_normals
        .iter()
        .zip(&face_normals)
        .map(|(&ln, &fn_s)| (fn_s * 0.78 + ln * 0.22).normalize_or(fn_s))
        .collect();
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let morph_targets = body_mesh
        .map(|body| {
            let mut targets =
                transfer_nearest_morphs(&patches, body, BEARD_MORPH_NAMES, 0.030 * head_scale);
            for shape in &mut targets {
                let mut motion = Vec::with_capacity(positions.len());
                for (&[a, b, c, d], &(u, v)) in
                    shape.position_deltas.as_chunks::<4>().0.iter().zip(&roots)
                {
                    let delta = a.lerp(b, u).lerp(d.lerp(c, u), v);
                    motion.extend([delta; TUFT_VERTICES]);
                }
                shape.position_deltas = motion;
                shape.normal_deltas.resize(positions.len(), Vec3::ZERO);
            }
            targets
        })
        .unwrap_or_default();

    Some(BakedMesh {
        name: "human_beard_cards".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets,
        material: MaterialBinding::new(
            "hair:beard_cards",
            PbrFallback {
                base_color: [
                    appearance.hair_color[0],
                    appearance.hair_color[1],
                    appearance.hair_color[2],
                    1.0,
                ],
                metallic: 0.0,
                roughness: 0.64,
                ior: 1.55,
                clearcoat: 0.0,
                clearcoat_roughness: 0.45,
            },
        ),
        colors: Vec::new(),
    })
}

/// Build a recessed, smoothly welded base scalp root-shadow shell tucked cleanly
/// behind the anatomical hairline so layered hair cards own the entire forehead & temples.
#[allow(clippy::too_many_lines)]
pub fn build_procedural_hair_mesh(
    style: HairStyle,
    clip_mode: HairClipMode,
    canonical: &CanonicalMesh,
    deformed_positions: &[Vec3],
    skeleton: &FittedSkeleton,
    appearance: &AppearanceSpec,
    seed: u64,
) -> Option<BakedMesh> {
    if style == HairStyle::Bald || clip_mode == HairClipMode::Hidden {
        return None;
    }
    let head_bone = skeleton.find_any_bone(&["head", "neck_01"]).unwrap_or(0);
    let hull = BodyCollisionHull::from_mesh(canonical, deformed_positions, skeleton)?;

    let mut scalp_quads: Vec<[u32; 4]> = Vec::new();
    let mut scalp_center = Vec3::ZERO;
    let mut crown_y = f32::NEG_INFINITY;
    for (&q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
        if r != BodyRegion::Scalp {
            continue;
        }
        let c = (deformed_positions[q[0] as usize]
            + deformed_positions[q[1] as usize]
            + deformed_positions[q[2] as usize]
            + deformed_positions[q[3] as usize])
            * 0.25;
        let rel = c - hull.skull_center;
        let dist = rel.length().max(1e-4);
        let phi = (rel.y / dist).clamp(-1.0, 1.0).acos();
        let az = rel.x.atan2(rel.z);
        // Smoothly recess base scalp under-cap ~2cm INSIDE the anatomical hairline everywhere
        // around the forehead, temples, and ears (ZERO blocky dark corners poking through cards!).
        let margin = if az.abs() < 1.55 { 0.20 } else { 0.10 };
        if phi > hull.hairline_phi(az, false) - margin {
            continue;
        }
        scalp_center += c;
        crown_y = crown_y.max(c.y);
        scalp_quads.push(q);
    }
    if scalp_quads.is_empty() {
        return None;
    }
    scalp_center /= scalp_quads.len() as f32;

    let mut edge_counts: HashMap<(u32, u32), u32> = HashMap::new();
    for &q in &scalp_quads {
        let corners: &[u32] = if q[2] == q[3] { &q[0..3] } else { &q[0..4] };
        for k in 0..corners.len() {
            let a = corners[k];
            let b = corners[(k + 1) % corners.len()];
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut boundary_pts = Vec::new();
    let mut is_boundary = vec![false; deformed_positions.len()];
    for (&(a, b), &cnt) in &edge_counts {
        if cnt == 1 {
            is_boundary[a as usize] = true;
            is_boundary[b as usize] = true;
        }
    }
    for (vi, &flag) in is_boundary.iter().enumerate() {
        if flag {
            boundary_pts.push(deformed_positions[vi]);
        }
    }

    let (top_lift, side_lift, back_drop, ridge_amp) = match style {
        HairStyle::ShortCrop => (0.0030_f32, 0.0018_f32, 0.002_f32, 0.0006_f32),
        HairStyle::SweptMedium => (0.0038, 0.0022, 0.008, 0.0008),
        HairStyle::SidePartBob => (0.004, 0.0028, 0.010, 0.0007),
        HairStyle::HighPonytail | HairStyle::LowBun => (0.003, 0.0017, 0.003, 0.0004),
        HairStyle::LongWaves | HairStyle::CenterPart => (0.0042, 0.0025, 0.014, 0.0008),
        HairStyle::Bald => return None,
    };
    let clip_scale = match clip_mode {
        HairClipMode::Full | HairClipMode::UnderBrim => 1.0,
        HairClipMode::CrownCompressed => 0.45,
        HairClipMode::TuckedUnderHood => 0.25,
        HairClipMode::Hidden => return None,
    };

    let mut remap = vec![None::<u32>; deformed_positions.len()];
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();
    let seed_phase = ((seed & 0xFFFF) as f32) * 0.013;

    let mut get_v = |vi: u32| -> u32 {
        if let Some(existing) = remap[vi as usize] {
            return existing;
        }
        let p = deformed_positions[vi as usize];
        let rel = p - scalp_center;
        let radial = rel.normalize_or(Vec3::Y);

        let mut min_b_dist = 0.05_f32;
        if is_boundary[vi as usize] {
            min_b_dist = 0.0;
        } else {
            for &bp in &boundary_pts {
                min_b_dist = min_b_dist.min(p.distance(bp));
            }
        }
        let border_t = (min_b_dist / 0.032).clamp(0.0, 1.0);
        let smooth_t = border_t * border_t * (3.0 - 2.0 * border_t);

        let az = (-radial.x).atan2(-radial.z);
        let u_coord = (az / TAU).rem_euclid(1.0);
        let v_coord = ((crown_y - p.y) / 0.19).clamp(0.0, 1.0);
        let ridge = (az * 16.0 + v_coord * 4.0 + seed_phase).sin() * 0.6
            + (az * 31.0 - v_coord * 6.0).cos() * 0.4;

        let top_w = radial.y.clamp(0.0, 1.0);
        let back_w = (-radial.z).clamp(0.0, 1.0);
        let lift = (0.0005
            + (side_lift + (top_lift - side_lift) * top_w + ridge * ridge_amp) * smooth_t)
            * clip_scale;

        let drape_down = if back_drop > 0.01 && v_coord > 0.55 {
            let dt = ((v_coord - 0.55) / 0.45).clamp(0.0, 1.0);
            Vec3::new(
                radial.x * back_drop * 0.10 * dt,
                -back_drop * dt * dt * (0.45 + 0.55 * back_w),
                -back_drop * 0.16 * dt * back_w,
            ) * clip_scale
        } else {
            Vec3::ZERO
        };

        let out_idx = positions.len() as u32;
        remap[vi as usize] = Some(out_idx);
        positions.push(p + radial * lift + drape_down);
        uvs.push(Vec2::new(u_coord, v_coord));
        joint_indices.push(
            canonical
                .joint_indices
                .get(vi as usize)
                .copied()
                .unwrap_or([head_bone, 0, 0, 0]),
        );
        joint_weights.push(
            canonical
                .joint_weights
                .get(vi as usize)
                .copied()
                .unwrap_or([1.0, 0.0, 0.0, 0.0]),
        );
        out_idx
    };

    for &q in &scalp_quads {
        let v0 = get_v(q[0]);
        let v1 = get_v(q[1]);
        let v2 = get_v(q[2]);
        indices.extend_from_slice(&[v0, v1, v2]);
        if q[2] != q[3] {
            let v3 = get_v(q[3]);
            indices.extend_from_slice(&[v0, v2, v3]);
        }
    }

    if positions.is_empty() {
        return None;
    }

    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); positions.len()];
    let mut border_adj: Vec<Vec<u32>> = vec![Vec::new(); positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        for k in 0..3 {
            let a = tri[k];
            let b = tri[(k + 1) % 3];
            adj[a as usize].push(b);
            adj[b as usize].push(a);
        }
    }
    let mut is_mesh_border = vec![false; positions.len()];
    for (&(oa, ob), &cnt) in &edge_counts {
        if cnt == 1
            && let (Some(na), Some(nb)) = (remap[oa as usize], remap[ob as usize])
        {
            is_mesh_border[na as usize] = true;
            is_mesh_border[nb as usize] = true;
            border_adj[na as usize].push(nb);
            border_adj[nb as usize].push(na);
        }
    }
    let mut scratch = positions.clone();
    for _ in 0..2 {
        for (i, nbrs) in adj.iter().enumerate() {
            if is_mesh_border[i] {
                let bn = &border_adj[i];
                if bn.len() == 2 {
                    let avg = (positions[bn[0] as usize] + positions[bn[1] as usize]) * 0.5;
                    scratch[i] = positions[i].lerp(avg, 0.28);
                } else {
                    scratch[i] = positions[i];
                }
                continue;
            }
            if nbrs.is_empty() {
                scratch[i] = positions[i];
                continue;
            }
            let sum: Vec3 = nbrs.iter().map(|&n| positions[n as usize]).sum();
            scratch[i] = positions[i].lerp(sum / (nbrs.len() as f32), 0.35);
        }
        positions.copy_from_slice(&scratch);
    }
    // Ensure Laplacian smoothing never shrinks the base scalp shell back inside the skull!
    for (i, p) in positions.iter_mut().enumerate() {
        let clearance = if is_mesh_border[i] { 0.0014 } else { 0.0028 };
        *p = hull.project_outside(*p, clearance * clip_scale).0;
    }

    tuck_under_brim(
        clip_mode,
        canonical,
        deformed_positions,
        Some(&hull),
        &mut positions,
        None,
    );
    let mut normals = compute_smooth_normals(&positions, &indices);

    let mut seam_dup: HashMap<u32, u32> = HashMap::new();
    for tri in indices.as_chunks_mut::<3>().0 {
        let u0 = uvs[tri[0] as usize].x;
        let u1 = uvs[tri[1] as usize].x;
        let u2 = uvs[tri[2] as usize].x;
        let u_min = u0.min(u1).min(u2);
        let u_max = u0.max(u1).max(u2);
        if u_max - u_min > 0.5 {
            for idx in tri.iter_mut() {
                if uvs[*idx as usize].x < 0.5 {
                    let orig = *idx;
                    let dup = *seam_dup.entry(orig).or_insert_with(|| {
                        let new_i = positions.len() as u32;
                        positions.push(positions[orig as usize]);
                        normals.push(normals[orig as usize]);
                        let uv = uvs[orig as usize];
                        uvs.push(Vec2::new(uv.x + 1.0, uv.y));
                        joint_indices.push(joint_indices[orig as usize]);
                        joint_weights.push(joint_weights[orig as usize]);
                        new_i
                    });
                    *idx = dup;
                }
            }
        }
    }
    for uv in &mut uvs {
        uv.x *= 2.0;
    }

    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);

    Some(BakedMesh {
        name: "human_hair".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_targets: Vec::new(),
        material: MaterialBinding::new(
            "hair:cards",
            PbrFallback {
                base_color: [
                    appearance.hair_color[0],
                    appearance.hair_color[1],
                    appearance.hair_color[2],
                    1.0,
                ],
                metallic: 0.0,
                roughness: 0.62,
                ior: 1.55,
                clearcoat: 0.0,
                clearcoat_roughness: 0.4,
            },
        ),
        colors: Vec::new(),
    })
}

const BEARD_MORPH_NAMES: &[&str] = &[
    "jawOpen",
    "jawForward",
    "jawLeft",
    "jawRight",
    "mouthClose",
    "mouthFunnel",
    "mouthPucker",
    "mouthLeft",
    "mouthRight",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthLowerDownLeft",
    "mouthLowerDownRight",
    "mouthUpperUpLeft",
    "mouthUpperUpRight",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthShrugLower",
    "mouthShrugUpper",
];

/// Blend shoulder-length hair cards smoothly from `head` into `neck`, `chest`/`spine_03`,
/// and `clavicle_l`/`clavicle_r` below the jawline so long hair drapes naturally when
/// turning or pitching the head instead of spearing rigidly into the torso.
fn skin_hair_cards(
    positions: &[Vec3],
    hull: &BodyCollisionHull,
    skeleton: &FittedSkeleton,
    head_bone: u16,
) -> (Vec<[u16; 4]>, Vec<[f32; 4]>) {
    let neck_bone = skeleton
        .find_role(&BoneRole::Neck(0))
        .or_else(|| skeleton.find_any_bone(&["neck_01", "neck"]))
        .unwrap_or(head_bone);
    let chest_bone = skeleton
        .find_role(&BoneRole::Spine(2))
        .or_else(|| skeleton.find_any_bone(&["spine_03", "spine_02", "chest"]))
        .unwrap_or(neck_bone);
    let clav_l = skeleton
        .find_role(&BoneRole::ClavicleLeft)
        .or_else(|| skeleton.find_any_bone(&["clavicle_l"]))
        .unwrap_or(chest_bone);
    let clav_r = skeleton
        .find_role(&BoneRole::ClavicleRight)
        .or_else(|| skeleton.find_any_bone(&["clavicle_r"]))
        .unwrap_or(chest_bone);

    let jaw_y = hull.body_y_max;
    let shoulder_y = f32::midpoint(hull.body_y_min, hull.body_y_max);
    let span = (jaw_y - shoulder_y).max(0.06);

    let mut ji = Vec::with_capacity(positions.len());
    let mut jw = Vec::with_capacity(positions.len());
    for &p in positions {
        if p.y >= jaw_y || (neck_bone == head_bone && chest_bone == head_bone) {
            ji.push([head_bone, 0, 0, 0]);
            jw.push([1.0, 0.0, 0.0, 0.0]);
            continue;
        }
        let drop = ((jaw_y - p.y) / span).clamp(0.0, 1.0);
        let smooth = drop * drop * (3.0 - 2.0 * drop);
        let w_torso = (smooth * 0.72).clamp(0.0, 0.72);
        let w_neck = ((1.0 - (drop - 0.35).abs() * 2.0).clamp(0.0, 1.0) * 0.35).min(1.0 - w_torso);
        let w_head = (1.0 - w_torso - w_neck).max(0.0);
        let lateral = ((p.x.abs() - 0.055) / 0.075).clamp(0.0, 1.0);
        let clav_bone = if p.x >= 0.0 { clav_l } else { clav_r };
        let w_clav = w_torso * lateral * 0.65;
        let w_chest = w_torso - w_clav;

        let weights = normalize_weights([w_head, w_neck, w_chest, w_clav]);
        ji.push([head_bone, neck_bone, chest_bone, clav_bone]);
        jw.push(weights);
    }
    (ji, jw)
}

fn tuck_under_brim(
    mode: HairClipMode,
    canonical: &CanonicalMesh,
    deformed: &[Vec3],
    hull: Option<&BodyCollisionHull>,
    positions: &mut [Vec3],
    mut normals: Option<&mut [Vec3]>,
) {
    if mode == HairClipMode::UnderBrim
        && let Some(opening) = ashlar_people::HatOpening::measure(canonical, deformed)
    {
        for (i, p) in positions.iter_mut().enumerate() {
            let tucked = opening.tuck(*p);
            if tucked.distance_squared(*p) > 1e-10 {
                // Ensure tucking never pushes hair vertices inside the skull surface,
                // then re-clamp inside the hat opening so nothing pokes through the crown.
                let final_p = if let Some(h) = hull {
                    let (pushed, push_n) = h.project_outside(tucked, 0.0012);
                    if let Some(ns) = normals.as_deref_mut()
                        && let Some(slot) = ns.get_mut(i)
                    {
                        *slot = push_n;
                    }
                    opening.tuck(pushed)
                } else {
                    tucked
                };
                *p = final_p;
            }
        }
    }
}

#[cfg(test)]
mod groom_tests {
    use super::eval_beard_sdf;
    use glam::vec3;

    #[test]
    fn beard_follows_the_jaw_up_to_the_temple_and_clears_the_lips_and_throat() {
        for scale in [0.8, 1., 1.2] {
            for sign in [-1.0_f32, 1.] {
                let margin = |x, y, z| {
                    eval_beard_sdf(
                        vec3(sign * x, y, z) * scale * 0.001,
                        0.,
                        -0.035 * scale,
                        scale,
                    )
                };
                assert!(margin(0., 0., 150.) < 0.);
                assert!(margin(0., 10., 150.) > 0.);
                assert!(margin(23., -28., 130.) > 0.);
                assert!(margin(42., -29., 56.) < 0.);
                assert!(margin(70., 50., 70.) > 0.);
                assert!(margin(63., 42., 118.) < 0.);
            }
        }
    }
}
