//! Furnishing a generated building by rule: its rooms as furnishing sees them, a placer that
//! fills them from a [`Catalogue`], and the building with what it placed.
//!
//! A room keeps clear what a person needs: the floor in front of each door, the square its
//! leaf swings through, and a band between every two of its doors. What is left takes the
//! catalogue's items, required ones first and largest first, then the rest drawn by weight
//! until three draws fail. A piece goes against a wall, in a square corner, in the middle of
//! the room, on top of another piece, or hangs from the ceiling.

use std::collections::BTreeMap;

use glam::{DQuat, DVec2};

use super::fit::{Rect, band, counter_clockwise, inside, segment_distance, shrunk};
use super::lots::SplitMix64;
use super::{GeneratedBuilding, PARTITION};
use crate::footprint::ring_area;
use crate::furnish::{
    Catalogue, FurnishRoom, Furnished, FurnishedRoom, FurnitureItem, LAMP_DROP, Mount, Placed,
    RoomKind, RoomOpening, hub,
};
use crate::{Building, Instance, Pose, ValidationError};

/// How far in from a door its approach point stands.
const APPROACH: f64 = 0.9;
/// How deep the free floor in front of a door is: past its approach point by more than a
/// walker's radius.
const APPROACH_DEPTH: f64 = 1.25;
/// Width of the free band between two doors.
const CORRIDOR: f64 = 0.9;
/// How far a piece's back stands off its wall.
const WALL_GAP: f64 = 0.02;
/// Least gap between two pieces.
const PIECE_GAP: f64 = 0.05;
/// How far the room line is pulled in before a piece is tested against it.
const LINE_INSET: f64 = 0.01;
/// Spacing of the places a wall piece is tried at.
const WALL_STEP: f64 = 0.10;
/// How deep in front of a window a tall piece keeps clear.
const WINDOW_DEPTH: f64 = 0.5;
/// How far past each jamb a tall piece keeps clear of a window: past the curtain rod, which
/// reaches 0.13 m.
const WINDOW_SIDE: f64 = 0.14;
/// How deep in front of a window the dress reaches into the room: the stool stands 0.14 m in,
/// the curtains to 0.085 m.
const DRESS_DEPTH: f64 = 0.15;
/// How far past each jamb the dress reaches: the curtain panels 0.12 m, the rod 0.13 m.
const DRESS_SIDE: f64 = 0.14;
/// How far an item on top stands off its host's middle, either way.
const ON_TOP_SHIFT: f64 = 0.25;
/// How far from the hub a piece in the middle of the room is tried.
const CENTRE_REACH: f64 = 1.5;
/// Draws that fail before a room is done.
const FAILED_DRAWS: u32 = 3;

/// FNV-1a over a room id: what seeds its own draws.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A room's ring of wall faces from its room line: an edge shared with another room of the
/// storey is a partition, and its face stands half a partition in; an exterior edge is the
/// face already. Where one runs on from the other in a straight line, the face steps.
fn face_ring(ring: &[DVec2], others: &[Vec<DVec2>]) -> Vec<DVec2> {
    let n = ring.len();
    // Every edge split at any other room's corner lying on it.
    let mut points = Vec::new();
    for k in 0..n {
        let (a, b) = (ring[k], ring[(k + 1) % n]);
        let d = b - a;
        let length = d.length();
        points.push(a);
        let mut cuts: Vec<f64> = others
            .iter()
            .flatten()
            .filter(|p| segment_distance(**p, a, b) < 1e-6)
            .map(|p| (*p - a).dot(d) / length)
            .filter(|t| *t > 1e-6 && *t < length - 1e-6)
            .collect();
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
        points.extend(cuts.into_iter().map(|t| a + d / length * t));
    }
    let m = points.len();
    // Each piece of edge: its start, direction and how far in its face stands.
    let pieces: Vec<(DVec2, DVec2, f64)> = (0..m)
        .map(|k| {
            let (a, b) = (points[k], points[(k + 1) % m]);
            let middle = a.midpoint(b);
            let shared = others.iter().any(|other| {
                let o = other.len();
                (0..o).any(|j| segment_distance(middle, other[j], other[(j + 1) % o]) < 1e-6)
            });
            (
                a,
                (b - a).normalize(),
                if shared { PARTITION * 0.5 } else { 0.0 },
            )
        })
        .collect();
    // Join pieces in line at one depth.
    let mut lines: Vec<(DVec2, DVec2, f64)> = Vec::new();
    for piece in pieces {
        if let Some(last) = lines.last()
            && last.1.perp_dot(piece.1).abs() < 1e-9
            && last.1.dot(piece.1) > 0.0
            && (last.2 - piece.2).abs() < 1e-12
        {
            continue;
        }
        lines.push(piece);
    }
    while lines.len() > 1 {
        let (first, last) = (lines[0], lines[lines.len() - 1]);
        if last.1.perp_dot(first.1).abs() < 1e-9
            && last.1.dot(first.1) > 0.0
            && (last.2 - first.2).abs() < 1e-12
        {
            lines[0].0 = last.0;
            lines.pop();
        } else {
            break;
        }
    }
    let left = |d: DVec2| DVec2::new(-d.y, d.x);
    let count = lines.len();
    let mut face = Vec::with_capacity(count + 4);
    for k in 0..count {
        let (prev, here) = (lines[(k + count - 1) % count], lines[k]);
        let corner = here.0;
        let (p0, d0) = (prev.0 + left(prev.1) * prev.2, prev.1);
        let (p1, d1) = (here.0 + left(here.1) * here.2, here.1);
        let cross = d0.perp_dot(d1);
        if cross.abs() < 1e-9 {
            // In line at another depth: a step.
            face.push(corner + left(d0) * prev.2);
            face.push(corner + left(d1) * here.2);
        } else {
            let t = (p1 - p0).perp_dot(d1) / cross;
            face.push(p0 + d0 * t);
        }
    }
    face
}

/// Every room of a generated building as furnishing sees it, from its report: each room's
/// ring of wall faces, its kind, storey group, floor and clear height, and its doors and
/// windows with the hinge of any leaf that swings into it.
#[must_use]
pub fn rooms_of(generated: &GeneratedBuilding) -> Vec<FurnishRoom> {
    let report = &generated.report;
    let rings: Vec<Vec<DVec2>> = report
        .rooms
        .iter()
        .map(|r| counter_clockwise(r.ring.iter().copied().map(DVec2::from_array).collect()))
        .collect();
    report
        .rooms
        .iter()
        .enumerate()
        .map(|(i, room)| {
            let others: Vec<Vec<DVec2>> = report
                .rooms
                .iter()
                .enumerate()
                .filter(|(j, other)| *j != i && other.storey == room.storey)
                .map(|(j, _)| rings[j].clone())
                .collect();
            let face = face_ring(&rings[i], &others);
            let mut openings = Vec::new();
            for door in &report.doors {
                let side = if door.rooms[0].as_deref() == Some(room.id.as_str()) {
                    1.0
                } else if door.rooms[1].as_deref() == Some(room.id.as_str()) {
                    -1.0
                } else {
                    continue;
                };
                let inward = DVec2::from_array(door.normal) * side;
                let depth = if door.rooms[1].is_some() {
                    PARTITION * 0.5
                } else {
                    0.0
                };
                let swing = door
                    .leaf
                    .as_ref()
                    .filter(|leaf| leaf.into == room.id)
                    .map(|leaf| (DVec2::from_array(leaf.hinge) + inward * depth).to_array());
                openings.push(RoomOpening {
                    door: true,
                    at: (DVec2::from_array(door.at) + inward * depth).to_array(),
                    width: door.width,
                    inward: inward.to_array(),
                    sill: 0.0,
                    head: door.height,
                    swing,
                });
            }
            for window in report
                .windows
                .iter()
                .filter(|w| w.rooms[0].as_deref() == Some(room.id.as_str()))
            {
                openings.push(RoomOpening {
                    door: false,
                    at: window.at,
                    width: window.width,
                    inward: window.normal,
                    sill: window.sill,
                    head: window.sill + window.height,
                    swing: None,
                });
            }
            FurnishRoom {
                id: room.id.clone(),
                kind: room.kind,
                group: Some(format!("s{}", room.storey)),
                ring: face.iter().map(DVec2::to_array).collect(),
                floor: room.floor,
                height: room.height,
                openings,
            }
        })
        .collect()
}

/// One piece placed in the room being furnished.
#[derive(Clone, Debug)]
struct Standing {
    item: usize,
    footprint: Rect,
    clearance: Option<Rect>,
    /// The origin on the floor, the direction the piece faces, and the height of its base.
    origin: DVec2,
    facing: DVec2,
    base: f64,
}

/// A place a piece may go: its origin, the way it faces, the height of its base, and how
/// much the rules like it there.
#[derive(Clone, Copy, Debug)]
struct Spot {
    origin: DVec2,
    facing: DVec2,
    base: f64,
    preference: f64,
}

/// The room being furnished, and what it has kept clear.
struct Room<'a> {
    source: &'a FurnishRoom,
    ring: Vec<DVec2>,
    inner: Vec<DVec2>,
    hub: DVec2,
    area: f64,
    diagonal: f64,
    doors: Vec<&'a RoomOpening>,
    /// Door approaches and corridors: kept clear of everything but a rug.
    paths: Vec<Rect>,
    /// The squares leaves swing through: kept clear of everything.
    swings: Vec<Rect>,
    /// The floor in front of each window, kept clear of tall pieces.
    window_fronts: Vec<Rect>,
    /// What each window's stool and curtains take of the room, and its sill over the floor:
    /// kept clear of every piece on the floor that reaches over the sill.
    window_dress: Vec<(Rect, f64)>,
    standing: Vec<Standing>,
}

/// The direction a wall-facing piece's `+X` points when its `+Z` faces `facing`.
fn across(facing: DVec2) -> DVec2 {
    // A turn of θ about +Y takes +Z to (sin θ, cos θ) and +X to (cos θ, -sin θ).
    DVec2::new(facing.y, -facing.x)
}

impl<'a> Room<'a> {
    fn new(room: &'a FurnishRoom) -> Self {
        let ring = counter_clockwise(room.ring.iter().copied().map(DVec2::from_array).collect());
        let inner = shrunk(&ring, LINE_INSET);
        let [lo, hi] = ring.iter().fold([DVec2::MAX, DVec2::MIN], |[lo, hi], p| {
            [lo.min(*p), hi.max(*p)]
        });
        let doors: Vec<&RoomOpening> = room.openings.iter().filter(|o| o.door).collect();
        let windows: Vec<&RoomOpening> = room.openings.iter().filter(|o| !o.door).collect();
        let along = |o: &RoomOpening| {
            let inward = DVec2::from_array(o.inward);
            DVec2::new(inward.y, -inward.x)
        };
        let mut paths = Vec::new();
        let mut swings = Vec::new();
        let approaches: Vec<DVec2> = doors
            .iter()
            .map(|d| DVec2::from_array(d.at) + DVec2::from_array(d.inward) * APPROACH)
            .collect();
        for door in &doors {
            let at = DVec2::from_array(door.at);
            let inward = DVec2::from_array(door.inward);
            paths.push(Rect {
                centre: at + inward * (APPROACH_DEPTH * 0.5),
                u: along(door),
                half: DVec2::new(door.width * 0.5 + 0.05, APPROACH_DEPTH * 0.5),
            });
            if let Some(hinge) = door.swing {
                let hinge = DVec2::from_array(hinge);
                let toward = (at - hinge).normalize_or(along(door));
                let side = door.width + 0.10;
                // From 5 cm behind the hinge, so the open leaf's back is inside too.
                let start = hinge - toward * 0.05;
                swings.push(Rect {
                    centre: start + toward * (side * 0.5 + 0.025) + inward * (side * 0.5),
                    u: toward,
                    half: DVec2::new(side * 0.5 + 0.025, side * 0.5),
                });
            }
        }
        for (k, a) in approaches.iter().enumerate() {
            for b in &approaches[k + 1..] {
                paths.extend(band(*a, *b, CORRIDOR));
            }
        }
        let window_fronts = windows
            .iter()
            .map(|w| Rect {
                centre: DVec2::from_array(w.at)
                    + DVec2::from_array(w.inward) * (WINDOW_DEPTH * 0.5),
                u: along(w),
                half: DVec2::new(w.width * 0.5 + WINDOW_SIDE, WINDOW_DEPTH * 0.5),
            })
            .collect();
        // Every window is taken to have curtains: the furnisher does not know which rooms the
        // dress hung them in, and a window without them loses 8 cm a side.
        let window_dress = windows
            .iter()
            .map(|w| {
                let front = Rect {
                    centre: DVec2::from_array(w.at)
                        + DVec2::from_array(w.inward) * (DRESS_DEPTH * 0.5),
                    u: along(w),
                    half: DVec2::new(w.width * 0.5 + DRESS_SIDE, DRESS_DEPTH * 0.5),
                };
                (front, w.sill)
            })
            .collect();
        Self {
            source: room,
            area: ring_area(&ring),
            diagonal: lo.distance(hi).max(1.0),
            hub: DVec2::from_array(hub(&room.ring)),
            ring,
            inner,
            doors,
            paths,
            swings,
            window_fronts,
            window_dress,
            standing: Vec::new(),
        }
    }

    /// The approach point of each door: free floor 0.9 m in.
    fn approaches(&self) -> Vec<DVec2> {
        self.doors
            .iter()
            .map(|d| DVec2::from_array(d.at) + DVec2::from_array(d.inward) * APPROACH)
            .collect()
    }

    /// Whether `item` fits at `spot`, and the rectangles it would take.
    fn fits(
        &self,
        items: &[FurnitureItem],
        index: usize,
        spot: &Spot,
    ) -> Option<(Rect, Option<Rect>)> {
        let item = &items[index];
        let u = across(spot.facing);
        let footprint = Rect::from_back(spot.origin, u, item.size[0], item.size[2]);
        let clearance = (item.clearance > 0.0).then(|| {
            Rect::from_back(
                spot.origin + spot.facing * item.size[2],
                u,
                item.size[0],
                item.clearance,
            )
        });
        if let Mount::OnTop(_) = item.mount {
            // On a host: off every other piece standing on it.
            let clash = self.standing.iter().any(|s| {
                matches!(items[s.item].mount, Mount::OnTop(_))
                    && s.footprint.grown(PIECE_GAP).overlaps(&footprint)
            });
            return (!clash).then_some((footprint, None));
        }
        if !inside(&self.inner, &footprint) || !clearance.is_none_or(|c| inside(&self.inner, &c)) {
            return None;
        }
        if self.swings.iter().any(|k| k.overlaps(&footprint)) {
            return None;
        }
        if item.flat {
            return Some((footprint, clearance));
        }
        if self.paths.iter().any(|k| k.overlaps(&footprint)) {
            return None;
        }
        if (item.tall || item.to_ceiling)
            && self.window_fronts.iter().any(|k| k.overlaps(&footprint))
        {
            return None;
        }
        // A piece that reaches over a sill would stand through the stool and the curtains.
        let height = if item.to_ceiling {
            self.source.height
        } else {
            item.size[1]
        };
        if item.mount != Mount::Ceiling
            && self
                .window_dress
                .iter()
                .any(|(front, sill)| height > *sill && front.overlaps(&footprint))
        {
            return None;
        }
        for other in &self.standing {
            let theirs = &items[other.item];
            if theirs.flat || matches!(theirs.mount, Mount::OnTop(_)) {
                continue;
            }
            let theirs_grown = other.footprint.grown(PIECE_GAP);
            if theirs_grown.overlaps(&footprint)
                || clearance.is_some_and(|c| theirs_grown.overlaps(&c))
                || other
                    .clearance
                    .is_some_and(|c| c.grown(PIECE_GAP).overlaps(&footprint))
            {
                return None;
            }
        }
        Some((footprint, clearance))
    }

    /// Distance from `p` to the nearest door, over the room's diagonal: 0 at a door, near 1
    /// across the room.
    fn far_from_doors(&self, p: DVec2) -> f64 {
        self.doors
            .iter()
            .map(|d| DVec2::from_array(d.at).distance(p))
            .fold(self.diagonal, f64::min)
            / self.diagonal
    }

    /// Every place `item` may go, with how much the rules like each.
    fn spots(&self, items: &[FurnitureItem], index: usize) -> Vec<Spot> {
        let item = &items[index];
        let [wide, high, deep] = item.size;
        let base = self.source.floor;
        let n = self.ring.len();
        let left = |d: DVec2| DVec2::new(-d.y, d.x);
        // Whether the wall a piece backs onto has a window or a door in its span.
        let opening_behind = |origin: DVec2, facing: DVec2, door: bool| {
            let u = across(facing);
            self.source
                .openings
                .iter()
                .filter(|o| o.door == door)
                .any(|o| {
                    let at = DVec2::from_array(o.at);
                    DVec2::from_array(o.inward).dot(facing) > 0.99
                        && (at - origin).dot(facing).abs() < 0.05
                        && (at - origin).dot(u).abs() < wide * 0.5 + o.width * 0.5
                })
        };
        let rate = |origin: DVec2, facing: DVec2| {
            let middle = origin + facing * (deep * 0.5);
            let mut preference = self.far_from_doors(middle);
            if high > 0.8 && !opening_behind(origin, facing, false) {
                preference += 0.5;
            }
            if item.id.contains("bed") && !opening_behind(origin, facing, true) {
                preference += 0.5;
            }
            preference
        };
        let mut spots = Vec::new();
        match &item.mount {
            Mount::Wall => {
                for k in 0..n {
                    let (a, b) = (self.ring[k], self.ring[(k + 1) % n]);
                    let length = a.distance(b);
                    if length < wide + 0.06 {
                        continue;
                    }
                    let d = (b - a) / length;
                    let facing = left(d);
                    let (first, last) = (wide * 0.5 + 0.03, length - wide * 0.5 - 0.03);
                    let mut t = first;
                    while t <= last + 1e-9 {
                        let origin = a + d * t + facing * WALL_GAP;
                        spots.push(Spot {
                            origin,
                            facing,
                            base,
                            preference: rate(origin, facing),
                        });
                        t += WALL_STEP;
                    }
                }
            }
            Mount::Corner => {
                for k in 0..n {
                    let (prev, here, next) = (
                        self.ring[(k + n - 1) % n],
                        self.ring[k],
                        self.ring[(k + 1) % n],
                    );
                    let (d0, d1) = ((here - prev).normalize(), (next - here).normalize());
                    // A convex right angle: the next wall turns a quarter left.
                    if d0.perp_dot(d1) < 1.0 - 1.5e-4 {
                        continue;
                    }
                    for (origin, facing) in [
                        (
                            here + d1 * (wide * 0.5 + WALL_GAP) + left(d1) * WALL_GAP,
                            left(d1),
                        ),
                        (
                            here - d0 * (wide * 0.5 + WALL_GAP) + left(d0) * WALL_GAP,
                            left(d0),
                        ),
                    ] {
                        spots.push(Spot {
                            origin,
                            facing,
                            base,
                            preference: rate(origin, facing),
                        });
                    }
                }
            }
            Mount::Centre => {
                let [lo, hi] = self
                    .ring
                    .iter()
                    .fold([DVec2::MAX, DVec2::MIN], |[lo, hi], p| {
                        [lo.min(*p), hi.max(*p)]
                    });
                let size = hi - lo;
                // Across along the longer side of the room's box.
                let along = if size.x >= size.y { DVec2::X } else { DVec2::Y };
                let facing = left(along);
                // Over a piece already in the middle, when there is one; else near the hub.
                let mut middles: Vec<DVec2> = self
                    .standing
                    .iter()
                    .filter(|s| items[s.item].mount == Mount::Centre)
                    .map(|s| s.footprint.centre)
                    .collect();
                let over = middles.len();
                let steps = (CENTRE_REACH / WALL_STEP).round() as i32;
                for i in -steps..=steps {
                    for j in -steps..=steps {
                        let p = self.hub + DVec2::new(f64::from(i), f64::from(j)) * WALL_STEP;
                        if p.distance(self.hub) <= CENTRE_REACH + 1e-9 {
                            middles.push(p);
                        }
                    }
                }
                for (k, middle) in middles.into_iter().enumerate() {
                    let preference = if k < over && item.flat {
                        10.0
                    } else {
                        2.0 - middle.distance(self.hub)
                    };
                    spots.push(Spot {
                        origin: middle - facing * (deep * 0.5),
                        facing,
                        base,
                        preference,
                    });
                }
            }
            Mount::OnTop(host) => {
                for standing in self.standing.iter().filter(|s| &items[s.item].id == host) {
                    let host_item = &items[standing.item];
                    let top = standing.base + host_item.size[1];
                    let middle =
                        standing.origin + standing.facing * ((host_item.size[2] - deep) * 0.5);
                    let side = across(standing.facing);
                    for (shift, preference) in
                        [(0.0, 1.0), (ON_TOP_SHIFT, 0.5), (-ON_TOP_SHIFT, 0.5)]
                    {
                        let origin = middle + side * shift;
                        let footprint = Rect::from_back(origin, side, wide, deep);
                        if footprint
                            .corners()
                            .iter()
                            .all(|c| standing.footprint.contains(*c, 1e-9))
                        {
                            spots.push(Spot {
                                origin,
                                facing: standing.facing,
                                base: top,
                                preference,
                            });
                        }
                    }
                }
            }
            Mount::Ceiling => {}
        }
        spots
    }

    /// Put `item` at its best place, if it has one.
    fn place(&mut self, items: &[FurnitureItem], index: usize, rng: &mut SplitMix64) -> bool {
        let mut best: Option<(f64, Spot, Rect, Option<Rect>)> = None;
        for spot in self.spots(items, index) {
            let score = 0.3 * rng.unit() + spot.preference;
            if best.as_ref().is_some_and(|b| score <= b.0) {
                continue;
            }
            if let Some((footprint, clearance)) = self.fits(items, index, &spot) {
                best = Some((score, spot, footprint, clearance));
            }
        }
        if best.is_none() && items[index].mount == Mount::Wall {
            // Nowhere against a wall: stand it out from a window's stool and curtains, as a
            // bed stands under a window in a small room whose every wall has one.
            let [wide, _, deep] = items[index].size;
            for spot in self.spots(items, index) {
                let flush = Rect::from_back(spot.origin, across(spot.facing), wide, deep);
                if !self
                    .window_dress
                    .iter()
                    .any(|(front, _)| front.overlaps(&flush))
                {
                    continue;
                }
                let spot = Spot {
                    origin: spot.origin + spot.facing * DRESS_DEPTH,
                    ..spot
                };
                let score = 0.3 * rng.unit() + spot.preference;
                if best.as_ref().is_some_and(|b| score <= b.0) {
                    continue;
                }
                if let Some((footprint, clearance)) = self.fits(items, index, &spot) {
                    best = Some((score, spot, footprint, clearance));
                }
            }
        }
        let Some((_, spot, footprint, clearance)) = best else {
            return false;
        };
        self.standing.push(Standing {
            item: index,
            footprint,
            clearance,
            origin: spot.origin,
            facing: spot.facing,
            base: spot.base,
        });
        true
    }
}

/// Furnish `rooms` from `catalogue`, every part and instance id starting with `prefix`.
///
/// Each room keeps clear the square in front of each door, the square each leaf swings
/// through, and a 0.9 m band between every two of its doors' approach points; a tall piece
/// also keeps off the floor in front of each window, and any piece taller than a window's
/// sill keeps off the 0.15 m its stool and curtains take. Required items go in first, largest
/// first; the rest are drawn by weight until three draws fail. A rug is laid last, under the
/// table when the room has one. Every room but the stair takes the catalogue's ceiling item
/// over its hub; the stair takes it over the floor in front of its first door, since its hub
/// is over the well.
///
/// Deterministic for one seed: each room draws from its own `SplitMix64`, seeded by `seed`
/// and the room's id.
///
/// # Errors
///
/// An invalid catalogue item, at `furnish.items[{id}]`, or a part the catalogue refuses. A
/// room that cannot take a required item lists it in [`FurnishedRoom::missing`] instead.
pub fn furnish_rooms(
    rooms: &[FurnishRoom],
    catalogue: &dyn Catalogue,
    prefix: &str,
    seed: u64,
) -> Result<Furnished, ValidationError> {
    let items = catalogue.items();
    for item in items {
        item.check(&format!("furnish.items[{}]", item.id))?;
    }
    let mut furnished = Furnished::default();
    for room in rooms {
        let mut rng = SplitMix64::new(seed ^ fnv(&room.id));
        let mut state = Room::new(room);
        let mut missing = Vec::new();
        let area = state.area;
        let applies = |item: &FurnitureItem| {
            item.goes_in(room.kind) && area >= item.min_area && item.mount != Mount::Ceiling
        };
        let mut counts = vec![0_u32; items.len()];
        let mut rugs = Vec::new();
        if room.kind != RoomKind::Stair {
            // Required items and every item's fewest, largest first.
            let mut first: Vec<usize> = (0..items.len())
                .filter(|&k| applies(&items[k]) && (items[k].required || items[k].count[0] > 0))
                .collect();
            first.sort_by(|&a, &b| {
                let area = |k: usize| items[k].size[0] * items[k].size[2];
                area(b).total_cmp(&area(a)).then(a.cmp(&b))
            });
            for k in first {
                let fewest = items[k].count[0].max(u32::from(items[k].required));
                for _ in 0..fewest {
                    if items[k].flat {
                        rugs.push(k);
                        counts[k] += 1;
                    } else if state.place(items, k, &mut rng) {
                        counts[k] += 1;
                    } else {
                        if items[k].required && !missing.contains(&items[k].id) {
                            missing.push(items[k].id.clone());
                        }
                        break;
                    }
                }
            }
            // Then the rest, drawn by weight.
            let mut pool: Vec<usize> = (0..items.len())
                .filter(|&k| applies(&items[k]) && counts[k] < items[k].count[1])
                .filter(|&k| items[k].weight > 0.0)
                .collect();
            let mut failed = 0;
            while failed < FAILED_DRAWS {
                // An item on top of another is drawn only once its host stands in the room.
                let ready: Vec<usize> = (0..pool.len())
                    .filter(|&at| match &items[pool[at]].mount {
                        Mount::OnTop(host) => {
                            state.standing.iter().any(|s| items[s.item].id == *host)
                        }
                        _ => true,
                    })
                    .collect();
                if ready.is_empty() {
                    break;
                }
                let total: f64 = ready.iter().map(|&at| items[pool[at]].weight).sum();
                let mut pick = rng.unit() * total;
                let at = ready
                    .iter()
                    .copied()
                    .find(|&at| {
                        pick -= items[pool[at]].weight;
                        pick < 0.0
                    })
                    .unwrap_or(ready[ready.len() - 1]);
                let k = pool[at];
                let placed = if items[k].flat {
                    rugs.push(k);
                    true
                } else {
                    state.place(items, k, &mut rng)
                };
                if placed {
                    counts[k] += 1;
                    if counts[k] >= items[k].count[1] {
                        pool.remove(at);
                    }
                } else {
                    failed += 1;
                    pool.remove(at);
                }
            }
            // Rugs last, under whatever stands in the middle.
            for k in rugs {
                if !state.place(items, k, &mut rng) {
                    counts[k] -= 1;
                }
            }
        }
        // The ceiling item.
        let approaches = state.approaches();
        let lamp_at = if room.kind == RoomKind::Stair {
            approaches.first().copied()
        } else {
            Some(state.hub)
        };
        let mut placed_list: Vec<(usize, Pose, [[f64; 2]; 4])> = state
            .standing
            .iter()
            .map(|s| {
                let yaw = s.facing.x.atan2(s.facing.y);
                (
                    s.item,
                    Pose::at([s.origin.x, s.base, s.origin.y]).rotated(DQuat::from_rotation_y(yaw)),
                    s.footprint.quad(),
                )
            })
            .collect();
        if let (Some(k), Some(at)) = (
            items.iter().position(|i| {
                i.mount == Mount::Ceiling && (i.kinds.is_empty() || i.kinds.contains(&room.kind))
            }),
            lamp_at,
        ) {
            let [w, _, d] = items[k].size;
            let footprint = Rect {
                centre: at,
                u: DVec2::X,
                half: DVec2::new(w * 0.5, d * 0.5),
            };
            placed_list.push((
                k,
                Pose::at([at.x, room.floor + room.height - LAMP_DROP, at.y]),
                footprint.quad(),
            ));
        }
        let mut numbers: BTreeMap<usize, u32> = BTreeMap::new();
        let mut placed = Vec::with_capacity(placed_list.len());
        for (k, pose, footprint) in placed_list {
            let number = numbers.entry(k).or_insert(0);
            let name = format!("{prefix}{}-{}-{number}", room.id, items[k].id);
            *number += 1;
            let part = catalogue.part(&items[k].id, &name, room)?;
            let mut instance = Instance::new(&name, &name).placed(pose);
            if let Some(group) = &room.group {
                instance = instance.group(group);
            }
            furnished.parts.push(part);
            furnished.instances.push(instance);
            placed.push(Placed {
                item: items[k].id.clone(),
                room: room.id.clone(),
                instance: name.clone(),
                part: name,
                pose,
                footprint,
            });
        }
        let mut keep_out: Vec<[[f64; 2]; 4]> = state.swings.iter().map(Rect::quad).collect();
        keep_out.extend(state.paths.iter().map(Rect::quad));
        furnished.rooms.push(FurnishedRoom {
            id: room.id.clone(),
            placed,
            keep_out,
            approach: approaches.iter().map(|p| [p.x, room.floor, p.y]).collect(),
            missing,
        });
    }
    Ok(furnished)
}

/// `building` with a furnishing's parts and instances added, and built again.
///
/// The catalogue's slots are not bound here: bind them on the lot or the building first.
///
/// # Errors
///
/// What [`BuildingRecipe::build`](crate::BuildingRecipe::build) refuses: a part or instance id
/// already taken, or a slot no binding names.
pub fn with_furniture(
    building: Building,
    furnished: &Furnished,
) -> Result<Building, ValidationError> {
    let mut recipe = building.into_recipe();
    recipe.parts.extend(furnished.parts.iter().cloned());
    recipe.instances.extend(furnished.instances.iter().cloned());
    recipe.build()
}
