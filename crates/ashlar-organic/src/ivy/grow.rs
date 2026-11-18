//! The walker: stems stepped along the host's surface from seeded roots.
//!
//! Each step re-finds the surface by ray. A ray along the growth direction
//! that meets a face turns an inner corner; a ray back down onto the surface
//! follows a flat or curved face; a ray back under the edge wraps an outer
//! corner. Tips are taken first in, first out, numbered in creation order, and
//! every random choice is `hash3(tip, node, salt, seed)`, so growth is the same
//! however it is called.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use ashlar::ValidationError;
use ashlar::glam::DVec3;
use ashlar::occlusion::sample_dual_ao;

use super::host::{IvyHost, lattice};
use super::{IVY_STEP, IvySpec, STEM_GAP};
use crate::noise::hash3;

/// How far past a keep-out a stem node must stay, in metres: the widest a
/// stem's tube can stand off its node's surface point, so no tube vertex
/// enters the box.
pub(crate) const STEM_MARGIN: f64 = 0.05;

/// How far short of its clearance a centre may stand before it is pushed,
/// and how far past it a push takes it, in metres: over the host's `f32`
/// rays' error, so a centre already clear is not pushed a hair at a time.
const PUSH_SLACK: f64 = 2e-4;

/// The thickest a stem's tube grows, in metres of radius.
const MAX_RADIUS: f64 = 0.014;

/// How far a root may be from the host and still find it, in metres.
const ROOT_REACH: f64 = 1.0;

/// One node of a stem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IvyNode {
    /// The point on the host the node stands over.
    pub surface: DVec3,
    /// The host's outward unit normal there. At a node that wraps an outer
    /// corner, the bisector of the two faces' normals.
    pub normal: DVec3,
    /// Unit growth direction in the surface's tangent plane.
    pub direction: DVec3,
    /// Stem metres from the stem's first node.
    pub along: f64,
    /// Tube radius in metres, from the stem metres downstream of the node.
    pub radius: f64,
    /// The tube's centre: `surface + normal * (radius + STEM_GAP)`, and 1.42
    /// times that offset at a node on an outer corner. At a node in an inner
    /// corner it is that far off both faces, and a node near one is pushed
    /// off the neighbouring face too, so the ring keeps `STEM_GAP` from both.
    pub centre: DVec3,
    /// Whether the node was inserted on an outer corner's arris.
    pub on_edge: bool,
    /// At a node an inner corner put on a new face, the outward unit normal
    /// of the face the step left, which the node stands 2 mm off.
    pub corner: Option<DVec3>,
}

/// One stem: a root's main stem or a branch.
#[derive(Clone, Debug, PartialEq)]
pub struct IvyStem {
    /// `0` for a main stem, one more for each branching, at most 3.
    pub generation: u8,
    /// The stem and node this one branches from; `None` for a main stem.
    pub parent: Option<(usize, usize)>,
    /// Nodes from the stem's start. A branch's first node is its parent's.
    pub nodes: Vec<IvyNode>,
}

impl IvyStem {
    /// Stem metres from the first node to the last.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.nodes.last().map_or(0.0, |node| node.along)
    }
}

/// Why tips stopped, and how much grew.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GrowthStats {
    /// Stem metres grown over every stem.
    pub stem_metres: f64,
    /// Roots that reached the host and stood clear of every keep-out.
    pub roots_grown: usize,
    /// Tips stopped because every turn of their step entered a keep-out.
    pub stopped_by_keep_out: usize,
    /// Tips stopped because every turn of their step rose past `max_height`.
    pub stopped_by_height: usize,
    /// Tips stopped because no ray found the surface again past an edge.
    pub stopped_by_miss: usize,
    /// Tips stopped because a ray met the inside of a solid, or because the
    /// step led into a slot too narrow for a stem.
    pub stopped_by_blocked: usize,
    /// Tips stopped because their own budget or `max_stem_metres` was spent.
    pub stopped_by_budget: usize,
}

/// The stems grown over a host, before they are meshed.
#[derive(Clone, Debug, PartialEq)]
pub struct IvyStems {
    /// Every stem in creation order; a branch comes after its parent.
    pub stems: Vec<IvyStem>,
    /// The lowest root's surface point, which `max_height` is measured from.
    pub lowest_root: f64,
    /// Why tips stopped, and how much grew.
    pub stats: GrowthStats,
}

/// Why a step was refused.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Refusal {
    KeepOut,
    Height,
    Blocked,
    Miss,
    Budget,
}

/// What a ray met.
enum Cast {
    /// A face seen from outside: distance and normal.
    Front(f64, DVec3),
    /// The inside of a face.
    Back,
    Miss,
}

fn cast(host: &IvyHost, origin: DVec3, dir: DVec3, max: f64) -> Cast {
    match host.hit(origin, dir, max) {
        Some((t, normal)) if normal.dot(dir) < 0.0 => Cast::Front(t, normal),
        Some(_) => Cast::Back,
        None => Cast::Miss,
    }
}

/// A step the surface allowed, before the spec's rules judge it.
struct Step {
    surface: DVec3,
    normal: DVec3,
    direction: DVec3,
    /// The arris point and the bisecting normal, for a step round an outer corner.
    edge: Option<(DVec3, DVec3)>,
    /// The normal of the face left, for a step into an inner corner.
    corner: Option<DVec3>,
    length: f64,
}

/// A tip waiting to grow.
struct Tip {
    surface: DVec3,
    normal: DVec3,
    direction: DVec3,
    generation: u8,
    budget: f64,
    parent: Option<(usize, usize)>,
}

/// `v` in the plane normal to `n`, unit, or `None` when it is (nearly) along `n`.
fn tangent(v: DVec3, n: DVec3) -> Option<DVec3> {
    let t = v - n * n.dot(v);
    (t.length_squared() > 1e-6).then(|| t.normalize())
}

/// `v` turned by `angle` radians about unit `axis`, for `v` normal to it.
fn turn(v: DVec3, axis: DVec3, angle: f64) -> DVec3 {
    let (sin, cos) = angle.sin_cos();
    v * cos + axis.cross(v) * sin
}

/// The ray steps of the walker, from `s` with normal `n` along tangent `w`.
fn step(host: &IvyHost, s: DVec3, n: DVec3, w: DVec3) -> Result<Step, Refusal> {
    let lifted = s + n * 0.002;
    // An inner corner: the step runs into a face.
    match cast(host, lifted, w, IVY_STEP) {
        Cast::Front(t, normal) => {
            let surface = lifted + w * t;
            // Away from the face the step left. Where the new face hangs over
            // the old one (a sill, a string course, a soffit), `w` laid onto
            // it points back into the wedge between them, and a stem that
            // follows it zig-zags there; reflected, it walks out along the
            // underside and round the nose.
            let direction = match (tangent(w, normal), tangent(n, normal)) {
                (Some(along), Some(away)) if along.dot(away) < 0.0 => {
                    along - away * (2.0 * along.dot(away))
                }
                (Some(along), _) => along,
                (None, Some(away)) => away,
                (None, None) => normal.any_orthonormal_vector(),
            };
            return Ok(Step {
                surface,
                normal,
                direction,
                edge: None,
                corner: Some(n),
                length: t,
            });
        }
        Cast::Back => return Err(Refusal::Blocked),
        Cast::Miss => {}
    }
    // A flat or curved face: drop back onto it ahead.
    let ahead = s + w * IVY_STEP;
    let above = ahead + n * 0.05;
    match cast(host, above, -n, 0.05 + 2.0 * IVY_STEP) {
        Cast::Front(t, normal) => {
            let surface = above - n * t;
            let direction = tangent(w, normal)
                .or_else(|| tangent(n, normal))
                .unwrap_or_else(|| normal.any_orthonormal_vector());
            return Ok(Step {
                surface,
                normal,
                direction,
                edge: None,
                corner: None,
                length: surface.distance(s),
            });
        }
        Cast::Back => return Err(Refusal::Blocked),
        Cast::Miss => {}
    }
    // An outer corner: look back under the edge for the face round it.
    let under = ahead - n * (STEM_GAP + 0.5 * IVY_STEP);
    match cast(host, under, -w, 2.0 * IVY_STEP) {
        Cast::Front(t, normal) => {
            let surface = under - w * t;
            let across = w.dot(normal);
            let edge_point = if across.abs() > 0.1 {
                s + w * ((surface - s).dot(normal) / across).clamp(0.0, IVY_STEP)
            } else {
                (s + surface) * 0.5
            };
            let bisector = (n + normal).try_normalize().unwrap_or(normal);
            let direction = tangent(-n, normal)
                .or_else(|| tangent(w, normal))
                .unwrap_or_else(|| normal.any_orthonormal_vector());
            Ok(Step {
                surface,
                normal,
                direction,
                edge: Some((edge_point, bisector)),
                corner: None,
                length: edge_point.distance(s) + surface.distance(edge_point),
            })
        }
        Cast::Back => Err(Refusal::Blocked),
        Cast::Miss => Err(Refusal::Miss),
    }
}

/// Where a node's tube centre stands before any push: `offset` off its
/// face, 1.42 times that on an arris, and `offset` off both faces in an
/// inner corner.
fn rest_centre(
    surface: DVec3,
    normal: DVec3,
    corner: Option<DVec3>,
    on_edge: bool,
    offset: f64,
) -> DVec3 {
    match corner {
        // The point `offset` off both faces' planes, which both pass within
        // 2 mm of the surface point. The walker enters no wedge whose centre
        // [`cleared`] cannot reach, so `across` is far above its floor.
        Some(left) => {
            let across = (1.0 + normal.dot(left)).max(0.3);
            surface + (normal + left) * (offset / across)
        }
        None if on_edge => surface + normal * offset * 1.42,
        None => surface + normal * offset,
    }
}

/// `centre` pushed off each face it stands too near, and whether it ended
/// clear.
///
/// A node an inner corner put on a new face stands 2 mm off the face it
/// left, and the node before the corner can be nearer the new face than its
/// own; a post or a chamfer beside a panel can come nearer still. A centre
/// `radius + STEM_GAP` from every face seen from outside keeps every vertex
/// of its ring `STEM_GAP` clear. A face is too near when a lattice ray meets
/// it within that, and the centre is then pushed along the face's normal
/// until its plane is that far.
///
/// Measuring the plane alone would be wrong. A facet's plane runs on past
/// the facet, and on a faceted column the next facet's plane is nearer the
/// centre than the facet is; pushing from it would lift the stem off a
/// convex face for nothing. A ray meets only the facet itself. A face seen
/// from behind is not pushed from either; that would drive the centre
/// further in.
///
/// A centre never moves more than `STEM_MARGIN - radius - 2 mm` from its
/// surface point. That point is `STEM_MARGIN` clear of every keep-out and a
/// keep-out is a box, so no ring vertex enters one however far it was
/// pushed. The centre is not clear when it would have to move further, when
/// sixteen pushes leave it short, or when it is behind a face: in a slot or
/// a wedge too tight for the tube, the 2 mm gap between an infill panel's
/// top and the beam over it or the groove under a chamfered sole plate.
fn cleared(host: &IvyHost, surface: DVec3, mut centre: DVec3, radius: f64) -> (DVec3, bool) {
    let need = radius + STEM_GAP;
    let reach = STEM_MARGIN - radius - 0.002;
    if host.clearance_outside(centre, need) == 0.0 {
        return (centre, false);
    }
    // Alternate pushes off two faces of a wedge close in on the point clear
    // of both, a little slower the tighter the wedge.
    for _ in 0..16 {
        let nearest = lattice()
            .into_iter()
            .filter_map(|dir| match cast(host, centre, dir, need - PUSH_SLACK) {
                Cast::Front(t, normal) => Some((-t * dir.dot(normal), normal)),
                Cast::Back | Cast::Miss => None,
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((square, normal)) = nearest else {
            return (centre, host.clearance_outside(centre, need) > 0.0);
        };
        let pushed = centre + normal * (need - square + PUSH_SLACK);
        if pushed.distance(surface) > reach {
            return (centre, false);
        }
        centre = pushed;
    }
    (centre, false)
}

/// The nearest host face seen from outside within [`ROOT_REACH`] of `root`
/// along the 26 lattice directions, or `None` when more of those rays meet
/// a face from behind than from in front. That root is inside a solid, a
/// plinth the wall it would climb runs down into, and a stem grown from it
/// would climb the wall's buried face inside the plinth.
fn snap(host: &IvyHost, root: DVec3) -> Option<(DVec3, DVec3)> {
    let mut best: Option<(f64, DVec3, DVec3)> = None;
    let (mut front, mut back) = (0_usize, 0_usize);
    for dir in lattice() {
        match cast(host, root, dir, ROOT_REACH) {
            Cast::Front(t, normal) => {
                front += 1;
                if best.is_none_or(|(near, _, _)| t < near) {
                    best = Some((t, root + dir * t, normal));
                }
            }
            Cast::Back => back += 1,
            Cast::Miss => {}
        }
    }
    if back > front {
        return None;
    }
    best.map(|(_, surface, normal)| (surface, normal))
}

/// A number in `[0, 1)` for one choice: tip, node, which choice, and seed.
#[expect(clippy::cast_possible_wrap, reason = "an index into a hash")]
fn rnd(seed: u64, tip: usize, node: usize, salt: i64) -> f64 {
    hash3(tip as i64, node as i64, salt, seed)
}

/// Grow the stems of `spec` over `host`, without meshing them.
///
/// # Errors
///
/// As [`grow_ivy`](super::grow_ivy): a field out of range, no root within
/// 1 m of the host, or no stem that took a step.
#[expect(
    clippy::too_many_lines,
    reason = "the walker's loop is read as one piece"
)]
pub fn grow_stems(spec: &IvySpec, host: &IvyHost) -> Result<IvyStems, ValidationError> {
    spec.check()?;
    let refuse = |reason: &str| ValidationError {
        path: "roots".into(),
        reason: reason.into(),
    };
    let snapped: Vec<(DVec3, DVec3)> = spec
        .roots
        .iter()
        .filter_map(|&root| snap(host, DVec3::from_array(root)))
        .collect();
    if snapped.is_empty() {
        return Err(refuse("no root lies within 1 m of the host and outside it"));
    }
    let lowest_root = snapped
        .iter()
        .map(|(surface, _)| surface.y)
        .fold(f64::INFINITY, f64::min);
    let ceiling = lowest_root + spec.max_height;

    let mut stats = GrowthStats::default();
    let mut queue = VecDeque::new();
    for &(surface, normal) in &snapped {
        if host.kept_out(surface, STEM_MARGIN) {
            continue;
        }
        stats.roots_grown += 1;
        let direction =
            tangent(DVec3::Y, normal).unwrap_or_else(|| normal.any_orthonormal_vector());
        queue.push_back(Tip {
            surface,
            normal,
            direction,
            generation: 0,
            budget: spec.reach,
            parent: None,
        });
    }

    let mut stems: Vec<IvyStem> = Vec::new();
    let mut total = 0.0;
    while let Some(tip) = queue.pop_front() {
        let id = stems.len();
        let mut s = tip.surface;
        let mut n = tip.normal;
        let mut d = tip.direction;
        let mut grown = 0.0;
        let mut sky = 1.0_f64;
        let mut nodes = vec![IvyNode {
            surface: s,
            normal: n,
            direction: d,
            along: 0.0,
            radius: 0.0,
            centre: s,
            on_edge: false,
            corner: None,
        }];
        let mut step_index = 0_usize;
        let stop = loop {
            if total + IVY_STEP > spec.max_stem_metres || grown + IVY_STEP > tip.budget {
                break Refusal::Budget;
            }
            let up = tangent(DVec3::Y, n).unwrap_or(d);
            let (t1, t2) = (d, n.cross(d));
            let angle = TAU * rnd(spec.seed, id, step_index, 1);
            let random = t1 * angle.cos() + t2 * angle.sin();
            let mut w = tangent(up * 0.55 + d * 0.35 + random * 0.25, n).unwrap_or(d);
            if step_index.is_multiple_of(4) {
                // Lean toward the brighter side, and branch by how bright it is.
                let side = n.cross(d);
                let probe =
                    |p: DVec3| f64::from(sample_dual_ao(host.bvh(), p.as_vec3(), n.as_vec3())[1]);
                let left = probe(s + side * 0.25);
                let right = probe(s - side * 0.25);
                sky = left.midpoint(right);
                if left > right + 0.05 {
                    w = turn(w, n, 15_f64.to_radians());
                } else if right > left + 0.05 {
                    w = turn(w, n, -15_f64.to_radians());
                }
            }

            let mut taken = None;
            let mut refusal = Refusal::Budget;
            let mut met_keep_out = false;
            // Turned 40 degrees either way, and then, after a keep-out refused
            // all three, across: a stem stopped under an opening slides along
            // under its keep-out until it clears the corner, where the up pull
            // alone would drive it back in at every step and stop it there.
            for angle in [0.0_f64, 40.0, -40.0, 90.0, -90.0] {
                if angle.abs() > 45.0 && !met_keep_out {
                    break;
                }
                let wt = turn(w, n, angle.to_radians());
                match step(host, s, n, wt) {
                    Ok(next) => {
                        let points = [Some(next.surface), next.edge.map(|(p, _)| p)];
                        if grown + next.length > tip.budget
                            || total + next.length > spec.max_stem_metres
                        {
                            refusal = Refusal::Budget;
                            break;
                        }
                        if points.iter().flatten().any(|p| {
                            host.kept_out(*p, STEM_MARGIN)
                                || host.kept_out(p.midpoint(s), STEM_MARGIN)
                        }) {
                            refusal = Refusal::KeepOut;
                            met_keep_out = true;
                            continue;
                        }
                        if points.iter().flatten().any(|p| p.y > ceiling) {
                            refusal = Refusal::Height;
                            continue;
                        }
                        // Room for the thickest tube, which every node
                        // may yet be once branches grow downstream of it.
                        let offset = MAX_RADIUS + STEM_GAP;
                        let at = rest_centre(next.surface, next.normal, next.corner, false, offset);
                        let edge_clear = next.edge.is_none_or(|(point, bisector)| {
                            let at = rest_centre(point, bisector, None, true, offset);
                            cleared(host, point, at, MAX_RADIUS).1
                        });
                        if !cleared(host, next.surface, at, MAX_RADIUS).1 || !edge_clear {
                            refusal = Refusal::Blocked;
                            continue;
                        }
                        taken = Some(next);
                        break;
                    }
                    Err(Refusal::Miss) => {
                        refusal = Refusal::Miss;
                        break;
                    }
                    Err(other) => refusal = other,
                }
            }
            let Some(next) = taken else {
                break refusal;
            };

            if let Some((edge_point, bisector)) = next.edge {
                let along = grown + edge_point.distance(s);
                nodes.push(IvyNode {
                    surface: edge_point,
                    normal: bisector,
                    direction: (next.surface - edge_point).try_normalize().unwrap_or(d),
                    along,
                    radius: 0.0,
                    centre: edge_point,
                    on_edge: true,
                    corner: None,
                });
            }
            grown += next.length;
            total += next.length;
            s = next.surface;
            n = next.normal;
            d = next.direction;
            step_index += 1;
            nodes.push(IvyNode {
                surface: s,
                normal: n,
                direction: d,
                along: grown,
                radius: 0.0,
                centre: s,
                on_edge: false,
                corner: next.corner,
            });

            let chance = spec.branching * IVY_STEP * (0.3 + 0.7 * sky);
            let left = tip.budget - grown;
            if tip.generation < 3
                && rnd(spec.seed, id, step_index, 2) < chance
                && 0.55 * left >= 2.0 * IVY_STEP
            {
                let sign = if rnd(spec.seed, id, step_index, 3) < 0.5 {
                    1.0
                } else {
                    -1.0
                };
                let spread = 0.6 + 0.4 * rnd(spec.seed, id, step_index, 4);
                queue.push_back(Tip {
                    surface: s,
                    normal: n,
                    direction: turn(d, n, sign * spread),
                    generation: tip.generation + 1,
                    budget: 0.55 * left,
                    parent: Some((id, nodes.len() - 1)),
                });
            }
        };
        match stop {
            Refusal::KeepOut => stats.stopped_by_keep_out += 1,
            Refusal::Height => stats.stopped_by_height += 1,
            Refusal::Blocked => stats.stopped_by_blocked += 1,
            Refusal::Miss => stats.stopped_by_miss += 1,
            Refusal::Budget => stats.stopped_by_budget += 1,
        }
        stems.push(IvyStem {
            generation: tip.generation,
            parent: tip.parent,
            nodes,
        });
    }
    stats.stem_metres = total;
    if stems.iter().all(|stem| stem.nodes.len() < 2) {
        return Err(refuse("no stem grew"));
    }
    set_radii(&mut stems);
    clear_centres(host, &mut stems);
    Ok(IvyStems {
        stems,
        lowest_root,
        stats,
    })
}

/// Give every node its radius from the stem metres downstream of it (its own
/// stem's remainder and every branch off it after it), and its tube centre.
fn set_radii(stems: &mut [IvyStem]) {
    // A branch always comes after its parent, so walking backwards finds
    // every branch's total before its parent needs it.
    let mut hung: Vec<Vec<(usize, f64)>> = vec![Vec::new(); stems.len()];
    for index in (0..stems.len()).rev() {
        let stem = &stems[index];
        let length = stem.length();
        let mut extra: Vec<f64> = vec![0.0; stem.nodes.len()];
        for &(node, metres) in &hung[index] {
            extra[node] += metres;
        }
        // Branch metres hung at node k count for every node up to k.
        let mut carried = 0.0;
        let mut downstream = vec![0.0; stem.nodes.len()];
        for k in (0..stem.nodes.len()).rev() {
            carried += extra[k];
            downstream[k] = length - stem.nodes[k].along + carried;
        }
        if let Some((parent, node)) = stem.parent {
            hung[parent].push((node, downstream[0]));
        }
        let stem = &mut stems[index];
        for (node, metres) in stem.nodes.iter_mut().zip(downstream) {
            node.radius = (0.0025 + 0.0035 * metres.max(0.0).sqrt()).min(MAX_RADIUS);
            let offset = node.radius + STEM_GAP;
            node.centre = rest_centre(node.surface, node.normal, node.corner, node.on_edge, offset);
        }
    }
}

/// Push every tube centre off each face it stands too near, as
/// [`cleared`] does. The walker took no step whose centre could not be
/// cleared at the thickest tube, so a thinner one clears too.
fn clear_centres(host: &IvyHost, stems: &mut [IvyStem]) {
    for node in stems.iter_mut().flat_map(|stem| stem.nodes.iter_mut()) {
        node.centre = cleared(host, node.surface, node.centre, node.radius).0;
    }
}
