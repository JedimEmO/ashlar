//! Signed distance fields for each rock form, negative inside.
//!
//! The forms are built the way the rocks are: an angular boulder is a joint
//! block with a few corners broken off, the rest weathered round, and a crack
//! or two, and a rounded one an ellipsoid cut by gentle fracture planes; a
//! scree heap is a few fresh-fractured polyhedral stones; a crag is an
//! envelope of rock cut into blocks by bedding planes and two joint sets, each
//! block weathered back by its own amount and broken across its own face, the
//! joints open or grooved at the surface and closed inside; a hoodoo is a
//! pedestal, a bedded neck and an overhanging caprock. None of them is exact:
//! every field is a bound within a factor of about two of the distance, which
//! is all the mesher assumes.

#![expect(
    clippy::many_single_char_names,
    reason = "points, planes, radii and the rock's width, height and depth"
)]

use ashlar::glam::{DQuat, DVec3, EulerRot};

use crate::noise::{fbm3, hash3, hash3_vec};

/// A deterministic number in `[0, 1)` from a seed and two salts.
pub(super) fn rnd(seed: u64, a: i64, b: i64) -> f64 {
    hash3(a, b, 0x5ca1, seed)
}

/// A deterministic number in `[-1, 1)`.
fn sym(seed: u64, a: i64, b: i64) -> f64 {
    rnd(seed, a, b) * 2.0 - 1.0
}

/// Polynomial smooth maximum: `max(a, b)` with the crease rounded over `k`.
/// Never below `max(a, b)`.
pub(super) fn smax(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return a.max(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.max(b) + h * h * k * 0.25
}

/// Polynomial smooth minimum. Never above `min(a, b)`.
pub(super) fn smin(a: f64, b: f64, k: f64) -> f64 {
    -smax(-a, -b, k)
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The log-sum-exp maximum of `terms` over a softness `k`: on a face it is the
/// face's term, along an arris where two meet it sits `k ln 2` inside. Terms
/// within about `3 k` of the largest all pull on it, so a polytope's arrises
/// are rounded over about four times `k`.
fn lse(terms: &[f64], k: f64) -> f64 {
    let m = terms.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if k <= 0.0 || !m.is_finite() {
        return m;
    }
    let sum: f64 = terms
        .iter()
        .map(|&t| (t - m) / k)
        .filter(|&x| x > -30.0)
        .map(f64::exp)
        .sum();
    m + k * sum.ln()
}

/// An ellipsoid's distance bound (Quilez's): exact on the axes, within the
/// ratio of its radii elsewhere.
fn ellipsoid(q: DVec3, r: DVec3) -> f64 {
    let k0 = (q / r).length();
    let k1 = (q / (r * r)).length();
    if k1 < 1e-12 {
        -r.min_element()
    } else {
        k0 * (k0 - 1.0) / k1
    }
}

/// How far an ellipsoid of radii `r` reaches along the unit vector `n`.
fn ellipsoid_support(r: DVec3, n: DVec3) -> f64 {
    (r * n).length()
}

/// Weathering: a broad undulation of the whole surface and a finer pitting,
/// each a fractal noise, in metres outward.
#[derive(Clone, Debug)]
pub(super) struct Weathering {
    pub broad: f64,
    pub broad_wavelength: f64,
    pub fine: f64,
    pub fine_wavelength: f64,
    pub seed: u64,
}

impl Weathering {
    fn at(&self, p: DVec3) -> f64 {
        let mut d = 0.0;
        if self.broad > 0.0 {
            d += self.broad * fbm3(p / self.broad_wavelength, 3, self.seed);
        }
        if self.fine > 0.0 {
            d += self.fine * fbm3(p / self.fine_wavelength, 2, self.seed ^ 0x7f4a);
        }
        d
    }
}

/// A crack: a V groove along a plane that wanders a few widths either side,
/// `width` across at the surface and closing `depth` in, fading out over the
/// last half of its `reach` from its centre.
#[derive(Clone, Debug)]
struct Crack {
    normal: DVec3,
    offset: f64,
    centre: DVec3,
    reach: f64,
    width: f64,
    depth: f64,
    seed: u64,
}

impl Crack {
    /// Cut the crack into `f`, its width scaled by `fade`.
    fn apply(&self, q: DVec3, f: f64, fade: f64) -> f64 {
        let wander = 3.0 * self.width * fbm3(q / 0.35, 2, self.seed);
        let s = self.normal.dot(q) - self.offset - wander;
        let on_plane = q - self.normal * s;
        let along = on_plane.distance(self.centre);
        let w = fade * self.width * (1.0 - smoothstep(0.5 * self.reach, self.reach, along));
        if w <= 0.0 {
            return f;
        }
        f.max(w * (1.0 + f / self.depth) - s.abs())
    }
}

/// A convex stone: fracture planes cutting into an ellipsoid, every arris
/// rounded by `k`, in its own frame. How far the ellipsoid is inflated past
/// the planes decides what shows: a stone broken fresh is the planes alone,
/// and the ellipsoid only bounds it; a rolled one is the ellipsoid with a few
/// gentle flats.
#[derive(Clone, Debug)]
struct Stone {
    centre: DVec3,
    to_local: DQuat,
    radii: DVec3,
    planes: Vec<(DVec3, f64)>,
    k: f64,
    reach: f64,
    inflate: f64,
}

impl Stone {
    /// Planes from directions spread over the sphere, each cutting the
    /// ellipsoid `cut` of the way in along its normal; the ellipsoid itself
    /// is drawn `inflate` larger.
    #[expect(clippy::too_many_arguments, reason = "one stone's shape")]
    fn new(
        centre: DVec3,
        rotation: DQuat,
        radii: DVec3,
        k: f64,
        seed: u64,
        planes: u32,
        cut: [f64; 2],
        inflate: f64,
    ) -> Self {
        let mut out = Vec::new();
        let golden = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
        let count = planes.max(4);
        for i in 0..count {
            let ii = i64::from(i);
            let t = (f64::from(i) + 0.5) / f64::from(count);
            let y = 1.0 - 2.0 * t;
            let r = (1.0 - y * y).max(0.0).sqrt();
            let a = golden * f64::from(i) + 6.0 * rnd(seed, ii, 1);
            let jitter = (hash3_vec(ii, 2, 3, seed) - DVec3::splat(0.5)) * 0.5;
            let n = (DVec3::new(r * a.cos(), y, r * a.sin()) + jitter).normalize();
            let reach = ellipsoid_support(radii, n);
            // Mostly shallow, now and then deep: a few large breaks and many small.
            let depth = cut[0] + (cut[1] - cut[0]) * rnd(seed, ii, 4).powf(1.6);
            out.push((n, reach * (1.0 - depth)));
        }
        Self {
            centre,
            to_local: rotation.inverse(),
            radii,
            planes: out,
            k,
            reach: radii.max_element() * (1.0 + inflate) + k,
            inflate,
        }
    }

    /// A slab broken along its cleavage: two near-parallel faces `2 radii.y`
    /// apart, five to seven side faces leaning in or out by up to 30 degrees
    /// round an irregular outline, and a corner or two knocked off. The side
    /// faces meet the cleavage at acute and obtuse angles both, as scree does.
    fn slab(centre: DVec3, rotation: DQuat, radii: DVec3, k: f64, seed: u64, inflate: f64) -> Self {
        let mut planes = vec![
            (
                DVec3::new(0.12 * sym(seed, 1, 1), 1.0, 0.12 * sym(seed, 1, 2)).normalize(),
                radii.y,
            ),
            (
                DVec3::new(0.12 * sym(seed, 2, 1), -1.0, 0.12 * sym(seed, 2, 2)).normalize(),
                radii.y * (0.8 + 0.4 * rnd(seed, 2, 3)),
            ),
        ];
        let sides = 5 + u32::from(rnd(seed, 3, 1) > 0.33) + u32::from(rnd(seed, 3, 1) > 0.67);
        let turn = std::f64::consts::TAU * rnd(seed, 3, 2);
        for j in 0..sides {
            let ji = i64::from(j);
            let a = turn
                + std::f64::consts::TAU * (f64::from(j) + 0.35 * sym(seed, 4, ji))
                    / f64::from(sides);
            let lean = 0.55 * sym(seed, 5, ji);
            let n = DVec3::new(a.cos(), lean, a.sin()).normalize();
            let reach = (radii.x * a.cos()).hypot(radii.z * a.sin());
            planes.push((n, reach * (0.72 + 0.28 * rnd(seed, 6, ji))));
        }
        for j in 0..=u32::from(rnd(seed, 7, 0) > 0.5) {
            let ji = i64::from(j);
            let a = std::f64::consts::TAU * rnd(seed, 8, ji);
            let n = DVec3::new(a.cos(), 0.9 * sym(seed, 9, ji).signum(), a.sin()).normalize();
            planes.push((
                n,
                ellipsoid_support(radii, n) * (0.62 + 0.15 * rnd(seed, 10, ji)),
            ));
        }
        Self {
            centre,
            to_local: rotation.inverse(),
            radii,
            planes,
            k,
            reach: radii.max_element() * (1.0 + inflate) + k,
            inflate,
        }
    }

    /// A joint block: three pairs of near-orthogonal joint faces at its half
    /// extents, a few fracture faces across its corners, and its corners
    /// rounded off by an ellipsoid `inflate` larger than the box's radii, as a
    /// corestone weathers in the ground.
    fn block(
        centre: DVec3,
        rotation: DQuat,
        radii: DVec3,
        k: f64,
        seed: u64,
        fractures: u32,
        inflate: f64,
    ) -> Self {
        let mut planes = Vec::new();
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let ai = i64::try_from(axis).unwrap_or(0) * 2 + i64::from(side > 0.0);
                let mut n = (hash3_vec(ai, 11, 13, seed) - DVec3::splat(0.5)) * 0.5;
                n[axis] = side;
                let n = n.normalize();
                planes.push((n, radii[axis] * (0.86 + 0.14 * rnd(seed, ai, 14))));
            }
        }
        for j in 0..fractures {
            let ji = i64::from(j);
            let corner = DVec3::new(
                sym(seed, ji, 15).signum(),
                sym(seed, ji, 16).signum().max(0.2),
                sym(seed, ji, 17).signum(),
            );
            let n = (corner + (hash3_vec(ji, 18, 19, seed) - DVec3::splat(0.5)) * 0.9).normalize();
            let reach = (radii * n).abs().element_sum();
            planes.push((n, reach * (0.62 + 0.22 * rnd(seed, ji, 20))));
        }
        // An ellipsoid through the box's corners is `sqrt(3)` times its radii;
        // at 1.15 to 1.7 times it takes the corners off and leaves the faces.
        // It is tighter over the top, which weathers to a dome.
        Self {
            centre,
            to_local: rotation.inverse(),
            radii: radii * DVec3::new(1.15, 0.75, 1.15),
            planes,
            k,
            reach: radii.length() + k,
            inflate,
        }
    }

    fn eval(&self, p: DVec3) -> f64 {
        let q = self.to_local * (p - self.centre);
        let mut terms = [0.0; 24];
        terms[0] = ellipsoid(q, self.radii * (1.0 + self.inflate));
        let mut n = 1;
        for &(normal, d) in self.planes.iter().take(23) {
            terms[n] = normal.dot(q) - d;
            n += 1;
        }
        // A quarter of `k`, so arrises round over about `k`.
        lse(&terms[..n], 0.25 * self.k)
    }

    /// A bound below the stone's field: its bounding sphere, at half weight
    /// because a plane's distance can be half the true distance off a corner.
    fn lower_bound(&self, p: DVec3) -> f64 {
        (p.distance(self.centre) - self.reach) * 0.5
    }
}

/// A field boulder, an erratic or a river boulder: one stone with a weathered
/// skin and cracks.
#[derive(Clone, Debug)]
pub(super) struct BoulderField {
    body: Stone,
    /// How far the body is bent about, so no fracture face is quite flat.
    warp: f64,
    warp_wavelength: f64,
    weathering: Weathering,
    cracks: Vec<Crack>,
    floor: f64,
    /// Below this height the skin fades out over a tenth of the height: the
    /// root is only ever seen through the seat's edge, and detail there would
    /// spend triangles on what is buried.
    root: f64,
    min: DVec3,
    max: DVec3,
}

/// What a boulder is made from.
pub(super) struct BoulderShape {
    pub dimensions: [f64; 3],
    pub seed: u64,
    /// `0` rolled smooth in a river, `1` freshly broken.
    pub angularity: f64,
    /// Weathering relief, `0..=0.5` as the spec's roughness.
    pub roughness: f64,
    /// How far the body's centre stands above the ground, as a fraction of its height.
    pub rise: f64,
    /// How many cracks run across it.
    pub cracks: u32,
    /// The near level's lattice cell: arrises are rounded over at least a
    /// cell and a half, and cracks are at least two cells wide, so they resolve.
    pub cell: f64,
}

impl BoulderField {
    #[expect(
        clippy::too_many_lines,
        reason = "one block's dimensions, corner breaks and cracks, drawn in order"
    )]
    pub fn new(shape: &BoulderShape) -> Self {
        let [w, h, d] = shape.dimensions;
        let seed = shape.seed;
        let ang = shape.angularity.clamp(0.0, 1.0);
        let size = w.min(h).min(d);
        // The body stands so its top is at about 0.75 h and its base, which
        // the floor cuts, is in the ground; a rooted block is widest about
        // where it leaves the ground and a resting one above that.
        let radii = DVec3::new(
            0.5 * w,
            0.5 * h * (1.0 + 0.36 * (1.0 - shape.rise)),
            0.5 * d,
        ) * DVec3::new(
            1.0 + 0.04 * sym(seed, 1, 1),
            1.0,
            1.0 + 0.04 * sym(seed, 1, 2),
        );
        let centre = DVec3::new(
            0.03 * w * sym(seed, 2, 1),
            0.75 * h - radii.y,
            0.03 * d * sym(seed, 2, 2),
        );
        let rotation = DQuat::from_euler(
            EulerRot::YXZ,
            std::f64::consts::TAU * rnd(seed, 3, 1),
            0.06 * sym(seed, 3, 2),
            0.06 * sym(seed, 3, 3),
        );
        // An angular boulder is a joint block with a few corners broken off,
        // its other corners weathered round, the more so the less angular it
        // is. A rolled one keeps only gentle flats and rounds over a third of
        // its size.
        let k = (size * (0.03 + 0.32 * (1.0 - ang).powf(1.3))).max(1.5 * shape.cell);
        let body = if ang >= 0.45 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "two to five"
            )]
            let fractures = 2 + (ang * 3.0).round() as u32;
            let inflate = (0.6 * (ang - 0.45)).max(0.0);
            Stone::block(
                centre,
                rotation,
                radii * 0.94,
                k,
                seed.wrapping_add(17),
                fractures,
                inflate,
            )
        } else {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "six to fourteen"
            )]
            let planes = 6 + (ang * 8.0).round() as u32;
            let cut = [0.03 + 0.08 * ang, 0.08 + 0.36 * ang];
            Stone::new(
                centre,
                rotation,
                radii,
                k,
                seed.wrapping_add(17),
                planes,
                cut,
                0.4 * ang * ang,
            )
        };
        let rough = shape.roughness.clamp(0.0, 0.5);
        let weathering = Weathering {
            broad: size * (0.015 + 0.2 * rough) * (0.4 + 0.6 * ang),
            broad_wavelength: 0.45 * size,
            fine: (0.003 + 0.06 * rough * ang) * size.min(2.0),
            fine_wavelength: 0.12 * size.min(2.0),
            seed: seed.wrapping_add(29),
        };
        let mut cracks = Vec::new();
        for c in 0..shape.cracks {
            let ci = i64::from(c);
            let n = (hash3_vec(ci, 7, 11, seed) - DVec3::splat(0.5))
                .try_normalize()
                .unwrap_or(DVec3::X);
            let n = DVec3::new(n.x, n.y * 0.4, n.z).normalize();
            let offset = 0.25 * size * sym(seed, 40 + ci, 1);
            cracks.push(Crack {
                normal: n,
                offset,
                // In the body's frame, about a third of the way up the boulder.
                centre: n * offset + DVec3::Y * (0.3 * h - centre.y),
                reach: 0.45 * w.max(d) * (0.7 + 0.5 * rnd(seed, 41 + ci, 2)),
                width: (0.018 * size.sqrt()).max(2.5 * shape.cell)
                    * (0.8 + 0.4 * rnd(seed, 42 + ci, 3)),
                // No deeper than it is wide: a deep, thin groove is two walls
                // close enough for the simplifier to pinch together.
                depth: (0.018 * size.sqrt()).max(2.5 * shape.cell) * 1.1,
                seed: seed.wrapping_add(43 + u64::from(c)),
            });
        }
        let floor = -0.30 * h;
        let margin = DVec3::splat(weathering.broad + weathering.fine + k + 0.05 * size);
        let reach = radii + margin;
        let min = DVec3::new(
            centre.x - reach.max_element(),
            floor,
            centre.z - reach.max_element(),
        );
        let max = DVec3::new(
            centre.x + reach.max_element(),
            centre.y + reach.max_element(),
            centre.z + reach.max_element(),
        );
        Self {
            body,
            warp: 0.05 * size * (0.3 + 0.7 * ang),
            warp_wavelength: 0.6 * size,
            weathering,
            cracks,
            floor,
            root: -0.1 * h,
            min,
            max,
        }
    }

    pub fn eval(&self, p: DVec3) -> f64 {
        let w = p / self.warp_wavelength;
        let seed = self.weathering.seed ^ 0x3c;
        let bent = p + DVec3::new(
            fbm3(w, 2, seed),
            fbm3(w + DVec3::splat(31.7), 2, seed),
            fbm3(w + DVec3::splat(63.1), 2, seed),
        ) * self.warp;
        let skin = smoothstep(self.root, 0.0, p.y);
        let mut f = self.body.eval(bent) - skin * self.weathering.at(p);
        if skin > 0.0 {
            let q = p - self.body.centre;
            for crack in &self.cracks {
                f = crack.apply(q, f, skin);
            }
        }
        f.max(self.floor - p.y)
    }

    pub fn bounds(&self) -> (DVec3, DVec3) {
        (self.min, self.max)
    }
}

/// A heap of fresh scree: a few angular stones, some resting on others.
#[derive(Clone, Debug)]
pub(super) struct TalusField {
    stones: Vec<Stone>,
    weathering: Weathering,
    floor: f64,
    min: DVec3,
    max: DVec3,
}

impl TalusField {
    pub fn new(
        dimensions: [f64; 3],
        seed: u64,
        angularity: f64,
        roughness: f64,
        cell: f64,
    ) -> Self {
        let [w, h, d] = dimensions;
        let ang = angularity.clamp(0.0, 1.0);
        let span = w.max(d);
        // Sizes fall off from the largest stone; positions are spread over
        // the footprint with the large ones toward the back.
        let sizes = [0.50, 0.42, 0.36, 0.31, 0.27, 0.23, 0.19];
        let mut stones: Vec<Stone> = Vec::new();
        for (i, &s) in sizes.iter().enumerate() {
            let ii = i64::try_from(i).unwrap_or(0);
            let size = s * span * (0.9 + 0.2 * rnd(seed, ii, 10));
            // Platy and elongate, as scree breaks along its cleavage.
            let radii = DVec3::new(
                0.5 * size,
                0.5 * size * (0.42 + 0.26 * rnd(seed, ii, 11)),
                0.5 * size * (0.62 + 0.3 * rnd(seed, ii, 12)),
            );
            let radii = radii * DVec3::new(1.0, (h / (0.5 * span)).clamp(0.6, 1.4), 1.0);
            let mut best = DVec3::ZERO;
            let mut best_score = f64::NEG_INFINITY;
            for attempt in 0..8 {
                let a = i64::from(attempt);
                let x = 0.5 * w * 0.62 * sym(seed, ii * 16 + a, 13);
                let z = 0.5 * d * 0.62 * sym(seed, ii * 16 + a, 14) + 0.1 * d * (1.0 - s * 2.0);
                let c = DVec3::new(x, 0.0, z);
                let clearance = stones
                    .iter()
                    .map(|o| {
                        (DVec3::new(o.centre.x, 0.0, o.centre.z).distance(c) - 0.6 * o.radii.x)
                            .max(0.0)
                    })
                    .fold(f64::INFINITY, f64::min);
                let score = if stones.is_empty() {
                    -c.length()
                } else {
                    clearance.min(0.4 * size) - 0.2 * c.length()
                };
                if score > best_score {
                    best_score = score;
                    best = c;
                }
            }
            // A stone sits with a third to a half of its thickness buried, or
            // leans on one already placed.
            let rest = stones
                .iter()
                .filter(|o| {
                    DVec3::new(o.centre.x, 0.0, o.centre.z).distance(best) < o.radii.x * 0.9
                })
                .map(|o| o.centre.y + o.radii.y * 0.55)
                .fold(0.0_f64, f64::max);
            let y = rest + radii.y * (0.35 + 0.4 * rnd(seed, ii, 15));
            let rotation = DQuat::from_euler(
                EulerRot::YXZ,
                std::f64::consts::TAU * rnd(seed, ii, 16),
                0.45 * sym(seed, ii, 17),
                0.45 * sym(seed, ii, 18),
            );
            // A fresh break's arris is a centimetre or so; the lattice is
            // fine enough that 1.2 cells still resolves it.
            let k = (size * (0.025 + 0.09 * (1.0 - ang))).max(1.2 * cell);
            stones.push(Stone::slab(
                DVec3::new(best.x, y, best.z),
                rotation,
                radii,
                k,
                seed.wrapping_add(101 + i as u64 * 31),
                0.3 + 0.3 * ang,
            ));
        }
        let rough = roughness.clamp(0.0, 0.5);
        let weathering = Weathering {
            broad: 0.004 + 0.02 * rough * span.min(2.0),
            broad_wavelength: 0.35 * span,
            fine: 0.002 + 0.008 * rough,
            fine_wavelength: 0.09,
            seed: seed.wrapping_add(7),
        };
        let floor = -0.30 * h;
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for s in &stones {
            min = min.min(s.centre - DVec3::splat(s.reach));
            max = max.max(s.centre + DVec3::splat(s.reach));
        }
        min.y = min.y.max(floor);
        Self {
            stones,
            weathering,
            floor,
            min,
            max,
        }
    }

    pub fn eval(&self, p: DVec3) -> f64 {
        let mut best = f64::INFINITY;
        for s in &self.stones {
            if s.lower_bound(p) >= best {
                continue;
            }
            best = best.min(s.eval(p));
        }
        (best - self.weathering.at(p)).max(self.floor - p.y)
    }

    pub fn bounds(&self) -> (DVec3, DVec3) {
        (self.min, self.max)
    }
}

/// One block of a crag, between two bed planes and two joints of each set.
#[derive(Clone, Copy, Debug)]
struct Block {
    centre: DVec3,
    recess: f64,
    tilt: DVec3,
    /// How much of each of the two face noises the block's face carries, so
    /// neighbouring blocks break differently and step against each other at
    /// the joint between them.
    face: [f64; 2],
    /// A plane taking a corner off the block's exposed face, as `(normal,
    /// offset)`: the block is cut where `normal . p > offset`.
    chip: Option<(DVec3, f64)>,
}

/// The bed planes of a formation: boundaries along the strata normal, and how
/// far each bed weathers back.
#[derive(Clone, Debug)]
pub(super) struct Bedding {
    pub normal: DVec3,
    pub bounds: Vec<f64>,
    /// Weathering back of each bed, in metres; soft beds go further.
    pub recess: Vec<f64>,
}

impl Bedding {
    /// Beds `h / frequency / (1 + strength)` thick (0.22-0.9 m, the lower
    /// bound times `unit` on a small formation), each 65-135 % of that, from
    /// well below the ground to above the top. About two in five are soft and
    /// weather back up to `strength * 0.42` m.
    #[expect(clippy::too_many_arguments, reason = "one formation's beds")]
    pub fn new(
        h: f64,
        frequency: f64,
        strength: f64,
        seed: u64,
        normal: DVec3,
        below: f64,
        above: f64,
        unit: f64,
    ) -> Self {
        let strength = strength.clamp(0.0, 1.0);
        let mean = (h / frequency.max(0.5) / (1.0 + strength)).clamp(0.22 * unit, 0.9);
        let mut bounds = vec![below - rnd(seed, 900, 0) * mean];
        let mut recess = Vec::new();
        let mut k = 0_i64;
        while bounds.last().copied().unwrap_or(0.0) < above {
            let last = bounds.last().copied().unwrap_or(0.0);
            bounds.push(last + mean * (0.65 + 0.7 * rnd(seed, 1000 + k, 0)));
            let soft = rnd(seed, 2000 + k, 0) > 0.6;
            recess.push(if soft {
                strength * (0.16 + 0.26 * rnd(seed, 3000 + k, 0))
            } else {
                strength * 0.05 * rnd(seed, 4000 + k, 0)
            });
            k += 1;
        }
        Self {
            normal,
            bounds,
            recess,
        }
    }

    /// The bed `x` lies in, clamped to the formation.
    fn locate(&self, x: f64) -> usize {
        locate(&self.bounds, x)
    }
}

/// The interval of ascending `bounds` holding `x`, clamped to the first and last.
fn locate(bounds: &[f64], x: f64) -> usize {
    let n = bounds.len().saturating_sub(2);
    bounds.partition_point(|&b| b <= x).saturating_sub(1).min(n)
}

/// Joint boundaries from `-reach` to `reach`, `spacing` apart on average.
fn joints(seed: u64, salt: i64, reach: f64, spacing: f64, offset: f64) -> Vec<f64> {
    let mut out = vec![-reach - offset * spacing];
    let mut k = 0;
    while out.last().copied().unwrap_or(0.0) < reach {
        let last = out.last().copied().unwrap_or(0.0);
        out.push(last + spacing * (0.45 + 1.1 * rnd(seed, salt, 5000 + k)));
        k += 1;
    }
    out
}

/// How far a tight joint stands open, as a fraction of a crag's joint gap.
const TIGHT: f64 = 0.45;

/// A jointed, bedded crag facing -Z.
#[derive(Clone, Debug)]
pub(super) struct CliffField {
    dims: [f64; 3],
    peak: f64,
    bedding: Bedding,
    /// The first joint set's normal in each bed: the set strikes a little
    /// differently from bed to bed and dips a little off vertical.
    joint_a: Vec<DVec3>,
    /// Joint boundaries of the first set, per bed: joints are staggered from
    /// one bed to the next, as they end at bed planes.
    a_bounds: Vec<Vec<f64>>,
    joint_b: DVec3,
    b_bounds: Vec<f64>,
    /// How far each joint stands open, as a fraction of `gap`, by boundary:
    /// zero for a tight joint that shows only as a line.
    bed_open: Vec<f64>,
    a_open: Vec<Vec<f64>>,
    b_open: Vec<f64>,
    /// Blocks by bed, first-set joint and second-set joint; `None` where a
    /// block has fallen.
    blocks: Vec<Vec<Vec<Option<Block>>>>,
    /// Joint opening at the surface, in metres.
    gap: f64,
    /// How far blocks overlap deep inside, so joints close there.
    overlap: f64,
    /// How deep a joint stays open; it closes over the next 0.35 m.
    depth: f64,
    /// Rounding of each block's arrises.
    round: f64,
    /// Amplitude of the face noises in metres, and their wavelengths.
    face_relief: [f64; 2],
    face_wavelength: [f64; 2],
    /// The crag's size as a fraction of the preset's, at most one: what the
    /// metre lengths of joints, paddings and blends are scaled by, so a small
    /// crag is the preset in miniature rather than one block.
    unit: f64,
    weathering: Weathering,
    fallen: Vec<Stone>,
    floor: f64,
    min: DVec3,
    max: DVec3,
}

/// What a crag is made from.
pub(super) struct CliffShape {
    pub dimensions: [f64; 3],
    pub seed: u64,
    pub strata_strength: f64,
    pub strata_frequency: f64,
    pub fracture: f64,
    pub roughness: f64,
    /// The cell size the near level is meshed at; arrises are rounded over at
    /// least a cell and a half so they resolve.
    pub cell: f64,
}

impl CliffField {
    #[expect(
        clippy::too_many_lines,
        reason = "one crag: envelope, beds, joints, blocks and fallen stones"
    )]
    pub fn new(shape: &CliffShape) -> Self {
        let [w, h, d] = shape.dimensions;
        let seed = shape.seed;
        let strength = shape.strata_strength.clamp(0.0, 1.0);
        let fracture = shape.fracture.clamp(0.0, 1.0);
        let unit = (h / 7.5).clamp(0.08, 1.0);
        let tilt = hash3_vec(3, 7, 11, seed) - DVec3::splat(0.5);
        let strata = DVec3::new(tilt.x * 0.22, 1.0, tilt.z * 0.22).normalize();
        let floor = -0.40 * h;
        let bedding = Bedding::new(
            h,
            shape.strata_frequency,
            strength,
            seed,
            strata,
            floor - 0.5 * unit,
            1.2 * h,
            unit,
        );
        let yaw_a = 0.22 * sym(seed, 50, 1);
        let joint_a: Vec<DVec3> = (0..bedding.recess.len())
            .map(|b| {
                let bi = i64::try_from(b).unwrap_or(0);
                let yaw = yaw_a + 0.12 * sym(seed, bi, 51);
                DVec3::new(yaw.cos(), 0.15 * sym(seed, bi, 52), yaw.sin()).normalize()
            })
            .collect();
        let yaw_b = 0.18 * sym(seed, 50, 2);
        let joint_b = DVec3::new(-yaw_b.sin(), 0.0, yaw_b.cos());
        let spacing_a = (0.2 * h).clamp(0.9 * unit, 2.2);
        let spacing_b = (0.32 * d).clamp(0.9 * unit, 2.0);
        let reach = 0.75 * w.max(d) + 2.0 * unit;
        let a_bounds: Vec<Vec<f64>> = (0..bedding.recess.len())
            .map(|b| {
                let bi = i64::try_from(b).unwrap_or(0);
                // Two beds in three restart their joints; the third carries on
                // the joints of the bed below.
                let salt = if rnd(seed, bi, 60) < 0.33 && b > 0 {
                    bi - 1
                } else {
                    bi
                };
                joints(seed, 100 + salt, reach, spacing_a, rnd(seed, salt, 61))
            })
            .collect();
        let b_bounds = joints(seed, 7, reach, spacing_b, rnd(seed, 7, 62));
        let round = 1.4 * shape.cell;
        // Soft beds part from their neighbours; about half the joints of
        // each set are open and the rest tight, which still shows as a
        // narrow, shallow line.
        let open = |salt: i64, k: usize, chance: f64| {
            let ki = i64::try_from(k).unwrap_or(0);
            if rnd(seed, salt, ki) < chance {
                0.5 + 1.1 * rnd(seed, salt + 1, ki)
            } else {
                TIGHT
            }
        };
        let bed_open: Vec<f64> = (0..bedding.bounds.len())
            .map(|k| {
                let soft = bedding.recess.get(k).copied().unwrap_or(0.0) > 0.1 * strength
                    || k.checked_sub(1)
                        .and_then(|j| bedding.recess.get(j))
                        .copied()
                        .unwrap_or(0.0)
                        > 0.1 * strength;
                open(700, k, if soft { 0.8 } else { 0.5 })
            })
            .collect();
        let a_open: Vec<Vec<f64>> = a_bounds
            .iter()
            .enumerate()
            .map(|(b, bounds)| {
                let bi = i64::try_from(b).unwrap_or(0);
                (0..bounds.len())
                    .map(|k| open(800 + 4 * bi, k, 0.4))
                    .collect()
            })
            .collect();
        let b_open: Vec<f64> = (0..b_bounds.len()).map(|k| open(760, k, 0.4)).collect();
        let rough = shape.roughness.clamp(0.0, 0.5);
        let scale = (h / 7.5).clamp(0.08, 1.6);
        let weathering = Weathering {
            // The broad term shapes the envelope; the faces themselves
            // break by block, so the fine term only roughens them.
            broad: (0.3 + 1.2 * rough) * scale * 0.25,
            broad_wavelength: 0.3 * h.max(w * 0.5),
            fine: (0.012 + 0.06 * rough) * scale,
            fine_wavelength: (0.38 * scale).max(4.0 * shape.cell),
            seed: seed.wrapping_add(0x51ed),
        };
        let mut field = Self {
            dims: [w, h, d],
            peak: 0.35 * sym(seed, 70, 1),
            bedding,
            joint_a,
            a_bounds,
            joint_b,
            b_bounds,
            bed_open,
            a_open,
            b_open,
            blocks: Vec::new(),
            // Three cells wide, so a joint resolves as a slot and not a dent,
            // and no deeper than about twice that, so the simplifier never
            // finds its two walls close enough to pinch together.
            gap: (3.0 * shape.cell).max(0.05 * unit),
            overlap: 0.35 * spacing_a.min(spacing_b),
            depth: (0.2 * spacing_a.min(spacing_b)).clamp(3.0 * shape.cell, 6.0 * shape.cell),
            round,
            face_relief: [0.05 * unit * fracture, 0.015 * unit * fracture],
            face_wavelength: [0.9 * unit, 0.35 * unit],
            unit,
            weathering,
            fallen: Vec::new(),
            floor,
            min: DVec3::new(-0.5 * w - 1.0 * unit, floor, -0.5 * d - 2.5 * unit),
            max: DVec3::new(
                0.5 * w + 1.0 * unit,
                1.2 * h + 0.5 * unit,
                0.5 * d + 1.0 * unit,
            ),
        };
        // Blocks: each bed's own weathering, a little of the block's own, and
        // more toward the ends; a block whose top is near the crest or whose
        // face is the outermost may have fallen.
        let beds = field.bedding.recess.len();
        for b in 0..beds {
            let bi = i64::try_from(b).unwrap_or(0);
            let (lo, hi) = (field.bedding.bounds[b], field.bedding.bounds[b + 1]);
            let mid_b = lo.midpoint(hi);
            let a_count = field.a_bounds[b].len() - 1;
            let mut bed = Vec::with_capacity(a_count);
            for i in 0..a_count {
                let ii = i64::try_from(i).unwrap_or(0);
                let mid_a = field.a_bounds[b][i].midpoint(field.a_bounds[b][i + 1]);
                let joint_a = field.joint_a[b];
                let mut row = Vec::with_capacity(field.b_bounds.len() - 1);
                for k in 0..field.b_bounds.len() - 1 {
                    let ki = i64::try_from(k).unwrap_or(0);
                    let mid_k = field.b_bounds[k].midpoint(field.b_bounds[k + 1]);
                    let centre = strata * mid_b + joint_a * mid_a + joint_b * mid_k;
                    let salt = bi * 4096 + ii * 64 + ki;
                    let env = field.envelope(centre);
                    let height = centre.y / h;
                    let end = (centre.x.abs() / (0.5 * w)).clamp(0.0, 1.2);
                    let exposed = env > -0.9 * spacing_a.min(spacing_b);
                    // Only a block with open air above it or beside it can
                    // fall; one walled in all round would leave a window.
                    let free = field.envelope(centre + strata * (hi - lo)) > 0.0
                        || field.envelope(centre + joint_a * spacing_a) > 0.0
                        || field.envelope(centre - joint_a * spacing_a) > 0.0;
                    let fall_chance = if centre.y < 0.15 * h || !exposed || !free {
                        0.0
                    } else {
                        fracture * (0.06 + 0.35 * height.clamp(0.0, 1.0) + 0.3 * end)
                    };
                    // The crest is castellated: each column of the crag,
                    // about two joints wide, stands to its own height.
                    let column = ((centre.x + 0.5 * w) / (1.6 * spacing_a)).floor();
                    #[expect(clippy::cast_possible_truncation, reason = "a column index")]
                    let column_top = h * (0.72 + 0.36 * rnd(seed, column as i64, 85));
                    if rnd(seed, salt, 80) < fall_chance || (exposed && centre.y > column_top) {
                        row.push(None);
                        continue;
                    }
                    // Blocks weather back by amounts spread evenly from a few
                    // centimetres to a quarter metre, and further toward the ends.
                    let own = rnd(seed, salt, 81);
                    let recess = field.bedding.recess[b]
                        + fracture * unit * (0.03 + 0.22 * own)
                        + 0.3 * unit * end.powi(3);
                    let tilt =
                        (hash3_vec(salt, 82, 83, seed) - DVec3::splat(0.5)) * (0.16 * fracture);
                    let extent = [
                        hi - lo,
                        field.a_bounds[b][i + 1] - field.a_bounds[b][i],
                        field.b_bounds[k + 1] - field.b_bounds[k],
                    ];
                    let axes = [strata, joint_a, joint_b];
                    // A block with little of itself inside the envelope is a
                    // blade or a flake: it is left out, and the blocks behind it show.
                    let mut inside = 0;
                    for t in [-1.0, 0.0, 1.0] {
                        for u in [-1.0, 0.0, 1.0] {
                            for v in [-1.0, 0.0, 1.0] {
                                let q = centre
                                    + axes[0] * (0.35 * t * extent[0])
                                    + axes[1] * (0.35 * u * extent[1])
                                    + axes[2] * (0.35 * v * extent[2]);
                                if field.envelope(q) + recess < 0.0 {
                                    inside += 1;
                                }
                            }
                        }
                    }
                    if inside < 9 {
                        row.push(None);
                        continue;
                    }
                    let face = [sym(seed, salt, 84), sym(seed, salt, 86)];
                    let chip = (exposed && rnd(seed, salt, 87) < 0.65 * fracture).then(|| {
                        let e = 0.05 * unit;
                        let normal = DVec3::new(
                            field.envelope(centre + DVec3::X * e)
                                - field.envelope(centre - DVec3::X * e),
                            field.envelope(centre + DVec3::Y * e)
                                - field.envelope(centre - DVec3::Y * e),
                            field.envelope(centre + DVec3::Z * e)
                                - field.envelope(centre - DVec3::Z * e),
                        )
                        .normalize_or(DVec3::NEG_Z);
                        let r = hash3_vec(salt, 88, 89, seed) - DVec3::splat(0.5);
                        let along = (r - normal * r.dot(normal)).normalize_or(DVec3::Y);
                        let n = (normal + along * (0.7 + 0.7 * rnd(seed, salt, 90))).normalize();
                        let face_point = centre - normal * (field.envelope(centre) + recess);
                        let reach = 0.5 * extent.iter().copied().fold(f64::INFINITY, f64::min);
                        (
                            n,
                            n.dot(face_point + along * reach * (0.15 + 0.5 * rnd(seed, salt, 91))),
                        )
                    });
                    row.push(Some(Block {
                        centre,
                        recess,
                        tilt,
                        face,
                        chip,
                    }));
                }
                bed.push(row);
            }
            field.blocks.push(bed);
        }
        // A few blocks that have come down lie at the foot of the face.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "three to five"
        )]
        let count = 3 + (rnd(seed, 90, 0) * 3.0) as u32;
        for i in 0..count {
            let ii = i64::from(i);
            let size =
                (0.07 * w.min(2.0 * h)).clamp(0.45 * unit, 1.3) * (0.7 + 0.6 * rnd(seed, ii, 91));
            let radii = DVec3::new(0.5 * size, 0.32 * size, 0.42 * size);
            let x = 0.5 * w * 0.8 * sym(seed, ii, 92);
            let z = -0.5 * d - (0.3 + 0.9 * rnd(seed, ii, 93)) * unit
                + 0.18 * d * (2.0 * x / w).powi(4);
            let c = DVec3::new(x, radii.y * 0.35, z);
            let rotation = DQuat::from_euler(
                EulerRot::YXZ,
                std::f64::consts::TAU * rnd(seed, ii, 94),
                0.3 * sym(seed, ii, 95),
                0.3 * sym(seed, ii, 96),
            );
            let k = (0.06 * size).max(1.6 * shape.cell);
            field.fallen.push(Stone::block(
                c,
                rotation,
                radii,
                k,
                seed.wrapping_add(500 + u64::from(i)),
                3,
                0.3,
            ));
        }
        field
    }

    /// The crag's overall form before it is cut into blocks: a crest highest
    /// near the middle, a battered front and back that wrap round at the ends,
    /// and a floor below the ground.
    fn envelope(&self, p: DVec3) -> f64 {
        let [w, h, d] = self.dims;
        let xn = p.x / (0.5 * w);
        // A plateau over the middle that falls away toward each end.
        let crest = h * (0.55 + 0.5 * (1.0 - smoothstep(0.35, 1.05, (xn - self.peak).abs())))
            + 0.07
                * h
                * fbm3(
                    DVec3::new(p.x / 2.6, 0.0, p.z / 2.6),
                    2,
                    self.weathering.seed ^ 0x11,
                );
        let height = (p.y / h).clamp(0.0, 1.0);
        let wrap = xn.powi(6).min(4.0);
        // Buttresses and gullies: the face stands out and falls back along
        // its length, and leans back by its own amount at each.
        let seed = self.weathering.seed;
        let along = |salt: u64, wavelength: f64| {
            fbm3(
                DVec3::new(p.x / wavelength, 0.3 * p.y / wavelength, 0.0),
                2,
                seed ^ salt,
            )
        };
        let gully = along(0x21, 0.16 * w.max(1.0 * self.unit));
        let batter = 0.06 + 0.08 * along(0x23, 0.3 * w.max(1.0 * self.unit));
        let front = -0.5 * d + batter * p.y.max(0.0) + 0.2 * d * wrap - 0.14 * d * gully - p.z;
        let back = p.z
            - (0.5 * d - 0.10 * p.y.max(0.0) - 0.18 * d * wrap
                + 0.08 * d * along(0x25, 0.2 * w.max(1.0 * self.unit)));
        let top = (p.y - crest + 0.05 * h * (p.z / (0.5 * d))) * 0.8;
        let ends = p.x.abs()
            - 0.5 * w * (1.0 - 0.12 * height)
            - 0.05 * w * fbm3(DVec3::new(0.0, p.y, p.z) / (0.25 * h), 2, seed ^ 0x27);
        let below = self.floor - p.y;
        lse(&[top, front, back, ends, below], 0.15 * self.unit) - self.weathering.at(p)
    }

    pub fn eval(&self, p: DVec3) -> f64 {
        let e = self.envelope(p);
        // No block stands more than 0.4 m proud of the envelope. Deep in the
        // root the blocks blend into the plain envelope: it is only ever seen
        // through the seat's edge.
        let h = self.dims[1];
        let jointed = smoothstep(-0.16 * h, -0.08 * h, p.y);
        let mut best = if e > 0.6 * self.unit {
            e - 0.4 * self.unit
        } else if jointed <= 0.0 {
            e
        } else {
            let blocks = self.blocks_at(p, e);
            e + (blocks - e) * jointed
        };
        for s in &self.fallen {
            if s.lower_bound(p) < best {
                best = best.min(s.eval(p) - 0.3 * self.weathering.at(p));
            }
        }
        best.max(self.floor - p.y)
    }

    /// The union of the blocks around `p`, each the envelope weathered back by
    /// the block's own amount and cut to its joints. An open joint is a slot
    /// with near-vertical walls to `depth` and closed below; a tight one shows
    /// only where the blocks either side weather differently. Joints and beds
    /// wander a little, as real ones do.
    fn blocks_at(&self, p: DVec3, e: f64) -> f64 {
        let beds = self.bedding.recess.len();
        if beds == 0 {
            return e + 1.0;
        }
        let u = self.unit;
        let wobble = |offset: f64| {
            fbm3(
                p / (2.4 * u) + DVec3::splat(offset),
                2,
                self.weathering.seed ^ 0x77,
            )
        };
        let s_bed = self.bedding.normal.dot(p) + 0.08 * u * wobble(0.0);
        let s_b = self.joint_b.dot(p) + 0.25 * u * wobble(17.0);
        let wander_a = 0.25 * u * wobble(41.0);
        let faces = [
            self.face_relief[0] * fbm3(p / self.face_wavelength[0], 2, self.weathering.seed ^ 0x91),
            self.face_relief[1] * fbm3(p / self.face_wavelength[1], 2, self.weathering.seed ^ 0x93),
        ];
        let bed = self.bedding.locate(s_bed);
        let kb = locate(&self.b_bounds, s_b);
        let mut best = f64::INFINITY;
        for b in bed.saturating_sub(1)..=(bed + 1).min(beds - 1) {
            let a_bounds = &self.a_bounds[b];
            let s_a = self.joint_a[b].dot(p) + wander_a;
            let ia = locate(a_bounds, s_a);
            for i in ia.saturating_sub(1)..=(ia + 1).min(a_bounds.len() - 2) {
                for k in kb.saturating_sub(1)..=(kb + 1).min(self.b_bounds.len() - 2) {
                    let Some(block) = self.blocks[b][i][k] else {
                        continue;
                    };
                    let surface = e + block.recess + block.tilt.dot(p - block.centre);
                    // An open joint stays open to `depth`; a tight one is a
                    // groove about half as deep.
                    let lip = |distance: f64, open: f64| {
                        let deep = self.depth * open.clamp(0.5, 1.0);
                        let closed = smoothstep(deep, deep + 0.35 * u, -surface);
                        distance + self.gap * open * (1.0 - closed) - self.overlap * closed
                    };
                    let bounds = &self.bedding.bounds;
                    let joint = lip(bounds[b] - s_bed, self.bed_open[b])
                        .max(lip(s_bed - bounds[b + 1], self.bed_open[b + 1]))
                        .max(lip(a_bounds[i] - s_a, self.a_open[b][i]))
                        .max(lip(s_a - a_bounds[i + 1], self.a_open[b][i + 1]))
                        .max(lip(self.b_bounds[k] - s_b, self.b_open[k]))
                        .max(lip(s_b - self.b_bounds[k + 1], self.b_open[k + 1]));
                    if joint >= best {
                        continue;
                    }
                    let mut outer = surface - block.face[0] * faces[0] - block.face[1] * faces[1];
                    if let Some((n, offset)) = block.chip {
                        outer = smax(outer, n.dot(p) - offset, self.round);
                    }
                    best = best.min(smax(outer, joint, self.round));
                }
            }
        }
        if best.is_finite() { best } else { e + 1.0 }
    }

    pub fn bounds(&self) -> (DVec3, DVec3) {
        let mut min = self.min;
        let mut max = self.max;
        for s in &self.fallen {
            min = min.min(s.centre - DVec3::splat(s.reach));
            max = max.max(s.centre + DVec3::splat(s.reach));
        }
        min.y = min.y.max(self.floor);
        (min, max)
    }
}

/// A sandstone hoodoo: a pedestal, a bedded neck pinched at its soft beds and
/// fluted by runoff, an overhanging caprock with a crown, a shorter companion
/// spire and a fallen piece of caprock.
#[derive(Clone, Debug)]
pub(super) struct HoodooField {
    dims: [f64; 3],
    bedding: Bedding,
    neck_radius: f64,
    lean: [f64; 2],
    cap_base: f64,
    caps: Vec<Stone>,
    companion: [f64; 4],
    fallen: Stone,
    weathering: Weathering,
    strength: f64,
    seed: u64,
    floor: f64,
}

impl HoodooField {
    pub fn new(
        dimensions: [f64; 3],
        seed: u64,
        strength: f64,
        frequency: f64,
        roughness: f64,
        cell: f64,
    ) -> Self {
        let [w, h, d] = dimensions;
        let strength = strength.clamp(0.0, 1.0);
        let floor = -0.38 * h;
        let bedding = Bedding::new(
            h,
            frequency,
            strength,
            seed,
            DVec3::Y,
            floor - 0.5,
            1.1 * h,
            (h / 6.6).clamp(0.08, 1.0),
        );
        let size = w.min(d);
        let neck_radius = 0.2 * size;
        let lean = [0.05 * sym(seed, 1, 1), 0.05 * sym(seed, 1, 2)];
        let cap_base = 0.74 * h;
        let cap_k = (0.04 * size).max(1.6 * cell);
        let axis_at = |y: f64| DVec3::new(-0.06 * w + lean[0] * y, y, lean[1] * y);
        let cap = Stone::new(
            axis_at(cap_base) + DVec3::Y * 0.065 * h,
            DQuat::from_euler(
                EulerRot::YXZ,
                std::f64::consts::TAU * rnd(seed, 2, 1),
                0.04 * sym(seed, 2, 2),
                0.04 * sym(seed, 2, 3),
            ),
            DVec3::new(0.44 * size, 0.085 * h, 0.40 * size),
            cap_k,
            seed.wrapping_add(3),
            12,
            [0.04, 0.16],
            0.3,
        );
        let crown = Stone::new(
            axis_at(cap_base) + DVec3::new(0.02 * w, 0.17 * h, 0.0),
            DQuat::from_rotation_y(std::f64::consts::TAU * rnd(seed, 4, 1)),
            DVec3::new(0.22 * size, 0.06 * h, 0.2 * size),
            cap_k,
            seed.wrapping_add(5),
            10,
            [0.05, 0.2],
            0.3,
        );
        let companion_top = 0.48 * h;
        let side_cap = Stone::new(
            DVec3::new(0.32 * w, companion_top + 0.035 * h, -0.06 * d),
            DQuat::from_rotation_y(std::f64::consts::TAU * rnd(seed, 6, 1)),
            DVec3::new(0.2 * size, 0.045 * h, 0.18 * size),
            cap_k,
            seed.wrapping_add(7),
            10,
            [0.04, 0.18],
            0.3,
        );
        let fallen = Stone::new(
            DVec3::new(0.16 * w, 0.02 * h, -0.42 * d),
            DQuat::from_euler(
                EulerRot::YXZ,
                std::f64::consts::TAU * rnd(seed, 8, 1),
                0.25,
                -0.15,
            ),
            DVec3::new(0.18 * size, 0.07 * h, 0.15 * size),
            cap_k,
            seed.wrapping_add(9),
            10,
            [0.08, 0.24],
            0.3,
        );
        let rough = roughness.clamp(0.0, 0.5);
        Self {
            dims: dimensions,
            bedding,
            neck_radius,
            lean,
            cap_base,
            caps: vec![cap, crown, side_cap],
            companion: [0.32 * w, -0.06 * d, 0.11 * size, companion_top],
            fallen,
            weathering: Weathering {
                broad: (0.03 + 0.12 * rough) * size * 0.25,
                broad_wavelength: 0.35 * size,
                fine: 0.01 + 0.03 * rough,
                fine_wavelength: (0.3_f64).max(4.0 * cell),
                seed: seed.wrapping_add(11),
            },
            strength,
            seed,
            floor,
        }
    }

    /// How much narrower a column is at height `y`: soft beds pinch in.
    fn pinch(&self, y: f64) -> f64 {
        let b = self.bedding.locate(y);
        let lo = self.bedding.bounds[b];
        let hi = self.bedding.bounds[b + 1];
        let edge = (y - lo).min(hi - y);
        // The pinch eases in over 6 cm from each bed plane.
        self.bedding.recess[b] * smoothstep(0.0, 0.06, edge)
    }

    /// A column standing on the ground up to `top`, its radius pinched by the
    /// beds and fluted by runoff.
    fn column(&self, p: DVec3, centre: [f64; 2], radius: f64, top: f64, salt: u64) -> f64 {
        let y = p.y;
        let axis = DVec3::new(
            centre[0] + self.lean[0] * y,
            y,
            centre[1] + self.lean[1] * y,
        );
        let rel = DVec3::new(p.x - axis.x, 0.0, p.z - axis.z);
        let angle = rel.z.atan2(rel.x);
        let flutes = 0.06
            * radius
            * (angle * 7.0 + 2.0 * fbm3(DVec3::new(0.0, y * 0.6, 0.0), 2, self.seed ^ salt)).sin();
        let flare = 1.0 + 0.9 * (-(y.max(0.0)) / (0.12 * self.dims[1])).exp();
        let r = radius * flare - self.pinch(y) * 0.6 + flutes;
        let radial = (rel.length() - r) * 0.85;
        radial.max(y - top)
    }

    pub fn eval(&self, p: DVec3) -> f64 {
        let [w, h, d] = self.dims;
        let size = w.min(d);
        // Below a tenth of the height the beds and the skin fade out: the
        // root is only seen through the seat's edge.
        let skin = smoothstep(-0.1 * h, 0.0, p.y);
        let mound = ellipsoid(
            p - DVec3::new(-0.04 * w, -0.14 * h, 0.02 * d),
            DVec3::new(0.48 * w, 0.4 * h, 0.46 * d),
        ) + 0.35 * skin * self.pinch(p.y);
        let neck = self.column(
            p,
            [-0.06 * w, 0.0],
            self.neck_radius,
            self.cap_base + 0.02 * h,
            0x21,
        );
        let companion = self.column(
            p,
            [self.companion[0], self.companion[1]],
            self.companion[2],
            self.companion[3] + 0.01 * h,
            0x37,
        );
        let mut f = smin(mound, neck, 0.35 * size);
        f = smin(f, companion, 0.2 * size);
        for cap in &self.caps {
            if cap.lower_bound(p) < f + 0.1 {
                f = smin(f, cap.eval(p), 0.03 * size);
            }
        }
        if self.fallen.lower_bound(p) < f {
            f = f.min(self.fallen.eval(p));
        }
        // Bed planes show as shallow grooves wherever the rock is above ground.
        let b = self.bedding.locate(p.y);
        let edge = (p.y - self.bedding.bounds[b]).min(self.bedding.bounds[b + 1] - p.y);
        let groove = 0.035 * self.strength * (1.0 - smoothstep(0.0, 0.07, edge));
        (f + skin * (groove - self.weathering.at(p))).max(self.floor - p.y)
    }

    pub fn bounds(&self) -> (DVec3, DVec3) {
        let [w, h, d] = self.dims;
        (
            DVec3::new(-0.62 * w, self.floor, -0.62 * d),
            DVec3::new(0.62 * w, 1.05 * h, 0.62 * d),
        )
    }
}
