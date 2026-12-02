//! The station's skin: the pressure hull it is seen to be from outside,
//! made from the same plans as its rooms.
//!
//! A section's rooms are boxes, and the hull's plates close them over and
//! under. Dressed as they were, with beams and frames on flat walls, they
//! read as a house in space. The skin wraps the boxes in round modules
//! instead. Each section is cut along the spine into spans where its rooms
//! are the same width across, [`shells`], and each span is an elliptic
//! tube round its rooms, nearly round where the rooms are narrow and an
//! oval where they are wide and low. The space between the rooms and the
//! tube is service volume; nobody sees into it.
//!
//! Where two tubes meet the larger eases down onto the smaller over a
//! shoulder, and a collar rings the smaller there. The station's two free
//! ends close in faceted caps: the dock's round its docking port, the
//! bridge's as a nose with the bridge's viewports in it. Every viewport the
//! plans cut runs out through the tube in a lined tunnel that flares as it
//! goes, cut off flush with the tube's curve, so the eye inside sees the
//! tunnel's lining and then space, and never the back of the tube.
//!
//! On the tubes stand ring frames at every rib of the roof, handrails
//! along the top, floodlights on booms over the north
//! flanks the sun never reaches, and on the airlock hazard bands and two
//! beacons.
//!
//! Nothing is typed in beside the plans. The tubes are grown from the
//! rooms' rings, [`rects`], and the room boxes of every built section are
//! cut back out of every solid, so no piece stands in a room or a wall.
//! Move a section in its plan and its skin moves with it.
//!
//! [`glow`] is the other half of a viewport seen from far off: a lit pane
//! at the mouth of its tunnel, drawn only at the levels that no longer draw
//! the rooms behind it.

use std::f64::consts::PI;

use anyhow::{Context, Result};
use ashlar::{
    Axis, Element, Geometry, Instance, LoftStation, Part, Pose, Profile2D, StandIn, UvMode,
};
use ashlar_showcase::scifi::station::hull::Opening;

use super::{Section, hull};

/// What the plating's UVs are scaled by: its graph's two-metre repeat
/// drawn at about four and a half metres.
pub const PANEL_SCALE: [f64; 2] = ashlar_showcase::scifi::station::hull::PANEL_SCALE;

/// The slots the skin wears beyond the kit's palette, and their keys.
pub const SLOTS: [(&str, &str); 2] = [
    ("hull-panel", "station:hull-panel"),
    ("window-lit", "station:window-lit"),
];

/// How far a tube stands clear of the hull's plates round its rooms.
pub const MARGIN: f64 = 0.3;
/// Two spans of a section whose rooms' widths differ by less than this are
/// one tube.
pub const SPAN_STEP: f64 = 1.0;
/// The segments round a tube.
pub const SEGMENTS: u32 = 48;
/// The segments round a free end's cap: few, so the cap reads faceted.
pub const CAP_SEGMENTS: u32 = 12;
/// How far a free end's cap reaches past the end wall, west and east.
pub const CAP: [f64; 2] = [1.0, 0.9];
/// What a cap's face is of its tube, across and up, west and east: the
/// dock's closes onto its docking port, the bridge's stays wide enough for
/// the bridge's viewports to come out through its face.
pub const CAP_SCALE: [f64; 2] = [0.55, 0.8];
/// The most the larger of two meeting tubes tapers onto the smaller, and
/// the share of the smaller's span it takes at most: [`shoulder_length`].
pub const SHOULDER: [f64; 2] = [3.0, 0.4];
/// The stations a shoulder's loft is cut in, along its ease.
pub const SHOULDER_STATIONS: u32 = 8;
/// A ring frame's width along the spine, how far it stands off the tube,
/// and how far it sinks into it.
pub const FRAME: [f64; 3] = [0.24, 0.16, 0.05];
/// The pitch of the ring frames: the roof's rib pitch inside.
pub const FRAME_PITCH: f64 = hull::RIB_PITCH;
/// A collar's width, and how far it stands off the smaller tube.
pub const COLLAR: [f64; 2] = [0.5, 0.35];
/// How a viewport's tunnel flares, metres out for each metre along: through
/// a tube's side, and through a cap, where neighbouring viewports stand
/// closer and a wider flare ran their tunnels into one box.
pub const FLARE: [f64; 2] = [0.45, 0.15];
/// A tunnel's lining's thickness.
pub const LINER: f64 = 0.1;
/// How far proud of the tube a tunnel's lining is cut off, a lip round
/// its mouth that follows the curve.
pub const MOUTH: f64 = 0.04;
/// How far the handrails stand over the tube, and how far apart their
/// stand-offs are.
pub const RAIL: [f64; 2] = [0.22, 2.4];
/// The id of the room the plans call the airlock, whose tube is banded.
pub const AIRLOCK: &str = "airlock";
/// What a floodlight's instance id starts with: the game hangs a light at
/// each, out of its `+Z`.
pub const FLOOD: &str = "flood-";
/// The longest run of tube one floodlight lights.
pub const FLOOD_RUN: f64 = 12.0;
/// The shortest tube that gets one.
pub const FLOOD_LEAST: f64 = 5.0;
/// How far out of the tube a floodlight's lens stands.
pub const FLOOD_OUT: f64 = 1.6;

/// A room in plan out to its walls' outer faces, `[min, max]` in `[x, z]`.
pub type Rect = [[f64; 2]; 2];

/// Each room of `section` out to its walls' outer faces.
///
/// A plan's exterior wall stands outside its ring, [`hull::EXTERIOR_WALL`]
/// thick; a partition stands on the line between two rings, so growing every
/// ring by the outer wall covers the partitions too.
#[must_use]
pub fn rects(section: &Section) -> Vec<Rect> {
    section
        .rooms
        .iter()
        .map(|room| {
            let mut lo = [f64::INFINITY; 2];
            let mut hi = [f64::NEG_INFINITY; 2];
            for [x, z] in &room.ring {
                lo = [lo[0].min(*x), lo[1].min(*z)];
                hi = [hi[0].max(*x), hi[1].max(*z)];
            }
            let w = hull::EXTERIOR_WALL;
            [[lo[0] - w, lo[1] - w], [hi[0] + w, hi[1] + w]]
        })
        .collect()
}

/// The bounds of `rects`.
fn bounds(rects: &[Rect]) -> Rect {
    rects.iter().fold(
        [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]],
        |[lo, hi], [a, b]| {
            [
                [lo[0].min(a[0]), lo[1].min(a[1])],
                [hi[0].max(b[0]), hi[1].max(b[1])],
            ]
        },
    )
}

/// A section's heights: its deck, its rooms' clear height, the belly's
/// underside and the roof's top. Every room of a section shares one deck
/// and one clear height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heights {
    /// The deck.
    pub floor: f64,
    /// The rooms' clear height.
    pub clear: f64,
    /// The underside of the belly plates.
    pub belly: f64,
    /// The top of the roof plates.
    pub roof: f64,
}

/// The heights of `section`.
///
/// # Errors
///
/// A section with no rooms.
pub fn heights(section: &Section) -> Result<Heights> {
    let room = section
        .rooms
        .first()
        .with_context(|| format!("{} has no rooms", section.id))?;
    Ok(Heights {
        floor: room.floor,
        clear: room.height,
        belly: room.floor - hull::SLAB - hull::PLATE,
        roof: room.floor + room.height + hull::CEILING + hull::PLATE,
    })
}

/// One tube of the hull: a span of a section along the spine and the
/// ellipse round its rooms.
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    /// The section it wraps.
    pub section: String,
    /// Its span along the spine, `[west, east]`.
    pub x: [f64; 2],
    /// The ellipse's middle, `[y, z]`.
    pub centre: [f64; 2],
    /// The ellipse's half axes, across the spine and up, `[z, y]`.
    pub radii: [f64; 2],
    /// Whether the span is the airlock's.
    pub airlock: bool,
}

impl Shell {
    /// The tube's top at `z`, or `None` past its side.
    #[must_use]
    pub fn top(&self, z: f64) -> Option<f64> {
        let [a, b] = self.radii;
        let t = (z - self.centre[1]) / a;
        (t.abs() < 1.0).then(|| self.centre[0] + b * (1.0 - t * t).sqrt())
    }

    /// The tube's side towards `side` (`1.0` north) at height `y`, or
    /// `None` over or under it.
    #[must_use]
    pub fn side(&self, y: f64, side: f64) -> Option<f64> {
        let [a, b] = self.radii;
        let t = (y - self.centre[0]) / b;
        (t.abs() < 1.0).then(|| self.centre[1] + side * a * (1.0 - t * t).sqrt())
    }

    /// The point of the tube's section at `angle` up from north, and the
    /// way out of the tube there, both `[y, z]`.
    #[must_use]
    pub fn at_angle(&self, angle: f64) -> ([f64; 2], [f64; 2]) {
        let [a, b] = self.radii;
        let (sin, cos) = angle.sin_cos();
        let point = [self.centre[0] + b * sin, self.centre[1] + a * cos];
        let normal = [sin / b, cos / a];
        let length = normal[0].hypot(normal[1]);
        (point, [normal[0] / length, normal[1] / length])
    }

    /// Whether the point `[y, z]` lies inside the ellipse.
    #[must_use]
    pub fn holds(&self, [y, z]: [f64; 2]) -> bool {
        let [a, b] = self.radii;
        let (dz, dy) = ((z - self.centre[1]) / a, (y - self.centre[0]) / b);
        dz * dz + dy * dy <= 1.0
    }
}

/// The tubes of `section`, west to east.
///
/// The section is cut at every room's end along the spine. Each piece's
/// rooms span some width across; neighbouring pieces whose widths differ by
/// less than [`SPAN_STEP`] are one span. A span's rooms, out to the hull
/// plates' overhang and from the belly's underside to the roof's top, are a
/// box of half sizes `p` across and `q` up, and its ellipse is the one
/// through the box's corners whose axes stand in the ratio `sqrt(p / q)`,
/// never taller than wide, with [`MARGIN`] more: round for a square box, an
/// oval for a wide and low one, and never as tall as a circle round a wide
/// room would be.
///
/// # Errors
///
/// A section with no rooms.
pub fn shells(section: &Section) -> Result<Vec<Shell>> {
    // The arboretum is a round module across the spine, not a span of it:
    // its drum and dome and the tube to it are its own.
    if section.id == super::arboretum::ID {
        return Ok(Vec::new());
    }
    let h = heights(section)?;
    let rects = rects(section);
    let mut xs: Vec<f64> = rects.iter().flat_map(|[lo, hi]| [lo[0], hi[0]]).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let mut spans: Vec<([f64; 2], [f64; 2])> = Vec::new();
    for pair in xs.windows(2) {
        let mid = f64::midpoint(pair[0], pair[1]);
        let Some(across) = rects
            .iter()
            .filter(|[lo, hi]| lo[0] < mid && mid < hi[0])
            .map(|[lo, hi]| [lo[1], hi[1]])
            .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
        else {
            continue;
        };
        if let Some((x, last)) = spans.last_mut()
            && (x[1] - pair[0]).abs() < 1e-6
            && ((last[1] - last[0]) - (across[1] - across[0])).abs() < SPAN_STEP
        {
            x[1] = pair[1];
            *last = [last[0].min(across[0]), last[1].max(across[1])];
            continue;
        }
        spans.push(([pair[0], pair[1]], across));
    }
    let lock = rects
        .iter()
        .zip(&section.rooms)
        .find(|(_, room)| room.id == AIRLOCK)
        .map(|(rect, _)| [rect[0][0], rect[1][0]]);
    Ok(spans
        .into_iter()
        .map(|(x, [z0, z1])| {
            let p = (z1 - z0) * 0.5 + hull::OVERHANG;
            let q = (h.roof - h.belly) * 0.5;
            let ratio = (p / q).sqrt().max(1.0);
            let b = ((p / ratio).powi(2) + q * q).sqrt();
            Shell {
                section: section.id.to_owned(),
                x,
                centre: [f64::midpoint(h.belly, h.roof), f64::midpoint(z0, z1)],
                radii: [ratio * b + MARGIN, b + MARGIN],
                airlock: lock
                    .is_some_and(|[l0, l1]| (l0 - x[0]).abs() < 1e-6 && (l1 - x[1]).abs() < 1e-6),
            }
        })
        .collect())
}

/// Every tube of every one of `sections`, west to east.
///
/// # Errors
///
/// A section with no rooms.
pub fn station_shells(sections: &[Section]) -> Result<Vec<Shell>> {
    let mut out = Vec::new();
    for section in sections {
        out.extend(shells(section)?);
    }
    out.sort_by(|a, b| a.x[0].total_cmp(&b.x[0]));
    Ok(out)
}

/// The highest tube top of `shells` over `[x, z]`.
#[must_use]
pub fn top_at(shells: &[Shell], x: f64, z: f64) -> Option<f64> {
    shells
        .iter()
        .filter(|shell| shell.x[0] <= x && x <= shell.x[1])
        .filter_map(|shell| shell.top(z))
        .reduce(f64::max)
}

/// Where two tubes meet: the plane, the larger and the smaller, and which
/// way the smaller lies (`1.0` east).
struct Joint<'a> {
    x: f64,
    larger: &'a Shell,
    smaller: &'a Shell,
    towards: f64,
}

/// Every place two of `shells` meet end to end.
fn joints(shells: &[Shell]) -> Vec<Joint<'_>> {
    let mut out = Vec::new();
    for pair in shells.windows(2) {
        let (west, east) = (&pair[0], &pair[1]);
        if (west.x[1] - east.x[0]).abs() > 1e-6 {
            continue;
        }
        let size = |s: &Shell| s.radii[0] * s.radii[1];
        let (larger, smaller, towards) = if size(west) >= size(east) {
            (west, east, 1.0)
        } else {
            (east, west, -1.0)
        };
        out.push(Joint {
            x: west.x[1],
            larger,
            smaller,
            towards,
        });
    }
    out
}

/// How far the larger tube tapers onto `smaller`: [`SHOULDER`]'s length,
/// or its share of the smaller's span if that is less, so a short tube met
/// at both ends keeps a stretch of its own between the shoulders.
#[must_use]
pub fn shoulder_length(smaller: &Shell) -> f64 {
    SHOULDER[0].min(SHOULDER[1] * (smaller.x[1] - smaller.x[0]))
}

/// The ellipse a shoulder from `larger` to `smaller` has `t` of the way
/// along it, eased so that it leaves the one and meets the other with no
/// crease: a smoothstep of `t`.
#[must_use]
pub fn taper(larger: &Shell, smaller: &Shell, t: f64) -> Shell {
    let e = t * t * (3.0 - 2.0 * t);
    let lerp = |a: f64, b: f64| a + (b - a) * e;
    Shell {
        centre: [
            lerp(larger.centre[0], smaller.centre[0]),
            lerp(larger.centre[1], smaller.centre[1]),
        ],
        radii: [
            lerp(larger.radii[0], smaller.radii[0]),
            lerp(larger.radii[1], smaller.radii[1]),
        ],
        ..smaller.clone()
    }
}

/// The shoulders of `shells`: where two tubes meet, the larger and the
/// smaller, and which way the smaller lies. For a test to hold the rooms
/// inside them, with [`shoulder_length`] and [`taper`].
#[must_use]
pub fn shoulders(shells: &[Shell]) -> Vec<(f64, Shell, Shell, f64)> {
    joints(shells)
        .into_iter()
        .map(|j| (j.x, j.larger.clone(), j.smaller.clone(), j.towards))
        .collect()
}

/// A station of a tube's loft: the ellipse `radii` at `[x, y, z]`, cut in
/// `segments`.
fn station(at: [f64; 3], radii: [f64; 2], segments: u32) -> LoftStation {
    LoftStation::frame(
        at,
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        Profile2D::ellipse(radii, segments),
    )
}

/// A tube's ellipse grown by `grow` from `x0` to `x1`.
fn tube(shell: &Shell, grow: f64, [x0, x1]: [f64; 2]) -> Geometry {
    let [y, z] = shell.centre;
    let radii = [shell.radii[0] + grow, shell.radii[1] + grow];
    Geometry::loft([
        station([x0, y, z], radii, SEGMENTS),
        station([x1, y, z], radii, SEGMENTS),
    ])
}

/// A ring round `shell` at `x`, `width` along the spine, standing `out` off
/// the tube and sunk `into` it.
fn ring(shell: &Shell, x: f64, width: f64, out: f64, into: f64) -> Geometry {
    let half = width * 0.5;
    tube(shell, out, [x - half, x + half]).subtract(tube(
        shell,
        -into,
        [x - half - 0.1, x + half + 0.1],
    ))
}

/// The shoulder at `joint`, grown by `grow`: the larger tube easing onto
/// the smaller over [`shoulder_length`], through [`SHOULDER_STATIONS`]
/// ellipses of [`taper`].
fn shoulder(joint: &Joint<'_>, grow: f64) -> Geometry {
    let length = shoulder_length(joint.smaller);
    let mut stations: Vec<LoftStation> = (0..=SHOULDER_STATIONS)
        .map(|k| {
            let t = f64::from(k) / f64::from(SHOULDER_STATIONS);
            let shell = taper(joint.larger, joint.smaller, t);
            let [y, z] = shell.centre;
            let x = joint.x + joint.towards * length * t;
            station(
                [x, y, z],
                [shell.radii[0] + grow, shell.radii[1] + grow],
                SEGMENTS,
            )
        })
        .collect();
    if joint.towards < 0.0 {
        stations.reverse();
    }
    Geometry::loft(stations)
}

/// The cap that closes `shell` at its free end on `side` (`1.0` east):
/// from a faceted ellipse a little round the tube, so the tube's own facets
/// stay inside it, to [`CAP_SCALE`] of it [`CAP`] past the end wall.
fn cap(shell: &Shell, side: f64, grow: f64) -> Geometry {
    let [y, z] = shell.centre;
    let [across, up] = [shell.radii[0] + grow, shell.radii[1] + grow];
    let round = 1.0 / (PI / f64::from(CAP_SEGMENTS)).cos();
    let (end, reach) = if side > 0.0 {
        (shell.x[1], CAP[1])
    } else {
        (shell.x[0], CAP[0])
    };
    let near = station(
        [end - side * 0.1, y, z],
        [across * round, up * round],
        CAP_SEGMENTS,
    );
    let scale = CAP_SCALE[usize::from(side > 0.0)];
    let far = station(
        [end + side * reach, y, z],
        [across * scale, up * scale],
        CAP_SEGMENTS,
    );
    if side > 0.0 {
        Geometry::loft([near, far])
    } else {
        Geometry::loft([far, near])
    }
}

/// One solid of `solids`, joined if there are more.
///
/// # Panics
///
/// `solids` is empty; every caller has one at least.
fn join(solids: impl IntoIterator<Item = Geometry>) -> Geometry {
    let mut solids: Vec<Geometry> = solids.into_iter().collect();
    match solids.len() {
        1 => solids.pop().expect("one solid"),
        _ => Geometry::union_all(solids),
    }
}

/// `geometry` moved by `by`, over whatever placement it has: `placed`
/// replaces a placement, and a lone solid's own would be lost.
fn moved(geometry: Geometry, by: [f64; 3]) -> Geometry {
    let pose = Pose::at(by).compose(geometry.pose);
    geometry.placed(pose)
}

/// A box from `min` to `max`.
fn boxed(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// What every piece of the skin is cut back to: the rooms, walls and hull
/// plates of every built section, from under the belly's ribs to over the
/// roof's.
pub(super) fn rooms_of(sections: &[Section]) -> Result<Geometry> {
    let mut boxes = Vec::new();
    for section in sections {
        let h = heights(section)?;
        let grow = hull::OVERHANG;
        for [lo, hi] in rects(section) {
            boxes.push(boxed(
                [lo[0] - grow, h.belly - hull::RIB_HEIGHT, lo[1] - grow],
                [hi[0] + grow, h.roof + hull::RIB_HEIGHT, hi[1] + grow],
            ));
        }
    }
    Ok(join(boxes))
}

/// A viewport's opening in its own frame: along the wall, up, and out of
/// the wall along its normal. Answers the point in world space.
fn on_opening(opening: &Opening, [u, v, s]: [f64; 3]) -> [f64; 3] {
    let [nx, _, nz] = opening.normal;
    // Along the wall: up crossed with the normal.
    let t = [nz, 0.0, -nx];
    [
        opening.at[0] + u * t[0] + s * nx,
        opening.at[1] + v,
        opening.at[2] + u * t[2] + s * nz,
    ]
}

/// The box between two opposite corners, in either order.
fn corners(a: [f64; 3], b: [f64; 3]) -> Geometry {
    boxed(
        [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
        [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
    )
}

/// An octagon `a` by `b` from its middle with its corners cut by `cut`, at
/// `s` out of the wall, round `opening`.
fn octagon(opening: &Opening, [a, b]: [f64; 2], cut: f64, s: f64) -> [[f64; 3]; 8] {
    [
        [a, b - cut],
        [a - cut, b],
        [-a + cut, b],
        [-a, b - cut],
        [-a, -b + cut],
        [-a + cut, -b],
        [a - cut, -b],
        [a, -b + cut],
    ]
    .map(|[u, v]| on_opening(opening, [u, v, s]))
}

/// A viewport's tunnel through the tube: its opening on the wall's outer
/// face, and how far out of the wall its lining reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tunnel {
    /// The opening.
    pub opening: Opening,
    /// From the wall's outer face to past the tube, where the lining is
    /// cut off flush with the tube.
    pub depth: f64,
    /// From the wall's outer face to where the tube is nearest across the
    /// mouth: the far glow's pane stands a little inside it.
    pub pane: f64,
    /// How it flares, metres out for each metre along.
    pub flare: f64,
}

impl Tunnel {
    /// The tunnel's hole's half sizes at `s` out of the wall.
    #[must_use]
    pub fn hole(&self, s: f64) -> [f64; 2] {
        let [w, h] = self.opening.size;
        [
            w * 0.5 + 0.01 + s * self.flare,
            h * 0.5 + 0.01 + s * self.flare,
        ]
    }

    /// The hole through everything outside the wall: from the wall's face
    /// out past the tube, 1.7 m at least, the coarsest level's feature size
    /// and more, so it stays open at every level.
    fn cut(&self) -> Geometry {
        let reach = (self.depth + 1.0).max(1.7);
        Geometry::hull(
            octagon(&self.opening, self.hole(-0.05), 0.1, -0.05)
                .into_iter()
                .chain(octagon(&self.opening, self.hole(reach), 0.2, reach)),
        )
    }

    /// The tunnel's lining: [`LINER`] and `nudge` round its hole, from the
    /// wall's face out past the tube, to be cut off flush with it.
    /// Neighbouring linings that meet are nudged apart by a few millimetres,
    /// so no two lie in one plane.
    fn lining(&self, nudge: f64) -> Geometry {
        let grow = |[a, b]: [f64; 2]| [a + LINER + nudge, b + LINER + nudge];
        Geometry::hull(
            octagon(&self.opening, grow(self.hole(0.0)), 0.16, 0.0)
                .into_iter()
                .chain(octagon(
                    &self.opening,
                    grow(self.hole(self.depth)),
                    0.2,
                    self.depth,
                )),
        )
        .subtract(self.cut())
    }
}

/// The tunnel of every viewport of `section` through `shells`: out through
/// the tube's side for a viewport in a long wall, and out through the cap
/// for one in an end wall. Its lining reaches past the tube everywhere
/// across its mouth, and the skin cuts it off flush with the tube's curve.
#[must_use]
pub fn tunnels(section: &Section, shells: &[Shell]) -> Vec<Tunnel> {
    hull::openings(section)
        .into_iter()
        .filter_map(|opening| {
            let [nx, _, nz] = opening.normal;
            let depth = if nz.abs() > 0.5 {
                let x = opening.at[0];
                let shell = shells.iter().find(|s| s.x[0] <= x && x <= s.x[1])?;
                let face = opening.at[2];
                let gap = |y: f64| {
                    shell
                        .side(y, nz.signum())
                        .map(|side| (side - face) * nz.signum())
                };
                let middle = gap(opening.at[1])?;
                // The mouth's reach up and down at that depth.
                let half = opening.size[1] * 0.5 + 0.01 + middle * FLARE[0] + LINER;
                let gaps: Vec<f64> = (0..=10)
                    .filter_map(|k| gap(opening.at[1] - half + 2.0 * half * f64::from(k) / 10.0))
                    .collect();
                let near = gaps.iter().copied().reduce(f64::min)?;
                let far = gaps.iter().copied().reduce(f64::max)?;
                (far + 0.3, near - MOUTH)
            } else {
                let cap = CAP[usize::from(nx > 0.0)];
                (cap + 0.3, cap - MOUTH)
            };
            let flare = FLARE[usize::from(nz.abs() <= 0.5)];
            Some(Tunnel {
                opening,
                depth: depth.0,
                pane: depth.1,
                flare,
            })
        })
        .collect()
}

/// The multiples of `pitch` strictly inside `lo..hi`, `margin` in from each
/// end.
fn multiples(pitch: f64, lo: f64, hi: f64, margin: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let mut at = ((lo + margin) / pitch).ceil() * pitch;
    while at <= hi - margin {
        out.push(at);
        at += pitch;
    }
    out
}

/// A square member `side` thick from `a` to `b`.
fn strut(a: [f64; 3], b: [f64; 3], side: f64) -> Geometry {
    use ashlar::glam::{DQuat, DVec3};
    let (a, b) = (DVec3::from_array(a), DVec3::from_array(b));
    let run = b - a;
    let h = side * 0.5;
    Geometry::extrude([[-h, -h], [h, -h], [h, h], [-h, h]], run.length())
        .placed(Pose::at(a.to_array()).rotated(DQuat::from_rotation_arc(DVec3::Y, run.normalize())))
}

/// A rod of `radius` from `a` to `b`.
fn rod(a: [f64; 3], b: [f64; 3], radius: f64) -> Geometry {
    use ashlar::glam::{DQuat, DVec3};
    let (a, b) = (DVec3::from_array(a), DVec3::from_array(b));
    let run = b - a;
    Geometry::cylinder(radius, run.length(), 4)
        .placed(Pose::at(a.to_array()).rotated(DQuat::from_rotation_arc(DVec3::Y, run.normalize())))
}

/// The two handrails along the top of `shell`, a third of the way down
/// each side, on stand-offs.
fn rails(shell: &Shell) -> Option<Geometry> {
    let (x0, x1) = (shell.x[0] + 0.5, shell.x[1] - 0.5);
    if x1 - x0 < 1.0 {
        return None;
    }
    let mut solids = Vec::new();
    for side in [-1.0, 1.0] {
        let z = shell.centre[1] + side * shell.radii[0] * 0.3;
        let surface = shell.top(z)?;
        let y = surface + RAIL[0];
        solids.push(rod([x0, y, z], [x1, y, z], 0.025));
        let mut x = x0;
        while x <= x1 + 1e-6 {
            solids.push(rod([x, surface - 0.05, z], [x, y, z], 0.02));
            x += RAIL[1];
        }
    }
    Some(join(solids))
}

/// A beacon on a short post, standing on `at`.
fn beacon(at: [f64; 3]) -> Geometry {
    join([
        Geometry::cylinder(0.05, 0.18, 8).placed(Pose::at(at)),
        Geometry::ball(0.11, 4).placed(Pose::at([at[0], at[1] + 0.26, at[2]])),
    ])
}

/// A floodlight's lens, the way it points, and its boom back to the tube.
type Flood = ([f64; 3], [f64; 3], Geometry);

/// A floodlight with its lens at `lens` pointing at `target`, on a boom
/// from `foot`.
fn flood(lens: [f64; 3], target: [f64; 3], foot: [f64; 3]) -> Flood {
    let aim = [
        target[0] - lens[0],
        target[1] - lens[1],
        target[2] - lens[2],
    ];
    let length = aim.iter().map(|v| v * v).sum::<f64>().sqrt();
    let aim = aim.map(|v| v / length);
    let back = ashlar_showcase::scifi::station::exterior::FLOOD_STUB - 0.02;
    let stub = [
        lens[0] - aim[0] * back,
        lens[1] - aim[1] * back,
        lens[2] - aim[2] * back,
    ];
    (lens, aim, strut(foot, stub, 0.12))
}

/// The floodlights over `shell`'s north flank, where the sun never reaches:
/// one for every [`FLOOD_RUN`] of a tube at least [`FLOOD_LEAST`] long, on a
/// boom out of the flank and pointing back at it.
fn flank_floods(shell: &Shell) -> Vec<Flood> {
    let length = shell.x[1] - shell.x[0];
    if length < FLOOD_LEAST {
        return Vec::new();
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few floods along a few metres of tube"
    )]
    let count = (length / FLOOD_RUN).ceil().max(1.0) as u32;
    let ([fy, fz], [ny, nz]) = shell.at_angle(0.9);
    let target = [shell.centre[0], shell.centre[1] + shell.radii[0]];
    (0..count)
        .map(|k| {
            let x = shell.x[0] + length * (f64::from(k) + 0.5) / f64::from(count);
            let lens = [x, fy + ny * FLOOD_OUT + 0.5, fz + nz * FLOOD_OUT];
            flood(lens, [x, target[0], target[1]], [x, fy, fz])
        })
        .collect()
}

/// The floodlight over the cap of `shell`'s free east end, on a boom off
/// the top of the tube.
fn nose_flood(shell: &Shell) -> Option<Flood> {
    let [y, z] = shell.centre;
    let end = shell.x[1] + CAP[1];
    let top = shell.top(z)?;
    let lens = [end + 1.4, y + shell.radii[1] * 0.5 + 0.6, z];
    Some(flood(lens, [end, y, z], [shell.x[1] - 0.6, top, z]))
}

/// The middle of a section's outline in plan.
#[must_use]
pub fn middle(section: &Section) -> [f64; 2] {
    let [lo, hi] = bounds(&rects(section));
    [f64::midpoint(lo[0], hi[0]), f64::midpoint(lo[1], hi[1])]
}

/// The skin of `section` among `sections`: one part in building space
/// moved so that a point on the section's first tube's axis, over the
/// middle of its outline, is its origin, the instance that puts it back,
/// and an instance at each of its floodlights.
///
/// # Errors
///
/// A section with no rooms, or what the part refuses.
#[allow(
    clippy::too_many_lines,
    reason = "the skin's pieces, one after the other"
)]
pub fn skin(section: &Section, sections: &[Section]) -> Result<(Part, Vec<Instance>)> {
    let all = station_shells(sections)?;
    let mine: Vec<&Shell> = all.iter().filter(|s| s.section == section.id).collect();
    let first = mine.first().context("a section has a tube")?;
    let [mx, _] = middle(section);
    // The part's origin is on the tube's axis, where a cylindrical map wants
    // it; its levels are chosen by the distance to it.
    let origin = [mx, first.centre[0], first.centre[1]];
    let home = |geometry: Geometry| moved(geometry, origin.map(|v| -v));
    let rooms = rooms_of(sections)?;
    let mut cuts = Vec::new();
    let mut own_tunnels = Vec::new();
    for other in sections {
        let shells = shells(other)?;
        let tunnels = tunnels(other, &shells);
        cuts.extend(tunnels.iter().map(Tunnel::cut));
        if other.id == section.id {
            own_tunnels = tunnels;
        }
    }
    let cut = join(cuts);
    let joints = joints(&all);
    let west = all.first().filter(|s| s.section == section.id);
    let east = all.last().filter(|s| s.section == section.id);

    // The tubes, the shoulders onto smaller ones and the caps at the free
    // ends, as one solid with the rooms and the tunnels cut out.
    let mut body: Vec<Geometry> = mine.iter().map(|s| tube(s, 0.0, s.x)).collect();
    let mut frames = Vec::new();
    let mut envelope: Vec<Geometry> = mine.iter().map(|s| tube(s, MOUTH, s.x)).collect();
    for joint in &joints {
        if joint.larger.section == section.id {
            body.push(shoulder(joint, 0.0));
            envelope.push(shoulder(joint, MOUTH));
        }
        if joint.smaller.section == section.id {
            let length = shoulder_length(joint.smaller);
            let at = joint.x + joint.towards * (length + COLLAR[0] * 0.5);
            frames.push(ring(joint.smaller, at, COLLAR[0], COLLAR[1], FRAME[2]));
        }
    }
    if let Some(shell) = west {
        body.push(cap(shell, -1.0, 0.0));
        envelope.push(cap(shell, -1.0, MOUTH));
        frames.push(ring(shell, shell.x[0] + 0.1, 0.3, 0.22, FRAME[2]));
    }
    if let Some(shell) = east {
        body.push(cap(shell, 1.0, 0.0));
        envelope.push(cap(shell, 1.0, MOUTH));
        frames.push(ring(shell, shell.x[1] - 0.1, 0.3, 0.22, FRAME[2]));
    }
    // The ring frames at every rib of the roof, clear of the shoulders. The
    // seams are the plating map's: a groove cut round the tube between two
    // frames read as little more than the map's own line, and cost an eighth
    // of the exterior's file.
    for shell in &mine {
        let (mut lo, mut hi) = (shell.x[0], shell.x[1]);
        for joint in joints.iter().filter(|j| std::ptr::eq(j.smaller, *shell)) {
            let length = shoulder_length(joint.smaller);
            if joint.towards > 0.0 {
                lo = lo.max(joint.x + length + COLLAR[0] + 0.2);
            } else {
                hi = hi.min(joint.x - length - COLLAR[0] - 0.2);
            }
        }
        for x in multiples(FRAME_PITCH, lo, hi, 0.4) {
            frames.push(ring(shell, x, FRAME[0], FRAME[1], FRAME[2]));
        }
    }
    let hull_solid = join(body).subtract(rooms.clone()).subtract(cut.clone());
    let mut part = Part::builder(format!("station:skin-{}", section.id)).element(
        Element::new("hull", home(hull_solid), "hull-panel")
            .uv(UvMode::Cylindrical { axis: Axis::X })
            .uv_scale(PANEL_SCALE),
    );
    if !frames.is_empty() {
        part = part.element(
            Element::new(
                "frames",
                home(join(frames).subtract(rooms.clone()).subtract(cut.clone())),
                "rib",
            )
            .lod_size(1.0),
        );
    }
    if !own_tunnels.is_empty() {
        part =
            part.element(
                Element::new(
                    "linings",
                    home(
                        join(own_tunnels.iter().enumerate().map(|(k, t)| {
                            t.lining(0.003 * f64::from(u8::try_from(k).unwrap_or(0)))
                        }))
                        .intersect(join(envelope)),
                    ),
                    "rib",
                )
                .lod_size(1.0),
            );
    }
    let rails: Vec<Geometry> = mine.iter().filter_map(|s| rails(s)).collect();
    if !rails.is_empty() {
        part = part.element(
            Element::new(
                "rails",
                home(join(rails).subtract(cut.clone())),
                "pipe-yellow",
            )
            .lod_size(0.0),
        );
    }
    let locks: Vec<&&Shell> = mine.iter().filter(|s| s.airlock).collect();
    if !locks.is_empty() {
        let bands =
            join(locks.iter().flat_map(|s| {
                [s.x[0] + 0.6, s.x[1] - 0.6].map(|x| ring(s, x, 0.4, 0.2, FRAME[2]))
            }));
        let lamps = join(locks.iter().flat_map(|s| {
            let x = f64::midpoint(s.x[0], s.x[1]);
            [-0.5, 0.5].map(|dz| {
                let z = s.centre[1] + dz;
                beacon([x, s.top(z).unwrap_or(s.centre[0] + s.radii[1]) - 0.03, z])
            })
        }));
        part = part
            .element(
                Element::new("bands", home(bands.subtract(cut.clone())), "hazard").lod_size(1.0),
            )
            .element(Element::new("beacons", home(lamps), "lamp-red").lod_size(1.0));
    }
    let mut floods: Vec<Flood> = mine.iter().flat_map(|s| flank_floods(s)).collect();
    if let Some(shell) = east {
        floods.extend(nose_flood(shell));
    }
    let mut lenses = Vec::new();
    let mut booms = Vec::new();
    for (lens, aim, boom) in floods {
        lenses.push((lens, aim));
        booms.push(boom);
    }
    if !booms.is_empty() {
        part = part.element(Element::new("booms", home(join(booms)), "rib").lod_size(1.0));
    }
    let part = part.collated().build()?;
    let mut instances = vec![
        Instance::new(format!("skin-{}", section.id), part.id.clone()).placed(Pose::at(origin)),
    ];
    for (k, (lens, aim)) in lenses.into_iter().enumerate() {
        use ashlar::glam::{DQuat, DVec3};
        instances.push(
            Instance::new(format!("{FLOOD}{}-{k}", section.id), "station:flood").placed(
                Pose::at(lens).rotated(DQuat::from_rotation_arc(DVec3::Z, DVec3::from_array(aim))),
            ),
        );
    }
    Ok((part, instances))
}

/// A saddle under a truss across `shell`'s top at `x`: a plate
/// `thickness` along the spine whose foot follows the tube and whose top
/// is flat at `top`, reaching `reach` either way across the spine.
pub fn saddle(shell: &Shell, x: f64, thickness: f64, reach: f64, top: f64) -> Geometry {
    let z = shell.centre[1];
    let half = thickness * 0.5;
    boxed(
        [x - half, shell.centre[0], z - reach],
        [x + half, top, z + reach],
    )
    .subtract(tube(shell, -0.02, [x - half - 0.1, x + half + 0.1]))
}

/// The glow of `section`'s viewports seen from far off: a pane near the
/// mouth of each tunnel, lit as the room's light shows from outside. It is
/// a stand-in from the first coarse level, so it draws only where the
/// section no longer draws its rooms, and never where the eye can see
/// through the real pane. `None` for a section with no viewport.
///
/// It is the section's own, so it goes dark with the section's power.
///
/// # Errors
///
/// A section with no rooms, or what the part refuses.
pub fn glow(section: &Section) -> Result<Option<(Part, Instance)>> {
    let shells = shells(section)?;
    let tunnels = tunnels(section, &shells);
    if tunnels.is_empty() {
        return Ok(None);
    }
    let [mx, mz] = middle(section);
    let panes = join(tunnels.iter().map(|t| {
        let s = t.pane - 0.1;
        let [a, b] = t.hole(s);
        corners(
            on_opening(&t.opening, [-a + 0.02, -b + 0.02, s]),
            on_opening(&t.opening, [a - 0.02, b - 0.02, s + 0.01]),
        )
    }));
    let panes = moved(panes, [-mx, 0.0, -mz]);
    let part = Part::builder(format!("station:glow-{}", section.id))
        .element(
            Element::new("glow", panes, "window-lit")
                .stand_in(StandIn::from_size(0.0))
                .far()
                .standalone(),
        )
        .build()?;
    let instance = Instance::new(format!("glow-{}", section.id), part.id.clone())
        .placed(Pose::at([mx, 0.0, mz]));
    Ok(Some((part, instance)))
}

/// `section` with [`glow`] added to its building, and its slot bound.
///
/// # Errors
///
/// What the glow or the building refuses.
pub fn add_glow(section: &mut Section) -> Result<()> {
    let Some((part, instance)) = glow(section)? else {
        return Ok(());
    };
    let mut recipe = section.building.clone().into_recipe();
    recipe.parts.push(part);
    recipe.instances.push(instance);
    for (slot, key) in SLOTS.iter().filter(|(slot, _)| *slot == "window-lit") {
        recipe
            .materials
            .insert((*slot).to_owned(), ashlar::Binding::new(*key));
    }
    section.building = recipe.build()?;
    Ok(())
}
