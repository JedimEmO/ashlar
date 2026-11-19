//! What a plan's openings carry besides their reveals: door leaves on
//! hinges, glazing bars, window stools, curtains and shutters, and the room
//! each needs beside its jambs.
//!
//! Everything here is in a wall part's frame: `x` runs along the wall from
//! its start, `y` up from the storey's floor, and `z0 .. z0 + t` is the
//! wall's thickness with `+Z` facing the front room. No face of a dress piece
//! lies in the plane of another piece's face; every offset below is chosen so
//! that two pieces either stand apart or bury one face inside the other.

use std::f64::consts::FRAC_PI_2;

use glam::DVec2;

use super::walls::{self, FaceEdge};
use super::{LeafStyle, RoomSpec, WallSeg};
use crate::{Axis, Geometry, Joint, Pose};

/// Gap round a leaf inside its reveal, at the jambs and the head.
const LEAF_GAP: f64 = 0.004;

/// Gap under a leaf, over the floor.
const LEAF_FLOOR_GAP: f64 = 0.006;

/// How far a leaf's swing face stands behind the wall face it swings past.
const LEAF_SET_BACK: f64 = 0.02;

/// Thickness of a leaf's body.
const LEAF_THICKNESS: f64 = 0.045;

/// Clearance an open leaf keeps from the wall it opens towards.
pub(super) const LEAF_CLEARANCE: f64 = 0.02;

/// Across and deep of one glazing bar.
const BAR: [f64; 2] = [0.025, 0.035];

/// Where the frame's inner edge stands in from the opening's edge.
const FRAME_INNER: f64 = 0.045;

/// How far a bar's end goes into the frame.
const BAR_INTO_FRAME: f64 = 0.005;

/// Smallest pane between bars, in metres.
pub(super) const MIN_CELL: f64 = 0.15;

/// How far a curtain rod reaches past each jamb.
pub(super) const CURTAIN_REACH: f64 = 0.13;

/// Gap between a jamb and the open shutter beside it.
const SHUTTER_GAP: f64 = 0.01;

/// Facade a shutter needs beside its jamb past its own width.
pub(super) const SHUTTER_SPARE: f64 = 0.06;

/// How far a stool reaches past each jamb, where the wall allows.
const STOOL_REACH: f64 = 0.05;

/// A leaf as validation settled it.
#[derive(Clone, Debug)]
pub(super) struct LeafPlan {
    /// `x` of the jamb that carries it.
    pub(super) hinge_x: f64,
    /// `+1` when the free edge lies at larger `x` than the hinge, else `-1`.
    pub(super) toward: f64,
    /// `z` of the wall face on the side it swings into.
    pub(super) face_z: f64,
    /// `+1` when it swings to `+Z`, the front room, else `-1`.
    pub(super) inward: f64,
    /// Open limit and spawned position, in radians, both `>= 0`.
    pub(super) open: f64,
    pub(super) initial: f64,
    pub(super) style: LeafStyle,
}

impl LeafPlan {
    /// A box in the leaf's own measures: `u` from the hinge jamb towards the
    /// free edge, `y` up, and `e` behind the wall face it swings past, so
    /// the leaf's body is `e` in `0.02 .. 0.065` and a negative `e` stands
    /// proud into the room.
    fn block(&self, u: [f64; 2], y: [f64; 2], e: [f64; 2]) -> Geometry {
        let xa = self.hinge_x + self.toward * u[0];
        let xb = self.hinge_x + self.toward * u[1];
        let za = self.face_z - self.inward * e[0];
        let zb = self.face_z - self.inward * e[1];
        let (x_lo, x_hi) = (xa.min(xb), xa.max(xb));
        let (z_lo, z_hi) = (za.min(zb), za.max(zb));
        Geometry::cuboid([x_hi - x_lo, y[1] - y[0], z_hi - z_lo])
            .placed(Pose::at([x_lo, y[0], z_lo]))
    }

    /// The joint the leaf hangs on: a hinge about `+Y` at the jamb on the
    /// face line, signed so that the open limit carries the free edge into
    /// the room, shutting portal `id` at zero.
    pub(super) fn joint(&self, id: &str) -> Joint {
        // A positive turn about Y carries the free edge, which lies along
        // `toward` x of the hinge, along `Y x (toward, 0, 0)`, which is
        // `-toward` on z.
        let sign = if -self.toward * self.inward > 0.0 {
            1.0
        } else {
            -1.0
        };
        let limits = if sign > 0.0 {
            [0.0, self.open]
        } else {
            [-self.open, 0.0]
        };
        Joint::hinge(
            id,
            Pose::at([self.hinge_x, 0.0, self.face_z]),
            Axis::Y,
            limits,
        )
        .closing(id)
        .starting_at(sign * self.initial)
    }

    /// The leaf's body and its ironmongery, for a doorway `width` wide and
    /// `height` high.
    pub(super) fn geometry(&self, width: f64, height: f64) -> (Geometry, Geometry) {
        let u = [LEAF_GAP, width - LEAF_GAP];
        let y = [LEAF_FLOOR_GAP, height - LEAF_GAP];
        let body = [LEAF_SET_BACK, LEAF_SET_BACK + LEAF_THICKNESS];
        let back = body[1];
        let free = u[1];
        match self.style {
            LeafStyle::Boarded => {
                let boards = if u[1] - u[0] >= 0.85 { 6 } else { 5 };
                let gap = 0.003;
                let board = (u[1] - u[0] - gap * f64::from(boards - 1)) / f64::from(boards);
                let mut solids: Vec<Geometry> = (0..boards)
                    .map(|k| {
                        let a = u[0] + f64::from(k) * (board + gap);
                        self.block([a, a + board], y, body)
                    })
                    .collect();
                // Ledges on the swing face, two millimetres into the boards
                // so they join them and share no face; clear of the handle.
                for y0 in [0.2, 1.25, height - 0.35] {
                    solids.push(self.block(
                        [u[0] + 0.05, free - 0.14],
                        [y0, y0 + 0.14],
                        [-0.01, body[0] + 0.002],
                    ));
                }
                let mut iron = Vec::new();
                // Strap hinges on the face away from the swing.
                for y0 in [0.2 + 0.07, height - 0.35 + 0.07] {
                    iron.push(self.block(
                        [0.01, (free * 0.7).max(0.2)],
                        [y0 - 0.0225, y0 + 0.0225],
                        [back - 0.002, back + 0.006],
                    ));
                }
                iron.extend(self.grips(free, body));
                (Geometry::union_all(solids), Geometry::union_all(iron))
            }
            LeafStyle::Panelled => {
                // One slab with four panels sunk 12 mm into each face: stiles,
                // muntin and top and middle rails 0.11 m, the bottom rail 0.18.
                let stile = 0.11;
                let panel_w = (u[1] - u[0] - 3.0 * stile) / 2.0;
                let panel_h = (y[1] - y[0] - 0.11 * 2.0 - 0.18) / 2.0;
                let mut cutters = Vec::new();
                for col in 0..2 {
                    let a = u[0] + stile + f64::from(col) * (panel_w + stile);
                    for row in 0..2 {
                        let b = y[0] + 0.18 + f64::from(row) * (panel_h + 0.11);
                        cutters.push(self.block(
                            [a, a + panel_w],
                            [b, b + panel_h],
                            [body[0] - 0.01, body[0] + 0.012],
                        ));
                        cutters.push(self.block(
                            [a, a + panel_w],
                            [b, b + panel_h],
                            [back - 0.012, back + 0.01],
                        ));
                    }
                }
                let slab = self
                    .block(u, y, body)
                    .subtract(Geometry::union_all(cutters));
                let mut iron = Vec::new();
                // A lever on a rosette on each face.
                for (face, out) in [(body[0], -1.0), (back, 1.0)] {
                    let e = |near: f64, far: f64| {
                        let (a, b) = (face + out * near, face + out * far);
                        [a.min(b), a.max(b)]
                    };
                    iron.push(self.block(
                        [free - 0.095, free - 0.055],
                        [0.94, 1.08],
                        e(-0.002, 0.008),
                    ));
                    iron.push(self.block(
                        [free - 0.085, free - 0.065],
                        [0.995, 1.025],
                        e(0.004, 0.055),
                    ));
                    iron.push(self.block([free - 0.2, free - 0.07], [1.0, 1.02], e(0.045, 0.06)));
                }
                (slab, Geometry::union_all(iron))
            }
        }
    }

    /// A plate and a grip on each face of a boarded leaf, by the free edge.
    fn grips(&self, free: f64, body: [f64; 2]) -> Vec<Geometry> {
        let mut iron = Vec::new();
        for (face, out) in [(body[0], -1.0), (body[1], 1.0)] {
            let e = |near: f64, far: f64| {
                let (a, b) = (face + out * near, face + out * far);
                [a.min(b), a.max(b)]
            };
            iron.push(self.block([free - 0.12, free - 0.07], [0.93, 1.13], e(-0.002, 0.008)));
            iron.push(self.block(
                [free - 0.103, free - 0.087],
                [0.965, 0.985],
                e(0.004, 0.034),
            ));
            iron.push(self.block(
                [free - 0.103, free - 0.087],
                [1.075, 1.095],
                e(0.004, 0.034),
            ));
            iron.push(self.block(
                [free - 0.105, free - 0.085],
                [0.955, 1.105],
                e(0.028, 0.042),
            ));
        }
        iron
    }
}

/// The bars of a window from `x0` to `x1` and `y0` to `y1`, centred on the
/// pane plane at `z_mid`, splitting it into `cells` panes across and up.
/// Each bar ends 5 mm into the frame; horizontal bars are a little shallower
/// than vertical ones, so where they cross no face lies on another.
pub(super) fn bars(
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    z_mid: f64,
    cells: [u32; 2],
) -> Vec<Geometry> {
    let [across, up] = cells;
    let mut solids = Vec::new();
    let span = |lo: f64, hi: f64, n: u32| {
        let inner = hi - lo - 2.0 * FRAME_INNER;
        (inner - BAR[0] * f64::from(n - 1)) / f64::from(n)
    };
    let cell_x = span(x0, x1, across);
    for i in 1..across {
        let left = x0 + FRAME_INNER + f64::from(i) * cell_x + f64::from(i - 1) * BAR[0];
        let half = BAR[1] * 0.5;
        solids.push(
            Geometry::cuboid([
                BAR[0],
                y1 - y0 - 2.0 * (FRAME_INNER - BAR_INTO_FRAME),
                BAR[1],
            ])
            .placed(Pose::at([
                left,
                y0 + FRAME_INNER - BAR_INTO_FRAME,
                z_mid - half,
            ])),
        );
    }
    let cell_y = span(y0, y1, up);
    for j in 1..up {
        let bottom = y0 + FRAME_INNER + f64::from(j) * cell_y + f64::from(j - 1) * BAR[0];
        let half = BAR[1] * 0.5 - 0.0015;
        solids.push(
            Geometry::cuboid([
                x1 - x0 - 2.0 * (FRAME_INNER - BAR_INTO_FRAME),
                BAR[0],
                2.0 * half,
            ])
            .placed(Pose::at([
                x0 + FRAME_INNER - BAR_INTO_FRAME,
                bottom,
                z_mid - half,
            ])),
        );
    }
    solids
}

/// The smallest pane `cells` leaves in a window `width` by `height`.
pub(super) fn smallest_cell(width: f64, height: f64, cells: [u32; 2]) -> f64 {
    let pane =
        |size: f64, n: u32| (size - 2.0 * FRAME_INNER - BAR[0] * f64::from(n - 1)) / f64::from(n);
    pane(width, cells[0]).min(pane(height, cells[1]))
}

/// The board under a window on the room side: from 40 mm room-side of the
/// pane to 0.14 m into the room, its top 12 mm over the sill's, reaching
/// `reach` past each jamb.
pub(super) fn stool(
    x0: f64,
    x1: f64,
    y0: f64,
    z_mid: f64,
    face_z: f64,
    inward: f64,
    reach: [f64; 2],
) -> Geometry {
    let za = z_mid + inward * 0.04;
    let zb = face_z + inward * 0.14;
    let (z_lo, z_hi) = (za.min(zb), za.max(zb));
    let (xa, xb) = (x0 - reach[0], x1 + reach[1]);
    Geometry::cuboid([xb - xa, 0.03, z_hi - z_lo]).placed(Pose::at([xa, y0 + 0.002, z_lo]))
}

/// How far a stool reaches past each jamb, short of what stands there.
pub(super) fn stool_reach(room_face: [f64; 2]) -> [f64; 2] {
    room_face.map(|spare| (spare - 0.005).clamp(0.0, STOOL_REACH))
}

/// Two curtain panels over the jambs and the rod they hang from, on the
/// room side at `face_z`, for a window from `y0` to `y1`. The panels stop
/// 40 mm over the sill, clear of the stool.
pub(super) fn curtains(x0: f64, x1: f64, y0: f64, y1: f64, face_z: f64, inward: f64) -> Geometry {
    let z = |a: f64, b: f64| {
        let (za, zb) = (face_z + inward * a, face_z + inward * b);
        (za.min(zb), za.max(zb))
    };
    let block = |xa: f64, xb: f64, ya: f64, yb: f64, (z_lo, z_hi): (f64, f64)| {
        Geometry::cuboid([xb - xa, yb - ya, z_hi - z_lo]).placed(Pose::at([xa, ya, z_lo]))
    };
    let (bottom, top) = (y0 + 0.04, y1 + 0.12);
    let panel = z(0.06, 0.085);
    let rod = z(0.0665, 0.0785);
    let bracket = z(-0.002, 0.07);
    Geometry::union_all([
        block(x0 - 0.12, x0 + 0.14, bottom, top, panel),
        block(x1 - 0.14, x1 + 0.12, bottom, top, panel),
        block(
            x0 - CURTAIN_REACH,
            x1 + CURTAIN_REACH,
            top - 0.02,
            top - 0.008,
            rod,
        ),
        block(x0 - 0.10, x0 - 0.09, top - 0.025, top - 0.003, bracket),
        block(x1 + 0.09, x1 + 0.10, top - 0.025, top - 0.003, bracket),
    ])
}

/// Two board shutters standing open against the facade at `facade_z`, each
/// half the window wide, 5 to 35 mm off it, with two battens each; they
/// start 25 mm over the sill so they stand clear of it.
pub(super) fn shutters(
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    facade_z: f64,
    outward: f64,
) -> Geometry {
    let half = (x1 - x0) * 0.5;
    let z = |a: f64, b: f64| {
        let (za, zb) = (facade_z + outward * a, facade_z + outward * b);
        (za.min(zb), za.max(zb))
    };
    let block = |xa: f64, xb: f64, ya: f64, yb: f64, (z_lo, z_hi): (f64, f64)| {
        Geometry::cuboid([xb - xa, yb - ya, z_hi - z_lo]).placed(Pose::at([xa, ya, z_lo]))
    };
    let (bottom, top) = (y0 + 0.025, y1);
    let mut solids = Vec::new();
    for (a, b) in [
        (x0 - SHUTTER_GAP - half, x0 - SHUTTER_GAP),
        (x1 + SHUTTER_GAP, x1 + SHUTTER_GAP + half),
    ] {
        solids.push(block(a, b, bottom, top, z(0.005, 0.035)));
        for y in [bottom + 0.2, top - 0.3] {
            solids.push(block(a + 0.04, b - 0.04, y, y + 0.1, z(0.033, 0.05)));
        }
    }
    Geometry::union_all(solids)
}

/// How far each shutter reaches from its jamb along the facade.
pub(super) fn shutter_reach(width: f64) -> f64 {
    SHUTTER_GAP + width * 0.5
}

/// Wall along a room's face beside each jamb of an opening, and whether a
/// wall stands across the face at that end.
///
/// The opening is `[lo, hi]` along `wall`, on the side of room `r_idx`. The
/// answer runs from each jamb along the room's face to where the face turns
/// or steps: a corner the leaf or curtain would meet when the turn is
/// towards the room, or the end of the wall when it turns away. Infinite,
/// and nothing across, when the face cannot be found, which validation has
/// made sure does not happen for a plan it accepted.
pub(super) fn room_face_spare(
    r_idx: usize,
    room: &RoomSpec,
    wall: &WallSeg,
    walls: &[WallSeg],
    half_partition: f64,
    [lo, hi]: [f64; 2],
) -> [(f64, bool); 2] {
    let faces = walls::face_edges(r_idx, room, walls, half_partition);
    let ring: Vec<DVec2> = faces.iter().map(|edge| edge.a).collect();
    let d = walls::direction(wall);
    let left = DVec2::new(-d.y, d.x);
    let (inward, offset) = if wall.room_front == r_idx {
        (
            left,
            if wall.room_back.is_some() {
                half_partition
            } else {
                0.0
            },
        )
    } else {
        (-left, half_partition)
    };
    let jamb = |x: f64| wall.a + d * x + inward * offset;
    let (p_lo, p_hi) = (jamb(lo), jamb(hi));
    let mid = (p_lo + p_hi) * 0.5;
    let found = faces.iter().enumerate().find(|(_, edge)| {
        let FaceEdge { a, b, offset } = **edge;
        if offset.is_none() {
            return false;
        }
        let len = a.distance(b);
        if len < 1e-9 {
            return false;
        }
        let dir = (b - a) / len;
        let rel = mid - a;
        let t = rel.dot(dir);
        rel.perp_dot(dir).abs() < 1e-4 && t > 0.0 && t < len
    });
    let Some((k, edge)) = found else {
        return [(f64::INFINITY, false); 2];
    };
    let n = ring.len();
    let across =
        |vertex: usize| walls::interior_angle(&ring, vertex % n) < std::f64::consts::PI - 1e-6;
    // Each jamb looks towards the end of the face away from the other jamb.
    let towards_a = |p: DVec2, other: DVec2| (edge.a - p).dot(other - p) < 0.0;
    let spare = |p: DVec2, other: DVec2| {
        if towards_a(p, other) {
            (p.distance(edge.a), across(k))
        } else {
            (p.distance(edge.b), across(k + 1))
        }
    };
    [spare(p_lo, p_hi), spare(p_hi, p_lo)]
}

/// Facade beside each end `[lo, hi]` of an opening on exterior wall
/// `w_idx`: along the wall and on through the exterior walls in line with
/// it, to a corner of the building. At a corner that turns away from the
/// rooms the facade stops at the room line; at one that turns into them it
/// stops a wall's thickness short, where the other wall's face stands.
pub(super) fn facade_spare(
    walls: &[WallSeg],
    w_idx: usize,
    thickness: f64,
    [lo, hi]: [f64; 2],
) -> [f64; 2] {
    let wall = &walls[w_idx];
    let d = walls::direction(wall);
    let exterior = |w: &WallSeg| w.room_back.is_none();
    // Walk from `at` against or along `d` while an exterior wall in line
    // continues the facade; return the metres walked and the turn met.
    let walk = |mut at: DVec2, forward: bool| {
        let mut run = 0.0;
        for _ in 0..walls.len() {
            let next = walls.iter().find(|w| {
                exterior(w)
                    && walls::direction(w).dot(d) > 1.0 - 1e-9
                    && if forward {
                        w.a.distance(at) < 1e-4
                    } else {
                        w.b.distance(at) < 1e-4
                    }
            });
            match next {
                Some(w) => {
                    run += w.length;
                    at = if forward { w.b } else { w.a };
                }
                None => break,
            }
        }
        // The exterior wall that turns the corner at `at`.
        let turn = walls.iter().find(|w| {
            exterior(w)
                && if forward {
                    w.a.distance(at) < 1e-4
                } else {
                    w.b.distance(at) < 1e-4
                }
        });
        let into_rooms = turn.is_some_and(|w| {
            let other = walls::direction(w);
            let cross = if forward {
                d.perp_dot(other)
            } else {
                other.perp_dot(d)
            };
            cross < 0.0
        });
        run - if into_rooms { thickness } else { 0.0 }
    };
    [
        lo + walk(wall.a, false),
        wall.length - hi + walk(wall.b, true),
    ]
}

/// The largest open limit a leaf `width` wide may take with `spare` of
/// wall face between its hinge jamb and a wall standing across the face: the
/// free edge, swinging past square, stops `LEAF_CLEARANCE` short of it.
pub(super) fn open_limit(width: f64, spare: f64) -> f64 {
    FRAC_PI_2 + ((spare - LEAF_CLEARANCE) / width).clamp(-1.0, 1.0).asin()
}
