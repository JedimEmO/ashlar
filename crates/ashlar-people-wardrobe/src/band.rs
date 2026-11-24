//! Fit a closed band around the actual mesh occupied by a waist layer.

use std::f32::consts::{PI, TAU};

use ashlar_people::BakedMesh;
use glam::{Vec2, Vec3};

/// A convex horizontal loop enclosing all triangles across the band's height.
/// Each polygon edge is a supporting line of the clipped mesh. This keeps
/// the straight sections between samples outside convex plate rims as well.
pub(crate) struct BandFit {
    points: Vec<Vec2>,
}

impl BandFit {
    pub(crate) fn measure(
        mesh: &BakedMesh,
        low: f32,
        high: f32,
        segments: usize,
        gap: f32,
    ) -> Option<Self> {
        Self::measure_where(mesh, low, high, segments, gap, |_| true)
    }

    pub(crate) fn measure_where(
        mesh: &BakedMesh,
        low: f32,
        high: f32,
        segments: usize,
        gap: f32,
        include: impl Fn(usize) -> bool,
    ) -> Option<Self> {
        let mut samples = Vec::new();
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| mesh.positions[index as usize]);
            if a.y.max(b.y).max(c.y) < low || a.y.min(b.y).min(c.y) > high {
                continue;
            }
            if !triangle.iter().any(|&i| include(i as usize)) {
                continue;
            }
            for (p, q) in [(a, b), (b, c), (c, a)] {
                if (low..=high).contains(&p.y) {
                    samples.push(Vec2::new(p.x, p.z));
                }
                for y in [low, high] {
                    if (p.y < y && q.y > y) || (p.y > y && q.y < y) {
                        let cross = p.lerp(q, (y - p.y) / (q.y - p.y));
                        samples.push(Vec2::new(cross.x, cross.z));
                    }
                }
            }
        }
        if samples.is_empty() {
            return None;
        }
        let step = TAU / segments as f32;
        let planes: Vec<_> = (0..segments)
            .map(|i| {
                let angle = PI + (i as f32 + 0.5) * step;
                let n = Vec2::new(angle.sin(), angle.cos());
                let distance = samples
                    .iter()
                    .map(|p| p.dot(n))
                    .fold(f32::NEG_INFINITY, f32::max);
                (n, distance + gap)
            })
            .collect();
        let points = (0..segments)
            .map(|i| {
                let (a, h) = planes[(i + segments - 1) % segments];
                let (b, k) = planes[i];
                Vec2::new(h * b.y - k * a.y, a.x * k - b.x * h) / a.perp_dot(b)
            })
            .collect();
        Some(Self { points })
    }

    /// Move a point radially out to the fitted loop when the underlayer would protrude.
    pub(crate) fn enclose(&self, position: Vec3, center_z: f32) -> Vec3 {
        let origin = Vec2::new(0., center_z);
        let radial = Vec2::new(position.x, position.z) - origin;
        let mut exit = f32::INFINITY;
        for (&a, &b) in self.points.iter().zip(self.points.iter().cycle().skip(1)) {
            let edge = b - a;
            let normal = Vec2::new(-edge.y, edge.x);
            let denom = normal.dot(radial);
            if denom > 1e-8 {
                exit = exit.min(normal.dot(a - origin) / denom);
            }
        }
        if exit.is_finite() && exit > 1.0 {
            let p = origin + radial * exit;
            return Vec3::new(p.x, position.y, p.y);
        }
        position
    }

    pub(crate) fn point(&self, theta: f32, y: f32, offset: f32) -> Vec3 {
        let segments = self.points.len();
        let t = ((theta - PI) / TAU).rem_euclid(1.0) * segments as f32;
        let index = t.floor() as usize % segments;
        let p = self.points[index].lerp(self.points[(index + 1) % segments], t.fract());
        Vec3::new(p.x + offset * theta.sin(), y, p.y + offset * theta.cos())
    }
}
