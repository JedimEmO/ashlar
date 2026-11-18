//! Wall geometry for polygon plans: how walls meet at corners and junctions,
//! where a room's wall faces are, and the convex pieces of a floor.
//!
//! A right-angled exterior corner is closed as it always was, by extending
//! the outgoing wall by its thickness. Any other exterior corner is mitred:
//! each wall's outer line ends where it meets its neighbour's, so the two
//! end faces share one plane and union away. Partitions stay boxes; one that
//! meets an exterior wall at an angle is pushed into it far enough that both
//! corners of its end are buried, and two that turn a corner together are
//! both carried across it by half their thickness.

use glam::DVec2;

use super::{RoomSpec, WallSeg};
use crate::footprint::{clean_ring, line_intersection, ring_contains};
use crate::retriangulate::earcut_polygon_2d;
use crate::{Geometry, ValidationError};

/// Tolerance on an angle, in radians, for a right angle or straight on.
const ANGLE_TOL: f64 = 1e-6;

/// Two points closer than this are one vertex of a plan.
const SAME_POINT: f64 = 1e-4;

/// Sharpest and most reflex exterior corner a plan may turn, in degrees.
const EXTERIOR_CORNER: [f64; 2] = [60.0, 300.0];

/// Range of angles, in degrees, at which a partition may meet an exterior wall.
const PARTITION_MEETS_EXTERIOR: [f64; 2] = [20.0, 160.0];

/// Extra depth a slanted partition is pushed into an exterior wall past the
/// depth that just buries its corners.
const BURY: f64 = 0.01;

pub(super) fn direction(wall: &WallSeg) -> DVec2 {
    (wall.b - wall.a) / wall.length
}

/// Unit normal to the left of `d`: into the room for a run with the room on its left.
fn left(d: DVec2) -> DVec2 {
    DVec2::new(-d.y, d.x)
}

/// The angle between two unit vectors, in `[0, π]`.
fn angle_between(a: DVec2, b: DVec2) -> f64 {
    a.perp_dot(b).atan2(a.dot(b)).abs()
}

/// Where a wall's plan starts and ends along it, `[on the room line, on the
/// far face]`, in its own frame: `x` along `a -> b` from `a`.
#[derive(Clone, Copy, Debug)]
pub(super) struct WallEnds {
    pub(super) start: [f64; 2],
    pub(super) end: [f64; 2],
}

impl WallEnds {
    pub(super) fn of(wall: &WallSeg) -> Self {
        Self {
            start: wall
                .mitre_start
                .map_or([-wall.extend_start; 2], |outer| [0.0, outer]),
            end: wall
                .mitre_end
                .map_or([wall.length + wall.extend_end; 2], |outer| {
                    [wall.length, outer]
                }),
        }
    }
}

/// Whether a piece from `from` to `to` has both ends square, so it is a box.
#[allow(
    clippy::float_cmp,
    reason = "a square end is one number copied to both faces, never two computed ones"
)]
pub(super) fn square(from: [f64; 2], to: [f64; 2]) -> bool {
    from[0] == from[1] && to[0] == to[1]
}

/// The stretch of a wall an opening's collar must stay inside: the wall's
/// length, less any part of it a mitre cuts short on the far face.
pub(super) fn opening_range(wall: &WallSeg) -> [f64; 2] {
    [
        wall.mitre_start.map_or(0.0, |outer| outer.max(0.0)),
        wall.mitre_end
            .map_or(wall.length, |outer| outer.min(wall.length)),
    ]
}

/// A wall piece's plan in the wall's frame, counter-clockwise in `(x, z)`,
/// from `from` to `to` (each `[on z_room, on z_far]`), or `None` when it has
/// no area. `z_far < z_room`.
pub(super) fn piece_plan(
    from: [f64; 2],
    to: [f64; 2],
    z_room: f64,
    z_far: f64,
) -> Option<Vec<[f64; 2]>> {
    let ring = clean_ring(
        &[
            DVec2::new(from[1], z_far),
            DVec2::new(to[1], z_far),
            DVec2::new(to[0], z_room),
            DVec2::new(from[0], z_room),
        ],
        1e-9,
    );
    (ring.len() >= 3).then(|| ring.iter().map(DVec2::to_array).collect())
}

/// A convex plan `[x, z]` stood from `ya` to `yb`, as the hull of its corners.
pub(super) fn prism(plan: &[[f64; 2]], ya: f64, yb: f64) -> Geometry {
    Geometry::hull(
        [ya, yb]
            .into_iter()
            .flat_map(|y| plan.iter().map(move |&[x, z]| [x, y, z])),
    )
}

/// The plan of a whole exterior wall in the building frame.
fn exterior_plan(wall: &WallSeg, thickness: f64) -> Vec<DVec2> {
    let ends = WallEnds::of(wall);
    let d = direction(wall);
    let n = left(d);
    piece_plan(ends.start, ends.end, 0.0, -thickness)
        .unwrap_or_default()
        .into_iter()
        .map(|[x, z]| wall.a + d * x + n * z)
        .collect()
}

/// Close every corner and junction of one storey's walls, refusing the
/// angles they cannot close.
///
/// Exterior corners come first, because a partition ending on an exterior
/// wall is checked against the wall's finished plan.
pub(super) fn shape_walls(
    walls: &mut [WallSeg],
    rooms: &[RoomSpec],
    exterior: f64,
    partition: f64,
    path: &str,
) -> Result<(), ValidationError> {
    let room_path = |wall: &WallSeg| format!("{path}.rooms[{}]", rooms[wall.room_front].id);
    let point = |p: DVec2| format!("[{:.3}, {:.3}]", p.x, p.y);

    let snapshot = walls.to_vec();
    for (i, wall) in snapshot.iter().enumerate() {
        if wall.room_back.is_some() {
            continue;
        }
        let Some(p) = snapshot
            .iter()
            .position(|w| w.room_back.is_none() && w.b.distance(wall.a) < SAME_POINT)
        else {
            continue;
        };
        let prev = &snapshot[p];
        let (d0, d1) = (direction(prev), direction(wall));
        // Rooms wind counter-clockwise, so a left turn is a convex corner.
        let interior = std::f64::consts::PI - d0.perp_dot(d1).atan2(d0.dot(d1));
        if (interior - std::f64::consts::PI).abs() < ANGLE_TOL {
            continue;
        }
        let degrees = interior.to_degrees();
        if !(EXTERIOR_CORNER[0] - 1e-9..=EXTERIOR_CORNER[1] + 1e-9).contains(&degrees) {
            return Err(ValidationError {
                path: room_path(wall),
                reason: format!(
                    "exterior corner of {degrees:.1} degrees at {}; exterior walls meet at \
                     {} to {} degrees",
                    point(wall.a),
                    EXTERIOR_CORNER[0],
                    EXTERIOR_CORNER[1]
                ),
            });
        }
        if d0.dot(d1).abs() < 1e-9 {
            // A right angle keeps the pinwheel: the outgoing wall covers the
            // square at a convex corner, and at a reflex one the two overlap.
            if d0.perp_dot(d1) > 0.0 {
                walls[i].extend_start = exterior;
            }
            continue;
        }
        let outer = |w: &WallSeg, d: DVec2| w.a - left(d) * exterior;
        let mitre = line_intersection(outer(prev, d0), d0, outer(wall, d1), d1)
            .expect("walls that turn are not parallel");
        walls[i].mitre_start = Some((mitre - wall.a).dot(d1));
        walls[p].mitre_end = Some((mitre - prev.a).dot(d0));
    }
    for wall in walls.iter() {
        let ends = WallEnds::of(wall);
        if ends.end[1] - ends.start[1] < 1e-3 || ends.end[0] - ends.start[0] < 1e-3 {
            return Err(ValidationError {
                path: room_path(wall),
                reason: format!(
                    "the wall from {} to {} is too short for the corners at its ends",
                    point(wall.a),
                    point(wall.b)
                ),
            });
        }
    }

    let exterior_plans: Vec<Option<Vec<DVec2>>> = walls
        .iter()
        .map(|w| w.room_back.is_none().then(|| exterior_plan(w, exterior)))
        .collect();
    let half = partition * 0.5;
    for i in 0..walls.len() {
        if walls[i].room_back.is_none() {
            continue;
        }
        let wall = walls[i].clone();
        let along = direction(&wall);
        for at_start in [true, false] {
            let (v, ray) = if at_start {
                (wall.a, along)
            } else {
                (wall.b, -along)
            };
            let mut partitions = Vec::new();
            let mut exteriors = Vec::new();
            for (j, other) in walls.iter().enumerate() {
                if j == i {
                    continue;
                }
                let other_ray = if other.a.distance(v) < SAME_POINT {
                    direction(other)
                } else if other.b.distance(v) < SAME_POINT {
                    -direction(other)
                } else {
                    continue;
                };
                if other.room_back.is_some() {
                    partitions.push(other_ray);
                } else {
                    exteriors.push((j, other_ray));
                }
            }

            for other in &partitions {
                let angle = angle_between(ray, *other);
                let quarter = angle / std::f64::consts::FRAC_PI_2;
                if (quarter - quarter.round()).abs() * std::f64::consts::FRAC_PI_2 > ANGLE_TOL {
                    return Err(ValidationError {
                        path: room_path(&wall),
                        reason: format!(
                            "partitions meet at right angles; two meet at {:.1} degrees at {}",
                            angle.to_degrees(),
                            point(v)
                        ),
                    });
                }
            }

            let mut extension: f64 = 0.0;
            for &(_, other) in &exteriors {
                let angle = angle_between(ray, other);
                if (angle - std::f64::consts::PI).abs() < ANGLE_TOL {
                    // The exterior wall carries straight on from the partition.
                    continue;
                }
                let degrees = angle.to_degrees();
                if !(PARTITION_MEETS_EXTERIOR[0]..=PARTITION_MEETS_EXTERIOR[1]).contains(&degrees) {
                    return Err(ValidationError {
                        path: room_path(&wall),
                        reason: format!(
                            "a partition meets an exterior wall at {:.1} degrees at {}; \
                             partitions meet exterior walls at {} to {} degrees",
                            degrees.min(180.0 - degrees),
                            point(v),
                            PARTITION_MEETS_EXTERIOR[0],
                            PARTITION_MEETS_EXTERIOR[1]
                        ),
                    });
                }
                if (angle - std::f64::consts::FRAC_PI_2).abs() > ANGLE_TOL {
                    extension = extension.max(half * (angle.cos() / angle.sin()).abs() + BURY);
                }
            }
            if extension > 0.0 {
                // Both corners of the pushed end must be buried in an exterior wall.
                let across = left(ray) * half;
                let tip = v - ray * extension;
                for corner in [tip + across, tip - across] {
                    let buried = exteriors.iter().any(|&(j, _)| {
                        exterior_plans[j]
                            .as_deref()
                            .is_some_and(|plan| ring_contains(plan, corner))
                    });
                    if !buried {
                        return Err(ValidationError {
                            path: room_path(&wall),
                            reason: format!(
                                "the partition ending at {} meets the exterior wall too close \
                                 to its end to be buried in it",
                                point(v)
                            ),
                        });
                    }
                }
            } else if exteriors.is_empty() {
                let straight = partitions.iter().any(|o| o.dot(ray) < -1.0 + 1e-9);
                let square: Vec<DVec2> = partitions
                    .iter()
                    .copied()
                    .filter(|o| o.dot(ray).abs() < 1e-9)
                    .collect();
                let through = square
                    .iter()
                    .any(|a| square.iter().any(|b| a.dot(*b) < -1.0 + 1e-9));
                if !straight && !through && !square.is_empty() {
                    // Two partitions turning a corner together leave a square
                    // open on its outside; each covers half of it.
                    extension = half;
                }
            }
            if at_start {
                walls[i].extend_start = extension;
            } else {
                walls[i].extend_end = extension;
            }
        }
    }
    Ok(())
}

/// One edge of a room's wall faces: along a wall at `offset` in from the room
/// line, or a step square across where a side changes from one wall to
/// another (`offset` `None`).
#[derive(Clone, Copy, Debug)]
pub(super) struct FaceEdge {
    pub(super) a: DVec2,
    pub(super) b: DVec2,
    pub(super) offset: Option<f64>,
}

/// The faces of the walls round room `r_idx`, counter-clockwise from the
/// corner at its first polygon vertex: the room line itself where the wall
/// is exterior, and half a partition in from it where it is shared. Where one
/// side changes from one to the other the ring steps across.
pub(super) fn face_edges(
    r_idx: usize,
    room: &RoomSpec,
    walls: &[WallSeg],
    half: f64,
) -> Vec<FaceEdge> {
    // This room's sides as directed runs (room on the left) with their offset.
    let mut runs: Vec<(DVec2, DVec2, f64)> = walls
        .iter()
        .filter_map(|w| {
            if w.room_front == r_idx {
                Some((w.a, w.b, if w.room_back.is_some() { half } else { 0.0 }))
            } else if w.room_back == Some(r_idx) {
                Some((w.b, w.a, half))
            } else {
                None
            }
        })
        .collect();
    // Chain the runs head to tail, starting at the first polygon vertex.
    let start = DVec2::from_array(room.polygon[0]);
    let mut ordered = Vec::with_capacity(runs.len());
    let mut at = start;
    while let Some(i) = runs.iter().position(|r| r.0.distance(at) < SAME_POINT) {
        let run = runs.swap_remove(i);
        at = run.1;
        ordered.push(run);
    }
    // The runs are sub-edges of the room's own sides, so they always chain.
    debug_assert!(runs.is_empty(), "room {} sides do not chain", room.id);
    let inward = |a: DVec2, b: DVec2| left((b - a).normalize());
    // Each vertex with the offset of the edge that leaves it.
    let mut ring: Vec<(DVec2, Option<f64>)> = Vec::with_capacity(ordered.len() + 2);
    for i in 0..ordered.len() {
        let (pa, pb, po) = ordered[(i + ordered.len() - 1) % ordered.len()];
        let (na, nb, no) = ordered[i];
        let (n_prev, n_next) = (inward(pa, pb), inward(na, nb));
        if n_prev.perp_dot(n_next).abs() < 1e-9 {
            // Straight on: a step if the offset changes, nothing otherwise.
            if (po - no).abs() > 1e-9 {
                ring.push((na + n_prev * po, None));
                ring.push((na + n_next * no, Some(no)));
            }
        } else {
            // A corner: where the two offset faces meet.
            let det = n_prev.perp_dot(n_next);
            let offset = DVec2::new(
                (po * n_next.y - no * n_prev.y) / det,
                (no * n_prev.x - po * n_next.x) / det,
            );
            ring.push((na + offset, Some(no)));
        }
    }
    (0..ring.len())
        .map(|k| FaceEdge {
            a: ring[k].0,
            b: ring[(k + 1) % ring.len()].0,
            offset: ring[k].1,
        })
        .collect()
}

/// Interior angle of a counter-clockwise ring at vertex `k`, in `(0, 2π)`.
pub(super) fn interior_angle(ring: &[DVec2], k: usize) -> f64 {
    let n = ring.len();
    let d0 = (ring[k] - ring[(k + n - 1) % n]).normalize();
    let d1 = (ring[(k + 1) % n] - ring[k]).normalize();
    std::f64::consts::PI - d0.perp_dot(d1).atan2(d0.dot(d1))
}

/// Whether a counter-clockwise ring turns left, or runs straight, at every vertex.
pub(super) fn is_convex(ring: &[DVec2]) -> bool {
    let n = ring.len();
    (0..n).all(|k| {
        let (a, b, c) = (ring[k], ring[(k + 1) % n], ring[(k + 2) % n]);
        (b - a).perp_dot(c - b) >= -1e-12
    })
}

/// A simple counter-clockwise ring cut into convex pieces: its ear-clipped
/// triangles, merged across their diagonals wherever the merge stays convex
/// (Hertel and Mehlhorn). Each piece is cleaned of collinear vertices.
pub(super) fn convex_pieces(ring: &[DVec2]) -> Vec<Vec<DVec2>> {
    let Some((points, triangles)) = earcut_polygon_2d(ring, &[]) else {
        return Vec::new();
    };
    let mut pieces: Vec<Vec<usize>> = triangles.iter().map(|t| t.to_vec()).collect();
    let convex = |piece: &[usize]| is_convex(&piece.iter().map(|&k| points[k]).collect::<Vec<_>>());
    'merge: loop {
        for i in 0..pieces.len() {
            for j in i + 1..pieces.len() {
                if let Some(merged) = merge_across(&pieces[i], &pieces[j])
                    && convex(&merged)
                {
                    pieces[i] = merged;
                    pieces.remove(j);
                    continue 'merge;
                }
            }
        }
        break;
    }
    pieces
        .into_iter()
        .map(|piece| clean_ring(&piece.iter().map(|&k| points[k]).collect::<Vec<_>>(), 1e-9))
        .filter(|piece| piece.len() >= 3)
        .collect()
}

/// Two counter-clockwise pieces joined across the edge they share, or `None`.
fn merge_across(a: &[usize], b: &[usize]) -> Option<Vec<usize>> {
    for i in 0..a.len() {
        let (u, v) = (a[i], a[(i + 1) % a.len()]);
        for j in 0..b.len() {
            if b[j] == v && b[(j + 1) % b.len()] == u {
                // Round `a` from `v` to `u`, then round `b` from past `u` to before `v`.
                let mut out: Vec<usize> = (0..a.len()).map(|k| a[(i + 1 + k) % a.len()]).collect();
                out.extend((2..b.len()).map(|k| b[(j + k) % b.len()]));
                return Some(out);
            }
        }
    }
    None
}
