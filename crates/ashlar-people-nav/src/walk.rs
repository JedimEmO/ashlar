//! A line walked from one end to the other.

use glam::Vec2;

/// Half the stretch over which a walker's heading is taken, metres. It rounds the corners.
const HEADING_REACH: f32 = 0.45;

/// A line walked from one end to the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    points: Vec<Vec2>,
    /// How far along the walk each point is.
    reached: Vec<f32>,
}

impl Walk {
    /// The walk through `points`, world `[x, z]`, in order.
    #[must_use]
    pub fn along(points: &[Vec2]) -> Self {
        let mut reached = Vec::with_capacity(points.len());
        let mut so_far = 0.0;
        for (at, point) in points.iter().enumerate() {
            if at > 0 {
                so_far += point.distance(points[at - 1]);
            }
            reached.push(so_far);
        }
        Self {
            points: points.to_vec(),
            reached,
        }
    }

    /// How long the walk is, metres.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.reached.last().copied().unwrap_or(0.0)
    }

    /// The points the walk goes through, world `[x, z]`.
    #[must_use]
    pub fn points(&self) -> &[Vec2] {
        &self.points
    }

    /// Where a walker is after `metres`.
    #[must_use]
    pub fn at(&self, metres: f32) -> Vec2 {
        let metres = metres.clamp(0.0, self.length());
        let after = self
            .reached
            .partition_point(|&reached| reached < metres)
            .clamp(1, self.points.len().max(2) - 1);
        let Some(&to) = self.points.get(after) else {
            return self.points.first().copied().unwrap_or(Vec2::ZERO);
        };
        let from = self.points[after - 1];
        let span = self.reached[after] - self.reached[after - 1];
        if span <= 1e-6 {
            return to;
        }
        from.lerp(to, (metres - self.reached[after - 1]) / span)
    }

    /// Which way a walker faces after `metres`: along the walk, and round a corner by
    /// degrees.
    #[must_use]
    pub fn heading(&self, metres: f32) -> Vec2 {
        let ahead = self.at(metres + HEADING_REACH);
        let behind = self.at(metres - HEADING_REACH);
        let chord = ahead - behind;
        if chord.length() > 0.2 {
            return chord.normalize();
        }
        // On a hairpin the chord closes up: the way just ahead is the heading.
        (self.at(metres + 0.05) - self.at(metres)).normalize_or(Vec2::X)
    }

    /// The first `metres` of the walk: the same line, ending where a walker is after
    /// that far.
    #[must_use]
    pub fn cut(&self, metres: f32) -> Self {
        let metres = metres.clamp(0.0, self.length());
        let mut points: Vec<Vec2> = self
            .points
            .iter()
            .zip(&self.reached)
            .take_while(|&(_, &reached)| reached < metres)
            .map(|(&point, _)| point)
            .collect();
        let end = self.at(metres);
        if points.last().is_none_or(|last| last.distance(end) > 1e-6) {
            points.push(end);
        }
        Self::along(&points)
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
}
