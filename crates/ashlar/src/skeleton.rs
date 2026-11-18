//! Straight skeletons of footprints.
//!
//! Move every edge of a footprint inward at one metre per unit of time, each along its own
//! normal, and the corners trace a tree of straight arcs. That tree is the straight skeleton,
//! and each edge sweeps one face of it. Lift every point of a face by its distance from the
//! face's edge and the faces become a roof: one plane per eave, hips over convex corners,
//! valleys over reflex ones, ridges where two eaves meet head on.
//!
//! ```
//! use ashlar::{Footprint, skeleton::straight_skeleton};
//!
//! // A 10 x 6 rectangle: two hips at each end and a 4 m ridge between them, at a depth of 3 m.
//! let plan = Footprint::rect([0.0, 0.0], [10.0, 6.0])?;
//! let skeleton = straight_skeleton(&plan)?;
//! assert_eq!(skeleton.nodes.len(), 6);
//! assert_eq!(skeleton.arcs.len(), 5);
//! assert!((skeleton.max_time - 3.0).abs() < 1e-9);
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
//!
//! The wavefront is advanced from event to event, and the next event is found by trying every
//! vertex against every edge. That is quadratic per step, which is milliseconds at the 256
//! vertices a [`Footprint`] allows, and it leaves no event queue to go stale. Every event at one
//! time and place is resolved by one rule: the wavefront edges that leave the meeting point are
//! sorted by angle and paired round it, so a plus, a regular star or a courtyard, where many
//! events land together, takes the same path as a lone corner.
#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plane geometry reads best in the letters it is written in"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use glam::DVec2;

use crate::ValidationError;
use crate::footprint::{Footprint, clean_ring, ring_area};

/// An edge of the input: `ring` 0 is the outer ring, `index` the edge from vertex `index` to
/// `index + 1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeRef {
    /// Which ring: 0 the outer, `h + 1` hole `h`.
    pub ring: u32,
    /// Which edge of that ring.
    pub index: u32,
}

/// A point the wavefront reached at `time`: its distance from the lines of the edges whose faces
/// meet there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonNode {
    /// Where, in the footprint's `[x, z]`.
    pub position: DVec2,
    /// When; 0 for the footprint's own vertices.
    pub time: f64,
}

/// A straight piece of the skeleton between two nodes, with the two faces either side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonArc {
    /// The node it starts at, the earlier of the two when their times differ.
    pub from: u32,
    /// The node it ends at.
    pub to: u32,
    /// The edges whose faces it separates, the lesser first.
    pub faces: [EdgeRef; 2],
}

/// The region one input edge sweeps: a simple polygon of node indices, counter-clockwise,
/// starting `[edge start, edge end, ...]`.
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonFace {
    /// The edge that swept it.
    pub edge: EdgeRef,
    /// Its corners, as indices into [`StraightSkeleton::nodes`].
    pub nodes: Vec<u32>,
}

/// The straight skeleton of a [`Footprint`]: see [`straight_skeleton`].
#[derive(Clone, Debug, PartialEq)]
pub struct StraightSkeleton {
    /// The input vertices first, ring by ring in ring order, each at time 0; then every event
    /// node.
    pub nodes: Vec<SkeletonNode>,
    /// Every arc, each once.
    pub arcs: Vec<SkeletonArc>,
    /// One per input edge, in `Footprint::edges` order.
    pub faces: Vec<SkeletonFace>,
    /// The latest node time: the inradius-like depth of the footprint.
    pub max_time: f64,
    /// The footprint it was made from, for [`wavefront`](Self::wavefront).
    source: Footprint,
}

/// The straight skeleton of `footprint`, unweighted: every edge moves inward at unit speed.
///
/// Collinear vertices are kept and give coplanar neighbouring faces; a roof wants
/// [`Footprint::simplified`] first. Reflex vertices, holes and any number of events at one
/// time are all taken.
///
/// # Errors
///
/// Never refuses a valid `Footprint`. An internal inconsistency (an event that cannot be
/// relinked, a face that does not close) comes back as a `ValidationError` with path
/// `skeleton` and a reason starting `internal:`, naming where and when it happened.
pub fn straight_skeleton(footprint: &Footprint) -> Result<StraightSkeleton, ValidationError> {
    let mut sim = Sim::new(footprint);
    sim.run(None)?;
    let faces = sim.faces(footprint)?;
    let max_time = sim.nodes.iter().map(|n| n.time).fold(0.0, f64::max);
    let arcs = sim.arc_list();
    Ok(StraightSkeleton {
        nodes: sim.nodes,
        arcs,
        faces,
        max_time,
        source: footprint.clone(),
    })
}

impl StraightSkeleton {
    /// The face of `edge`.
    ///
    /// # Panics
    ///
    /// When the footprint has no such edge.
    pub fn face(&self, edge: EdgeRef) -> &SkeletonFace {
        let offset: usize = (0..edge.ring)
            .map(|ring| self.source.ring(ring).len())
            .sum();
        let face = &self.faces[offset + edge.index as usize];
        assert_eq!(face.edge, edge, "edge {edge:?} is not in this skeleton");
        face
    }

    /// The wavefront at `time`: the footprint offset inward by `time`, as rings, each with the
    /// solid on its left as a footprint's rings are, collinear vertices dropped. Empty at or
    /// past [`max_time`](Self::max_time).
    ///
    /// This is the offset a mansard's curb runs round, and unlike [`Footprint::offset`] it
    /// follows the skeleton past the first event: a ring splits, or one shrinks away, as the
    /// faces say.
    pub fn wavefront(&self, time: f64) -> Vec<Vec<DVec2>> {
        if !time.is_finite() || time < 0.0 {
            return Vec::new();
        }
        let mut sim = Sim::new(&self.source);
        match sim.run(Some(time)) {
            Ok(()) => sim.loops_at(time),
            Err(_) => Vec::new(),
        }
    }
}

fn internal(reason: impl Into<String>) -> ValidationError {
    ValidationError {
        path: "skeleton".into(),
        reason: format!("internal: {}", reason.into()),
    }
}

fn index(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

/// The supporting line of one input edge.
#[derive(Clone, Copy)]
struct Line {
    a: DVec2,
    d: DVec2,
    n: DVec2,
}

/// A wavefront vertex. Its position is `origin + vel * (t - t0)`; the edge it starts carries the
/// label `out`, and the edge that ends at it carries its predecessor's.
#[derive(Clone, Copy)]
struct Vert {
    origin: DVec2,
    t0: f64,
    vel: DVec2,
    /// The node it set out from; `None` for a point inserted on an edge for one event.
    node: Option<u32>,
    out: usize,
    prev: usize,
    next: usize,
    alive: bool,
}

/// One kinetic run of a wavefront.
struct Sim {
    lines: Vec<Line>,
    labels: Vec<EdgeRef>,
    verts: Vec<Vert>,
    nodes: Vec<SkeletonNode>,
    /// `(from, to, label, label)` as emitted, before duplicates are merged.
    arcs: Vec<(u32, u32, usize, usize)>,
    t: f64,
    /// Distance under which two things are one, `1e-9 D`.
    tol: f64,
    /// Radius of one event's cluster, `1e-7 D`.
    radius: f64,
    /// Nodes from this index on were made by the events being resolved now.
    fresh: usize,
}

/// Unit-speed velocity of a vertex between two edges, or `None` when they are anti-parallel.
fn velocity(n_in: DVec2, n_out: DVec2) -> Option<DVec2> {
    let det = n_in.perp_dot(n_out);
    if det.abs() < 1e-12 {
        return (n_in.dot(n_out) > 0.0).then_some(n_in);
    }
    Some(DVec2::new(n_out.y - n_in.y, n_in.x - n_out.x) / det)
}

fn point_segment(p: DVec2, a: DVec2, b: DVec2) -> (f64, DVec2) {
    let ab = b - a;
    let length = ab.length_squared();
    let s = if length > 0.0 {
        ((p - a).dot(ab) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let foot = a + ab * s;
    (p.distance(foot), foot)
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn union(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (find(parent, a), find(parent, b));
    if ra != rb {
        let (lo, hi) = (ra.min(rb), ra.max(rb));
        parent[hi] = lo;
    }
}

impl Sim {
    fn new(footprint: &Footprint) -> Self {
        let [min, max] = footprint.bounds();
        let scale = min.distance(max).max(1.0);
        let mut sim = Self {
            lines: Vec::new(),
            labels: Vec::new(),
            verts: Vec::new(),
            nodes: Vec::new(),
            arcs: Vec::new(),
            t: 0.0,
            tol: 1e-9 * scale,
            radius: 1e-7 * scale,
            fresh: 0,
        };
        for edge in footprint.edges() {
            sim.labels.push(EdgeRef {
                ring: edge.ring,
                index: edge.index,
            });
            sim.lines.push(Line {
                a: edge.a,
                d: edge.direction(),
                n: edge.inward(),
            });
        }
        let mut first = 0;
        for ring in 0..footprint.ring_count() {
            let points = footprint.ring(ring);
            let n = points.len();
            for (i, p) in points.iter().enumerate() {
                sim.nodes.push(SkeletonNode {
                    position: *p,
                    time: 0.0,
                });
                let prev = first + (i + n - 1) % n;
                let next = first + (i + 1) % n;
                sim.verts.push(Vert {
                    origin: *p,
                    t0: 0.0,
                    vel: DVec2::ZERO,
                    node: Some(index(first + i)),
                    out: first + i,
                    prev,
                    next,
                    alive: true,
                });
            }
            first += n;
        }
        for v in 0..sim.verts.len() {
            let (n_in, n_out) = (sim.lines[sim.in_label(v)].n, sim.lines[sim.verts[v].out].n);
            sim.verts[v].vel = velocity(n_in, n_out).unwrap_or(DVec2::ZERO);
        }
        sim
    }

    fn in_label(&self, v: usize) -> usize {
        self.verts[self.verts[v].prev].out
    }

    fn pos_at(&self, v: usize, t: f64) -> DVec2 {
        let vert = &self.verts[v];
        vert.origin + vert.vel * (t - vert.t0)
    }

    fn pos(&self, v: usize) -> DVec2 {
        self.pos_at(v, self.t)
    }

    fn alive(&self) -> Vec<usize> {
        (0..self.verts.len())
            .filter(|&v| self.verts[v].alive)
            .collect()
    }

    fn is_reflex(&self, v: usize) -> bool {
        let d_in = self.lines[self.in_label(v)].d;
        let d_out = self.lines[self.verts[v].out].d;
        d_in.perp_dot(d_out) < -1e-12
    }

    fn is_spike(&self, v: usize) -> bool {
        let n_in = self.lines[self.in_label(v)].n;
        let n_out = self.lines[self.verts[v].out].n;
        n_in.perp_dot(n_out).abs() < 1e-12 && n_in.dot(n_out) < 0.0
    }

    fn add_node(&mut self, position: DVec2) -> u32 {
        self.nodes.push(SkeletonNode {
            position,
            time: self.t,
        });
        index(self.nodes.len() - 1)
    }

    fn emit(&mut self, from: u32, to: u32, a: usize, b: usize) {
        if from != to {
            self.arcs.push((from, to, a, b));
        }
    }

    /// Run until the wavefront is gone, or until `stop` when given.
    fn run(&mut self, stop: Option<f64>) -> Result<(), ValidationError> {
        let cap = 16 * self.verts.len() + 64;
        for _ in 0..cap {
            let alive = self.alive();
            if alive.is_empty() {
                return Ok(());
            }
            let Some((time, participants)) = self.next_event(&alive) else {
                let p = self.pos(alive[0]);
                return Err(internal(format!(
                    "{} wavefront vertices left with no event, one at ({:.6}, {:.6}) at time {:.6}",
                    alive.len(),
                    p.x,
                    p.y,
                    self.t
                )));
            };
            if let Some(stop) = stop
                && time >= stop - self.tol
            {
                return Ok(());
            }
            self.t = time.max(self.t);
            self.resolve(&participants)?;
        }
        Err(internal(format!(
            "no end after {cap} events, at time {:.6}",
            self.t
        )))
    }

    /// The earliest event and every vertex taking part in an event at about that time.
    fn next_event(&self, alive: &[usize]) -> Option<(f64, Vec<usize>)> {
        let mut candidates: Vec<(f64, usize)> = Vec::new();
        let now = self.t;
        for &v in alive {
            // An edge event: the edge starting at `v` shrinks to nothing.
            let w = self.verts[v].next;
            let d = self.lines[self.verts[v].out].d;
            let s0 = (self.pos(w) - self.pos(v)).dot(d);
            let rate = (self.verts[w].vel - self.verts[v].vel).dot(d);
            if rate < -1e-12 {
                let dt = (-s0 / rate).max(0.0);
                candidates.push((now + dt, v));
                candidates.push((now + dt, w));
            }
        }
        for &v in alive {
            if !self.is_reflex(v) {
                continue;
            }
            let (pv, vel) = (self.pos(v), self.verts[v].vel);
            for &u in alive {
                let w = self.verts[u].next;
                if u == v || w == v {
                    continue;
                }
                let line = self.lines[self.verts[u].out];
                let h0 = (pv - line.a).dot(line.n) - now;
                let rate = 1.0 - vel.dot(line.n);
                if rate <= 1e-12 || h0 < -self.tol {
                    continue;
                }
                let dt = (h0 / rate).max(0.0);
                // Two vertices that just left one node lie on each other's edges' lines; that is
                // where they came from, not an event.
                let node = self.verts[v].node;
                if dt <= self.tol
                    && node.is_some()
                    && (self.verts[u].node == node || self.verts[w].node == node)
                {
                    continue;
                }
                let at = now + dt;
                let hit = pv + vel * dt;
                let (pu, pw) = (self.pos_at(u, at), self.pos_at(w, at));
                let length = (pw - pu).dot(line.d);
                if length <= self.tol {
                    continue;
                }
                let along = (hit - pu).dot(line.d);
                if along < -self.tol || along > length + self.tol {
                    continue;
                }
                candidates.push((at, v));
            }
        }
        let best = candidates.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
        if !best.is_finite() {
            return None;
        }
        let mut participants: Vec<usize> = candidates
            .iter()
            .filter(|c| c.0 <= best + self.tol)
            .map(|c| c.1)
            .collect();
        participants.sort_unstable();
        participants.dedup();
        Some((best, participants))
    }

    /// Cluster everything that meets at the current time round the participants, and resolve
    /// each cluster.
    fn resolve(&mut self, participants: &[usize]) -> Result<(), ValidationError> {
        self.fresh = self.nodes.len();
        let alive = self.alive();
        let mut parent: Vec<usize> = (0..self.verts.len()).collect();
        for (i, &a) in alive.iter().enumerate() {
            for &b in &alive[i + 1..] {
                if self.pos(a).distance(self.pos(b)) < self.radius {
                    union(&mut parent, a, b);
                }
            }
        }
        let mut active: Vec<usize> = participants.iter().map(|&p| find(&mut parent, p)).collect();
        active.sort_unstable();
        active.dedup();
        let in_active = |parent: &mut Vec<usize>, active: &[usize], v: usize| {
            active.binary_search(&find(parent, v)).is_ok()
        };
        // Vertices that land on an edge they are not on split it there.
        let mut changed = true;
        while changed {
            changed = false;
            let members: Vec<usize> = self
                .alive()
                .into_iter()
                .filter(|&v| in_active(&mut parent, &active, v))
                .collect();
            'members: for &m in &members {
                let pm = self.pos(m);
                for u in self.alive() {
                    let w = self.verts[u].next;
                    if u == m || w == m {
                        continue;
                    }
                    let (rm, ru, rw) = (
                        find(&mut parent, m),
                        find(&mut parent, u),
                        find(&mut parent, w),
                    );
                    if ru == rm && rw == rm {
                        continue;
                    }
                    let (pu, pw) = (self.pos(u), self.pos(w));
                    let (distance, foot) = point_segment(pm, pu, pw);
                    if distance >= self.radius {
                        continue;
                    }
                    if pm.distance(pu) < 2.0 * self.radius {
                        if ru != rm {
                            union(&mut parent, m, u);
                            changed = true;
                        }
                    } else if pm.distance(pw) < 2.0 * self.radius {
                        if rw != rm {
                            union(&mut parent, m, w);
                            changed = true;
                        }
                    } else {
                        let split = self.verts.len();
                        self.verts.push(Vert {
                            origin: foot,
                            t0: self.t,
                            vel: DVec2::ZERO,
                            node: None,
                            out: self.verts[u].out,
                            prev: u,
                            next: w,
                            alive: true,
                        });
                        self.verts[u].next = split;
                        self.verts[w].prev = split;
                        parent.push(split);
                        union(&mut parent, m, split);
                        changed = true;
                    }
                    if changed {
                        break 'members;
                    }
                }
            }
            let roots: Vec<usize> = active.iter().map(|&r| find(&mut parent, r)).collect();
            active = roots;
            active.sort_unstable();
            active.dedup();
        }
        let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for v in self.alive() {
            let root = find(&mut parent, v);
            if active.binary_search(&root).is_ok() {
                clusters.entry(root).or_default().push(v);
            }
        }
        let mut fresh = Vec::new();
        for members in clusters.values() {
            fresh.extend(self.resolve_cluster(members, None)?);
        }
        self.settle(fresh)
    }

    /// End every member at one node and pair the edges that leave it round that node.
    /// Returns the vertices made.
    fn resolve_cluster(
        &mut self,
        members: &[usize],
        node: Option<u32>,
    ) -> Result<Vec<usize>, ValidationError> {
        #[expect(clippy::cast_precision_loss, reason = "a cluster's member count")]
        let centre = members.iter().map(|&m| self.pos(m)).sum::<DVec2>() / members.len() as f64;
        let node = if let Some(node) = node {
            node
        } else {
            self.event_node(members, centre)
        };
        // A vertex sets out from its node at the node's own time, so it stays on its lines.
        let (position, start) = (
            self.nodes[node as usize].position,
            self.nodes[node as usize].time,
        );
        for &m in members {
            if let Some(start) = self.verts[m].node {
                let (a, b) = (self.in_label(m), self.verts[m].out);
                self.emit(start, node, a, b);
            }
        }
        let inside = |v: usize| members.contains(&v);
        // Rays at the node: (angle, outgoing, the vertex across the edge, label).
        let mut rays: Vec<(f64, bool, usize, usize)> = Vec::new();
        for &m in members {
            let p = self.verts[m].prev;
            if !inside(p) {
                let label = self.verts[p].out;
                rays.push((angle(-self.lines[label].d), false, p, label));
            }
            let q = self.verts[m].next;
            if !inside(q) {
                let label = self.verts[m].out;
                rays.push((angle(self.lines[label].d), true, q, label));
            }
        }
        for &m in members {
            self.verts[m].alive = false;
        }
        let incoming = rays.iter().filter(|r| !r.1).count();
        if incoming * 2 != rays.len() {
            return Err(internal(format!(
                "{} edges come into the event at ({:.6}, {:.6}), time {:.6}, and {} leave it",
                incoming,
                position.x,
                position.y,
                self.t,
                rays.len() - incoming
            )));
        }
        // Sort by angle; rays at one angle (within 1e-9 rad) are one direction, and there an
        // outgoing edge comes before an incoming one, so two edges that run back to back pair
        // into a zero-width wedge that the spike rule then peels.
        rays.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut group = 0;
        let mut keyed: Vec<(usize, bool, usize, usize, usize)> = Vec::with_capacity(rays.len());
        for (i, ray) in rays.iter().enumerate() {
            if i > 0 && ray.0 - rays[i - 1].0 > 1e-9 {
                group += 1;
            }
            keyed.push((group, !ray.1, i, ray.2, ray.3));
        }
        keyed.sort_unstable();
        let mut used = vec![false; keyed.len()];
        let mut made = Vec::new();
        let k = keyed.len();
        for i in 0..k {
            if keyed[i].1 {
                continue;
            }
            let Some(j) = (1..=k)
                .map(|s| (i + s) % k)
                .find(|&j| keyed[j].1 && !used[j])
            else {
                return Err(internal(format!(
                    "an edge leaving ({:.6}, {:.6}) at time {:.6} has no edge to pair with",
                    position.x, position.y, self.t
                )));
            };
            used[j] = true;
            let (q, out) = (keyed[i].3, keyed[i].4);
            let p = keyed[j].3;
            let v = self.verts.len();
            self.verts.push(Vert {
                origin: position,
                t0: start,
                vel: DVec2::ZERO,
                node: Some(node),
                out,
                prev: p,
                next: q,
                alive: true,
            });
            self.verts[p].next = v;
            self.verts[q].prev = v;
            made.push(v);
        }
        Ok(made)
    }

    /// The node a cluster's events make, at their meeting point. Events a hair apart in time,
    /// resolved in two passes, are one node.
    fn event_node(&mut self, members: &[usize], centre: DVec2) -> u32 {
        let (at, time) = self.meeting_point(members, centre);
        let same = self
            .nodes
            .iter()
            .position(|n| n.position.distance(at) < self.tol && (n.time - time).abs() < self.tol);
        if let Some(same) = same {
            index(same)
        } else {
            let node = self.add_node(at);
            self.nodes[node as usize].time = time;
            node
        }
    }

    /// Where the lines of every face meeting at a cluster meet, and when: the point and time
    /// that are, in the least-squares sense, `time` from every one of those lines. A cluster
    /// gathers events up to `1e-7 D` apart, and its centroid alone would be off by that much.
    /// Where the lines leave the point free, the one nearest the centroid is taken; where they
    /// fix one away from the cluster, the centroid and the current time stand.
    fn meeting_point(&self, members: &[usize], centre: DVec2) -> (DVec2, f64) {
        let mut labels: Vec<usize> = members
            .iter()
            .flat_map(|&m| [self.in_label(m), self.verts[m].out])
            .collect();
        labels.sort_unstable();
        labels.dedup();
        // Rows `(n.x, n.y, -1) · (p, t) = n · a`. The correction from the centroid and the
        // current time is solved for, not the point itself, so a nearly singular system costs
        // digits of a residual of 1e-7 m and not of the coordinates. A light pull toward that
        // guess picks, of all the points the lines leave free (two collinear pairs fix only a
        // bisector), the nearest one.
        let guess = glam::DVec3::new(centre.x, centre.y, self.t);
        let mut ata = glam::DMat3::ZERO;
        let mut atr = glam::DVec3::ZERO;
        for &label in &labels {
            let line = self.lines[label];
            let row = glam::DVec3::new(line.n.x, line.n.y, -1.0);
            ata += glam::DMat3::from_cols(row * row.x, row * row.y, row * row.z);
            atr += row * (line.n.dot(line.a) - row.dot(guess));
        }
        let fallback = (centre, self.t);
        let x = guess + (ata + glam::DMat3::IDENTITY * 1e-9).inverse() * atr;
        let (at, time) = (DVec2::new(x.x, x.y), x.z);
        if !(at.is_finite() && time.is_finite())
            || at.distance(centre) > self.radius
            || (time - self.t).abs() > self.radius
        {
            return fallback;
        }
        (at, time)
    }

    /// End `v` at a node where it stands now, unless it already set out from one here.
    fn end_at_node(&mut self, v: usize) -> u32 {
        let here = self.pos(v);
        if let Some(node) = self.verts[v].node
            && node as usize >= self.fresh
            && self.nodes[node as usize].position.distance(here) < self.radius
        {
            return node;
        }
        let node = self.add_node(here);
        if let Some(start) = self.verts[v].node {
            let (a, b) = (self.in_label(v), self.verts[v].out);
            self.emit(start, node, a, b);
        }
        let vert = &mut self.verts[v];
        vert.node = Some(node);
        vert.origin = here;
        vert.t0 = self.t;
        node
    }

    /// Give every new vertex its velocity, joining same-line pairs, peeling spikes and retiring
    /// loops that have collapsed, until none of those is left.
    fn settle(&mut self, mut work: Vec<usize>) -> Result<(), ValidationError> {
        let mut guard = 0;
        while let Some(v) = work.pop() {
            guard += 1;
            if guard > 64 * self.verts.len() + 64 {
                return Err(internal(format!(
                    "the events at time {:.6} do not settle",
                    self.t
                )));
            }
            if !self.verts[v].alive {
                continue;
            }
            let (p, q) = (self.verts[v].prev, self.verts[v].next);
            if q == v {
                // A loop of one: all of it has met at this node.
                self.end_at_node(v);
                self.verts[v].alive = false;
                continue;
            }
            if self.verts[q].next == v {
                // A loop of two has no width: its two edges lie on one another, and the stretch
                // between its vertices is an arc between their faces.
                let (a, b) = (self.end_at_node(v), self.end_at_node(q));
                let (la, lb) = (self.verts[v].out, self.verts[q].out);
                if la != lb {
                    self.emit(a, b, la, lb);
                }
                self.verts[v].alive = false;
                self.verts[q].alive = false;
                continue;
            }
            let (lin, lout) = (self.in_label(v), self.verts[v].out);
            if lin == lout {
                // Two pieces of one edge's line: one edge, not a vertex.
                self.end_at_node(v);
                self.verts[v].alive = false;
                self.verts[p].next = q;
                self.verts[q].prev = p;
                work.push(p);
                continue;
            }
            if self.is_spike(v) {
                self.peel(v, &mut work)?;
                continue;
            }
            let (n_in, n_out) = (self.lines[lin].n, self.lines[lout].n);
            self.verts[v].vel = velocity(n_in, n_out).unwrap_or(DVec2::ZERO);
        }
        Ok(())
    }

    /// A vertex whose two edges run back along one line is a zero-width wedge: the stretch to
    /// the nearer neighbour is a ridge, swept at this time by both faces.
    fn peel(&mut self, v: usize, work: &mut Vec<usize>) -> Result<(), ValidationError> {
        let (p, q) = (self.verts[v].prev, self.verts[v].next);
        let (lin, lout) = (self.in_label(v), self.verts[v].out);
        let here = self.pos(v);
        let start = self.end_at_node(v);
        let toward_p = here.distance(self.pos(p)) <= here.distance(self.pos(q));
        let target = if toward_p { p } else { q };
        let end = self.end_at_node(target);
        self.emit(start, end, lin, lout);
        self.verts[v].alive = false;
        self.verts[p].next = q;
        self.verts[q].prev = p;
        if toward_p {
            self.verts[p].out = lout;
        }
        // Whatever else stands at the ridge's end meets there too.
        let at = self.pos(target);
        let members: Vec<usize> = self
            .alive()
            .into_iter()
            .filter(|&x| self.pos(x).distance(at) < self.radius)
            .collect();
        if members.len() > 1 {
            work.extend(self.resolve_cluster(&members, Some(end))?);
        } else {
            work.push(target);
        }
        Ok(())
    }

    /// The live loops at `time`, cleaned, each with the solid on its left.
    fn loops_at(&self, time: f64) -> Vec<Vec<DVec2>> {
        let mut seen = vec![false; self.verts.len()];
        let mut rings = Vec::new();
        for start in 0..self.verts.len() {
            if !self.verts[start].alive || seen[start] {
                continue;
            }
            let mut ring = Vec::new();
            let mut v = start;
            while !seen[v] {
                seen[v] = true;
                ring.push(self.pos_at(v, time));
                v = self.verts[v].next;
            }
            let area = ring_area(&ring);
            let mut cleaned = clean_ring(&ring, self.tol * 10.0);
            if cleaned.is_empty() {
                continue;
            }
            if area < 0.0 {
                cleaned = cleaned
                    .iter()
                    .take(1)
                    .chain(cleaned[1..].iter().rev())
                    .copied()
                    .collect();
            }
            rings.push(cleaned);
        }
        rings
    }

    /// Every arc once, its `from` the earlier node, its faces in order.
    fn arc_list(&self) -> Vec<SkeletonArc> {
        let mut seen: BTreeSet<(u32, u32, EdgeRef, EdgeRef)> = BTreeSet::new();
        let mut arcs = Vec::new();
        for &(a, b, la, lb) in &self.arcs {
            let (na, nb) = (self.nodes[a as usize], self.nodes[b as usize]);
            let (from, to) = if (na.time, a) <= (nb.time, b) {
                (a, b)
            } else {
                (b, a)
            };
            let (fa, fb) = (self.labels[la], self.labels[lb]);
            let faces = if fa <= fb { [fa, fb] } else { [fb, fa] };
            if seen.insert((from, to, faces[0], faces[1])) {
                arcs.push(SkeletonArc { from, to, faces });
            }
        }
        arcs
    }

    /// Each edge's face: the edge, then the arcs of its label walked from the edge's end back to
    /// its start.
    fn faces(&self, footprint: &Footprint) -> Result<Vec<SkeletonFace>, ValidationError> {
        let arcs = self.arc_list();
        let mut faces = Vec::with_capacity(self.labels.len());
        let mut first = 0;
        for ring in 0..footprint.ring_count() {
            let n = footprint.ring(ring).len();
            for i in 0..n {
                let edge = EdgeRef {
                    ring,
                    index: index(i),
                };
                let (a, b) = (index(first + i), index(first + (i + 1) % n));
                let mut links: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
                for arc in &arcs {
                    if arc.faces.contains(&edge) {
                        links.entry(arc.from).or_default().push(arc.to);
                        links.entry(arc.to).or_default().push(arc.from);
                    }
                }
                links.entry(a).or_default().push(b);
                links.entry(b).or_default().push(a);
                let fault = |what: &str, node: u32| {
                    let p = self.nodes[node as usize];
                    internal(format!(
                        "the face of edge {i} of ring {ring} {what} at node {node}, \
                         ({:.6}, {:.6}) at time {:.6}",
                        p.position.x, p.position.y, p.time
                    ))
                };
                for (node, others) in &links {
                    if others.len() != 2 {
                        return Err(fault(&format!("meets {} arcs", others.len()), *node));
                    }
                }
                let mut nodes = vec![a, b];
                let (mut before, mut here) = (a, b);
                loop {
                    let others = &links[&here];
                    let next = if others[0] == before {
                        others[1]
                    } else {
                        others[0]
                    };
                    if next == a {
                        break;
                    }
                    if nodes.contains(&next) {
                        return Err(fault("comes back to itself", next));
                    }
                    nodes.push(next);
                    (before, here) = (here, next);
                }
                if nodes.len() != links.len() {
                    return Err(fault("is in more than one piece", a));
                }
                faces.push(SkeletonFace { edge, nodes });
            }
            first += n;
        }
        Ok(faces)
    }
}

/// The angle of a direction in `[0, TAU)`, with anything within 1e-9 of a full turn taken as 0.
fn angle(d: DVec2) -> f64 {
    let a = d.y.atan2(d.x).rem_euclid(TAU);
    if a > TAU - 1e-9 { 0.0 } else { a }
}
