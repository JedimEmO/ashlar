//! A 3D floor-aware line walked from one end to the other.

use glam::{Vec2, Vec3};

/// Half the stretch over which a walker's heading is taken, metres. It rounds the corners.
const HEADING_REACH: f32 = 0.45;

/// A line walked from one end to the other, in 2D or 3D.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    /// Planar `[x, z]` coordinates at each vertex.
    points: Vec<Vec2>,
    /// Vertical `y` height at each vertex (always same length as `points`).
    heights: Vec<f32>,
    /// Cumulative 3D arc length reached at each vertex.
    reached: Vec<f32>,
}

impl Walk {
    /// The planar walk through `points`, world `[x, z]`, in order (all heights `0.0`).
    #[must_use]
    pub fn along(points: &[Vec2]) -> Self {
        let mut kept: Vec<Vec2> = Vec::with_capacity(points.len());
        for &point in points {
            if kept.last().is_none_or(|last| last.distance(point) > 1e-4) {
                kept.push(point);
            }
        }
        let mut reached = Vec::with_capacity(kept.len());
        let mut so_far = 0.0;
        for (at, point) in kept.iter().enumerate() {
            if at > 0 {
                so_far += point.distance(kept[at - 1]);
            }
            reached.push(so_far);
        }
        let heights = vec![0.0; kept.len()];
        Self {
            points: kept,
            heights,
            reached,
        }
    }

    /// The 3D walk through `points`, world `[x, y, z]`, in order.
    #[must_use]
    pub fn along_3d(points: &[Vec3]) -> Self {
        let mut kept: Vec<Vec3> = Vec::with_capacity(points.len());
        for &point in points {
            if kept.last().is_none_or(|last| last.distance(point) > 1e-4) {
                kept.push(point);
            }
        }
        let mut pts_2d = Vec::with_capacity(kept.len());
        let mut heights = Vec::with_capacity(kept.len());
        let mut reached = Vec::with_capacity(kept.len());
        let mut so_far = 0.0;
        for (at, point) in kept.iter().enumerate() {
            if at > 0 {
                so_far += point.distance(kept[at - 1]);
            }
            pts_2d.push(Vec2::new(point.x, point.z));
            heights.push(point.y);
            reached.push(so_far);
        }
        Self {
            points: pts_2d,
            heights,
            reached,
        }
    }

    /// How long the walk is, metres.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.reached.last().copied().unwrap_or(0.0)
    }

    /// The planar points the walk goes through, world `[x, z]`.
    #[must_use]
    pub fn points(&self) -> &[Vec2] {
        &self.points
    }

    /// The heights at each vertex, parallel to [`points`](Self::points).
    #[must_use]
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// Full 3D vertices of the walk.
    #[must_use]
    pub fn points_3d(&self) -> Vec<Vec3> {
        self.points
            .iter()
            .zip(&self.heights)
            .map(|(&p, &y)| Vec3::new(p.x, y, p.y))
            .collect()
    }

    /// Internal segment interpolation parameters `(index_before, index_after, t)`.
    fn segment_at(&self, metres: f32) -> Option<(usize, usize, f32)> {
        if self.points.is_empty() {
            return None;
        }
        if self.points.len() == 1 {
            return Some((0, 0, 0.0));
        }
        let metres = metres.clamp(0.0, self.length());
        let after = self
            .reached
            .partition_point(|&reached| reached < metres)
            .clamp(1, self.points.len() - 1);
        let before = after - 1;
        let span = self.reached[after] - self.reached[before];
        let t = if span <= 1e-6 {
            1.0
        } else {
            ((metres - self.reached[before]) / span).clamp(0.0, 1.0)
        };
        Some((before, after, t))
    }

    /// Where a walker is after `metres`, planar world `[x, z]`.
    #[must_use]
    pub fn at(&self, metres: f32) -> Vec2 {
        let Some((before, after, t)) = self.segment_at(metres) else {
            return Vec2::ZERO;
        };
        self.points[before].lerp(self.points[after], t)
    }

    /// Vertical height `y` after `metres`.
    #[must_use]
    pub fn height_at(&self, metres: f32) -> f32 {
        let Some((before, after, t)) = self.segment_at(metres) else {
            return 0.0;
        };
        self.heights[before] + (self.heights[after] - self.heights[before]) * t
    }

    /// Full 3D position after `metres`.
    #[must_use]
    pub fn at_3d(&self, metres: f32) -> Vec3 {
        let p = self.at(metres);
        Vec3::new(p.x, self.height_at(metres), p.y)
    }

    /// Which way a walker faces after `metres`: planar `[x, z]` along the walk, rounding
    /// corners by degrees.
    #[must_use]
    pub fn heading(&self, metres: f32) -> Vec2 {
        let ahead = self.at(metres + HEADING_REACH);
        let behind = self.at(metres - HEADING_REACH);
        let chord = ahead - behind;
        if chord.length() > 0.2 {
            return chord.normalize();
        }
        // On a hairpin or very short walk, take the tangent just ahead/behind.
        let local = self.at(metres + 0.05) - self.at(metres - 0.05);
        local.normalize_or(Vec2::X)
    }

    /// The first `metres` of the walk: the same 3D line, ending where a walker is after
    /// that far.
    #[must_use]
    pub fn cut(&self, metres: f32) -> Self {
        let metres = metres.clamp(0.0, self.length());
        let mut pts: Vec<Vec3> = self
            .points
            .iter()
            .zip(&self.heights)
            .zip(&self.reached)
            .take_while(|&(_, &reached)| reached < metres)
            .map(|((&p, &y), _)| Vec3::new(p.x, y, p.y))
            .collect();
        let end = self.at_3d(metres);
        if pts.last().is_none_or(|last| last.distance(end) > 1e-6) {
            pts.push(end);
        }
        Self::along_3d(&pts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corner_is_turned_by_degrees() {
        let walk = Walk::along(&[Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)]);
        let before = walk.heading(9.0);
        let on = walk.heading(10.0);
        let after = walk.heading(11.0);
        assert!(before.x > 0.99 && after.y > 0.99);
        assert!(
            on.x > 0.5 && on.y > 0.5,
            "half way round at the corner: {on}"
        );
    }

    #[test]
    fn a_walk_cut_short_goes_the_same_way_and_ends_where_the_walker_was() {
        let walk = Walk::along(&[Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)]);
        for metres in [0.0, 4.0, 10.0, 13.5, 20.0, 25.0] {
            let cut = walk.cut(metres);
            assert!((cut.length() - metres.min(20.0)).abs() < 1e-4, "{metres}");
            assert_eq!(cut.at(0.0), walk.at(0.0));
            assert!(cut.at(cut.length()).distance(walk.at(metres)) < 1e-5);
            for along in [0.0, 2.0, 9.0, 12.0] {
                if along <= metres {
                    assert!(cut.at(along).distance(walk.at(along)) < 1e-5);
                }
            }
        }
    }

    #[test]
    fn a_3d_stair_walk_tracks_elevation_and_arc_length() {
        let walk = Walk::along_3d(&[
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 4.0, 0.0),
            Vec3::new(8.0, 4.0, 0.0),
        ]);
        assert!((walk.length() - 10.0).abs() < 1e-4);
        let mid_stair = walk.at_3d(2.5);
        assert!(mid_stair.distance(Vec3::new(1.5, 2.0, 0.0)) < 1e-4);
        let cut = walk.cut(2.5);
        assert!((cut.height_at(cut.length()) - 2.0).abs() < 1e-4);
    }
}
