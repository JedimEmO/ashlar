//! Ways drawn by hand between nodes, and the shortest walk along them.

use glam::Vec2;

use crate::{End, Navigator, Walk};

/// What is wrong with a graph of ways.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WaysError {
    /// A way names a node that is not there.
    #[error("way {way} names node {node}, and there are {len}")]
    Node {
        /// The number of the way.
        way: usize,
        /// The node it names.
        node: usize,
        /// How many nodes there are.
        len: usize,
    },
    /// There are more nodes than a `u16` counts.
    #[error("{0} nodes are more than are counted")]
    TooMany(usize),
}

/// A graph of ways between nodes, with the shortest way between every two worked out.
///
/// Building it is Floyd–Warshall: cubic in the nodes, which is nothing for the forty
/// of a hamlet and too much for a city's thousands.
#[derive(Clone, Debug)]
pub struct Ways {
    nodes: Vec<Vec2>,
    /// Whether a walker goes straight over each node.
    narrow: Vec<bool>,
    /// `next[a * n + b]`: the node after `a` on the way to `b`, or `u16::MAX` for none.
    next: Vec<u16>,
}

impl Ways {
    /// Works out the shortest ways over `nodes`, world `[x, z]`, joined in pairs by
    /// `ways`, either way. A walker goes straight over the nodes in `narrows`, and keeps
    /// to the right at the others; a narrow that names no node is ignored.
    ///
    /// # Errors
    ///
    /// [`WaysError`] when a way names a node that is not there, or there are more nodes
    /// than a `u16` counts.
    pub fn new(nodes: &[[f32; 2]], ways: &[[u16; 2]], narrows: &[u16]) -> Result<Self, WaysError> {
        if nodes.len() > usize::from(u16::MAX) {
            return Err(WaysError::TooMany(nodes.len()));
        }
        let nodes: Vec<Vec2> = nodes.iter().copied().map(Vec2::from).collect();
        let n = nodes.len();
        let mut length = vec![f32::INFINITY; n * n];
        let mut next = vec![u16::MAX; n * n];
        for node in 0..n {
            length[node * n + node] = 0.0;
            next[node * n + node] = index(node);
        }
        for (way, &[a, b]) in ways.iter().enumerate() {
            let (a, b) = (usize::from(a), usize::from(b));
            for end in [a, b] {
                if end >= n {
                    return Err(WaysError::Node {
                        way,
                        node: end,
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
        for &node in narrows {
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

    /// Whether node `to` can be reached from node `from`.
    #[must_use]
    pub fn nodes_joined(&self, from: u16, to: u16) -> bool {
        self.next
            .get(usize::from(from) * self.nodes.len() + usize::from(to))
            .is_some_and(|&next| next != u16::MAX)
    }

    /// The node nearest `at`, or `None` when there are no nodes.
    #[must_use]
    pub fn nearest(&self, at: Vec2) -> Option<u16> {
        (0..self.nodes.len())
            .min_by(|&a, &b| {
                self.nodes[a]
                    .distance_squared(at)
                    .total_cmp(&self.nodes[b].distance_squared(at))
            })
            .map(index)
    }

    /// The node an end is reached by: its own, or the nearest.
    fn node_of(&self, end: End) -> Option<u16> {
        end.node
            .filter(|&node| usize::from(node) < self.nodes.len())
            .or_else(|| self.nearest(end.at))
    }

    /// The walk from a spot at one node to a spot at another, keeping `aside` metres to
    /// the right.
    fn walk_between(&self, from: (Vec2, Option<u16>), to: (Vec2, Option<u16>), aside: f32) -> Walk {
        // Each point of the line, and how far to its right the walker keeps there.
        let mut line = vec![(from.0, 0.0)];
        if let (Some(start), Some(end)) = (from.1, to.1)
            && start != end
            && self.nodes_joined(start, end)
        {
            let n = self.nodes.len();
            let mut node = start;
            loop {
                let keep = if self.narrow[usize::from(node)] {
                    0.0
                } else {
                    aside
                };
                line.push((self.nodes[usize::from(node)], keep));
                if node == end {
                    break;
                }
                node = self.next[usize::from(node) * n + usize::from(end)];
            }
        }
        line.push((to.0, 0.0));
        // A spot can lie past its node on the way: the walk would go to the node and
        // double back. It joins the way where the way comes nearest the spot instead, past
        // the node, and is on the way from there: a straight line from the spot to the
        // next node can cross what the way goes round, a well, a bench, a wall. A narrow
        // node is never passed by: it is a gate or a door, and has to be gone through.
        while line.len() > 2 && line[1].1 > 0.0 && doubles_back(line[0].0, line[1].0, line[2].0) {
            match joins(line[0].0, line[1].0, line[2].0) {
                Some(join) => line[1].0 = join,
                None => {
                    line.remove(1);
                }
            }
        }
        while line.len() > 2 && line[line.len() - 2].1 > 0.0 && {
            let last = line.len() - 1;
            doubles_back(line[last].0, line[last - 1].0, line[last - 2].0)
        } {
            let last = line.len() - 1;
            match joins(line[last].0, line[last - 1].0, line[last - 2].0) {
                Some(join) => line[last - 1].0 = join,
                None => {
                    line.remove(last - 1);
                }
            }
        }
        Walk::along(&keep_right(&line))
    }
}

impl Navigator for Ways {
    fn walk(&self, from: End, to: End, lane: f32) -> Walk {
        self.walk_between(
            (from.at, self.node_of(from)),
            (to.at, self.node_of(to)),
            lane,
        )
    }

    fn joined(&self, from: End, to: End) -> bool {
        match (self.node_of(from), self.node_of(to)) {
            (Some(from), Some(to)) => self.nodes_joined(from, to),
            _ => false,
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the nodes are counted in a u16, and checked to be when the ways are built"
)]
const fn index(node: usize) -> u16 {
    node as u16
}

/// Where a walk from `spot` joins the way from `node` to `next`: the point of it nearest
/// the spot, or `None` when that is `next` itself or past it, and the way is joined
/// further on.
fn joins(spot: Vec2, node: Vec2, next: Vec2) -> Option<Vec2> {
    let along = next - node;
    let length = along.length_squared();
    if length < 1e-6 {
        return None;
    }
    let share = (spot - node).dot(along) / length;
    (share < 0.95).then(|| node + along * share.max(0.0))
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

#[cfg(test)]
mod tests {
    use super::*;

    const NODES: [[f32; 2]; 5] = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 10.0],
        [0.0, 10.0],
        [50.0, 50.0],
    ];
    const WAYS: [[u16; 2]; 3] = [[0, 1], [1, 2], [2, 3]];

    fn square(narrows: &[u16]) -> Ways {
        Ways::new(&NODES, &WAYS, narrows).expect("the ways are sound")
    }

    #[test]
    fn the_way_taken_is_the_shortest_one_there_is() {
        let ways = square(&[]);
        let walk = ways.walk(
            End::by(Vec2::new(0.0, 0.0), 0),
            End::by(Vec2::new(0.0, 10.0), 3),
            0.0,
        );
        // Three sides of the square: there is no way straight across.
        assert!((walk.length() - 30.0).abs() < 1e-3, "{}", walk.length());
        assert!(!ways.nodes_joined(0, 4), "the fifth node is on no way");
    }

    #[test]
    fn a_walker_keeps_to_the_right_of_the_way_and_ends_on_the_spot() {
        let ways = square(&[]);
        let from = Vec2::new(-1.0, 0.0);
        let to = Vec2::new(10.0, 12.0);
        let walk = ways.walk(End::by(from, 0), End::by(to, 2), 1.0);
        assert_eq!(walk.at(0.0), from);
        assert_eq!(walk.at(walk.length()), to);
        // Heading east along the first way, the right is `+Z`.
        let midway = walk.at(6.0);
        assert!((midway.y - 1.0).abs() < 0.05, "{midway}");
        assert!(walk.heading(6.0).x > 0.99);

        let gated = square(&[1]);
        let through = gated.walk(End::by(from, 0), End::by(to, 2), 1.0);
        assert!(
            through.points().contains(&Vec2::new(10.0, 0.0)),
            "a narrow node is gone straight over: {:?}",
            through.points()
        );
    }

    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a walk measured every five centimetres, a few hundred steps"
    )]
    fn a_spot_past_its_node_joins_the_way_where_it_is_nearest_and_cuts_no_corner() {
        let ways = square(&[]);
        // The spot is behind node 2 on the way up from node 1: the walk goes up the way
        // to the height of the spot and steps across, and does not go to node 2 and back
        // nor cut from node 1 straight to the spot over what stands in the corner.
        let walk = ways.walk(
            End::by(Vec2::new(0.0, 0.0), 0),
            End::by(Vec2::new(8.0, 6.0), 2),
            0.3,
        );
        let nearest = |at: Vec2| {
            (0..=(walk.length() * 20.0) as usize)
                .map(|step| walk.at(step as f32 / 20.0).distance(at))
                .fold(f32::INFINITY, f32::min)
        };
        assert!(nearest(Vec2::new(10.0, 10.0)) > 2.0, "{:?}", walk.points());
        assert!(nearest(Vec2::new(8.8, 3.4)) > 0.5, "{:?}", walk.points());
        assert!(nearest(Vec2::new(10.0, 6.0)) < 0.5, "{:?}", walk.points());
    }

    #[test]
    fn an_end_with_no_node_is_reached_by_the_nearest() {
        let ways = square(&[]);
        let from = Vec2::new(1.0, -1.0);
        let named = ways.walk(End::by(from, 0), End::by(Vec2::new(0.0, 10.0), 3), 0.0);
        let nearest = ways.walk(End::at(from), End::at(Vec2::new(0.0, 10.0)), 0.0);
        assert_eq!(named, nearest);
        assert!(ways.joined(End::at(from), End::at(Vec2::new(0.0, 10.0))));
        assert!(!ways.joined(End::at(from), End::at(Vec2::new(49.0, 50.0))));
    }

    #[test]
    fn a_way_to_a_node_that_is_not_there_is_refused() {
        let mut ways = WAYS.to_vec();
        ways.push([0, 9]);
        assert_eq!(
            Ways::new(&NODES, &ways, &[]).err(),
            Some(WaysError::Node {
                way: 3,
                node: 9,
                len: 5
            })
        );
    }
}
