//! Cutting a storey's room line into rooms: square cuts in the building's principal frame,
//! sized to the program's weights.
//!
//! Every cut is a line along `x` or `z`, so partitions always meet at right angles. A cut is
//! placed where the area behind it is the share its half of the program asks for, snapped to
//! 5 cm, and refused where it would leave a sliver, a short wall beside a corner, an arm
//! narrower than a room beside an inside corner, a shallow junction with an exterior wall, or a
//! partition through the street door.
//!
//! The cut that leaves the entrance on its own is tried first where that side is a room you
//! stand in, 2.4 m across and no more than 2.2 times as long as it is wide, even when that
//! takes up to twice its share; only when no such cut passes does the entrance keep to its
//! share like any other room.

use glam::DVec2;

use crate::footprint::{Footprint, clean_ring, ring_area, ring_is_simple, split_ring};

/// Grid the cuts snap to, in metres.
pub(super) const CUT_GRID: f64 = 0.05;
/// Smallest room a cut may leave, in square metres.
const MIN_SIDE_AREA: f64 = 4.0;
/// Narrowest room a cut may leave, across its bounding box, in metres.
pub(super) const MIN_SIDE_ACROSS: f64 = 1.8;
/// Narrowest any part of a room may be.
const MIN_WIDTH: f64 = 1.2;
/// A cut this close to a vertex coordinate, and not on it, would leave a stub of wall.
pub(super) const NEAR_VERTEX: f64 = 0.2;
/// Shallowest angle a cut may meet an exterior wall at, in degrees.
const MIN_EXTERIOR_ANGLE: f64 = 20.0;
/// Least distance from the street door's centre to a cut, in metres.
pub(super) const DOOR_CLEAR: f64 = 0.9;
/// Least distance along a slanted exterior wall, or from a mitred corner, to where a cut meets
/// it, so the partition pushed into the wall stays buried in it and clear of the mitre.
const SLANT_END_CLEAR: f64 = 0.6;
/// How far a cut moves to meet the facade where two of its modules meet.
const JOINT_REACH: f64 = 0.6;
/// The most a cut snapped to a joint may change its side's share of the floor, as a ratio.
const JOINT_SHARE: f64 = 1.25;
/// The most a cut moved to leave both sides wide enough may change either side's share.
const NUDGE_SHARE: f64 = 1.3;
/// A room whose bounding box is longer than this many times its width reads as a passage.
const SLENDER: f64 = 3.0;
/// Narrowest a hall is tried at first, across its bounding box: room to stand in and turn.
pub(super) const HALL_ACROSS: f64 = 2.4;
/// Most a hall's bounding box is tried at first longer than it is wide.
pub(super) const HALL_ASPECT: f64 = 2.2;
/// Narrowest the rooms beside a hall are left by the hall's first tier, so a living room keeps
/// a wall for its hearth.
const REST_ACROSS: f64 = 3.0;
/// The most floor a hall is given to make it a room, in square metres: beyond this it is a
/// waste of a house, and it keeps to its share.
const HALL_MOST: f64 = 28.0;
/// Two coordinates closer than this are one.
const SAME: f64 = 1e-7;

/// The coordinates every vertex of a storey's rooms is snapped to: the room line's own, the
/// core's sides and every cut. Splitting computes a crossing point to within a few ulps, and
/// the floorplan needs a partition along `x` to be exactly along `x`.
#[derive(Clone, Debug, Default)]
pub(super) struct Grid {
    xs: Vec<f64>,
    zs: Vec<f64>,
}

impl Grid {
    pub(super) fn of(ring: &[DVec2]) -> Self {
        let mut grid = Self::default();
        for p in ring {
            grid.add(0, p.x);
            grid.add(1, p.y);
        }
        grid
    }

    /// Add a key coordinate on `axis` (0 for `x`, 1 for `z`).
    pub(super) fn add(&mut self, axis: usize, value: f64) {
        let keys = if axis == 0 {
            &mut self.xs
        } else {
            &mut self.zs
        };
        if !keys.iter().any(|k| (k - value).abs() < SAME) {
            keys.push(value);
        }
    }

    fn snap_value(keys: &[f64], value: f64) -> f64 {
        keys.iter()
            .copied()
            .find(|k| (k - value).abs() < SAME)
            .unwrap_or(value)
    }

    pub(super) fn snap(&self, p: DVec2) -> DVec2 {
        DVec2::new(
            Self::snap_value(&self.xs, p.x),
            Self::snap_value(&self.zs, p.y),
        )
    }

    pub(super) fn snap_ring(&self, ring: &[DVec2]) -> Vec<DVec2> {
        let snapped: Vec<DVec2> = ring.iter().map(|&p| self.snap(p)).collect();
        clean_ring(&snapped, 1e-9)
    }
}

/// `[x0, z0, x1, z1]` as a counter-clockwise ring.
pub(super) fn rect_ring([x0, z0, x1, z1]: [f64; 4]) -> Vec<DVec2> {
    vec![
        DVec2::new(x0, z0),
        DVec2::new(x1, z0),
        DVec2::new(x1, z1),
        DVec2::new(x0, z1),
    ]
}

/// `[min, max]` of a ring.
pub(super) fn bounds(ring: &[DVec2]) -> [DVec2; 2] {
    ring.iter().fold([DVec2::MAX, DVec2::MIN], |[lo, hi], &p| {
        [lo.min(p), hi.max(p)]
    })
}

/// Distance from `p` to the segment `a b`.
pub(super) fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = if ab.length_squared() > 0.0 {
        ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// Whether `p` lies on the ring's boundary, within `tol`.
pub(super) fn on_boundary(ring: &[DVec2], p: DVec2, tol: f64) -> bool {
    let n = ring.len();
    (0..n).any(|i| segment_distance(p, ring[i], ring[(i + 1) % n]) <= tol)
}

/// The ring's edges as `(a, b)` pairs.
fn edges(ring: &[DVec2]) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
    let n = ring.len();
    (0..n).map(move |i| (ring[i], ring[(i + 1) % n]))
}

/// Length of boundary two rings share: where an edge of one runs back along an edge of the
/// other.
pub(super) fn shared_length(a: &[DVec2], b: &[DVec2]) -> f64 {
    let mut total = 0.0;
    for (p, q) in edges(a) {
        let length = p.distance(q);
        if length < 1e-12 {
            continue;
        }
        let d = (q - p) / length;
        for (r, s) in edges(b) {
            // Collinear and opposed.
            let e = s - r;
            if e.length() < 1e-12 || d.perp_dot(e).abs() > 1e-9 * e.length() || d.dot(e) >= 0.0 {
                continue;
            }
            if d.perp_dot(r - p).abs() > 1e-7 {
                continue;
            }
            let (t0, t1) = ((r - p).dot(d), (s - p).dot(d));
            let (lo, hi) = (t0.min(t1).max(0.0), t0.max(t1).min(length));
            if hi > lo {
                total += hi - lo;
            }
        }
    }
    total
}

/// The union of two simple rings that share a stretch of boundary, or `None` when the union is
/// not one simple ring (they share nothing, or two stretches, which leaves a hole).
pub(super) fn union(a: &[DVec2], b: &[DVec2], grid: &Grid) -> Option<Vec<DVec2>> {
    let all: Vec<DVec2> = a.iter().chain(b).copied().collect();
    // Every directed edge of both, split at any vertex of either lying on it.
    let mut directed: Vec<(DVec2, DVec2)> = Vec::new();
    for (p, q) in edges(a).chain(edges(b)) {
        let length = p.distance(q);
        let d = (q - p) / length;
        let mut ts = vec![0.0, length];
        for &v in &all {
            let t = (v - p).dot(d);
            if t > 1e-7 && t < length - 1e-7 && d.perp_dot(v - p).abs() < 1e-7 {
                ts.push(t);
            }
        }
        ts.sort_by(f64::total_cmp);
        for w in ts.windows(2) {
            if w[1] - w[0] > 1e-9 {
                directed.push((grid.snap(p + d * w[0]), grid.snap(p + d * w[1])));
            }
        }
    }
    let same = |x: DVec2, y: DVec2| x.distance(y) < 1e-6;
    let mut keep = vec![true; directed.len()];
    let mut cancelled = false;
    for i in 0..directed.len() {
        if !keep[i] {
            continue;
        }
        for j in (i + 1)..directed.len() {
            if keep[j] && same(directed[i].0, directed[j].1) && same(directed[i].1, directed[j].0) {
                keep[i] = false;
                keep[j] = false;
                cancelled = true;
                break;
            }
        }
    }
    if !cancelled {
        return None;
    }
    let left: Vec<(DVec2, DVec2)> = directed
        .into_iter()
        .zip(keep)
        .filter_map(|(e, k)| k.then_some(e))
        .collect();
    // Chain them into one loop.
    let mut used = vec![false; left.len()];
    let mut ring = vec![left[0].0];
    used[0] = true;
    let mut at = left[0].1;
    while !same(at, ring[0]) {
        let next = (0..left.len()).find(|&k| !used[k] && same(left[k].0, at))?;
        used[next] = true;
        ring.push(left[next].0);
        at = left[next].1;
    }
    if used.iter().any(|u| !u) {
        return None;
    }
    let ring = grid.snap_ring(&ring);
    (ring.len() >= 3 && ring_is_simple(&ring) && ring_area(&ring) > 0.0).then_some(ring)
}

/// Split along `x` (`axis` 0) or `z` (`axis` 1) at `c`: the pieces below `c`, then those above.
pub(super) fn split_axis(
    ring: &[DVec2],
    axis: usize,
    c: f64,
    grid: &Grid,
) -> (Vec<Vec<DVec2>>, Vec<Vec<DVec2>>) {
    let (point, normal) = if axis == 0 {
        (DVec2::new(c, 0.0), DVec2::X)
    } else {
        (DVec2::new(0.0, c), DVec2::Y)
    };
    let (behind, ahead) = split_ring(ring, point, normal);
    let finish = |pieces: Vec<Vec<DVec2>>| {
        pieces
            .into_iter()
            .map(|p| grid.snap_ring(&p))
            .filter(|p| p.len() >= 3)
            .collect::<Vec<_>>()
    };
    (finish(behind), finish(ahead))
}

/// The room line less an axis-aligned rectangle lying inside it, as pieces, or `None` when the
/// rectangle is not wholly inside. `lines_first` picks which pair of the rectangle's sides is
/// carried across the room line first: those along `x` (0) or along `z` (1).
pub(super) fn carve(
    ring: &[DVec2],
    rect: [f64; 4],
    lines_first: usize,
    grid: &Grid,
) -> Option<Vec<Vec<DVec2>>> {
    let [x0, z0, x1, z1] = rect;
    let mut outside = Vec::new();
    let mut middle = vec![ring.to_vec()];
    let cuts: [(usize, f64, bool); 4] = if lines_first == 0 {
        [(0, x0, true), (0, x1, false), (1, z0, true), (1, z1, false)]
    } else {
        [(1, z0, true), (1, z1, false), (0, x0, true), (0, x1, false)]
    };
    for (axis, c, keep_ahead) in cuts {
        let mut next = Vec::new();
        for piece in &middle {
            let (behind, ahead) = split_axis(piece, axis, c, grid);
            if keep_ahead {
                outside.extend(behind);
                next.extend(ahead);
            } else {
                outside.extend(ahead);
                next.extend(behind);
            }
        }
        middle = next;
    }
    let area = (x1 - x0) * (z1 - z0);
    (middle.len() == 1 && (ring_area(&middle[0]) - area).abs() < 1e-6 * area.max(1.0))
        .then_some(outside)
}

/// Whether an axis-aligned rectangle lies wholly inside the ring.
pub(super) fn rect_inside(ring: &[DVec2], rect: [f64; 4], grid: &Grid) -> bool {
    carve(ring, rect, 0, grid).is_some()
}

/// What a cut must stay clear of.
pub(super) struct Context<'a> {
    /// The storey's room line, whose edges are the exterior walls.
    pub(super) line: &'a [DVec2],
    /// The street door's centre and its span's half width, on the ground storey.
    pub(super) door: Option<DVec2>,
    /// Coordinates to snap to.
    pub(super) grid: Grid,
    /// Where the facade puts this storey's windows, on the room line. A cut keeps clear of
    /// them, so a partition never lands in a bay and the facade keeps its rhythm.
    pub(super) windows: Vec<DVec2>,
    /// Least distance from a window's centre to a cut: half its width, its collar, the wall
    /// kept beside it and half a partition.
    pub(super) window_clear: f64,
    /// Where two of the facade's modules meet on this storey's room line. A cut that would
    /// meet the wall near one moves onto it, so a partition lands between two bays and not
    /// in one.
    pub(super) joints: Vec<DVec2>,
    /// Every corner of the storey's room line and of its rooms so far. Where one lies on a
    /// piece's boundary, a wall of that piece changes there, even when the piece itself has no
    /// corner at it.
    pub(super) junctions: Vec<DVec2>,
}

/// Whether a corner of the room line is mitred: neither square nor straight on.
fn mitred(line: &[DVec2], k: usize) -> bool {
    let n = line.len();
    let d0 = (line[k] - line[(k + n - 1) % n]).normalize();
    let d1 = (line[(k + 1) % n] - line[k]).normalize();
    d0.dot(d1).abs() > 1e-9 && d0.perp_dot(d1).abs() > 1e-9
}

/// Whether a partition along `axis` (0 runs along `z`, at constant `x`) ending at `p` on the
/// room line meets its wall well: at 20 to 160 degrees, and, on a slanted wall or beside a
/// mitred corner, far enough from the wall's ends that the junction stays clear of the mitre.
/// On a slanted wall it also keeps that far from every other junction in `junctions`, because
/// the partition is pushed into the wall past its own half thickness and would reach into the
/// room beyond a neighbour's partition.
pub(super) fn meets_exterior_well(
    line: &[DVec2],
    p: DVec2,
    axis: usize,
    junctions: &[DVec2],
) -> bool {
    let cut = if axis == 0 { DVec2::Y } else { DVec2::X };
    let n = line.len();
    for k in 0..n {
        let (a, b) = (line[k], line[(k + 1) % n]);
        if segment_distance(p, a, b) > 1e-6 {
            continue;
        }
        let d = (b - a).normalize();
        let angle = d.perp_dot(cut).atan2(d.dot(cut)).abs().to_degrees();
        if angle < 1e-6 || (180.0 - angle) < 1e-6 {
            // The cut runs along the wall, or carries a wall straight on.
            continue;
        }
        if !(MIN_EXTERIOR_ANGLE..=180.0 - MIN_EXTERIOR_ANGLE).contains(&angle) {
            return false;
        }
        let square = (angle - 90.0).abs() < 1e-6;
        if p.distance(a) < 1e-6 || p.distance(b) < 1e-6 {
            continue;
        }
        let near = |end: DVec2, corner: usize| {
            p.distance(end) < SLANT_END_CLEAR && (!square || mitred(line, corner))
        };
        if near(a, k) || near(b, (k + 1) % n) {
            return false;
        }
        let crowded = junctions.iter().any(|j| {
            segment_distance(*j, a, b) < 1e-6
                && j.distance(a) > 1e-6
                && j.distance(b) > 1e-6
                && j.distance(p) < SLANT_END_CLEAR
        });
        if !square && crowded {
            return false;
        }
    }
    true
}

/// Whether a ring is big enough for a room: 4 m² and 1.8 m across its bounds, and no part of
/// it narrower than 1.2 m, so a door into it always opens onto floor. The last is an inward
/// offset that must not lose an edge: a strip narrower than twice the offset reverses.
pub(super) fn roomy(ring: &[DVec2]) -> bool {
    let [l, h] = bounds(ring);
    let across = h - l;
    ring_area(ring) >= MIN_SIDE_AREA
        && across.x.min(across.y) >= MIN_SIDE_ACROSS
        && Footprint::new(ring.iter().map(DVec2::to_array))
            .and_then(|f| f.offset(MIN_WIDTH * 0.5))
            .is_ok()
}

/// One room a piece was cut into: its ring and the requests it holds.
#[derive(Clone, Debug)]
pub(super) struct Cut {
    pub(super) ring: Vec<DVec2>,
    pub(super) requests: Vec<usize>,
}

/// A candidate cut: axis, position, and whether the first half of the requests goes behind it.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    axis: usize,
    c: f64,
    first_behind: bool,
}

/// Area of the ring below `c` on `axis`.
fn area_behind(ring: &[DVec2], axis: usize, c: f64, grid: &Grid) -> f64 {
    split_axis(ring, axis, c, grid)
        .0
        .iter()
        .map(|p| ring_area(p))
        .sum()
}

/// The cut position on `axis` where the area below it is `share`, by bisection.
fn position_for(ring: &[DVec2], axis: usize, share: f64, grid: &Grid) -> f64 {
    let [lo, hi] = bounds(ring);
    let (mut a, mut b) = (lo[axis], hi[axis]);
    for _ in 0..48 {
        let m = a.midpoint(b);
        if area_behind(ring, axis, m, grid) < share {
            a = m;
        } else {
            b = m;
        }
    }
    a.midpoint(b)
}

/// Snap to the cut grid.
pub(super) fn snapped(c: f64) -> f64 {
    (c / CUT_GRID).round() * CUT_GRID
}

/// Cut `ring` for `requests` (indices into `weights`, the entrance first when it is here),
/// recursively, until each room holds one request or no cut is acceptable.
pub(super) fn bisect(
    ring: &[DVec2],
    requests: &[usize],
    weights: &[f64],
    ctx: &mut Context<'_>,
) -> Vec<Cut> {
    if requests.len() <= 1 {
        return vec![Cut {
            ring: ring.to_vec(),
            requests: requests.to_vec(),
        }];
    }
    // The two contiguous halves with the most even weights.
    let total_weight: f64 = requests.iter().map(|&r| weights[r]).sum();
    let mut split = 1;
    let mut best = f64::INFINITY;
    let mut running = 0.0;
    for m in 1..requests.len() {
        running += weights[requests[m - 1]];
        let imbalance = (2.0 * running - total_weight).abs();
        if imbalance < best - 1e-12 {
            best = imbalance;
            split = m;
        }
    }
    let (first, second) = requests.split_at(split);
    let first_weight: f64 = first.iter().map(|&r| weights[r]).sum();
    let area = ring_area(ring);
    let first_share = area * first_weight / total_weight;
    let door = ctx.door.filter(|&d| on_boundary(ring, d, 1e-6));

    let [lo, hi] = bounds(ring);
    let size = hi - lo;
    let primary = usize::from(size.y > size.x);
    let mut candidates = Vec::new();
    for axis in [primary, 1 - primary] {
        for first_behind in [true, false] {
            let share = if first_behind {
                first_share
            } else {
                area - first_share
            };
            candidates.push(Candidate {
                axis,
                c: snapped(position_for(ring, axis, share, &ctx.grid)),
                first_behind,
            });
        }
    }
    // A cut near where two facade modules meet moves onto the joint, tried before it.
    let mut snapped_first = Vec::with_capacity(candidates.len() * 2);
    for candidate in candidates {
        if let Some(c) = joint_near(ring, candidate.axis, candidate.c, ctx) {
            let wanted = if candidate.first_behind {
                first_share
            } else {
                area - first_share
            };
            let behind = area_behind(ring, candidate.axis, c, &ctx.grid);
            let got = if candidate.first_behind {
                behind
            } else {
                area - behind
            };
            if (got / wanted).ln().abs() <= JOINT_SHARE.ln() {
                snapped_first.push(Candidate { c, ..candidate });
            }
        }
        snapped_first.push(candidate);
    }
    let mut candidates = snapped_first;
    // Then through each vertex coordinate, nearest the wanted share first.
    let mut through = Vec::new();
    for axis in [primary, 1 - primary] {
        let mut coords: Vec<f64> = ring.iter().map(|p| p[axis]).collect();
        coords.sort_by(f64::total_cmp);
        coords.dedup_by(|a, b| (*a - *b).abs() < SAME);
        for &c in &coords {
            if c <= lo[axis] + 1e-6 || c >= hi[axis] - 1e-6 {
                continue;
            }
            let behind = area_behind(ring, axis, c, &ctx.grid);
            for first_behind in [true, false] {
                let got = if first_behind { behind } else { area - behind };
                let ratio = got / first_share;
                // Only a through-vertex cut that still roughly honours the weights.
                if (0.65..=1.5).contains(&ratio) {
                    through.push((
                        (ratio.ln()).abs(),
                        Candidate {
                            axis,
                            c,
                            first_behind,
                        },
                    ));
                }
            }
        }
    }
    through.sort_by(|a, b| a.0.total_cmp(&b.0));
    let base: Vec<Candidate> = candidates.iter().take(8).copied().collect();
    candidates.extend(through.into_iter().map(|(_, c)| c));
    // Last, each cut moved as little as lets both sides be 1.8 m across and keeps it off the
    // street door, while the halves stay near their shares.
    let mut nudged = Vec::new();
    for candidate in base {
        let axis = candidate.axis;
        let least =
            (((lo[axis] + MIN_SIDE_ACROSS + 0.05) / CUT_GRID).ceil() * CUT_GRID).min(hi[axis]);
        let most = ((hi[axis] - MIN_SIDE_ACROSS - 0.05) / CUT_GRID).floor() * CUT_GRID;
        let mut tries = Vec::new();
        if least <= most {
            tries.push(candidate.c.clamp(least, most));
        }
        if let Some(d) = door {
            for side in [-1.0, 1.0] {
                tries.push(((d[axis] + side * (DOOR_CLEAR + 0.05)) / CUT_GRID).round() * CUT_GRID);
            }
        }
        for c in tries {
            if (c - candidate.c).abs() < 1e-9 || c <= lo[axis] || c >= hi[axis] {
                continue;
            }
            let behind = area_behind(ring, axis, c, &ctx.grid);
            let (first_got, second_got) = if candidate.first_behind {
                (behind, area - behind)
            } else {
                (area - behind, behind)
            };
            let near = |got: f64, wanted: f64| (got / wanted).ln().abs() <= NUDGE_SHARE.ln();
            if near(first_got, first_share) && near(second_got, area - first_share) {
                nudged.push(((c - candidate.c).abs(), Candidate { c, ..candidate }));
            }
        }
    }
    nudged.sort_by(|a, b| a.0.total_cmp(&b.0));
    candidates.extend(nudged.into_iter().map(|(_, c)| c));
    // For a hall on its own, the cuts that make it just a room: as deep as it is across, or
    // as its length asks, and clear of the street door, while it takes no more than twice its
    // share and no more than `HALL_MOST`. These are tried only in the hall's own tiers.
    let mut hall_cuts = Vec::new();
    if let Some(d) = door.filter(|_| first.len() == 1) {
        for axis in [primary, 1 - primary] {
            let other = size[1 - axis];
            let least = HALL_ACROSS.max(other / HALL_ASPECT);
            for first_behind in [true, false] {
                // The nearest grid line past both the hall's least depth and the door's clear.
                let edge = if first_behind {
                    (lo[axis] + least).max(d[axis] + DOOR_CLEAR)
                } else {
                    (hi[axis] - least).min(d[axis] - DOOR_CLEAR)
                };
                for more in [0.0, 0.3] {
                    let c = if first_behind {
                        ((edge + more) / CUT_GRID - 1e-9).ceil() * CUT_GRID
                    } else {
                        ((edge - more) / CUT_GRID + 1e-9).floor() * CUT_GRID
                    };
                    let behind = area_behind(ring, axis, c, &ctx.grid);
                    let got = if first_behind { behind } else { area - behind };
                    if got <= (2.0 * first_share).min(HALL_MOST) {
                        hall_cuts.push(Candidate {
                            axis,
                            c,
                            first_behind,
                        });
                    }
                }
            }
        }
    }

    // Cuts clear of the facade's windows first; a cut through a bay only when none is. Within
    // each, a cut that leaves neither side slender comes first.
    let aspect = |side: &[DVec2]| {
        let [l, h] = bounds(side);
        let size = h - l;
        size.x.max(size.y) / size.x.min(size.y).max(1e-9)
    };
    let slender = SLENDER.max(aspect(ring));
    // A side left holding the entrance alone is the hall. The entrance is the first request
    // where the street door is, and the door keeps to the first half's side.
    let hall_alone = door.is_some() && first.len() == 1;
    let hall_tiers: &[(bool, bool, bool)] = if hall_alone {
        &[(true, true, true), (true, true, false)]
    } else {
        &[]
    };
    let tries = hall_tiers
        .iter()
        .copied()
        .chain([
            (false, true, true),
            (false, true, false),
            (false, false, true),
            (false, false, false),
        ])
        .flat_map(|(hall, clear, shapely)| {
            let extra = if hall { &hall_cuts[..] } else { &[] };
            candidates
                .iter()
                .chain(extra)
                .map(move |c| (hall, clear, shapely, *c))
        });
    for (hall, clear_of_windows, shapely, candidate) in tries {
        let Some((behind, ahead)) = try_cut(ring, candidate, door, clear_of_windows, ctx) else {
            continue;
        };
        if shapely && (aspect(&behind) > slender || aspect(&ahead) > slender) {
            continue;
        }
        if hall {
            let side = if candidate.first_behind {
                &behind
            } else {
                &ahead
            };
            let rest = if candidate.first_behind {
                &ahead
            } else {
                &behind
            };
            let extent = |ring: &[DVec2]| {
                let [l, h] = bounds(ring);
                h - l
            };
            if extent(side).min_element() < HALL_ACROSS - 1e-9
                || aspect(side) > HALL_ASPECT + 1e-9
                || extent(rest)[candidate.axis] < REST_ACROSS - 1e-9
            {
                continue;
            }
        }
        {
            let (back_requests, front_requests) = if candidate.first_behind {
                (first, second)
            } else {
                (second, first)
            };
            ctx.grid.add(candidate.axis, candidate.c);
            let behind = ctx.grid.snap_ring(&behind);
            let ahead = ctx.grid.snap_ring(&ahead);
            ctx.junctions.extend(behind.iter().chain(&ahead).copied());
            let mut rooms = bisect(&behind, back_requests, weights, ctx);
            rooms.extend(bisect(&ahead, front_requests, weights, ctx));
            return rooms;
        }
    }
    vec![Cut {
        ring: ring.to_vec(),
        requests: requests.to_vec(),
    }]
}

/// The coordinate of the facade joint nearest a cut along `axis` at `c`, within
/// [`JOINT_REACH`], on a wall of the room line the cut can meet: one on the piece's boundary
/// that does not run along the cut.
fn joint_near(ring: &[DVec2], axis: usize, c: f64, ctx: &Context<'_>) -> Option<f64> {
    let n = ctx.line.len();
    ctx.joints
        .iter()
        .filter(|j| on_boundary(ring, **j, 1e-6))
        .filter(|j| {
            (0..n).any(|k| {
                let (a, b) = (ctx.line[k], ctx.line[(k + 1) % n]);
                segment_distance(**j, a, b) < 1e-6 && (b - a).normalize()[axis].abs() > 0.1
            })
        })
        .map(|j| j[axis])
        .filter(|v| (v - c).abs() < JOINT_REACH && (v - c).abs() > 1e-9)
        .min_by(|a, b| (a - c).abs().total_cmp(&(b - c).abs()).then(a.total_cmp(b)))
}

/// The two sides of an acceptable cut, or `None`.
fn try_cut(
    ring: &[DVec2],
    Candidate {
        axis,
        c,
        first_behind,
    }: Candidate,
    door: Option<DVec2>,
    clear_of_windows: bool,
    ctx: &Context<'_>,
) -> Option<(Vec<DVec2>, Vec<DVec2>)> {
    let [lo, hi] = bounds(ring);
    if c <= lo[axis] + 1e-6 || c >= hi[axis] - 1e-6 {
        return None;
    }
    // Not within a stub's length of a corner's coordinate, unless on it: the piece's own
    // corners, and those of its neighbours and the room line on its boundary.
    let on_it = ctx
        .junctions
        .iter()
        .filter(|j| on_boundary(ring, **j, 1e-6));
    if ring.iter().chain(on_it).any(|p| {
        let gap = (p[axis] - c).abs();
        gap > 1e-9 && gap < NEAR_VERTEX
    }) {
        return None;
    }
    // Not through or beside the street door, and the door on its half's side.
    if let Some(d) = door {
        if (d[axis] - c).abs() < DOOR_CLEAR {
            return None;
        }
        if (d[axis] < c) != first_behind {
            return None;
        }
    }
    // Not through a window the facade asked for, when asked.
    if clear_of_windows
        && ctx
            .windows
            .iter()
            .any(|w| on_boundary(ring, *w, 1e-6) && (w[axis] - c).abs() < ctx.window_clear)
    {
        return None;
    }
    // Not so near an inside corner of the piece that the room beside it is an arm too narrow
    // to furnish.
    let n = ring.len();
    if (0..n).any(|k| {
        let (prev, p, next) = (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
        let inside_corner = (p - prev).perp_dot(next - p) < -1e-9;
        let gap = (p[axis] - c).abs();
        inside_corner && gap > 1e-9 && gap < MIN_SIDE_ACROSS
    }) {
        return None;
    }
    let mut grid = ctx.grid.clone();
    grid.add(axis, c);
    let (behind, ahead) = split_axis(ring, axis, c, &grid);
    let ([behind], [ahead]) = (behind.as_slice(), ahead.as_slice()) else {
        return None;
    };
    for side in [behind, ahead] {
        if !roomy(side) {
            return None;
        }
    }
    // Where the cut ends on the room line, it meets the wall well.
    for &p in behind.iter().filter(|p| (p[axis] - c).abs() < 1e-9) {
        if !meets_exterior_well(ctx.line, p, axis, &ctx.junctions) {
            return None;
        }
    }
    Some((behind.clone(), ahead.clone()))
}
