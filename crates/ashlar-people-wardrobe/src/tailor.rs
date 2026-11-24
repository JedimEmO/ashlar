//! Parametric anatomical tailoring, sculpted multi-lame armour, boots, belts,
//! and cloth-simulated cloak / skirt / tabard geometry builders.
//!
//! Every piece measures the character's actual deformed canonical body contour
//! and fitted skeleton landmarks so garments and armour adapt seamlessly across
//! height, sex, weight, muscle, shoulder, and hip variations without wetsuit
//! shrink-wrapping or paper-thin open gaps.

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use ashlar_people::{
    BakedMesh, BodyRegion, BodyRegionMask, CanonicalMesh, FittedSkeleton, MaterialBinding,
    MaterialParam, PbrFallback, compute_mikktspace_tangents, compute_smooth_normals,
    normalize_weights,
};
use glam::{FloatExt, Vec2, Vec3};

pub use crate::footwear::{BootPattern, build_footwear};

use crate::cloth::{ClothBoneCollider, ClothSimData, ClothSimParams};

/// Built equipment output containing one or more skinned meshes plus optional
/// live cloth simulation metadata for draped/flowing pieces.
#[derive(Clone, Debug, Default)]
pub struct TailoredOutput {
    /// Skinned meshes ready to attach to the character's skeleton.
    pub meshes: Vec<BakedMesh>,
    /// Optional cloth simulation data (matched by `mesh_name`) for flowing parts.
    pub cloth: Vec<ClothSimData>,
}

/// Precomputed anatomical contour measurements extracted from a character's
/// deformed canonical body and fitted skeleton.
pub struct BodyProfile<'a> {
    /// Canonical mesh topology, regions, and skinning weights.
    pub canonical: &'a CanonicalMesh,
    /// Deformed character vertex positions in world metres (grounded at `y = 0`).
    pub deformed: &'a [Vec3],
    /// Fitted character skeleton.
    pub skeleton: &'a FittedSkeleton,
    /// Smooth deformed vertex normals.
    pub def_normals: Vec<Vec3>,
    /// Minimum body Y coordinate.
    pub min_y: f32,
    /// Maximum body Y coordinate.
    pub max_y: f32,
    /// Total standing height (`max_y - min_y`).
    pub height: f32,
    /// Torso radial lookup grid: `TORSO_Y_BINS × TORSO_ANG_BINS` storing max radial
    /// distance from the torso spine axis `(0, y, spine_z)` in each bin.
    torso_radii: Vec<f32>,
    torso_z_center: Vec<f32>,
    convex_rx: [f32; TORSO_Y_BINS],
    convex_rz_f: [f32; TORSO_Y_BINS],
    convex_rz_b: [f32; TORSO_Y_BINS],
    torso_y_lo: f32,
    torso_y_hi: f32,
    /// Combined pelvis + both-thighs outer envelope from knee (`lower_y_lo`) to waist (`lower_y_hi`)
    /// so skirts, coattails, and waist tabards start strictly outside the actual deformed thighs!
    lower_rx: [f32; LOWER_Y_BINS],
    lower_rz_f: [f32; LOWER_Y_BINS],
    lower_rz_b: [f32; LOWER_Y_BINS],
    lower_zc: [f32; LOWER_Y_BINS],
    lower_y_lo: f32,
    lower_y_hi: f32,
}

const TORSO_Y_BINS: usize = 36;
const TORSO_ANG_BINS: usize = 36;
const LOWER_Y_BINS: usize = 24;

impl<'a> BodyProfile<'a> {
    /// Measure a character's deformed body contours once before tailoring all slots.
    #[allow(clippy::too_many_lines)]
    pub fn build(
        canonical: &'a CanonicalMesh,
        deformed: &'a [Vec3],
        skeleton: &'a FittedSkeleton,
    ) -> Self {
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut tris = Vec::with_capacity(canonical.quads.len() * 6);
        for &q in &canonical.quads {
            tris.extend_from_slice(&[q[0], q[1], q[2]]);
            if q[2] != q[3] {
                tris.extend_from_slice(&[q[0], q[2], q[3]]);
            }
            for &vi in &q {
                if let Some(&p) = deformed.get(vi as usize) {
                    min_y = min_y.min(p.y);
                    max_y = max_y.max(p.y);
                }
            }
        }
        let height = (max_y - min_y).max(0.1);
        let def_normals = compute_smooth_normals(deformed, &tris);

        // Measure torso + pelvis radial contour from crotch/hip up to base of neck.
        let torso_y_lo = min_y + 0.44 * height;
        let torso_y_hi = min_y + 0.85 * height;
        let mut z_sum = [0.0_f32; TORSO_Y_BINS];
        let mut z_cnt = [0u32; TORSO_Y_BINS];
        let torso_mask = BodyRegionMask::TORSO.union(BodyRegion::Pelvis.bit());

        // Pass 1: find average torso Z spine center at each height slice.
        let mut torso_verts = vec![false; deformed.len()];
        for (q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
            if !torso_mask.contains(r) {
                continue;
            }
            for &vi in q {
                torso_verts[vi as usize] = true;
            }
        }
        for (vi, &is_t) in torso_verts.iter().enumerate() {
            if !is_t {
                continue;
            }
            let p = deformed[vi];
            if p.y < torso_y_lo || p.y > torso_y_hi {
                continue;
            }
            let by = (((p.y - torso_y_lo) / (torso_y_hi - torso_y_lo))
                * (TORSO_Y_BINS as f32 - 1.0))
                .round()
                .clamp(0.0, (TORSO_Y_BINS - 1) as f32) as usize;
            z_sum[by] += p.z;
            z_cnt[by] += 1;
        }
        let mut torso_z_center = vec![0.0_f32; TORSO_Y_BINS];
        for i in 0..TORSO_Y_BINS {
            if z_cnt[i] > 0 {
                torso_z_center[i] = z_sum[i] / (z_cnt[i] as f32);
            }
        }
        // Fill any empty bins from nearest populated slice.
        for i in 1..TORSO_Y_BINS {
            if z_cnt[i] == 0 {
                torso_z_center[i] = torso_z_center[i - 1];
            }
        }
        for i in (0..TORSO_Y_BINS - 1).rev() {
            if z_cnt[i] == 0 {
                torso_z_center[i] = torso_z_center[i + 1];
            }
        }

        // Pass 2: record max radial distance in each (y, angle) bin.
        let mut torso_radii = vec![0.0_f32; TORSO_Y_BINS * TORSO_ANG_BINS];
        for (vi, &is_t) in torso_verts.iter().enumerate() {
            if !is_t {
                continue;
            }
            let p = deformed[vi];
            if p.y < torso_y_lo || p.y > torso_y_hi {
                continue;
            }
            let by = (((p.y - torso_y_lo) / (torso_y_hi - torso_y_lo))
                * (TORSO_Y_BINS as f32 - 1.0))
                .round()
                .clamp(0.0, (TORSO_Y_BINS - 1) as f32) as usize;
            let dz = p.z - torso_z_center[by];
            let r = (p.x * p.x + dz * dz).sqrt();
            let ang = p.x.atan2(dz).rem_euclid(TAU);
            let ba = ((ang / TAU) * (TORSO_ANG_BINS as f32)).floor() as usize % TORSO_ANG_BINS;
            // Spread to adjacent bin to guarantee zero holes in sparse synthetic packs.
            for dy in -1i32..=1 {
                let yy = (by as i32 + dy).clamp(0, (TORSO_Y_BINS - 1) as i32) as usize;
                let w = if dy == 0 { 1.0 } else { 0.94 };
                let slot = yy * TORSO_ANG_BINS + ba;
                torso_radii[slot] = torso_radii[slot].max(r * w);
            }
        }

        // Fill empty angular bins and gently smooth circumferentially.
        for by in 0..TORSO_Y_BINS {
            let mut avg = 0.0_f32;
            let mut cnt = 0u32;
            for ba in 0..TORSO_ANG_BINS {
                let v = torso_radii[by * TORSO_ANG_BINS + ba];
                if v > 0.01 {
                    avg += v;
                    cnt += 1;
                }
            }
            let fallback = if cnt > 0 {
                avg / cnt as f32
            } else {
                0.14 * (height / 1.75)
            };
            for ba in 0..TORSO_ANG_BINS {
                let slot = by * TORSO_ANG_BINS + ba;
                if torso_radii[slot] < 0.02 {
                    torso_radii[slot] = fallback;
                }
            }
        }
        // Smooth torso profile slightly so belts, skirts, and cuirasses never jiggle on individual mesh ribs.
        let mut smoothed = torso_radii.clone();
        for _ in 0..2 {
            for by in 0..TORSO_Y_BINS {
                let ym = by.saturating_sub(1);
                let yp = (by + 1).min(TORSO_Y_BINS - 1);
                for ba in 0..TORSO_ANG_BINS {
                    let am = (ba + TORSO_ANG_BINS - 1) % TORSO_ANG_BINS;
                    let ap = (ba + 1) % TORSO_ANG_BINS;
                    let c = torso_radii[by * TORSO_ANG_BINS + ba];
                    let avg_n = (torso_radii[by * TORSO_ANG_BINS + am]
                        + torso_radii[by * TORSO_ANG_BINS + ap]
                        + torso_radii[ym * TORSO_ANG_BINS + ba]
                        + torso_radii[yp * TORSO_ANG_BINS + ba])
                        * 0.25;
                    // Never shrink inside the actual body; keep smooth outer envelope!
                    smoothed[by * TORSO_ANG_BINS + ba] = c.max(c * 0.55 + avg_n * 0.45);
                }
            }
            torso_radii.copy_from_slice(&smoothed);
        }

        // Precompute smooth vertically-convex torso ellipse envelope (eliminates sharp
        // under-bust ledges on breastplates & leather cuirasses while preserving exact fit).
        let mut convex_rx = [0.10_f32; TORSO_Y_BINS];
        let mut convex_rz_f = [0.08_f32; TORSO_Y_BINS];
        let mut convex_rz_b = [0.08_f32; TORSO_Y_BINS];
        for by in 0..TORSO_Y_BINS {
            let mut max_x = 0.08_f32;
            let mut max_f = 0.06_f32;
            let mut max_b = 0.06_f32;
            for ba in 0..TORSO_ANG_BINS {
                let ang = (ba as f32 + 0.5) / (TORSO_ANG_BINS as f32) * TAU;
                let r = torso_radii[by * TORSO_ANG_BINS + ba];
                let (sn, cs) = ang.sin_cos();
                max_x = max_x.max((sn * r).abs());
                if cs >= 0.0 {
                    max_f = max_f.max(cs * r);
                } else {
                    max_b = max_b.max((-cs) * r);
                }
            }
            convex_rx[by] = max_x;
            convex_rz_f[by] = max_f;
            convex_rz_b[by] = max_b;
        }
        // 16 passes of vertical outer-envelope smoothing so forged steel breastplates
        // arch in a graceful historical curve from chest down to waist (zero sharp ledge!).
        for _ in 0..16 {
            let prev_x = convex_rx;
            let prev_f = convex_rz_f;
            let prev_b = convex_rz_b;
            for by in 1..(TORSO_Y_BINS - 1) {
                let ax = f32::midpoint(prev_x[by - 1], prev_x[by + 1]);
                let af = f32::midpoint(prev_f[by - 1], prev_f[by + 1]);
                let ab = f32::midpoint(prev_b[by - 1], prev_b[by + 1]);
                convex_rx[by] = prev_x[by].max(prev_x[by] * 0.45 + ax * 0.55);
                convex_rz_f[by] = prev_f[by].max(prev_f[by] * 0.25 + af * 0.75);
                convex_rz_b[by] = prev_b[by].max(prev_b[by] * 0.45 + ab * 0.55);
            }
        }

        // Measure combined pelvis + both-thighs outer envelope from knee up to waist so
        // skirts, coattails, and waist tabards ALWAYS clear the deformed thighs & trousers!
        let lower_y_lo = min_y + 0.22 * height;
        let lower_y_hi = min_y + 0.58 * height;
        let mut lower_rx = [0.12_f32 * (height / 1.75); LOWER_Y_BINS];
        let mut lower_rz_f = [0.08_f32 * (height / 1.75); LOWER_Y_BINS];
        let mut lower_rz_b = [0.08_f32 * (height / 1.75); LOWER_Y_BINS];
        let mut lz_sum = [0.0_f32; LOWER_Y_BINS];
        let mut lz_cnt = [0u32; LOWER_Y_BINS];
        let lower_mask = BodyRegion::Pelvis
            .bit()
            .union(BodyRegionMask::UPPER_LEGS)
            .union(BodyRegion::Abdomen.bit());
        let mut lower_verts = vec![false; deformed.len()];
        for (q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
            if lower_mask.contains(r) {
                for &vi in q {
                    lower_verts[vi as usize] = true;
                }
            }
        }
        for (vi, &is_l) in lower_verts.iter().enumerate() {
            if !is_l {
                continue;
            }
            let p = deformed[vi];
            if p.y < lower_y_lo || p.y > lower_y_hi {
                continue;
            }
            let by = (((p.y - lower_y_lo) / (lower_y_hi - lower_y_lo))
                * (LOWER_Y_BINS as f32 - 1.0))
                .round()
                .clamp(0.0, (LOWER_Y_BINS - 1) as f32) as usize;
            lz_sum[by] += p.z;
            lz_cnt[by] += 1;
        }
        let mut lower_zc = [0.0_f32; LOWER_Y_BINS];
        for i in 0..LOWER_Y_BINS {
            if lz_cnt[i] > 0 {
                lower_zc[i] = lz_sum[i] / (lz_cnt[i] as f32);
            }
        }
        for i in 1..LOWER_Y_BINS {
            if lz_cnt[i] == 0 {
                lower_zc[i] = lower_zc[i - 1];
            }
        }
        for i in (0..LOWER_Y_BINS - 1).rev() {
            if lz_cnt[i] == 0 {
                lower_zc[i] = lower_zc[i + 1];
            }
        }
        for (vi, &is_l) in lower_verts.iter().enumerate() {
            if !is_l {
                continue;
            }
            let p = deformed[vi];
            if p.y < lower_y_lo || p.y > lower_y_hi {
                continue;
            }
            let by = (((p.y - lower_y_lo) / (lower_y_hi - lower_y_lo))
                * (LOWER_Y_BINS as f32 - 1.0))
                .round()
                .clamp(0.0, (LOWER_Y_BINS - 1) as f32) as usize;
            let dz = p.z - lower_zc[by];
            for dy in -1i32..=1 {
                let yy = (by as i32 + dy).clamp(0, (LOWER_Y_BINS - 1) as i32) as usize;
                lower_rx[yy] = lower_rx[yy].max(p.x.abs());
                if dz >= 0.0 {
                    lower_rz_f[yy] = lower_rz_f[yy].max(dz);
                } else {
                    lower_rz_b[yy] = lower_rz_b[yy].max(-dz);
                }
            }
        }
        // Smooth lower hull outward so skirts drape in a clean A-line over hips & thighs.
        for _ in 0..4 {
            let px = lower_rx;
            let pf = lower_rz_f;
            let pb = lower_rz_b;
            for by in 1..(LOWER_Y_BINS - 1) {
                lower_rx[by] = px[by].max(f32::midpoint(px[by - 1], px[by + 1]));
                lower_rz_f[by] = pf[by].max(f32::midpoint(pf[by - 1], pf[by + 1]));
                lower_rz_b[by] = pb[by].max(f32::midpoint(pb[by - 1], pb[by + 1]));
            }
        }

        Self {
            canonical,
            deformed,
            skeleton,
            def_normals,
            min_y,
            max_y,
            height,
            torso_radii,
            torso_z_center,
            convex_rx,
            convex_rz_f,
            convex_rz_b,
            torso_y_lo,
            torso_y_hi,
            lower_rx,
            lower_rz_f,
            lower_rz_b,
            lower_zc,
            lower_y_lo,
            lower_y_hi,
        }
    }

    /// Look up a bone index using canonical aliases.
    pub fn bone(&self, names: &[&str]) -> u16 {
        self.skeleton.find_any_bone(names).unwrap_or(0)
    }

    /// Look up a bone's world position or fall back to a height-scaled default.
    pub fn bone_pos(&self, names: &[&str], fallback_norm: Vec3) -> Vec3 {
        if let Some(idx) = self.skeleton.find_any_bone(names)
            && let Some(b) = self.skeleton.bones.get(idx as usize)
        {
            return b.world_position;
        }
        Vec3::new(
            fallback_norm.x * self.height,
            self.min_y + fallback_norm.y * self.height,
            fallback_norm.z * self.height,
        )
    }

    /// Sample the smooth deformed torso outer surface point at `(y, theta)` where
    /// `theta = 0` is straight forward (`+Z`), `PI/2` is left (`+X`), `PI` is back (`-Z`).
    pub fn torso_point(&self, y: f32, theta: f32, clearance: f32) -> (Vec3, Vec3) {
        let fy = ((y - self.torso_y_lo) / (self.torso_y_hi - self.torso_y_lo)).clamp(0.0, 1.0)
            * (TORSO_Y_BINS as f32 - 1.0);
        let y0 = (fy.floor() as usize).min(TORSO_Y_BINS - 1);
        let y1 = (y0 + 1).min(TORSO_Y_BINS - 1);
        let ty = fy - (y0 as f32);

        let fa = (theta.rem_euclid(TAU) / TAU) * (TORSO_ANG_BINS as f32);
        let a0 = (fa.floor() as usize) % TORSO_ANG_BINS;
        let a1 = (a0 + 1) % TORSO_ANG_BINS;
        let ta = fa - fa.floor();

        let r00 = self.torso_radii[y0 * TORSO_ANG_BINS + a0];
        let r10 = self.torso_radii[y0 * TORSO_ANG_BINS + a1];
        let r01 = self.torso_radii[y1 * TORSO_ANG_BINS + a0];
        let r11 = self.torso_radii[y1 * TORSO_ANG_BINS + a1];
        let r0 = r00 + (r10 - r00) * ta;
        let r1 = r01 + (r11 - r01) * ta;
        let r = r0 + (r1 - r0) * ty + clearance;

        let zc = self.torso_z_center[y0] + (self.torso_z_center[y1] - self.torso_z_center[y0]) * ty;
        let (sn, cs) = theta.sin_cos();
        let dir = Vec3::new(sn, 0.0, cs);
        (Vec3::new(sn * r, y, zc + cs * r), dir)
    }

    /// Sample a smooth convex elliptical torso hull at `(y, theta)` that bridges
    /// cleanly across pectoral valleys and ribs (ideal for forged breastplates,
    /// leather belts, structured jacket chests, and non-clipping skirts).
    pub fn torso_convex_point(&self, y: f32, theta: f32, clearance: f32) -> (Vec3, Vec3) {
        let fy = ((y - self.torso_y_lo) / (self.torso_y_hi - self.torso_y_lo)).clamp(0.0, 1.0)
            * (TORSO_Y_BINS as f32 - 1.0);
        let y0 = (fy.floor() as usize).min(TORSO_Y_BINS - 1);
        let y1 = (y0 + 1).min(TORSO_Y_BINS - 1);
        let ty = fy - (y0 as f32);

        let rx = self.convex_rx[y0].lerp(self.convex_rx[y1], ty) + clearance;
        let rz_f = self.convex_rz_f[y0].lerp(self.convex_rz_f[y1], ty) + clearance;
        let rz_b = self.convex_rz_b[y0].lerp(self.convex_rz_b[y1], ty) + clearance;
        let zc = self.torso_z_center[y0].lerp(self.torso_z_center[y1], ty);

        let (sn, cs) = theta.sin_cos();
        let rz = if cs >= 0.0 { rz_f } else { rz_b };
        let dir = Vec3::new(sn, 0.0, cs);
        (Vec3::new(sn * rx, y, zc + cs * rz), dir)
    }

    /// Sample the smooth outer pelvis + both-thighs convex hull at `(y, theta)` down to
    /// the knees so skirts, coattails, and waist tabards NEVER clip through thighs or trousers!
    pub fn lower_convex_point(&self, y: f32, theta: f32, clearance: f32) -> (Vec3, Vec3) {
        let fy = ((y - self.lower_y_lo) / (self.lower_y_hi - self.lower_y_lo)).clamp(0.0, 1.0)
            * (LOWER_Y_BINS as f32 - 1.0);
        let y0 = (fy.floor() as usize).min(LOWER_Y_BINS - 1);
        let y1 = (y0 + 1).min(LOWER_Y_BINS - 1);
        let ty = fy - (y0 as f32);

        let rx = self.lower_rx[y0].lerp(self.lower_rx[y1], ty) + clearance;
        let rz_f = self.lower_rz_f[y0].lerp(self.lower_rz_f[y1], ty) + clearance;
        let rz_b = self.lower_rz_b[y0].lerp(self.lower_rz_b[y1], ty) + clearance;
        let zc = self.lower_zc[y0].lerp(self.lower_zc[y1], ty);

        let (sn, cs) = theta.sin_cos();
        let rz = if cs >= 0.0 { rz_f } else { rz_b };
        let dir = Vec3::new(sn, 0.0, cs);
        (Vec3::new(sn * rx, y, zc + cs * rz), dir)
    }

    /// Sample a smooth historical breastplate arch from `waist_y` up to `collar_y`
    /// that strictly encloses the deformed torso without forming a sharp under-bust ledge.
    pub fn cuirass_arch_point(
        &self,
        y: f32,
        theta: f32,
        waist_y: f32,
        collar_y: f32,
        clearance: f32,
        steel_keel: bool,
    ) -> (Vec3, Vec3) {
        let scale = self.height / 1.75;
        let v = ((y - waist_y) / (collar_y - waist_y).max(0.08)).clamp(0.0, 1.0);
        let (raw_pt, dir) =
            self.torso_convex_point(y.clamp(self.torso_y_lo, self.torso_y_hi), theta, clearance);

        // Measure peak upper-chest front & back depth + waist depth to build a sweeping Gothic arch.
        let (waist_f, _) = self.torso_convex_point(waist_y, 0.0, clearance);
        let (collar_f, _) = self.torso_convex_point(collar_y, 0.0, clearance);
        let mut peak_front_z = waist_f.z.max(collar_f.z);
        for k in 1..=8 {
            let yy = waist_y.lerp(collar_y, (k as f32) / 9.0);
            let (fp, _) = self.torso_convex_point(yy, 0.0, clearance);
            peak_front_z = peak_front_z.max(fp.z);
        }
        // Smooth rounded dome from waist -> chest peak -> collar (no sharp shelf!)
        let arch_t = (v * PI).sin().max(0.0).powf(0.68);
        let smooth_front_z = waist_f.z.lerp(collar_f.z, v)
            + (peak_front_z - waist_f.z.lerp(collar_f.z, v)).max(0.0) * arch_t
            + (if steel_keel { 0.016 } else { 0.008 }) * scale * arch_t;

        let front = theta.cos().max(0.0);
        let keel = if steel_keel {
            front.powf(4.0) * arch_t * 0.018 * scale
        } else {
            0.0
        };
        // Lift front smoothly to the Gothic arch (never shrinking inside `raw_pt`!)
        let target_z = raw_pt
            .z
            .max(raw_pt.z.lerp(smooth_front_z, front.powf(1.2)) + keel);
        (Vec3::new(raw_pt.x, y, target_z), dir)
    }

    /// Compute the bounding box `(min, max)` of deformed vertices in `regions`.
    pub fn region_bounds(&self, regions: BodyRegionMask) -> Option<(Vec3, Vec3)> {
        let mut mn = Vec3::splat(f32::INFINITY);
        let mut mx = Vec3::splat(f32::NEG_INFINITY);
        let mut any = false;
        for (q, &r) in self
            .canonical
            .quads
            .iter()
            .zip(&self.canonical.face_regions)
        {
            if !regions.contains(r) {
                continue;
            }
            for &vi in q {
                if let Some(&p) = self.deformed.get(vi as usize) {
                    mn = mn.min(p);
                    mx = mx.max(p);
                    any = true;
                }
            }
        }
        any.then_some((mn, mx))
    }

    /// Measure the exact waist height (`y_waist`) directly from pelvis & spine landmarks.
    pub fn waist_y(&self) -> f32 {
        let pelvis = self.bone_pos(&["pelvis", "hips"], Vec3::new(0.0, 0.52, 0.0));
        let spine1 = self.bone_pos(&["spine_01", "spine"], Vec3::new(0.0, 0.60, 0.0));
        pelvis.y.lerp(spine1.y, 0.45).clamp(
            self.min_y + 0.51 * self.height,
            self.min_y + 0.60 * self.height,
        )
    }

    /// Measure the base-of-neck collar height.
    pub fn collar_y(&self) -> f32 {
        let neck = self.bone_pos(&["neck_01", "neck"], Vec3::new(0.0, 0.83, 0.0));
        (neck.y - 0.014 * (self.height / 1.75)).clamp(
            self.min_y + 0.78 * self.height,
            self.min_y + 0.85 * self.height,
        )
    }
}

/// Elliptical cutting block measured at a horizontal cut through the cage.
pub(crate) struct Section {
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) center_z: f32,
    pub(crate) depth: f32,
}

impl Section {
    pub(crate) fn measure(profile: &BodyProfile<'_>, y: f32) -> Self {
        Self::from_regions(profile, y, BodyRegionMask::TORSO.with(BodyRegion::Pelvis))
    }
    pub(crate) fn from_regions(profile: &BodyProfile<'_>, y: f32, mask: BodyRegionMask) -> Self {
        let mut width = 0.0_f32;
        let mut front = f32::NEG_INFINITY;
        let mut back = f32::INFINITY;
        for (&quad, &region) in profile
            .canonical
            .quads
            .iter()
            .zip(&profile.canonical.face_regions)
        {
            if !mask.contains(region) {
                continue;
            }
            let points = quad.map(|i| profile.deformed[i as usize]);
            for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                if (a.y <= y && b.y > y) || (b.y <= y && a.y > y) {
                    let hit = a.lerp(*b, (y - a.y) / (b.y - a.y));
                    width = width.max(hit.x.abs());
                    front = front.max(hit.z);
                    back = back.min(hit.z);
                }
            }
        }
        if !front.is_finite() {
            width = profile.torso_convex_point(y, FRAC_PI_2, 0.0).0.x;
            front = profile.torso_convex_point(y, 0.0, 0.0).0.z;
            back = profile.torso_convex_point(y, PI, 0.0).0.z;
        }
        Self {
            y,
            width,
            center_z: f32::midpoint(front, back),
            depth: (front - back) * 0.5,
        }
    }

    pub(crate) fn point(&self, theta: f32, ease: f32) -> Vec3 {
        let (side, front) = theta.sin_cos();
        Vec3::new(
            side * (self.width + ease),
            self.y,
            self.center_z + front * (self.depth + ease),
        )
    }
}

/// Visual cut parameters for tailored upper torso garments (tunic, gambeson, noble doublet).
#[derive(Clone, Copy, Debug)]
pub struct TorsoTailorConfig {
    /// Radial ease above skin in metres (`0.009` linen, `0.015` padded gambeson).
    pub ease_m: f32,
    /// Sleeve reach fraction along arm (`0.22` short sleeve, `0.42` wrist long sleeve).
    pub sleeve_reach_frac: f32,
    /// Front neckline V-placket dip in metres (`0.0` standing collar, `0.045` V-neck).
    pub front_neck_dip_m: f32,
    /// Whether to add a raised 3D standing collar around the neck base.
    pub standing_collar_m: f32,
    /// Length of the flowing cloth-simulated lower skirt/coattails below waist in metres.
    pub skirt_length_m: f32,
    /// Outward radial flare of the lower skirt hem in metres.
    pub skirt_flare_m: f32,
    /// If true, cut higher at the front hips and sweep longer in back (noble doublet coattails).
    pub coattail_cut: bool,
    /// Number of vertical riding vents (2 = front/back, 4 = front/back/sides).
    pub vent_count: usize,
    /// Cloth physics profile for the lower skirt.
    pub cloth_params: ClothSimParams,
}

/// Build a complete tailored torso garment:
/// 1. Fitted upper body + sleeves with clean cylindrical garment UVs, Laplacian ease,
///    and inward-turned 7mm rolled cuffs/collar rims (zero hollow paper edges!).
/// 2. Optional 3D sculpted standing collar ring.
/// 3. Flowing split skirt / quilted tassets / coattails driven by live XPBD cloth sim!
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub fn build_tailored_torso(
    name: &str,
    profile: &BodyProfile<'_>,
    cfg: TorsoTailorConfig,
    material: MaterialBinding,
    collar_material: Option<MaterialBinding>,
) -> TailoredOutput {
    let mut out = TailoredOutput::default();
    let waist_y = profile.waist_y();
    let collar_y = profile.collar_y();
    let y_lo = waist_y - 0.015 * (profile.height / 1.75);
    let y_hi = collar_y + 0.016 * (profile.height / 1.75);
    let max_x = cfg.sleeve_reach_frac * profile.height;

    // 1. Extract deformed upper-body & sleeve shell with smooth neckline shaping.
    let (mut pos, mut uvs, mut idx, mut ji, mut jw, orig_ids) =
        extract_deformed_shell(profile, y_lo, y_hi, max_x, true, cfg.front_neck_dip_m);

    if pos.is_empty() || idx.is_empty() {
        return out;
    }

    // 2. Smooth interior drape (4 Laplacian passes) + convex tailored chest bridge
    //    so shirts & doublets drape like structured jackets instead of vacuum-sealed spandex!
    let base_skin_pos: Vec<Vec3> = orig_ids.iter().map(|&v| profile.deformed[v]).collect();
    let base_skin_n: Vec<Vec3> = orig_ids.iter().map(|&v| profile.def_normals[v]).collect();
    let shoulder_x_ref = 0.145 * profile.height;
    for i in 0..pos.len() {
        let t_up = ((pos[i].y - y_lo) / (y_hi - y_lo).max(0.05)).clamp(0.0, 1.0);
        let ease = cfg.ease_m * (0.95 + 0.25 * t_up);
        let mut p = base_skin_pos[i] + base_skin_n[i] * ease;
        // On torso interior (`|x| < shoulder_x`), softly bridge concave sternum/waist valleys
        if p.x.abs() < shoulder_x_ref * 0.92
            && p.y >= profile.torso_y_lo
            && p.y <= profile.torso_y_hi
        {
            let theta = p.x.atan2(p.z);
            let (hull_p, _) = profile.torso_convex_point(p.y, theta, ease * 0.85);
            let bridge_w =
                (1.0 - (p.x.abs() / (shoulder_x_ref * 0.92)).powi(2)).clamp(0.0, 1.0) * 0.42;
            let blended = p.lerp(hull_p, bridge_w);
            if (blended - base_skin_pos[i]).dot(base_skin_n[i])
                > (p - base_skin_pos[i]).dot(base_skin_n[i])
            {
                p = blended;
            }
        }
        pos[i] = p;
    }
    laplacian_smooth_interior(&mut pos, &idx, 4, 0.40);
    // Re-enforce minimum outward clearance so smoothing never shrinks back inside skin!
    for i in 0..pos.len() {
        let min_c = cfg.ease_m * 0.78;
        let d = (pos[i] - base_skin_pos[i]).dot(base_skin_n[i]);
        if d < min_c {
            pos[i] += base_skin_n[i] * (min_c - d);
        }
    }

    // 4. Add inward-turned 7mm rolled hem/collar thickness along ALL open boundary loops
    //    so collar & sleeve openings look solid & tailored with zero black hollow gaps!
    extrude_inward_hem_rim(&mut pos, &mut uvs, &mut idx, &mut ji, &mut jw, 0.007);

    let normals = compute_smooth_normals(&pos, &idx);
    let mut upper = BakedMesh {
        name: format!("{name}_upper"),
        positions: pos,
        normals,
        tangents: Vec::new(),
        uvs,
        indices: idx,
        joint_indices: ji,
        joint_weights: jw,
        morph_targets: Vec::new(),
        material: material.clone(),
    };

    let shoulder_x = 0.145 * profile.height;
    let arm_centers = [
        (-1.0, "upperarm_r", "lowerarm_r", "hand_r"),
        (1.0, "upperarm_l", "lowerarm_l", "hand_l"),
    ]
    .map(|(side, upper, lower, hand)| {
        [
            profile.bone_pos(&[upper], Vec3::new(side * 0.12, 0.81, 0.0)),
            profile.bone_pos(&[lower], Vec3::new(side * 0.23, 0.67, 0.0)),
            profile.bone_pos(&[hand], Vec3::new(side * 0.30, 0.61, 0.09)),
        ]
    });
    map_shell_uvs(
        &mut upper,
        |p| {
            if p.x.abs() <= shoulder_x {
                0
            } else if p.x < 0.0 {
                1
            } else {
                2
            }
        },
        |chart, p| {
            if chart == 0 {
                let center = profile.torso_convex_point(p.y, FRAC_PI_2, 0.0).0;
                let u = p.x.atan2(p.z - center.z) / TAU;
                let v = (1.0 - (p.y - y_lo) / (y_hi - y_lo)).clamp(0.0, 1.0);
                Vec2::new(u, v * 0.84 + 0.06)
            } else {
                let [shoulder, elbow, wrist] = arm_centers[chart - 1];
                let (start, end) = if p.x.abs() <= elbow.x.abs() {
                    (shoulder, elbow)
                } else {
                    (elbow, wrist)
                };
                let t = (p.x.abs() - start.x.abs()) / (end.x.abs() - start.x.abs()).max(0.001);
                let center = start.lerp(end, t.clamp(0.0, 1.0));
                let u = (p.z - center.z).atan2(p.y - center.y) / TAU;
                let v = (p.x.abs() - shoulder.x.abs()) / (max_x - shoulder.x.abs()).max(0.04);
                Vec2::new(u, v.clamp(0.0, 1.0))
            }
        },
    );
    out.meshes.push(upper);

    // 5. Optional sculpted 3D standing collar (double-walled ring hugging the neck cleanly).
    if cfg.standing_collar_m > 0.004 {
        let c_mat = collar_material.unwrap_or_else(|| material.clone());
        let collar = build_standing_collar(
            &format!("{name}_collar"),
            profile,
            collar_y - 0.006,
            cfg.standing_collar_m,
            cfg.ease_m + 0.005,
            c_mat,
        );
        out.meshes.push(collar);
    }

    // 6. Flowing cloth-simulated lower skirt / quilted tassets / split coattails!
    if cfg.skirt_length_m > 0.04 {
        let (skirt_mesh, skirt_cloth) = build_simulated_skirt(
            &format!("{name}_skirt"),
            profile,
            waist_y + 0.008,
            cfg,
            material,
        );
        out.meshes.push(skirt_mesh);
        out.cloth.push(skirt_cloth);
    }

    out
}

/// Build a thick double-walled standing collar cleanly circling the neck base.
#[allow(clippy::too_many_lines, clippy::similar_names)]
fn build_standing_collar(
    name: &str,
    profile: &BodyProfile<'_>,
    base_y: f32,
    collar_h: f32,
    clearance: f32,
    material: MaterialBinding,
) -> BakedMesh {
    let neck_bone = profile.bone(&["neck_01", "neck", "spine_03", "chest"]);
    let chest_bone = profile.bone(&["spine_03", "chest", "spine_02"]);
    let neck_pos = profile.bone_pos(&["neck_01", "neck"], Vec3::new(0.0, 0.83, 0.0));
    let scale = profile.height / 1.75;

    // Measure actual neck radius from deformed neck vertices around `base_y`.
    let mut r_sum = 0.0_f32;
    let mut r_cnt = 0u32;
    let mut z_sum = 0.0_f32;
    for (q, &r) in profile
        .canonical
        .quads
        .iter()
        .zip(&profile.canonical.face_regions)
    {
        if r != BodyRegion::Neck {
            continue;
        }
        for &vi in q {
            let p = profile.deformed[vi as usize];
            if (p.y - (base_y + collar_h * 0.4)).abs() < 0.045 * scale {
                z_sum += p.z;
                r_cnt += 1;
            }
        }
    }
    let zc = if r_cnt > 0 {
        z_sum / (r_cnt as f32)
    } else {
        neck_pos.z
    };
    let mut max_r = 0.056 * scale;
    for (q, &r) in profile
        .canonical
        .quads
        .iter()
        .zip(&profile.canonical.face_regions)
    {
        if r != BodyRegion::Neck {
            continue;
        }
        for &vi in q {
            let p = profile.deformed[vi as usize];
            if (p.y - (base_y + collar_h * 0.4)).abs() < 0.045 * scale {
                let rad = (p.x * p.x + (p.z - zc).powi(2)).sqrt();
                max_r = max_r.max(rad);
                r_sum += rad;
            }
        }
    }
    let _ = r_sum;
    let base_r = (max_r + clearance * 0.85).clamp(0.060 * scale, 0.105 * scale);
    let thick = 0.0065 * scale;

    // Open V-front gap (`theta` from `0.18` to `TAU - 0.18`) for authentic doublet/gambeson collar.
    let segs = 28usize;
    let profile_rings: &[(f32, f32, f32)] = &[
        // (y_frac, rad_off, v_uv)
        (0.0, 0.006 * scale, 0.12),
        (0.55, 0.003 * scale, 0.06),
        (1.0, 0.005 * scale, 0.02),
        (1.0, -thick, 0.02),
        (0.20, -thick, 0.10),
    ];

    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut ji = Vec::new();
    let mut jw = Vec::new();

    for &(yf, ro, vv) in profile_rings {
        for s in 0..=segs {
            let u = (s as f32) / (segs as f32);
            let theta = 0.24 + u * (TAU - 0.48);
            // Smoothly taper front V-lapel tips down toward collarbone (no blocky corners!)
            let end_taper = (u.min(1.0 - u) / 0.14).clamp(0.0, 1.0).powf(0.65);
            let front_dip =
                (1.0 - (theta.cos()).max(0.0) * 0.30).clamp(0.68, 1.0) * (0.28 + 0.72 * end_taper);
            let y = base_y + yf * collar_h * front_dip;
            let rad = base_r + ro + (1.0 - yf) * 0.010 * scale;
            let (sn, cs) = theta.sin_cos();
            positions.push(Vec3::new(sn * rad, y, zc + cs * rad));
            uvs.push(Vec2::new(u, vv));
            let w_neck = (yf * 0.65).clamp(0.15, 0.65);
            ji.push([chest_bone, neck_bone, 0, 0]);
            jw.push([1.0 - w_neck, w_neck, 0.0, 0.0]);
        }
    }

    let stride = (segs + 1) as u32;
    for r in 0..(profile_rings.len() - 1) {
        let r0 = (r as u32) * stride;
        let r1 = r0 + stride;
        for s in 0..segs as u32 {
            indices.extend_from_slice(&[
                r0 + s,
                r0 + s + 1,
                r1 + s + 1,
                r0 + s,
                r1 + s + 1,
                r1 + s,
            ]);
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    BakedMesh {
        name: name.into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices: ji,
        joint_weights: jw,
        morph_targets: Vec::new(),
        material,
    }
}

/// Build a flowing, pleated lower tunic skirt / quilted tassets / split doublet
/// coattails with smooth `pin_weight` transition into live XPBD cloth simulation!
#[allow(clippy::too_many_lines, clippy::similar_names)]
fn build_simulated_skirt(
    name: &str,
    profile: &BodyProfile<'_>,
    waist_y: f32,
    cfg: TorsoTailorConfig,
    material: MaterialBinding,
) -> (BakedMesh, ClothSimData) {
    let pelvis = profile.bone(&["pelvis", "hips"]);
    let thigh_l = profile.bone(&["thigh_l"]);
    let thigh_r = profile.bone(&["thigh_r"]);
    let scale = profile.height / 1.75;

    let panels = cfg.vent_count.clamp(2, 4);
    let segs_per_panel = if panels == 2 { 16usize } else { 9usize };
    let rows = 10usize;
    let gap_rad = 0.055_f32; // clean tailored riding slit between panels

    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut ji = Vec::new();
    let mut jw = Vec::new();
    let mut pin_weights = Vec::new();

    let panel_span = TAU / (panels as f32);
    for p_idx in 0..panels {
        let base_v = positions.len() as u32;
        let ang_start = (p_idx as f32) * panel_span + gap_rad * 0.5;
        let ang_end = ((p_idx + 1) as f32) * panel_span - gap_rad * 0.5;

        for r in 0..=rows {
            let v = (r as f32) / (rows as f32); // 0 = waist seam, 1 = bottom hem
            for s in 0..=segs_per_panel {
                let u_local = (s as f32) / (segs_per_panel as f32);
                let theta = ang_start + u_local * (ang_end - ang_start);

                // Coattail cut rises higher in front (`cos(theta) > 0`) and sweeps long in back!
                let len_mod = if cfg.coattail_cut {
                    let backness = (1.0 - theta.cos()) * 0.5; // 0 front, 1 back
                    0.56 + 0.62 * backness.powf(1.2)
                } else {
                    1.0
                };
                let y = waist_y - v * cfg.skirt_length_m * len_mod * scale;

                // Seamlessly connect row 0 to the exact waist contour under the belt, then
                // sweep gracefully downward in a smooth A-line over the hips & thighs (zero shelf!).
                let pleat = (theta * 8.0).sin() * 0.004 * v * scale;
                let flare = (cfg.skirt_flare_m + 0.008) * v.powf(1.15) * scale;
                let (waist_pt, _) =
                    profile.torso_convex_point(waist_y, theta, cfg.ease_m + 0.004 * scale);
                let (lower_pt, _) = profile.lower_convex_point(
                    y,
                    theta,
                    cfg.ease_m + 0.012 * scale + flare + pleat,
                );
                let blend = (v / 0.58).clamp(0.0, 1.0);
                let smooth_b = blend * blend * (3.0 - 2.0 * blend);
                let pt = Vec3::new(
                    waist_pt.x.lerp(lower_pt.x, smooth_b),
                    y,
                    waist_pt.z.lerp(lower_pt.z, smooth_b),
                );

                positions.push(pt);
                let u_global = theta / TAU;
                uvs.push(Vec2::new(u_global, 0.52 + v * 0.46));

                // Smooth pelvis -> thigh skinning weights for natural walking target guidance
                let thigh_w = (v * 0.45).clamp(0.0, 0.45);
                let leg_bone = if theta.sin() >= 0.0 { thigh_l } else { thigh_r };
                ji.push([pelvis, leg_bone, 0, 0]);
                jw.push([1.0 - thigh_w, thigh_w, 0.0, 0.0]);

                // Top 2 rings locked to waist/belt (`pin = 1.0`), smoothly transitioning to free cloth!
                let pin = if r <= 1 {
                    1.0
                } else if r == 2 {
                    0.72
                } else {
                    ((1.0 - v) * 0.58).powf(1.6).clamp(0.08, 0.52)
                };
                pin_weights.push(pin);
            }
        }

        let stride = (segs_per_panel + 1) as u32;
        for r in 0..rows as u32 {
            let r0 = base_v + r * stride;
            let r1 = r0 + stride;
            for s in 0..segs_per_panel as u32 {
                indices.extend_from_slice(&[
                    r0 + s,
                    r1 + s + 1,
                    r0 + s + 1,
                    r0 + s,
                    r1 + s,
                    r1 + s + 1,
                ]);
            }
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let mesh = BakedMesh {
        name: name.into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices: ji,
        joint_weights: jw,
        morph_targets: Vec::new(),
        material: material.with_param("double_sided", MaterialParam::Bool(true)),
    };
    let mut sim_params = cfg.cloth_params;
    sim_params.collision_margin_m = 0.005;
    let cloth = ClothSimData::from_mesh(&mesh, pin_weights, sim_params);
    (mesh, cloth)
}

/// Legwear ease and folds, measured in metres at 1.75 m stature.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TrouserPattern {
    /// Extra room around the outside of the thigh.
    pub thigh_ease_m: f32,
    /// Wearing ease down the calf, tapered into the boot.
    pub calf_ease_m: f32,
    /// Depth of bias folds at the knee and above a tucked boot.
    pub fold_depth_m: f32,
}

impl TrouserPattern {
    /// Narrow walking trousers.
    pub const fn straight() -> Self {
        Self {
            thigh_ease_m: 0.012,
            calf_ease_m: 0.008,
            fold_depth_m: 0.004,
        }
    }
    /// Full outer thigh with a gathered knee and fitted lower leg.
    pub const fn breeches() -> Self {
        Self {
            thigh_ease_m: 0.044,
            calf_ease_m: 0.004,
            fold_depth_m: 0.008,
        }
    }
}
impl Default for TrouserPattern {
    fn default() -> Self {
        Self::straight()
    }
}

/// Build tailored wool trousers or fuller riding breeches with smooth knee/thigh
/// ease, rolled waistband/cuffs, and clean per-leg cylindrical UVs.
#[allow(clippy::too_many_lines)]
pub fn build_tailored_trousers(
    name: &str,
    profile: &BodyProfile<'_>,
    breeches_ease: bool,
    tucked_in_boots: bool,
    material: MaterialBinding,
) -> BakedMesh {
    let cut = if breeches_ease {
        TrouserPattern::breeches()
    } else {
        TrouserPattern::straight()
    };
    cut.build(name, profile, tucked_in_boots, material)
}

impl TrouserPattern {
    /// Fit a pair of trousers to the current body and gather the lower leg when wearing boots.
    #[allow(clippy::too_many_lines)]
    pub fn build(
        self,
        name: &str,
        profile: &BodyProfile<'_>,
        tucked_in_boots: bool,
        material: MaterialBinding,
    ) -> BakedMesh {
        self.build_to_shaft(name, profile, tucked_in_boots.then_some(0.215), material)
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn build_to_shaft(
        self,
        name: &str,
        profile: &BodyProfile<'_>,
        shaft: Option<f32>,
        material: MaterialBinding,
    ) -> BakedMesh {
        let scale = profile.height / 1.75;
        let y_lo = profile.min_y
            + shaft.map_or(0.055, |height| (height - 0.05).max(0.035)) * profile.height;
        let y_hi = profile.waist_y() + 0.015 * (profile.height / 1.75);
        let max_x = 0.28 * profile.height;

        let (mut pos, mut uvs, mut idx, mut ji, mut jw, orig_ids) =
            extract_deformed_shell(profile, y_lo, y_hi, max_x, false, 0.0);

        if pos.is_empty() || idx.is_empty() {
            return BakedMesh {
                name: name.into(),
                positions: Vec::new(),
                normals: Vec::new(),
                tangents: Vec::new(),
                uvs: Vec::new(),
                indices: Vec::new(),
                joint_indices: Vec::new(),
                joint_weights: Vec::new(),
                morph_targets: Vec::new(),
                material: material.with_param("repeat_v", MaterialParam::Bool(true)),
            };
        }

        let base_skin_pos: Vec<Vec3> = orig_ids.iter().map(|&v| profile.deformed[v]).collect();
        let base_skin_n: Vec<Vec3> = orig_ids.iter().map(|&v| profile.def_normals[v]).collect();
        let knees =
            ["calf_r", "calf_l"].map(|joint| profile.bone_pos(&[joint], Vec3::new(0., 0.28, 0.02)));
        let hip_y = profile.waist_y() - 0.09 * scale;
        let begin = shaft.map_or(y_lo, |height| {
            profile.min_y + (height + 0.005) * profile.height
        });
        for i in 0..pos.len() {
            let p = base_skin_pos[i];
            let normal = base_skin_n[i];
            let knee = knees[usize::from(p.x >= 0.)];
            let leg = ((p.y - knee.y) / (hip_y - knee.y).max(0.05)).clamp(0., 1.);
            let outer = (0.55 + 0.45 * p.x.signum() * normal.x).clamp(0., 1.);
            let thigh = (leg.sqrt() * PI).sin().max(0.) * outer * self.thigh_ease_m.clamp(0., 0.09);
            let calf = (1. - ((p.y - knee.y) / (0.09 * scale)).clamp(0., 1.))
                * self.calf_ease_m.clamp(0., 0.05);
            let taper = ((p.y - begin) / (0.05 * scale)).clamp(0., 1.);
            let around = normal.z.atan2(normal.x * p.x.signum());
            let height = (p.y - knee.y) / scale;
            let fold_zone = (-((height / 0.072).powi(2))).exp()
                + 0.72 * (-(((p.y - begin) / (0.050 * scale)).powi(2))).exp();
            let fold = (0.5 + 0.5 * (87. * height + 2. * around.sin()).cos())
                * fold_zone
                * self.fold_depth_m.clamp(0., 0.020);
            let ease = scale * (0.006 + (thigh + calf + fold) * taper);
            pos[i] = p + normal * ease;
        }

        // Smooth cloth drape across groin/knees, then guarantee non-clipping clearance.
        laplacian_smooth_interior(&mut pos, &idx, 4, 0.42);
        for i in 0..pos.len() {
            let min_c = 0.0065;
            let d = (pos[i] - base_skin_pos[i]).dot(base_skin_n[i]);
            if d < min_c {
                pos[i] += base_skin_n[i] * (min_c - d);
            }
        }

        extrude_inward_hem_rim(&mut pos, &mut uvs, &mut idx, &mut ji, &mut jw, 0.006);

        let normals = compute_smooth_normals(&pos, &idx);
        let mut mesh = BakedMesh {
            name: name.into(),
            positions: pos,
            normals,
            tangents: Vec::new(),
            uvs,
            indices: idx,
            joint_indices: ji,
            joint_weights: jw,
            morph_targets: Vec::new(),
            material: material.with_param("repeat_v", MaterialParam::Bool(true)),
        };
        let leg_centers = [
            (-1.0, "foot_r", "calf_r", "thigh_r"),
            (1.0, "foot_l", "calf_l", "thigh_l"),
        ]
        .map(|(side, foot, calf, thigh)| {
            [
                profile.bone_pos(&[foot], Vec3::new(side * 0.10, 0.04, 0.0)),
                profile.bone_pos(&[calf], Vec3::new(side * 0.085, 0.28, 0.02)),
                profile.bone_pos(&[thigh], Vec3::new(side * 0.06, 0.50, 0.0)),
            ]
        });
        map_shell_uvs(
            &mut mesh,
            |p| usize::from(p.x >= 0.0),
            |side, p| {
                let [ankle, knee, hip] = leg_centers[side];
                let (start, end) = if p.y < knee.y {
                    (ankle, knee)
                } else {
                    (knee, hip)
                };
                let t = ((p.y - start.y) / (end.y - start.y).max(0.001)).clamp(0.0, 1.0);
                let center = start.lerp(end, t);
                let merge = ((hip.y - p.y) / (0.07 * profile.height)).clamp(0.0, 1.0);
                let u = (p.x - center.x * merge).atan2(p.z - center.z) / TAU;
                let v = (1.0 - (p.y - y_lo) / (y_hi - y_lo).max(0.1)).clamp(0.0, 1.0);
                Vec2::new(u, v * 1.8)
            },
        );
        mesh
    }
}

/// Build a thick 3D contoured leather waist belt, forged metallic front buckle,
/// and optional physically simulated hanging waist tabard / war-sash!
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub fn build_leather_belt(
    profile: &BodyProfile<'_>,
    under_clearance: f32,
    with_tabard: bool,
    leather_mat: MaterialBinding,
    buckle_mat: MaterialBinding,
    tabard_mat: Option<MaterialBinding>,
) -> TailoredOutput {
    build_belt_over_surface(
        profile,
        None,
        under_clearance,
        with_tabard,
        leather_mat,
        buckle_mat,
        tabard_mat,
    )
}

/// Fit the strap, buckle and top of the hanging tabard around a finished waist surface.
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::similar_names
)]
pub fn build_belt_over_surface(
    profile: &BodyProfile<'_>,
    support: Option<&BakedMesh>,
    under_clearance: f32,
    with_tabard: bool,
    leather_mat: MaterialBinding,
    buckle_mat: MaterialBinding,
    tabard_mat: Option<MaterialBinding>,
) -> TailoredOutput {
    build_belt_panels(
        profile,
        support,
        under_clearance,
        with_tabard,
        true,
        leather_mat,
        buckle_mat,
        tabard_mat,
    )
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::similar_names
)]
pub(crate) fn build_belt_panels(
    profile: &BodyProfile<'_>,
    support: Option<&BakedMesh>,
    under_clearance: f32,
    with_tabard: bool,
    back_panel: bool,
    leather_mat: MaterialBinding,
    buckle_mat: MaterialBinding,
    tabard_mat: Option<MaterialBinding>,
) -> TailoredOutput {
    let mut out = TailoredOutput::default();
    let pelvis = profile.bone(&["pelvis", "hips"]);
    let spine1 = profile.bone(&["spine_01", "spine"]);
    let scale = profile.height / 1.75;
    let belt_h = 0.048 * scale;
    let belt_t = 0.009 * scale;
    let base_c = under_clearance + 0.014 * scale;
    let segs = 36usize;
    let rigid_joint = support.and_then(|m| {
        let bone = m.joint_indices.first()?[0];
        m.joint_indices
            .iter()
            .zip(&m.joint_weights)
            .all(|(ids, weights)| ids[0] == bone && weights[0] >= 1.0 - f32::EPSILON)
            .then_some(bone)
    });
    // Seat a strap carried by a rigid cuirass above its lower lip, so it
    // follows the chest when the articulated skirt moves with the pelvis.
    let waist_y = profile.waist_y()
        + if rigid_joint.is_some() {
            belt_h * 0.55
        } else {
            0.004 * scale
        };
    // A long bell sleeve can cross belt height in bind pose. Exclude its arm
    // weights when finding the outer waist, keeping oversized bodices intact.
    let arms: Vec<_> = [
        "upperarm_l",
        "upperarm_r",
        "lowerarm_l",
        "lowerarm_r",
        "forearm_l",
        "forearm_r",
        "hand_l",
        "hand_r",
    ]
    .iter()
    .filter_map(|name| profile.skeleton.find_any_bone(&[name]))
    .collect();
    let fit = support.and_then(|mesh| {
        crate::band::BandFit::measure_where(
            mesh,
            waist_y - belt_h * 0.5,
            waist_y + belt_h * 0.5,
            segs,
            0.003 * scale,
            |i| {
                mesh.joint_indices[i]
                    .iter()
                    .zip(mesh.joint_weights[i])
                    .filter(|(id, _)| arms.contains(id))
                    .map(|(_, weight)| weight)
                    .sum::<f32>()
                    < 0.5
            },
        )
    });
    let (belt_joints, belt_weights) = if let Some(joint) = rigid_joint.filter(|_| fit.is_some()) {
        ([joint, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
    } else {
        ([pelvis, spine1, 0, 0], [0.65, 0.35, 0.0, 0.0])
    };
    let strap_point = |y, theta, offset| {
        fit.as_ref().map_or_else(
            || profile.torso_convex_point(y, theta, base_c + offset).0,
            |band| band.point(theta, y, offset),
        )
    };
    let cross_section: &[(f32, f32, f32)] = &[
        (-0.5, 0.0, 0.0),
        (-0.42, belt_t, 0.14),
        (0.42, belt_t, 0.86),
        (0.5, 0.0, 1.0),
        (-0.5, 0.0, 0.0),
    ];
    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();
    let mut ji = Vec::new();
    let mut jw = Vec::new();

    for &(yf, ro, vv) in cross_section {
        let y = waist_y + yf * belt_h;
        for s in 0..=segs {
            let u = (s as f32) / (segs as f32);
            let theta = PI + u * TAU;
            let pt = strap_point(y, theta, ro);
            pos.push(pt);
            uvs.push(Vec2::new(u * 2.5, vv));
            ji.push(belt_joints);
            jw.push(belt_weights);
        }
    }
    let stride = (segs + 1) as u32;
    for r in 0..(cross_section.len() - 1) as u32 {
        let r0 = r * stride;
        let r1 = r0 + stride;
        for s in 0..segs as u32 {
            idx.extend_from_slice(&[r0 + s, r0 + s + 1, r1 + s + 1, r0 + s, r1 + s + 1, r1 + s]);
        }
    }
    let normals = compute_smooth_normals(&pos, &idx);
    let tangents = compute_mikktspace_tangents(&pos, &normals, &uvs, &idx);
    out.meshes.push(BakedMesh {
        name: "leather_belt".into(),
        positions: pos,
        normals,
        tangents,
        uvs,
        indices: idx,
        joint_indices: ji,
        joint_weights: jw,
        morph_targets: Vec::new(),
        material: leather_mat,
    });

    // 2. Forged metallic buckle frame + prong centered on front waist.
    let front_pt = strap_point(waist_y, 0.0, belt_t + 0.004 * scale);
    let mut b_pos = Vec::new();
    let mut b_uvs = Vec::new();
    let mut b_idx = Vec::new();
    let bw = 0.032 * scale;
    let bh = 0.030 * scale;
    let bar = 0.0065 * scale;
    let bd = 0.0055 * scale;
    // Top, bottom, left, right buckle frame bars + center prong
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        front_pt + Vec3::new(0.0, bh - bar, 0.0),
        Vec3::new(bw, bar, bd),
    );
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        front_pt + Vec3::new(0.0, -bh + bar, 0.0),
        Vec3::new(bw, bar, bd),
    );
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        front_pt + Vec3::new(-bw + bar, 0.0, 0.0),
        Vec3::new(bar, bh, bd),
    );
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        front_pt + Vec3::new(bw - bar, 0.0, 0.0),
        Vec3::new(bar, bh, bd),
    );
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        front_pt + Vec3::new(0.0, 0.0, bd * 0.4),
        Vec3::new(bw * 0.72, bar * 0.42, bd * 0.55),
    );
    let bn = compute_smooth_normals(&b_pos, &b_idx);
    let bt = compute_mikktspace_tangents(&b_pos, &bn, &b_uvs, &b_idx);
    let bv = b_pos.len();
    out.meshes.push(BakedMesh {
        name: "belt_buckle".into(),
        positions: b_pos,
        normals: bn,
        tangents: bt,
        uvs: b_uvs,
        indices: b_idx,
        joint_indices: vec![belt_joints; bv],
        joint_weights: vec![belt_weights; bv],
        morph_targets: Vec::new(),
        material: buckle_mat,
    });

    // 3. Optional cloth-simulated hanging front + back waist tabard banner!
    if with_tabard && let Some(t_mat) = tabard_mat {
        let (tab_mesh, tab_cloth) = build_simulated_tabard(
            profile,
            waist_y - belt_h * 0.35,
            base_c + belt_t + 0.006 * scale,
            t_mat,
            fit.as_ref(),
            (belt_joints, belt_weights),
            back_panel,
        );
        out.meshes.push(tab_mesh);
        out.cloth.push(tab_cloth);
    }

    out
}

/// Build a hanging front & back embroidered cloth waist tabard driven by live XPBD cloth sim.
#[allow(clippy::similar_names)]
fn build_simulated_tabard(
    profile: &BodyProfile<'_>,
    top_y: f32,
    clearance: f32,
    material: MaterialBinding,
    fit: Option<&crate::band::BandFit>,
    mount: ([u16; 4], [f32; 4]),
    back_panel: bool,
) -> (BakedMesh, ClothSimData) {
    let pelvis = profile.bone(&["pelvis", "hips"]);
    let scale = profile.height / 1.75;
    let tab_len = 0.44 * scale;
    let cols = 18usize;
    let rows = 22usize;

    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut pin_weights = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();

    for &center_ang in if back_panel {
        &[0.0_f32, PI][..]
    } else {
        &[0.0][..]
    } {
        let base_v = positions.len() as u32;
        for r in 0..=rows {
            let v = (r as f32) / (rows as f32);
            let half_ang = 0.36 + 0.09 * (PI * v).sin() - 0.025 * v;

            for c in 0..=cols {
                let u = (c as f32) / (cols as f32);
                let theta = center_ang + (u - 0.5) * 2.0 * half_ang;
                let width = (2.0 * u - 1.0).abs();
                let y = top_y - v * (tab_len - 0.068 * scale * width.powf(1.4));
                let pleat = (TAU * u * 2.0 + v * 0.5).cos() * scale * 0.011 * v.sqrt();
                let flare = 0.022 * v * scale;
                let (pt, _) =
                    profile.lower_convex_point(y, theta, clearance + 0.028 * scale + flare + pleat);
                let pt = if let Some(band) = fit {
                    let blend = (v / 0.28).clamp(0.0, 1.0);
                    band.point(theta, y, 0.001 * scale)
                        .lerp(pt, blend * blend * (3.0 - 2.0 * blend))
                } else {
                    pt
                };
                positions.push(pt);
                let binding = if r == 0 && fit.is_some() {
                    mount
                } else {
                    ([pelvis, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
                };
                joints.push(binding.0);
                weights.push(binding.1);
                uvs.push(Vec2::new(u, v));
                pin_weights.push(if r == 0 {
                    1.0
                } else if r == 1 {
                    0.82
                } else {
                    ((1.0 - v) * 0.42).powf(1.7).clamp(0.05, 0.40)
                });
            }
        }
        let stride = (cols + 1) as u32;
        for r in 0..rows as u32 {
            let r0 = base_v + r * stride;
            let r1 = r0 + stride;
            for c in 0..cols as u32 {
                indices.extend_from_slice(&[
                    r0 + c,
                    r1 + c + 1,
                    r0 + c + 1,
                    r0 + c,
                    r1 + c,
                    r1 + c + 1,
                ]);
            }
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let mesh = BakedMesh {
        name: "waist_tabard".into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices: joints,
        joint_weights: weights,
        morph_targets: Vec::new(),
        material: material.with_param("double_sided", MaterialParam::Bool(true)),
    };
    let mut tab_params = ClothSimParams::linen();
    // Strictly larger collision margin than inner skirt so tabard always drapes cleanly IN FRONT!
    tab_params.collision_margin_m = 0.024;
    let cloth = ClothSimData::from_mesh(&mesh, pin_weights, tab_params);
    (mesh, cloth)
}

/// Cloak silhouette archetype for [`build_simulated_cloak`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloakCut {
    /// Sweeping full-shoulder ranger cloak hanging to mid-calf with metallic clasp.
    Ranger,
    /// Asymmetric single-shoulder adventurer half-cape swept across left shoulder.
    HalfCape,
    /// Wide opulent full-length velvet mantle with dramatic pleated hem.
    RoyalMantle,
}

/// Cape dimensions at 1.75 m stature. Width is relative to the shoulders.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CapePattern {
    /// Width of an optional cloth sash from the front clasp to the opposite hip.
    #[serde(default)]
    pub sash_width_m: f32,
    /// Distance from the collar to the centre of the hem.
    pub length_m: f32,
    /// Half-width of the hem divided by shoulder half-width.
    pub hem_width: f32,
    /// Depth of the pleats in the hanging cloth.
    pub fold_depth_m: f32,
    /// Number of folds across the back.
    pub folds: u8,
}

impl CapePattern {
    /// Start with the proportions used by a built-in cloak.
    pub const fn for_cut(cut: CloakCut) -> Self {
        let (length_m, hem_width, fold_depth_m, folds) = match cut {
            CloakCut::Ranger => (1.10, 1.28, 0.014, 5),
            CloakCut::HalfCape => (0.80, 1.12, 0.010, 3),
            CloakCut::RoyalMantle => (1.28, 1.60, 0.023, 7),
        };
        Self {
            sash_width_m: 0.,
            length_m,
            hem_width,
            fold_depth_m,
            folds,
        }
    }
}

impl Default for CapePattern {
    fn default() -> Self {
        Self::for_cut(CloakCut::Ranger)
    }
}

/// Build a physically simulated RPG cloak/cape with a sculpted pinned shoulder
/// yoke, metallic front clasp, and high-resolution billowing cloth canopy!
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub fn build_simulated_cloak(
    name: &str,
    profile: &BodyProfile<'_>,
    cut: CloakCut,
    armor_clearance: f32,
    has_shoulder_armor: bool,
    cloak_mat: MaterialBinding,
    clasp_mat: MaterialBinding,
) -> TailoredOutput {
    build_cloak_over_surface(
        name,
        profile,
        cut,
        armor_clearance,
        has_shoulder_armor,
        cloak_mat,
        clasp_mat,
        CapePattern::for_cut(cut),
        None,
    )
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::similar_names
)]
pub(crate) fn build_cloak_over_surface(
    name: &str,
    profile: &BodyProfile<'_>,
    cut: CloakCut,
    armor_clearance: f32,
    has_shoulder_armor: bool,
    cloak_mat: MaterialBinding,
    clasp_mat: MaterialBinding,
    pattern: CapePattern,
    support: Option<&BakedMesh>,
) -> TailoredOutput {
    let mut out = TailoredOutput::default();
    let chest = profile.bone(&["spine_03", "chest", "spine_02"]);
    let clav_l = profile.bone(&["clavicle_l", "upperarm_l", "spine_03"]);
    let clav_r = profile.bone(&["clavicle_r", "upperarm_r", "spine_03"]);
    let scale = profile.height / 1.75;

    let collar_y = profile.collar_y() + 0.008 * scale;
    let sh_l = profile.bone_pos(&["upperarm_l"], Vec3::new(0.19, 0.81, -0.01));
    let sh_r = profile.bone_pos(&["upperarm_r"], Vec3::new(-0.19, 0.81, -0.01));
    let sh_half_w =
        ((sh_l.x - sh_r.x).abs() * 0.5 + 0.042 * scale).clamp(0.18 * scale, 0.30 * scale);
    let CapePattern {
        sash_width_m,
        length_m,
        hem_width,
        fold_depth_m,
        folds,
    } = pattern;
    let length = length_m.clamp(0.30, 1.45) * scale;
    let cols = 48;
    let rows = 32;
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut ji = Vec::new();
    let mut jw = Vec::new();
    let mut pin_weights = Vec::new();
    let back_extra = armor_clearance + 0.013 * scale;
    let neck = profile.bone_pos(&["neck_01", "neck"], Vec3::new(0., 0.83, 0.));
    let waist = profile.waist_y();
    let blade = Section::measure(profile, collar_y - 0.13 * scale);
    let seat = Section::from_regions(profile, waist - 0.14 * scale, BodyRegionMask::UPPER_LEGS);
    let back = blade.center_z - blade.depth - back_extra;
    // The yoke lies on whatever covers the top of the back, so it starts outside it.
    let nape = Section::measure(profile, collar_y - 0.035 * scale);
    let yoke_back = (neck.z - 0.078 * scale).min(nape.center_z - nape.depth - back_extra);
    let seat_back = (seat.center_z - seat.depth - back_extra).min(back);
    let smooth = |t: f32| {
        let t = t.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    for r in 0..=rows {
        let v = r as f32 / rows as f32;
        for c in 0..=cols {
            let u = c as f32 / cols as f32;
            let cross = 1. - 2. * u;
            let down = length * v;
            let shoulder = smooth(down / (0.16 * scale));
            let hip = smooth((collar_y - down - blade.y) / (seat.y - blade.y));
            let half_cape = cut == CloakCut::HalfCape;
            let yoke_width = sh_half_w * if has_shoulder_armor { 0.58 } else { 0.68 };
            let width = yoke_width.lerp(sh_half_w, shoulder)
                + sh_half_w * (hem_width.clamp(0.8, 2.2) - 1.) * v;
            let x = if half_cape {
                width * (0.61 * cross + 0.35)
            } else {
                width * cross
            };
            let fold = (TAU * f32::from(folds.clamp(1, 12)) * u + 0.65 * v).cos();
            let z = yoke_back.lerp(back, shoulder).lerp(seat_back, hip)
                + scale
                    * (cross * cross * (0.050 - 0.024 * shoulder)
                        - 0.046 * v
                        - fold_depth_m.clamp(0., 0.040) * (0.14 + 0.86 * shoulder) * (1. + fold));
            let hem = if half_cape {
                0.087 * cross
            } else {
                0.054 * cross * cross
            };
            let pt = Vec3::new(
                x,
                collar_y - down
                    + scale * (hem * v * v - (0.026 + 0.031 * cross * cross) * (1. - shoulder)),
                z,
            );
            positions.push(pt);
            uvs.push(Vec2::new(u, v));

            // Smooth shoulder bone binding for the pinned yoke
            let side_bone = if pt.x >= 0.0 { clav_l } else { clav_r };
            let sh_w =
                (pt.x.abs() / sh_half_w.max(0.1)).clamp(0.0, 0.55) * (1.0 - v).clamp(0.0, 1.0);
            ji.push([chest, side_bone, 0, 0]);
            jw.push([1.0 - sh_w, sh_w, 0.0, 0.0]);

            // Top shoulder mantle (`r <= 2`) pinned strictly to shoulders, smoothly freeing down back!
            let pin = if r <= 1 {
                1.0
            } else {
                0.08 + 0.83 * (1. - v).powi(5)
            };
            pin_weights.push(pin);
        }
    }

    let stride = (cols + 1) as u32;
    for r in 0..rows as u32 {
        let r0 = r * stride;
        let r1 = r0 + stride;
        for c in 0..cols as u32 {
            indices.extend_from_slice(&[
                r0 + c,
                r1 + c + 1,
                r0 + c + 1,
                r0 + c,
                r1 + c,
                r1 + c + 1,
            ]);
        }
    }

    // Where the layer underneath stands further back than the cut allows for, the cloak is
    // moved back to lie on it.
    if let Some(layer) = support.map(crate::surface::RaySurface::from_mesh) {
        let reach = 2.0 * scale;
        let gap = 0.009 * scale;
        for point in &mut positions {
            let behind = Vec3::new(point.x, point.y, point.z.min(0.0) - reach * 0.5);
            if let Some(depth) = layer.radius(behind, Vec3::Z, reach) {
                point.z = point.z.min(behind.z + depth - gap);
            }
        }
    }

    let normals = compute_smooth_normals(&positions, &indices);
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let mesh = BakedMesh {
        name: name.into(),
        positions,
        normals,
        tangents,
        uvs,
        indices,
        joint_indices: ji,
        joint_weights: jw,
        morph_targets: Vec::new(),
        material: cloak_mat
            .clone()
            .with_param("double_sided", MaterialParam::Bool(true)),
    };
    let sim_params = match cut {
        CloakCut::RoyalMantle => ClothSimParams::silk(),
        CloakCut::Ranger | CloakCut::HalfCape => ClothSimParams::cloak(),
    };
    let cloth = ClothSimData::from_mesh(&mesh, pin_weights, sim_params);
    out.meshes.push(mesh);
    out.cloth.push(cloth);

    // Metallic front cloak clasp / brooch medallions pinned at collarbones!
    let mut cl_pos = Vec::new();
    let mut cl_uvs = Vec::new();
    let mut cl_idx = Vec::new();
    // Seat both brooches on the finished plate just below its neckline.
    let plate_band = support.filter(|_| has_shoulder_armor).and_then(|mesh| {
        let y = collar_y - 0.081 * scale;
        crate::band::BandFit::measure(mesh, y - 0.002 * scale, y, 48, 0.001 * scale)
            .map(|band| (band, y))
    });
    let clasp_point = |angle: f32, sag: f32| {
        if let Some((band, y)) = &plate_band {
            return (
                band.point(angle, y - sag, 0.003 * scale + sag * 0.26),
                Vec3::new(angle.sin(), 0.0, angle.cos()),
            );
        }
        profile.torso_point(
            (collar_y - 0.025 * scale - sag).min(profile.torso_y_hi),
            angle,
            back_extra + 0.004 * scale,
        )
    };
    let clasp_angles: &[f32] = match cut {
        CloakCut::HalfCape => &[0.55],
        CloakCut::Ranger | CloakCut::RoyalMantle => &[0.42, TAU - 0.42],
    };
    let mut facings = crate::PanelMesh::default();
    for &ang in clasp_angles {
        let (p, dir) = clasp_point(ang, 0.0);
        let side = ang.sin().signum();
        let col = if side > 0. { 0 } else { cols };
        let end = out.meshes[0].positions[col];
        let crest_lift = if has_shoulder_armor { 0.026 } else { 0.011 };
        let crest = Vec3::new(end.x, sh_l.y + crest_lift * scale, neck.z);
        facings.grid(6, 18, side < 0., |u, v| {
            let t = v * PI;
            let mut center = p.lerp(end, v);
            center.y += t.sin() * (crest.y - f32::midpoint(p.y, end.y));
            center.x += t.sin() * (crest.x - f32::midpoint(p.x, end.x));
            let width = scale * (0.011 + 0.009 * t.sin());
            center.x += (u * 2. - 1.) * width;
            center.z += 0.002 * scale * (u * PI).sin() * t.cos();
            crate::PanelVertex {
                p: center,
                joints: [chest, if side > 0. { clav_l } else { clav_r }, 0, 0],
                weights: [1. - v * 0.55, v * 0.55, 0., 0.],
            }
        });
        push_medallion(
            &mut cl_pos,
            &mut cl_uvs,
            &mut cl_idx,
            p,
            dir,
            0.017 * scale,
            0.006 * scale,
        );
    }
    if sash_width_m > 0. {
        let (anchor, _) = clasp_point(clasp_angles[0], 0.);
        let anchor_angle = anchor.x.atan2(anchor.z - blade.center_z);
        let half_angle = sash_width_m.clamp(0.02, 0.14) * scale / (blade.width * 2.);
        let rows = 36;
        let mut sash = crate::PanelMesh::default();
        let layer = support.map(crate::surface::RaySurface::from_mesh);
        let bottom = if has_shoulder_armor {
            waist + 0.008 * scale
        } else {
            waist - 0.035 * scale
        };
        sash.grid(12, rows, true, |u, v| {
            let y = anchor.y.lerp(bottom, v);
            let width = (v * 7.).clamp(0.15, 1.) * half_angle;
            let a = anchor_angle.lerp(-1.82, v) + (2. * u - 1.) * width;
            let folds = (u * PI * 4. + v * 1.3).cos() * 0.0018;
            let gap = (0.005 + folds) * scale;
            let (skin, dir) = profile.torso_point(y, a, 0.);
            let outside = skin + dir * (0.22 * scale);
            let p = layer
                .as_ref()
                .and_then(|surface| surface.radius(outside, -dir, 0.28 * scale))
                .map_or(skin + dir * (armor_clearance + gap), |hit| {
                    outside - dir * (hit - gap)
                });
            let attach = (v / 0.08).min(1.);
            crate::PanelVertex::rigid(anchor.lerp(p, attach * (2. - attach)), chest)
        });
        let mut sash_material = cloak_mat.clone();
        sash_material.params.remove("trim");
        out.meshes
            .push(sash.finish(format!("{name}_sash"), sash_material));
    }
    out.meshes
        .push(facings.finish(format!("{name}_facings"), cloak_mat));
    if clasp_angles.len() == 2 {
        // Sweep a fine metal cord between the brooches, following the collar curvature.
        let segments = 24;
        let sides = 6;
        let first = cl_pos.len() as u32;
        for segment in 0..=segments {
            let t = segment as f32 / segments as f32;
            let angle = clasp_angles[0] * (1.0 - 2.0 * t);
            let sag = (t * PI).sin() * 0.018 * scale;
            let (center, outward) = clasp_point(angle, sag);
            for side in 0..sides {
                let u = side as f32 / sides as f32;
                let (up, forward) = (TAU * u).sin_cos();
                cl_pos.push(center + (up * Vec3::Y + (forward + 1.0) * outward) * (0.0025 * scale));
                cl_uvs.push(Vec2::new(t, u));
                if segment > 0 {
                    let a = first + (segment - 1) * sides + side;
                    let b = first + (segment - 1) * sides + (side + 1) % sides;
                    cl_idx.extend_from_slice(&[a, b, a + sides, b, b + sides, a + sides]);
                }
            }
        }
    }
    let cn = compute_smooth_normals(&cl_pos, &cl_idx);
    let ct = compute_mikktspace_tangents(&cl_pos, &cn, &cl_uvs, &cl_idx);
    let cv = cl_pos.len();
    out.meshes.push(BakedMesh {
        name: format!("{name}_clasp"),
        positions: cl_pos,
        normals: cn,
        tangents: ct,
        uvs: cl_uvs,
        indices: cl_idx,
        joint_indices: vec![[chest, 0, 0, 0]; cv],
        joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; cv],
        morph_targets: Vec::new(),
        material: clasp_mat,
    });

    out
}

/// Sculpted armour archetype for [`build_sculpted_armor`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmorArchetype {
    /// Full medieval knight plate: contoured breastplate with sternum keel, 3 waist
    /// fauld lames, 3-lame articulated pauldrons, and contoured vambraces.
    KnightPlate,
    /// Riveted leather brigandine torso + dark-iron spaulders + leather bracers.
    Brigandine,
    /// Asymmetric rugged ranger leather cuirass + single dark-iron shoulder guard + bracers.
    RangerLeather,
}

/// Build sculpted anatomical armour fitted directly to the character's measured
/// body profile + under-clothing clearance (bound rigidly per segment so steel
/// never rubber-stretches!).
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub fn build_sculpted_armor(
    profile: &BodyProfile<'_>,
    archetype: ArmorArchetype,
    under_clearance: f32,
    metal_mat: MaterialBinding,
    leather_mat: MaterialBinding,
    brigandine_mat: MaterialBinding,
) -> TailoredOutput {
    build_armor_over_surface(
        profile,
        archetype,
        under_clearance,
        metal_mat,
        leather_mat,
        brigandine_mat,
        archetype.pauldrons(),
        None,
        crate::FauldPattern::default(),
        None,
    )
}

impl ArmorArchetype {
    pub(crate) const fn pauldrons(self) -> crate::PauldronPattern {
        match self {
            Self::KnightPlate => crate::PauldronPattern::heavy(),
            Self::RangerLeather | Self::Brigandine => crate::PauldronPattern::compact(),
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::similar_names
)]
pub(crate) fn build_armor_over_surface(
    profile: &BodyProfile<'_>,
    archetype: ArmorArchetype,
    under_clearance: f32,
    metal_mat: MaterialBinding,
    leather_mat: MaterialBinding,
    brigandine_mat: MaterialBinding,
    pauldrons: crate::PauldronPattern,
    sleeve: Option<&BakedMesh>,
    fauld: crate::FauldPattern,
    skirt: Option<&BakedMesh>,
) -> TailoredOutput {
    let mut out = TailoredOutput::default();
    let chest_bone = profile.bone(&["spine_03", "chest", "spine_02"]);
    let scale = profile.height / 1.75;
    let waist_y = profile.waist_y();
    let collar_y = profile.collar_y() - 0.012 * scale;
    let stand_off = if archetype == ArmorArchetype::RangerLeather {
        0.005
    } else {
        0.011
    };
    let base_c = under_clearance + stand_off * scale;

    let cuirass = match archetype {
        ArmorArchetype::KnightPlate => build_knight_cuirass(
            profile,
            waist_y,
            collar_y,
            base_c,
            chest_bone,
            metal_mat.clone(),
        ),
        ArmorArchetype::RangerLeather | ArmorArchetype::Brigandine => {
            let (name, material) = if archetype == ArmorArchetype::Brigandine {
                ("brigandine_cuirass", brigandine_mat)
            } else {
                ("ranger_cuirass", leather_mat.clone())
            };
            build_anatomical_cuirass(
                name,
                profile,
                waist_y,
                collar_y,
                base_c,
                archetype == ArmorArchetype::RangerLeather,
                chest_bone,
                material,
            )
        }
    };
    let hip_plates = if archetype == ArmorArchetype::KnightPlate {
        fauld.build(
            profile,
            &cuirass,
            skirt,
            metal_mat.clone(),
            leather_mat.clone(),
        )
    } else {
        Vec::new()
    };
    let baldric = if archetype == ArmorArchetype::RangerLeather {
        build_chest_baldric(
            profile,
            &cuirass,
            sleeve,
            waist_y,
            collar_y,
            base_c,
            chest_bone,
            leather_mat.clone(),
            metal_mat.clone(),
        )
    } else {
        Vec::new()
    };
    out.meshes.push(cuirass);
    out.meshes.extend(hip_plates);
    out.meshes.extend(baldric);

    // 3. Multi-lame articulated shoulder pauldrons (both sides for Knight/Brigandine,
    //    rugged asymmetric left-shoulder guard for RangerLeather!).
    let sides: &[crate::ShoulderSide] = match archetype {
        ArmorArchetype::RangerLeather => &[crate::ShoulderSide::Left],
        _ => &[crate::ShoulderSide::Left, crate::ShoulderSide::Right],
    };
    for &side in sides {
        out.meshes.extend(pauldrons.build(
            profile,
            side,
            under_clearance,
            sleeve,
            metal_mat.clone(),
            leather_mat.clone(),
        ));
    }

    // 4. Contoured vambraces / archery bracers sitting cleanly OUTSIDE underlying sleeves!
    let bracer_mat = if archetype == ArmorArchetype::KnightPlate {
        out.meshes.extend(crate::build_gauntlets(
            profile,
            leather_mat,
            metal_mat.clone(),
        ));
        metal_mat
    } else {
        leather_mat
    };
    let sleeve_pad = under_clearance + 0.008 * scale;
    for &is_left in &[true, false] {
        let bracer = build_vambrace(profile, is_left, sleeve_pad, sleeve, bracer_mat.clone());
        out.meshes.push(bracer);
    }

    out
}

/// Fit the leather baldric and its buckle over the cuirass and exposed gambeson.
#[allow(
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::too_many_arguments
)]
fn build_chest_baldric(
    profile: &BodyProfile<'_>,
    cuirass: &BakedMesh,
    underlayer: Option<&BakedMesh>,
    waist_y: f32,
    collar_y: f32,
    cuirass_clearance: f32,
    chest_bone: u16,
    mut leather_mat: MaterialBinding,
    buckle_mat: MaterialBinding,
) -> Vec<BakedMesh> {
    let scale = profile.height / 1.75;
    let segs = 36usize;
    let strap_hw = 0.015 * scale;
    let strap_t = 0.004 * scale;
    let strap_base_c = cuirass_clearance + 0.007 * scale;
    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();

    // Closed diagonal loop wrapping from left collarbone (+X) down across chest to right hip (-X) and up back!
    let surface = crate::surface::RaySurface::from_mesh(cuirass);
    let lining = underlayer.map(crate::surface::RaySurface::from_mesh);
    let center_z = Section::measure(profile, f32::midpoint(waist_y, collar_y)).center_z;
    let point = |theta: f32, across: f32, offset: f32| {
        let t = 0.5 + 0.5 * theta.sin();
        let y = (waist_y + 0.02 * scale).lerp(collar_y - 0.036 * scale, t) + across * strap_hw;
        let (nominal, _) =
            profile.cuirass_arch_point(y, theta, waist_y, collar_y, strap_base_c, false);
        let center = Vec3::new(0., y, center_z);
        let dir = (nominal - center).normalize_or(Vec3::Z);
        surface
            .radius(center, dir, profile.height * 0.5)
            .or_else(|| lining.as_ref()?.radius(center, dir, profile.height * 0.5))
            .map_or(nominal + dir * offset, |hit| {
                center + dir * (hit + 0.002 * scale + offset)
            })
    };
    // Dark stained harness leather over the lighter body of the jerkin.
    let [red, green, blue, alpha] = leather_mat.fallback.base_color;
    let dye = [red * 0.43, green * 0.39, blue * 0.36];
    leather_mat.fallback.base_color = [dye[0], dye[1], dye[2], alpha];
    leather_mat
        .params
        .insert("dye".into(), MaterialParam::Color(dye));
    let cross: &[(f32, f32, f32)] = &[
        (-1.0, 0.0, 0.05),
        (-0.85, strap_t, 0.20),
        (0.85, strap_t, 0.80),
        (1.0, 0.0, 0.95),
    ];
    for &(wf, ro, vv) in cross {
        for s in 0..=segs {
            let u = (s as f32) / (segs as f32);
            let theta = u * TAU;
            pos.push(point(theta, wf, ro));
            uvs.push(Vec2::new(u * 2.4, vv));
        }
    }
    let stride = (segs + 1) as u32;
    for r in 0..(cross.len() - 1) as u32 {
        let r0 = r * stride;
        let r1 = r0 + stride;
        for s in 0..segs as u32 {
            idx.extend_from_slice(&[r0 + s, r0 + s + 1, r1 + s + 1, r0 + s, r1 + s + 1, r1 + s]);
        }
    }
    let n = pos.len();
    let normals = compute_smooth_normals(&pos, &idx);
    let tangents = compute_mikktspace_tangents(&pos, &normals, &uvs, &idx);
    let strap_mesh = BakedMesh {
        name: "ranger_baldric".into(),
        positions: pos,
        normals,
        tangents,
        uvs,
        indices: idx,
        joint_indices: vec![[chest_bone, 0, 0, 0]; n],
        joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; n],
        morph_targets: Vec::new(),
        material: leather_mat,
    };

    // Forged metallic chest buckle resting right on front sternum intersection
    let angle = 0.24;
    let bp = point(angle, 0., strap_t + 0.002 * scale);
    let lengthwise =
        (point(angle + 0.03, 0., strap_t) - point(angle - 0.03, 0., strap_t)).normalize_or(Vec3::X);
    let across = (point(angle, 1., strap_t) - point(angle, -1., strap_t)).normalize_or(Vec3::Y);
    let normal = lengthwise.cross(across).normalize_or(Vec3::Z);
    let widthwise = normal.cross(lengthwise);
    let mut b_pos = Vec::new();
    let mut b_uvs = Vec::new();
    let mut b_idx = Vec::new();
    let bw = 0.0165 * scale;
    let bh = 0.0165 * scale;
    let bar = 0.003 * scale;
    let bd = 0.003 * scale;
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        bp + Vec3::new(0.0, bh - bar, 0.0),
        Vec3::new(bw, bar, bd),
    );
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        bp + Vec3::new(0.0, -bh + bar, 0.0),
        Vec3::new(bw, bar, bd),
    );
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        bp + Vec3::new(-bw + bar, 0.0, 0.0),
        Vec3::new(bar, bh, bd),
    );
    push_box(
        &mut b_pos,
        &mut b_uvs,
        &mut b_idx,
        bp + Vec3::new(bw - bar, 0.0, 0.0),
        Vec3::new(bar, bh, bd),
    );
    for p in &mut b_pos {
        let local = *p - bp;
        *p = bp + lengthwise * local.x + widthwise * local.y + normal * local.z;
    }
    let bn = compute_smooth_normals(&b_pos, &b_idx);
    let bt = compute_mikktspace_tangents(&b_pos, &bn, &b_uvs, &b_idx);
    let bn_len = b_pos.len();
    let buckle_mesh = BakedMesh {
        name: "ranger_baldric_buckle".into(),
        positions: b_pos,
        normals: bn,
        tangents: bt,
        uvs: b_uvs,
        indices: b_idx,
        joint_indices: vec![[chest_bone, 0, 0, 0]; bn_len],
        joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; bn_len],
        morph_targets: Vec::new(),
        material: buckle_mat,
    };

    vec![strap_mesh, buckle_mesh]
}

/// Loft the knight's plate between waist, rib cage, and shoulder measurements.
/// A single front arc crosses the sternum. The overlapping lower plate rises
/// in the middle and shares the chest joint and fitting surface with the shell.
#[allow(clippy::too_many_lines)]
fn build_knight_cuirass(
    profile: &BodyProfile<'_>,
    waist: f32,
    collar: f32,
    clearance: f32,
    joint: u16,
    material: MaterialBinding,
) -> BakedMesh {
    const SEGS: usize = 64;
    let scale = profile.height / 1.75;
    let sections = [0.0, 0.59, 0.86].map(|v| Section::measure(profile, waist.lerp(collar, v)));
    let [base, ribs, upper] = &sections;
    let low_front = base.center_z + base.depth + clearance;
    let high_front = upper.center_z + upper.depth + clearance;
    let low_back = base.center_z - base.depth - clearance;
    let high_back = upper.center_z - upper.depth - clearance;
    let crown = (ribs.center_z + ribs.depth + clearance + 0.018 * scale
        - low_front.lerp(high_front, 0.59))
    .max(0.018 * scale);
    let back_sweep =
        (low_back.lerp(high_back, 0.59) - (ribs.center_z - ribs.depth - clearance)).max(0.0);
    let point = |v: f32, theta: f32, offset: f32| {
        let (side, facing) = theta.sin_cos();
        let front = facing.max(0.0);
        let side_scoop = side.abs().powi(6);
        let arch = 4.0 * v * (1.0 - v);
        let shoulder = (v - 0.62).max(0.0) / 0.38;
        let width = base.width.lerp(ribs.width, v * (2.0 - v)) + clearance + 0.010 * scale * arch
            - shoulder * shoulder * ribs.width * 0.09;
        let front_z =
            low_front.lerp(high_front, v) + arch * (crown + 0.009 * scale) + v * 0.014 * scale;
        let back_z = low_back.lerp(high_back, v) - arch * back_sweep;
        let center = base.center_z.lerp(upper.center_z, v);
        let depth = if facing >= 0.0 {
            front_z - center
        } else {
            center - back_z
        };
        let groove = (theta.sin().abs() - (0.22 + 0.46 * v)) / 0.075;
        let keel =
            arch * scale * (0.010 * front.powi(12) + 0.004 * (-groove * groove).exp() * front);
        Vec3::new(
            (width + offset - 0.012 * scale * (1.0 - v).powi(2)) * side,
            waist.lerp(collar, v)
                - v.powi(3) * scale * (0.118 * side_scoop + 0.035 * front.powi(4)),
            center + facing.signum() * facing.abs().powf(0.72) * (depth + offset) + keel,
        )
    };
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut uvs = Vec::new();
    let mut shell = |rows: usize, overlay: bool| {
        let start = positions.len() as u32;
        // Two return rows close the open edges. The UV cut runs down the back.
        for row in 0..=rows + 2 {
            let v = row.saturating_sub(1).min(rows) as f32 / rows as f32;
            for col in 0..=SEGS {
                let u = col as f32 / SEGS as f32;
                let theta = PI + u * TAU;
                let lip = if row == 0 || row == rows + 2 {
                    -0.004
                } else if row == 1 || row == rows + 1 {
                    0.002
                } else {
                    0.0
                };
                let (level, offset) = if overlay {
                    let rise =
                        0.27 + 0.24 * (1.0 - theta.sin().abs()).powi(2) * theta.cos().max(0.0);
                    (v * rise, (0.007 + 0.002 * v + lip) * scale)
                } else {
                    (v, lip * scale)
                };
                positions.push(point(level, theta, offset));
                let tex_v = if overlay { 0.12 + 0.76 * v } else { v };
                uvs.push(Vec2::new(2.0 * u, 1.0 - tex_v));
                if row > 0 && col > 0 {
                    let id = start + (row * (SEGS + 1) + col) as u32;
                    let stride = SEGS as u32 + 1;
                    indices.extend_from_slice(&[
                        id - stride - 1,
                        id - stride,
                        id,
                        id - stride - 1,
                        id,
                        id - 1,
                    ]);
                }
            }
        }
    };
    shell(24, false);
    shell(10, true);
    let mut normals = compute_smooth_normals(&positions, &indices);
    for ring in normals.as_chunks_mut::<{ SEGS + 1 }>().0 {
        let smooth = (ring[0] + ring[SEGS]).normalize_or_zero();
        ring[0] = smooth;
        ring[SEGS] = smooth;
    }
    let tangents = compute_mikktspace_tangents(&positions, &normals, &uvs, &indices);
    let count = positions.len();
    BakedMesh {
        name: "plate_cuirass".into(),
        positions,
        indices,
        uvs,
        normals,
        tangents,
        joint_indices: vec![[joint, 0, 0, 0]; count],
        joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; count],
        morph_targets: Vec::new(),
        material,
    }
}

/// Sculpted anatomical breastplate + backplate with smooth Gothic arch, central
/// sternum keel, curved armhole scoops, and solid rolled collar/waist rims.
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::similar_names
)]
fn build_anatomical_cuirass(
    name: &str,
    profile: &BodyProfile<'_>,
    waist_y: f32,
    collar_y: f32,
    clearance: f32,
    light_leather: bool,
    chest_bone: u16,
    material: MaterialBinding,
) -> BakedMesh {
    let scale = profile.height / 1.75;
    let segs = 72usize;
    let rings = 28usize;
    let armhole_depth = if light_leather { 0.116 } else { 0.068 };

    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();

    // A leather cuirass is cut as a breast panel over overlapping bands round the belly.
    // Each band is its own strip, so its lower edge stands proud of the band beneath it.
    // A plate cuirass is one strip.
    let strips: Vec<(f32, f32)> = if light_leather {
        let breast_from = 0.56;
        let bands = 4;
        (0..bands)
            .map(|band| {
                let height = breast_from / bands as f32;
                (band as f32 * height, (band + 1) as f32 * height + 0.02)
            })
            .chain([(breast_from, 1.0)])
            .collect()
    } else {
        vec![(0.0, 1.0)]
    };
    let stride = (segs + 1) as u32;
    for &(v_lo, v_hi) in &strips {
        let strip_rings = ((v_hi - v_lo) * rings as f32).ceil().max(2.0) as usize;
        let base = pos.len() as u32;
        for r in 0..=strip_rings {
            let along = (r as f32) / (strip_rings as f32);
            let v = v_lo.lerp(v_hi, along); // 0 = waist, 1 = collar rim
            let y_base = waist_y.lerp(collar_y, v);
            let rim_flare = if v <= 0.0 || v >= 1.0 {
                0.006 * scale
            } else {
                0.0
            };
            // The lower edge of a band lifts off the one below and its top tucks under the
            // next; the whole skirt of the cuirass also hangs a little clear of the waist.
            let lap = if light_leather {
                (0.007 * (1.0 - along).powi(2) + 0.010 * (1.0 - v).powi(2)) * scale
            } else {
                0.0
            };

            for s in 0..=segs {
                let u = (s as f32) / (segs as f32);
                // Place UV seam at center back (`PI`) so the front sternum is 100% seamless gleaming steel!
                let theta = PI + u * TAU;
                let front = theta.cos().max(0.0);
                let side_arm = theta.sin().abs();

                // Carve generous curved armhole scoops on sides so shoulders & pauldrons rotate cleanly!
                let arm_scoop = if v > 0.40 && side_arm > 0.62 {
                    let a = ((side_arm - 0.62) / 0.38).clamp(0.0, 1.0);
                    let b = ((v - 0.40) / 0.60).clamp(0.0, 1.0);
                    a * a * b * armhole_depth * scale
                } else {
                    0.0
                };
                let neck_scoop = if light_leather {
                    (front * v).powi(3) * 0.082 * scale
                } else {
                    front * ((v - 0.80) / 0.20).max(0.) * 0.028 * scale
                };
                let y = y_base - arm_scoop - neck_scoop;
                let (pt, _) = profile.cuirass_arch_point(
                    y,
                    theta,
                    waist_y,
                    collar_y,
                    clearance + rim_flare + lap,
                    false,
                );
                pos.push(pt);
                uvs.push(Vec2::new(u * 2.0, 1.0 - v));
            }
        }
        for r in 0..strip_rings as u32 {
            let r0 = base + r * stride;
            let r1 = r0 + stride;
            for s in 0..segs as u32 {
                idx.extend_from_slice(&[
                    r0 + s,
                    r0 + s + 1,
                    r1 + s + 1,
                    r0 + s,
                    r1 + s + 1,
                    r1 + s,
                ]);
            }
        }
    }

    let mut ji = vec![[chest_bone, 0, 0, 0]; pos.len()];
    let mut jw = vec![[1.0, 0.0, 0.0, 0.0]; pos.len()];
    // Rolled inward armor thickness so collar & waist rims read as solid forged plate!
    extrude_inward_hem_rim(
        &mut pos,
        &mut uvs,
        &mut idx,
        &mut ji,
        &mut jw,
        (if light_leather { 0.004 } else { 0.009 }) * scale,
    );

    let normals = compute_smooth_normals(&pos, &idx);
    let tangents = compute_mikktspace_tangents(&pos, &normals, &uvs, &idx);
    BakedMesh {
        name: name.into(),
        positions: pos,
        normals,
        tangents,
        uvs,
        indices: idx,
        joint_indices: ji,
        joint_weights: jw,
        morph_targets: Vec::new(),
        material,
    }
}

/// Build a tapered forearm vambrace / archery bracer rigidly fitted along `lowerarm`.
#[allow(clippy::too_many_lines, clippy::similar_names)]
fn build_vambrace(
    profile: &BodyProfile<'_>,
    is_left: bool,
    clearance: f32,
    sleeve: Option<&BakedMesh>,
    material: MaterialBinding,
) -> BakedMesh {
    let bone = profile.bone(if is_left {
        &["lowerarm_l", "forearm_l"]
    } else {
        &["lowerarm_r", "forearm_r"]
    });
    let side = if is_left { 1.0_f32 } else { -1.0_f32 };
    let elbow = profile.bone_pos(
        if is_left {
            &["lowerarm_l", "forearm_l"]
        } else {
            &["lowerarm_r", "forearm_r"]
        },
        Vec3::new(side * 0.34, 0.72, 0.0),
    );
    let wrist = profile.bone_pos(
        if is_left { &["hand_l"] } else { &["hand_r"] },
        Vec3::new(side * 0.48, 0.62, 0.0),
    );
    let axis = (wrist - elbow).normalize_or(Vec3::new(side, -0.5, 0.0).normalize());
    let len = (wrist - elbow).length().max(0.16);
    let up_ref = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
    let b1 = axis.cross(up_ref).normalize_or(Vec3::Z);
    let b2 = axis.cross(b1).normalize_or(Vec3::Y);

    let forearm = if is_left {
        BodyRegion::ForearmL
    } else {
        BodyRegion::ForearmR
    };
    let skin = crate::surface::RaySurface::new(profile, forearm.bit());
    let lining = sleeve.map(crate::surface::RaySurface::from_mesh);
    let scale = profile.height / 1.75;
    let segs = 32usize;
    let rings = 16usize;
    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();

    let mut samples = Vec::with_capacity((segs + 1) * (rings + 1));
    let mut widths: Vec<f32> = vec![0.; rings + 1];
    for (r, width) in widths.iter_mut().enumerate() {
        let v = r as f32 / rings as f32;
        for s in 0..=segs {
            let u = s as f32 / segs as f32;
            let (sn, cs) = (u * TAU).sin_cos();
            let dir = b1 * cs + b2 * sn;
            // Cover the outside of the elbow, leaving the inside open to flex.
            let outside = (dir.x * side + dir.y * 0.35).clamp(-1., 1.);
            let start = 0.16 - 0.16 * outside;
            let t = start.lerp(0.94 - 0.025 * outside, v);
            let center = elbow + axis * (t * len);
            let fallback = 0.043_f32.lerp(0.029, t) * scale;
            let body = skin.radius(center, dir, 0.095 * scale).unwrap_or(fallback);
            let min_radius = body + clearance.min(0.009 * scale);
            let radius = lining
                .as_ref()
                .and_then(|mesh| mesh.radius(center, dir, body + 0.040 * scale))
                .map_or(min_radius, |hit| min_radius.max(hit + 0.008 * scale));
            let lip = (1. - (v.min(1. - v) * 21.).min(1.)) * 0.0025;
            let ridge = outside.max(0.).powi(5) * (0.003 + 0.006 * (PI * v).sin());
            *width = width.max(radius);
            samples.push((center, dir, radius, (lip + ridge) * scale));
            uvs.push(Vec2::new(u, v));
        }
    }
    // Bridge the sudden radius change at the sleeve cuff. A forged shell
    // tapers continuously even where only half a ring meets the lining.
    let taper = len * 0.26 / rings as f32;
    for r in (0..rings).rev() {
        widths[r] = widths[r].max(widths[r + 1] - taper);
    }
    for r in 1..=rings {
        widths[r] = widths[r].max(widths[r - 1] - taper);
    }
    for (i, (center, dir, radius, detail)) in samples.into_iter().enumerate() {
        let floor = widths[i / (segs + 1)] - 0.005 * scale;
        pos.push(center + dir * (floor.max(radius) + detail));
    }
    let stride = (segs + 1) as u32;
    for r in 0..rings as u32 {
        let r0 = r * stride;
        let r1 = r0 + stride;
        for s in 0..segs as u32 {
            idx.extend_from_slice(&[r0 + s, r0 + s + 1, r1 + s + 1, r0 + s, r1 + s + 1, r1 + s]);
        }
    }

    let mut ji = vec![[bone, 0, 0, 0]; pos.len()];
    let mut jw = vec![[1.0, 0.0, 0.0, 0.0]; pos.len()];
    extrude_inward_hem_rim(&mut pos, &mut uvs, &mut idx, &mut ji, &mut jw, 0.005);

    let normals = compute_smooth_normals(&pos, &idx);
    let tangents = compute_mikktspace_tangents(&pos, &normals, &uvs, &idx);
    BakedMesh {
        name: if is_left {
            "vambrace_l".into()
        } else {
            "vambrace_r".into()
        },
        positions: pos,
        normals,
        tangents,
        uvs,
        indices: idx,
        joint_indices: ji,
        joint_weights: jw,
        morph_targets: Vec::new(),
        material,
    }
}

/// Extract a clean deformed torso/sleeve or leg shell with copied per-vertex
/// canonical skinning weights (100% locked to the animated body!).
#[allow(clippy::too_many_lines, clippy::type_complexity)]
fn extract_deformed_shell(
    profile: &BodyProfile<'_>,
    y_lo: f32,
    y_hi: f32,
    max_x: f32,
    is_upper: bool,
    front_neck_dip_m: f32,
) -> (
    Vec<Vec3>,
    Vec<Vec2>,
    Vec<u32>,
    Vec<[u16; 4]>,
    Vec<[f32; 4]>,
    Vec<usize>,
) {
    let canonical = profile.canonical;
    let deformed = profile.deformed;
    let mut remap = vec![None::<u32>; deformed.len()];
    let mut pos = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::new();
    let mut ji = Vec::new();
    let mut jw = Vec::new();
    let mut orig_ids = Vec::new();

    let mut get_v = |old: u32| -> u32 {
        if let Some(n) = remap[old as usize] {
            return n;
        }
        let n = pos.len() as u32;
        remap[old as usize] = Some(n);
        pos.push(deformed[old as usize]);
        uvs.push(canonical.uvs[old as usize]);
        ji.push(canonical.joint_indices[old as usize]);
        jw.push(normalize_weights(canonical.joint_weights[old as usize]));
        orig_ids.push(old as usize);
        n
    };

    for (q, &r) in canonical.quads.iter().zip(&canonical.face_regions) {
        if matches!(
            r,
            BodyRegion::Face
                | BodyRegion::Scalp
                | BodyRegion::Ears
                | BodyRegion::Neck
                | BodyRegion::HandL
                | BodyRegion::HandR
                | BodyRegion::Feet
        ) {
            continue;
        }
        if is_upper
            && matches!(
                r,
                BodyRegion::ThighL | BodyRegion::ThighR | BodyRegion::ShinL | BodyRegion::ShinR
            )
        {
            continue;
        }
        if !is_upper
            && matches!(
                r,
                BodyRegion::ForearmL
                    | BodyRegion::ForearmR
                    | BodyRegion::UpperArmL
                    | BodyRegion::UpperArmR
                    | BodyRegion::ShoulderL
                    | BodyRegion::ShoulderR
                    | BodyRegion::Chest
                    | BodyRegion::UpperBack
            )
        {
            continue;
        }
        let c = (deformed[q[0] as usize]
            + deformed[q[1] as usize]
            + deformed[q[2] as usize]
            + deformed[q[3] as usize])
            * 0.25;
        // Sculpted front V-neckline cut on upper garments
        let local_y_hi = if is_upper && front_neck_dip_m > 0.001 && c.z > 0.02 {
            let center_w =
                (1.0 - (c.x.abs() / (0.09 * profile.height / 1.75)).clamp(0.0, 1.0)).powf(1.4);
            y_hi - center_w * front_neck_dip_m
        } else {
            y_hi
        };
        if c.y < y_lo || c.y > local_y_hi || c.x.abs() > max_x {
            continue;
        }

        let a = get_v(q[0]);
        let b = get_v(q[1]);
        let cc = get_v(q[2]);
        idx.extend_from_slice(&[a, b, cc]);
        if q[2] != q[3] {
            let d = get_v(q[3]);
            idx.extend_from_slice(&[a, cc, d]);
        }
    }

    (pos, uvs, idx, ji, jw, orig_ids)
}

/// Split render vertices between cylindrical UV charts and across their wrap seam.
/// Geometry normals and skin weights stay welded across the split.
fn map_shell_uvs(
    mesh: &mut BakedMesh,
    chart_at: impl Fn(Vec3) -> usize,
    project: impl Fn(usize, Vec3) -> Vec2,
) {
    let mut mapped = HashMap::new();
    let mut assigned = vec![false; mesh.positions.len()];
    for tri in mesh.indices.as_chunks_mut::<3>().0 {
        let corners = tri.map(|i| mesh.positions[i as usize]);
        let chart = chart_at((corners[0] + corners[1] + corners[2]) / 3.0);
        let coords = corners.map(|p| project(chart, p));
        let crosses_seam = coords
            .iter()
            .map(|uv| uv.x)
            .fold(f32::NEG_INFINITY, f32::max)
            - coords.iter().map(|uv| uv.x).fold(f32::INFINITY, f32::min)
            > 0.5;
        for (idx, mut uv) in tri.iter_mut().zip(coords) {
            let old = *idx as usize;
            let wrap = crosses_seam && uv.x < 0.0;
            if wrap {
                uv.x += 1.0;
            }
            *idx = *mapped.entry((old, chart, wrap)).or_insert_with(|| {
                if !assigned[old] {
                    assigned[old] = true;
                    mesh.uvs[old] = uv;
                    return old as u32;
                }
                let new = mesh.positions.len() as u32;
                mesh.positions.push(mesh.positions[old]);
                mesh.normals.push(mesh.normals[old]);
                mesh.uvs.push(uv);
                mesh.joint_indices.push(mesh.joint_indices[old]);
                mesh.joint_weights.push(mesh.joint_weights[old]);
                new
            });
        }
    }
    mesh.tangents =
        compute_mikktspace_tangents(&mesh.positions, &mesh.normals, &mesh.uvs, &mesh.indices);
}

/// Smooth interior vertices gently to transform raw body shells into tailored fabric drape.
fn laplacian_smooth_interior(pos: &mut [Vec3], idx: &[u32], passes: usize, alpha: f32) {
    let n = pos.len();
    let mut nbrs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut edge_cnt: HashMap<(u32, u32), u32> = HashMap::with_capacity(idx.len());
    for tri in idx.as_chunks::<3>().0 {
        for k in 0..3 {
            let a = tri[k];
            let b = tri[(k + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_cnt.entry(key).or_insert(0) += 1;
            nbrs[a as usize].push(b as usize);
            nbrs[b as usize].push(a as usize);
        }
    }
    let mut is_border = vec![false; n];
    for (&(a, b), &cnt) in &edge_cnt {
        if cnt == 1 {
            is_border[a as usize] = true;
            is_border[b as usize] = true;
        }
    }
    let mut scratch = pos.to_vec();
    for _ in 0..passes {
        for i in 0..n {
            if nbrs[i].is_empty() {
                continue;
            }
            let mut sum = Vec3::ZERO;
            let mut cnt = 0.0_f32;
            for &nb in &nbrs[i] {
                if !is_border[i] || is_border[nb] {
                    sum += pos[nb];
                    cnt += 1.0;
                }
            }
            if cnt > 0.0 {
                let w = if is_border[i] { alpha * 0.65 } else { alpha };
                scratch[i] = pos[i].lerp(sum / cnt, w);
            }
        }
        pos.copy_from_slice(&scratch);
    }
}

/// Extrude an inward-turned hem bevel / rolled thickness rim along every open
/// boundary edge so collars, cuffs, and armor borders have solid 3D thickness
/// and never show dark hollow interior gaps.
fn extrude_inward_hem_rim(
    pos: &mut Vec<Vec3>,
    uvs: &mut Vec<Vec2>,
    idx: &mut Vec<u32>,
    ji: &mut Vec<[u16; 4]>,
    jw: &mut Vec<[f32; 4]>,
    depth_m: f32,
) {
    let normals = compute_smooth_normals(pos, idx);
    let mut directed: HashMap<(u32, u32), u32> = HashMap::with_capacity(idx.len());
    for tri in idx.as_chunks::<3>().0 {
        for k in 0..3 {
            let a = tri[k];
            let b = tri[(k + 1) % 3];
            *directed.entry((a, b)).or_insert(0) += 1;
        }
    }
    let mut border_edges: Vec<(u32, u32)> = Vec::new();
    for (&(a, b), &cnt) in &directed {
        if cnt == 1 && !directed.contains_key(&(b, a)) {
            border_edges.push((a, b));
        }
    }
    if border_edges.is_empty() {
        return;
    }

    border_edges.sort_unstable();
    let mut inner_map: HashMap<u32, u32> = HashMap::with_capacity(border_edges.len());
    for &(a, b) in &border_edges {
        for v in [a, b] {
            inner_map.entry(v).or_insert_with(|| {
                let ni = pos.len() as u32;
                let p = pos[v as usize] - normals[v as usize] * depth_m;
                pos.push(p);
                uvs.push(uvs[v as usize]);
                ji.push(ji[v as usize]);
                jw.push(jw[v as usize]);
                ni
            });
        }
    }
    for (a, b) in border_edges {
        let ia = inner_map[&a];
        let ib = inner_map[&b];
        // Winding faces outward along the beveled cuff lip
        idx.extend_from_slice(&[a, ia, ib, a, ib, b]);
    }
}

pub(crate) fn push_medallion(
    pos: &mut Vec<Vec3>,
    uvs: &mut Vec<Vec2>,
    idx: &mut Vec<u32>,
    center: Vec3,
    normal: Vec3,
    radius: f32,
    thick: f32,
) {
    let n = normal.normalize_or(Vec3::Z);
    let t = n.cross(Vec3::Y).normalize_or(Vec3::X);
    let b = n.cross(t).normalize_or(Vec3::Y);
    let segs = 12u32;
    let c_front = pos.len() as u32;
    pos.push(center + n * thick);
    uvs.push(Vec2::new(0.5, 0.5));
    let ring = pos.len() as u32;
    for s in 0..segs {
        let ang = (s as f32) / (segs as f32) * TAU;
        let (sn, cs) = ang.sin_cos();
        pos.push(center + (t * cs + b * sn) * radius + n * (thick * 0.45));
        uvs.push(Vec2::new(0.5 + cs * 0.45, 0.5 + sn * 0.45));
    }
    for s in 0..segs {
        let sn = (s + 1) % segs;
        idx.extend_from_slice(&[c_front, ring + s, ring + sn]);
    }
}

fn push_box(
    positions: &mut Vec<Vec3>,
    uvs: &mut Vec<Vec2>,
    indices: &mut Vec<u32>,
    center: Vec3,
    half: Vec3,
) {
    let base = positions.len() as u32;
    let corners = [
        Vec3::new(-half.x, -half.y, -half.z),
        Vec3::new(half.x, -half.y, -half.z),
        Vec3::new(half.x, half.y, -half.z),
        Vec3::new(-half.x, half.y, -half.z),
        Vec3::new(-half.x, -half.y, half.z),
        Vec3::new(half.x, -half.y, half.z),
        Vec3::new(half.x, half.y, half.z),
        Vec3::new(-half.x, half.y, half.z),
    ];
    for c in corners {
        positions.push(center + c);
        uvs.push(Vec2::new(0.5, 0.5));
    }
    let faces: &[[u32; 4]] = &[
        [4, 5, 6, 7],
        [1, 0, 3, 2],
        [5, 1, 2, 6],
        [0, 4, 7, 3],
        [7, 6, 2, 3],
        [0, 1, 5, 4],
    ];
    for f in faces {
        indices.extend_from_slice(&[
            base + f[0],
            base + f[1],
            base + f[2],
            base + f[0],
            base + f[2],
            base + f[3],
        ]);
    }
}

/// Build a high-precision, bone-attached multi-capsule cloth collision rig directly
/// from the character's deformed body & active clothing/armour clearances.
///
/// Uses 95th-percentile limb/torso surface radii, twin lateral torso capsules (oval
/// back/chest hull), pelvis hip-bridge & glute capsules, and 2-stage tapered thigh
/// capsules so skirts, tabards, and cloaks NEVER clip through thighs, glutes, back,
/// or shoulders in rest pose, Idle, or Walk animations!
#[allow(clippy::too_many_lines, clippy::similar_names)]
pub fn build_cloth_colliders(
    profile: &BodyProfile<'_>,
    torso_clearance: f32,
    has_armor: bool,
    has_boots: bool,
) -> Vec<ClothBoneCollider> {
    let mut out = Vec::with_capacity(18);
    let scale = profile.height / 1.75;

    let spine3 = profile.bone(&["spine_03", "chest", "spine_02"]);
    let spine1 = profile.bone(&["spine_01", "spine", "pelvis"]);
    let pelvis = profile.bone(&["pelvis", "hips"]);
    let waist_y = profile.waist_y();
    let collar_y = profile.collar_y();
    let mid_torso_y = f32::midpoint(waist_y, collar_y);

    // Helper: measure 95th-percentile radial distance from a bone segment over vertices in `reg`.
    let region_p95_radius =
        |reg: BodyRegion, a: Vec3, b: Vec3, t_lo: f32, t_hi: f32, fallback: f32| -> f32 {
            let seg = b - a;
            let len_sq = seg.length_squared().max(1e-6);
            let mut dists = Vec::new();
            for (q, &r) in profile
                .canonical
                .quads
                .iter()
                .zip(&profile.canonical.face_regions)
            {
                if r != reg {
                    continue;
                }
                for &vi in q {
                    let p = profile.deformed[vi as usize];
                    let t = (p - a).dot(seg) / len_sq;
                    if t >= t_lo && t <= t_hi {
                        let closest = a + seg * t.clamp(0.0, 1.0);
                        dists.push(p.distance(closest));
                    }
                }
            }
            if dists.is_empty() {
                return fallback;
            }
            dists.sort_by(f32::total_cmp);
            let idx = ((dists.len() as f32) * 0.94).floor() as usize;
            dists[idx.min(dists.len() - 1)].max(fallback * 0.6)
        };

    // 1. Twin lateral oval chest/back capsules (`spine_03`) + center spine capsule
    let (ch_side, _) = profile.torso_convex_point(mid_torso_y, FRAC_PI_2, torso_clearance);
    let (ch_back, _) = profile.torso_convex_point(mid_torso_y, PI, torso_clearance);
    let (ch_front, _) = profile.torso_convex_point(mid_torso_y, 0.0, torso_clearance);
    let ch_zc = f32::midpoint(ch_back.z, ch_front.z);
    let ch_rz = ((ch_front.z - ch_back.z) * 0.5).max(0.08 * scale);
    let ch_off_x = (ch_side.x.abs() - ch_rz).max(0.03 * scale);
    for &sign in &[-1.0_f32, 1.0_f32] {
        out.push(ClothBoneCollider {
            bone: spine3,
            bind_start: Vec3::new(sign * ch_off_x, mid_torso_y - 0.02 * scale, ch_zc),
            bind_end: Vec3::new(sign * ch_off_x, collar_y - 0.04 * scale, ch_zc),
            radius: ch_rz + 0.012 * scale,
        });
    }

    // 2. Twin lateral lower-back / waist capsules (`spine_01`)
    let (w_side, _) = profile.torso_convex_point(waist_y, FRAC_PI_2, torso_clearance);
    let (w_back, _) = profile.torso_convex_point(waist_y, PI, torso_clearance);
    let (w_front, _) = profile.torso_convex_point(waist_y, 0.0, torso_clearance);
    let w_zc = f32::midpoint(w_back.z, w_front.z);
    let w_rz = ((w_front.z - w_back.z) * 0.5).max(0.075 * scale);
    let w_off_x = (w_side.x.abs() - w_rz).max(0.025 * scale);
    for &sign in &[-1.0_f32, 1.0_f32] {
        out.push(ClothBoneCollider {
            bone: spine1,
            bind_start: Vec3::new(sign * w_off_x, waist_y - 0.02 * scale, w_zc),
            bind_end: Vec3::new(sign * w_off_x, mid_torso_y, w_zc),
            radius: w_rz + 0.012 * scale,
        });
    }

    // 3. Pelvis lateral hip-bridge + glute volume (`pelvis`) — positioned cleanly at hip/glute
    //    height below the belt so skirts & coattails flow out in a sleek A-line (zero hip shelf!).
    let hip_y = waist_y - 0.145 * scale;
    let hip_pad = 0.005 * scale;
    let (h_side, _) = profile.lower_convex_point(hip_y, FRAC_PI_2, hip_pad);
    let (h_back, _) = profile.lower_convex_point(hip_y, PI, hip_pad);
    let (h_front, _) = profile.lower_convex_point(hip_y, 0.0, hip_pad);
    let h_zc = f32::midpoint(h_back.z, h_front.z);
    let h_rz = ((h_front.z - h_back.z) * 0.44).clamp(0.068 * scale, 0.088 * scale);
    let h_off_x = (h_side.x.abs() - h_rz * 0.90).max(0.030 * scale);
    out.push(ClothBoneCollider {
        bone: pelvis,
        bind_start: Vec3::new(-h_off_x, hip_y, h_zc),
        bind_end: Vec3::new(h_off_x, hip_y, h_zc),
        radius: h_rz,
    });
    // Lower glute/crotch bridge protecting upper-thigh transition
    out.push(ClothBoneCollider {
        bone: pelvis,
        bind_start: Vec3::new(-h_off_x, hip_y - 0.055 * scale, h_zc - 0.006 * scale),
        bind_end: Vec3::new(h_off_x, hip_y - 0.055 * scale, h_zc - 0.006 * scale),
        radius: h_rz * 0.96,
    });

    // 4. 2-stage tapered thigh capsules + calf/boot capsules per leg (95th-percentile radii
    //    + trouser/boot clearance — 100% stops trousers & knees poking through skirts & cloaks!)
    for &is_left in &[true, false] {
        let side = if is_left { 1.0_f32 } else { -1.0_f32 };
        let th_bone = profile.bone(if is_left { &["thigh_l"] } else { &["thigh_r"] });
        let cf_bone = profile.bone(if is_left {
            &["calf_l", "shin_l"]
        } else {
            &["calf_r", "shin_r"]
        });
        let th_reg = if is_left {
            BodyRegion::ThighL
        } else {
            BodyRegion::ThighR
        };
        let sh_reg = if is_left {
            BodyRegion::ShinL
        } else {
            BodyRegion::ShinR
        };
        let hip_p = profile.bone_pos(
            if is_left { &["thigh_l"] } else { &["thigh_r"] },
            Vec3::new(side * 0.095, 0.49, 0.0),
        );
        let knee_p = profile.bone_pos(
            if is_left {
                &["calf_l", "shin_l"]
            } else {
                &["calf_r", "shin_r"]
            },
            Vec3::new(side * 0.095, 0.27, 0.0),
        );
        let ankle_p = profile.bone_pos(
            if is_left { &["foot_l"] } else { &["foot_r"] },
            Vec3::new(side * 0.095, 0.06, 0.0),
        );
        let th_start = hip_p.lerp(knee_p, 0.16);
        let mid_thigh = hip_p.lerp(knee_p, 0.50);
        let r_upper = (region_p95_radius(th_reg, hip_p, knee_p, 0.16, 0.52, 0.080 * scale)
            + 0.010 * scale)
            .min(0.092 * scale);
        let r_lower = (region_p95_radius(th_reg, hip_p, knee_p, 0.48, 1.0, 0.068 * scale)
            + 0.010 * scale)
            .min(0.080 * scale);
        out.push(ClothBoneCollider {
            bone: th_bone,
            bind_start: th_start,
            bind_end: mid_thigh,
            radius: r_upper,
        });
        out.push(ClothBoneCollider {
            bone: th_bone,
            bind_start: mid_thigh,
            bind_end: knee_p,
            radius: r_lower,
        });

        let boot_pad = if has_boots {
            0.022 * scale
        } else {
            0.012 * scale
        };
        let r_calf =
            region_p95_radius(sh_reg, knee_p, ankle_p, 0.0, 0.85, 0.060 * scale) + boot_pad;
        out.push(ClothBoneCollider {
            bone: cf_bone,
            bind_start: knee_p,
            bind_end: ankle_p,
            radius: r_calf,
        });

        // 5. Shoulder / upper-arm capsule (expanded when pauldrons are worn so cloaks never clip shoulders!)
        let ua_bone = profile.bone(if is_left {
            &["upperarm_l"]
        } else {
            &["upperarm_r"]
        });
        let ua_reg = if is_left {
            BodyRegion::UpperArmL
        } else {
            BodyRegion::UpperArmR
        };
        let sh_p = profile.bone_pos(
            if is_left {
                &["upperarm_l"]
            } else {
                &["upperarm_r"]
            },
            Vec3::new(side * 0.19, 0.81, 0.0),
        );
        let el_p = profile.bone_pos(
            if is_left {
                &["lowerarm_l", "forearm_l"]
            } else {
                &["lowerarm_r", "forearm_r"]
            },
            Vec3::new(side * 0.34, 0.72, 0.0),
        );
        let arm_pad = if has_armor {
            0.032 * scale
        } else {
            0.016 * scale
        };
        let r_arm = region_p95_radius(ua_reg, sh_p, el_p, 0.0, 0.9, 0.055 * scale) + arm_pad;
        out.push(ClothBoneCollider {
            bone: ua_bone,
            bind_start: sh_p,
            bind_end: el_p,
            radius: r_arm,
        });
    }

    out
}

/// Helper creating a [`MaterialBinding`] carrying Ashlar-style `"dye"`, `"trim"`,
/// and `"wear"` parameter overrides plus accurate [`PbrFallback`] values.
pub fn make_material_binding(
    key: &str,
    dye: [f32; 3],
    trim: Option<[f32; 3]>,
    metallic: f32,
    roughness: f32,
    wear: f32,
) -> MaterialBinding {
    let mut b = MaterialBinding::new(
        key,
        PbrFallback {
            base_color: [dye[0], dye[1], dye[2], 1.0],
            metallic,
            roughness,
            ior: 1.5,
            clearcoat: if metallic > 0.5 { 0.14 } else { 0.0 },
            clearcoat_roughness: 0.22,
        },
    )
    .with_param("dye", MaterialParam::Color(dye))
    .with_param("wear", MaterialParam::Float(wear));
    if let Some(t) = trim {
        b = b.with_param("trim", MaterialParam::Color(t));
    }
    b
}
