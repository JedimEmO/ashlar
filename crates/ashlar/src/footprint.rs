//! Footprints: a building's plan outline, and the ring operations the builders over it share.
//!
//! A [`Footprint`] is one simple outer ring and any holes inside it, in `[x, z]` metres. It is
//! the outer face of the exterior walls, so a roof's eaves, a facade's edges and a plan's room
//! line are all read off it. Construction validates and normalises: the outer ring comes back
//! counter-clockwise and every hole clockwise, so the solid is on the left of every edge and an
//! edge's [`inward`](FootprintEdge::inward) normal always points into it.
//!
//! ```
//! use ashlar::{Footprint, glam::DVec2};
//!
//! // Given clockwise; stored counter-clockwise, starting at the same vertex.
//! let plan = Footprint::new([[0.0, 0.0], [0.0, 6.0], [10.0, 6.0], [10.0, 0.0]])?;
//! assert_eq!(plan.outer()[1], DVec2::new(10.0, 0.0));
//! assert!((plan.area() - 60.0).abs() < 1e-12);
//!
//! // The room line of a 0.28 m wall.
//! let rooms = plan.offset(0.28)?;
//! assert!((rooms.area() - 9.44 * 5.44).abs() < 1e-9);
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
//!
//! The free functions work on plain rings, unclosed `Vec<DVec2>`s, because a skeleton's faces,
//! a plan's rooms and a solver's pieces are rings that are not footprints. [`split_ring`] cuts
//! one by a line, [`rings_overlap`] asks whether two share area, [`clean_ring`] drops the
//! duplicate, spike and collinear vertices that `Geometry::extrude` refuses.
#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plane geometry reads best in the letters it is written in"
)]

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::ValidationError;

/// Most vertices a footprint may have, over all its rings.
pub const MAX_FOOTPRINT_VERTICES: usize = 256;
/// Shortest edge a footprint may have, in metres.
pub const MIN_FOOTPRINT_EDGE: f64 = 0.05;
/// Sharpest interior angle a footprint may have, in radians (5 degrees); the most reflex is
/// `TAU - MIN_FOOTPRINT_ANGLE`. Collinear vertices (exactly π) are allowed.
pub const MIN_FOOTPRINT_ANGLE: f64 = 0.087_266_462_599_716_48;

/// How close a point must be to an edge to count as on it, in metres.
const ON_EDGE: f64 = 1e-9;

fn invalid(path: impl Into<String>, reason: impl Into<String>) -> ValidationError {
    ValidationError {
        path: path.into(),
        reason: reason.into(),
    }
}

fn index(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

/// A building's plan outline: one simple outer ring, counter-clockwise in `[x, z]`, and holes
/// inside it, each clockwise, so the solid is on the left of every edge. The rings are the outer
/// face of the exterior walls.
///
/// Every vertex is a corner the builders may stand a wall on, so the rules are a wall's: edges
/// of at least [`MIN_FOOTPRINT_EDGE`], corners no sharper than [`MIN_FOOTPRINT_ANGLE`], at most
/// [`MAX_FOOTPRINT_VERTICES`] in all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "FootprintData", into = "FootprintData")]
pub struct Footprint {
    outer: Vec<DVec2>,
    holes: Vec<Vec<DVec2>>,
}

/// The serialised form of a [`Footprint`]. Any winding is accepted; reading it normalises.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FootprintData {
    /// The outer ring, `[x, z]`, unclosed.
    pub outer: Vec<[f64; 2]>,
    /// The holes, each unclosed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 2]>>,
}

impl TryFrom<FootprintData> for Footprint {
    type Error = ValidationError;

    fn try_from(data: FootprintData) -> Result<Self, Self::Error> {
        Footprint::with_holes(data.outer, data.holes)
    }
}

impl From<Footprint> for FootprintData {
    fn from(footprint: Footprint) -> Self {
        let ring = |ring: &[DVec2]| ring.iter().map(|p| [p.x, p.y]).collect();
        Self {
            outer: ring(&footprint.outer),
            holes: footprint.holes.iter().map(|hole| ring(hole)).collect(),
        }
    }
}

/// One directed edge of a ring. `ring` 0 is the outer ring, `1..` the holes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootprintEdge {
    /// Which ring: 0 the outer, `h + 1` hole `h`.
    pub ring: u32,
    /// The edge from vertex `index` to vertex `index + 1` of its ring.
    pub index: u32,
    /// Where the edge starts.
    pub a: DVec2,
    /// Where the edge ends.
    pub b: DVec2,
}

impl FootprintEdge {
    /// Length in metres.
    pub fn length(&self) -> f64 {
        self.a.distance(self.b)
    }

    /// Unit direction `a -> b`.
    pub fn direction(&self) -> DVec2 {
        (self.b - self.a).normalize_or_zero()
    }

    /// Unit normal into the solid: `(-d.y, d.x)`.
    pub fn inward(&self) -> DVec2 {
        left(self.direction())
    }

    /// The yaw `θ` with `DQuat::from_rotation_y(θ) * X == (d.x, 0, d.y)`: `atan2(-d.y, d.x)`.
    /// A wall or a facade module posed at this yaw at `a` runs along the edge with its local `+Z`
    /// into the building.
    pub fn yaw(&self) -> f64 {
        let d = self.direction();
        (-d.y).atan2(d.x)
    }

    /// Signed distance of `p` from the edge's line, positive inward.
    pub fn inward_distance(&self, p: DVec2) -> f64 {
        (p - self.a).dot(self.inward())
    }
}

impl Footprint {
    /// A footprint with no holes.
    ///
    /// # Errors
    ///
    /// Refuses, with path `footprint.outer` or `footprint.outer[i]`: fewer than 3 vertices, a
    /// non-finite value, an edge shorter than [`MIN_FOOTPRINT_EDGE`] (named by the vertex it
    /// starts at), a ring that crosses or touches itself, an interior angle under
    /// [`MIN_FOOTPRINT_ANGLE`] or over `TAU - MIN_FOOTPRINT_ANGLE`, more than
    /// [`MAX_FOOTPRINT_VERTICES`] vertices.
    pub fn new(outer: impl IntoIterator<Item = [f64; 2]>) -> Result<Self, ValidationError> {
        Self::with_holes(outer, std::iter::empty())
    }

    /// A footprint with holes: a courtyard, a light well.
    ///
    /// Each ring may be given in either winding. A reversed ring keeps its first vertex first,
    /// so `[v0, v1, .., vn]` comes back `[v0, vn, .., v1]`.
    ///
    /// # Errors
    ///
    /// What [`new`](Self::new) refuses, for the holes at `footprint.holes[h]`, and a hole that is
    /// not strictly inside the outer ring (touching it counts), or that touches, crosses or holds
    /// another hole. The vertex limit counts every ring.
    pub fn with_holes(
        outer: impl IntoIterator<Item = [f64; 2]>,
        holes: impl IntoIterator<Item = Vec<[f64; 2]>>,
    ) -> Result<Self, ValidationError> {
        let outer: Vec<[f64; 2]> = outer.into_iter().collect();
        let outer = checked_ring(&outer, "footprint.outer", 0, false)?;
        let mut counted = outer.len();
        let mut rings: Vec<Vec<DVec2>> = Vec::new();
        for (h, hole) in holes.into_iter().enumerate() {
            let path = format!("footprint.holes[{h}]");
            let ring = checked_ring(&hole, &path, counted, true)?;
            counted += ring.len();
            if rings_meet(&ring, &outer) || !ring.iter().all(|p| ring_contains(&outer, *p)) {
                return Err(invalid(
                    path,
                    "a hole must lie strictly inside the outer ring",
                ));
            }
            for (k, other) in rings.iter().enumerate() {
                if rings_meet(&ring, other)
                    || ring_contains(other, ring[0])
                    || ring_contains(&ring, other[0])
                {
                    return Err(invalid(
                        path,
                        format!("the hole touches, crosses or holds hole {k}"),
                    ));
                }
            }
            rings.push(ring);
        }
        Ok(Self {
            outer,
            holes: rings,
        })
    }

    /// An axis-aligned rectangle from `min` with `size` (`[x, z]`).
    ///
    /// # Errors
    ///
    /// What [`new`](Self::new) refuses: a side under [`MIN_FOOTPRINT_EDGE`] or not finite.
    pub fn rect(min: [f64; 2], size: [f64; 2]) -> Result<Self, ValidationError> {
        let [x, z] = min;
        let [w, d] = size;
        Self::new([[x, z], [x + w, z], [x + w, z + d], [x, z + d]])
    }

    /// The outer ring, counter-clockwise.
    pub fn outer(&self) -> &[DVec2] {
        &self.outer
    }

    /// The holes, each clockwise.
    pub fn holes(&self) -> &[Vec<DVec2>] {
        &self.holes
    }

    /// Ring 0 is the outer ring, ring `h + 1` hole `h`.
    ///
    /// # Panics
    ///
    /// When `ring` is not below [`ring_count`](Self::ring_count).
    pub fn ring(&self, ring: u32) -> &[DVec2] {
        match ring {
            0 => &self.outer,
            hole => &self.holes[hole as usize - 1],
        }
    }

    /// How many rings: one more than the holes.
    pub fn ring_count(&self) -> u32 {
        index(self.holes.len() + 1)
    }

    /// Every edge of every ring, ring by ring, in ring order.
    pub fn edges(&self) -> Vec<FootprintEdge> {
        (0..self.ring_count())
            .flat_map(|ring| {
                let n = self.ring(ring).len();
                (0..n).map(move |i| self.edge(ring, index(i)))
            })
            .collect()
    }

    /// Edge `index` of ring `ring`, from vertex `index` to the next.
    ///
    /// # Panics
    ///
    /// When either is out of range.
    pub fn edge(&self, ring: u32, index: u32) -> FootprintEdge {
        let points = self.ring(ring);
        let i = index as usize;
        assert!(i < points.len(), "edge {index} of ring {ring} out of range");
        FootprintEdge {
            ring,
            index,
            a: points[i],
            b: points[(i + 1) % points.len()],
        }
    }

    /// Area of the solid (outer less holes), positive.
    pub fn area(&self) -> f64 {
        ring_area(&self.outer) + self.holes.iter().map(|hole| ring_area(hole)).sum::<f64>()
    }

    /// `[min, max]` of the outer ring.
    pub fn bounds(&self) -> [DVec2; 2] {
        self.outer.iter().fold(
            [DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)],
            |[min, max], p| [min.min(*p), max.max(*p)],
        )
    }

    /// Whether `p` lies in the solid, boundary included (within 1e-9 m), a hole's boundary too.
    pub fn contains(&self, p: DVec2) -> bool {
        ring_contains(&self.outer, p)
            && self
                .holes
                .iter()
                .all(|hole| !ring_contains(hole, p) || on_ring(hole, p))
    }

    /// Interior angle at a vertex, in `(0, TAU)`, measured inside the solid: under π at a convex
    /// corner, over π at a reflex one, π at a collinear vertex.
    ///
    /// # Panics
    ///
    /// When either is out of range.
    pub fn interior_angle(&self, ring: u32, vertex: u32) -> f64 {
        vertex_angle(self.ring(ring), vertex as usize)
    }

    /// The same solid with every vertex whose two edges are collinear (|sin| < 1e-9, same
    /// direction) removed. A roof is built over this, so no two of its faces are coplanar.
    #[must_use]
    pub fn simplified(&self) -> Self {
        Self {
            outer: drop_collinear(&self.outer),
            holes: self.holes.iter().map(|hole| drop_collinear(hole)).collect(),
        }
    }

    /// Every edge moved `inward` metres into the solid (negative moves it out), corners mitred.
    ///
    /// # Errors
    ///
    /// As [`offset_edges`](Self::offset_edges).
    pub fn offset(&self, inward: f64) -> Result<Self, ValidationError> {
        let distances: Vec<Vec<f64>> = (0..self.ring_count())
            .map(|ring| vec![inward; self.ring(ring).len()])
            .collect();
        self.offset_edges(&distances)
    }

    /// Each edge moved by its own distance, `inward[ring][edge]`, corners mitred.
    ///
    /// Collinear neighbours that move by different distances are joined by a step square to
    /// them, exactly as `Floorplan`'s cornice ring steps; collinear neighbours that move alike
    /// keep their shared vertex.
    ///
    /// # Errors
    ///
    /// Path `footprint.offset`: distances that do not match the rings or are not finite, an edge
    /// that reverses or ends shorter than [`MIN_FOOTPRINT_EDGE`], a result that is not simple, or
    /// (for holes) a hole that leaves the outer ring. Nothing is clamped.
    pub fn offset_edges(&self, inward: &[Vec<f64>]) -> Result<Self, ValidationError> {
        const PATH: &str = "footprint.offset";
        if inward.len() != self.ring_count() as usize {
            return Err(invalid(
                PATH,
                format!(
                    "{} rings of distances for {} rings",
                    inward.len(),
                    self.ring_count()
                ),
            ));
        }
        let mut rings = Vec::with_capacity(inward.len());
        for (r, distances) in inward.iter().enumerate() {
            let ring = self.ring(index(r));
            let n = ring.len();
            if distances.len() != n || !distances.iter().all(|d| d.is_finite()) {
                return Err(invalid(
                    PATH,
                    format!("ring {r} has {n} edges and needs as many finite distances"),
                ));
            }
            let dirs: Vec<DVec2> = (0..n)
                .map(|i| (ring[(i + 1) % n] - ring[i]).normalize())
                .collect();
            // The corner at vertex i: its first point is on edge i-1's moved line, its last on
            // edge i's.
            let corners: Vec<Vec<DVec2>> = (0..n)
                .map(|i| {
                    let prev = (i + n - 1) % n;
                    let on_prev = ring[i] + left(dirs[prev]) * distances[prev];
                    let on_next = ring[i] + left(dirs[i]) * distances[i];
                    let parallel = dirs[prev].perp_dot(dirs[i]).abs() < 1e-9;
                    match (
                        parallel,
                        line_intersection(on_prev, dirs[prev], on_next, dirs[i]),
                    ) {
                        (false, Some(corner)) => vec![corner],
                        _ if (distances[prev] - distances[i]).abs() < 1e-12 => vec![on_next],
                        _ => vec![on_prev, on_next],
                    }
                })
                .collect();
            for i in 0..n {
                let start = corners[i][corners[i].len() - 1];
                let end = corners[(i + 1) % n][0];
                let along = (end - start).dot(dirs[i]);
                if along < MIN_FOOTPRINT_EDGE {
                    return Err(invalid(
                        PATH,
                        format!(
                            "edge {i} of ring {r} would run {along:.3} m along itself; an offset \
                             edge must keep its direction and at least {MIN_FOOTPRINT_EDGE} m"
                        ),
                    ));
                }
            }
            rings.push(corners.concat());
        }
        let as_arrays = |ring: &[DVec2]| ring.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
        Self::with_holes(
            as_arrays(&rings[0]),
            rings[1..].iter().map(|ring| as_arrays(ring)),
        )
        .map_err(|error| {
            invalid(
                PATH,
                format!(
                    "the offset footprint is not valid: {}: {}",
                    error.path, error.reason
                ),
            )
        })
    }

    /// Every corner of the outer ring with an interior angle under `min_angle` cut square to its
    /// bisector, so that both new edges are `cut` metres from the old corner along its two edges.
    /// Holes are left as they are.
    ///
    /// # Errors
    ///
    /// Path `footprint.chamfer`: a `cut` or `min_angle` that is not finite and positive, or a
    /// result the footprint rules refuse, such as two cuts that meet on one edge.
    pub fn chamfered(&self, min_angle: f64, cut: f64) -> Result<Self, ValidationError> {
        const PATH: &str = "footprint.chamfer";
        if !(cut.is_finite() && cut > 0.0 && min_angle.is_finite() && min_angle > 0.0) {
            return Err(invalid(
                PATH,
                "the cut and the angle limit must be finite and positive",
            ));
        }
        let n = self.outer.len();
        let mut outer = Vec::with_capacity(n + 4);
        for i in 0..n {
            let v = self.outer[i];
            if vertex_angle(&self.outer, i) < min_angle {
                let prev = self.outer[(i + n - 1) % n];
                let next = self.outer[(i + 1) % n];
                outer.push(v + (prev - v).normalize() * cut);
                outer.push(v + (next - v).normalize() * cut);
            } else {
                outer.push(v);
            }
        }
        let as_arrays = |ring: &[DVec2]| ring.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
        Self::with_holes(
            as_arrays(&outer),
            self.holes.iter().map(|ring| as_arrays(ring)),
        )
        .map_err(|error| {
            invalid(
                PATH,
                format!(
                    "the chamfered footprint is not valid: {}: {}",
                    error.path, error.reason
                ),
            )
        })
    }

    /// Rotated by `yaw` about the origin (`DQuat::from_rotation_y(yaw)` applied to `(x, 0, z)`),
    /// then translated. A turn keeps every winding, so the result needs no validation.
    #[must_use]
    pub fn transformed(&self, yaw: f64, translation: DVec2) -> Self {
        let (s, c) = yaw.sin_cos();
        let map = |ring: &[DVec2]| {
            ring.iter()
                .map(|p| DVec2::new(p.x * c + p.y * s, -p.x * s + p.y * c) + translation)
                .collect::<Vec<_>>()
        };
        Self {
            outer: map(&self.outer),
            holes: self.holes.iter().map(|hole| map(hole)).collect(),
        }
    }

    /// The rotation `θ ∈ (-π/4, π/4]` that, applied as `transformed(-θ, ..)`, lays the longest
    /// outer edge along an axis. Of edges equally long, the first wins.
    pub fn principal_yaw(&self) -> f64 {
        let n = self.outer.len();
        let mut longest = 0;
        let mut length = 0.0;
        for i in 0..n {
            let this = self.outer[i].distance(self.outer[(i + 1) % n]);
            if this > length + 1e-9 {
                longest = i;
                length = this;
            }
        }
        let yaw = self.edge(0, index(longest)).yaw();
        let mut theta = yaw - FRAC_PI_2 * (yaw / FRAC_PI_2).round();
        if theta <= -FRAC_PI_4 {
            theta += FRAC_PI_2;
        }
        if theta > FRAC_PI_4 {
            theta -= FRAC_PI_2;
        }
        theta
    }
}

/// Validate one ring and wind it so the solid is on its left: counter-clockwise for the outer
/// ring, clockwise for a hole.
fn checked_ring(
    points: &[[f64; 2]],
    path: &str,
    counted: usize,
    hole: bool,
) -> Result<Vec<DVec2>, ValidationError> {
    if points.len() < 3 {
        return Err(invalid(
            path,
            format!(
                "a ring needs at least 3 vertices, and this one has {}",
                points.len()
            ),
        ));
    }
    if counted + points.len() > MAX_FOOTPRINT_VERTICES {
        return Err(invalid(
            path,
            format!(
                "a footprint has at most {MAX_FOOTPRINT_VERTICES} vertices over all its rings, \
                 and this ring brings it to {}",
                counted + points.len()
            ),
        ));
    }
    for (i, p) in points.iter().enumerate() {
        if !p.iter().all(|v| v.is_finite()) {
            return Err(invalid(format!("{path}[{i}]"), "a vertex must be finite"));
        }
    }
    let ring: Vec<DVec2> = points.iter().map(|&[x, z]| DVec2::new(x, z)).collect();
    let n = ring.len();
    for i in 0..n {
        let length = ring[i].distance(ring[(i + 1) % n]);
        if length < MIN_FOOTPRINT_EDGE {
            return Err(invalid(
                format!("{path}[{i}]"),
                format!(
                    "the edge from vertex {i} to vertex {} is {length:.4} m, shorter than \
                     {MIN_FOOTPRINT_EDGE} m",
                    (i + 1) % n
                ),
            ));
        }
    }
    if !ring_is_simple(&ring) {
        return Err(invalid(path, "the ring crosses or touches itself"));
    }
    let area = ring_area(&ring);
    if area.abs() < 1e-12 {
        return Err(invalid(path, "the ring has no area"));
    }
    let ring = if (area < 0.0) == hole {
        ring
    } else {
        reversed_keeping_first(&ring)
    };
    for i in 0..n {
        let angle = vertex_angle(&ring, i);
        if !(MIN_FOOTPRINT_ANGLE..=TAU - MIN_FOOTPRINT_ANGLE).contains(&angle) {
            return Err(invalid(
                format!("{path}[{i}]"),
                format!(
                    "the interior angle is {:.2} degrees; a footprint corner must be between \
                     5 and 355 degrees",
                    angle.to_degrees()
                ),
            ));
        }
    }
    Ok(ring)
}

/// `(-d.y, d.x)`: the left of a direction, which is inward on a ring with its solid on the left.
fn left(d: DVec2) -> DVec2 {
    DVec2::new(-d.y, d.x)
}

fn reversed_keeping_first(ring: &[DVec2]) -> Vec<DVec2> {
    ring.iter()
        .take(1)
        .chain(ring[1..].iter().rev())
        .copied()
        .collect()
}

/// The angle on the left of a ring at a vertex: inside the solid, for a footprint's rings.
fn vertex_angle(ring: &[DVec2], i: usize) -> f64 {
    let n = ring.len();
    let d0 = ring[i] - ring[(i + n - 1) % n];
    let d1 = ring[(i + 1) % n] - ring[i];
    PI - d0.perp_dot(d1).atan2(d0.dot(d1))
}

fn drop_collinear(ring: &[DVec2]) -> Vec<DVec2> {
    let n = ring.len();
    (0..n)
        .filter(|&i| {
            let d0 = (ring[i] - ring[(i + n - 1) % n]).normalize();
            let d1 = (ring[(i + 1) % n] - ring[i]).normalize();
            !(d0.perp_dot(d1).abs() < 1e-9 && d0.dot(d1) > 0.0)
        })
        .map(|i| ring[i])
        .collect()
}

fn point_segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let length = ab.length_squared();
    let t = if length > 0.0 {
        ((p - a).dot(ab) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// Whether two segments cross or come within [`ON_EDGE`] of each other.
fn segments_meet(p0: DVec2, p1: DVec2, q0: DVec2, q1: DVec2) -> bool {
    let o1 = (p1 - p0).perp_dot(q0 - p0);
    let o2 = (p1 - p0).perp_dot(q1 - p0);
    let o3 = (q1 - q0).perp_dot(p0 - q0);
    let o4 = (q1 - q0).perp_dot(p1 - q0);
    if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
        return true;
    }
    point_segment_distance(q0, p0, p1) <= ON_EDGE
        || point_segment_distance(q1, p0, p1) <= ON_EDGE
        || point_segment_distance(p0, q0, q1) <= ON_EDGE
        || point_segment_distance(p1, q0, q1) <= ON_EDGE
}

/// Whether any edge of one ring meets any edge of the other.
fn rings_meet(a: &[DVec2], b: &[DVec2]) -> bool {
    (0..a.len()).any(|i| {
        let (a0, a1) = (a[i], a[(i + 1) % a.len()]);
        (0..b.len()).any(|j| segments_meet(a0, a1, b[j], b[(j + 1) % b.len()]))
    })
}

fn on_ring(ring: &[DVec2], p: DVec2) -> bool {
    let n = ring.len();
    (0..n).any(|i| point_segment_distance(p, ring[i], ring[(i + 1) % n]) <= ON_EDGE)
}

/// Signed area, positive counter-clockwise.
pub fn ring_area(ring: &[DVec2]) -> f64 {
    crate::retriangulate::signed_area_2d(ring)
}

/// Whether no two non-adjacent edges meet, and the ring has at least 3 vertices.
pub fn ring_is_simple(ring: &[DVec2]) -> bool {
    crate::profile::ring_is_simple(ring)
}

/// Whether `p` lies inside or on the ring (within `1e-9` m of an edge counts as on). Either
/// winding.
pub fn ring_contains(ring: &[DVec2], p: DVec2) -> bool {
    if ring.len() < 3 {
        return false;
    }
    if on_ring(ring, p) {
        return true;
    }
    let n = ring.len();
    let mut inside = false;
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Whether two simple rings share interior area: true when an earcut triangle of one and one of
/// the other overlap by more than `1e-9` m on every separating axis. Touching along an edge or
/// at a point is false, and so is a gap of any width.
pub fn rings_overlap(a: &[DVec2], b: &[DVec2]) -> bool {
    let ta = ring_triangles(a);
    let tb = ring_triangles(b);
    ta.iter()
        .any(|p| tb.iter().any(|q| triangles_overlap(p, q)))
}

fn ring_triangles(ring: &[DVec2]) -> Vec<[DVec2; 3]> {
    match crate::retriangulate::earcut_polygon_2d(ring, &[]) {
        Some((points, triangles)) => triangles
            .iter()
            .map(|t| [points[t[0]], points[t[1]], points[t[2]]])
            .collect(),
        None => Vec::new(),
    }
}

fn triangles_overlap(p: &[DVec2; 3], q: &[DVec2; 3]) -> bool {
    let project = |tri: &[DVec2; 3], axis: DVec2| {
        tri.iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                let s = v.dot(axis);
                (lo.min(s), hi.max(s))
            })
    };
    for tri in [p, q] {
        for i in 0..3 {
            let Some(axis) = left(tri[(i + 1) % 3] - tri[i]).try_normalize() else {
                return false;
            };
            let (p_lo, p_hi) = project(p, axis);
            let (q_lo, q_hi) = project(q, axis);
            if p_hi.min(q_hi) - p_lo.max(q_lo) <= 1e-9 {
                return false;
            }
        }
    }
    true
}

/// Drop duplicate vertices (closer than `tol`), spikes (edges doubling back) and collinear
/// vertices (within `tol` of the line through their neighbours), repeatedly, and wind the result
/// counter-clockwise, keeping its first surviving vertex first. Empty when nothing with area is
/// left.
pub fn clean_ring(ring: &[DVec2], tol: f64) -> Vec<DVec2> {
    let mut points = ring.to_vec();
    'pass: loop {
        let n = points.len();
        if n < 3 {
            return Vec::new();
        }
        for i in 0..n {
            if points[i].distance(points[(i + 1) % n]) < tol {
                points.remove((i + 1) % n);
                continue 'pass;
            }
        }
        for i in 0..n {
            let prev = points[(i + n - 1) % n];
            let next = points[(i + 1) % n];
            let base = next - prev;
            let length = base.length();
            let off_line = if length < tol {
                0.0
            } else {
                base.perp_dot(points[i] - prev).abs() / length
            };
            if off_line < tol {
                points.remove(i);
                continue 'pass;
            }
        }
        break;
    }
    let area = ring_area(&points);
    if area.abs() < tol * tol {
        return Vec::new();
    }
    if area < 0.0 {
        reversed_keeping_first(&points)
    } else {
        points
    }
}

/// Cut a simple ring by the line through `point` with unit `normal`: returns the cleaned pieces
/// with `(p - point)·normal < 0` and those with `>= 0`.
///
/// A vertex within `1e-9` m of the line is on it. An edge lying on the line bounds the piece on
/// the side its solid is on; the cut segments become edges of the pieces either side. Pieces are
/// counter-clockwise, pass `clean_ring(.., 1e-9)`, start at their least vertex (least `x`, then
/// least `z`), and each side's list is sorted by that vertex. Either winding of `ring` is read.
pub fn split_ring(
    ring: &[DVec2],
    point: DVec2,
    normal: DVec2,
) -> (Vec<Vec<DVec2>>, Vec<Vec<DVec2>>) {
    let mut ring = ring.to_vec();
    if ring.len() < 3 {
        return (Vec::new(), Vec::new());
    }
    if ring_area(&ring) < 0.0 {
        ring = reversed_keeping_first(&ring);
    }
    let side = |p: DVec2| {
        let s = (p - point).dot(normal);
        if s.abs() <= ON_EDGE { 0.0 } else { s }
    };
    // The ring with a vertex wherever an edge crosses the line, each with its signed distance.
    let n = ring.len();
    let mut points: Vec<(DVec2, f64)> = Vec::with_capacity(n * 2);
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let (sa, sb) = (side(a), side(b));
        points.push((a, sa));
        if (sa < 0.0 && sb > 0.0) || (sa > 0.0 && sb < 0.0) {
            points.push((a + (b - a) * (sa / (sa - sb)), 0.0));
        }
    }
    // Which side each edge bounds: true for the front.
    let m = points.len();
    let front: Vec<bool> = (0..m)
        .map(|i| {
            let (a, sa) = points[i];
            let (b, sb) = points[(i + 1) % m];
            if sa < 0.0 || sb < 0.0 {
                false
            } else if sa > 0.0 || sb > 0.0 {
                true
            } else {
                left(b - a).dot(normal) >= 0.0
            }
        })
        .collect();
    let tangent = DVec2::new(normal.y, -normal.x);
    let behind = pieces_on(&points, &front, false, point, -tangent);
    let ahead = pieces_on(&points, &front, true, point, tangent);
    (behind, ahead)
}

/// The pieces of one side of a split: the ring's chains on that side, each closed to the next
/// along the line. `along` is the direction a closing segment runs with that side on its left.
fn pieces_on(
    points: &[(DVec2, f64)],
    front: &[bool],
    want: bool,
    point: DVec2,
    along: DVec2,
) -> Vec<Vec<DVec2>> {
    let m = points.len();
    if front.iter().all(|&f| f != want) {
        return Vec::new();
    }
    // A vertex on the line with both its edges on this side splits the side there when the solid
    // wraps round it to the other side: the cut runs through the vertex, and the pieces either
    // side of it only touch.
    // `along` has this side on its left, so the other side is on its right.
    let other_side = -along.perp();
    let pinched: Vec<bool> = (0..m)
        .map(|i| {
            let prev = (i + m - 1) % m;
            if points[i].1 != 0.0 || front[prev] != want || front[i] != want {
                return false;
            }
            let v = points[i].0;
            let out = points[(i + 1) % m].0 - v;
            let back = points[prev].0 - v;
            let turn = |x: DVec2| out.perp_dot(x).atan2(out.dot(x)).rem_euclid(TAU);
            let toward = turn(other_side);
            toward > 0.0 && toward < turn(back)
        })
        .collect();
    let breaks = |i: usize| front[i] == want && (front[(i + m - 1) % m] != want || pinched[i]);
    if !(0..m).any(breaks) {
        return finish_pieces(vec![points.iter().map(|p| p.0).collect()]);
    }
    let mut chains: Vec<Vec<DVec2>> = Vec::new();
    for i in 0..m {
        if breaks(i) {
            let mut chain = vec![points[i].0];
            let mut k = i;
            loop {
                k = (k + 1) % m;
                chain.push(points[k].0);
                if front[k] != want || pinched[k] {
                    break;
                }
            }
            chains.push(chain);
        }
    }
    // Every chain starts and ends on the line. Walking the line in `along`, each end is closed
    // to the next start: between them the solid lies on this side.
    let t = |p: DVec2| (p - point).dot(along);
    let mut events: Vec<(f64, bool, usize)> = chains
        .iter()
        .enumerate()
        .flat_map(|(c, chain)| {
            [
                (t(chain[0]), false, c),
                (t(chain[chain.len() - 1]), true, c),
            ]
        })
        .collect();
    // At one point a start goes first, so a chain that ends where another starts is not closed
    // to it: that is a pinch, and the two are separate pieces.
    events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut next = vec![usize::MAX; chains.len()];
    let mut ends = std::collections::VecDeque::new();
    let mut starts = std::collections::VecDeque::new();
    for &(_, is_end, chain) in &events {
        if is_end {
            ends.push_back(chain);
        } else if let Some(end) = ends.pop_front() {
            next[end] = chain;
        } else {
            starts.push_back(chain);
        }
    }
    while let (Some(end), Some(start)) = (ends.pop_front(), starts.pop_front()) {
        next[end] = start;
    }
    let mut used = vec![false; chains.len()];
    let mut pieces = Vec::new();
    for first in 0..chains.len() {
        if used[first] {
            continue;
        }
        let mut piece = Vec::new();
        let mut chain = first;
        loop {
            used[chain] = true;
            piece.extend_from_slice(&chains[chain]);
            let following = next[chain];
            if following == usize::MAX || used[following] {
                break;
            }
            chain = following;
        }
        pieces.push(piece);
    }
    finish_pieces(pieces)
}

fn finish_pieces(pieces: Vec<Vec<DVec2>>) -> Vec<Vec<DVec2>> {
    let least = |a: &DVec2, b: &DVec2| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y));
    let mut pieces: Vec<Vec<DVec2>> = pieces
        .iter()
        .map(|piece| clean_ring(piece, ON_EDGE))
        .filter(|piece| !piece.is_empty())
        .map(|mut piece| {
            let start = (0..piece.len())
                .min_by(|&i, &j| least(&piece[i], &piece[j]))
                .unwrap_or(0);
            piece.rotate_left(start);
            piece
        })
        .collect();
    pieces.sort_by(|a, b| least(&a[0], &b[0]));
    pieces
}

/// Where two lines `p + s·d` and `q + t·e` meet; `None` when parallel (`|d × e| < 1e-12`).
pub fn line_intersection(p: DVec2, d: DVec2, q: DVec2, e: DVec2) -> Option<DVec2> {
    let cross = d.perp_dot(e);
    if cross.abs() < 1e-12 {
        return None;
    }
    Some(p + d * ((q - p).perp_dot(e) / cross))
}
