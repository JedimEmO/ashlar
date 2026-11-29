//! Procedural UV-aligned biophysical human skin texture baker.
//!
//! Rasterizes the canonical mesh's 3D coordinates into UV space once (with
//! seam gutter dilation), then synthesizes anatomically accurate:
//! - **Albedo (sRGB):** Melanin + dermal hemoglobin blush (cheeks, nose tip,
//!   ears, lips, knuckles), subtle under-eye cool shadow, organic eyebrow hair
//!   shading, low-frequency mottling, and subtle freckles.
//! - **Micro-Pore Normal Map (linear):** Multi-scale cellular Voronoi pores +
//!   fine skin grain, weighted stronger on the face and softer on limbs.
//! - **ORM Map (linear, glTF layout: R=AO, G=Roughness, B=0):** Oily T-zone
//!   (forehead, nose bridge, lips) vs. satin cheeks vs. matte limbs + pore AO.

use ashlar_material::bake::Planes;
use ashlar_people::{
    AppearanceSpec, BeardStyle, BodyPack, BodyRegion, CanonicalMesh, EyeAnchor,
    compute_smooth_normals, crosses_uv_seam, seam_density_bound,
};
use glam::{FloatExt, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::image::{RgbaImage, make_planes, planes_to_rgba};

/// Complete procedural skin texture set for one character.
#[derive(Clone, Debug)]
pub struct SkinTextureSet {
    /// sRGB RGBA8 skin base colour map.
    pub albedo: RgbaImage,
    /// Linear tangent-space RGBA8 micro-pore normal map.
    pub normal: RgbaImage,
    /// Linear RGBA8 glTF ORM map (`R = AO`, `G = Roughness`, `B = 0`, `A = 255`).
    pub orm: RgbaImage,
}

/// Pack-agnostic canonical facial landmark coordinates derived from
/// [`BodyPack::landmarks`] / [`BodyPack::eyes`] (with automatic anatomical
/// fallbacks for legacy packs without named landmarks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FacialLandmarks {
    /// Scale factor relative to a ~1.67 m reference canonical body.
    pub head_scale: f32,
    /// Eye center vertical height in canonical space.
    pub eye_y: f32,
    /// Half-interpupillary distance in canonical space.
    pub eye_x: f32,
    /// Eye forward Z coordinate in canonical space.
    pub eye_z: f32,
    /// Brow ridge vertical height.
    pub brow_y: f32,
    /// Nose tip vertical height.
    pub nose_y: f32,
    /// Mouth seam vertical height.
    pub mouth_y: f32,
    /// Chin bottom vertical height.
    pub chin_y: f32,
}

impl FacialLandmarks {
    /// Derive facial landmarks from a canonical mesh's vertical bounds (fallback
    /// used when no pack landmarks or eye anchors are provided).
    #[must_use]
    pub fn from_height_bounds(min_y: f32, height_span: f32) -> Self {
        let head_scale = height_span / 1.6659;
        let eye_y = min_y + 0.9275 * height_span;
        Self {
            head_scale,
            eye_y,
            eye_x: 0.0308 * head_scale,
            eye_z: 0.1245 * head_scale,
            brow_y: eye_y + 0.0205 * head_scale,
            nose_y: eye_y - 0.0375 * head_scale,
            mouth_y: eye_y - 0.0665 * head_scale,
            chin_y: eye_y - 0.1015 * head_scale,
        }
    }

    /// Derive facial landmarks from [`BodyPack::landmarks`] and [`BodyPack::eyes`]
    /// on the pack's canonical positions.
    ///
    /// The eyes set the scale and the eye line. The landmarks `brow_center`,
    /// `nose_tip`, `lip_seam` and `chin_tip` set their heights where a pack declares
    /// them; otherwise each is a fixed distance from the eye line, in units of the
    /// head's scale.
    #[must_use]
    pub fn from_pack(pack: &BodyPack, min_y: f32, height_span: f32) -> Self {
        let mut lm = Self::from_height_bounds(min_y, height_span);
        let pos = &pack.mesh.positions;
        if let Some([el, er]) = &pack.eyes {
            let l = centroid(pos, &el.vertices);
            let r = centroid(pos, &er.vertices);
            if l.is_finite() && r.is_finite() {
                lm.eye_y = f32::midpoint(l.y, r.y);
                let half_ipd = (l.x - r.x).abs() * 0.5;
                if half_ipd > 0.005 {
                    lm.eye_x = half_ipd;
                    lm.head_scale = (half_ipd / 0.0308).clamp(0.4, 2.5);
                }
                lm.eye_z = f32::midpoint(l.z, r.z);
                lm.brow_y = lm.eye_y + 0.0205 * lm.head_scale;
                lm.nose_y = lm.eye_y - 0.0375 * lm.head_scale;
                lm.mouth_y = lm.eye_y - 0.0665 * lm.head_scale;
                lm.chin_y = lm.eye_y - 0.1015 * lm.head_scale;
            }
        }
        if let (Some(el), Some(er)) = (pack.landmark("eye_l", pos), pack.landmark("eye_r", pos)) {
            lm.eye_y = f32::midpoint(el.y, er.y);
            let half_ipd = (el.x - er.x).abs() * 0.5;
            if half_ipd > 0.005 {
                lm.eye_x = half_ipd;
            }
            lm.eye_z = f32::midpoint(el.z, er.z);
        }
        if let Some(p) = pack.landmark("brow_center", pos) {
            lm.brow_y = p.y;
        }
        if let Some(p) = pack.landmark("nose_tip", pos) {
            lm.nose_y = p.y;
        }
        // Not `mouth_center`: a pack that does not declare it gets the centroid of its teeth,
        // which on the canonical pack sits 3.7 mm above the lips' seam.
        if let Some(p) = pack.landmark("lip_seam", pos) {
            lm.mouth_y = p.y;
        }
        if let Some(p) = pack.landmark("chin_tip", pos) {
            lm.chin_y = p.y;
        }
        lm
    }
}

fn centroid(positions: &[Vec3], verts: &[u32]) -> Vec3 {
    if verts.is_empty() {
        return Vec3::NAN;
    }
    let mut sum = Vec3::ZERO;
    let mut n = 0u32;
    for &vi in verts {
        if let Some(&p) = positions.get(vi as usize) {
            sum += p;
            n += 1;
        }
    }
    if n == 0 { Vec3::NAN } else { sum / (n as f32) }
}

/// Optional composable skin detail layers stacked on top of biophysical skin synthesis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SkinDetailLayer {
    /// Cosmetic makeup (lip tint, subtle eyeliner darkening, cheek blush).
    Makeup {
        /// Linear RGB lipstick colour.
        lip_tint: [f32; 3],
        /// Lipstick opacity in `[0, 1]`.
        lip_strength: f32,
        /// Eyeliner intensity in `[0, 1]`.
        eyeliner: f32,
        /// Cheek blush intensity in `[0, 1]`.
        blush: f32,
    },
    /// Linear facial/body scar in canonical 3D space (recessed groove + pale/pink fibrosis).
    Scar {
        /// Center in canonical 3D coordinates (metres).
        center: [f32; 3],
        /// Half-length of the scar in metres.
        length_m: f32,
        /// Width of the scar in metres.
        width_m: f32,
        /// Orientation angle in radians in the XY face plane.
        angle_rad: f32,
        /// Visual intensity in `[0, 1]`.
        strength: f32,
    },
    /// Procedural ink tattoo or warpaint patch in canonical 3D space.
    Tattoo {
        /// Center in canonical 3D coordinates (metres).
        center: [f32; 3],
        /// Patch radius in metres.
        radius_m: f32,
        /// Linear RGB ink colour.
        color: [f32; 3],
        /// Opacity in `[0, 1]`.
        opacity: f32,
        /// Deterministic pattern seed.
        seed: u32,
    },
}

/// Full configuration for procedural skin baking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkinBakeOptions {
    /// Biological age in years (drives pore depth, fine wrinkles, beard greying).
    pub age_years: f32,
    /// When `true`, leaves the scalp region as bare skin rather than painting
    /// dark hair-root under-colour and matte roughness over it.
    pub bald: bool,
    /// Composable detail layers (makeup, scars, tattoos) applied in order.
    #[serde(default)]
    pub detail_layers: Vec<SkinDetailLayer>,
    /// How many threads the bake divides its rows across. A cook that bakes several
    /// people at once passes its own share; the default is one a core.
    #[serde(skip, default = "threads_per_core")]
    pub threads: std::num::NonZeroUsize,
}

/// One thread a core, or one where the count is unknown.
fn threads_per_core() -> std::num::NonZeroUsize {
    std::thread::available_parallelism().unwrap_or(std::num::NonZeroUsize::MIN)
}

impl Default for SkinBakeOptions {
    fn default() -> Self {
        Self {
            age_years: 28.0,
            bald: false,
            detail_layers: Vec::new(),
            threads: threads_per_core(),
        }
    }
}

/// Pre-rasterized UV-space canonical 3D positions, region masks, facial landmarks,
/// and baked 3D geometric cavity/crevice ambient occlusion (`CanonicalSkinCache`).
///
/// Build once per [`BodyPack`] or [`CanonicalMesh`] at startup so interactive
/// character creator skin edits skip UV rasterization & 3D AO computation (~5× faster!).
#[derive(Clone, Debug)]
pub struct CanonicalSkinCache {
    /// Texture resolution (`size × size`).
    pub size: u32,
    /// Minimum canonical body Y.
    pub min_y: f32,
    /// Canonical body height span.
    pub height_span: f32,
    /// Pack-derived (or measured fallback) canonical facial landmarks.
    pub landmarks: FacialLandmarks,
    uv_pos: Vec<Vec3>,
    uv_mask: Vec<u8>,
    uv_geo_ao: Vec<f32>,
}

impl CanonicalSkinCache {
    /// Build a skin cache using [`BodyPack::landmarks`] and [`BodyPack::eyes`]
    /// so facial features align on any humanoid or stylized character pack.
    #[must_use]
    pub fn build_for_pack(pack: &BodyPack, size: u32) -> Self {
        let mut cache = Self::build(&pack.mesh, size);
        cache.landmarks = FacialLandmarks::from_pack(pack, cache.min_y, cache.height_span);
        cache
    }

    /// Precompute 3D vertex geometric cavity AO and rasterize the canonical mesh
    /// into a `size × size` UV cache with seam dilation (supporting both `.bodypack`
    /// v3 split-seam `uv_pool`/`face_uvs` and legacy single-UV meshes).
    #[allow(clippy::too_many_lines)]
    pub fn build(canonical: &CanonicalMesh, size: u32) -> Self {
        let w = size as usize;
        let h = size as usize;
        let total = w * h;

        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut tri_indices = Vec::with_capacity(canonical.quads.len() * 6);
        for q in &canonical.quads {
            for &vi in q {
                let p = canonical.positions[vi as usize];
                min_y = min_y.min(p.y);
                max_y = max_y.max(p.y);
            }
            tri_indices.extend_from_slice(&[q[0], q[1], q[2]]);
            if q[2] != q[3] {
                tri_indices.extend_from_slice(&[q[0], q[2], q[3]]);
            }
        }
        let height_span = (max_y - min_y).max(0.1);

        // Compute true 3D geometric cavity/horizon AO per vertex (nostrils, eye sockets,
        // ear folds, lip seam, under-chin, armpits, finger gaps!).
        let v_count = canonical.positions.len();
        let v_normals = compute_smooth_normals(&canonical.positions, &tri_indices);
        let mut adj: Vec<Vec<u32>> = vec![Vec::new(); v_count];
        for q in &canonical.quads {
            let corners: &[u32] = if q[2] == q[3] { &q[0..3] } else { &q[0..4] };
            for k in 0..corners.len() {
                let a = corners[k];
                let b = corners[(k + 1) % corners.len()];
                adj[a as usize].push(b);
                adj[b as usize].push(a);
            }
        }
        for list in &mut adj {
            list.sort_unstable();
            list.dedup();
        }

        let mut vert_ao = vec![1.0_f32; v_count];
        for i in 0..v_count {
            let p = canonical.positions[i];
            let n = v_normals[i];
            let mut occ = 0.0_f32;
            let mut count = 0.0_f32;
            // Evaluate 1-ring and 2-ring horizon elevation above the tangent plane
            for &n1 in &adj[i] {
                let d1 = canonical.positions[n1 as usize] - p;
                let len1 = d1.length();
                if len1 > 1e-5 {
                    let elev = (d1.dot(n) / len1).clamp(0.0, 1.0);
                    occ += elev * 1.15;
                    count += 1.0;
                }
                for &n2 in &adj[n1 as usize] {
                    if n2 as usize == i {
                        continue;
                    }
                    let d2 = canonical.positions[n2 as usize] - p;
                    let len2 = d2.length();
                    if len2 > 1e-5 && len2 < 0.045 {
                        let elev = (d2.dot(n) / len2).clamp(0.0, 1.0);
                        occ += elev * 0.85;
                        count += 0.85;
                    }
                }
            }
            if count > 0.0 {
                // Convert average positive horizon sin(elevation) into soft natural crevice AO
                let avg_occ = (occ / count).clamp(0.0, 1.0);
                vert_ao[i] = (1.0 - avg_occ * 1.45).clamp(0.28, 1.0);
            }
        }
        // One gentle smoothing pass on vertex AO to avoid sharp triangulation artifacts
        let mut ao_smooth = vert_ao.clone();
        for (i, nbrs) in adj.iter().enumerate() {
            if nbrs.is_empty() {
                continue;
            }
            let sum: f32 = nbrs.iter().map(|&nb| vert_ao[nb as usize]).sum();
            ao_smooth[i] = vert_ao[i] * 0.55 + (sum / (nbrs.len() as f32)) * 0.45;
        }

        let mut uv_pos = vec![Vec3::ZERO; total];
        let mut uv_mask = vec![0u8; total];
        let mut uv_geo_ao = vec![1.0_f32; total];

        let has_split_uvs =
            !canonical.uv_pool.is_empty() && canonical.face_uvs.len() == canonical.quads.len();
        let max_density = if has_split_uvs {
            f32::INFINITY
        } else {
            let all_tris: Vec<u32> = canonical
                .quads
                .iter()
                .flat_map(|q| {
                    let second = (q[2] != q[3]).then_some([q[0], q[2], q[3]]);
                    std::iter::once([q[0], q[1], q[2]]).chain(second)
                })
                .flatten()
                .collect();
            seam_density_bound(&canonical.positions, &canonical.uvs, &all_tris)
        };

        for (qi, (&q, &region)) in canonical
            .quads
            .iter()
            .zip(&canonical.face_regions)
            .enumerate()
        {
            let tag = match region {
                BodyRegion::Face => 2,
                BodyRegion::Scalp => 3,
                BodyRegion::Ears => 4,
                _ => 1,
            };
            let corners: &[[usize; 3]] = if q[2] == q[3] {
                &[[0, 1, 2]]
            } else {
                &[[0, 1, 2], [0, 2, 3]]
            };
            for c in corners {
                let tri = [q[c[0]], q[c[1]], q[c[2]]];
                let p0 = canonical.positions[tri[0] as usize];
                let p1 = canonical.positions[tri[1] as usize];
                let p2 = canonical.positions[tri[2] as usize];
                let [uv0, uv1, uv2] = if has_split_uvs {
                    let fq = canonical.face_uvs[qi];
                    [
                        canonical.uv_pool[fq[c[0]] as usize],
                        canonical.uv_pool[fq[c[1]] as usize],
                        canonical.uv_pool[fq[c[2]] as usize],
                    ]
                } else {
                    let u0 = canonical.uvs[tri[0] as usize];
                    let u1 = canonical.uvs[tri[1] as usize];
                    let u2 = canonical.uvs[tri[2] as usize];
                    if crosses_uv_seam([(p0, u0), (p1, u1), (p2, u2)], max_density) {
                        continue;
                    }
                    [u0, u1, u2]
                };
                rasterize_uv_triangle(
                    w,
                    h,
                    [uv0, uv1, uv2],
                    [p0, p1, p2],
                    [
                        ao_smooth[tri[0] as usize],
                        ao_smooth[tri[1] as usize],
                        ao_smooth[tri[2] as usize],
                    ],
                    tag,
                    &mut uv_pos,
                    &mut uv_mask,
                    &mut uv_geo_ao,
                );
            }
        }

        dilate_uv_field(w, h, 4, &mut uv_pos, &mut uv_mask, &mut uv_geo_ao);

        Self {
            size,
            min_y,
            height_span,
            landmarks: FacialLandmarks::from_height_bounds(min_y, height_span),
            uv_pos,
            uv_mask,
            uv_geo_ao,
        }
    }
}

/// Synthesize a `size × size` procedural biophysical skin texture set aligned
/// to `canonical`'s UV layout and anatomical 3D proportions (default adult age).
pub fn generate_skin_textures(
    canonical: &CanonicalMesh,
    appearance: &AppearanceSpec,
    eyes: Option<[EyeAnchor; 2]>,
    seed: u64,
    size: u32,
) -> SkinTextureSet {
    generate_skin_textures_with_age(canonical, appearance, eyes, 28.0, seed, size)
}

/// Synthesize a `size × size` procedural biophysical skin texture set with
/// baked 3D geometric cavity AO, 3-zone facial tones, age creases, freckles,
/// directional hair-stroke eyebrows, and optional stubble/beard shading.
pub fn generate_skin_textures_with_age(
    canonical: &CanonicalMesh,
    appearance: &AppearanceSpec,
    eyes: Option<[EyeAnchor; 2]>,
    age_years: f32,
    seed: u64,
    size: u32,
) -> SkinTextureSet {
    let cache = CanonicalSkinCache::build(canonical, size);
    generate_skin_textures_cached(&cache, appearance, eyes, age_years, seed)
}

/// Fast-path skin baker reusing a precomputed [`CanonicalSkinCache`].
pub fn generate_skin_textures_cached(
    cache: &CanonicalSkinCache,
    appearance: &AppearanceSpec,
    eyes: Option<[EyeAnchor; 2]>,
    age_years: f32,
    seed: u64,
) -> SkinTextureSet {
    let opts = SkinBakeOptions {
        age_years,
        ..SkinBakeOptions::default()
    };
    generate_skin_textures_with_options(cache, appearance, eyes, &opts, seed)
}

/// Fast-path skin baker with full [`SkinBakeOptions`] (bald scalp control +
/// composable detail layers such as makeup, scars, and tattoos).
#[must_use]
pub fn generate_skin_textures_with_options(
    cache: &CanonicalSkinCache,
    appearance: &AppearanceSpec,
    eyes: Option<[EyeAnchor; 2]>,
    options: &SkinBakeOptions,
    seed: u64,
) -> SkinTextureSet {
    let planes = generate_skin_planes_cached(cache, appearance, eyes, options, seed);
    let (albedo, normal, orm) = planes_to_rgba(&planes, false);
    SkinTextureSet {
        albedo,
        normal,
        orm,
    }
}

/// The skin normal's slope per unit of height difference across two texels.
///
/// It is the same at every map size, because the pores are drawn at a size in texels
/// and not in metres: below about 1400 px they are under three texels across, and above
/// it `fine` shrinks them with the map. A two-texel difference over a feature a few
/// texels wide is the same number at any size, so a fixed strength gives the same tilt
/// on screen. Scaling it with the map would steepen a 4096 px portrait's pores 2.5
/// times. The creases and the lip seam are drawn in metres, so they read a little
/// shallower on a larger map.
const PORE_NORMAL_STRENGTH: f32 = 0.24;

/// Rasterize biophysical skin directly into linear `f32` [`ashlar_material::bake::Planes`]
/// for Toksvig roughness-widening mipmaps and KTX2 export.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::many_single_char_names
)]
#[must_use]
pub fn generate_skin_planes_cached(
    cache: &CanonicalSkinCache,
    appearance: &AppearanceSpec,
    eyes: Option<[EyeAnchor; 2]>,
    options: &SkinBakeOptions,
    seed: u64,
) -> Planes {
    let size = cache.size;
    let w = size as usize;
    let h = size as usize;
    let total = w * h;
    let min_y = cache.min_y;
    let height_span = cache.height_span;
    let uv_pos = &cache.uv_pos;
    let uv_mask = &cache.uv_mask;
    let uv_geo_ao = &cache.uv_geo_ao;

    // Start from pack-derived canonical landmarks; refine half-IPD proportion if eyes
    // are supplied and in matching canonical scale.
    let mut lm = cache.landmarks;
    if let Some([el, er]) = eyes {
        let half_ipd = (el.center.x - er.center.x).abs() * 0.5;
        let eye_mid_y = f32::midpoint(el.center.y, er.center.y);
        // Only adopt eye coordinates directly if they lie inside the canonical Y span.
        if half_ipd > 0.005 && eye_mid_y >= min_y && eye_mid_y <= min_y + height_span * 1.05 {
            lm.eye_x = lm.eye_x.lerp(half_ipd, 0.25);
        }
    }
    let head_scale = lm.head_scale;
    let eye_y = lm.eye_y;
    let eye_x = lm.eye_x;
    let eye_z = lm.eye_z;
    let brow_y = lm.brow_y;
    let nose_y = lm.nose_y;
    let mouth_y = lm.mouth_y;
    let chin_y = lm.chin_y;

    // The face and body are coloured as human skin, and a pigment, where a species has
    // one, filters the result: so lips, creases and blush keep their shading but take the
    // pigment's hue, where colouring from a green base would turn them human pink.
    let human_lin = AppearanceSpec {
        pigment: None,
        ..*appearance
    }
    .skin_albedo_linear();
    let base_rgb = Vec3::new(human_lin[0], human_lin[1], human_lin[2]);
    let pigment_filter = if appearance.pigment.is_some() {
        let own = appearance.skin_albedo_linear();
        Vec3::new(own[0], own[1], own[2]) / base_rgb.max(Vec3::splat(1e-4))
    } else {
        Vec3::ONE
    };
    let melanin = appearance.melanin.clamp(0.0, 1.0);
    let hemo = appearance.hemoglobin.clamp(0.0, 1.0);
    let base_rough = appearance.skin_roughness.clamp(0.30, 0.72);
    // Convert intuitive sRGB-like hair pigment to linear reflectance for brows/scalp root tint
    let raw_hair =
        Vec3::from_array(appearance.hair_color).clamp(Vec3::splat(0.02), Vec3::splat(0.95));
    let hair_rgb = Vec3::new(
        raw_hair.x.powf(2.15),
        raw_hair.y.powf(2.15),
        raw_hair.z.powf(2.15),
    );
    let age_factor = ((options.age_years - 24.0) / 50.0).clamp(0.0, 1.0);
    let bald = options.bald;
    let detail_layers = options.detail_layers.as_slice();
    let seed_f = ((seed & 0xFFFF) as f32) * 0.173;

    let mut base_color = vec![[0.0_f32; 3]; total];
    let mut occlusion = vec![1.0_f32; total];
    let mut roughness = vec![base_rough; total];
    let metallic = vec![0.0_f32; total];

    // Precompute scalar pore height field for resolution-independent finite-difference normals.
    let mut pore_height = vec![0.0_f32; total];
    // Texels do not depend on each other, so the map is baked in bands of rows, one per core.
    let band_rows = h.div_ceil(options.threads.get());
    std::thread::scope(|scope| {
        let bands = base_color
            .chunks_mut(band_rows * w)
            .zip(occlusion.chunks_mut(band_rows * w))
            .zip(roughness.chunks_mut(band_rows * w))
            .zip(pore_height.chunks_mut(band_rows * w))
            .enumerate();
        for (band, (((albedo_band, ao_band), rough_band), pore_band)) in bands {
            scope.spawn(move || {
                for local_y in 0..pore_band.len() / w {
                    let py = band * band_rows + local_y;
                    let v = (py as f32 + 0.5) / (h as f32);
                    for px in 0..w {
                        let u = (px as f32 + 0.5) / (w as f32);
                        let idx = py * w + px;
                        let band_idx = local_y * w + px;
                        let p = uv_pos[idx];
                        let tag = uv_mask[idx];

                        // Smooth continuous head/face blend weight by 3D height `p.y` (ZERO hard step
                        // ridge across Face/Neck/Ear polygon boundaries!).
                        let face_blend = ((p.y - (min_y + 0.80 * height_span))
                            / (0.055 * height_span))
                            .clamp(0.0, 1.0);
                        let face_w = face_blend * face_blend * (3.0 - 2.0 * face_blend);

                        // Face-UV-calibrated multi-scale human skin pores & dermal micro-grain:
                        // Fine photographic pores (larger on nose/inner cheeks, delicate on forehead/youthful skin).
                        let dx_seb = p.x.abs() / (0.038 * head_scale);
                        let dy_seb = (p.y - (nose_y + 0.008 * head_scale)) / (0.028 * head_scale);
                        let sebaceous_zone = (-(dx_seb * dx_seb + dy_seb * dy_seb)).exp()
                            * face_w
                            * if p.z > 0.0 { 1.0 } else { 0.0 };
                        // Pores are a fraction of a millimetre apart. A larger map can hold them
                        // at their real spacing; a smaller one keeps them above its texel size.
                        let fine = (size as f32 / 2048.0 * 1.5).clamp(1.0, 3.2);
                        let pore_scale = (380.0 + (140.0 - 140.0 * sebaceous_zone) * face_w) * fine;
                        let cell = worley_f1(Vec2::new(u * pore_scale, v * pore_scale));
                        let cell_fine =
                            worley_f1(Vec2::new(u * 860.0 * fine + 3.1, v * 860.0 * fine + 1.7));
                        let age_grain = 0.68 + 0.55 * age_factor;
                        let pore_pit = ((1.0 - (cell * 2.7).min(1.0)).powi(2)
                            * (0.55 + 0.75 * sebaceous_zone)
                            + (1.0 - (cell_fine * 2.9).min(1.0)).powi(2) * 0.28)
                            * age_grain;
                        let grain = (value_noise_2d(Vec2::new(
                            u * 960.0 * fine + seed_f,
                            v * 960.0 * fine,
                        )) - 0.5)
                            * age_grain;
                        let micro_criss = (value_noise_2d(Vec2::new(
                            u * 620.0 + v * 210.0,
                            v * 620.0 - u * 180.0,
                        )) - 0.5)
                            * 0.35
                            * age_grain;
                        let strength = 0.36 + 0.64 * face_w;
                        // At this texel size a pore is over a millimetre wide, so the bake keeps only a
                        // faint grain and the skin shader adds the fine pores.
                        pore_band[band_idx] =
                            (-pore_pit * 0.30 + (grain + micro_criss) * 0.14) * strength;

                        // Anatomical face & body colour zoning + true baked 3D geometric cavity AO!
                        let mut col = base_rgb;
                        let mut rough = base_rough + (pore_pit * 0.06 - grain * 0.05) * strength;
                        let geo_ao = uv_geo_ao[idx].clamp(0.24, 1.0);
                        let mut ao = geo_ao * (1.0 - pore_pit * 0.07 * strength);
                        // Crevice micro-SSS bounce: deep cavities tint subtly warmer-crimson rather than muddy grey
                        let cavity = (1.0 - geo_ao).clamp(0.0, 1.0);
                        col *= Vec3::ONE - Vec3::new(0.12, 0.26, 0.30) * cavity;

                        // Asymmetric multi-scale human skin mottling (melanin + dermal capillary networks).
                        let mottle_a = value_noise_2d(Vec2::new(u * 24.0 + seed_f, v * 24.0)) - 0.5;
                        let mottle_b =
                            value_noise_2d(Vec2::new(u * 66.0 + seed_f * 1.9, v * 66.0)) - 0.5;
                        let mottle_c =
                            value_noise_2d(Vec2::new(u * 170.0 + seed_f * 2.7, v * 170.0)) - 0.5;
                        let asym_blotch = value_noise_2d(Vec2::new(
                            (p.x + 0.07) * 30.0 / head_scale + seed_f,
                            p.y * 30.0 / head_scale - seed_f * 0.6,
                        )) - 0.5;
                        let cap_net =
                            (value_noise_2d(Vec2::new(u * 110.0 - seed_f, v * 110.0 + seed_f))
                                - 0.5)
                                .max(0.0);
                        col *= Vec3::new(
                            1.0 + mottle_a * 0.13
                                + mottle_b * 0.07
                                + mottle_c * 0.03
                                + asym_blotch * 0.09
                                + cap_net * 0.12,
                            1.0 + mottle_a * 0.065 + mottle_b * 0.034 + asym_blotch * 0.03
                                - cap_net * 0.06,
                            1.0 + mottle_a * 0.038 + mottle_b * 0.032
                                - mottle_c * 0.018
                                - asym_blotch * 0.020
                                - cap_net * 0.08,
                        );

                        if face_w > 0.01 {
                            // Artist's 3-zone facial color rule:
                            // - Forehead/temples: warm golden-ochre undertone
                            // - Mid-face (cheeks/nose): rosy dermal hemoglobin warmth
                            // - Lower jaw/chin: cooler slate-olive undertone
                            let upper_zone = ((p.y - (eye_y + 0.012 * head_scale))
                                / (0.045 * head_scale))
                                .clamp(0.0, 1.0);
                            let lower_zone = (((mouth_y + 0.012 * head_scale) - p.y)
                                / (0.045 * head_scale))
                                .clamp(0.0, 1.0);
                            col *= Vec3::ONE.lerp(Vec3::new(1.05, 1.00, 0.88), upper_zone * 0.8);
                            col *= Vec3::ONE.lerp(Vec3::new(0.91, 0.96, 1.02), lower_zone * 0.8);

                            // Cheek & nose-tip hemoglobin blush (warmer/redder vascular zones)
                            let dx_cheek = (p.x.abs() - 0.042 * head_scale) / (0.036 * head_scale);
                            let dy_cheek =
                                (p.y - (eye_y - 0.028 * head_scale)) / (0.029 * head_scale);
                            let cheek_blush = (-(dx_cheek * dx_cheek + dy_cheek * dy_cheek)).exp();

                            let dx_nose = p.x / (0.016 * head_scale);
                            let dy_nose = (p.y - nose_y) / (0.021 * head_scale);
                            let nose_zone = (-(dx_nose * dx_nose + dy_nose * dy_nose)).exp();

                            let blush = (cheek_blush * 0.58 + nose_zone * 0.52)
                                * hemo
                                * (1.0 - 0.55 * melanin)
                                * if p.z > 0.0 { 1.0 } else { 0.0 };
                            col = col
                                .lerp(Vec3::new(0.58, 0.16, 0.14), (blush * 1.7).clamp(0.0, 0.62));

                            // Anatomical lips with Cupid's-bow contour, crisp vermilion border, lip creases & wet gloss
                            let dx_lip = p.x / (0.0262 * head_scale);
                            let span = (1. - dx_lip * dx_lip).clamp(0., 1.);
                            let bow = (-((dx_lip.abs() - 0.30) / 0.19).powi(2)).exp();
                            let seam_y = mouth_y - 0.0013 * head_scale * span;
                            let above = p.y >= seam_y;
                            let border = if above {
                                (0.0090 + 0.0028 * bow) * span.sqrt()
                            } else {
                                0.0130 * span.powf(0.66)
                            };
                            let inside = border - (p.y - seam_y).abs() / head_scale;
                            let rim = (0.5 + inside / 0.0026).clamp(0., 1.);
                            let in_lip_x = ((1. - dx_lip.abs()) / 0.075).clamp(0., 1.);
                            let lip_mask = rim
                                * rim
                                * (3. - 2. * rim)
                                * in_lip_x
                                * if p.z > eye_z * 0.4 { 1. } else { 0. };
                            let lip_seam = (-((p.y - seam_y) / (0.0012 * head_scale)).powi(2))
                                .exp()
                                * lip_mask;
                            // Keep the wearer's undertone through the vermilion and soften at the border.
                            let pigment = base_rgb * Vec3::new(0.89, 0.48, 0.57)
                                + Vec3::new(0.031, 0.003, 0.007) * hemo;
                            let lip_color =
                                pigment * if above { 0.85 } else { 1. } * (1. - lip_seam * 0.25);
                            col = col.lerp(lip_color, lip_mask);
                            rough = rough.lerp(if above { 0.42 } else { 0.35 }, lip_mask);
                            ao *= 1. - lip_seam * 0.32;
                            let lip_crease = ((p.x / (0.0011 * head_scale)).sin() * 0.5 + 0.5)
                                * value_noise_2d(Vec2::new(u * 340., v * 90.));
                            pore_band[band_idx] -= (lip_crease * 0.45 + lip_seam * 0.55) * lip_mask;

                            // Subtle philtrum columns + labio-mental chin crease below lower lip
                            let dx_phil = (p.x.abs() - 0.0042 * head_scale) / (0.0028 * head_scale);
                            let dy_phil =
                                (p.y - (mouth_y + 0.011 * head_scale)) / (0.0065 * head_scale);
                            let phil_ridge = (-(dx_phil * dx_phil + dy_phil * dy_phil)).exp()
                                * if p.z > eye_z * 0.4 { 1.0 } else { 0.0 };
                            pore_band[band_idx] += phil_ridge * 0.35;
                            let dy_chin_fold =
                                (p.y - (mouth_y - 0.017 * head_scale)) / (0.0045 * head_scale);
                            let dx_chin_fold = p.x / (0.018 * head_scale);
                            let chin_fold = (-(dx_chin_fold * dx_chin_fold
                                + dy_chin_fold * dy_chin_fold))
                                .exp()
                                * if p.z > eye_z * 0.4 { 1.0 } else { 0.0 };
                            ao *= 1.0 - chin_fold * 0.24;

                            // Realistic orbital socket depth + thin translucent rose-violet eyelid vascularity!
                            let dx_eye = (p.x.abs() - eye_x) / (0.0185 * head_scale);
                            let dy_eye = (p.y - eye_y) / (0.0145 * head_scale);
                            let eye_shadow = (-(dx_eye * dx_eye + dy_eye * dy_eye)).exp()
                                * if p.z > 0.0 { 1.0 } else { 0.0 };
                            col *= Vec3::ONE - Vec3::new(0.11, 0.19, 0.17) * eye_shadow;
                            ao *= 1.0 - eye_shadow * 0.36;
                            rough -= eye_shadow * 0.04;

                            // Crisp upper eyelid crease & dark lash-root framing right along the upper lid rim
                            let dy_lid =
                                (p.y - (eye_y + 0.0068 * head_scale)) / (0.0022 * head_scale);
                            let dx_lid = (p.x.abs() - eye_x) / (0.0145 * head_scale);
                            let lash_line = (-(dx_lid * dx_lid + dy_lid * dy_lid * 2.4)).exp()
                                * if p.z > eye_z * 0.3 { 1.0 } else { 0.0 };
                            col = col.lerp(hair_rgb * 0.42 + base_rgb * 0.14, lash_line * 0.62);
                            ao *= 1.0 - lash_line * 0.40;

                            // Soft eyelid fold crease ~4mm above lash line
                            let dy_fold =
                                (p.y - (eye_y + 0.0112 * head_scale)) / (0.0022 * head_scale);
                            let lid_fold = (-(dx_lid * dx_lid * 0.9 + dy_fold * dy_fold * 2.2))
                                .exp()
                                * if p.z > eye_z * 0.3 { 1.0 } else { 0.0 };
                            ao *= 1.0 - lid_fold * 0.28;
                            pore_band[band_idx] -= lid_fold * 0.55;

                            // Nostril cavity ambient occlusion under nose wings
                            let dx_nostril =
                                (p.x.abs() - 0.0075 * head_scale) / (0.0050 * head_scale);
                            let dy_nostril =
                                (p.y - (nose_y - 0.0065 * head_scale)) / (0.0042 * head_scale);
                            let nostril_ao = (-(dx_nostril * dx_nostril + dy_nostril * dy_nostril))
                                .exp()
                                * if p.z > eye_z * 0.4 { 1.0 } else { 0.0 };
                            ao *= 1.0 - nostril_ao * 0.58;
                            col *= 1.0 - nostril_ao * 0.28;

                            // Soft natural hairline baby-hairs & contact shadow (skipped when bald)
                            if !bald {
                                let hairline_y =
                                    brow_y + 0.034 * head_scale - (p.x * p.x) * 1.4 / head_scale;
                                if p.y > hairline_y - 0.012 * head_scale && p.z > -0.02 {
                                    let ht = ((p.y - (hairline_y - 0.012 * head_scale))
                                        / (0.020 * head_scale))
                                        .clamp(0.0, 1.0);
                                    let baby = value_noise_2d(Vec2::new(
                                        p.x * 460.0 / head_scale,
                                        p.y * 150.0 / head_scale,
                                    ));
                                    let hl_blend =
                                        (ht * ht * (0.35 + 0.65 * baby) * 0.85).clamp(0.0, 0.85);
                                    col = col.lerp(hair_rgb * 0.72 + base_rgb * 0.28, hl_blend);
                                    ao *= 1.0 - ht * 0.24;
                                    rough = rough.lerp(0.72, hl_blend);
                                }
                            }

                            // Anatomically accurate facial hair / beard stubble across jaw, chin, mustache & sideburns!
                            if appearance.beard != BeardStyle::CleanShaven
                                && p.z > 0.025 * head_scale
                            {
                                let beard_density = match appearance.beard {
                                    BeardStyle::CleanShaven => 0.0_f32,
                                    BeardStyle::LightStubble => 0.42,
                                    BeardStyle::HeavyStubble => 0.72,
                                    BeardStyle::ShortBeard => 0.92,
                                };
                                let ax = p.x.abs();
                                // Cheek line slopes smoothly up from mouth corner toward sideburn/ear
                                let cheek_line = if ax < 0.028 * head_scale {
                                    // Mustache top right under nose base
                                    mouth_y + 0.017 * head_scale
                                        - (ax / (0.028 * head_scale)) * 0.005 * head_scale
                                } else {
                                    mouth_y + 0.010 * head_scale + (ax - 0.028 * head_scale) * 0.62
                                };
                                // Wide, ultra-natural 2.5cm cheek-to-jaw density gradient so skin shows
                                // organically through sparse upper-cheek hairs (no harsh dark mask edge!)
                                let neck_cut = chin_y - 0.008 * head_scale;
                                let below_cheek = ((cheek_line + 0.006 * head_scale - p.y)
                                    / (0.026 * head_scale))
                                    .clamp(0.0, 1.0)
                                    .powf(1.35);
                                let above_neck =
                                    ((p.y - neck_cut) / (0.012 * head_scale)).clamp(0.0, 1.0);
                                let side_span = 1.0
                                    - ((ax - 0.072 * head_scale) / (0.012 * head_scale))
                                        .clamp(0.0, 1.0);
                                // Extend beard jawline stubble cleanly back toward the sideburns in profile view
                                let jaw_z = ((p.z - 0.052 * head_scale) / (0.026 * head_scale))
                                    .clamp(0.0, 1.0);
                                // Keep lips & nostrils completely clean
                                let lip_clear = (1.0 - lip_mask * 3.2).clamp(0.0, 1.0);
                                let nose_clear = (1.0 - nose_zone * 2.4).clamp(0.0, 1.0);
                                // Subtle natural thinning flanking the soul patch beneath mouth corners (never bald holes!)
                                let soul_dx = (ax - 0.0175 * head_scale) / (0.0075 * head_scale);
                                let soul_dy =
                                    (p.y - (mouth_y - 0.0135 * head_scale)) / (0.0055 * head_scale);
                                let soul_gap =
                                    1.0 - 0.26 * (-(soul_dx * soul_dx + soul_dy * soul_dy)).exp();
                                let beard_env = below_cheek
                                    * above_neck
                                    * side_span
                                    * jaw_z
                                    * lip_clear
                                    * nose_clear
                                    * soul_gap;
                                if beard_env > 0.01 {
                                    // Cool-slate 5-o'clock-shadow skin undertone + dense follicle root bed
                                    col *= Vec3::ONE
                                        - Vec3::new(0.18, 0.14, 0.08)
                                            * (beard_env * beard_density * 0.65);
                                    let strand = value_noise_2d(Vec2::new(
                                        p.x * 520.0 / head_scale + seed_f,
                                        p.y * 170.0 / head_scale,
                                    ));
                                    let fine = value_noise_2d(Vec2::new(
                                        p.x * 860.0 / head_scale,
                                        p.y * 300.0 / head_scale,
                                    ));
                                    let salt = value_noise_2d(Vec2::new(
                                        p.x * 420.0 / head_scale,
                                        p.y * 420.0 / head_scale,
                                    ));
                                    let bristle = (strand * 0.55 + fine * 0.45).clamp(0.0, 1.0);
                                    let b_alpha =
                                        (beard_env * beard_density * (0.58 + 0.75 * bristle))
                                            .clamp(0.0, 0.94);
                                    // Multi-tone beard color (natural darker root + subtle warm/grey flecks with age!)
                                    let grey_fleck = if salt > 0.82 && age_factor > 0.12 {
                                        age_factor * 0.45
                                    } else {
                                        0.0
                                    };
                                    let b_col = (hair_rgb * (0.72 + 0.45 * strand))
                                        .lerp(Vec3::splat(0.28), grey_fleck)
                                        .clamp(Vec3::splat(0.005), Vec3::splat(0.45));
                                    col = col.lerp(b_col, b_alpha);
                                    rough = rough.lerp(0.84, b_alpha);
                                    ao *= 1.0 - b_alpha * 0.25;
                                    pore_band[band_idx] += b_alpha * (bristle - 0.3) * 0.95;
                                }
                            }

                            // Soft root-bed skin grounding beneath our 3D layered eyebrow hair cards
                            // (prevents flat painted stripe while giving natural hair-follicle root shadow!).
                            let bx = (p.x.abs() - eye_x * 1.00) / (0.0195 * head_scale);
                            let arch = 0.0048 * head_scale * (1.0 - (bx - 0.18).powi(2)).max(0.0);
                            let brow_half_h = (0.0046 - 0.0020 * bx.max(0.0)) * head_scale;
                            let by = (p.y - (brow_y - 0.0032 * head_scale + arch))
                                / brow_half_h.max(0.0016);
                            let brow_env = if bx.abs() < 1.20 {
                                (-(bx * bx * 1.45 + by * by * 2.6)).exp()
                                    * (1.0 - ((bx.abs() - 0.82) / 0.38).clamp(0.0, 1.0)).powi(2)
                                    * if p.z > 0.02 && p.x.abs() > 0.0095 * head_scale {
                                        1.0
                                    } else {
                                        0.0
                                    }
                            } else {
                                0.0
                            };
                            if brow_env > 0.01 {
                                let slant = 0.35 + 0.50 * bx.clamp(-1.0, 1.0);
                                let sx = (p.x.abs() * 780.0 - p.y * 780.0 * slant) / head_scale;
                                let sy = (p.y * 190.0 + p.x.abs() * 90.0) / head_scale;
                                let hair_a = value_noise_2d(Vec2::new(sx, sy));
                                let hair_b = value_noise_2d(Vec2::new(sx * 1.8 + 7.3, sy * 1.4));
                                let hair_strand =
                                    ((hair_a * 0.65 + hair_b * 0.35) - 0.14).clamp(0.0, 1.0) / 0.86;
                                let brow_alpha = (brow_env * 0.68 * (0.45 + 0.65 * hair_strand))
                                    .clamp(0.0, 0.52);
                                let brow_col =
                                    (hair_rgb * 0.65).clamp(Vec3::splat(0.005), Vec3::splat(0.26));
                                col = col.lerp(brow_col, brow_alpha);
                                rough = rough.lerp(0.76, brow_alpha);
                                ao *= 1.0 - brow_alpha * 0.28;
                                pore_band[band_idx] += brow_alpha * hair_strand * 0.45;
                            }

                            // Anatomical facial creases: under-eye tear trough, nasolabial fold, glabella,
                            // forehead lines & crow's-feet (subtle on young faces, sculpted deeper with age!)
                            if p.z > 0.0 {
                                let base_crease = 0.24 + 0.76 * age_factor;
                                // Under-eye tear trough curving beneath lower eyelid
                                let tx = (p.x.abs() - (eye_x - 0.003 * head_scale))
                                    / (0.018 * head_scale);
                                let trough_y = eye_y - (0.0135 + 0.0035 * tx.max(0.0)) * head_scale;
                                let ty = (p.y - trough_y) / (0.0030 * head_scale);
                                let tear_trough =
                                    (-(tx * tx * 1.1 + ty * ty)).exp() * base_crease * 0.45;

                                // Nasolabial smile fold curving from nose wing down past mouth corner
                                let nl_t = ((nose_y - 0.002 * head_scale - p.y)
                                    / (0.036 * head_scale))
                                    .clamp(0.0, 1.0);
                                let nl_x = (0.0155 + 0.0165 * nl_t.powf(0.85)) * head_scale;
                                let nl_dx = (p.x.abs() - nl_x) / (0.0034 * head_scale);
                                let nl_env = (nl_t * (1.0 - nl_t) * 4.0).clamp(0.0, 1.0);
                                let nasolabial =
                                    (-(nl_dx * nl_dx)).exp() * nl_env * base_crease * 0.52;

                                // Subtle vertical glabella ("11") furrow between brows
                                let gx = (p.x.abs() - 0.0045 * head_scale) / (0.0022 * head_scale);
                                let gy =
                                    (p.y - (brow_y - 0.002 * head_scale)) / (0.009 * head_scale);
                                let glabella = (-(gx * gx + gy * gy)).exp()
                                    * (0.18 + 0.82 * age_factor)
                                    * 0.45;

                                let mut wrinkle_depth =
                                    tear_trough * 0.42 + nasolabial * 0.48 + glabella * 0.36;
                                if age_factor > 0.04 {
                                    let fx = p.x / (0.042 * head_scale);
                                    let fy = (p.y - (brow_y + 0.024 * head_scale))
                                        / (0.020 * head_scale);
                                    let f_env = (-(fx * fx + fy * fy)).exp();
                                    let f_wave = ((p.y - brow_y) / (0.0014 * head_scale))
                                        .sin()
                                        .max(0.0)
                                        .powi(4);
                                    let forehead_wrinkle = f_env * f_wave * age_factor;

                                    let cx = (p.x.abs() - (eye_x + 0.022 * head_scale))
                                        / (0.014 * head_scale);
                                    let cy =
                                        (p.y - (eye_y - 0.003 * head_scale)) / (0.012 * head_scale);
                                    let c_env = (-(cx * cx + cy * cy)).exp();
                                    let c_ang = (p.y - eye_y).atan2((p.x.abs() - eye_x).max(0.001));
                                    let crow_wrinkle =
                                        c_env * (c_ang * 14.0).sin().max(0.0).powi(4) * age_factor;

                                    wrinkle_depth += forehead_wrinkle * 0.55 + crow_wrinkle * 0.52;
                                }
                                let wrinkle_depth = wrinkle_depth.min(0.85);
                                pore_band[band_idx] -= wrinkle_depth * 0.78;
                                ao *= 1.0 - wrinkle_depth * 0.22;
                                // Subtle cool-purple shadow tint inside under-eye tear trough
                                col *= Vec3::ONE - Vec3::new(0.10, 0.18, 0.12) * tear_trough;
                            }

                            // True anatomical T-zone specular contrast (glossy nose/forehead/upper cheekbones,
                            // softer matte cheeks & jaw for lifelike specular breakup!)
                            let dx_t = p.x / (0.030 * head_scale);
                            let dy_t = (p.y - (eye_y + 0.032 * head_scale)) / (0.040 * head_scale);
                            let forehead = (-(dx_t * dx_t + dy_t * dy_t)).exp();
                            let t_zone = (forehead * 0.62 + nose_zone * 0.96 + cheek_blush * 0.36)
                                .clamp(0.0, 1.0);
                            rough -= t_zone * 0.15;
                            rough += lower_zone * 0.06;

                            // Freckles driven directly by appearance.freckles across nose bridge & upper cheeks
                            let freckle_amt = appearance.freckles.clamp(0.0, 1.0);
                            if freckle_amt > 0.02 && p.z > 0.0 {
                                let f_cell = worley_f1(Vec2::new(
                                    u * 290.0 + seed_f,
                                    v * 290.0 + seed_f * 0.7,
                                ));
                                let f_mod = value_noise_2d(Vec2::new(u * 95.0 + seed_f, v * 95.0));
                                if f_cell < 0.26 && f_mod > 0.42 {
                                    let spot = (1.0 - f_cell / 0.26).powi(2);
                                    let f_str = (spot
                                        * (cheek_blush + nose_zone * 1.15).min(1.0)
                                        * freckle_amt
                                        * (1.0 - melanin * 0.65)
                                        * 0.58)
                                        .clamp(0.0, 0.62);
                                    col = col.lerp(base_rgb * Vec3::new(0.48, 0.30, 0.21), f_str);
                                }
                            }
                        } else {
                            // Body limbs slightly less oily than face.
                            rough += 0.06;
                        }

                        // The pigment filters the skin as coloured so far. The scalp under
                        // hair is coloured after, so it stays the hair's colour.
                        let (col_filtered, base_rgb) = if appearance.pigment.is_some() {
                            (col * pigment_filter, base_rgb * pigment_filter)
                        } else {
                            (col, base_rgb)
                        };
                        let mut col = col_filtered;

                        // Ears and scalp are part of the head, so they are coloured after
                        // the face zones and not instead of them.
                        if tag == 4 {
                            // Ears flush warmer and are slightly glossier.
                            col = col.lerp(
                                Vec3::new(0.54, 0.18, 0.14),
                                0.30 * hemo * (1.0 - 0.6 * melanin),
                            );
                            rough -= 0.04;
                        } else if tag == 3 && !bald {
                            // The scalp shows between locks. Close to the hair's own colour it
                            // reads as depth in the hair, where bare skin reads as a bald patch.
                            // The scalp region is a set of whole quads with a stepped edge, so at the
                            // front it fades in along the hairline curve.
                            let hairline =
                                brow_y + 0.034 * head_scale - (p.x * p.x) * 1.4 / head_scale;
                            let rise = ((p.y - hairline - 0.008 * head_scale)
                                / (0.016 * head_scale))
                                .clamp(0.0, 1.0);
                            let under_hair = if p.z > 0.0 {
                                rise * rise * (3.0 - 2.0 * rise)
                            } else {
                                1.0
                            };
                            col = col.lerp(hair_rgb * 0.85 + base_rgb * 0.06, 0.92 * under_hair);
                            // Fully rough marks the texel as scalp under hair: the skin
                            // shader drops the oil sheen there, which would flash pale
                            // beside the hair.
                            rough += (1.0 - rough) * under_hair;
                        }

                        // Composable skin detail layers (makeup, scars, tattoos).
                        for layer in detail_layers {
                            match layer {
                                SkinDetailLayer::Makeup {
                                    lip_tint,
                                    lip_strength,
                                    eyeliner,
                                    blush: blush_amt,
                                } if face_w > 0.01 && p.z > 0.0 => {
                                    if *lip_strength > 0.01 {
                                        let dx_l = p.x / (0.0262 * head_scale);
                                        let span_l = (1.0 - dx_l * dx_l).clamp(0.0, 1.0);
                                        let dy_l = (p.y - mouth_y).abs()
                                            / (0.0115 * head_scale * span_l.sqrt().max(0.01));
                                        let m_lip = ((1.0 - dy_l).clamp(0.0, 1.0) * span_l.sqrt())
                                            .clamp(0.0, 1.0);
                                        let w_lip = m_lip * lip_strength.clamp(0.0, 1.0);
                                        col = col.lerp(Vec3::from_array(*lip_tint), w_lip * 0.85);
                                        rough = rough.lerp(0.28, w_lip * 0.7);
                                    }
                                    if *eyeliner > 0.01 {
                                        let dx_e = (p.x.abs() - eye_x) / (0.015 * head_scale);
                                        let dy_e = (p.y - (eye_y + 0.0068 * head_scale))
                                            / (0.0020 * head_scale);
                                        let line = (-(dx_e * dx_e + dy_e * dy_e * 2.5)).exp()
                                            * eyeliner.clamp(0.0, 1.0);
                                        col = col.lerp(Vec3::splat(0.012), line * 0.82);
                                        rough = rough.lerp(0.36, line * 0.5);
                                    }
                                    if *blush_amt > 0.01 {
                                        let dx_c =
                                            (p.x.abs() - 0.044 * head_scale) / (0.032 * head_scale);
                                        let dy_c = (p.y - (eye_y - 0.026 * head_scale))
                                            / (0.024 * head_scale);
                                        let bm = (-(dx_c * dx_c + dy_c * dy_c)).exp()
                                            * blush_amt.clamp(0.0, 1.0);
                                        col = col.lerp(Vec3::new(0.62, 0.14, 0.16), bm * 0.42);
                                    }
                                }
                                SkinDetailLayer::Scar {
                                    center,
                                    length_m,
                                    width_m,
                                    angle_rad,
                                    strength: s_str,
                                } => {
                                    let rel = p - Vec3::from_array(*center);
                                    let (sa, ca) = angle_rad.sin_cos();
                                    let along = rel.x * ca + rel.y * sa;
                                    let across = -rel.x * sa + rel.y * ca;
                                    let depth_z = rel.z.abs();
                                    let l = length_m.max(1e-3);
                                    let wt = width_m.max(5e-4);
                                    if depth_z < l * 1.2
                                        && along.abs() < l * 1.4
                                        && across.abs() < wt * 3.0
                                    {
                                        let end_fade = (1.0 - (along / l).powi(2)).clamp(0.0, 1.0);
                                        let groove = (-(across / wt).powi(2)).exp()
                                            * end_fade
                                            * s_str.clamp(0.0, 1.0);
                                        let ridge = (-((across.abs() - wt * 1.4) / (wt * 0.7))
                                            .powi(2))
                                        .exp()
                                            * end_fade
                                            * s_str.clamp(0.0, 1.0);
                                        let scar_tint = base_rgb * Vec3::new(1.12, 0.82, 0.80)
                                            + Vec3::new(0.04, 0.01, 0.01);
                                        col = col.lerp(
                                            scar_tint,
                                            (groove * 0.72 + ridge * 0.35).min(0.85),
                                        );
                                        rough = rough.lerp(0.32, groove * 0.55);
                                        ao *= 1.0 - groove * 0.28;
                                        pore_band[band_idx] += -groove * 1.1 + ridge * 0.45;
                                    }
                                }
                                SkinDetailLayer::Tattoo {
                                    center,
                                    radius_m,
                                    color,
                                    opacity,
                                    seed: t_seed,
                                } => {
                                    let rel = p - Vec3::from_array(*center);
                                    let r = radius_m.max(1e-3);
                                    let d = rel.length() / r;
                                    if d < 1.0 {
                                        let env = (1.0 - d * d).powf(1.5);
                                        let ang = rel.y.atan2(rel.x);
                                        let band_p = (d * 6.0
                                            + (ang * 3.0 + (*t_seed as f32)).sin() * 0.45)
                                            .sin()
                                            * 0.5
                                            + 0.5;
                                        let ink = ((band_p - 0.45) / 0.25).clamp(0.0, 1.0)
                                            * env
                                            * opacity.clamp(0.0, 1.0);
                                        // Dermal ink mixes beneath epidermis (slight skin-tone attenuation).
                                        let ink_col =
                                            Vec3::from_array(*color) * (0.75 + 0.25 * base_rgb);
                                        col = col.lerp(ink_col, ink * 0.85);
                                    }
                                }
                                SkinDetailLayer::Makeup { .. } => {}
                            }
                        }

                        albedo_band[band_idx] = [
                            col.x.clamp(0.0, 1.0),
                            col.y.clamp(0.0, 1.0),
                            col.z.clamp(0.0, 1.0),
                        ];
                        ao_band[band_idx] = ao.clamp(0.0, 1.0);
                        rough_band[band_idx] = rough.clamp(0.22, 1.0);
                    }
                }
            });
        }
    });

    let normal_strength = PORE_NORMAL_STRENGTH;
    let mut normals = vec![[0.0_f32, 0.0, 1.0]; total];
    for py in 0..h {
        let ym = py.saturating_sub(1);
        let yp = (py + 1).min(h - 1);
        for px in 0..w {
            let xm = px.saturating_sub(1);
            let xp = (px + 1).min(w - 1);
            let dhdx = (pore_height[py * w + xp] - pore_height[py * w + xm]).clamp(-0.35, 0.35)
                * normal_strength;
            let dhdy = (pore_height[yp * w + px] - pore_height[ym * w + px]).clamp(-0.35, 0.35)
                * normal_strength;
            let n = Vec3::new(-dhdx, -dhdy, 1.0).normalize();
            normals[py * w + px] = n.to_array();
        }
    }

    make_planes(
        size,
        normal_strength,
        base_color,
        normals,
        occlusion,
        roughness,
        metallic,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn rasterize_uv_triangle(
    w: usize,
    h: usize,
    uv: [Vec2; 3],
    pos: [Vec3; 3],
    geo_ao: [f32; 3],
    tag: u8,
    uv_pos: &mut [Vec3],
    uv_mask: &mut [u8],
    uv_geo_ao: &mut [f32],
) {
    let wf = w as f32;
    let hf = h as f32;
    let s0 = Vec2::new(uv[0].x * wf, uv[0].y * hf);
    let s1 = Vec2::new(uv[1].x * wf, uv[1].y * hf);
    let s2 = Vec2::new(uv[2].x * wf, uv[2].y * hf);

    let min_x = s0.x.min(s1.x).min(s2.x).floor().max(0.0) as usize;
    let max_x = (s0.x.max(s1.x).max(s2.x).ceil() as usize).min(w.saturating_sub(1));
    let min_y = s0.y.min(s1.y).min(s2.y).floor().max(0.0) as usize;
    let max_y = (s0.y.max(s1.y).max(s2.y).ceil() as usize).min(h.saturating_sub(1));

    let area = edge_fn(s0, s1, s2);
    if area.abs() < 1e-6 {
        return;
    }
    let inv_area = 1.0 / area;

    for py in min_y..=max_y {
        let fy = py as f32 + 0.5;
        for px in min_x..=max_x {
            let p = Vec2::new(px as f32 + 0.5, fy);
            let w0 = edge_fn(s1, s2, p) * inv_area;
            let w1 = edge_fn(s2, s0, p) * inv_area;
            let w2 = edge_fn(s0, s1, p) * inv_area;
            if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                let idx = py * w + px;
                uv_pos[idx] = pos[0] * w0 + pos[1] * w1 + pos[2] * w2;
                uv_geo_ao[idx] = geo_ao[0] * w0 + geo_ao[1] * w1 + geo_ao[2] * w2;
                uv_mask[idx] = tag;
            }
        }
    }
}

#[inline]
fn edge_fn(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (c.x - a.x) * (b.y - a.y) - (c.y - a.y) * (b.x - a.x)
}

fn dilate_uv_field(
    w: usize,
    h: usize,
    passes: usize,
    pos: &mut [Vec3],
    mask: &mut [u8],
    geo_ao: &mut [f32],
) {
    let mut next_pos = pos.to_vec();
    let mut next_mask = mask.to_vec();
    let mut next_ao = geo_ao.to_vec();
    for _ in 0..passes {
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if mask[idx] != 0 {
                    continue;
                }
                let mut sum = Vec3::ZERO;
                let mut ao_sum = 0.0_f32;
                let mut count = 0u32;
                let mut found_tag = 0u8;
                for (dx, dy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                        let nidx = ny as usize * w + nx as usize;
                        if mask[nidx] != 0 {
                            sum += pos[nidx];
                            ao_sum += geo_ao[nidx];
                            found_tag = mask[nidx];
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    let inv = 1.0 / (count as f32);
                    next_pos[idx] = sum * inv;
                    next_ao[idx] = ao_sum * inv;
                    next_mask[idx] = found_tag;
                }
            }
        }
        pos.copy_from_slice(&next_pos);
        mask.copy_from_slice(&next_mask);
        geo_ao.copy_from_slice(&next_ao);
    }
}

#[inline]
pub(crate) fn hash2(ix: i32, iy: i32) -> f32 {
    let mut n = (ix.wrapping_mul(374_761_393)).wrapping_add(iy.wrapping_mul(668_265_263)) as u32;
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) as f32) / (u32::MAX as f32)
}

#[inline]
#[allow(clippy::many_single_char_names)]
pub(crate) fn value_noise_2d(p: Vec2) -> f32 {
    let fl = p.floor();
    let f = p - fl;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let ix = fl.x as i32;
    let iy = fl.y as i32;
    let a = hash2(ix, iy);
    let b = hash2(ix + 1, iy);
    let c = hash2(ix, iy + 1);
    let d = hash2(ix + 1, iy + 1);
    (a + (b - a) * u.x) + ((c - a) + (a - b - c + d) * u.x) * u.y
}

#[inline]
fn worley_f1(p: Vec2) -> f32 {
    let cell = p.floor();
    let frac = p - cell;
    let ix = cell.x as i32;
    let iy = cell.y as i32;
    let mut min_d2 = 9.0_f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let rx = hash2(ix + dx, iy + dy);
            let ry = hash2((ix + dx).wrapping_add(17), (iy + dy).wrapping_add(31));
            let diff = Vec2::new(dx as f32 + rx - frac.x, dy as f32 + ry - frac.y);
            min_d2 = min_d2.min(diff.length_squared());
        }
    }
    min_d2.sqrt()
}

#[inline]
pub(crate) fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical_pack() -> Option<BodyPack> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/people/canonical.bodypack");
        match std::fs::read(&path) {
            Ok(bytes) => {
                Some(ashlar_people::decode_body_pack(&bytes).expect("canonical.bodypack decodes"))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                println!("{} is not built; skipped", path.display());
                None
            }
            Err(err) => panic!("reading {}: {err}", path.display()),
        }
    }

    /// The canonical pack's lips meet at y = 0.661 on the midline (measured off the
    /// skin's vertices). The fixed fractions put the seam at 0.6619; the teeth centroid
    /// the pack calls `mouth_center` is at 0.6656, on the upper lip.
    #[test]
    fn canonical_pack_landmarks_match_the_fixed_fractions() {
        let Some(pack) = canonical_pack() else {
            return;
        };
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for q in &pack.mesh.quads {
            for &vi in q {
                let y = pack.mesh.positions[vi as usize].y;
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
        let span = (max_y - min_y).max(0.1);
        let fixed = FacialLandmarks::from_height_bounds(min_y, span);
        let packed = FacialLandmarks::from_pack(&pack, min_y, span);
        println!("fixed  {fixed:?}");
        println!("packed {packed:?}");
        for (name, a, b) in [
            ("eye_y", fixed.eye_y, packed.eye_y),
            ("eye_x", fixed.eye_x, packed.eye_x),
            ("eye_z", fixed.eye_z, packed.eye_z),
            ("brow_y", fixed.brow_y, packed.brow_y),
            ("nose_y", fixed.nose_y, packed.nose_y),
            ("mouth_y", fixed.mouth_y, packed.mouth_y),
            ("chin_y", fixed.chin_y, packed.chin_y),
        ] {
            assert!((a - b).abs() < 0.001, "{name}: fixed {a} against pack {b}");
        }
        assert!(
            (packed.mouth_y - 0.661).abs() < 0.0015,
            "lip seam at {}",
            packed.mouth_y
        );
    }

    /// The pores are drawn a few texels across at every map size, so the normal's tilt
    /// must not depend on the size either.
    #[test]
    fn pore_normals_tilt_the_same_at_every_map_size() {
        let pack = ashlar_people::build_synthetic_pack();
        let app = AppearanceSpec::default();
        let tilt = |size: u32| {
            let cache = CanonicalSkinCache::build_for_pack(&pack, size);
            let planes =
                generate_skin_planes_cached(&cache, &app, None, &SkinBakeOptions::default(), 7);
            assert_eq!(planes.normal_strength, PORE_NORMAL_STRENGTH);
            let covered: Vec<f32> = planes
                .normal
                .iter()
                .map(|n| n[0].hypot(n[1]))
                .filter(|t| *t > 1e-4)
                .collect();
            covered.iter().sum::<f32>() / covered.len().max(1) as f32
        };
        let reference = tilt(1024);
        for size in [256, 2048] {
            let t = tilt(size);
            println!("mean tilt {size}: {t}, 1024: {reference}");
            assert!(
                (t / reference - 1.0).abs() < 0.25,
                "tilt {size} {t} against 1024 {reference}"
            );
        }
    }
}
