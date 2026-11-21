//! Floors, walls and contents: the dressing that comes after the furniture.
//!
//! [`dress`](crate::dress()) stands things on the furniture's sockets and nowhere else. A
//! lived-in room has more: a sack in the corner, a stool beside the hearth, a shelf of crocks
//! on the wall, loaves in the basket. Three steps add them, each after the furnisher, so the
//! furnisher's draws, ids and footprints stay what they were:
//!
//! - [`dress_floors`] stands things on the floor the furniture, the door keep-outs and the
//!   walk ways leave free, by [`FloorRule`];
//! - [`dress_walls`] hangs things on free wall, clear of windows and doors, by [`WallRule`];
//! - [`dress_contents`] fills what the first two placed, by [`ContentRule`]: crocks on the
//!   shelf, cloaks on the peg rail.
//!
//! [`walkable`] then says whether the room can still be crossed. Every step draws from a
//! stream seeded by the dressing's seed and its own path, so a rule for another room moves
//! nothing here.
//!
//! Each strip of floor or wall is a surface, origin mid-strip on the wall line, +Z into the
//! room and +X along the wall, and an arrangement packs it as it packs a shelf.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plan points, corners and sizes, named as the drawings name them"
)]

use std::collections::{BTreeMap, BTreeSet};

use ashlar::footprint::ring_contains;
use ashlar::furnish::{FurnishRoom, Furnished, FurnishedRoom, RoomKind};
use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{Part, Pose, SocketSurface, ValidationError};

use crate::arrange::{
    Around, Arrangement, arrange_around, check as check_arrangement, footprint_corners, plan_quad,
    quads_overlap, refused, thinned,
};
use crate::dress::{
    Dressing, Placement, Source, hook_frames, hook_stem, hung, is_hang, socket_matches, takes,
};
use crate::family::Kit;
use crate::id::{SplitMix64, ThingId};

/// How far round each door approach point stays clear of floor things, metres.
pub const WAY_RADIUS: f64 = 0.45;
/// The shortest free strip of wall a span is.
const MIN_SPAN: f64 = 0.3;
/// The side of a free corner's square.
const CORNER: f64 = 0.8;
/// How deep a strip [`floor_plan`] reports, metres from the wall.
const PLAN_DEPTH: f64 = 0.6;
/// How far either side of a door's width its wall is kept clear.
const DOOR_SIDE: f64 = 0.3;
/// How far round a piece of furniture the floor is kept clear.
const PIECE_GAP: f64 = 0.05;
/// How deep a strip of floor in front of a piece of furniture is kept clear: room to open it,
/// sit at it, tend it.
const APRON: f64 = 0.45;
/// How deep the floor in front of a tall window is kept clear.
const WINDOW_DEPTH: f64 = 0.5;
/// How far past each jamb the floor before a window is kept clear: past the curtain rod.
const WINDOW_SIDE: f64 = 0.14;
/// How deep a window's stool and curtains reach into the room.
const DRESS_DEPTH: f64 = 0.15;
/// A window whose sill is lower than this is tall: its floor is kept clear.
const TALL_SILL: f64 = 0.9;
/// How far past an opening's sill, head and jambs a wall thing keeps.
const OPENING_BAND: f64 = 0.1;
/// How close to a room's floor a thing's base is to stand on it, metres.
const ON_FLOOR: f64 = 0.05;
/// A piece lower than this lies on the floor (a rug), metres.
const FLAT: f64 = 0.05;
/// How far a thing may reach past the room line, metres.
const RING_SLACK: f64 = 0.005;
/// How far round a piece of furniture a wall rule looks for what stands in front of it.
const IN_FRONT: f64 = 0.05;
/// How far under a room's ceiling a wall rule's band stops.
const CEILING_GAP: f64 = 0.05;
/// How fine the walk test's grid is, metres.
const WALK_GRID: f64 = 0.05;
/// How deep a nesting of contents goes.
const CONTENT_DEPTH: usize = 2;
/// How far under a window's sill a floor thing's top keeps, metres: clear of the stool.
const UNDER_SILL: f64 = 0.03;
/// The smallest free corner a corner rule looks for, metres.
const MIN_CORNER: f64 = 0.3;

/// Where a floor rule stands its things.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    /// Back to a free run of wall at least `min` long.
    Wall {
        /// The shortest run it takes, metres.
        min: f64,
    },
    /// In a free right-angled corner, back and side to its walls.
    Corner,
    /// Beside a placed catalogue item on `side`, `gap` off its footprint, back to the same wall.
    Beside {
        /// The catalogue item's id: `hearth`.
        item: String,
        /// Which side.
        side: Side2,
        /// Metres off its footprint.
        gap: f64,
    },
    /// Flat on the floor under a placed catalogue item: a rug under a table or at a bed's foot.
    /// The strip is the item's footprint grown by the rule's depth on every side, its middle
    /// moved toward the item's front by `front` of half its depth: 0 centres it, 1 centres it
    /// on the front edge. Only a thing lower than 5 cm is kept, and it keeps off the door
    /// keep-outs and ways, the other furniture and rugs, and what earlier rules stood there,
    /// but not off the item itself.
    Under {
        /// The catalogue item's id: `table-set`.
        item: String,
        /// `0..=1`: how far toward the item's front the strip's middle moves.
        front: f64,
    },
}

/// Left or right of an item, seen from its front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side2 {
    /// The viewer's left: the item's own -X.
    Left,
    /// The viewer's right: the item's own +X.
    Right,
    /// Either, in an order drawn from the stream.
    Either,
}

/// A rule for a room's floor.
#[derive(Clone, Debug, PartialEq)]
pub struct FloorRule {
    /// Unique among the floor rules: `kitchen-sacks`.
    pub id: String,
    /// Room kinds; empty is any but a stair.
    pub rooms: Vec<RoomKind>,
    /// Where its things stand.
    pub anchor: Anchor,
    /// How deep a strip of floor the arrangement is given, metres from the wall.
    pub depth: f64,
    /// How its things stand on the strip.
    pub arrangement: Arrangement,
    /// The chance a room is dressed, before `density`.
    pub chance: f64,
}

/// What a wall rule may hang over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Over {
    /// Bare wall only.
    Bare,
    /// Wall over furniture whose top is lower than this, metres above the floor: a picture over
    /// a bed or a chest.
    Low(f64),
}

/// A rule for a room's walls: things whose backs go to the wall, standing on a band.
#[derive(Clone, Debug, PartialEq)]
pub struct WallRule {
    /// Unique among the wall rules: `kitchen-shelf`.
    pub id: String,
    /// Room kinds; empty is any but a stair.
    pub rooms: Vec<RoomKind>,
    /// `[lowest, highest]` base height above the floor; drawn per span.
    pub base: [f64; 2],
    /// Headroom over the base: the band's `clear`.
    pub band: f64,
    /// The band's depth from the wall.
    pub depth: f64,
    /// What it may hang over.
    pub over: Over,
    /// How its things stand on the band.
    pub arrangement: Arrangement,
    /// The chance a room is dressed, before `density`.
    pub chance: f64,
}

/// A rule for what goes on or in a placed thing.
#[derive(Clone, Debug, PartialEq)]
pub struct ContentRule {
    /// Unique among the content rules: `shelf-ware`.
    pub id: String,
    /// The host thing's kind: `shelf`, `basket`, `peg-rail`.
    pub kind: String,
    /// Its socket, or a prefix ending in `-`; for an [`Arrangement::Hang`], the prefix of its
    /// hook sockets.
    pub socket: String,
    /// Room kinds; empty is any, outdoors included.
    pub rooms: Vec<RoomKind>,
    /// How its things sit.
    pub arrangement: Arrangement,
    /// The chance a matching socket is dressed, before `density`.
    pub chance: f64,
}

/// A strip of free floor or wall, as a surface: origin mid-strip on the wall line at the floor
/// (or the band's base), +Z into the room, +X along the wall.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// The room ring's edge it lies on.
    pub wall: u32,
    /// Room frame, building space.
    pub pose: Pose,
    /// Along the wall, metres.
    pub length: f64,
    /// Into the room, metres.
    pub depth: f64,
    /// The highest furniture top in front of it, metres above the floor; 0 for bare wall.
    pub under: f64,
}

impl Span {
    /// The span as a surface: its frame (the middle of the strip) and its rectangle.
    fn surface(&self, clear: Option<f64>) -> (Pose, SocketSurface) {
        let pose = self.pose.compose(Pose::at([0.0, 0.0, self.depth * 0.5]));
        let surface = SocketSurface::new([self.length, self.depth]);
        (pose, clear.map_or(surface.clone(), |c| surface.clear(c)))
    }
}

/// A room's free floor and wall.
#[derive(Clone, Debug, PartialEq)]
pub struct FloorPlan {
    /// Free wall spans at floor level, at least 0.3 m long.
    pub spans: Vec<Span>,
    /// Free corners, 0.8 m square.
    pub corners: Vec<Span>,
    /// Every quad kept clear: furniture footprints grown by their clearance, keep-out quads,
    /// approach discs as squares, the floor before tall windows.
    pub blocked: Vec<[[f64; 2]; 4]>,
}

/// One edge of a room's ring: where it starts, along it, into the room, and how long.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    pub(crate) a: DVec2,
    pub(crate) along: DVec2,
    pub(crate) inward: DVec2,
    pub(crate) length: f64,
}

impl Line {
    /// A point `s` along the edge and `d` in from it.
    pub(crate) fn point(&self, s: f64, d: f64) -> DVec2 {
        self.a + self.along * s + self.inward * d
    }

    /// `[s, d]` of a plan point.
    pub(crate) fn local(&self, p: DVec2) -> DVec2 {
        let q = p - self.a;
        DVec2::new(q.dot(self.along), q.dot(self.inward))
    }

    /// The frame `s` along the edge at height `y`, +Z inward and +X along.
    pub(crate) fn pose(&self, s: f64, y: f64) -> Pose {
        let p = self.point(s, 0.0);
        Pose {
            translation: DVec3::new(p.x, y, p.y),
            rotation: facing(self.inward),
        }
    }

    /// The range along the edge a quad covers where it lies within `[0, depth]` in from it.
    pub(crate) fn shadow(&self, quad: &[DVec2; 4], depth: f64) -> Option<[f64; 2]> {
        let local = quad.map(|p| self.local(p));
        let (lo, hi) = local.iter().fold(
            (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        (hi.y > 1e-6 && lo.y < depth - 1e-6).then_some([lo.x, hi.x])
    }

    /// The strip `[s0, s1]` by `[0, depth]` as a plan quad.
    pub(crate) fn quad(&self, s: [f64; 2], depth: f64) -> [DVec2; 4] {
        [
            self.point(s[0], 0.0),
            self.point(s[1], 0.0),
            self.point(s[1], depth),
            self.point(s[0], depth),
        ]
    }
}

/// A turn about +Y that takes +Z onto the plan direction `toward`: +X then runs to its right
/// seen from above, as a catalogue piece's does.
pub(crate) fn facing(toward: DVec2) -> DQuat {
    DQuat::from_rotation_y(toward.x.atan2(toward.y))
}

/// Twice the signed area of a ring: positive counter-clockwise in `[x, z]`.
pub(crate) fn signed_area(ring: &[DVec2]) -> f64 {
    (0..ring.len())
        .map(|k| ring[k].perp_dot(ring[(k + 1) % ring.len()]))
        .sum()
}

/// Every edge of a ring, its normal into the ring by the ring's winding, or out of it when
/// `outward`.
pub(crate) fn lines(ring: &[DVec2], outward: bool) -> Vec<Line> {
    indexed(ring, outward)
        .into_iter()
        .map(|(_, line)| line)
        .collect()
}

/// The ring's edges into it, with the index each is in the ring.
fn indexed_lines(ring: &[DVec2]) -> Vec<(u32, Line)> {
    indexed(ring, false)
}

/// The ring's edges with the index each is in the ring.
fn indexed(ring: &[DVec2], outward: bool) -> Vec<(u32, Line)> {
    let left = (signed_area(ring) > 0.0) != outward;
    (0..ring.len())
        .filter_map(|k| {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            let along = (b - a).try_normalize()?;
            let inward = if left { along.perp() } else { -along.perp() };
            Some((
                u32::try_from(k).unwrap_or(u32::MAX),
                Line {
                    a,
                    along,
                    inward,
                    length: a.distance(b),
                },
            ))
        })
        .collect()
}

/// `intervals` with `[lo, hi]` taken out.
pub(crate) fn cut(intervals: &mut Vec<[f64; 2]>, [lo, hi]: [f64; 2]) {
    let mut out = Vec::with_capacity(intervals.len() + 1);
    for [a, b] in intervals.drain(..) {
        if hi <= a || lo >= b {
            out.push([a, b]);
            continue;
        }
        if lo > a {
            out.push([a, lo]);
        }
        if hi < b {
            out.push([hi, b]);
        }
    }
    *intervals = out;
}

/// A rectangle centred on `centre` with its axes `u` and `u.perp()`, half sizes `half`.
pub(crate) fn rect(centre: DVec2, u: DVec2, half: DVec2) -> [DVec2; 4] {
    let v = u.perp();
    [
        centre - u * half.x - v * half.y,
        centre + u * half.x - v * half.y,
        centre + u * half.x + v * half.y,
        centre - u * half.x + v * half.y,
    ]
}

/// A rectangle quad grown by `by` on every side.
pub(crate) fn grown(quad: &[DVec2; 4], by: f64) -> [DVec2; 4] {
    let centre = quad.iter().sum::<DVec2>() * 0.25;
    let u = (quad[1] - quad[0]).normalize_or(DVec2::X);
    let v = u.perp();
    let half = DVec2::new(
        quad.iter()
            .map(|p| (*p - centre).dot(u).abs())
            .fold(0.0, f64::max),
        quad.iter()
            .map(|p| (*p - centre).dot(v).abs())
            .fold(0.0, f64::max),
    );
    rect(centre, u, half + DVec2::splat(by))
}

/// How far `p` lies from a convex quad; 0 inside it.
pub(crate) fn quad_distance(quad: &[DVec2; 4], p: DVec2) -> f64 {
    let sign = (quad[1] - quad[0]).perp_dot(quad[2] - quad[1]).signum();
    let inside = (0..4).all(|k| {
        let (a, b) = (quad[k], quad[(k + 1) % 4]);
        (b - a).perp_dot(p - a) * sign >= 0.0
    });
    if inside {
        return 0.0;
    }
    (0..4)
        .map(|k| segment_distance(quad[k], quad[(k + 1) % 4], p))
        .fold(f64::INFINITY, f64::min)
}

/// How far `p` lies from the segment `a` to `b`.
pub(crate) fn segment_distance(a: DVec2, b: DVec2, p: DVec2) -> f64 {
    let ab = b - a;
    let t = if ab.length_squared() > 0.0 {
        ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// How far `p` lies outside a ring; 0 inside or on it.
pub(crate) fn outside(ring: &[DVec2], p: DVec2) -> f64 {
    if ring_contains(ring, p) {
        return 0.0;
    }
    (0..ring.len())
        .map(|k| segment_distance(ring[k], ring[(k + 1) % ring.len()], p))
        .fold(f64::INFINITY, f64::min)
}

/// How far `p` lies inside a ring from its nearest edge; negative outside.
fn inside_by(ring: &[DVec2], p: DVec2) -> f64 {
    let edge = (0..ring.len())
        .map(|k| segment_distance(ring[k], ring[(k + 1) % ring.len()], p))
        .fold(f64::INFINITY, f64::min);
    if ring_contains(ring, p) { edge } else { -edge }
}

/// A piece of furniture standing on a room's floor, as the floor steps see it.
struct Piece {
    item: String,
    quad: [DVec2; 4],
    /// Its top over the floor, metres.
    top: f64,
    /// Plan direction its front faces.
    front: DVec2,
}

/// The pieces standing on `room`'s floor, rugs and things on tops and ceilings left out.
fn pieces(room: &FurnishRoom, furnished: &FurnishedRoom, parts: &[Part]) -> Vec<Piece> {
    let parts: BTreeMap<&str, &Part> = parts.iter().map(|p| (p.id.as_str(), p)).collect();
    furnished
        .placed
        .iter()
        .filter(|placed| (placed.pose.translation.y - room.floor).abs() < ON_FLOOR)
        .filter_map(|placed| {
            let top = parts
                .get(placed.part.as_str())
                .and_then(|part| part_top(part))
                .unwrap_or(room.height);
            let forward = placed.pose.rotation * DVec3::Z;
            (top >= FLAT).then(|| Piece {
                item: placed.item.clone(),
                quad: placed.footprint.map(DVec2::from_array),
                top,
                front: DVec2::new(forward.x, forward.z).normalize_or(DVec2::Y),
            })
        })
        .collect()
}

/// The footprints of the pieces lying flat on `room`'s floor: the catalogue's rugs.
fn flat_pieces(room: &FurnishRoom, furnished: &FurnishedRoom, parts: &[Part]) -> Vec<[DVec2; 4]> {
    let parts: BTreeMap<&str, &Part> = parts.iter().map(|p| (p.id.as_str(), p)).collect();
    furnished
        .placed
        .iter()
        .filter(|placed| (placed.pose.translation.y - room.floor).abs() < ON_FLOOR)
        .filter(|placed| {
            parts
                .get(placed.part.as_str())
                .and_then(|part| part_top(part))
                .is_some_and(|top| top < FLAT)
        })
        .map(|placed| placed.footprint.map(DVec2::from_array))
        .collect()
}

/// The highest point of a part over its origin, from its elements' bounds.
fn part_top(part: &Part) -> Option<f64> {
    part.elements
        .iter()
        .filter_map(|element| element.geometry.bounds())
        .map(|[_, hi]| hi.y)
        .reduce(f64::max)
}

/// Every quad of `room`'s floor kept clear of floor things, the floor before its windows
/// included.
fn blocked(room: &FurnishRoom, furnished: &FurnishedRoom, pieces: &[Piece]) -> Vec<[DVec2; 4]> {
    let mut out = blocked_but_windows(furnished, pieces);
    for window in room.openings.iter().filter(|o| !o.door) {
        out.push(window_front(window, DRESS_DEPTH));
        if window.sill < TALL_SILL {
            out.push(window_front(window, WINDOW_DEPTH));
        }
    }
    out
}

/// The door keep-outs and ways of `room`'s floor, as squares and quads.
fn ways(furnished: &FurnishedRoom) -> Vec<[DVec2; 4]> {
    let mut out: Vec<[DVec2; 4]> = furnished
        .keep_out
        .iter()
        .map(|q| q.map(DVec2::from_array))
        .collect();
    for approach in &furnished.approach {
        let at = DVec2::new(approach[0], approach[2]);
        out.push(rect(at, DVec2::X, DVec2::splat(WAY_RADIUS)));
    }
    out
}

/// Every quad of `room`'s floor kept clear of floor things but the floor before its windows,
/// which a thing lower than the sill may stand on.
fn blocked_but_windows(furnished: &FurnishedRoom, pieces: &[Piece]) -> Vec<[DVec2; 4]> {
    let mut out: Vec<[DVec2; 4]> = Vec::new();
    for piece in pieces {
        out.push(grown(&piece.quad, PIECE_GAP));
        // The floor in front of it: between its two front corners, the corners farthest
        // along its facing.
        let mut corners = piece.quad;
        corners.sort_by(|a, b| b.dot(piece.front).total_cmp(&a.dot(piece.front)));
        let middle = (corners[0] + corners[1]) * 0.5;
        let width = corners[0].distance(corners[1]);
        let u = piece.front.perp();
        out.push(rect(
            middle + piece.front * (APRON * 0.5),
            u,
            DVec2::new(width * 0.5 + PIECE_GAP, APRON * 0.5),
        ));
    }
    out.extend(ways(furnished));
    out
}

/// The floor `depth` deep in front of a window, past its jambs.
fn window_front(window: &ashlar::furnish::RoomOpening, depth: f64) -> [DVec2; 4] {
    let inward = DVec2::from_array(window.inward).normalize_or(DVec2::Y);
    rect(
        DVec2::from_array(window.at) + inward * (depth * 0.5),
        -inward.perp(),
        DVec2::new(window.width * 0.5 + WINDOW_SIDE, depth * 0.5),
    )
}

/// Whether an opening lies on `line`, and where along it.
fn on_line(opening: &ashlar::furnish::RoomOpening, line: &Line) -> Option<f64> {
    let at = DVec2::from_array(opening.at);
    let local = line.local(at);
    let inward = DVec2::from_array(opening.inward).normalize_or_zero();
    (local.y.abs() < 0.05
        && local.x > -0.05
        && local.x < line.length + 0.05
        && inward.dot(line.inward) > 0.9)
        .then_some(local.x)
}

/// The free spans of floor `depth` deep along every wall of a room.
fn floor_spans(room: &FurnishRoom, blocked: &[[DVec2; 4]], depth: f64) -> Vec<Span> {
    let ring: Vec<DVec2> = room.ring.iter().copied().map(DVec2::from_array).collect();
    let mut spans = Vec::new();
    for (wall, line) in indexed_lines(&ring) {
        let mut free = vec![[0.0, line.length]];
        for door in room.openings.iter().filter(|o| o.door) {
            if let Some(s) = on_line(door, &line) {
                cut(
                    &mut free,
                    [
                        s - door.width * 0.5 - DOOR_SIDE,
                        s + door.width * 0.5 + DOOR_SIDE,
                    ],
                );
            }
        }
        for quad in blocked {
            if let Some(range) = line.shadow(quad, depth) {
                cut(&mut free, range);
            }
        }
        for [s0, s1] in free {
            if s1 - s0 >= MIN_SPAN {
                spans.push(Span {
                    wall,
                    pose: line.pose(f64::midpoint(s0, s1), room.floor),
                    length: s1 - s0,
                    depth,
                    under: 0.0,
                });
            }
        }
    }
    spans
}

/// The free right-angled corners of a room, each `size` along and `depth` deep from the wall
/// that leaves the corner.
fn corners(room: &FurnishRoom, blocked: &[[DVec2; 4]], size: f64, depth: f64) -> Vec<Span> {
    let ring: Vec<DVec2> = room.ring.iter().copied().map(DVec2::from_array).collect();
    let lines = indexed_lines(&ring);
    let n = lines.len();
    let mut out = Vec::new();
    for k in 0..n {
        let ((_, into), (wall, out_of)) = (lines[k], lines[(k + 1) % n]);
        // Square, and turning into the room: a convex right angle.
        let square = into.along.dot(out_of.along).abs() < 1f64.to_radians().sin();
        let convex = out_of.along.dot(into.inward) > 0.0;
        if !(square && convex) || into.length < size || out_of.length < size.max(depth) {
            continue;
        }
        let quad = out_of.quad([0.0, size], depth);
        let doors = room.openings.iter().filter(|o| o.door).any(|door| {
            let near = |line: &Line, range: [f64; 2]| {
                on_line(door, line).is_some_and(|s| {
                    s + door.width * 0.5 + DOOR_SIDE > range[0]
                        && s - door.width * 0.5 - DOOR_SIDE < range[1]
                })
            };
            near(&out_of, [0.0, size]) || near(&into, [into.length - depth, into.length])
        });
        if doors || blocked.iter().any(|b| quads_overlap(&quad, b)) {
            continue;
        }
        out.push(Span {
            wall,
            pose: out_of.pose(size * 0.5, room.floor),
            length: size,
            depth,
            under: 0.0,
        });
    }
    out
}

/// The free floor of one furnished room. A span runs along each wall edge of the room's ring,
/// less each door's width and 0.3 m either side, less what `blocked` holds there. `taken` adds
/// quads already used (earlier floor placements).
///
/// The spans are 0.6 m deep. A piece of furniture is kept clear by 5 cm all round and by
/// 0.45 m in front, its apron; a piece lower than 5 cm (a rug) is not kept clear at all.
#[must_use]
pub fn floor_plan(
    room: &FurnishRoom,
    furnished: &FurnishedRoom,
    parts: &[Part],
    taken: &[[[f64; 2]; 4]],
) -> FloorPlan {
    let pieces = pieces(room, furnished, parts);
    let mut blocked = blocked(room, furnished, &pieces);
    blocked.extend(taken.iter().map(|q| q.map(DVec2::from_array)));
    FloorPlan {
        spans: floor_spans(room, &blocked, PLAN_DEPTH),
        corners: corners(room, &blocked, CORNER, CORNER),
        blocked: blocked.iter().map(|q| q.map(|p| p.to_array())).collect(),
    }
}

/// Refuse a dressing whose density or tidiness is outside `0..=1`.
pub(crate) fn check_dressing(dressing: &Dressing) -> Result<(), ValidationError> {
    for (name, value) in [
        ("density", dressing.density),
        ("tidiness", dressing.tidiness),
    ] {
        if !(value.is_finite() && (0.0..=1.0).contains(&value)) {
            return Err(refused(
                &format!("dressing.{name}"),
                format!("{name} is within 0..=1, not {value}"),
            ));
        }
    }
    Ok(())
}

/// Refuse a rule list with an id twice, a bad id, a bad chance or an arrangement the kit
/// cannot make, each at `{at}[{id}]`.
pub(crate) fn check_rules<'r>(
    rules: impl IntoIterator<Item = (&'r str, f64, &'r Arrangement)>,
    kit: &Kit,
    at: &str,
) -> Result<(), ValidationError> {
    let mut ids = BTreeSet::new();
    for (id, chance, arrangement) in rules {
        let path = format!("{at}[{id}]");
        if !ids.insert(id) {
            return Err(refused(&path, "a rule id is used twice".into()));
        }
        ThingId::new(id).check(&format!("{path}.id"))?;
        if !(chance.is_finite() && (0.0..=1.0).contains(&chance)) {
            return Err(refused(
                &format!("{path}.chance"),
                format!("a chance is within 0..=1, not {chance}"),
            ));
        }
        check_arrangement(arrangement, kit, &format!("{path}.arrangement"))?;
    }
    Ok(())
}

/// The room kind of a furnishing room.
fn kind_of(room: &FurnishRoom) -> RoomKind {
    room.kind
}

/// What one rule put down on one surface, kept or not.
pub(crate) struct Put {
    pub(crate) placement: Placement,
    pub(crate) quad: [DVec2; 4],
    /// Lowest and highest point, building frame.
    pub(crate) heights: [f64; 2],
}

/// The arrangement on `surface` at `frame`, keeping off `blocked`, with every thing's
/// footprint inside the room and `keep` agreeing; the things kept.
#[allow(
    clippy::too_many_arguments,
    reason = "one surface of one rule in one room, and what it must keep off"
)]
pub(crate) fn on_strip(
    arrangement: &Arrangement,
    frame: Pose,
    surface: &SocketSurface,
    blocked: &[[DVec2; 4]],
    ring: &[DVec2],
    kit: &Kit,
    dressing: &Dressing,
    rng: &mut SplitMix64,
    keep: &dyn Fn(&[DVec2; 4], [f64; 2]) -> bool,
    make: &dyn Fn(crate::arrange::Arranged, Pose) -> Option<Placement>,
) -> Result<Vec<Put>, ValidationError> {
    let to_surface = frame.inverse();
    let local = |p: DVec2| {
        let q = to_surface.transform_point(DVec3::new(p.x, frame.translation.y, p.y));
        [q.x, q.z]
    };
    let around = Around {
        taken: blocked.iter().map(|q| q.map(local)).collect(),
        ..Around::default()
    };
    let arranged = arrange_around(
        &thinned(arrangement, dressing.density),
        surface,
        &around,
        kit,
        dressing.tidiness,
        rng,
    )?;
    let mut kept = Vec::new();
    for item in arranged {
        let Some(family) = kit.get(&item.role) else {
            continue;
        };
        let footprint = family.footprint(&item.request);
        let pose = frame.compose(item.pose);
        let corners = footprint_corners(footprint, pose);
        let in_room = corners
            .iter()
            .all(|c| outside(ring, DVec2::new(c.x, c.z)) <= RING_SLACK);
        let heights = corners
            .iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], c| {
                [lo.min(c.y), hi.max(c.y)]
            });
        let quad = plan_quad(footprint, pose);
        if !in_room || blocked.iter().any(|b| quads_overlap(&quad, b)) || !keep(&quad, heights) {
            continue;
        }
        if let Some(placement) = make(item, pose) {
            kept.push(Put {
                placement,
                quad,
                heights,
            });
        }
    }
    Ok(kept)
}

/// The most any thing an arrangement may put down stands over its surface, metres: the
/// tallest of its roles' variants as the kit asks for them, times its layers for a pile.
fn tallest(arrangement: &Arrangement, kit: &Kit) -> f64 {
    let (layers, rest) = match arrangement {
        Arrangement::Pile { layers, .. } => (f64::from(*layers), Some(crate::family::FLAT)),
        Arrangement::Stack { count, .. } => (f64::from(count[1]), Some(crate::family::FLAT)),
        _ => (1.0, None),
    };
    crate::arrange::roles(arrangement)
        .into_iter()
        .filter_map(|role| {
            let family = kit.get(role)?;
            let tallest = (0..u64::from(family.variants().max(1)))
                .map(|seed| {
                    let mut request = crate::family::ThingRequest::seeded(seed);
                    if let Some(params) = kit.params_of(role) {
                        request.params.clone_from(params);
                    }
                    if let Some(rest) = rest
                        && family
                            .states()
                            .iter()
                            .any(|spec| spec.name == crate::family::REST)
                    {
                        request
                            .state
                            .insert(crate::family::REST.to_owned(), rest.to_owned());
                    }
                    family.footprint(&request)[1]
                })
                .fold(0.0, f64::max);
            Some(tallest)
        })
        .fold(0.0, f64::max)
        * layers
}

/// `items` in an order drawn from `rng`.
pub(crate) fn shuffled<T>(mut items: Vec<T>, rng: &mut SplitMix64) -> Vec<T> {
    for k in (1..items.len()).rev() {
        let j = usize::try_from(rng.next_u64() % (k as u64 + 1)).unwrap_or(0);
        items.swap(k, j);
    }
    items
}

/// Dress the free floor by rule, rule order then room order. A rule's stream is seeded by
/// `dressing.seed` and `{room}/floor/{rule}`; ids are `{room}/floor/{rule}#{k}`, `room` the
/// room id (`s0-kitchen`). Every thing is set on the room's floor, `room` named, `host` and
/// `socket` `None`. A thing that would stand in `blocked` or past a span is left out, never
/// shrunk. No rule runs in a `RoomKind::Stair` room.
///
/// A rule dresses one strip a room: the free spans at its depth for [`Anchor::Wall`], the free
/// corners for [`Anchor::Corner`], the floor beside each named item for [`Anchor::Beside`],
/// tried in an order drawn from its stream until one keeps a thing. Things in `already`
/// that stand on a room's floor, and what earlier rules put there, are kept off. A thing
/// taller than a window's sill is kept 0.5 m off the window.
///
/// # Errors
///
/// As `dress`: a bad dressing, a rule id twice, a chance outside `0..=1`, an arrangement
/// `arrange` refuses, an id that does not check; at `rules[{id}].depth`, a depth that is not
/// finite and positive.
#[allow(
    clippy::too_many_lines,
    reason = "checks the rules, then walks rule and room, anchor by anchor"
)]
pub fn dress_floors(
    rooms: &[FurnishRoom],
    furnished: &Furnished,
    rules: &[FloorRule],
    kit: &Kit,
    dressing: &Dressing,
    already: &[Placement],
) -> Result<Vec<Placement>, ValidationError> {
    check_dressing(dressing)?;
    check_rules(
        rules
            .iter()
            .map(|r| (r.id.as_str(), r.chance, &r.arrangement)),
        kit,
        "rules",
    )?;
    for rule in rules {
        let finite = |v: f64| v.is_finite() && v >= 0.0;
        let anchored = match &rule.anchor {
            Anchor::Wall { min } => finite(*min),
            Anchor::Corner => true,
            Anchor::Beside { gap, item, .. } => finite(*gap) && !item.is_empty(),
            Anchor::Under { item, front } => {
                front.is_finite() && (0.0..=1.0).contains(front) && !item.is_empty()
            }
        };
        if !(rule.depth.is_finite() && rule.depth > 0.0 && anchored) {
            return Err(refused(
                &format!("rules[{}].depth", rule.id),
                "a floor rule's depth is finite and positive, and its anchor's lengths finite \
                 and not negative"
                    .into(),
            ));
        }
    }
    let mut taken: BTreeMap<&str, Vec<[DVec2; 4]>> = BTreeMap::new();
    for room in rooms {
        let mine = taken.entry(room.id.as_str()).or_default();
        for placement in already {
            if placement.room.as_deref() != Some(room.id.as_str())
                || (placement.pose.translation.y - room.floor).abs() > ON_FLOOR
            {
                continue;
            }
            if let Some(family) = kit.get(&placement.family) {
                mine.push(plan_quad(
                    family.footprint(&placement.request),
                    placement.pose,
                ));
            }
        }
    }
    let mut placements = Vec::new();
    for rule in rules {
        for room in rooms {
            let kind = kind_of(room);
            if kind == RoomKind::Stair || (!rule.rooms.is_empty() && !rule.rooms.contains(&kind)) {
                continue;
            }
            let Some(fr) = furnished.rooms.iter().find(|r| r.id == room.id) else {
                continue;
            };
            let prefix = ThingId::new(format!("{}/floor/{}", room.id, rule.id));
            let mut rng = prefix.stream(dressing.seed);
            if !rng.chance(rule.chance * dressing.density) {
                continue;
            }
            let ring: Vec<DVec2> = room.ring.iter().copied().map(DVec2::from_array).collect();
            let pieces = pieces(room, fr, &furnished.parts);
            let earlier = taken.get(room.id.as_str()).into_iter().flatten().copied();
            // A rule whose things all stand lower than the room's sills may stand them under a
            // window; the others keep off the floor before it.
            let sill = room
                .openings
                .iter()
                .filter(|o| !o.door)
                .map(|o| o.sill)
                .fold(f64::INFINITY, f64::min);
            let mut blocked = match &rule.anchor {
                Anchor::Under { item, .. } => {
                    let mut out = ways(fr);
                    out.extend(
                        pieces
                            .iter()
                            .filter(|piece| &piece.item != item)
                            .map(|piece| grown(&piece.quad, PIECE_GAP)),
                    );
                    out.extend(flat_pieces(room, fr, &furnished.parts));
                    out
                }
                _ if tallest(&rule.arrangement, kit) <= sill - UNDER_SILL => {
                    blocked_but_windows(fr, &pieces)
                }
                _ => blocked(room, fr, &pieces),
            };
            blocked.extend(earlier);
            let surfaces: Vec<(Pose, SocketSurface)> = match &rule.anchor {
                Anchor::Wall { min } => {
                    let spans = floor_spans(room, &blocked, rule.depth)
                        .into_iter()
                        .filter(|span| span.length >= *min)
                        .map(|span| span.surface(None))
                        .collect();
                    shuffled(spans, &mut rng)
                }
                Anchor::Corner => {
                    let size = rule.depth.clamp(MIN_CORNER, CORNER);
                    let corners = corners(room, &blocked, size, rule.depth)
                        .into_iter()
                        .map(|span| span.surface(None))
                        .collect();
                    shuffled(corners, &mut rng)
                }
                Anchor::Beside { item, side, gap } => {
                    let mut out = Vec::new();
                    for piece in pieces.iter().filter(|p| &p.item == item) {
                        let sides: Vec<f64> = match side {
                            Side2::Left => vec![-1.0],
                            Side2::Right => vec![1.0],
                            Side2::Either if rng.chance(0.5) => vec![-1.0, 1.0],
                            Side2::Either => vec![1.0, -1.0],
                        };
                        // The piece's back edge: its two corners least along its facing.
                        let mut corners = piece.quad;
                        corners.sort_by(|a, b| a.dot(piece.front).total_cmp(&b.dot(piece.front)));
                        let back = (corners[0] + corners[1]) * 0.5;
                        let width = corners[0].distance(corners[1]);
                        let right = -piece.front.perp();
                        for sign in sides {
                            let middle = back
                                + right * (sign * (width * 0.5 + gap + rule.depth * 0.5))
                                + piece.front * (rule.depth * 0.5);
                            let frame = Pose {
                                translation: DVec3::new(middle.x, room.floor, middle.y),
                                rotation: facing(piece.front),
                            };
                            out.push((frame, SocketSurface::new([rule.depth, rule.depth])));
                        }
                    }
                    out
                }
                Anchor::Under { item, front } => pieces
                    .iter()
                    .filter(|p| &p.item == item)
                    .map(|piece| {
                        let centre = piece.quad.iter().sum::<DVec2>() * 0.25;
                        let across = -piece.front.perp();
                        let extent = |axis: DVec2| {
                            piece
                                .quad
                                .iter()
                                .map(|p| (*p - centre).dot(axis).abs())
                                .fold(0.0, f64::max)
                                * 2.0
                        };
                        let (width, deep) = (extent(across), extent(piece.front));
                        let middle = centre + piece.front * (front * deep * 0.5);
                        let frame = Pose {
                            translation: DVec3::new(middle.x, room.floor, middle.y),
                            rotation: facing(piece.front),
                        };
                        let size = [width + 2.0 * rule.depth, deep + 2.0 * rule.depth];
                        (frame, SocketSurface::new(size))
                    })
                    .collect(),
            };
            let flat_only = matches!(rule.anchor, Anchor::Under { .. });
            let windows: Vec<(&ashlar::furnish::RoomOpening, [DVec2; 4])> = room
                .openings
                .iter()
                .filter(|o| !o.door)
                .map(|w| (w, window_front(w, WINDOW_DEPTH)))
                .collect();
            let floor = room.floor;
            let keep = |quad: &[DVec2; 4], heights: [f64; 2]| {
                if flat_only {
                    return heights[1] - floor < FLAT;
                }
                windows.iter().all(|(window, front)| {
                    heights[1] - floor <= window.sill - UNDER_SILL || !quads_overlap(quad, front)
                })
            };
            for (frame, surface) in surfaces {
                let make = |item: crate::arrange::Arranged, pose: Pose| {
                    let family = kit.get(&item.role)?;
                    Some(Placement {
                        id: ThingId::new(format!("{}#{}", prefix.as_str(), item.index)),
                        family: family.id().to_owned(),
                        request: item.request,
                        look: item.look,
                        pose,
                        room: Some(room.id.clone()),
                        host: None,
                        socket: None,
                        source: Source::Rule(rule.id.clone()),
                    })
                };
                let kept = on_strip(
                    &rule.arrangement,
                    frame,
                    &surface,
                    &blocked,
                    &ring,
                    kit,
                    dressing,
                    &mut rng,
                    &keep,
                    &make,
                )?;
                if kept.is_empty() {
                    continue;
                }
                let mine = taken.entry(room.id.as_str()).or_default();
                for put in kept {
                    put.placement
                        .id
                        .check(&format!("things[{}].id", put.placement.id))?;
                    mine.push(put.quad);
                    placements.push(put.placement);
                }
                break;
            }
        }
    }
    Ok(placements)
}

/// A rule for the boards under a room's windows: a crock, a jug, a bottle on the sill.
#[derive(Clone, Debug, PartialEq)]
pub struct SillRule {
    /// Unique among the sill rules: `kitchen-sill`.
    pub id: String,
    /// Room kinds; empty is any but a stair.
    pub rooms: Vec<RoomKind>,
    /// How its things stand on the board.
    pub arrangement: Arrangement,
    /// The chance each window is dressed, before `density`.
    pub chance: f64,
}

/// How far a window's stool stands over its sill, metres: a 30 mm board set 2 mm up.
pub const STOOL_TOP: f64 = 0.032;
/// How far in from the room line a sill thing keeps, metres: off the frame.
const SILL_BACK: f64 = 0.015;
/// How deep a stool's board is that a sill thing may stand on, metres from the room line: the
/// board reaches 0.14 m in.
const SILL_DEPTH: f64 = 0.12;
/// How far in from each jamb a sill thing keeps, metres: clear of the curtains.
const SILL_SIDE: f64 = 0.15;

/// Dress the stools under the windows by rule: each window of a room a rule names is a
/// surface on its stool, [`STOOL_TOP`] over the sill, 0.12 m deep from 15 mm in off the room
/// line and as wide as the opening less 0.15 m at each jamb, clear of the curtains. A window is
/// dressed at `rule.chance x density`; ids are `{room}/sill-{n}/{rule}#{k}`, `n` the window's
/// place among the room's windows, with `room` named and no host. A later rule keeps off what
/// an earlier one stood on the same sill.
///
/// The windows are taken to have a stool, as the village's houses' do; a room's
/// [`FurnishRoom`] does not say.
///
/// # Errors
///
/// As `dress_floors`.
pub fn dress_sills(
    rooms: &[FurnishRoom],
    rules: &[SillRule],
    kit: &Kit,
    dressing: &Dressing,
) -> Result<Vec<Placement>, ValidationError> {
    check_dressing(dressing)?;
    check_rules(
        rules
            .iter()
            .map(|r| (r.id.as_str(), r.chance, &r.arrangement)),
        kit,
        "rules",
    )?;
    let mut taken: BTreeMap<String, Vec<[[f64; 2]; 4]>> = BTreeMap::new();
    let mut placements = Vec::new();
    for rule in rules {
        for room in rooms {
            let kind = kind_of(room);
            if kind == RoomKind::Stair || (!rule.rooms.is_empty() && !rule.rooms.contains(&kind)) {
                continue;
            }
            let windows = room.openings.iter().filter(|o| !o.door);
            for (n, window) in windows.enumerate() {
                let width = window.width - 2.0 * SILL_SIDE;
                if width < MIN_SPAN * 0.5 {
                    continue;
                }
                let sill = format!("{}/sill-{n}", room.id);
                let prefix = ThingId::new(format!("{sill}/{}", rule.id));
                let mut rng = prefix.stream(dressing.seed);
                if !rng.chance(rule.chance * dressing.density) {
                    continue;
                }
                let inward = DVec2::from_array(window.inward).normalize_or(DVec2::Y);
                let middle = DVec2::from_array(window.at) + inward * (SILL_BACK + SILL_DEPTH * 0.5);
                let frame = Pose {
                    translation: DVec3::new(
                        middle.x,
                        room.floor + window.sill + STOOL_TOP,
                        middle.y,
                    ),
                    rotation: facing(inward),
                };
                let surface = SocketSurface::new([width, SILL_DEPTH])
                    .clear((window.head - window.sill - STOOL_TOP - 0.05).max(0.05));
                let around = Around {
                    taken: taken.get(&sill).cloned().unwrap_or_default(),
                    ..Around::default()
                };
                let arranged = arrange_around(
                    &thinned(&rule.arrangement, dressing.density),
                    &surface,
                    &around,
                    kit,
                    dressing.tidiness,
                    &mut rng,
                )?;
                for item in arranged {
                    let Some(family) = kit.get(&item.role) else {
                        continue;
                    };
                    taken.entry(sill.clone()).or_default().push(
                        plan_quad(family.footprint(&item.request), item.pose).map(|p| p.to_array()),
                    );
                    let placement = Placement {
                        id: ThingId::new(format!("{}#{}", prefix.as_str(), item.index)),
                        family: family.id().to_owned(),
                        request: item.request,
                        look: item.look,
                        pose: frame.compose(item.pose),
                        room: Some(room.id.clone()),
                        host: None,
                        socket: None,
                        source: Source::Rule(rule.id.clone()),
                    };
                    placement
                        .id
                        .check(&format!("things[{}].id", placement.id))?;
                    placements.push(placement);
                }
            }
        }
    }
    Ok(placements)
}

/// A thing in a room as a wall rule sees it: its plan quad and its heights over the floor.
struct Standing {
    quad: [DVec2; 4],
    heights: [f64; 2],
}

/// Dress free wall by rule: a span of bare wall (or over furniture lower than `Over::Low`), less
/// every window and door opening from 0.1 m under its sill to 0.1 m over its head, made a
/// surface at a base height drawn in `rule.base`. Ids are `{room}/wall/{rule}#{k}`.
///
/// The base is drawn once a room, and lowered so the band stops 5 cm under the ceiling; a room
/// too low for the band at the rule's lowest base is skipped. A span is cut where an opening on its wall reaches into the
/// band from 0.1 m past each jamb, where anything in `already` or an earlier rule's thing
/// reaches into the band in front of it, and where a piece of furniture or a floor thing
/// stands in front of it that `over` does not allow. A rule dresses one span a room, tried
/// in an order drawn from its stream until one keeps a thing.
///
/// # Errors
///
/// As `dress_floors`; at `rules[{id}].base`, a base, band or depth out of order or not finite
/// and positive.
#[allow(
    clippy::too_many_lines,
    reason = "checks the rules, then walks rule, room and wall, cutting each span"
)]
pub fn dress_walls(
    rooms: &[FurnishRoom],
    furnished: &Furnished,
    rules: &[WallRule],
    kit: &Kit,
    dressing: &Dressing,
    already: &[Placement],
) -> Result<Vec<Placement>, ValidationError> {
    check_dressing(dressing)?;
    check_rules(
        rules
            .iter()
            .map(|r| (r.id.as_str(), r.chance, &r.arrangement)),
        kit,
        "rules",
    )?;
    for rule in rules {
        let [lo, hi] = rule.base;
        let low = match rule.over {
            Over::Bare => true,
            Over::Low(h) => h.is_finite() && h >= 0.0,
        };
        if !(lo.is_finite()
            && hi.is_finite()
            && lo >= 0.0
            && lo <= hi
            && rule.band.is_finite()
            && rule.band > 0.0
            && rule.depth.is_finite()
            && rule.depth > 0.0
            && low)
        {
            return Err(refused(
                &format!("rules[{}].base", rule.id),
                "a wall rule's base runs lowest to highest, not under the floor, and its band \
                 and depth are finite and positive"
                    .into(),
            ));
        }
    }
    let standing_of = |placement: &Placement, floor: f64| {
        let family = kit.get(&placement.family)?;
        let footprint = family.footprint(&placement.request);
        let corners = footprint_corners(footprint, placement.pose);
        let heights = corners
            .iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], c| {
                [lo.min(c.y - floor), hi.max(c.y - floor)]
            });
        Some(Standing {
            quad: plan_quad(footprint, placement.pose),
            heights,
        })
    };
    let mut standing: BTreeMap<&str, Vec<Standing>> = BTreeMap::new();
    for room in rooms {
        let mine = standing.entry(room.id.as_str()).or_default();
        mine.extend(
            already
                .iter()
                .filter(|p| p.room.as_deref() == Some(room.id.as_str()))
                .filter_map(|p| standing_of(p, room.floor)),
        );
    }
    let mut placements = Vec::new();
    for rule in rules {
        for room in rooms {
            let kind = kind_of(room);
            if kind == RoomKind::Stair || (!rule.rooms.is_empty() && !rule.rooms.contains(&kind)) {
                continue;
            }
            let Some(fr) = furnished.rooms.iter().find(|r| r.id == room.id) else {
                continue;
            };
            let prefix = ThingId::new(format!("{}/wall/{}", room.id, rule.id));
            let mut rng = prefix.stream(dressing.seed);
            if !rng.chance(rule.chance * dressing.density) {
                continue;
            }
            // The band stops 5 cm under the ceiling: lowered to fit, or the rule skips a room
            // too low for it.
            let mut base = rng.range(rule.base[0], rule.base[1]);
            let ceiling = room.height - CEILING_GAP;
            if base + rule.band > ceiling {
                base = ceiling - rule.band;
                if base < rule.base[0] {
                    continue;
                }
            }
            let band = [base, base + rule.band];
            let ring: Vec<DVec2> = room.ring.iter().copied().map(DVec2::from_array).collect();
            let pieces = pieces(room, fr, &furnished.parts);
            let things = standing
                .get(room.id.as_str())
                .map_or(&[][..], Vec::as_slice);
            let mut spans = Vec::new();
            for (wall, line) in indexed_lines(&ring) {
                let mut free = vec![[0.0, line.length]];
                for opening in &room.openings {
                    let Some(s) = on_line(opening, &line) else {
                        continue;
                    };
                    let (bottom, top) = if opening.door {
                        (0.0, opening.head)
                    } else {
                        (opening.sill, opening.head)
                    };
                    if band[1] > bottom - OPENING_BAND && band[0] < top + OPENING_BAND {
                        let half = opening.width * 0.5 + OPENING_BAND;
                        cut(&mut free, [s - half, s + half]);
                    }
                }
                let mut under: f64 = 0.0;
                for piece in &pieces {
                    let Some(range) = line.shadow(&piece.quad, rule.depth + IN_FRONT) else {
                        continue;
                    };
                    let allowed = match rule.over {
                        Over::Bare => false,
                        Over::Low(h) => piece.top < h && piece.top < band[0],
                    };
                    if allowed {
                        under = under.max(piece.top);
                    } else {
                        cut(&mut free, range);
                    }
                }
                for thing in things {
                    let Some(range) = line.shadow(&thing.quad, rule.depth + IN_FRONT) else {
                        continue;
                    };
                    let in_band = thing.heights[1] > band[0] && thing.heights[0] < band[1];
                    let on_floor = thing.heights[0] < ON_FLOOR;
                    let allowed = !in_band
                        && match rule.over {
                            Over::Bare => !on_floor,
                            Over::Low(h) => !on_floor || thing.heights[1] < h,
                        };
                    if !allowed {
                        cut(&mut free, range);
                    }
                }
                for [s0, s1] in free {
                    if s1 - s0 >= MIN_SPAN {
                        spans.push(Span {
                            wall,
                            pose: line.pose(f64::midpoint(s0, s1), room.floor + base),
                            length: s1 - s0,
                            depth: rule.depth,
                            under,
                        });
                    }
                }
            }
            let surfaces: Vec<(Pose, SocketSurface)> = spans
                .into_iter()
                .map(|span| span.surface(Some(rule.band)))
                .collect();
            let surfaces = shuffled(surfaces, &mut rng);
            for (frame, surface) in surfaces {
                let make = |item: crate::arrange::Arranged, pose: Pose| {
                    let family = kit.get(&item.role)?;
                    Some(Placement {
                        id: ThingId::new(format!("{}#{}", prefix.as_str(), item.index)),
                        family: family.id().to_owned(),
                        request: item.request,
                        look: item.look,
                        pose,
                        room: Some(room.id.clone()),
                        host: None,
                        socket: None,
                        source: Source::Rule(rule.id.clone()),
                    })
                };
                let kept = on_strip(
                    &rule.arrangement,
                    frame,
                    &surface,
                    &[],
                    &ring,
                    kit,
                    dressing,
                    &mut rng,
                    &|_, _| true,
                    &make,
                )?;
                if kept.is_empty() {
                    continue;
                }
                let floor = room.floor;
                let mine = standing.entry(room.id.as_str()).or_default();
                for put in kept {
                    put.placement
                        .id
                        .check(&format!("things[{}].id", put.placement.id))?;
                    mine.push(Standing {
                        quad: put.quad,
                        heights: put.heights.map(|h| h - floor),
                    });
                    placements.push(put.placement);
                }
                break;
            }
        }
    }
    Ok(placements)
}

/// Dress the surfaces and hooks of placed things: every placement in `placements` whose family's
/// kind a rule names, at each socket it names (`Family::surfaces`, or the hooks for `Hang`).
/// Ids are `{host id}/{socket}/{rule}#{k}`; `host` is the host placement's id, `socket` its
/// socket, `room` the host's. Contents of contents are dressed too, to a depth of two.
///
/// A rule at one socket draws from a stream seeded by `dressing.seed` and the path of its ids,
/// and a later rule at the same socket keeps off what an earlier one put there. A hung
/// thing's id names its hooks by their prefix less its dash (`…/peg/pegs-cloaks#0`), and its
/// `socket` the hook it hangs from. A rule with rooms dresses only hosts in a room of those
/// kinds, by [`RoomKind::from_id`].
///
/// # Errors
///
/// As `dress_floors`.
pub fn dress_contents(
    placements: &[Placement],
    rules: &[ContentRule],
    kit: &Kit,
    dressing: &Dressing,
) -> Result<Vec<Placement>, ValidationError> {
    check_dressing(dressing)?;
    check_rules(
        rules
            .iter()
            .map(|r| (r.id.as_str(), r.chance, &r.arrangement)),
        kit,
        "rules",
    )?;
    for rule in rules {
        if rule.kind.trim().is_empty() || rule.socket.trim().is_empty() {
            return Err(refused(
                &format!("rules[{}]", rule.id),
                "a content rule names a kind and a socket".into(),
            ));
        }
    }
    let mut out: Vec<Placement> = Vec::new();
    let mut hosts: Vec<Placement> = placements.to_vec();
    for _ in 0..CONTENT_DEPTH {
        let level = contents_of(&hosts, rules, kit, dressing)?;
        if level.is_empty() {
            break;
        }
        out.extend(level.iter().cloned());
        hosts = level;
    }
    Ok(out)
}

/// One level of contents: what the rules put on and in `hosts`.
#[allow(
    clippy::too_many_lines,
    reason = "a hang arm and a surface arm for each rule and host"
)]
fn contents_of(
    hosts: &[Placement],
    rules: &[ContentRule],
    kit: &Kit,
    dressing: &Dressing,
) -> Result<Vec<Placement>, ValidationError> {
    let mut taken: BTreeMap<(String, String), Vec<[[f64; 2]; 4]>> = BTreeMap::new();
    let mut out = Vec::new();
    for rule in rules {
        for host in hosts {
            let Some(family) = kit.get(&host.family) else {
                continue;
            };
            if family.kind() != rule.kind {
                continue;
            }
            if !rule.rooms.is_empty() {
                let kind = host.room.as_deref().map(RoomKind::from_id);
                if !kind.is_some_and(|kind| rule.rooms.contains(&kind)) {
                    continue;
                }
            }
            let placement = |item: crate::arrange::Arranged,
                             prefix: &ThingId,
                             pose: Pose,
                             socket: String|
             -> Option<Placement> {
                let family = kit.get(&item.role)?;
                Some(Placement {
                    id: ThingId::new(format!("{}#{}", prefix.as_str(), item.index)),
                    family: family.id().to_owned(),
                    request: item.request,
                    look: item.look,
                    pose,
                    room: host.room.clone(),
                    host: Some(host.id.as_str().to_owned()),
                    socket: Some(socket),
                    source: Source::Rule(rule.id.clone()),
                })
            };
            if is_hang(&rule.arrangement) {
                let Ok(thing) = family.make(&host.request) else {
                    continue;
                };
                let hooks = hook_frames(
                    thing.part.sockets.iter().map(|s| (s.id.as_str(), s.pose)),
                    &rule.socket,
                );
                if hooks.is_empty() {
                    continue;
                }
                let prefix = ThingId::new(format!(
                    "{}/{}/{}",
                    host.id,
                    hook_stem(&rule.socket),
                    rule.id
                ));
                let mut rng = prefix.stream(dressing.seed);
                if !rng.chance(rule.chance * dressing.density) {
                    continue;
                }
                for (socket, item) in
                    hung(&rule.arrangement, &hooks, kit, dressing.tidiness, &mut rng)?
                {
                    let pose = host.pose.compose(item.pose);
                    if let Some(p) = placement(item, &prefix, pose, socket) {
                        p.id.check(&format!("things[{}].id", p.id))?;
                        out.push(p);
                    }
                }
                continue;
            }
            for (socket, pose, surface) in family.surfaces(&host.request) {
                if !socket_matches(&rule.socket, &socket) {
                    continue;
                }
                let prefix = ThingId::new(format!("{}/{socket}/{}", host.id, rule.id));
                let mut rng = prefix.stream(dressing.seed);
                if !rng.chance(rule.chance * dressing.density) {
                    continue;
                }
                let key = (host.id.as_str().to_owned(), socket.clone());
                let around = Around {
                    taken: taken.get(&key).cloned().unwrap_or_default(),
                    ..Around::default()
                };
                let arranged = arrange_around(
                    &thinned(&rule.arrangement, dressing.density),
                    &surface,
                    &around,
                    kit,
                    dressing.tidiness,
                    &mut rng,
                )?;
                let world = host.pose.compose(pose);
                for item in arranged {
                    let Some(thing) = kit.get(&item.role) else {
                        continue;
                    };
                    if !takes(&surface, thing.kind()) {
                        continue;
                    }
                    let footprint = thing.footprint(&item.request);
                    taken
                        .entry(key.clone())
                        .or_default()
                        .push(plan_quad(footprint, item.pose).map(|p| p.to_array()));
                    let at = world.compose(item.pose);
                    if let Some(p) = placement(item, &prefix, at, socket.clone()) {
                        p.id.check(&format!("things[{}].id", p.id))?;
                        out.push(p);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Whether a walker of `radius` can still go between every two approach points of the room
/// and reach every door, with the furniture and every placement on this room's floor (base
/// within 0.05 m of the floor and taller than `step`) in the way. A flood over a 0.05 m grid
/// of the room ring shrunk by `radius`.
///
/// `parts` are the furnishing's parts, for each piece's height: a piece lower than `step` (a
/// rug) is walked over.
///
/// # Errors
///
/// At `rooms[{id}].walk`: the first pair of approach points the floor no longer joins, with the
/// placement ids nearest the cut, or an approach point a thing stands on.
#[allow(
    clippy::too_many_lines,
    reason = "gathers what is in the way, floods the grid, then names the cut"
)]
pub fn walkable(
    room: &FurnishRoom,
    furnished: &FurnishedRoom,
    parts: &[Part],
    placements: &[Placement],
    kit: &Kit,
    radius: f64,
    step: f64,
) -> Result<(), ValidationError> {
    let path = format!("rooms[{}].walk", room.id);
    let ring: Vec<DVec2> = room.ring.iter().copied().map(DVec2::from_array).collect();
    if ring.len() < 3 || furnished.approach.is_empty() {
        return Ok(());
    }
    let mut obstacles: Vec<[DVec2; 4]> = pieces(room, furnished, parts)
        .into_iter()
        .filter(|piece| piece.top > step)
        .map(|piece| piece.quad)
        .collect();
    let mut things: Vec<(&Placement, [DVec2; 4])> = Vec::new();
    for placement in placements {
        if placement.room.as_deref() != Some(room.id.as_str()) {
            continue;
        }
        let Some(family) = kit.get(&placement.family) else {
            continue;
        };
        let footprint = family.footprint(&placement.request);
        let corners = footprint_corners(footprint, placement.pose);
        let [lo, hi] = corners
            .iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], c| {
                [lo.min(c.y), hi.max(c.y)]
            });
        if (lo - room.floor).abs() > ON_FLOOR || hi - lo <= step {
            continue;
        }
        let quad = plan_quad(footprint, placement.pose);
        obstacles.push(quad);
        things.push((placement, quad));
    }
    let (lo, hi) = ring.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a room's size in 5 cm steps, clamped"
    )]
    let cells = |length: f64| ((length / WALK_GRID).ceil().clamp(0.0, 4000.0) as usize) + 1;
    let (nx, nz) = (cells(hi.x - lo.x), cells(hi.y - lo.y));
    #[allow(clippy::cast_precision_loss, reason = "a grid index under 4000")]
    let at = |i: usize, j: usize| lo + DVec2::new(i as f64, j as f64) * WALK_GRID;
    let free: Vec<bool> = (0..nx * nz)
        .map(|k| {
            let p = at(k % nx, k / nx);
            inside_by(&ring, p) >= radius && obstacles.iter().all(|q| quad_distance(q, p) >= radius)
        })
        .collect();
    // The free node nearest each approach point, within two grid steps.
    let snap = |p: DVec2| {
        let d = (p - lo) / WALK_GRID;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a grid index under 4000, rounded"
        )]
        let (ci, cj) = (d.x.round() as i64, d.y.round() as i64);
        let mut best: Option<(f64, usize)> = None;
        for di in -2..=2 {
            for dj in -2..=2 {
                let (i, j) = (ci + di, cj + dj);
                let (Ok(i), Ok(j)) = (usize::try_from(i), usize::try_from(j)) else {
                    continue;
                };
                if i >= nx || j >= nz || !free[j * nx + i] {
                    continue;
                }
                let distance = at(i, j).distance(p);
                if best.is_none_or(|(b, _)| distance < b) {
                    best = Some((distance, j * nx + i));
                }
            }
        }
        best.map(|(_, k)| k)
    };
    let approaches: Vec<DVec2> = furnished
        .approach
        .iter()
        .map(|a| DVec2::new(a[0], a[2]))
        .collect();
    let nearest = |a: DVec2, b: DVec2| {
        let mut near: Vec<(f64, &str)> = things
            .iter()
            .map(|(placement, quad)| {
                let distance = quad
                    .iter()
                    .map(|p| segment_distance(a, b, *p))
                    .fold(f64::INFINITY, f64::min);
                (distance, placement.id.as_str())
            })
            .collect();
        near.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(y.1)));
        near.into_iter()
            .take(3)
            .map(|(_, id)| id.to_owned())
            .collect::<Vec<_>>()
    };
    let nodes: Vec<Option<usize>> = approaches.iter().map(|p| snap(*p)).collect();
    for (k, node) in nodes.iter().enumerate() {
        if node.is_none() {
            return Err(refused(
                &path,
                format!(
                    "approach point {k} is covered; nearest: {:?}",
                    nearest(approaches[k], approaches[k])
                ),
            ));
        }
    }
    let Some(Some(start)) = nodes.first().copied() else {
        return Ok(());
    };
    let mut reached = vec![false; free.len()];
    let mut queue = std::collections::VecDeque::from([start]);
    reached[start] = true;
    while let Some(k) = queue.pop_front() {
        let (i, j) = (k % nx, k / nx);
        let mut visit = |i: usize, j: usize| {
            let n = j * nx + i;
            if free[n] && !reached[n] {
                reached[n] = true;
                queue.push_back(n);
            }
        };
        if i > 0 {
            visit(i - 1, j);
        }
        if i + 1 < nx {
            visit(i + 1, j);
        }
        if j > 0 {
            visit(i, j - 1);
        }
        if j + 1 < nz {
            visit(i, j + 1);
        }
    }
    for (k, node) in nodes.iter().enumerate().skip(1) {
        if node.is_some_and(|n| !reached[n]) {
            return Err(refused(
                &path,
                format!(
                    "the floor no longer joins approach points 0 and {k}; nearest the cut: {:?}",
                    nearest(approaches[0], approaches[k])
                ),
            ));
        }
    }
    Ok(())
}
