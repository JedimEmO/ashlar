//! The plane geometry furnishing needs: turned rectangles, whether one lies inside a room's
//! outline, whether two overlap, and a band between two points.

use glam::DVec2;

use crate::footprint::{Footprint, ring_contains};

/// Two lengths closer than this are one.
const EPS: f64 = 1e-9;

/// A rectangle turned in the plan: its middle, the unit direction of its first side, and its
/// half sizes along that side and the one square to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub(super) centre: DVec2,
    pub(super) u: DVec2,
    pub(super) half: DVec2,
}

impl Rect {
    /// The rectangle `across` wide along `u` and `deep` along `v` (`u` turned a quarter left),
    /// from `back` (the middle of the side it starts at) to `deep` beyond it.
    pub(super) fn from_back(back: DVec2, u: DVec2, across: f64, deep: f64) -> Self {
        let v = DVec2::new(-u.y, u.x);
        Self {
            centre: back + v * (deep * 0.5),
            u,
            half: DVec2::new(across * 0.5, deep * 0.5),
        }
    }

    /// The direction of its second side: the first turned a quarter left.
    pub(super) fn v(&self) -> DVec2 {
        DVec2::new(-self.u.y, self.u.x)
    }

    /// Its corners, counter-clockwise when `u` and `v` are.
    pub(super) fn corners(&self) -> [DVec2; 4] {
        let (u, v) = (self.u * self.half.x, self.v() * self.half.y);
        [
            self.centre - u - v,
            self.centre + u - v,
            self.centre + u + v,
            self.centre - u + v,
        ]
    }

    /// Its corners as plain pairs.
    pub(super) fn quad(&self) -> [[f64; 2]; 4] {
        self.corners().map(|c| c.to_array())
    }

    /// The same rectangle grown by `margin` on every side.
    pub(super) fn grown(&self, margin: f64) -> Self {
        Self {
            half: self.half + DVec2::splat(margin),
            ..*self
        }
    }

    /// Whether the two share area: a separating axis among either's sides leaves none.
    pub(super) fn overlaps(&self, other: &Self) -> bool {
        let (mine, theirs) = (self.corners(), other.corners());
        for axis in [self.u, self.v(), other.u, other.v()] {
            let span = |corners: &[DVec2; 4]| {
                corners
                    .iter()
                    .map(|c| c.dot(axis))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                        (lo.min(d), hi.max(d))
                    })
            };
            let (a, b) = (span(&mine), span(&theirs));
            if a.1 <= b.0 + EPS || b.1 <= a.0 + EPS {
                return false;
            }
        }
        true
    }

    /// Whether `p` is inside it, or within `margin` of it.
    pub(super) fn contains(&self, p: DVec2, margin: f64) -> bool {
        let d = p - self.centre;
        d.dot(self.u).abs() <= self.half.x + margin && d.dot(self.v()).abs() <= self.half.y + margin
    }
}

/// A band `width` wide along the segment from `a` to `b`, ending at both points.
pub(super) fn band(a: DVec2, b: DVec2, width: f64) -> Option<Rect> {
    let length = a.distance(b);
    (length > EPS).then(|| Rect {
        centre: a.midpoint(b),
        u: (b - a) / length,
        half: DVec2::new(length * 0.5, width * 0.5),
    })
}

/// The ring moved `distance` inward, or the ring itself when it cannot be.
pub(super) fn shrunk(ring: &[DVec2], distance: f64) -> Vec<DVec2> {
    Footprint::new(ring.iter().map(DVec2::to_array))
        .and_then(|f| f.offset(distance))
        .map_or_else(|_| ring.to_vec(), |f| f.outer().to_vec())
}

/// Whether two segments cross at a point inside both.
fn crosses(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    d1 * d2 < -EPS && d3 * d4 < -EPS
}

/// Whether the rectangle lies inside the ring: every corner inside, and no edge of the ring
/// crossing one of its sides.
pub(super) fn inside(ring: &[DVec2], rect: &Rect) -> bool {
    let corners = rect.corners();
    if !corners.iter().all(|c| ring_contains(ring, *c)) {
        return false;
    }
    let n = ring.len();
    (0..n).all(|k| {
        let (a, b) = (ring[k], ring[(k + 1) % n]);
        // A ring corner inside the rectangle is a notch reaching into it.
        !rect.contains(a, -1e-6) && (0..4).all(|j| !crosses(a, b, corners[j], corners[(j + 1) % 4]))
    })
}

/// The signed area of a ring: positive counter-clockwise.
pub(super) fn signed_area(ring: &[DVec2]) -> f64 {
    let n = ring.len();
    (0..n)
        .map(|k| ring[k].perp_dot(ring[(k + 1) % n]))
        .sum::<f64>()
        * 0.5
}

/// The ring counter-clockwise.
pub(super) fn counter_clockwise(mut ring: Vec<DVec2>) -> Vec<DVec2> {
    if signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    ring
}

/// Distance from `p` to the segment `a b`.
pub(super) fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    super::partition::segment_distance(p, a, b)
}
