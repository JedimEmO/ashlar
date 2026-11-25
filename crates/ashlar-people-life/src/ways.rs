//! The ways between places, and a walk along them.

use glam::Vec2;

use crate::village::{Village, VillageError};

/// How far to the right of a way's line a person walks, metres.
pub const KEEP_RIGHT: f32 = 0.9;
/// Half the stretch over which a walker's heading is taken, metres. It rounds the corners.
const HEADING_REACH: f32 = 0.45;

/// The shortest way between every two nodes.
#[derive(Clone, Debug)]
pub(crate) struct Ways {
    nodes: Vec<Vec2>,
    /// Whether a walker goes straight over each node.
    narrow: Vec<bool>,
    /// `next[a * n + b]`: the node after `a` on the way to `b`, or `u16::MAX` for none.
    next: Vec<u16>,
}

impl Ways {
    /// Works out the shortest ways of `village`.
    pub(crate) fn of(village: &Village) -> Result<Self, VillageError> {
        let nodes: Vec<Vec2> = village.nodes.iter().copied().map(Vec2::from).collect();
        let n = nodes.len();
        let mut length = vec![f32::INFINITY; n * n];
        let mut next = vec![u16::MAX; n * n];
        for node in 0..n {
            length[node * n + node] = 0.0;
            next[node * n + node] = index(node);
        }
        for (way, &[a, b]) in village.ways.iter().enumerate() {
            let (a, b) = (usize::from(a), usize::from(b));
            for end in [a, b] {
                if end >= n {
                    return Err(VillageError::Index {
                        what: format!("way {way}"),
                        kind: "node",
                        index: end,
                        len: n,
                    });
                }
            }
            let span = nodes[a].distance(nodes[b]);
            if span < length[a * n + b] {
                length[a * n + b] = span;
                length[b * n + a] = span;
                next[a * n + b] = index(b);
                next[b * n + a] = index(a);
            }
        }
        for via in 0..n {
            for from in 0..n {
                let first = length[from * n + via];
                if !first.is_finite() {
                    continue;
                }
                for to in 0..n {
                    let through = first + length[via * n + to];
                    if through < length[from * n + to] {
                        length[from * n + to] = through;
                        next[from * n + to] = next[from * n + via];
                    }
                }
            }
        }
        let mut narrow = vec![false; n];
        for &node in &village.narrows {
            if let Some(narrow) = narrow.get_mut(usize::from(node)) {
                *narrow = true;
            }
        }
        Ok(Self {
            nodes,
            narrow,
            next,
        })
    }

    /// Whether `to` can be reached from `from`.
    pub(crate) fn joined(&self, from: u16, to: u16) -> bool {
        self.next[usize::from(from) * self.nodes.len() + usize::from(to)] != u16::MAX
    }

    /// The walk from a spot at one node to a spot at another, keeping `aside` metres to the right.
    pub(crate) fn walk(&self, from: (Vec2, u16), to: (Vec2, u16), aside: f32) -> Walk {
        // Each point of the line, and how far to its right the walker keeps there.
        let mut line = vec![(from.0, 0.0)];
        if from.1 != to.1 && self.joined(from.1, to.1) {
            let n = self.nodes.len();
            let mut node = from.1;
            loop {
                let keep = if self.narrow[usize::from(node)] {
                    0.0
                } else {
                    aside
                };
                line.push((self.nodes[usize::from(node)], keep));
                if node == to.1 {
                    break;
                }
                node = self.next[usize::from(node) * n + usize::from(to.1)];
            }
        }
        line.push((to.0, 0.0));
        // A spot can lie past its node on the way: the walk would go to the node and
        // double back. The node is left out, and the walk goes straight to the next. A
        // narrow node is never left out: it is a gate or a door, and has to be gone through.
        while line.len() > 2 && line[1].1 > 0.0 && doubles_back(line[0].0, line[1].0, line[2].0) {
            line.remove(1);
        }
        while line.len() > 2 && line[line.len() - 2].1 > 0.0 && {
            let last = line.len() - 1;
            doubles_back(line[last].0, line[last - 1].0, line[last - 2].0)
        } {
            line.remove(line.len() - 2);
        }
        Walk::along(&keep_right(&line))
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a village's nodes are counted in a u16, and checked to be when it is read"
)]
const fn index(node: usize) -> u16 {
    node as u16
}

/// Whether going from `a` to `c` by way of `b` turns back on itself at `b`.
fn doubles_back(a: Vec2, b: Vec2, c: Vec2) -> bool {
    (b - a).normalize_or_zero().dot((c - b).normalize_or_zero()) < -0.2
}

/// `line` with each point moved to the right of the way it is walked by the metres
/// that go with it. The ends are where a person stands, and stay.
fn keep_right(line: &[(Vec2, f32)]) -> Vec<Vec2> {
    let right = |a: Vec2, b: Vec2| {
        let along = (b - a).normalize_or_zero();
        // The right of a heading `(x, z)` seen from above is `(-z, x)`.
        Vec2::new(-along.y, along.x)
    };
    let mut out = Vec::with_capacity(line.len());
    for (at, &(point, keep)) in line.iter().enumerate() {
        if at == 0 || at + 1 == line.len() {
            out.push(point);
            continue;
        }
        let before = right(line[at - 1].0, point);
        let after = right(point, line[at + 1].0);
        // Next to an end the walker keeps right of the way alone, not of the step off it
        // to a spot.
        let side = if at == 1 && at + 2 < line.len() {
            after
        } else if at + 2 == line.len() && at > 1 {
            before
        } else {
            // The mitre: the point both lanes pass through. Round a hairpin it runs
            // away, so it is held to twice the lane.
            let sum = before + after;
            let reach = (1.0 + before.dot(after)).max(0.5);
            sum / reach
        };
        out.push(point + side * keep);
    }
    out.dedup_by(|a, b| a.distance(*b) < 1e-3);
    out
}

/// A line walked from one end to the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    points: Vec<Vec2>,
    /// How far along the walk each point is.
    reached: Vec<f32>,
}

impl Walk {
    fn along(points: &[Vec2]) -> Self {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Village {
        Village {
            seconds_per_hour: 60.0,
            nodes: vec![
                [0.0, 0.0],
                [10.0, 0.0],
                [10.0, 10.0],
                [0.0, 10.0],
                [50.0, 50.0],
            ],
            ways: vec![[0, 1], [1, 2], [2, 3]],
            narrows: Vec::new(),
            places: Vec::new(),
            residents: Vec::new(),
        }
    }

    #[test]
    fn the_way_taken_is_the_shortest_one_there_is() {
        let ways = Ways::of(&square()).expect("the ways are sound");
        let walk = ways.walk((Vec2::new(0.0, 0.0), 0), (Vec2::new(0.0, 10.0), 3), 0.0);
        // Three sides of the square: there is no way straight across.
        assert!((walk.length() - 30.0).abs() < 1e-3, "{}", walk.length());
        assert!(!ways.joined(0, 4), "the fifth node is on no way");
    }

    #[test]
    fn a_walker_keeps_to_the_right_of_the_way_and_ends_on_the_spot() {
        let ways = Ways::of(&square()).expect("the ways are sound");
        let from = Vec2::new(-1.0, 0.0);
        let to = Vec2::new(10.0, 12.0);
        let walk = ways.walk((from, 0), (to, 2), 1.0);
        assert_eq!(walk.at(0.0), from);
        assert_eq!(walk.at(walk.length()), to);
        // Heading east along the first way, the right is `+Z`.
        let midway = walk.at(6.0);
        assert!((midway.y - 1.0).abs() < 0.05, "{midway}");
        assert!(walk.heading(6.0).x > 0.99);

        let mut gated = square();
        gated.narrows = vec![1];
        let ways = Ways::of(&gated).expect("the ways are sound");
        let through = ways.walk((from, 0), (to, 2), 1.0);
        assert!(
            through.points().contains(&Vec2::new(10.0, 0.0)),
            "a narrow node is gone straight over: {:?}",
            through.points()
        );
    }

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
    fn a_way_to_a_node_that_is_not_there_is_refused() {
        let mut village = square();
        village.ways.push([0, 9]);
        assert!(matches!(
            Ways::of(&village),
            Err(VillageError::Index {
                kind: "node",
                index: 9,
                ..
            })
        ));
    }
}
