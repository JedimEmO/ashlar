//! Inflated shells: a pillow, a cushion, a mattress, a sleeping pad.
//!
//! A cushion is closed form, not simulated. Its plan is a rounded rectangle,
//! and a point's distance in from the seam sets its height: a quarter ellipse
//! up the boxed side where there is one, then a crown that is a lens when
//! `fullness` is 0 and a slab when it is 1. The bottom is the top mirrored, so
//! the two meet at the seam. The corners are pulled out into ears by bowing
//! the edges in, and dents, button tufts, wrinkles and a slump are laid on
//! top.
//!
//! The grid is graded: the ring at the seam is `resolution` apart along the
//! section, and the steps grow to four times that toward the middle, so the
//! rounded side gets its rows where it turns and the flat crown is cheap. A
//! line of the grid runs through every tuft and every dent, so a tuft is a
//! vertex pulled in by exactly its depth.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "particles, triangle corners and grid indices, named as the solver texts name them"
)]

use ashlar::glam::DVec3;
use ashlar::{Geometry, GridBack, ValidationError};
use serde::{Deserialize, Serialize};

/// An inflated shell: a pillow, a cushion, a mattress, a sleeping pad.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CushionSpec {
    /// Plan size `[x, z]`, metres.
    pub size: [f64; 2],
    /// Plan corner radius, metres.
    pub corner: f64,
    /// Thickness at the middle, metres.
    pub height: f64,
    /// Thickness at the seam: 0 is a knife-edge pillow, near `height` a boxed
    /// mattress.
    pub edge: f64,
    /// How flat the crown is, `0..=1`: 0 a lens, 1 a slab with rounded sides.
    pub fullness: f64,
    /// How far the corners are pinched into ears, `0..=1`.
    pub pinch: f64,
    /// Dents where a head lay or a hand sat.
    pub dents: Vec<Dent>,
    /// Button tufts pulled into the top: plan points.
    pub tufts: Vec<[f64; 2]>,
    /// How deep a tuft pulls the top in, metres.
    pub tuft_depth: f64,
    /// Leaning or folded over something: a bend of the whole shell about X,
    /// radians per metre.
    pub slump: f64,
    /// Spacing at the seam, metres; the crown is graded up to four times it.
    pub resolution: f64,
    /// Seeded small wrinkles along the seam, amplitude metres.
    pub wrinkle: f64,
    /// Seeds the wrinkles.
    pub seed: u64,
}

impl Default for CushionSpec {
    fn default() -> Self {
        Self {
            size: [0.6, 0.4],
            corner: 0.03,
            height: 0.14,
            edge: 0.0,
            fullness: 0.45,
            pinch: 0.5,
            dents: Vec::new(),
            tufts: Vec::new(),
            tuft_depth: 0.0,
            slump: 0.0,
            resolution: 0.02,
            wrinkle: 0.0,
            seed: 0,
        }
    }
}

/// A dent where a head lay or a hand sat.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dent {
    /// Centre in plan, metres, from the cushion's middle.
    pub at: [f64; 2],
    /// Radius, metres.
    pub radius: f64,
    /// Depth at the centre, metres.
    pub depth: f64,
}

/// How far the middle of an edge bows in at full pinch, as a share of the
/// half size across it.
const PINCH_BOW: f64 = 0.2;
/// The closest a dented top may come to the bottom, metres.
const MIN_SHELL: f64 = 0.002;
/// How much each step of the graded grid grows over the one before.
const GROWTH: f64 = 1.2;

fn refuse(path: &str, reason: impl Into<String>) -> ValidationError {
    ValidationError {
        path: path.into(),
        reason: reason.into(),
    }
}

fn check(condition: bool, path: &str, reason: &str) -> Result<(), ValidationError> {
    if condition {
        Ok(())
    } else {
        Err(refuse(path, reason))
    }
}

fn validate(spec: &CushionSpec) -> Result<(), ValidationError> {
    let [sx, sz] = spec.size;
    check(
        sx.is_finite() && sz.is_finite() && sx > 0.0 && sz > 0.0,
        "cushion.size",
        "a cushion's size must be finite and positive",
    )?;
    let (hx, hz) = (sx * 0.5, sz * 0.5);
    check(
        spec.resolution.is_finite() && (0.005..=0.2).contains(&spec.resolution),
        "cushion.resolution",
        "resolution must be finite and in 0.005 to 0.2 m",
    )?;
    check(
        hx.min(hz) >= 2.0 * spec.resolution,
        "cushion.size",
        "a cushion must be at least four resolutions across",
    )?;
    check(
        spec.corner.is_finite() && spec.corner >= 0.0 && spec.corner < hx.min(hz),
        "cushion.corner",
        "the corner radius must be finite, not negative and under half the smaller side",
    )?;
    check(
        spec.height.is_finite() && spec.height > 0.0 && spec.height < hx.min(hz),
        "cushion.height",
        "the height must be finite, positive and under half the smaller side",
    )?;
    check(
        spec.edge.is_finite() && spec.edge >= 0.0 && spec.edge <= spec.height,
        "cushion.edge",
        "the seam's thickness must be finite and in 0 to the height",
    )?;
    check(
        spec.fullness.is_finite() && (0.0..=1.0).contains(&spec.fullness),
        "cushion.fullness",
        "fullness must be in 0 to 1",
    )?;
    check(
        spec.pinch.is_finite() && (0.0..=1.0).contains(&spec.pinch),
        "cushion.pinch",
        "pinch must be in 0 to 1",
    )?;
    let inside = |[x, z]: [f64; 2]| x.is_finite() && z.is_finite() && x.abs() < hx && z.abs() < hz;
    for (k, dent) in spec.dents.iter().enumerate() {
        check(
            inside(dent.at)
                && dent.radius.is_finite()
                && dent.radius > 0.0
                && dent.depth.is_finite()
                && dent.depth >= 0.0
                && dent.depth < spec.height,
            &format!("cushion.dents[{k}]"),
            "a dent must sit inside the plan, with a positive radius and a depth under the height",
        )?;
    }
    for (k, tuft) in spec.tufts.iter().enumerate() {
        check(
            inside(*tuft),
            &format!("cushion.tufts[{k}]"),
            "a tuft must sit inside the plan",
        )?;
    }
    check(
        spec.tuft_depth.is_finite()
            && spec.tuft_depth >= 0.0
            && spec.tuft_depth < spec.height * 0.5,
        "cushion.tuft_depth",
        "a tuft's depth must be finite and in 0 to half the height",
    )?;
    check(
        spec.slump.is_finite()
            && spec.slump.abs() * hz < 1.2
            && spec.slump.abs() * spec.height < 0.5,
        "cushion.slump",
        "the slump must be finite and bend the cushion less than a third of a turn",
    )?;
    check(
        spec.wrinkle.is_finite() && spec.wrinkle >= 0.0 && spec.wrinkle < spec.height * 0.25,
        "cushion.wrinkle",
        "wrinkles must be finite and in 0 to a quarter of the height",
    )?;
    Ok(())
}

/// The section's half-height `distance` in from the seam: up the boxed side
/// as a quarter ellipse, then over the crown.
struct Section {
    side: f64,
    seam: f64,
    crown: f64,
    inradius: f64,
    k: f64,
}

impl Section {
    fn new(spec: &CushionSpec) -> Self {
        let inradius = spec.size[0].min(spec.size[1]) * 0.5;
        Self {
            side: (spec.edge * 0.5).min(0.45 * inradius),
            seam: spec.edge * 0.5,
            crown: spec.height * 0.5,
            inradius,
            k: 1.0 + 3.0 * spec.fullness,
        }
    }

    fn height(&self, distance: f64) -> f64 {
        let distance = distance.max(0.0);
        if self.side > 0.0 && distance < self.side {
            let t = 1.0 - distance / self.side;
            return self.seam * (1.0 - t * t).max(0.0).sqrt();
        }
        let d = ((distance - self.side) / (self.inradius - self.side)).clamp(0.0, 1.0);
        let rise = (1.0 - (1.0 - d).powf(self.k)).max(0.0).powf(1.0 / self.k);
        self.seam + (self.crown - self.seam) * rise
    }
}

/// Distances in from the seam along one half of an axis of half length
/// `half`, spaced so each step along the section is `resolution` at the seam
/// and grows to four times it, with a line through each of `lines`.
fn graded(section: &Section, half: f64, resolution: f64, lines: &[f64]) -> Vec<f64> {
    const SUB: f64 = 2e-4;
    let mut out = vec![0.0];
    let mut target = resolution * 0.5;
    let mut arc = 0.0;
    let (mut d, mut y) = (0.0_f64, section.height(0.0));
    let mut step = 0;
    while d < half {
        let next = (d + SUB).min(half);
        let ny = section.height(next);
        arc += (next - d).hypot(ny - y);
        d = next;
        y = ny;
        if arc >= target && half - d > 0.6 * target {
            out.push(d);
            arc = 0.0;
            step += 1;
            target = resolution * GROWTH.powi(step).min(4.0);
        }
    }
    // A line through each tuft and dent, and nothing so near it that a cell
    // would be a sliver.
    let floor = resolution * 0.4;
    for &line in lines {
        if line <= floor || half - line < floor * 0.5 {
            continue;
        }
        out.retain(|d| (*d - line).abs() >= floor || *d == 0.0);
        out.push(line);
    }
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

/// The coordinates along one axis of half length `half`: both sides' graded
/// distances, and the middle when the two would otherwise be far apart.
fn axis(section: &Section, half: f64, resolution: f64, marks: &[f64]) -> Vec<f64> {
    let near: Vec<f64> = marks
        .iter()
        .filter(|m| **m <= 0.0)
        .map(|m| half + m)
        .collect();
    let far: Vec<f64> = marks
        .iter()
        .filter(|m| **m > 0.0)
        .map(|m| half - m)
        .collect();
    let low = graded(section, half, resolution, &near);
    let high = graded(section, half, resolution, &far);
    let mut out: Vec<f64> = low.iter().map(|d| -half + d).collect();
    out.extend(high.iter().rev().map(|d| half - d));
    out.sort_by(f64::total_cmp);
    // Two lines a hair apart in the middle become one.
    let mut merged: Vec<f64> = Vec::with_capacity(out.len() + 1);
    for x in out {
        if let Some(last) = merged.last_mut()
            && x - *last < resolution * 0.4
        {
            *last = f64::midpoint(*last, x);
            continue;
        }
        merged.push(x);
    }
    if let Some(first) = merged.first_mut() {
        *first = -half;
    }
    if let Some(last) = merged.last_mut() {
        *last = half;
    }
    // The middle, every tuft and every dent stand on a line exactly, whatever
    // the merge above did to the lines round them.
    let floor = resolution * 0.4;
    for &mark in marks.iter().chain(&[0.0]) {
        if half - mark.abs() < floor {
            continue;
        }
        merged.retain(|x| (x - mark).abs() >= floor || (x.abs() - half).abs() < 1e-12);
        merged.push(mark);
    }
    merged.sort_by(f64::total_cmp);
    merged.dedup();
    // Fill a gap wider than the crown's step.
    let widest = resolution * 4.0;
    let mut filled = Vec::with_capacity(merged.len() + 4);
    for pair in merged.windows(2) {
        filled.push(pair[0]);
        let gap = pair[1] - pair[0];
        if gap > widest {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a small positive count of steps"
            )]
            let parts = (gap / (resolution * 4.0)).ceil() as usize;
            for k in 1..parts {
                #[expect(clippy::cast_precision_loss, reason = "a small count of steps")]
                filled.push(pair[0] + gap * k as f64 / parts as f64);
            }
        }
    }
    if let Some(last) = merged.last() {
        filled.push(*last);
    }
    filled
}

/// The metres along the section's surface to each coordinate of `axis`, from
/// the first: what a ticking stripe follows over the rounded side.
fn developed(section: &Section, axis: &[f64], half: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(axis.len());
    let mut total = 0.0;
    let mut prev = (axis[0], section.height(half - axis[0].abs()));
    for &x in axis {
        let y = section.height(half - x.abs());
        total += (x - prev.0).hypot(y - prev.1);
        out.push(total);
        prev = (x, y);
    }
    out
}

/// A deterministic hash of a lattice point to `[-1, 1]`.
fn lattice(x: i64, z: i64, seed: u64) -> f64 {
    #[expect(clippy::cast_sign_loss, reason = "the bits of a lattice index, hashed")]
    let mut h = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (z as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    #[expect(
        clippy::cast_precision_loss,
        reason = "the top 53 bits of a hash as a fraction"
    )]
    let unit = (h >> 11) as f64 / (1_u64 << 53) as f64;
    unit * 2.0 - 1.0
}

fn value_noise(x: f64, z: f64, seed: u64) -> f64 {
    let (fx, fz) = (x.floor(), z.floor());
    let ease = |t: f64| t * t * (3.0 - 2.0 * t);
    let (sx, sz) = (ease(x - fx), ease(z - fz));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a floored coordinate of a cushion in lattice units"
    )]
    let (ix, iz) = (fx as i64, fz as i64);
    let a = lattice(ix, iz, seed);
    let b = lattice(ix + 1, iz, seed);
    let c = lattice(ix, iz + 1, seed);
    let d = lattice(ix + 1, iz + 1, seed);
    let top = a + (b - a) * sx;
    top + (c + (d - c) * sx - top) * sz
}

/// A smooth dip of `depth` at its centre and none at `radius`.
fn dip(offset: f64, radius: f64, depth: f64) -> f64 {
    if offset >= radius {
        return 0.0;
    }
    let t = 1.0 - (offset / radius) * (offset / radius);
    depth * t * t
}

/// The shell as a [`Shape::Grid`](ashlar::Shape::Grid) with a
/// [`GridBack::Surface`] back, its plan centred on the origin, its bottom at
/// y = 0, with rest UVs in metres over the top and the bottom. Also the
/// closed seam path, for a piping sweep.
///
/// # Errors
///
/// By path: `cushion.size`, `cushion.corner`, `cushion.height`,
/// `cushion.edge`, `cushion.fullness`, `cushion.pinch`, `cushion.dents[k]`,
/// `cushion.tufts[k]`, `cushion.tuft_depth`, `cushion.slump`,
/// `cushion.resolution`, `cushion.wrinkle`; and `cushion` when the grid it
/// makes is over the points one grid may hold.
#[allow(
    clippy::too_many_lines,
    reason = "the plan, the section and every modifier of one shell"
)]
pub fn cushion(spec: &CushionSpec) -> Result<(Geometry, Vec<[f64; 3]>), ValidationError> {
    validate(spec)?;
    let section = Section::new(spec);
    let (hx, hz) = (spec.size[0] * 0.5, spec.size[1] * 0.5);
    let mut x_marks: Vec<f64> = spec.tufts.iter().map(|t| t[0]).collect();
    x_marks.extend(spec.dents.iter().map(|d| d.at[0]));
    let mut z_marks: Vec<f64> = spec.tufts.iter().map(|t| t[1]).collect();
    z_marks.extend(spec.dents.iter().map(|d| d.at[1]));
    let xs = axis(&section, hx, spec.resolution, &x_marks);
    let zs = axis(&section, hz, spec.resolution, &z_marks);
    let (columns, rows) = (xs.len(), zs.len());
    if 2 * columns * rows > ashlar::grid::MAX_GRID_POINTS {
        return Err(refuse(
            "cushion",
            format!(
                "the shell is a {columns} by {rows} grid, over the points one grid may hold; raise the resolution"
            ),
        ));
    }
    let us = developed(&section, &xs, hx);
    let vs = developed(&section, &zs, hz);
    let rc = spec.corner;
    let tuft_radius = 2.5 * spec.resolution;
    let mut top = Vec::with_capacity(columns * rows);
    let mut bottom = Vec::with_capacity(columns * rows);
    let mut uvs = Vec::with_capacity(columns * rows);
    for (r, &z) in zs.iter().enumerate() {
        for (c, &x) in xs.iter().enumerate() {
            let border = r == 0 || c == 0 || r + 1 == rows || c + 1 == columns;
            // Round the corners: the square past the straight sides maps onto
            // a quarter disc, its outer edges onto the arc.
            let (mut px, mut pz) = (x, z);
            let (dx, dz) = (x.abs() - (hx - rc), z.abs() - (hz - rc));
            if rc > 0.0 && dx > 0.0 && dz > 0.0 {
                let (u, v) = (dx / rc, dz / rc);
                let (mu, mv) = (
                    u * (1.0 - v * v * 0.5).sqrt(),
                    v * (1.0 - u * u * 0.5).sqrt(),
                );
                px = x.signum() * (hx - rc + mu * rc);
                pz = z.signum() * (hz - rc + mv * rc);
            }
            // In from the seam: the rounded rectangle's distance, exact zero
            // on the border.
            let distance = if border {
                0.0
            } else {
                let qx = px.abs() - (hx - rc);
                let qz = pz.abs() - (hz - rc);
                let outside = qx.max(0.0).hypot(qz.max(0.0));
                (-(outside + qx.max(qz).min(0.0) - rc)).max(0.0)
            };
            let mut up = section.height(distance);
            if !border {
                for dent in &spec.dents {
                    up -= dip(
                        (px - dent.at[0]).hypot(pz - dent.at[1]),
                        dent.radius,
                        dent.depth,
                    );
                }
                for tuft in &spec.tufts {
                    up -= dip(
                        (px - tuft[0]).hypot(pz - tuft[1]),
                        tuft_radius,
                        spec.tuft_depth,
                    );
                }
            }
            let mut down = -section.height(distance);
            if !border {
                up = up.max(down + MIN_SHELL);
            }
            if spec.wrinkle > 0.0 {
                let fade = (1.0 - distance / (4.0 * spec.resolution)).clamp(0.0, 1.0);
                let lambda = 4.0 * spec.resolution;
                let w =
                    spec.wrinkle * fade * fade * value_noise(px / lambda, pz / lambda, spec.seed);
                up += w;
                down += w;
            }
            // Bow the edges in so the corners stand out as ears.
            let bow = spec.pinch * PINCH_BOW;
            px *= 1.0 - bow * (1.0 - (pz / hz) * (pz / hz)).max(0.0);
            pz *= 1.0 - bow * (1.0 - (x / hx) * (x / hx)).max(0.0);
            top.push(DVec3::new(px, up, pz));
            bottom.push(DVec3::new(px, down, pz));
            uvs.push([us[c], vs[r]]);
        }
    }
    if spec.slump != 0.0 {
        let radius = 1.0 / spec.slump;
        for p in top.iter_mut().chain(bottom.iter_mut()) {
            let (s, c) = (spec.slump * p.z).sin_cos();
            let reach = radius - p.y;
            *p = DVec3::new(p.x, radius - reach * c, reach * s);
        }
    }
    let lowest = top
        .iter()
        .chain(&bottom)
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    let lift = DVec3::Y * -lowest;
    let points: Vec<[f64; 3]> = top.iter().map(|p| (*p + lift).to_array()).collect();
    let mut back: Vec<[f64; 3]> = bottom.iter().map(|p| (*p + lift).to_array()).collect();
    // The seam is one set of points.
    for r in 0..rows {
        for c in 0..columns {
            if r == 0 || c == 0 || r + 1 == rows || c + 1 == columns {
                back[r * columns + c] = points[r * columns + c];
            }
        }
    }
    let mut seam = Vec::with_capacity(2 * (rows + columns));
    seam.extend((0..columns).map(|c| points[c]));
    seam.extend((1..rows).map(|r| points[r * columns + columns - 1]));
    seam.extend(
        (0..columns - 1)
            .rev()
            .map(|c| points[(rows - 1) * columns + c]),
    );
    seam.extend((1..rows - 1).rev().map(|r| points[r * columns]));
    let geometry = Geometry::grid(
        points,
        u32::try_from(columns).unwrap_or(0),
        GridBack::Surface(back),
    )
    .with_grid_uvs(uvs);
    geometry.check().map_err(|e| refuse("cushion", e.reason))?;
    Ok((geometry, seam))
}
