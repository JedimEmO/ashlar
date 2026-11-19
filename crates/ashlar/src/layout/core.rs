//! The stair core: one U-switchback stacked through every storey, in a rectangular room of its
//! own, placed where its front is near the street door.

use glam::{DQuat, DVec2, DVec3};

use super::lots::SplitMix64;
use super::partition::{
    CUT_GRID, DOOR_CLEAR, Grid, HALL_ACROSS, HALL_ASPECT, MIN_SIDE_ACROSS, NEAR_VERTEX, bounds,
    carve, meets_exterior_well, on_boundary, rect_inside, roomy, segment_distance,
};
use crate::arch::Stair;
use crate::{Collision, Element, Geometry, Part, Pose, UvMode, ValidationError, ZoneId};

/// Flight width, in metres.
const FLIGHT: f64 = 1.0;
/// Gap between the two flights.
const WELL: f64 = 0.1;
/// Tread going.
const GOING: f64 = 0.26;
/// Clear strip in front of the first riser, to the core's inner face.
const LANDING_STRIP: f64 = 1.3;
/// Clearance round the stair to the core's inner faces at its sides and back.
const SIDE_CLEAR: f64 = 0.05;
/// Half a partition: the core room's line stands this far outside its inner faces.
const HALF_PARTITION: f64 = 0.07;
/// Floor kept clear in front of the core, in metres.
const FRONT_CLEAR: f64 = 2.0;
/// Least distance from the core to the street door's span.
const DOOR_SIDE_CLEAR: f64 = 1.0;
/// How far the well's hole stands inside the core's inner faces.
const CUTOUT_CLEAR: f64 = 0.02;
/// The guard rail's height.
const RAIL_HEIGHT: f64 = 0.92;
/// Where the guard rail stands, in front of the first riser in the stair frame.
const RAIL_Z: f64 = -0.07;
/// The guard rail's curb height; its posts stand on it.
const CURB: f64 = 0.05;

/// A stair's riser count for a storey: even, so the second flight ends at the stair's origin.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a storey of a few metres has a few dozen risers"
)]
pub(super) fn risers(storey_height: f64) -> u32 {
    2 * (storey_height / 0.356).round().max(1.0) as u32
}

/// The core's dimensions in the stair's own frame, for one storey height.
#[derive(Clone, Copy, Debug)]
pub(super) struct CoreShape {
    pub(super) storey_height: f64,
    /// Depth of the stair, first riser to the back of its landing.
    run: f64,
}

impl CoreShape {
    pub(super) fn new(storey_height: f64) -> Self {
        let n1 = risers(storey_height) / 2;
        Self {
            storey_height,
            run: f64::from(n1) * GOING + FLIGHT,
        }
    }

    const fn width() -> f64 {
        2.0 * FLIGHT + WELL
    }

    /// The core room in the stair frame, `[x0, z0, x1, z1]`.
    fn room(self) -> [f64; 4] {
        let pad = SIDE_CLEAR + HALF_PARTITION;
        [
            -pad,
            -LANDING_STRIP - HALF_PARTITION,
            Self::width() + pad,
            self.run + pad,
        ]
    }

    /// The room's two sides, `[across, deep]`.
    pub(super) fn size(self) -> [f64; 2] {
        let [x0, z0, x1, z1] = self.room();
        [x1 - x0, z1 - z0]
    }

    /// The landing strip of the room, from its front line to the first riser.
    fn strip(self) -> [f64; 4] {
        let [x0, z0, x1, _] = self.room();
        [x0, z0, x1, 0.0]
    }

    /// The well's hole in the floor above.
    fn cutout(self) -> [f64; 4] {
        [
            -SIDE_CLEAR + CUTOUT_CLEAR,
            -CUTOUT_CLEAR - 0.01,
            Self::width() + SIDE_CLEAR - CUTOUT_CLEAR,
            self.run + SIDE_CLEAR - CUTOUT_CLEAR,
        ]
    }

    pub(super) fn stair(self, id: &str, zone: &str) -> Stair {
        let n = risers(self.storey_height);
        Stair::u_switchback(id, self.storey_height, FLIGHT, WELL)
            .step_profile(GOING, self.storey_height / f64::from(n))
            .slots("stair", "trim", "metal")
            .zone(ZoneId::Room(zone.into()))
    }
}

/// Where the core stands: a quarter turn and the stair's origin, in the building frame.
#[derive(Clone, Debug)]
pub(super) struct Core {
    pub(super) shape: CoreShape,
    /// Quarter turns about `+Y`.
    turns: u8,
    origin: DVec2,
    /// The core room in the building frame.
    pub(super) rect: [f64; 4],
    /// Which of the rectangle's side pairs to carry across the room line first.
    pub(super) lines_first: usize,
}

/// A stair-frame `(x, z)` in the building frame, for `turns` quarter turns: exact, so an
/// axis-aligned rectangle stays one.
fn turn(turns: u8, p: DVec2) -> DVec2 {
    match turns % 4 {
        0 => p,
        1 => DVec2::new(p.y, -p.x),
        2 => -p,
        _ => DVec2::new(-p.y, p.x),
    }
}

fn mapped_rect(turns: u8, origin: DVec2, [x0, z0, x1, z1]: [f64; 4]) -> [f64; 4] {
    let a = turn(turns, DVec2::new(x0, z0)) + origin;
    let b = turn(turns, DVec2::new(x1, z1)) + origin;
    [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)]
}

impl Core {
    fn at(shape: CoreShape, turns: u8, room_min: DVec2) -> Self {
        let local = mapped_rect(turns, DVec2::ZERO, shape.room());
        let origin = room_min - DVec2::new(local[0], local[1]);
        let rect = mapped_rect(turns, origin, shape.room());
        Self {
            shape,
            turns,
            origin,
            rect,
            lines_first: 0,
        }
    }

    /// The core with its room's sides on the grid's own coordinates where they are within its
    /// tolerance of one. The rectangle is its near corner plus its size, so a side meant to lie
    /// on the room line lands an ulp off it, and a room an ulp from its neighbour is a wall an
    /// ulp from the next one along the same face.
    fn on_grid(mut self, grid: &Grid) -> Self {
        let [x0, z0, x1, z1] = self.rect;
        let (min, max) = (grid.snap(DVec2::new(x0, z0)), grid.snap(DVec2::new(x1, z1)));
        self.rect = [min.x, min.y, max.x, max.y];
        self
    }

    pub(super) fn strip(&self) -> [f64; 4] {
        mapped_rect(self.turns, self.origin, self.shape.strip())
    }

    pub(super) fn cutout(&self) -> [f64; 4] {
        mapped_rect(self.turns, self.origin, self.shape.cutout())
    }

    /// Building-frame point of a stair-frame `(x, y, z)` on a storey at `elevation`.
    fn point(&self, local: DVec3, elevation: f64) -> DVec3 {
        let p = turn(self.turns, DVec2::new(local.x, local.z)) + self.origin;
        DVec3::new(p.x, elevation + local.y, p.y)
    }

    pub(super) fn pose(&self, elevation: f64) -> Pose {
        let yaw = f64::from(self.turns % 4) * std::f64::consts::FRAC_PI_2;
        Pose::at([self.origin.x, elevation, self.origin.y]).rotated(DQuat::from_rotation_y(yaw))
    }

    /// The front centre of the core room: the middle of its landing strip's open side.
    fn front(&self) -> DVec2 {
        let [x0, z0, x1, _] = self.shape.room();
        turn(self.turns, DVec2::new(x0.midpoint(x1), z0)) + self.origin
    }

    /// The stair's foot and head, from storey `elevation` to the next.
    pub(super) fn link_points(&self, elevation: f64) -> (DVec3, DVec3) {
        let h = self.shape.storey_height;
        (
            self.point(DVec3::new(FLIGHT * 0.5, 0.05, -0.3), elevation),
            self.point(
                DVec3::new(FLIGHT + WELL + FLIGHT * 0.5, h + 0.05, -0.3),
                elevation,
            ),
        )
    }

    /// The way the core's back faces, out over the half landing, in the building frame.
    pub(super) fn back(&self) -> DVec2 {
        turn(self.turns, DVec2::Y)
    }

    /// The middle of the half landing, 0.05 m above it, for the stair from storey
    /// `elevation` to the next.
    pub(super) fn landing_point(&self, elevation: f64) -> DVec3 {
        let h = self.shape.storey_height;
        let n = risers(h);
        let n1 = n.div_ceil(2);
        self.point(
            DVec3::new(
                CoreShape::width() * 0.5,
                h * f64::from(n1) / f64::from(n) + 0.05,
                f64::from(n1) * GOING + FLIGHT * 0.5,
            ),
            elevation,
        )
    }

    /// The guard rail across the drop over the first flight, on a storey with no stair of its
    /// own up, in that storey's frame (its floor at `y = 0`).
    ///
    /// Its own rather than a [`Railing`](crate::arch::Railing): a railing's posts and curb both
    /// stand on the floor, and their undersides would share its plane. Here the posts stand on
    /// the curb.
    pub(super) fn guard(&self, id: &str, zone: &str) -> Result<Part, ValidationError> {
        let a = self.point(DVec3::new(0.0, 0.0, RAIL_Z), 0.0);
        let b = self.point(DVec3::new(FLIGHT + 0.05, 0.0, RAIL_Z), 0.0);
        let along = (b - a).normalize();
        let across = along.cross(DVec3::Y) * 0.025;
        let zone = ZoneId::Room(zone.into());
        let at = |p: DVec3, y: f64| (p + DVec3::Y * y).to_array();
        let curb = Geometry::hull([
            at(a - across, 0.0),
            at(a + across, 0.0),
            at(b - across, 0.0),
            at(b + across, 0.0),
            at(a - across, CURB),
            at(a + across, CURB),
            at(b - across, CURB),
            at(b + across, CURB),
        ]);
        let rail = [
            [-0.025, -0.018],
            [0.025, -0.018],
            [0.020, 0.018],
            [-0.020, 0.018],
        ];
        let shoe = [
            [-0.016, -0.012],
            [0.016, -0.012],
            [0.016, 0.012],
            [-0.016, 0.012],
        ];
        let mut uprights = Vec::new();
        for p in [a, b] {
            uprights.push(
                Geometry::chamfered_cuboid([0.056, RAIL_HEIGHT + 0.04 - CURB, 0.056], 0.006)
                    .placed(Pose::at(at(p - DVec3::new(0.028, 0.0, 0.028), CURB))),
            );
        }
        let length = a.distance(b);
        let count = ((length / 0.14).floor() as u32).saturating_sub(1);
        for k in 1..=count {
            let p = a.lerp(b, f64::from(k) / f64::from(count + 1));
            uprights.push(
                Geometry::cuboid([0.018, RAIL_HEIGHT - 0.08, 0.018])
                    .placed(Pose::at(at(p - DVec3::new(0.009, 0.0, 0.009), 0.07))),
            );
        }
        let uprights = uprights
            .into_iter()
            .reduce(Geometry::union)
            .expect("two posts at least");
        let element = |name: &str, geometry: Geometry| {
            Element::new(name, geometry, "metal")
                .zone(zone.clone())
                .standalone()
        };
        Part::builder(id)
            .element(
                element("curb", curb)
                    .uv(UvMode::Box)
                    .collision(Collision::Hull),
            )
            .element(element("posts", uprights).uv(UvMode::Box))
            .element(element(
                "top_rail",
                Geometry::sweep(rail, [at(a, RAIL_HEIGHT), at(b, RAIL_HEIGHT)]),
            ))
            .element(element(
                "shoe_rail",
                Geometry::sweep(shoe, [at(a, 0.07), at(b, 0.07)]),
            ))
            .build()
    }
}

/// How [`place`] ranks a core that fits, least first.
type Rank = (bool, usize, bool, std::cmp::Reverse<u8>, i64, u64);

/// The core with its rectangle inside `line`, its front 2 m clear, `DOOR_SIDE_CLEAR` from the
/// street door's span, nearest the door; ties broken by the seed. A core backing onto the
/// street wall is taken only when no other place is left. One that leaves the floor round the
/// street door room for a hall that is a room, and not a strip between the core and the street
/// wall, comes before one that does not; then one in a corner before one in the middle of a
/// wall. Each edge is tried from both ends, so a core can stand in either corner.
pub(super) fn place(
    line: &[DVec2],
    grid: &Grid,
    shape: CoreShape,
    door: (DVec2, DVec2),
    seed: u64,
) -> Result<Core, ValidationError> {
    let [width, depth] = shape.size();
    let door_mid = door.0.midpoint(door.1);
    // Where the core fits, which pair of its sides to carry first, and how many pieces of
    // floor it leaves too small for a room.
    let fits = |core: &Core| -> Option<(usize, usize, bool)> {
        let [x0, z0, x1, z1] = core.rect;
        // Clear of the door's span.
        if rect_segment_distance(core.rect, door.0, door.1) < DOOR_SIDE_CLEAR {
            return None;
        }
        // Its sides on a corner's line or clear of it, so no wall is left a stub.
        let stub = |axis: usize, v: f64| {
            line.iter().any(|p| {
                let gap = (p[axis] - v).abs();
                gap > 1e-9 && gap < NEAR_VERTEX
            })
        };
        if stub(0, x0) || stub(0, x1) || stub(1, z0) || stub(1, z1) {
            return None;
        }
        // Clear floor in front of it.
        let ahead = mapped_rect(core.turns, core.origin, {
            let [a, b, c, _] = shape.room();
            [a, b - FRONT_CLEAR, c, b]
        });
        if !rect_inside(line, ahead, grid) {
            return None;
        }
        // Inside, with the lines its sides carry across kept off the door.
        let mut grid = grid.clone();
        for (axis, v) in [(0, x0), (0, x1), (1, z0), (1, z1)] {
            grid.add(axis, v);
        }
        // Of the two ways to carry its sides across, the one that leaves fewer slivers, then
        // the one that leaves a hall.
        let choice = [0, 1].into_iter().filter_map(|first| {
            let pieces = carve(line, core.rect, first, &grid)?;
            let fine = {
                // Where a carried line meets the room line, it meets it well.
                let lines_meet_well = pieces.iter().flatten().all(|&p| {
                    let on_line = line.iter().any(|v| v.distance(p) < 1e-6);
                    on_line
                        || [0, 1].into_iter().all(|axis| {
                            let along = if axis == 0 { [x0, x1] } else { [z0, z1] };
                            !along.iter().any(|v| (p[axis] - v).abs() < 1e-9)
                                || meets_exterior_well(line, p, axis, &[])
                        })
                });
                lines_meet_well
                    && pieces.iter().all(|piece| {
                        piece
                            .iter()
                            .filter(|p| {
                                // On the street wall's line.
                                let d = (door.1 - door.0).normalize();
                                d.perp_dot(**p - door.0).abs() < 1e-6
                            })
                            .all(|p| p.distance(door_mid) >= super::partition::DOOR_CLEAR + 0.6)
                    })
            };
            let slivers = pieces.iter().filter(|p| !roomy(p)).count();
            let hall = pieces
                .iter()
                .find(|p| on_boundary(p, door_mid, 1e-6))
                .is_some_and(|p| leaves_a_hall(p, door_mid, door.1 - door.0, pieces.len() > 2));
            fine.then_some((first, slivers, hall))
        });
        choice.min_by_key(|&(first, slivers, hall)| (slivers, !hall, first))
    };
    let mut rng = SplitMix64::new(seed ^ 0x636F_7265);
    // A core backing onto the street wall blanks that much of the street facade, since no
    // window can open onto a flight, so it is the last resort.
    let street = (door.1 - door.0).normalize();
    let on_street = |core: &Core| {
        let [x0, z0, x1, z1] = core.rect;
        [
            DVec2::new(x0, z0),
            DVec2::new(x1, z0),
            DVec2::new(x1, z1),
            DVec2::new(x0, z1),
        ]
        .iter()
        .filter(|c| street.perp_dot(**c - door.0).abs() < 1e-6)
        .count()
            >= 2
    };
    // A core in a corner, two of its sides on walls, leaves the rest of the floor in fewer
    // pieces than one in the middle of a wall.
    let sides_on_walls = |core: &Core| {
        let [x0, z0, x1, z1] = core.rect;
        let n = line.len();
        let mut on = 0_u8;
        for (axis, v) in [(0, x0), (0, x1), (1, z0), (1, z1)] {
            let along_wall = (0..n).any(|k| {
                let (a, b) = (line[k], line[(k + 1) % n]);
                (a[axis] - v).abs() < 1e-9 && (b[axis] - v).abs() < 1e-9
            });
            on += u8::from(along_wall);
        }
        on
    };
    // A core that leaves a sliver of floor beside it makes that sliver part of a room that
    // wraps round it, so one that leaves none comes first.
    let rank = |core: &Core, slivers: usize, hall: bool, rng: &mut SplitMix64| {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "distances of metres in micrometres"
        )]
        let distance = (core.front().distance(door_mid) * 1e6).round() as i64;
        (
            on_street(core),
            slivers,
            !hall,
            std::cmp::Reverse(sides_on_walls(core)),
            distance,
            rng.next_u64(),
        )
    };
    let pick = |candidates: Vec<Core>, rng: &mut SplitMix64| {
        let mut best: Option<(Rank, Core)> = None;
        for core in candidates {
            let mut core = core.on_grid(grid);
            if let Some((first, slivers, hall)) = fits(&core) {
                core.lines_first = first;
                let key = rank(&core, slivers, hall, rng);
                if best.as_ref().is_none_or(|(k, _)| key < *k) {
                    best = Some((key, core));
                }
            }
        }
        best
    };
    // Backs on an axis-aligned exterior edge, sliding along it.
    let mut along_edges = Vec::new();
    let n = line.len();
    for i in 0..n {
        let (a, b) = (line[i], line[(i + 1) % n]);
        let d = b - a;
        // The back faces out of the building: the edge's outward normal.
        let (turns, along_x) = if d.y == 0.0 && d.x > 0.0 {
            (2, true)
        } else if d.y == 0.0 && d.x < 0.0 {
            (0, true)
        } else if d.x == 0.0 && d.y > 0.0 {
            (1, false)
        } else if d.x == 0.0 && d.y < 0.0 {
            (3, false)
        } else {
            continue;
        };
        let (lo, hi) = if along_x {
            (a.x.min(b.x), a.x.max(b.x))
        } else {
            (a.y.min(b.y), a.y.max(b.y))
        };
        let at = |s: f64| {
            let min = match turns {
                2 => DVec2::new(s, a.y),
                0 => DVec2::new(s, a.y - depth),
                1 => DVec2::new(a.x - depth, s),
                _ => DVec2::new(a.x, s),
            };
            Core::at(shape, turns, min)
        };
        let mut k = 0.0;
        while lo + k * CUT_GRID + width <= hi + 1e-9 {
            along_edges.push(at(lo + k * CUT_GRID));
            k += 1.0;
        }
        // Flush with the edge's far end too, which the steps from its near end miss, so a
        // core can stand in either corner.
        if hi - width > lo + 1e-9 {
            along_edges.push(at(hi - width));
        }
    }
    let mut best = pick(along_edges, &mut rng);
    if best.is_none() {
        let [lo, hi] = bounds(line);
        let mut anywhere = Vec::new();
        for turns in 0..4 {
            let mut i = 0.0;
            while lo.x + i * 0.25 <= hi.x {
                let mut j = 0.0;
                while lo.y + j * 0.25 <= hi.y {
                    anywhere.push(Core::at(shape, turns, lo + DVec2::new(i, j) * 0.25));
                    j += 1.0;
                }
                i += 1.0;
            }
        }
        best = pick(anywhere, &mut rng);
    }
    best.map(|(_, core)| core).ok_or_else(|| ValidationError {
        path: "lot.core".into(),
        reason: format!(
            "no place for a stair core of {width:.2} x {depth:.2} m with {FRONT_CLEAR} m clear in \
             front of it and {DOOR_SIDE_CLEAR} m from the street door"
        ),
    })
}

/// Whether the piece of floor holding the street door can give a hall that is a room: 2.4 m
/// across and no more than 2.2 times as long, either the whole piece, or cut from it across the
/// street wall past the door, or along it, with a room's width left beyond the cut.
fn leaves_a_hall(piece: &[DVec2], door: DVec2, street: DVec2, alone: bool) -> bool {
    let a = usize::from(street.x.abs() < street.y.abs());
    let [lo, hi] = bounds(piece);
    let (wide, deep) = (hi[a] - lo[a], hi[1 - a] - lo[1 - a]);
    let room = |p: f64, q: f64| {
        p.min(q) >= HALL_ACROSS - 1e-9 && p.max(q) <= HALL_ASPECT * p.min(q) + 1e-9
    };
    if room(wide, deep) || alone {
        return room(wide, deep);
    }
    let past_door = (door[a] - lo[a]).min(hi[a] - door[a]) + DOOR_CLEAR;
    let across = past_door.max(HALL_ACROSS).max(deep / HALL_ASPECT);
    if across <= wide - MIN_SIDE_ACROSS && room(across, deep) {
        return true;
    }
    let along = HALL_ACROSS.max(wide / HALL_ASPECT);
    along <= deep - MIN_SIDE_ACROSS && room(wide, along)
}

/// Distance from an axis-aligned rectangle to a segment; zero when they meet.
fn rect_segment_distance(rect: [f64; 4], a: DVec2, b: DVec2) -> f64 {
    let [x0, z0, x1, z1] = rect;
    let inside = |p: DVec2| p.x >= x0 && p.x <= x1 && p.y >= z0 && p.y <= z1;
    if inside(a) || inside(b) {
        return 0.0;
    }
    let corners = [
        DVec2::new(x0, z0),
        DVec2::new(x1, z0),
        DVec2::new(x1, z1),
        DVec2::new(x0, z1),
    ];
    let mut gap = f64::INFINITY;
    for k in 0..4 {
        let (c, d) = (corners[k], corners[(k + 1) % 4]);
        if segments_cross(a, b, c, d) {
            return 0.0;
        }
        gap = gap
            .min(segment_distance(c, a, b))
            .min(segment_distance(a, c, d))
            .min(segment_distance(b, c, d));
    }
    gap
}

fn segments_cross(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}
