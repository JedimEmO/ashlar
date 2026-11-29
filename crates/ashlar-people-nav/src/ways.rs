//! Sparse 3D waypoint graphs with fast A\* shortest paths, $O(1)$ connectivity queries,
//! and LOS-safe graph rejoin.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::Mutex;

use glam::{Vec2, Vec3};

use crate::{End, Navigator, Walk};

/// Vertical weight used when choosing the nearest graph node across multi-storey spaces, so
/// a node directly below or above on another floor is strongly penalised.
const VERTICAL_NEAREST_PENALTY: f32 = 4.0;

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

/// Priority-queue entry for A\*.
#[derive(Clone, Copy, Debug)]
struct OpenNode {
    node: u16,
    f_score: f32,
}

impl PartialEq for OpenNode {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node && self.f_score.to_bits() == other.f_score.to_bits()
    }
}

impl Eq for OpenNode {}

impl Ord for OpenNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by f_score, tie-broken deterministically by node id.
        other
            .f_score
            .total_cmp(&self.f_score)
            .then_with(|| other.node.cmp(&self.node))
    }
}

impl PartialOrd for OpenNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// What a search keeps of each node, kept between searches so a walk allocates nothing
/// once the first has grown it to the graph's size.
#[derive(Debug, Default)]
struct Search {
    cost: Vec<f32>,
    came_from: Vec<u16>,
    closed: Vec<bool>,
    open: BinaryHeap<OpenNode>,
}

impl Search {
    fn reset(&mut self, n: usize) {
        self.cost.clear();
        self.cost.resize(n, f32::INFINITY);
        self.came_from.clear();
        self.came_from.resize(n, u16::MAX);
        self.closed.clear();
        self.closed.resize(n, false);
        self.open.clear();
    }
}

/// A [`Search`] for whichever walk takes it first; another walk at the same moment, on
/// another thread, makes its own.
#[derive(Debug, Default)]
struct Scratch(Mutex<Search>);

impl Clone for Scratch {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// A sparse 3D graph of ways between nodes, queried by A\*.
///
/// Memory and construction are $O(V + E)$ (scaling cleanly to thousands of city or station
/// nodes), connectivity checks are $O(1)$ via precomputed component IDs, and optional
/// 2D wall obstacle segments keep off-graph rejoin and corner shortcuts from cutting through
/// walls.
#[derive(Clone, Debug)]
pub struct Ways {
    /// 3D world position of each node.
    nodes: Vec<Vec3>,
    /// Optional storey index per node.
    storeys: Vec<Option<i32>>,
    /// Whether a walker goes straight over each node (doorway, gate, stair landing).
    narrow: Vec<bool>,
    /// Sparse undirected adjacency list: `(neighbor_node, edge_length)`.
    adj: Vec<Vec<(u16, f32)>>,
    /// Connected component id for each node, enabling $O(1)$ `nodes_joined`.
    component: Vec<u32>,
    /// Optional 2D wall/obstacle segments `(a, b)` with optional storey filter, used to keep
    /// off-graph rejoin and corner shortcuts from cutting through walls.
    obstacles: Vec<(Vec2, Vec2, Option<i32>)>,
    scratch: Scratch,
}

impl Ways {
    /// Builds a planar 2D graph over `nodes`, world `[x, z]`, joined in pairs by `ways`,
    /// either way. A walker goes straight over the nodes in `narrows`, and keeps to the
    /// right at the others; a narrow that names no node is ignored.
    ///
    /// # Errors
    ///
    /// [`WaysError`] when a way names a node that is not there, or there are more nodes
    /// than a `u16` counts.
    pub fn new(nodes: &[[f32; 2]], ways: &[[u16; 2]], narrows: &[u16]) -> Result<Self, WaysError> {
        let nodes_3d: Vec<[f32; 3]> = nodes.iter().map(|&[x, z]| [x, 0.0, z]).collect();
        Self::new_3d(&nodes_3d, &[], ways, narrows)
    }

    /// Builds a 3D floor-aware graph over `nodes` (`[x, y, z]`), optional per-node `storeys`
    /// (empty slice means `None` for all nodes), undirected edges `ways`, and `narrows`.
    ///
    /// # Errors
    ///
    /// [`WaysError`] when a way names a node outside `0..nodes.len()`, or `nodes.len()`
    /// exceeds `u16::MAX`.
    pub fn new_3d(
        nodes: &[[f32; 3]],
        storeys: &[Option<i32>],
        ways: &[[u16; 2]],
        narrows: &[u16],
    ) -> Result<Self, WaysError> {
        if nodes.len() > usize::from(u16::MAX) {
            return Err(WaysError::TooMany(nodes.len()));
        }
        let nodes: Vec<Vec3> = nodes.iter().copied().map(Vec3::from).collect();
        let n = nodes.len();
        let mut node_storeys = vec![None; n];
        for (dst, src) in node_storeys.iter_mut().zip(storeys.iter()) {
            *dst = *src;
        }

        let mut adj: Vec<Vec<(u16, f32)>> = vec![Vec::new(); n];
        for (way, &[a, b]) in ways.iter().enumerate() {
            let (ai, bi) = (usize::from(a), usize::from(b));
            for end in [ai, bi] {
                if end >= n {
                    return Err(WaysError::Node {
                        way,
                        node: end,
                        len: n,
                    });
                }
            }
            if ai == bi {
                continue;
            }
            let span = nodes[ai].distance(nodes[bi]);
            add_edge(&mut adj[ai], b, span);
            add_edge(&mut adj[bi], a, span);
        }

        // Precompute connected components in O(V + E).
        let mut component = vec![u32::MAX; n];
        let mut next_comp = 0_u32;
        let mut stack = Vec::new();
        for start in 0..n {
            if component[start] != u32::MAX {
                continue;
            }
            component[start] = next_comp;
            stack.push(start);
            while let Some(u) = stack.pop() {
                for &(v, _) in &adj[u] {
                    let vi = usize::from(v);
                    if component[vi] == u32::MAX {
                        component[vi] = next_comp;
                        stack.push(vi);
                    }
                }
            }
            next_comp += 1;
        }

        let mut narrow = vec![false; n];
        for &node in narrows {
            if let Some(slot) = narrow.get_mut(usize::from(node)) {
                *slot = true;
            }
        }

        Ok(Self {
            nodes,
            storeys: node_storeys,
            narrow,
            adj,
            component,
            obstacles: Vec::new(),
            scratch: Scratch::default(),
        })
    }

    /// Attaches 2D wall/obstacle segments `(a, b, storey)` that off-graph rejoin and corner
    /// shortcuts must not cross.
    #[must_use]
    pub fn with_obstacles(mut self, obstacles: Vec<(Vec2, Vec2, Option<i32>)>) -> Self {
        self.obstacles = obstacles;
        self
    }

    /// The ways, each once, its lower node first, in node order.
    #[must_use]
    pub fn ways(&self) -> Vec<[u16; 2]> {
        let mut out: Vec<[u16; 2]> = self
            .adj
            .iter()
            .enumerate()
            .flat_map(|(a, next)| {
                let a = index(a);
                next.iter()
                    .filter(move |(b, _)| a < *b)
                    .map(move |(b, _)| [a, *b])
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// The walls the ways hold: segments `(a, b, storey)` a walk leaving or joining the
    /// ways does not cross.
    #[must_use]
    pub fn walls(&self) -> &[(Vec2, Vec2, Option<i32>)] {
        &self.obstacles
    }

    /// Number of nodes in the graph.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// 3D world positions of all nodes.
    #[must_use]
    pub fn nodes_3d(&self) -> &[Vec3] {
        &self.nodes
    }

    /// Optional storey index of each node.
    #[must_use]
    pub fn storeys(&self) -> &[Option<i32>] {
        &self.storeys
    }

    /// Whether node `node` is marked narrow (walked straight through with zero lane offset).
    #[must_use]
    pub fn is_narrow(&self, node: u16) -> bool {
        self.narrow.get(usize::from(node)).copied().unwrap_or(false)
    }

    /// Whether node `to` can be reached from node `from`, in $O(1)$.
    #[must_use]
    pub fn nodes_joined(&self, from: u16, to: u16) -> bool {
        let Some(&a) = self.component.get(usize::from(from)) else {
            return false;
        };
        let Some(&b) = self.component.get(usize::from(to)) else {
            return false;
        };
        a == b
    }

    /// Returns `true` when the planar segment `a -> b` does not intersect any wall obstacle
    /// relevant to `storey`.
    #[must_use]
    pub fn has_los(&self, a: Vec2, b: Vec2, storey: Option<i32>) -> bool {
        if self.obstacles.is_empty() || a.distance_squared(b) < 1e-6 {
            return true;
        }
        for &(w0, w1, wall_storey) in &self.obstacles {
            if let (Some(s), Some(ws)) = (storey, wall_storey)
                && s != ws
            {
                continue;
            }
            if segments_intersect(a, b, w0, w1) {
                return false;
            }
        }
        true
    }

    /// The node nearest planar `at`, or `None` when there are no nodes.
    #[must_use]
    pub fn nearest(&self, at: Vec2) -> Option<u16> {
        self.nearest_3d(Vec3::new(at.x, 0.0, at.y), None)
    }

    /// The node nearest 3D `at`, preferring matching `storey` and unobstructed LOS when wall
    /// obstacles are present.
    #[must_use]
    pub fn nearest_3d(&self, at: Vec3, storey: Option<i32>) -> Option<u16> {
        if self.nodes.is_empty() {
            return None;
        }
        let at_xz = Vec2::new(at.x, at.z);
        let score = |i: usize| -> f32 {
            let p = self.nodes[i];
            let dx = p.x - at.x;
            let dz = p.z - at.z;
            let dy = (p.y - at.y) * VERTICAL_NEAREST_PENALTY;
            let storey_penalty = match (storey, self.storeys[i]) {
                (Some(a), Some(b)) if a != b => 1.0e4,
                _ => 0.0,
            };
            dx * dx + dz * dz + dy * dy + storey_penalty
        };

        if !self.obstacles.is_empty() {
            let visible = (0..self.nodes.len())
                .filter(|&i| {
                    let p = self.nodes[i];
                    let s = storey.or(self.storeys[i]);
                    self.has_los(at_xz, Vec2::new(p.x, p.z), s)
                })
                .min_by(|&a, &b| score(a).total_cmp(&score(b)));
            if let Some(best) = visible {
                return Some(index(best));
            }
        }

        (0..self.nodes.len())
            .min_by(|&a, &b| score(a).total_cmp(&score(b)))
            .map(index)
    }

    /// The node an end is reached by: its own, or the nearest visible node.
    fn node_of(&self, end: End) -> Option<u16> {
        end.node
            .filter(|&node| usize::from(node) < self.nodes.len())
            .or_else(|| self.nearest_3d(end.position(), end.storey))
    }

    /// Shortest node sequence from `start` to `goal` using A\*. Of two as short, the one
    /// whose nodes come off the search first, by length so far and then by the lower
    /// number, is taken, the same on every run.
    fn shortest_nodes(&self, start: u16, goal: u16) -> Option<Vec<u16>> {
        if !self.nodes_joined(start, goal) {
            return None;
        }
        if start == goal {
            return Some(vec![start]);
        }
        let n = self.nodes.len();
        let goal_pos = self.nodes[usize::from(goal)];
        let mut taken = self.scratch.0.try_lock();
        let mut own = Search::default();
        let search = match taken.as_deref_mut() {
            Ok(search) => search,
            Err(_) => &mut own,
        };
        search.reset(n);
        let Search {
            cost: g_score,
            came_from,
            closed,
            open,
        } = search;

        let s = usize::from(start);
        g_score[s] = 0.0;
        open.push(OpenNode {
            node: start,
            f_score: self.nodes[s].distance(goal_pos),
        });

        while let Some(OpenNode { node: u, .. }) = open.pop() {
            if u == goal {
                let mut path = Vec::new();
                let mut cur = goal;
                while cur != u16::MAX {
                    path.push(cur);
                    if cur == start {
                        break;
                    }
                    cur = came_from[usize::from(cur)];
                }
                path.reverse();
                return Some(path);
            }
            let ui = usize::from(u);
            if closed[ui] {
                continue;
            }
            closed[ui] = true;
            let base_g = g_score[ui];
            for &(v, cost) in &self.adj[ui] {
                let vi = usize::from(v);
                if closed[vi] {
                    continue;
                }
                let tentative = base_g + cost;
                if tentative < g_score[vi] {
                    came_from[vi] = u;
                    g_score[vi] = tentative;
                    let h = self.nodes[vi].distance(goal_pos);
                    open.push(OpenNode {
                        node: v,
                        f_score: tentative + h,
                    });
                }
            }
        }
        None
    }

    /// The walk from `from` to `to`, keeping `aside` metres to the right where ways are wide.
    fn walk_between(&self, from: End, to: End, aside: f32) -> Walk {
        let from_node = self.node_of(from);
        let to_node = self.node_of(to);
        let from_pos = from.position();
        let to_pos = to.position();
        let storey_from = from
            .storey
            .or_else(|| from_node.and_then(|n| self.storeys[usize::from(n)]));
        let storey_to = to
            .storey
            .or_else(|| to_node.and_then(|n| self.storeys[usize::from(n)]));

        // Each point of the line: `(3D pos, keep_right_metres)`.
        let mut line: Vec<(Vec3, f32)> = vec![(from_pos, 0.0)];
        if let (Some(start), Some(goal)) = (from_node, to_node)
            && start != goal
            && let Some(path) = self.shortest_nodes(start, goal)
        {
            for node in path {
                let keep = if self.narrow[usize::from(node)] {
                    0.0
                } else {
                    aside
                };
                line.push((self.nodes[usize::from(node)], keep));
            }
        }
        line.push((to_pos, 0.0));

        // Trim doubling-back at the start (respecting narrows and LOS obstacles).
        while line.len() > 2
            && line[1].1 > 0.0
            && doubles_back(xz(line[0].0), xz(line[1].0), xz(line[2].0))
        {
            match joins_3d(line[0].0, line[1].0, line[2].0) {
                Some(join) if self.has_los(xz(line[0].0), xz(join), storey_from) => {
                    line[1].0 = join;
                }
                None if self.has_los(xz(line[0].0), xz(line[2].0), storey_from) => {
                    line.remove(1);
                }
                _ => break,
            }
        }
        // Trim doubling-back at the end (respecting narrows and LOS obstacles).
        while line.len() > 2 && line[line.len() - 2].1 > 0.0 && {
            let last = line.len() - 1;
            doubles_back(xz(line[last].0), xz(line[last - 1].0), xz(line[last - 2].0))
        } {
            let last = line.len() - 1;
            match joins_3d(line[last].0, line[last - 1].0, line[last - 2].0) {
                Some(join) if self.has_los(xz(line[last].0), xz(join), storey_to) => {
                    line[last - 1].0 = join;
                }
                None if self.has_los(xz(line[last].0), xz(line[last - 2].0), storey_to) => {
                    line.remove(last - 1);
                }
                _ => break,
            }
        }
        Walk::along_3d(&keep_right_3d(&line))
    }
}

impl Navigator for Ways {
    fn walk(&self, from: End, to: End, lane: f32) -> Walk {
        self.walk_between(from, to, lane)
    }

    fn joined(&self, from: End, to: End) -> bool {
        match (self.node_of(from), self.node_of(to)) {
            (Some(a), Some(b)) => self.nodes_joined(a, b),
            _ => false,
        }
    }

    fn walls(&self) -> &[(Vec2, Vec2, Option<i32>)] {
        &self.obstacles
    }
}

fn add_edge(list: &mut Vec<(u16, f32)>, to: u16, cost: f32) {
    if let Some((_, existing)) = list.iter_mut().find(|(n, _)| *n == to) {
        if cost < *existing {
            *existing = cost;
        }
    } else {
        list.push((to, cost));
    }
}

#[inline]
const fn xz(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the nodes are counted in a u16, and checked to be when the ways are built"
)]
const fn index(node: usize) -> u16 {
    node as u16
}

/// Where a walk from `spot` joins the way from `node` to `next`: the 3D point on the
/// segment nearest `spot` in XZ, or `None` when that is at or past `next`.
fn joins_3d(spot: Vec3, node: Vec3, next: Vec3) -> Option<Vec3> {
    let along = xz(next) - xz(node);
    let length = along.length_squared();
    if length < 1e-6 {
        return None;
    }
    let share = (xz(spot) - xz(node)).dot(along) / length;
    (share < 0.95).then(|| node.lerp(next, share.clamp(0.0, 1.0)))
}

/// Whether going from `a` to `c` by way of `b` turns back on itself at `b`.
fn doubles_back(a: Vec2, b: Vec2, c: Vec2) -> bool {
    (b - a).normalize_or_zero().dot((c - b).normalize_or_zero()) < -0.2
}

/// Proper 2D segment intersection test (strict interior crossing, ignoring tiny endpoint
/// touches so doorway approach segments adjacent to wall endpoints remain clear).
fn segments_intersect(p0: Vec2, p1: Vec2, q0: Vec2, q1: Vec2) -> bool {
    let dir_p = p1 - p0;
    let dir_q = q1 - q0;
    let denom = dir_p.perp_dot(dir_q);
    if denom.abs() < 1e-7 {
        return false;
    }
    let delta = q0 - p0;
    let frac_p = delta.perp_dot(dir_q) / denom;
    let frac_q = delta.perp_dot(dir_p) / denom;
    frac_p > 1e-4 && frac_p < 1.0 - 1e-4 && frac_q > 1e-4 && frac_q < 1.0 - 1e-4
}

/// `line` with each point moved laterally to the right of the way in XZ by the metres that
/// go with it while preserving 3D heights. The ends stay exact.
fn keep_right_3d(line: &[(Vec3, f32)]) -> Vec<Vec3> {
    let right = |a: Vec3, b: Vec3| {
        let along = (xz(b) - xz(a)).normalize_or_zero();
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
        let side = if at == 1 && at + 2 < line.len() {
            after
        } else if at + 2 == line.len() && at > 1 {
            before
        } else {
            let sum = before + after;
            let reach = (1.0 + before.dot(after)).max(0.5);
            sum / reach
        };
        let off = side * keep;
        out.push(Vec3::new(point.x + off.x, point.y, point.z + off.y));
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

    #[test]
    fn of_two_ways_as_long_the_one_by_the_lower_node_is_taken_whatever_order_they_come_in() {
        // A square walked corner to corner: by node 1 or by node 2, both exactly 2 m.
        let nodes = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];
        let by_one = [Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::ONE];
        for ways in [
            [[0, 1], [1, 3], [0, 2], [2, 3]],
            [[2, 3], [0, 2], [1, 3], [0, 1]],
            [[3, 2], [2, 0], [3, 1], [1, 0]],
        ] {
            let graph = Ways::new(&nodes, &ways, &[]).expect("the ways are sound");
            for _ in 0..3 {
                let walk = graph.walk(End::by(Vec2::ZERO, 0), End::by(Vec2::ONE, 3), 0.0);
                assert_eq!(walk.points(), by_one, "{ways:?}");
            }
            // And a clone, with its own scratch, the same.
            let walk = graph
                .clone()
                .walk(End::by(Vec2::ZERO, 0), End::by(Vec2::ONE, 3), 0.0);
            assert_eq!(walk.points(), by_one);
        }
        // With the two corners' numbers swapped, it is by the other corner, now node 1.
        let swapped = [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0], [1.0, 1.0]];
        let graph = Ways::new(&swapped, &[[0, 1], [1, 3], [0, 2], [2, 3]], &[]).expect("sound");
        let walk = graph.walk(End::by(Vec2::ZERO, 0), End::by(Vec2::ONE, 3), 0.0);
        assert_eq!(walk.points(), [Vec2::ZERO, Vec2::new(0.0, 1.0), Vec2::ONE]);
    }

    #[test]
    fn walks_from_many_threads_at_once_agree() {
        let ways = square(&[]);
        let alone = ways.walk(
            End::by(Vec2::ZERO, 0),
            End::by(Vec2::new(0.0, 10.0), 3),
            0.3,
        );
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        let walk = ways.walk(
                            End::by(Vec2::ZERO, 0),
                            End::by(Vec2::new(0.0, 10.0), 3),
                            0.3,
                        );
                        assert_eq!(walk, alone);
                    }
                });
            }
        });
    }

    #[test]
    fn large_sparse_grid_builds_and_routes_with_a_star_instantly() {
        // 40x40 = 1,600 nodes (Floyd-Warshall would take 4 billion inner steps).
        let side = 40_usize;
        let mut nodes = Vec::with_capacity(side * side);
        let mut edges = Vec::new();
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        for z in 0..side {
            for x in 0..side {
                let id = (z * side + x) as u16;
                nodes.push([x as f32 * 2.0, z as f32 * 2.0]);
                if x + 1 < side {
                    edges.push([id, id + 1]);
                }
                if z + 1 < side {
                    edges.push([id, id + side as u16]);
                }
            }
        }
        let ways = Ways::new(&nodes, &edges, &[]).expect("grid");
        let last = u16::try_from(side * side - 1).expect("fits");
        assert!(ways.nodes_joined(0, last));
        let walk = ways.walk(
            End::by(Vec2::ZERO, 0),
            End::by(Vec2::splat(78.0), last),
            0.0,
        );
        assert!((walk.length() - 156.0).abs() < 1e-2);
    }

    #[test]
    fn los_obstacles_prevent_rejoin_through_walls() {
        // Wall at x=0.8; query at x=0.75 is geometrically closer to node 1 (x=1.0, dist 0.25)
        // behind the wall than node 0 (x=-1.0, dist 1.75) on the visible side.
        let ways = Ways::new(&[[-1.0, 0.0], [1.0, 0.0]], &[[0, 1]], &[])
            .expect("ways")
            .with_obstacles(vec![(Vec2::new(0.8, -5.0), Vec2::new(0.8, 5.0), None)]);
        assert_eq!(ways.nearest(Vec2::new(0.75, 0.0)), Some(0));
    }

    #[test]
    fn multi_storey_nearest_respects_floor() {
        let ways = Ways::new_3d(
            &[[0.0, 0.0, 0.0], [0.0, 3.2, 0.0]],
            &[Some(0), Some(1)],
            &[[0, 1]],
            &[],
        )
        .expect("3d");
        assert_eq!(ways.nearest_3d(Vec3::new(0.5, 3.2, 0.0), Some(1)), Some(1));
        assert_eq!(ways.nearest_3d(Vec3::new(0.5, 0.0, 0.0), Some(0)), Some(0));
    }
}
