//! Deterministic 3D value, FBM, ridged-multifractal and Voronoi cellular noise
//! primitives shared by rock and tree generators.

use glam::DVec3;

/// Mix an integer lattice coordinate and seed into a deterministic `[0.0, 1.0)`
/// scalar with zero platform dependence.
#[must_use]
#[expect(
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "intentional bit-mixing hash over signed lattice coordinates into [0, 1)"
)]
pub fn hash3(ix: i64, iy: i64, iz: i64, seed: u64) -> f64 {
    let mut h = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= (ix as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = h.rotate_left(27).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= (iy as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h = h.rotate_left(31).wrapping_mul(0xA5A3_5625_E3C1_7B29);
    h ^= (iz as u64).wrapping_mul(0x9E37_79B1_85EB_CA87);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
}

/// Deterministic 3D jitter vector in `[0.0, 1.0)^3` for a lattice cell.
#[must_use]
pub fn hash3_vec(ix: i64, iy: i64, iz: i64, seed: u64) -> DVec3 {
    DVec3::new(
        hash3(ix, iy, iz, seed),
        hash3(ix, iy, iz, seed.wrapping_add(0x517C_C1B7_2722_0A95)),
        hash3(ix, iy, iz, seed.wrapping_add(0x85EB_CA6B_C2B2_AE35)),
    )
}

#[inline]
fn quintic(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Smooth quintic-interpolated 3D value noise in `[0.0, 1.0]`.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    reason = "standard 3D trilinear lattice noise coordinates over finite prop dimensions"
)]
pub fn value3(p: DVec3, seed: u64) -> f64 {
    let f = p.floor();
    let ix = f.x as i64;
    let iy = f.y as i64;
    let iz = f.z as i64;
    let u = quintic(p.x - f.x);
    let v = quintic(p.y - f.y);
    let w = quintic(p.z - f.z);

    let c000 = hash3(ix, iy, iz, seed);
    let c100 = hash3(ix + 1, iy, iz, seed);
    let c010 = hash3(ix, iy + 1, iz, seed);
    let c110 = hash3(ix + 1, iy + 1, iz, seed);
    let c001 = hash3(ix, iy, iz + 1, seed);
    let c101 = hash3(ix + 1, iy, iz + 1, seed);
    let c011 = hash3(ix, iy + 1, iz + 1, seed);
    let c111 = hash3(ix + 1, iy + 1, iz + 1, seed);

    let x00 = c000 + (c100 - c000) * u;
    let x10 = c010 + (c110 - c010) * u;
    let x01 = c001 + (c101 - c001) * u;
    let x11 = c011 + (c111 - c011) * u;

    let y0 = x00 + (x10 - x00) * v;
    let y1 = x01 + (x11 - x01) * v;
    y0 + (y1 - y0) * w
}

/// Signed multi-octave fractional Brownian motion in `[-1.0, 1.0]`.
#[must_use]
pub fn fbm3(mut p: DVec3, octaves: u32, seed: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    for oct in 0..octaves.clamp(1, 8) {
        let s = seed.wrapping_add(u64::from(oct).wrapping_mul(0x9E37_79B9));
        sum += (value3(p, s) * 2.0 - 1.0) * amp;
        norm += amp;
        p = p * 2.03 + DVec3::new(13.7, 7.3, 19.1);
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

/// Sharp ridged multifractal noise in `[0.0, 1.0]` for rock crests and bark fissures.
#[must_use]
pub fn ridged3(mut p: DVec3, octaves: u32, seed: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut weight = 1.0;
    let mut norm = 0.0;
    for oct in 0..octaves.clamp(1, 8) {
        let s = seed.wrapping_add(u64::from(oct).wrapping_mul(0x517C_C1B7));
        let n = 1.0 - (value3(p, s) * 2.0 - 1.0).abs();
        let signal = n * n * weight;
        weight = (signal * 1.8).clamp(0.0, 1.0);
        sum += signal * amp;
        norm += amp;
        p = p * 2.11 + DVec3::new(5.9, 17.3, 11.7);
        amp *= 0.5;
    }
    if norm > 0.0 {
        (sum / norm).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Nearest and second-nearest 3D Voronoi cell distances `(f1, f2)` plus the
/// winning cell feature point, used to carve planar rock cleavage facets and
/// fracture crevices.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "floor() of finite world coordinates within realistic prop dimensions"
)]
pub fn voronoi3(p: DVec3, seed: u64) -> (f64, f64, DVec3) {
    let base = p.floor();
    let bx = base.x as i64;
    let by = base.y as i64;
    let bz = base.z as i64;

    let mut d1 = f64::INFINITY;
    let mut d2 = f64::INFINITY;
    let mut best_site = p;

    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cx = bx + dx;
                let cy = by + dy;
                let cz = bz + dz;
                let jitter = hash3_vec(cx, cy, cz, seed) * 0.82 + DVec3::splat(0.09);
                let site = DVec3::new(cx as f64, cy as f64, cz as f64) + jitter;
                let dist_sq = p.distance_squared(site);
                if dist_sq < d1 {
                    d2 = d1;
                    d1 = dist_sq;
                    best_site = site;
                } else if dist_sq < d2 {
                    d2 = dist_sq;
                }
            }
        }
    }
    (d1.sqrt(), d2.sqrt(), best_site)
}
