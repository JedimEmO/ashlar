//! Cloth draped at cook time: a sheet of particles relaxed under gravity onto
//! what it falls on, by position-based dynamics.
//!
//! The solver is the one every game cloth since Müller et al. has used:
//! particles on a grid, a distance constraint along every grid edge, across
//! both diagonals of every cell and between particles two apart along a row
//! or a column, solved Gauss-Seidel with XPBD's compliance so the stiffness
//! does not depend on the iteration count. It runs once, when the content
//! step cooks, and what it leaves is a grid of points: a
//! [`Shape::Grid`](ashlar::Shape::Grid) that the kernel, the cache key and the
//! level-of-detail ladder see as plain data.
//!
//! Three rules keep a drape a solid the kernel takes once it is thickened.
//! The layers of a fold keep two thicknesses apart, each particle held off the
//! other layer's triangle under or over it. No two particles two grid steps
//! apart come closer than that either, nor than 30 % of their rest distance,
//! so a crease rounds over about one cell instead of folding onto one grid
//! line, where its normal would be noise. And every free particle is tethered
//! to the pinned particle nearest it at rest, so a hanging curtain does not
//! sag longer than it is.
//!
//! It is deterministic on one machine. Everything is `f64`, the arithmetic of
//! the loop is `+ - * / sqrt` and comparisons, constraints are solved in one
//! fixed order, and nothing is threaded or iterated out of a hash map. Across
//! machines it is very likely the same and not promised.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "particles, triangle corners and grid indices, named as the solver texts name them"
)]

use ashlar::glam::DVec3;
use ashlar::{Geometry, GridBack, Pose, Sdf, ValidationError};
use serde::{Deserialize, Serialize};

/// Seconds a step of the solver stands for.
const DT: f64 = 1.0 / 120.0;
/// Share of its speed every particle keeps from one step to the next.
const DAMPING: f64 = 0.995;
/// Most particles one sheet may have.
pub const MAX_PARTICLES: usize = 20_000;
/// Deepest a drape may end inside a collider, as a share of its thickness.
const MAX_PENETRATION: f64 = 0.25;
/// Longest an edge may end over its rest length.
const MAX_STRETCH: f64 = 1.15;
/// The distance a particle keeps from the triangles of another layer of a
/// fold, as a multiple of the thickness: one thickness of solid and one of
/// air between the two sheets. At 5 cm a cell wraps a 3 cm rounded edge, and
/// two layers' triangles that far from flat cross each other with less room.
const LAYER_GAP: f64 = 2.0;

/// A sheet of cloth to drape: its size, how fine it is solved, where it
/// starts, what holds it and what it falls on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClothSpec {
    /// Rest size `[across, along]`, metres. The sheet starts flat in its own
    /// XZ plane, across along +X, along +Z, front facing +Y, its corner at
    /// the origin.
    pub size: [f64; 2],
    /// Particle spacing at rest, metres, `0.01..=0.2`; at most
    /// [`MAX_PARTICLES`] particles.
    pub spacing: f64,
    /// Where the flat sheet starts, in the part's frame.
    pub start: Pose,
    /// Folds made in the flat sheet before it falls, in order.
    pub folds: Vec<Fold>,
    /// Points held, in the part's frame.
    pub pins: Vec<Pin>,
    /// What it falls on, in the part's frame.
    pub colliders: Vec<Collider>,
    /// The solid's thickness, metres, and half of it the gap kept to every
    /// collider.
    pub thickness: f64,
    /// Stretch compliance; 0 is inextensible. Default 0.
    pub stretch: f64,
    /// Bend compliance; larger folds more. Default 1e-3 (linen); 4e-3 is
    /// wool, 2e-2 silk.
    pub bend: f64,
    /// Share of the tangential speed a contact takes away each step, `0..=1`.
    /// Default 0.6.
    pub friction: f64,
    /// Seeded rumple of the flat sheet before it falls, if any.
    pub rumple: Option<Rumple>,
    /// Metres a second squared, down -Y. Default 9.81.
    pub gravity: f64,
    /// Steps of 1/120 s, `1..=2000`. Default 240.
    pub steps: u32,
    /// Constraint passes a step, `1..=64`. Default 12.
    pub iterations: u32,
    /// Seeds the rumple and nothing else.
    pub seed: u64,
}

impl Default for ClothSpec {
    fn default() -> Self {
        Self {
            size: [1.0, 1.0],
            spacing: 0.05,
            start: Pose::default(),
            folds: Vec::new(),
            pins: Vec::new(),
            colliders: Vec::new(),
            thickness: 0.003,
            stretch: 0.0,
            bend: 1e-3,
            friction: 0.6,
            rumple: None,
            gravity: 9.81,
            steps: 240,
            iterations: 12,
            seed: 0,
        }
    }
}

/// A fold of the flat sheet along a line in rest space: the part on the
/// line's left (looking along `direction` from the front) is turned over onto
/// the rest, `gap` above it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fold {
    /// A rest-space point `[across, along]` on the fold line, metres.
    pub through: [f64; 2],
    /// The line's direction in rest space.
    pub direction: [f64; 2],
    /// How far above the sheet the turned part starts, metres.
    pub gap: f64,
}

/// Points held where they are put.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Pin {
    /// A run of an edge, as shares of its length `[from, to]`, laid evenly
    /// along the segment `to` (a shorter segment gathers the edge into
    /// pleats; a curtain on a rail).
    Edge {
        /// The edge.
        edge: Edge,
        /// Shares of the edge's length, `0 <= from <= to <= 1`.
        along: [f64; 2],
        /// The segment the run is laid along, part frame.
        to: [[f64; 3]; 2],
    },
    /// One rest-space point held at a part-frame position.
    Point {
        /// The rest-space point `[across, along]`, metres; the nearest
        /// particle is held.
        at: [f64; 2],
        /// Where it is held, part frame.
        to: [f64; 3],
    },
}

/// The four edges of the rest sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edge {
    /// `across = 0`, running along +Z.
    Left,
    /// `across = size[0]`, running along +Z.
    Right,
    /// `along = 0`, running along +X.
    Near,
    /// `along = size[1]`, running along +X.
    Far,
}

/// What cloth falls on. Analytic where it can be, a field where it cannot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Collider {
    /// A box with rounded edges, its centre and half extents under `pose`.
    RoundBox {
        /// The box's centre and orientation.
        pose: Pose,
        /// Half the box's size on each of its axes, rounding included.
        half: [f64; 3],
        /// Radius of every edge and corner, at most the smallest half extent.
        rounding: f64,
    },
    /// A capsule from `a` to `b`.
    Capsule {
        /// One end of the axis.
        a: [f64; 3],
        /// The other end.
        b: [f64; 3],
        /// Radius round the axis.
        radius: f64,
    },
    /// The half-space behind a plane through `point` facing `normal`: a floor.
    Plane {
        /// A point on the plane.
        point: [f64; 3],
        /// The side the cloth stays on.
        normal: [f64; 3],
    },
    /// Any field, sampled with a central-difference gradient. Slowest; use
    /// for a pillow.
    Field(Sdf),
}

/// Seeded value-noise heights given to the flat sheet before it falls.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rumple {
    /// Largest height, metres.
    pub amplitude: f64,
    /// Distance between the noise's lattice points, metres.
    pub wavelength: f64,
}

/// A solved sheet: the grid the front surface ended at, and how well it was
/// solved.
#[derive(Clone, Debug, PartialEq)]
pub struct Draped {
    /// Points a row, across the sheet.
    pub columns: usize,
    /// Rows, along the sheet.
    pub rows: usize,
    /// The front surface, row-major, part frame: the particles moved half
    /// the thickness out along their normals.
    pub points: Vec<[f64; 3]>,
    /// Rest-space UV of each point, metres: `[across, along]`.
    pub uvs: Vec<[f64; 2]>,
    /// The solid's thickness, metres.
    pub thickness: f64,
    /// How well it was solved.
    pub report: DrapeReport,
}

/// What a test holds a drape to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrapeReport {
    /// Deepest a particle's sheet face went into any collider, metres (0 is
    /// none).
    pub penetration: f64,
    /// Longest an edge ended over its rest length, as a ratio (1.0 is
    /// unstretched).
    pub stretch: f64,
    /// Closest two particles not within two grid steps of each other came,
    /// metres.
    pub closest: f64,
    /// Largest particle speed in the last step, metres a second: near zero is
    /// settled.
    pub residual: f64,
}

impl Draped {
    /// The solid: a [`Shape::Grid`](ashlar::Shape::Grid) thickened by
    /// `thickness` behind the front, with rest-space UVs, so the sheet's
    /// middle is where the particles are.
    pub fn geometry(&self) -> Geometry {
        Geometry::grid(
            self.points.clone(),
            u32::try_from(self.columns).unwrap_or(0),
            GridBack::Thickness(self.thickness),
        )
        .with_grid_uvs(self.uvs.clone())
    }
}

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

fn finite<const N: usize>(values: [f64; N]) -> bool {
    values.iter().all(|v| v.is_finite())
}

fn pose_is_sound(pose: Pose) -> bool {
    pose.translation.is_finite()
        && pose.rotation.is_finite()
        && (pose.rotation.length_squared() - 1.0).abs() < 1e-9
}

/// The grid's `(columns, rows)` for a spec whose size and spacing are sound.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a size over a spacing, both checked finite and positive and bounded first"
)]
fn grid_size(spec: &ClothSpec) -> (usize, usize) {
    let count = |length: f64| ((length / spec.spacing).round() as usize).max(1) + 1;
    (count(spec.size[0]), count(spec.size[1]))
}

#[allow(
    clippy::too_many_lines,
    reason = "every field of a spec, each refused at its own path"
)]
fn validate(spec: &ClothSpec) -> Result<(), ValidationError> {
    check(
        finite(spec.size) && spec.size.iter().all(|s| *s > 0.0),
        "cloth.size",
        "a sheet's size must be finite and positive",
    )?;
    check(
        spec.spacing.is_finite() && (0.01..=0.2).contains(&spec.spacing),
        "cloth.spacing",
        "particle spacing must be finite and in 0.01 to 0.2 m",
    )?;
    check(
        spec.size.iter().all(|s| *s >= spec.spacing),
        "cloth.size",
        "a sheet must be at least one spacing across and along",
    )?;
    check(
        // Four times the particle limit along one side: a bound that keeps the
        // count below from overflowing, before the exact count is checked.
        spec.size.iter().all(|s| *s / spec.spacing <= 80_000.0),
        "cloth.spacing",
        "the sheet has more than the 20000 particles one drape may have",
    )?;
    let (columns, rows) = grid_size(spec);
    check(
        columns * rows <= MAX_PARTICLES,
        "cloth.spacing",
        &format!(
            "the sheet has {} particles, over the 20000 one drape may have; raise the spacing",
            columns * rows
        ),
    )?;
    check(
        pose_is_sound(spec.start),
        "cloth.start",
        "the start pose must be finite with a unit rotation",
    )?;
    check(
        spec.thickness.is_finite()
            && (ashlar::grid::MIN_GRID_THICKNESS..=ashlar::grid::MAX_GRID_THICKNESS)
                .contains(&spec.thickness),
        "cloth.thickness",
        "thickness must be finite and in 0.0005 to 0.1 m",
    )?;
    check(
        spec.stretch.is_finite() && spec.stretch >= 0.0,
        "cloth.stretch",
        "stretch compliance must be finite and not negative",
    )?;
    check(
        spec.bend.is_finite() && spec.bend >= 0.0,
        "cloth.bend",
        "bend compliance must be finite and not negative",
    )?;
    check(
        spec.friction.is_finite() && (0.0..=1.0).contains(&spec.friction),
        "cloth.friction",
        "friction must be in 0 to 1",
    )?;
    check(
        spec.gravity.is_finite() && spec.gravity >= 0.0,
        "cloth.gravity",
        "gravity must be finite and not negative",
    )?;
    check(
        (1..=2000).contains(&spec.steps),
        "cloth.steps",
        "steps must be 1 to 2000",
    )?;
    check(
        (1..=64).contains(&spec.iterations),
        "cloth.iterations",
        "iterations must be 1 to 64",
    )?;
    if let Some(rumple) = spec.rumple {
        check(
            rumple.amplitude.is_finite()
                && rumple.amplitude >= 0.0
                && rumple.wavelength.is_finite()
                && rumple.wavelength > 0.0,
            "cloth.rumple",
            "a rumple's amplitude must be finite and not negative and its wavelength positive",
        )?;
    }
    let [w, l] = spec.size;
    for (k, fold) in spec.folds.iter().enumerate() {
        let at = format!("cloth.folds[{k}]");
        let [dx, dz] = fold.direction;
        check(
            finite(fold.through) && finite(fold.direction) && fold.gap.is_finite(),
            &at,
            "a fold must be finite",
        )?;
        check(
            dx.hypot(dz) > 1e-9,
            &at,
            "a fold's direction must not be zero",
        )?;
        check(
            fold.gap >= spec.thickness,
            &at,
            "a fold's gap must be at least the sheet's thickness",
        )?;
        // The line has to cut the sheet: some corner on each side of it.
        let side = |x: f64, z: f64| (x - fold.through[0]) * dz - (z - fold.through[1]) * dx;
        let sides = [side(0.0, 0.0), side(w, 0.0), side(0.0, l), side(w, l)];
        check(
            sides.iter().any(|s| *s > 1e-9) && sides.iter().any(|s| *s < -1e-9),
            &at,
            "the fold line misses the sheet",
        )?;
    }
    let mut held = vec![false; columns * rows];
    for (k, pin) in spec.pins.iter().enumerate() {
        let at = format!("cloth.pins[{k}]");
        let particles = match pin {
            Pin::Edge { along, to, .. } => {
                check(
                    finite(*along) && finite(to[0]) && finite(to[1]),
                    &at,
                    "an edge pin must be finite",
                )?;
                check(
                    0.0 <= along[0] && along[0] <= along[1] && along[1] <= 1.0,
                    &at,
                    "an edge pin's run must be shares 0 <= from <= to <= 1 of the edge",
                )?;
                edge_run(pin, columns, rows).0
            }
            Pin::Point { at: rest, to } => {
                check(
                    finite(*rest) && finite(*to),
                    &at,
                    "a point pin must be finite",
                )?;
                check(
                    (0.0..=w).contains(&rest[0]) && (0.0..=l).contains(&rest[1]),
                    &at,
                    "the pinned point is off the sheet",
                )?;
                vec![nearest_particle(*rest, spec, columns, rows)]
            }
        };
        check(!particles.is_empty(), &at, "the pin holds no particle")?;
        for i in particles {
            check(
                !held[i],
                &at,
                "two pins hold one particle; move one or shorten its run",
            )?;
            held[i] = true;
        }
    }
    for (k, collider) in spec.colliders.iter().enumerate() {
        let at = format!("cloth.colliders[{k}]");
        match collider {
            Collider::RoundBox {
                pose,
                half,
                rounding,
            } => {
                check(
                    pose_is_sound(*pose),
                    &at,
                    "a box's pose must be finite with a unit rotation",
                )?;
                check(
                    finite(*half) && half.iter().all(|h| *h > 0.0),
                    &at,
                    "a box's half extents must be finite and positive",
                )?;
                check(
                    rounding.is_finite()
                        && *rounding >= 0.0
                        && half.iter().all(|h| *rounding <= *h),
                    &at,
                    "a box's rounding must be finite, not negative and at most its smallest half extent",
                )?;
            }
            Collider::Capsule { a, b, radius } => check(
                finite(*a) && finite(*b) && radius.is_finite() && *radius > 0.0,
                &at,
                "a capsule must be finite with a positive radius",
            )?,
            Collider::Plane { point, normal } => check(
                finite(*point) && finite(*normal) && DVec3::from_array(*normal).length() > 1e-9,
                &at,
                "a plane must be finite with a normal that is not zero",
            )?,
            Collider::Field(field) => field.check(&format!("{at}.field"))?,
        }
    }
    Ok(())
}

/// The particles a pin holds and where it holds each, part frame.
fn edge_run(pin: &Pin, columns: usize, rows: usize) -> (Vec<usize>, Vec<DVec3>) {
    let Pin::Edge { edge, along, to } = pin else {
        return (Vec::new(), Vec::new());
    };
    let (count, index): (usize, Box<dyn Fn(usize) -> usize>) = match edge {
        Edge::Left => (rows, Box::new(move |k| k * columns)),
        Edge::Right => (rows, Box::new(move |k| k * columns + columns - 1)),
        Edge::Near => (columns, Box::new(|k| k)),
        Edge::Far => (columns, Box::new(move |k| (rows - 1) * columns + k)),
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a particle count far below 2^52"
    )]
    let last = (count - 1) as f64;
    let picked: Vec<usize> = (0..count)
        .filter(|&k| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "a particle index far below 2^52"
            )]
            let share = k as f64 / last;
            share >= along[0] - 1e-9 && share <= along[1] + 1e-9
        })
        .collect();
    let [a, b] = to.map(DVec3::from_array);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a particle count far below 2^52"
    )]
    let span = (picked.len().max(2) - 1) as f64;
    let targets = (0..picked.len())
        .map(|k| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "a particle index far below 2^52"
            )]
            let t = if picked.len() == 1 {
                0.0
            } else {
                k as f64 / span
            };
            a + (b - a) * t
        })
        .collect();
    (picked.into_iter().map(index).collect(), targets)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rest-space point on the sheet over a positive spacing"
)]
fn nearest_particle(at: [f64; 2], spec: &ClothSpec, columns: usize, rows: usize) -> usize {
    let (dx, dz) = spacings(spec, columns, rows);
    let c = ((at[0] / dx).round().max(0.0) as usize).min(columns - 1);
    let r = ((at[1] / dz).round().max(0.0) as usize).min(rows - 1);
    r * columns + c
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a particle count far below 2^52"
)]
fn spacings(spec: &ClothSpec, columns: usize, rows: usize) -> (f64, f64) {
    (
        spec.size[0] / (columns - 1) as f64,
        spec.size[1] / (rows - 1) as f64,
    )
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

/// Smooth value noise in `[-1, 1]` at lattice spacing one.
fn value_noise(x: f64, z: f64, seed: u64) -> f64 {
    let (fx, fz) = (x.floor(), z.floor());
    let (tx, tz) = (x - fx, z - fz);
    let ease = |t: f64| t * t * (3.0 - 2.0 * t);
    let (sx, sz) = (ease(tx), ease(tz));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a floored coordinate of a sheet in lattice units"
    )]
    let (ix, iz) = (fx as i64, fz as i64);
    let a = lattice(ix, iz, seed);
    let b = lattice(ix + 1, iz, seed);
    let c = lattice(ix, iz + 1, seed);
    let d = lattice(ix + 1, iz + 1, seed);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sz
}

/// Signed distance from `p` to a collider, outside positive, and the outward
/// direction there.
fn distance(collider: &Collider, p: DVec3) -> (f64, DVec3) {
    match collider {
        Collider::RoundBox {
            pose,
            half,
            rounding,
        } => {
            let local = pose.rotation.inverse() * (p - pose.translation);
            let inner = DVec3::from_array(*half) - DVec3::splat(*rounding);
            let sign = DVec3::new(
                if local.x < 0.0 { -1.0 } else { 1.0 },
                if local.y < 0.0 { -1.0 } else { 1.0 },
                if local.z < 0.0 { -1.0 } else { 1.0 },
            );
            let q = local.abs() - inner;
            let outside = q.max(DVec3::ZERO);
            let out_len = outside.length();
            let (d, n_local) = if out_len > 0.0 {
                (out_len - rounding, outside / out_len * sign)
            } else {
                // Inside the inner box: out through the nearest face.
                let axis = if q.x >= q.y && q.x >= q.z {
                    DVec3::X
                } else if q.y >= q.z {
                    DVec3::Y
                } else {
                    DVec3::Z
                };
                (q.max_element() - rounding, axis * sign)
            };
            (d, pose.rotation * n_local)
        }
        Collider::Capsule { a, b, radius } => {
            let (a, b) = (DVec3::from_array(*a), DVec3::from_array(*b));
            let ab = b - a;
            let len2 = ab.length_squared();
            let t = if len2 > 0.0 {
                ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let off = p - (a + ab * t);
            let len = off.length();
            let n = if len > 0.0 { off / len } else { DVec3::Y };
            (len - radius, n)
        }
        Collider::Plane { point, normal } => {
            let n = DVec3::from_array(*normal).normalize();
            ((p - DVec3::from_array(*point)).dot(n), n)
        }
        Collider::Field(field) => {
            const H: f64 = 1e-3;
            let d = field.eval(p);
            let g = DVec3::new(
                field.eval(p + DVec3::X * H) - field.eval(p - DVec3::X * H),
                field.eval(p + DVec3::Y * H) - field.eval(p - DVec3::Y * H),
                field.eval(p + DVec3::Z * H) - field.eval(p - DVec3::Z * H),
            );
            let len = g.length();
            (d, if len > 0.0 { g / len } else { DVec3::Y })
        }
    }
}

/// One distance constraint: two particles, a rest length and its compliance
/// over the step's time squared.
#[derive(Clone, Copy)]
struct Link {
    a: u32,
    b: u32,
    rest: f64,
    alpha: f64,
    /// Closest the two may come, held hard: a bend link keeps a crease from
    /// closing tighter than the sheet is thick.
    least: f64,
}

// set-up begins: the crease of a fold is laid out with a sine and a cosine,
// once, before the loop.

/// Lay the flat sheet out in its own frame, rumpled and folded, and say for
/// each particle which fold last turned it (0 for none) and whether it faces
/// up or down now.
fn rest_sheet(
    spec: &ClothSpec,
    columns: usize,
    rows: usize,
) -> (Vec<DVec3>, Vec<[f64; 2]>, Vec<u8>, Vec<f64>) {
    let (dx, dz) = spacings(spec, columns, rows);
    let mut points = Vec::with_capacity(columns * rows);
    let mut uvs = Vec::with_capacity(columns * rows);
    for r in 0..rows {
        for c in 0..columns {
            #[expect(
                clippy::cast_precision_loss,
                reason = "a particle index far below 2^52"
            )]
            let (x, z) = (c as f64 * dx, r as f64 * dz);
            let y = spec.rumple.map_or(0.0, |rumple| {
                rumple.amplitude
                    * value_noise(x / rumple.wavelength, z / rumple.wavelength, spec.seed)
            });
            points.push(DVec3::new(x, y, z));
            uvs.push([x, z]);
        }
    }
    let mut layer = vec![0_u8; points.len()];
    let mut facing = vec![1.0_f64; points.len()];
    for (k, fold) in spec.folds.iter().enumerate() {
        let dir = DVec3::new(fold.direction[0], 0.0, fold.direction[1]).normalize();
        // Left of the direction, seen from the front (+Y).
        let left = DVec3::new(dir.z, 0.0, -dir.x);
        let through = DVec3::new(fold.through[0], 0.0, fold.through[1]);
        let radius = fold.gap * 0.5;
        let half_turn = std::f64::consts::PI * radius;
        for (i, p) in points.iter_mut().enumerate() {
            let flat = DVec3::new(p.x, 0.0, p.z) - through;
            let d = flat.dot(left);
            if d <= 0.0 {
                continue;
            }
            let foot = through + dir * flat.dot(dir);
            // Round the crease as a half cylinder of the gap's diameter; the
            // rest lies flat on top, the same length from the line.
            let (across, up) = if d <= half_turn {
                let theta = d / radius;
                (radius * theta.sin(), radius - radius * theta.cos())
            } else {
                (-(d - half_turn), fold.gap)
            };
            // Everything already on the sheet rides along, upside down.
            let lift = p.y * facing[i];
            *p = foot + left * across + DVec3::Y * (up - lift);
            layer[i] = u8::try_from(k + 1).unwrap_or(u8::MAX);
            facing[i] = -facing[i];
        }
    }
    (points, uvs, layer, facing)
}

// set-up ends

/// The front normal of each particle: the normalised sum of the cross
/// products of the diagonals of the cells round it.
fn particle_normals(p: &[DVec3], columns: usize, rows: usize, out: &mut [DVec3]) {
    out.fill(DVec3::ZERO);
    for r in 0..rows - 1 {
        for c in 0..columns - 1 {
            let a = r * columns + c;
            let b = a + 1;
            let d = a + columns;
            let cc = d + 1;
            let n = (p[d] - p[b]).cross(p[cc] - p[a]);
            out[a] += n;
            out[b] += n;
            out[cc] += n;
            out[d] += n;
        }
    }
    for n in out.iter_mut() {
        let len = n.length();
        *n = if len > 0.0 { *n / len } else { DVec3::Y };
    }
}

/// Drape `spec`. Deterministic on one machine: `f64`, the arithmetic of the
/// loop is `+ - * / sqrt` only, constraints in a fixed order, no threads, no
/// hash-map iteration.
///
/// # Errors
///
/// By path: `cloth.size`, `cloth.spacing` (too many particles),
/// `cloth.thickness`, `cloth.folds[k]`, `cloth.pins[k]` (off the sheet, or two
/// pins on one particle), `cloth.colliders[k]`, `cloth.steps`,
/// `cloth.iterations`; and `cloth` when the result went into a collider by
/// more than a quarter of the thickness or stretched past 1.15.
#[allow(
    clippy::too_many_lines,
    reason = "the solver's set-up, its loop and its report read best in one place"
)]
pub fn drape(spec: &ClothSpec) -> Result<Draped, ValidationError> {
    validate(spec)?;
    let (columns, rows) = grid_size(spec);
    let n = columns * rows;
    let (dx, dz) = spacings(spec, columns, rows);
    let (rest, uvs, layer, facing) = rest_sheet(spec, columns, rows);
    let mut p: Vec<DVec3> = rest
        .iter()
        .map(|q| spec.start.transform_point(*q))
        .collect();
    let mut w = vec![1.0_f64; n];
    for pin in &spec.pins {
        let (held, targets) = match pin {
            Pin::Edge { .. } => edge_run(pin, columns, rows),
            Pin::Point { at, to } => (
                vec![nearest_particle(*at, spec, columns, rows)],
                vec![DVec3::from_array(*to)],
            ),
        };
        for (i, target) in held.into_iter().zip(targets) {
            p[i] = target;
            w[i] = 0.0;
        }
    }

    // Constraints in the order they are solved: rows, columns, shear, bend.
    let dt2 = DT * DT;
    let stretch = spec.stretch / dt2;
    let bend = spec.bend / dt2;
    let id = |r: usize, c: usize| u32::try_from(r * columns + c).unwrap_or(u32::MAX);
    let diagonal = dx.hypot(dz);
    // Two particles either side of a crease are the crease's diameter apart;
    // closer than the layers of a fold keep, the sheet folds onto one grid
    // line, its normal there is noise and its thickened back crosses its
    // front.
    let crease = LAYER_GAP * spec.thickness;
    let mut links = Vec::with_capacity(6 * n);
    for r in 0..rows {
        for c in 0..columns - 1 {
            links.push(Link {
                a: id(r, c),
                b: id(r, c + 1),
                rest: dx,
                alpha: stretch,
                least: 0.0,
            });
        }
    }
    for r in 0..rows - 1 {
        for c in 0..columns {
            links.push(Link {
                a: id(r, c),
                b: id(r + 1, c),
                rest: dz,
                alpha: stretch,
                least: 0.0,
            });
        }
    }
    for r in 0..rows - 1 {
        for c in 0..columns - 1 {
            links.push(Link {
                a: id(r, c),
                b: id(r + 1, c + 1),
                rest: diagonal,
                alpha: stretch,
                least: 0.0,
            });
            links.push(Link {
                a: id(r, c + 1),
                b: id(r + 1, c),
                rest: diagonal,
                alpha: stretch,
                least: 0.0,
            });
        }
    }
    for r in 0..rows {
        for c in 0..columns.saturating_sub(2) {
            links.push(Link {
                a: id(r, c),
                b: id(r, c + 2),
                rest: 2.0 * dx,
                alpha: bend,
                least: crease.max(0.6 * dx),
            });
        }
    }
    for r in 0..rows.saturating_sub(2) {
        for c in 0..columns {
            links.push(Link {
                a: id(r, c),
                b: id(r + 2, c),
                rest: 2.0 * dz,
                alpha: bend,
                least: crease.max(0.6 * dz),
            });
        }
    }
    let half = spec.thickness * 0.5;
    let layered = !spec.folds.is_empty();
    let reach = dx.max(dz);
    let layer_gap = LAYER_GAP * spec.thickness;
    let mut prev = p.clone();
    let mut v = vec![DVec3::ZERO; n];
    let mut lambda = vec![0.0_f64; links.len()];
    let mut contact = vec![DVec3::ZERO; n];
    let mut normals = vec![DVec3::Y; n];
    let mut contacts: Vec<Contact> = Vec::new();
    let tethers = tethers(&w, columns, dx, dz);
    let mut residual = 0.0_f64;

    // The solver's loop. Nothing in it may call a transcendental function, a
    // fused multiply-add or iterate a hash map: a test reads this source.
    // solver loop begins
    for _ in 0..spec.steps {
        for i in 0..n {
            prev[i] = p[i];
            if w[i] > 0.0 {
                v[i].y -= spec.gravity * DT;
                p[i] += v[i] * DT;
            }
        }
        lambda.fill(0.0);
        contact.fill(DVec3::ZERO);
        if layered {
            layer_contacts(&p, &layer, &facing, columns, rows, reach, &mut contacts);
        }
        for _ in 0..spec.iterations {
            for (link, lambda) in links.iter().zip(lambda.iter_mut()) {
                let (a, b) = (link.a as usize, link.b as usize);
                let wsum = w[a] + w[b];
                if wsum == 0.0 {
                    continue;
                }
                let delta = p[a] - p[b];
                let len = delta.length();
                if len == 0.0 {
                    continue;
                }
                let c = len - link.rest;
                let dl = (-c - link.alpha * *lambda) / (wsum + link.alpha);
                *lambda += dl;
                let push = delta * (dl / len);
                p[a] += push * w[a];
                p[b] -= push * w[b];
                if link.least > 0.0 {
                    let delta = p[a] - p[b];
                    let len = delta.length();
                    if len < link.least && len > 0.0 {
                        let push = delta * ((link.least - len) / (len * wsum));
                        p[a] += push * w[a];
                        p[b] -= push * w[b];
                    }
                }
            }
            for touch in &contacts {
                let a = touch.particle as usize;
                let [i, j, k] = touch.triangle.map(|t| t as usize);
                let [bi, bj, bk] = touch.weights;
                // The triangle's normal as its layer faces now, toward the
                // later layers.
                let n = (p[j] - p[i]).cross(p[k] - p[i]);
                let len = n.length();
                if len == 0.0 {
                    continue;
                }
                let up = n / len * touch.facing;
                let x = p[i] * bi + p[j] * bj + p[k] * bk;
                let s = (p[a] - x).dot(up) * touch.side;
                if s >= layer_gap || s < -reach {
                    continue;
                }
                let wsum = w[a] + w[i] * bi * bi + w[j] * bj * bj + w[k] * bk * bk;
                if wsum == 0.0 {
                    continue;
                }
                let fix = (layer_gap - s) / wsum * touch.side;
                p[a] += up * (fix * w[a]);
                p[i] -= up * (fix * w[i] * bi);
                p[j] -= up * (fix * w[j] * bj);
                p[k] -= up * (fix * w[k] * bk);
            }
            for tether in &tethers {
                let (a, anchor) = (tether.particle as usize, tether.anchor as usize);
                let delta = p[a] - p[anchor];
                let len = delta.length();
                if len > tether.reach {
                    p[a] = p[anchor] + delta * (tether.reach / len);
                }
            }
            for i in 0..n {
                if w[i] == 0.0 {
                    continue;
                }
                for collider in &spec.colliders {
                    let (d, normal) = distance(collider, p[i]);
                    if d < half {
                        p[i] += normal * (half - d);
                        contact[i] = normal;
                    }
                }
            }
        }
        residual = 0.0;
        for i in 0..n {
            if w[i] == 0.0 {
                v[i] = DVec3::ZERO;
                continue;
            }
            let mut vel = (p[i] - prev[i]) / DT;
            let normal = contact[i];
            if normal != DVec3::ZERO {
                let vn = vel.dot(normal);
                let tangent = vel - normal * vn;
                vel = normal * vn.max(0.0) + tangent * (1.0 - spec.friction);
            }
            v[i] = vel * DAMPING;
            residual = residual.max(v[i].length());
        }
    }
    // solver loop ends

    // The report.
    let mut penetration = 0.0_f64;
    for (i, q) in p.iter().enumerate() {
        if w[i] == 0.0 {
            continue;
        }
        for collider in &spec.colliders {
            let (d, _) = distance(collider, *q);
            penetration = penetration.max(half - d);
        }
    }
    let mut worst = 1.0_f64;
    for r in 0..rows {
        for c in 0..columns {
            let i = r * columns + c;
            if c + 1 < columns {
                worst = worst.max(p[i].distance(p[i + 1]) / dx);
            }
            if r + 1 < rows {
                worst = worst.max(p[i].distance(p[i + columns]) / dz);
            }
        }
    }
    let closest = closest_far_pair(&p, columns, reach.max(4.0 * spec.thickness));
    let report = DrapeReport {
        penetration: penetration.max(0.0),
        stretch: worst,
        closest,
        residual,
    };
    if report.penetration > MAX_PENETRATION * spec.thickness {
        return Err(refuse(
            "cloth",
            format!(
                "the drape ended {:.4} m inside a collider, over a quarter of its thickness; \
                 give it more steps, more iterations or a larger spacing",
                report.penetration
            ),
        ));
    }
    if report.stretch > MAX_STRETCH {
        return Err(refuse(
            "cloth",
            format!(
                "the drape stretched an edge to {:.3} of its rest length, past 1.15; \
                 move the pins closer or give it more iterations",
                report.stretch
            ),
        ));
    }
    particle_normals(&p, columns, rows, &mut normals);
    let points = p
        .iter()
        .zip(&normals)
        .map(|(q, nrm)| (*q + *nrm * half).to_array())
        .collect();
    Ok(Draped {
        columns,
        rows,
        points,
        uvs,
        thickness: spec.thickness,
        report,
    })
}

/// Cell of a uniform grid of side `size` that holds `p`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a floored coordinate of a sheet in cells"
)]
fn cell_of(p: DVec3, size: f64) -> [i64; 3] {
    [
        (p.x / size).floor() as i64,
        (p.y / size).floor() as i64,
        (p.z / size).floor() as i64,
    ]
}

/// Particles of the grid sorted by their cell of side `size`, so a lookup is
/// a binary search and the walk is in sorted order.
fn sorted_cells(p: &[DVec3], size: f64) -> Vec<([i64; 3], u32)> {
    let mut cells: Vec<([i64; 3], u32)> = p
        .iter()
        .enumerate()
        .map(|(i, q)| (cell_of(*q, size), u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    cells.sort_unstable();
    cells
}

/// Every particle in the 27 cells round `p`, in sorted order.
fn around(cells: &[([i64; 3], u32)], p: DVec3, size: f64) -> impl Iterator<Item = u32> + '_ {
    let [x, y, z] = cell_of(p, size);
    (-1..=1).flat_map(move |ox| {
        (-1..=1).flat_map(move |oy| {
            (-1..=1).flat_map(move |oz| {
                let key = [x + ox, y + oy, z + oz];
                let start = cells.partition_point(|(k, _)| *k < key);
                cells[start..]
                    .iter()
                    .take_while(move |(k, _)| *k == key)
                    .map(|(_, i)| *i)
            })
        })
    })
}

/// A particle held a distance off a triangle of another layer of a fold: above
/// it when the particle's layer is the later one (`side` 1), below it when it
/// is the earlier one (`side` -1).
#[derive(Clone, Copy)]
struct Contact {
    particle: u32,
    triangle: [u32; 3],
    /// Where the particle stands over the triangle, found at the step's start.
    weights: [f64; 3],
    /// The triangle's layer's facing: its normal times this points toward
    /// the later layers.
    facing: f64,
    side: f64,
}

/// A particle kept within its rest distance of the nearest pinned particle,
/// so a hanging sheet does not sag longer than it is.
#[derive(Clone, Copy)]
struct Tether {
    particle: u32,
    anchor: u32,
    reach: f64,
}

/// Every free particle's tether to the pinned particle nearest it at rest.
fn tethers(w: &[f64], columns: usize, dx: f64, dz: f64) -> Vec<Tether> {
    let anchors: Vec<usize> = (0..w.len()).filter(|&i| w[i] == 0.0).collect();
    if anchors.is_empty() {
        return Vec::new();
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a particle index far below 2^52"
    )]
    let rest = |i: usize| ((i % columns) as f64 * dx, (i / columns) as f64 * dz);
    (0..w.len())
        .filter(|&i| w[i] > 0.0)
        .map(|i| {
            let (x, z) = rest(i);
            let (reach, anchor) = anchors
                .iter()
                .map(|&a| {
                    let (ax, az) = rest(a);
                    (((x - ax) * (x - ax) + (z - az) * (z - az)).sqrt(), a)
                })
                .fold((f64::INFINITY, 0), |best, next| {
                    if next.0 < best.0 { next } else { best }
                });
            Tether {
                particle: u32::try_from(i).unwrap_or(u32::MAX),
                anchor: u32::try_from(anchor).unwrap_or(u32::MAX),
                reach,
            }
        })
        .collect()
}

/// The contacts between the layers of a fold for one step: each turned
/// particle against the earlier layer's triangle under it, and the earlier
/// layer's nearest particle against the turned layer's triangle over it, in
/// sorted order.
fn layer_contacts(
    p: &[DVec3],
    layer: &[u8],
    facing: &[f64],
    columns: usize,
    rows: usize,
    reach: f64,
    out: &mut Vec<Contact>,
) {
    out.clear();
    let cells = sorted_cells(p, reach);
    for &(_, i) in &cells {
        let a = i as usize;
        // Only a turned particle has a layer under it.
        if layer[a] == 0 {
            continue;
        }
        let mut best: Option<(f64, usize)> = None;
        for j in around(&cells, p[a], reach) {
            let b = j as usize;
            if layer[b] >= layer[a] || near_in_grid(a, b, columns) {
                continue;
            }
            let d2 = p[a].distance_squared(p[b]);
            if best.is_none_or(|(bd, bb)| d2.total_cmp(&bd).then(b.cmp(&bb)).is_lt()) {
                best = Some((d2, b));
            }
        }
        let Some((d2, b)) = best else {
            continue;
        };
        if d2 > 4.0 * reach * reach {
            continue;
        }
        let shape = Grid {
            p,
            layer,
            facing,
            columns,
            rows,
        };
        out.extend(shape.touch(a, b, 1.0));
        out.extend(shape.touch(b, a, -1.0));
    }
    out.sort_unstable_by_key(|c| (c.particle, c.triangle));
}

/// The particles and their layers, for finding a triangle under a particle.
struct Grid<'a> {
    p: &'a [DVec3],
    layer: &'a [u8],
    facing: &'a [f64],
    columns: usize,
    rows: usize,
}

impl Grid<'_> {
    /// The contact of `particle` with the nearest triangle of the cells round
    /// `near`, in `near`'s layer, that holds no grid neighbour of `particle`.
    fn touch(&self, particle: usize, near: usize, side: f64) -> Option<Contact> {
        let (r, c) = (near / self.columns, near % self.columns);
        let mut best: Option<(f64, [usize; 3], [f64; 3])> = None;
        for r0 in r.saturating_sub(1)..=r {
            for c0 in c.saturating_sub(1)..=c {
                if r0 + 1 >= self.rows || c0 + 1 >= self.columns {
                    continue;
                }
                let a = r0 * self.columns + c0;
                let (b, d) = (a + 1, a + self.columns);
                let cc = d + 1;
                for tri in [[a, d, cc], [a, cc, b]] {
                    if tri.iter().any(|&v| {
                        self.layer[v] != self.layer[near] || near_in_grid(particle, v, self.columns)
                    }) {
                        continue;
                    }
                    let [x, y, z] = tri.map(|v| self.p[v]);
                    let (closest, weights) = closest_on_triangle(self.p[particle], x, y, z);
                    let dist = closest.distance_squared(self.p[particle]);
                    if best.is_none_or(|(bd, _, _)| dist < bd) {
                        best = Some((dist, tri, weights));
                    }
                }
            }
        }
        let (_, tri, weights) = best?;
        Some(Contact {
            particle: u32::try_from(particle).ok()?,
            triangle: tri.map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            weights,
            facing: self.facing[near],
            side,
        })
    }
}

/// Closest point on triangle `abc` to `p` and its barycentric weights
/// (Ericson, Real-Time Collision Detection, 5.1.5).
fn closest_on_triangle(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> (DVec3, [f64; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

/// Whether two particles are within two grid steps of each other.
fn near_in_grid(a: usize, b: usize, columns: usize) -> bool {
    let (ra, ca) = (a / columns, a % columns);
    let (rb, cb) = (b / columns, b % columns);
    ra.abs_diff(rb) <= 2 && ca.abs_diff(cb) <= 2
}

/// The closest two particles not within two grid steps of each other came,
/// looked for within `reach`; `reach` when none is nearer.
fn closest_far_pair(p: &[DVec3], columns: usize, reach: f64) -> f64 {
    let cells = sorted_cells(p, reach);
    let mut closest = reach;
    for &(_, i) in &cells {
        let a = i as usize;
        for j in around(&cells, p[a], reach) {
            let b = j as usize;
            if a < b && !near_in_grid(a, b, columns) {
                closest = closest.min(p[a].distance(p[b]));
            }
        }
    }
    closest
}
