//! Plan geometry for deriving a building's ways: convex outlines, the cut of a solid at a
//! height, and how far a point or a line is from an outline.
#![allow(
    clippy::many_single_char_names,
    reason = "plane geometry, its points named as on paper"
)]

use glam::{Vec2, Vec3};

/// The convex outline of `points`, counter-clockwise, without repeated or collinear
/// points. One or two points for a degenerate set.
pub(crate) fn convex_outline(mut points: Vec<Vec2>) -> Vec<Vec2> {
    points.retain(|p| p.is_finite());
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup_by(|a, b| a.distance_squared(*b) < 1e-10);
    if points.len() < 3 {
        return points;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let mut lower: Vec<Vec2> = Vec::with_capacity(points.len());
    for &p in &points {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-9 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Vec2> = Vec::with_capacity(points.len());
    for &p in points.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-9 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// The plan outline of the convex solid with corners `points` where the plane `y = at`
/// cuts it, or `None` where the plane misses it.
pub(crate) fn cut_at(points: &[Vec3], at: f32) -> Option<Vec<Vec2>> {
    let (low, high) = points
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        });
    if !(low <= at && at <= high) {
        return None;
    }
    let mut cut = Vec::new();
    for (i, a) in points.iter().enumerate() {
        if (a.y - at).abs() < 1e-6 {
            cut.push(Vec2::new(a.x, a.z));
        }
        for b in &points[i + 1..] {
            if (a.y - at) * (b.y - at) < 0.0 {
                let share = (at - a.y) / (b.y - a.y);
                let p = a.lerp(*b, share);
                cut.push(Vec2::new(p.x, p.z));
            }
        }
    }
    let outline = convex_outline(cut);
    (!outline.is_empty()).then_some(outline)
}

/// Whether `p` is inside the polygon `ring`, by the even-odd rule.
pub(crate) fn inside(p: Vec2, ring: &[Vec2]) -> bool {
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut within = false;
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (ring[i], ring[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            within = !within;
        }
        j = i;
    }
    within
}

/// The distance from `p` to the segment `a`-`b`.
pub(crate) fn to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let length = ab.length_squared();
    let share = if length > 1e-12 {
        ((p - a).dot(ab) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * share)
}

/// The distance from `p` to the edges of `ring`, as a closed loop.
pub(crate) fn to_edges(p: Vec2, ring: &[Vec2]) -> f32 {
    match ring.len() {
        0 => f32::INFINITY,
        1 => p.distance(ring[0]),
        n => (0..n)
            .map(|i| to_segment(p, ring[i], ring[(i + 1) % n]))
            .fold(f32::INFINITY, f32::min),
    }
}

/// The distance from `p` to the convex outline `outline`: zero inside it.
pub(crate) fn to_outline(p: Vec2, outline: &[Vec2]) -> f32 {
    if inside(p, outline) {
        0.0
    } else {
        to_edges(p, outline)
    }
}

/// Whether the segments `a`-`b` and `c`-`d` cross or touch.
pub(crate) fn segments_meet(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let side = |p: Vec2, q: Vec2, r: Vec2| (q - p).perp_dot(r - p);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    let on = |p: Vec2, q: Vec2, r: Vec2| to_segment(r, p, q) < 1e-6;
    on(c, d, a) || on(c, d, b) || on(a, b, c) || on(a, b, d)
}

/// The distance from the segment `a`-`b` to the convex outline `outline`: zero where they
/// meet.
pub(crate) fn segment_to_outline(a: Vec2, b: Vec2, outline: &[Vec2]) -> f32 {
    let n = outline.len();
    if n == 0 {
        return f32::INFINITY;
    }
    if inside(a, outline) || inside(b, outline) {
        return 0.0;
    }
    let mut best = f32::INFINITY;
    for i in 0..n {
        let (c, d) = (outline[i], outline[(i + 1) % n]);
        if n > 1 && segments_meet(a, b, c, d) {
            return 0.0;
        }
        best = best
            .min(to_segment(c, a, b))
            .min(to_segment(a, c, d))
            .min(to_segment(b, c, d));
    }
    best
}

/// The area of the polygon `ring`, positive when counter-clockwise.
pub(crate) fn area(ring: &[Vec2]) -> f32 {
    let n = ring.len();
    (0..n)
        .map(|i| ring[i].perp_dot(ring[(i + 1) % n]))
        .sum::<f32>()
        * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_cut_at_half_its_height_is_its_plan() {
        let corners: Vec<Vec3> = (0..8)
            .map(|k| {
                Vec3::new(
                    if k & 1 == 0 { 0.0 } else { 2.0 },
                    if k & 2 == 0 { 0.0 } else { 1.0 },
                    if k & 4 == 0 { 0.0 } else { 3.0 },
                )
            })
            .collect();
        let cut = cut_at(&corners, 0.5).expect("cut");
        assert_eq!(cut.len(), 4);
        assert!((area(&cut) - 6.0).abs() < 1e-4);
        assert!(cut_at(&corners, 1.5).is_none());
        assert!(inside(Vec2::new(1.0, 1.0), &cut));
        assert!(
            (segment_to_outline(Vec2::new(3.0, -1.0), Vec2::new(3.0, 4.0), &cut) - 1.0).abs()
                < 1e-5
        );
        assert!(segment_to_outline(Vec2::new(-1.0, 1.0), Vec2::new(3.0, 1.0), &cut) < 1e-6);
    }

    #[test]
    fn a_wedge_cut_low_is_wider_than_cut_high() {
        // A ramp: full depth at the floor, nothing at its top edge's far side.
        let wedge = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(1.0, 0.0, 2.0),
            Vec3::new(0.0, 1.0, 2.0),
            Vec3::new(1.0, 1.0, 2.0),
        ];
        let low = cut_at(&wedge, 0.25).expect("low");
        let high = cut_at(&wedge, 0.75).expect("high");
        assert!(area(&low) > area(&high) * 2.0, "{low:?} {high:?}");
    }
}
