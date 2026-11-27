//! Ashlar-compatible procedural PBR material synthesizer for clothing, leather,
//! armour, and props.
//!
//! Resolves any [`MaterialBinding`] (content key + typed [`MaterialParam`]
//! overrides such as `"dye"`, `"trim"`, `"wear"`, `"scale"`, `"seed"`) into a
//! glTF/Bevy-ready [`PbrTextureSet`] (`albedo` sRGB, tangent-space `normal`,
//! and linear `orm` with `R = AO, G = Roughness, B = Metallic`).
//!
//! Downstream games and `ashlar-surface` material libraries can register custom
//! procedural generators via [`MaterialSynthCatalog::register`] without
//! modifying core equipment or rendering code.

use std::collections::HashMap;
use std::f32::consts::TAU;

use ashlar_people::{MaterialBinding, MaterialParam};
use glam::{FloatExt, Vec2, Vec3};

use crate::sss_lut::RgbaImage;

/// Complete glTF 2.0 / Bevy 0.20 PBR texture triplet synthesized from a [`MaterialBinding`].
#[derive(Clone, Debug)]
pub struct PbrTextureSet {
    /// sRGB RGBA8 base colour map.
    pub albedo: RgbaImage,
    /// Linear tangent-space RGBA8 normal map.
    pub normal: RgbaImage,
    /// Linear RGBA8 ORM map (`R = AO`, `G = Roughness`, `B = Metallic`, `A = 255`).
    pub orm: RgbaImage,
    /// Suggested UV tiling scale `(u, v)` for tileable materials (`(1.0, 1.0)` for trim-banded).
    pub uv_scale: [f32; 2],
    /// Cloth sheen intensity in `[0, 1]` (non-zero for woven/velvet fabrics).
    pub sheen: f32,
}

/// Function pointer for a custom procedural material generator in [`MaterialSynthCatalog`].
pub type MaterialGeneratorFn = fn(&MaterialBinding, u32) -> PbrTextureSet;

/// Extensible Ashlar-style registry mapping material keys (e.g. `"cloth:gambeson"`,
/// `"metal:forged_steel"`, `"leather:brigandine"`) to procedural PBR synthesizers.
pub struct MaterialSynthCatalog {
    generators: HashMap<String, MaterialGeneratorFn>,
}

impl Default for MaterialSynthCatalog {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl MaterialSynthCatalog {
    /// Create a catalog pre-populated with all built-in cloth, leather, armour,
    /// and wood material synthesizers.
    pub fn with_builtins() -> Self {
        let mut cat = Self {
            generators: HashMap::new(),
        };
        cat.register("cloth:linen", synth_linen);
        cat.register("cloth:linen_tunic", synth_linen);
        cat.register("cloth:calico", synth_linen);
        cat.register("cloth:satin", synth_satin);
        cat.register("cloth:wool", synth_wool);
        cat.register("cloth:wool_trousers", synth_wool);
        cat.register("cloth:gambeson", synth_gambeson);
        cat.register("cloth:doublet", synth_doublet);
        cat.register("cloth:velvet", synth_velvet_cloak);
        cat.register("cloth:tabard", synth_velvet_cloak);
        cat.register("cloth:cloak", synth_velvet_cloak);
        cat.register("cloth:silk", synth_satin);
        cat.register("cloth:ripstop", synth_ripstop);
        cat.register("cloth:webbing", synth_ripstop);
        cat.register("cloth:coated", synth_coated);
        cat.register("polymer:rubber", synth_rubber);
        cat.register("polymer:boots", synth_rubber);
        cat.register("polymer:gloves", synth_rubber);
        cat.register("leather:cured", synth_leather);
        cat.register("leather:belt", synth_leather);
        cat.register("leather:boots", synth_leather);
        cat.register("leather:brigandine", synth_brigandine);
        cat.register("metal:forged_steel", synth_metal);
        cat.register("metal:dark_iron", synth_metal);
        cat.register("metal:gilded_bronze", synth_metal);
        cat.register("metal:blade_steel", synth_metal);
        cat.register("wood:oak_painted_shield", synth_wood);
        cat.register("wood:oak", synth_wood);
        cat
    }

    /// Register or override a procedural generator for `material_key`.
    pub fn register(&mut self, material_key: impl Into<String>, generator: MaterialGeneratorFn) {
        self.generators.insert(material_key.into(), generator);
    }

    /// Synthesize a [`PbrTextureSet`] for `binding` at `size × size` resolution.
    pub fn synthesize(&self, binding: &MaterialBinding, size: u32) -> PbrTextureSet {
        if let Some(gen_fn) = self.generators.get(binding.material.as_str()) {
            return gen_fn(binding, size);
        }
        // Prefix-based fallback so downstream keys like `"cloth:my_banner"` or
        // `"metal:mithril"` automatically inherit the right physical surface class.
        if binding.material.starts_with("cloth:") {
            if binding.material.contains("gambeson") || binding.material.contains("quilted") {
                return synth_gambeson(binding, size);
            }
            if binding.material.contains("velvet")
                || binding.material.contains("cloak")
                || binding.material.contains("silk")
                || binding.material.contains("mantle")
            {
                return synth_velvet_cloak(binding, size);
            }
            if binding.material.contains("wool") || binding.material.contains("trousers") {
                return synth_wool(binding, size);
            }
            return synth_linen(binding, size);
        }
        if binding.material.starts_with("leather:") {
            if binding.material.contains("brigandine") || binding.material.contains("studded") {
                return synth_brigandine(binding, size);
            }
            return synth_leather(binding, size);
        }
        if binding.material.starts_with("metal:") || binding.material.starts_with("steel:") {
            return synth_metal(binding, size);
        }
        if binding.material.starts_with("wood:") {
            return synth_wood(binding, size);
        }
        if binding.material.starts_with("polymer:") {
            return synth_rubber(binding, size);
        }
        synth_linen(binding, size)
    }
}

/// Convenience helper synthesizing a [`PbrTextureSet`] using the default built-in catalog.
pub fn synthesize_material(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    MaterialSynthCatalog::with_builtins().synthesize(binding, size)
}

fn param_color(binding: &MaterialBinding, key: &str, default: Vec3) -> Vec3 {
    match binding.params.get(key) {
        Some(MaterialParam::Color(c)) => Vec3::from_array(*c).clamp(Vec3::splat(0.005), Vec3::ONE),
        _ => default,
    }
}

fn param_float(binding: &MaterialBinding, key: &str, default: f32) -> f32 {
    match binding.params.get(key) {
        Some(MaterialParam::Float(v)) => *v,
        _ => default,
    }
}

fn base_dye(binding: &MaterialBinding) -> Vec3 {
    let fb = binding.fallback.base_color;
    param_color(binding, "dye", Vec3::new(fb[0], fb[1], fb[2]))
}

fn has_trim(binding: &MaterialBinding) -> Option<Vec3> {
    match binding.params.get("trim") {
        Some(MaterialParam::Color(c)) => Some(Vec3::from_array(*c)),
        _ => None,
    }
}

// A staggered repeat of five-petal flowers and paired leaves. The ink follows the weave.
fn calico_ink(u: f32, v: f32) -> (f32, f32) {
    let row = (v * 10.).floor();
    let column = u * 10. + 0.5 * row;
    let cell_id = (column.floor() - 0.5 * row).floor().rem_euclid(10.) + row.rem_euclid(10.) * 10.;
    let phase = cell_id * 2.39996;
    let offset = Vec2::new(0.13 * (phase * 2.).sin(), 0.12 * phase.cos());
    let cell = Vec2::new(column.fract() - 0.5, (v * 10.).fract() - 0.5) - offset;
    let (sine, cosine) = phase.sin_cos();
    let motif = Vec2::new(
        cosine * cell.x - sine * cell.y,
        sine * cell.x + cosine * cell.y,
    ) * (0.95 + 0.2 * sine);
    let bloom = motif - Vec2::new(-0.07, -0.07);
    let theta = bloom.y.atan2(bloom.x);
    let flower = (0.105 + 0.064 * (5. * theta).cos() - bloom.length())
        .mul_add(45., 0.5)
        .clamp(0., 1.);
    let leaf = |x: f32, y: f32, tilt: f32| {
        let delta = motif - Vec2::new(x, y);
        let radius = Vec2::new((delta.x + tilt * delta.y) / 0.056, delta.y / 0.106).length();
        ((1. - radius) * 5.).clamp(0., 1.)
    };
    (flower, leaf(0.02, 0.14, -0.66).max(leaf(0.13, 0.075, 0.77)))
}

#[allow(clippy::many_single_char_names)]
fn synth_linen(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let trim = has_trim(binding);
    let wear = param_float(binding, "wear", 0.18).clamp(0.0, 1.0);
    // A garment panel spans about a metre, so this is roughly a 4 mm thread: coarse
    // homespun, but cloth and not a waffle.
    let threads = 256.0_f32;
    let printed = binding.material == "cloth:calico";

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let tu = u * threads;
            let tv = v * threads;
            let warp = (tu * TAU).sin() * 0.5 + 0.5;
            let weft = (tv * TAU).sin() * 0.5 + 0.5;
            let over = ((tu.floor() as i32 + tv.floor() as i32) & 1) == 0;
            let weave = if over {
                warp * 0.72 + weft * 0.28
            } else {
                weft * 0.72 + warp * 0.28
            };
            // Subtle organic linen slub + soft dye mottling so cloth never looks flat plastic
            let slub = value_noise_2d(Vec2::new(u * 26.0, v * 52.0)) * 0.18 - 0.09;
            let mottle = fbm_tileable(u, v, 4.0) * 0.16 - 0.08;
            let fold =
                (u * TAU * 3.0 + value_noise_2d(Vec2::new(u * 6.0, v * 4.0)) * 1.4).sin() * 0.045;

            let mut col = dye * (0.86 + 0.24 * weave + slub * 0.7 + mottle + fold);
            if printed {
                let (flower, leaves) = calico_ink(u, v);
                let ink = trim.unwrap_or(Vec3::new(0.88, 0.70, 0.49));
                col = col
                    .lerp(dye * 0.38, 0.82 * leaves)
                    .lerp(ink * (0.82 + 0.18 * weave), flower * 0.94);
            }
            let mut h_val = weave * 0.65 + slub * 0.5 + fold * 1.6;
            let mut rough = (0.86 - 0.06 * weave + wear * 0.06).clamp(0.68, 0.96);
            let mut ao = (0.82 + 0.18 * weave).clamp(0.55, 1.0);
            let mut metal = 0.0_f32;

            // Optional woven border embroidery near bottom hem & neckline
            if let Some(tcol) = trim.filter(|_| !printed) {
                let border =
                    trim_band_mask(u, v, 0.89, 0.96).max(trim_band_mask(u, v, 0.015, 0.055) * 0.85);
                if border > 0.01 {
                    col = col.lerp(tcol * (0.82 + 0.30 * weave), border);
                    h_val += border * 0.35;
                    rough *= 1.0 - border * 0.28;
                    metal = border * 0.22;
                    ao = ao.min(1.0 - border * 0.08);
                }
            }

            // Subtle worn fade on raised slub threads
            col = col.lerp(col * 1.18 + Vec3::splat(0.012), wear * 0.25 * weave);

            let idx = py * w + px;
            height[idx] = h_val;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, ao, rough, metal);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.52);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.42,
    }
}

#[allow(clippy::many_single_char_names)]
/// Satin and silk: a weave too fine to see, a smooth face that catches the light, and a
/// faint unevenness in the dye. Any folds come from the garment, not the texture.
fn synth_satin(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let wear = param_float(binding, "wear", 0.12).clamp(0.0, 1.0);
    let base_rough = binding.fallback.roughness.clamp(0.3, 0.7);

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            // Floats run along the warp, so the thread shows as faint lengthwise streaks.
            let streak = value_noise_2d(Vec2::new(u * 420.0, v * 28.0));
            let slub = value_noise_2d(Vec2::new(u * 90.0 + 3.1, v * 9.0));
            let mottle = fbm_tileable(u, v, 3.0) - 0.5;
            let rumple = fbm_tileable(u + 0.43, v + 0.17, 9.0) - 0.5;

            let col = dye * (0.97 + 0.03 * streak + 0.05 * (slub - 0.5) + 0.12 * mottle);
            let rough =
                (base_rough + 0.08 * (streak - 0.5) + 0.10 * mottle + 0.12 * wear).clamp(0.25, 0.8);

            let idx = py * w + px;
            height[idx] = rumple * 0.45;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, 0.96 + 0.04 * streak, rough, 0.0);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.30);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.55,
    }
}

/// A tight technical weave with a heavier thread laid in a grid every two centimetres, the
/// way a ripstop is woven so a tear stops at the next thread. Webbing is the same yarn
/// woven into a ribbed strap. Matte, with a little sheen.
#[allow(clippy::many_single_char_names)]
fn synth_ripstop(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let wear = param_float(binding, "wear", 0.15).clamp(0.0, 1.0);
    let webbing = binding.material == "cloth:webbing";
    // A garment panel spans about a metre: a grid every 2 cm, and a weave too fine to see
    // but as a grain.
    let grid = 48.0_f32;
    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let grain = value_noise_2d(Vec2::new(u * 300.0, v * 300.0));
            let mottle = fbm_tileable(u, v, 4.0) - 0.5;
            let (ridge, groove) = if webbing {
                // Ribs along the strap.
                let rib = (v * 36.0 * TAU).sin() * 0.5 + 0.5;
                (rib, 1.0 - rib)
            } else {
                let line = |t: f32| (1.0 - ((t * grid).fract() - 0.5).abs() * 2.0).powi(10);
                let ridge = line(u).max(line(v));
                (ridge, 0.0)
            };
            let col = dye
                * (0.93 + 0.10 * ridge + 0.05 * (grain - 0.5) + 0.08 * mottle - 0.06 * groove)
                * (1.0 + wear * 0.08 * grain);
            let rough = (0.74 - 0.06 * ridge + 0.05 * wear).clamp(0.6, 0.85);
            let ao = (0.92 + 0.08 * ridge - 0.10 * groove).clamp(0.7, 1.0);
            let idx = py * w + px;
            height[idx] = ridge * 0.35 + grain * 0.08 - groove * 0.2;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, ao, rough, 0.0);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.40);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.30,
    }
}

/// A woven cloth under a coat of polymer: the weave shows faintly through a smooth face
/// that takes a soft highlight, and the coat dulls where it flexes.
#[allow(clippy::many_single_char_names)]
fn synth_coated(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let wear = param_float(binding, "wear", 0.15).clamp(0.0, 1.0);
    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let weave = ((u * 160.0 * TAU).sin() * (v * 160.0 * TAU).sin()) * 0.5 + 0.5;
            let mottle = fbm_tileable(u, v, 3.0) - 0.5;
            // Where the coat has flexed it is a little duller.
            let flex = (fbm_tileable(u + 0.31, v + 0.67, 7.0) - 0.5).abs();
            let dull = (1.0 - flex / 0.05).clamp(0.0, 1.0) * (0.3 + 0.7 * wear);
            let col = dye * (0.97 + 0.03 * weave + 0.06 * mottle) * (1.0 - 0.05 * dull);
            let rough = (0.44 + 0.06 * weave + 0.18 * dull).clamp(0.35, 0.75);
            let idx = py * w + px;
            height[idx] = weave * 0.06 + mottle * 0.10;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, 0.97, rough, 0.0);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.25);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.12,
    }
}

/// Moulded rubber or a soft polymer, for boots, gloves and seals: a fine stipple left by
/// the mould, matte, scuffed paler with wear, and on a boot a darker tread round the sole.
#[allow(clippy::many_single_char_names)]
fn synth_rubber(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let wear = param_float(binding, "wear", 0.2).clamp(0.0, 1.0);
    let boots = binding.material.contains("boots");
    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let stipple = value_noise_2d(Vec2::new(u * 520.0, v * 520.0));
            let mottle = fbm_tileable(u, v, 5.0) - 0.5;
            let scuff = ((fbm_tileable(u + 0.5, v + 0.2, 9.0) - 0.62) * 4.0).clamp(0.0, 1.0) * wear;
            let tread = if boots && v > 0.86 {
                // Lugs round the sole: ridges a centimetre apart.
                0.5 + 0.5 * (u * 90.0 * TAU).sin()
            } else {
                -1.0
            };
            let sole = f32::from(u8::from(tread >= 0.0));
            let mut col = dye * (0.95 + 0.06 * stipple + 0.08 * mottle);
            col = col.lerp(dye * 1.6 + Vec3::splat(0.03), scuff * 0.4);
            col = col.lerp(dye * 0.55, sole * 0.8);
            let rough = (0.66 + 0.08 * stipple - 0.10 * scuff + 0.12 * sole).clamp(0.5, 0.92);
            let ao = (0.94 + 0.06 * stipple - sole * 0.25 * (1.0 - tread.max(0.0))).clamp(0.5, 1.0);
            let idx = py * w + px;
            height[idx] = stipple * 0.10 + mottle * 0.08 + sole * tread.max(0.0) * 0.6;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, ao, rough, 0.0);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.45);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.02,
    }
}

fn synth_wool(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let wear = param_float(binding, "wear", 0.22).clamp(0.0, 1.0);
    let rib_freq = 148.0_f32;

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            // Fine subtle diagonal herringbone wool twill (matte tailored cloth, never loud stripes)
            let chevron = ((u * 24.0).floor() as i32) & 1;
            let diag = if chevron == 0 { u + v } else { u - v };
            let twill = (diag * rib_freq * TAU).sin() * 0.5 + 0.5;
            let cross = (v * rib_freq * 1.3 * TAU).sin() * 0.5 + 0.5;
            let fuzz = value_noise_2d(Vec2::new(u * 180.0, v * 180.0));
            let mottle = fbm_tileable(u, v, 5.0) * 0.14 - 0.07;
            let weave = twill * 0.45 + cross * 0.25 + fuzz * 0.30;

            let col = dye * (0.88 + 0.17 * weave + mottle + wear * 0.04 * fuzz);
            let ao = (0.86 + 0.14 * twill).clamp(0.65, 1.0);
            let rough = (0.92 - 0.04 * twill).clamp(0.82, 0.98);

            let idx = py * w + px;
            height[idx] = weave * 0.42 + mottle * 0.25;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, ao, rough, 0.0);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.36);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.55,
    }
}

/// Diamond-quilted padded gambeson doublet: pillowed diamond puffs, deep stitched
/// channels with cavity AO, fine linen weave, and contrasting trim/stitching.
#[allow(clippy::many_single_char_names)]
fn synth_gambeson(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let trim = has_trim(binding).unwrap_or_else(|| dye * 1.45 + Vec3::splat(0.04));
    let wear = param_float(binding, "wear", 0.22).clamp(0.0, 1.0);
    let edge_trim = param_float(binding, "edge_trim", 1.0).clamp(0.0, 1.0);
    let diamonds_u = param_float(binding, "quilt_columns", 10.)
        .round()
        .clamp(3., 24.);
    let diamonds_v = param_float(binding, "quilt_rows", 10.)
        .round()
        .clamp(3., 24.);

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);

            // Rotated diamond grid in UV space
            let du = (u * diamonds_u + v * diamonds_v).fract();
            let dv = (u * diamonds_u - v * diamonds_v).rem_euclid(1.0);
            let su = (du * std::f32::consts::PI).sin().max(0.0);
            let sv = (dv * std::f32::consts::PI).sin().max(0.0);
            // Smooth pillowed cushion dome inside each quilted diamond
            let cushion = (su * sv).powf(0.42);

            // Crisp stitch groove along diamond borders
            let edge_d = du.min(1.0 - du).min(dv.min(1.0 - dv));
            let groove = (1.0 - (edge_d / 0.055).clamp(0.0, 1.0)).powf(1.6);
            // Dashed stitch thread running down the groove
            let stitch_along = if du.min(1.0 - du) < dv.min(1.0 - dv) {
                dv
            } else {
                du
            };
            let dash = if (stitch_along * 10.0).fract() < 0.55 {
                1.0
            } else {
                0.0
            };
            let stitch = (1.0 - (edge_d / 0.018).clamp(0.0, 1.0)) * dash;

            // Fine linen weave over each cushion
            let tu = u * 110.0;
            let tv = v * 110.0;
            let weave = ((tu * TAU).sin() * (tv * TAU).cos()) * 0.25 + 0.5;
            let mottle = fbm_tileable(u, v, 5.0) * 0.14 - 0.07;

            let mut col = dye * (0.68 + 0.42 * cushion + 0.12 * weave + mottle);
            // Darken deeply inside quilted stitch channels + subtle wear highlight on cushion crowns
            col *= 1.0 - groove * 0.28;
            col = col.lerp(
                col * 1.18 + Vec3::splat(0.015),
                wear * 0.35 * cushion * cushion,
            );
            // Subtle stitch thread glint
            let stitch_col = trim * 0.65 + dye * 0.35;
            col = col.lerp(stitch_col, stitch * 0.65);

            let mut h_val = cushion * 1.65 - groove * 0.55 + weave * 0.18 + stitch * 0.12;
            let ao = (0.66 + 0.34 * cushion) * (1.0 - groove * 0.22);
            let mut rough = (0.88 - 0.10 * cushion + groove * 0.08).clamp(0.66, 0.97);
            let mut metal = 0.0_f32;

            // Trim edge along collar & hem
            let border =
                edge_trim * trim_band_mask(u, v, 0.90, 0.97).max(trim_band_mask(u, v, 0.01, 0.06));
            if border > 0.01 {
                col = col.lerp(trim * (0.78 + 0.28 * weave), border * 0.85);
                h_val += border * 0.28;
                rough *= 1.0 - border * 0.25;
                metal = border * 0.18;
            }

            let idx = py * w + px;
            height[idx] = h_val;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, ao.clamp(0.35, 1.0), rough, metal);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.84);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.48,
    }
}

/// Plush cloak / velvet / noble mantle with rich directional nap and ornate woven
/// border embroidery near the bottom hem (`v = 0.86..0.96`).
#[allow(clippy::many_single_char_names)]
fn synth_velvet_cloak(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let trim = has_trim(binding);
    let wear = param_float(binding, "wear", 0.16).clamp(0.0, 1.0);

    let heraldic = binding.material == "cloth:tabard";
    let satin = binding.material == "cloth:satin";
    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let fine_nap = value_noise_2d(Vec2::new(u * 130.0, v * 190.0));
            let weave_u = (u * 110.0 * TAU).sin() * 0.5 + 0.5;
            let weave_v = (v * 110.0 * TAU).sin() * 0.5 + 0.5;
            let micro = fine_nap * 0.55 + (weave_u * 0.5 + weave_v * 0.5) * 0.45;
            let mottle = fbm_tileable(u, v, 3.5) * 0.22 - 0.11;
            // Subtle mud/weathering darkening right along bottom hem of adventurer cloaks
            let hem_grime = ((v - 0.82) / 0.18).clamp(0.0, 1.0) * wear * 0.32;

            let mut col = dye * (0.84 + 0.24 * micro + mottle) * (1.0 - hem_grime);
            let mut h_val = if satin {
                0.13 * weave_v + 0.025 * fine_nap
            } else {
                micro * 0.45 + mottle * 0.35
            };
            let mut ao = (0.84 + 0.16 * micro) * (1.0 - hem_grime * 0.25);
            let mut rough = if satin {
                0.42 + 0.09 * weave_u
            } else {
                (0.84 + 0.08 * fine_nap + hem_grime * 0.12).clamp(0.68, 0.96)
            };
            let mut metal = 0.0_f32;

            if let Some(tcol) = trim {
                // Ornate woven diamond-key hem border along cloak bottom
                let band = trim_band_mask(u, v, 0.87, 0.955);
                let pin_top = trim_band_mask(u, v, 0.850, 0.862);
                let pin_bot = trim_band_mask(u, v, 0.962, 0.974);
                let motif_u = (u * 26.0).fract();
                let motif_v = ((v - 0.87) / 0.085).clamp(0.0, 1.0);
                let diamond = 1.0 - ((motif_u - 0.5).abs() + (motif_v - 0.5).abs()) * 2.0;
                let pattern = if diamond > 0.18 && diamond < 0.62 {
                    band
                } else {
                    0.0
                };
                let emb = (pattern * 0.92 + (pin_top + pin_bot) * 0.88).clamp(0.0, 1.0);
                let emb = if heraldic {
                    let x = u - 0.5;
                    let y = (v - 0.40) * 2.1;
                    let radius = x.hypot(y);
                    let ray = (8. * y.atan2(x)).cos();
                    let sun = radius < 0.074
                        || (radius - 0.098).abs() < 0.009
                        || (radius > 0.124 && radius < 0.126 + 0.100 * ray.max(0.).powi(3));
                    let edge = (u.min(1. - u) - 0.043).abs() < 0.009;
                    if sun || edge { 0.94 } else { emb }
                } else {
                    emb
                };
                if emb > 0.01 {
                    let gold_tint = tcol * (0.85 + 0.32 * weave_u);
                    col = col.lerp(gold_tint, emb);
                    h_val += emb * 0.45;
                    rough *= 1.0 - emb * 0.42;
                    metal = emb * 0.48;
                    ao = ao.max(0.86);
                }
            }

            let idx = py * w + px;
            height[idx] = h_val;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, ao.clamp(0.45, 1.0), rough, metal);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.52);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.72,
    }
}

/// Tailored noble velvet doublet with central vertical embroidered gold placket,
/// braided filigree frogs/buttons down the front sternum, and ornate hem border.
#[allow(clippy::many_single_char_names)]
fn synth_doublet(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let mut base = synth_velvet_cloak(binding, size);
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let trim = has_trim(binding).unwrap_or(Vec3::new(0.68, 0.52, 0.20));
    let mut emb_h = vec![0.0_f32; total];

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            // Front center sternum maps to `u ≈ 0.0 / 1.0` on upper torso!
            let d_front = u.min(1.0 - u);
            let idx = py * w + px;

            // Delicate twin vertical gold-braid placket lines + fine embroidered frogs on sternum
            if v > 0.05 && v < 0.88 && d_front < 0.062 {
                let braid: f32 =
                    if (d_front - 0.015).abs() < 0.0042 || (d_front - 0.044).abs() < 0.0038 {
                        1.0
                    } else {
                        0.0
                    };
                let clasp_row = ((v * 11.0).fract() - 0.5).abs();
                let frog = if d_front < 0.042 && clasp_row < 0.07 {
                    1.0
                } else {
                    0.0
                };
                let emb = (braid * 0.92 + frog * 0.85).clamp(0.0, 1.0);
                if emb > 0.01 {
                    let weave = ((u * 140.0 * TAU).sin() * 0.5 + 0.5) * 0.28 + 0.82;
                    let col = trim * weave;
                    write_srgb(&mut base.albedo.data, idx, col);
                    write_orm(&mut base.orm.data, idx, 0.92, 0.36, 0.62);
                    emb_h[idx] = emb * 0.85;
                } else if d_front < 0.006 {
                    // Recessed vertical placket seam shadow
                    let o = idx * 4;
                    base.albedo.data[o] = (f32::from(base.albedo.data[o]) * 0.55) as u8;
                    base.albedo.data[o + 1] = (f32::from(base.albedo.data[o + 1]) * 0.55) as u8;
                    base.albedo.data[o + 2] = (f32::from(base.albedo.data[o + 2]) * 0.55) as u8;
                    emb_h[idx] = -0.5;
                }
            }
        }
    }

    let emb_norm = height_to_normal(&emb_h, w, h, 1.35);
    for (i, &eh) in emb_h.iter().enumerate() {
        if eh.abs() > 1e-4 {
            let o = i * 4;
            base.normal.data[o] = emb_norm[o];
            base.normal.data[o + 1] = emb_norm[o + 1];
            base.normal.data[o + 2] = emb_norm[o + 2];
        }
    }
    base
}

/// Vegetable-tanned pebbled cured leather (belts, boots, harnesses, bracers).
#[allow(clippy::many_single_char_names)]
fn synth_leather(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let wear = param_float(binding, "wear", 0.28).clamp(0.0, 1.0);
    let is_belt = binding.material.contains("belt");
    let is_boots = binding.material.contains("boots");

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            // Grain a few millimetres across: any coarser and it reads as hide, not leather.
            let grain_a = value_noise_2d(Vec2::new(u * 380.0, v * 380.0));
            let grain_b = value_noise_2d(Vec2::new(u * 760.0 + 7.3, v * 760.0 + 4.1));
            let pebble = (grain_a * 0.6 + grain_b * 0.4).powf(0.85);
            let crease = (fbm_tileable(u, v, 6.0) - 0.5).abs();
            let burnish = fbm_tileable(u + 0.37, v + 0.19, 3.0);
            // Fine cracks where the surface has flexed, and broad patches of darker oiling.
            let flex = (fbm_tileable(u + 0.11, v + 0.53, 18.0) - 0.5).abs();
            let crack = (1.0 - flex / 0.018).clamp(0.0, 1.0) * (0.35 + 0.65 * wear);
            let patina = fbm_tileable(u + 0.71, v + 0.29, 2.0);

            // Subtle edge-burnishing + saddle stitch only on belts/straps (never across boot toes!)
            let edge = if is_belt {
                ((v - 0.5).abs() * 2.0).powf(3.0)
            } else {
                0.0
            };
            let edge_dark = 1.0 - edge * 0.30;
            let stitch = if is_belt {
                let st_band = if (v - 0.18).abs() < 0.014 || (v - 0.82).abs() < 0.014 {
                    1.0
                } else {
                    0.0
                };
                let st_dash = if (u * 56.0).fract() < 0.50 { 1.0 } else { 0.0 };
                st_band * st_dash
            } else {
                0.0
            };
            // Darker oiled heel/sole leather on bottom of boots
            let boot_sole_dark = if is_boots && v > 0.86 { 0.52 } else { 1.0 };

            let mut col = dye
                * (0.86 + 0.14 * pebble + (burnish - 0.5) * 0.26 + (patina - 0.5) * 0.30)
                * (1.0 - 0.16 * crack)
                * edge_dark
                * boot_sole_dark;
            // Scuff wear highlights
            let scuff = ((crease - 0.15).max(0.0) * 2.6).clamp(0.0, 1.0) * wear;
            col = col.lerp(dye * 1.35 + Vec3::splat(0.018), scuff * 0.35);
            col = col.lerp(dye * 1.65 + Vec3::splat(0.045), stitch * 0.50);

            let ao = (0.86 + 0.14 * pebble) * edge_dark * (1.0 - 0.3 * crack);
            let rough = (0.66 - 0.22 * burnish + scuff * 0.16 + crack * 0.15 - pebble * 0.04)
                .clamp(0.40, 0.90);

            let idx = py * w + px;
            height[idx] = pebble * 0.20 + crease * 0.30 + stitch * 0.22 - crack * 0.12;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, ao.clamp(0.45, 1.0), rough, 0.0);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.72);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.08,
    }
}

/// Riveted leather brigandine (cured leather backed by overlapping steel plates
/// secured with brass/iron stud rivets).
#[allow(clippy::many_single_char_names)]
fn synth_brigandine(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let mut base = synth_leather(binding, size);
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut stud_h = vec![0.0_f32; total];
    let trim = has_trim(binding).unwrap_or(Vec3::new(0.68, 0.56, 0.34));
    let cols = 10.0_f32;
    let rows = 8.0_f32;

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            // Each concealed plate has a pair of small rivet heads near its top.
            // Stagger adjoining courses so the fastenings follow the overlap.
            let course = v * rows;
            let cu = (u * cols + 0.5 * course.floor().rem_euclid(2.)).fract() - 0.5;
            let cv = course.fract() - 0.5;
            let r = (cu.abs() - 0.17).hypot(cv + 0.22);
            let idx = py * w + px;
            // Subtle horizontal plate-lap seam
            let lap = (1.0 - (cv.abs() - 0.45).max(0.0) / 0.05).clamp(0.0, 1.0);
            if r < 0.073 {
                let dome = (1. - (r / 0.073).powi(2)).sqrt();
                stud_h[idx] = dome * 0.38;
                write_srgb(&mut base.albedo.data, idx, trim * (0.74 + 0.28 * dome));
                write_orm(&mut base.orm.data, idx, 0.96, 0.35, 0.82);
            } else if r < 0.095 {
                let contact = (0.095 - r) / 0.022;
                let pixel = idx * 4;
                for channel in &mut base.albedo.data[pixel..pixel + 3] {
                    *channel = (f32::from(*channel) * (1. - contact * 0.16)) as u8;
                }
                base.orm.data[pixel] =
                    (f32::from(base.orm.data[pixel]) * (1. - contact * 0.20)) as u8;
            } else if lap < 0.4 {
                stud_h[idx] = -0.22;
            }
        }
    }

    // Blend rivet dome normals onto existing leather normals
    let stud_norm = height_to_normal(&stud_h, w, h, 0.78);
    for (i, &sh) in stud_h.iter().enumerate() {
        if sh.abs() > 1e-4 {
            let o = i * 4;
            base.normal.data[o] = stud_norm[o];
            base.normal.data[o + 1] = stud_norm[o + 1];
            base.normal.data[o + 2] = stud_norm[o + 2];
        }
    }
    base
}

/// Hammered & brushed forged metal (steel, dark iron, gilded bronze) with subtle
/// anvil dimples, micro-scratches, patina, and optional gilded border trim.
#[allow(clippy::many_single_char_names)]
fn synth_metal(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];

    let dye = base_dye(binding);
    let trim = has_trim(binding);
    let wear = param_float(binding, "wear", 0.30).clamp(0.0, 1.0);
    let base_rough = binding.fallback.roughness.clamp(0.16, 0.55);
    let base_metal = binding.fallback.metallic.clamp(0.75, 0.98);

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            // Directional armor-polishing brush streaks + subtle hand-forged hammer dimples
            let brush = value_noise_2d(Vec2::new(u * 26.0, v * 190.0)) * 0.55
                + value_noise_2d(Vec2::new(u * 64.0 + 3.1, v * 320.0)) * 0.45;
            let hammer = fbm_tileable(u, v, 8.0);
            let patina = fbm_tileable(u + 0.41, v + 0.23, 4.0);
            let scratch = ((value_noise_2d(Vec2::new(u * 75.0 + v * 28.0, v * 12.0)) - 0.78) * 4.5)
                .clamp(0.0, 1.0)
                * wear;

            let mut col = dye * (0.86 + 0.20 * brush + (patina - 0.5) * 0.16);
            col = col.lerp(dye * 1.28 + Vec3::splat(0.08), scratch * 0.65);
            let mut rough = (base_rough + (0.5 - brush) * 0.10 + (0.5 - patina) * 0.12
                - scratch * 0.10)
                .clamp(0.14, 0.62);
            let mut metal = (base_metal - (1.0 - patina) * wear * 0.10).clamp(0.65, 0.98);
            let mut ao = (0.88 + 0.12 * hammer).clamp(0.65, 1.0);
            let mut h_val = hammer * 0.45 + brush * 0.22 - scratch * 0.35;

            // Optional gilded/brass trim along rolled armor rims (`v < 0.065 || v > 0.935`)
            if let Some(tcol) = trim {
                let rim = trim_band_mask(u, v, 0.0, 0.068).max(trim_band_mask(u, v, 0.932, 1.0));
                if rim > 0.01 {
                    col = col.lerp(tcol * (0.90 + 0.18 * brush), rim);
                    rough = rough.lerp(0.24, rim);
                    metal = metal.lerp(0.95, rim);
                    h_val += rim * 0.45;
                    ao = ao.max(0.92);
                }
            }

            let idx = py * w + px;
            height[idx] = h_val;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, ao, rough, metal);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.55);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.0,
    }
}

#[allow(clippy::many_single_char_names)]
fn synth_wood(binding: &MaterialBinding, size: u32) -> PbrTextureSet {
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let mut albedo = vec![0u8; total * 4];
    let mut orm = vec![0u8; total * 4];
    let mut height = vec![0.0_f32; total];
    let dye = base_dye(binding);

    for py in 0..h {
        let v = (py as f32 + 0.5) / (h as f32);
        for px in 0..w {
            let u = (px as f32 + 0.5) / (w as f32);
            let warp = fbm_tileable(u, v, 4.0) * 0.25;
            let ring = ((u * 14.0 + warp) * TAU).sin() * 0.5 + 0.5;
            let fiber = value_noise_2d(Vec2::new(u * 120.0, v * 20.0));
            let grain = ring * 0.65 + fiber * 0.35;
            let col = dye * (0.76 + 0.36 * grain);
            let idx = py * w + px;
            height[idx] = grain * 0.6;
            write_srgb(&mut albedo, idx, col);
            write_orm(&mut orm, idx, 0.84 + 0.16 * grain, 0.64 - 0.12 * grain, 0.0);
        }
    }

    let normal = height_to_normal(&height, w, h, 0.60);
    PbrTextureSet {
        albedo: make_img(size, true, albedo),
        normal: make_img(size, false, normal),
        orm: make_img(size, false, orm),
        uv_scale: [1.0, 1.0],
        sheen: 0.0,
    }
}

#[inline]
fn trim_band_mask(_u: f32, v: f32, v_lo: f32, v_hi: f32) -> f32 {
    let feather = 0.008;
    let a = ((v - v_lo) / feather).clamp(0.0, 1.0);
    let b = ((v_hi - v) / feather).clamp(0.0, 1.0);
    (a * b).clamp(0.0, 1.0)
}

#[inline]
fn write_srgb(buf: &mut [u8], pixel_idx: usize, col: Vec3) {
    let o = pixel_idx * 4;
    buf[o] = linear_to_srgb_u8(col.x);
    buf[o + 1] = linear_to_srgb_u8(col.y);
    buf[o + 2] = linear_to_srgb_u8(col.z);
    buf[o + 3] = 255;
}

#[inline]
fn write_orm(buf: &mut [u8], pixel_idx: usize, ao: f32, rough: f32, metal: f32) {
    let o = pixel_idx * 4;
    buf[o] = (ao.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[o + 1] = (rough.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[o + 2] = (metal.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[o + 3] = 255;
}

fn make_img(size: u32, is_srgb: bool, data: Vec<u8>) -> RgbaImage {
    RgbaImage {
        width: size,
        height: size,
        is_srgb,
        data,
    }
}

fn height_to_normal(height: &[f32], w: usize, h: usize, strength: f32) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    for py in 0..h {
        let ym = if py == 0 { h - 1 } else { py - 1 };
        let yp = (py + 1) % h;
        for px in 0..w {
            let xm = if px == 0 { w - 1 } else { px - 1 };
            let xp = (px + 1) % w;
            let gx = (height[py * w + xp] - height[py * w + xm]) * strength;
            let gy = (height[yp * w + px] - height[ym * w + px]) * strength;
            let n = Vec3::new(-gx, -gy, 1.0).normalize();
            let o = (py * w + px) * 4;
            out[o] = ((n.x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            out[o + 1] = ((n.y * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            out[o + 2] = ((n.z * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            out[o + 3] = 255;
        }
    }
    out
}

fn linear_to_srgb_u8(x: f32) -> u8 {
    let c = x.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn hash_2d(ix: i32, iy: i32) -> f32 {
    let mut n = (ix.wrapping_mul(374_761_393)).wrapping_add(iy.wrapping_mul(668_265_263)) as u32;
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) as f32) / (u32::MAX as f32)
}

#[allow(clippy::many_single_char_names)]
fn value_noise_2d(p: Vec2) -> f32 {
    let ix = p.x.floor() as i32;
    let iy = p.y.floor() as i32;
    let fx = p.x - p.x.floor();
    let fy = p.y - p.y.floor();
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash_2d(ix, iy);
    let b = hash_2d(ix + 1, iy);
    let c = hash_2d(ix, iy + 1);
    let d = hash_2d(ix + 1, iy + 1);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

#[allow(clippy::many_single_char_names)]
fn tileable_noise(u: f32, v: f32, period: i32) -> f32 {
    let p = period.max(1);
    let x = u.rem_euclid(1.0) * (p as f32);
    let y = v.rem_euclid(1.0) * (p as f32);
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let x0 = ix.rem_euclid(p);
    let x1 = (ix + 1).rem_euclid(p);
    let y0 = iy.rem_euclid(p);
    let y1 = (iy + 1).rem_euclid(p);
    let a = hash_2d(x0, y0);
    let b = hash_2d(x1, y0);
    let c = hash_2d(x0, y1);
    let d = hash_2d(x1, y1);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

fn fbm_tileable(u: f32, v: f32, base_freq: f32) -> f32 {
    let p0 = (base_freq.round() as i32).max(2);
    tileable_noise(u, v, p0) * 0.55
        + tileable_noise(u, v, p0 * 2) * 0.30
        + tileable_noise(u, v, p0 * 4) * 0.15
}
