//! The station's skin: what its hull is seen to be from outside, made from
//! the same plans as its rooms.
//!
//! A section's rooms are boxes, and the hull's plates close them over and
//! under. From outside that read as a row of containers. The skin dresses
//! each section's outer walls as a pressure module: a chamfered beam along
//! the top and the foot of every outer wall, a ring frame at every rib of
//! the roof and posts on the end walls, a post at every outer corner,
//! plating with seams over the walls between them, a surround and a hood
//! round every viewport, handrails along the roof's edges, and a collar
//! where a section meets a wider one. The dock's airlock wears hazard bands
//! and two beacons.
//!
//! Nothing here is typed in beside the plans. A section's outline is the
//! union of its rooms' rings out to their walls' outer faces, [`rects`];
//! every solid is cut from boxes grown from that outline, and the room
//! boxes of every built section are cut back out of it, so no piece stands
//! in a room or a wall. The viewports are [`hull::openings`], the outer face
//! of every window the plans cut. Move a section in its plan and its skin
//! moves with it.
//!
//! The skin draws nothing inside: every piece stands outside a wall face,
//! and a viewport's surround flares out from its opening, so the view out
//! of it is cut by nothing new.
//!
//! Each section's skin is one part, placed at the middle of its outline so
//! that its levels are chosen by its own distance from the eye.
//!
//! [`glow`] is the other half of a viewport seen from far off: the panes of
//! a section's lit rooms, drawn only at the levels that no longer draw the
//! rooms behind them.

use anyhow::{Context, Result};
use ashlar::{Element, Geometry, Instance, Part, Pose, StandIn, UvMode};
use ashlar_showcase::scifi::station::hull::Opening;

use super::{Section, hull};

/// How far the beams along the top and the foot of an outer wall stand out
/// of its face.
pub const BEAM: f64 = 0.48;
/// The chamfer on a beam's edges.
pub const BEAM_BEVEL: f64 = 0.12;
/// How far below the ceiling the top beam reaches down the wall.
pub const BEAM_DROP: f64 = 0.28;
/// How far over the belly's underside the foot beam reaches up the wall.
pub const FOOT_RISE: f64 = 0.5;
/// How far a ring frame or a corner post stands out of a wall's face.
pub const FRAME: f64 = 0.40;
/// A ring frame's width along the wall.
pub const FRAME_WIDTH: f64 = 0.24;
/// The pitch of the posts on an end wall, as the roof's ribs'.
pub const POST_PITCH: f64 = hull::RIB_PITCH;
/// How far the plating stands out of a wall's face.
pub const PLATING: f64 = 0.035;
/// A plating seam's width.
pub const SEAM: f64 = 0.03;
/// How far a viewport's surround reaches past its opening on every side.
pub const SURROUND: f64 = 0.28;
/// How far the surround stands out of the wall.
pub const SURROUND_DEPTH: f64 = 0.22;
/// How far a hood over a viewport reaches out of the wall.
pub const HOOD: f64 = 0.5;
/// How far past its opening a frame keeps clear of a viewport.
pub const FRAME_CLEAR: f64 = 0.32;
/// How far a collar's inside and its outside stand off the walls it rings.
pub const COLLAR: [f64; 2] = [0.5, 1.0];
/// A collar's width along the spine.
pub const COLLAR_WIDTH: f64 = 0.8;
/// How far the roof's handrails stand off a wall's face and over the top
/// beam.
pub const RAIL: [f64; 2] = [0.3, 0.2];
/// The pitch of a handrail's stand-offs.
pub const RAIL_PITCH: f64 = 1.2;
/// The id of the room the plans call the airlock, whose module is banded.
pub const AIRLOCK: &str = "airlock";
/// What a floodlight's instance id starts with: the game hangs a light at
/// each, out of its `+Z`.
pub const FLOOD: &str = "flood-";
/// How far a viewport's glow stands out of the wall's outer face.
pub const GLOW_OFF: f64 = 0.005;

/// What the plating's UVs are scaled by: its graph's two-metre repeat
/// drawn at about four and a half metres.
pub const PANEL_SCALE: [f64; 2] = [0.45, 0.45];

/// The slots the skin wears beyond the kit's palette, and their keys.
pub const SLOTS: [(&str, &str); 2] = [
    ("hull-panel", "station:hull-panel"),
    ("window-lit", "station:window-lit"),
];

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

/// A box from `min` to `max`, its edges chamfered by `bevel`.
fn bevelled(min: [f64; 3], max: [f64; 3], bevel: f64) -> Geometry {
    Geometry::chamfered_cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]], bevel)
        .placed(Pose::at(min))
}

/// Every one of `rects` grown by `grow` in `[x, z]`, from `y` to `y`, as
/// one solid, each box chamfered by `bevel` if one is given.
fn grown(rects: &[Rect], grow: [f64; 2], [y0, y1]: [f64; 2], bevel: Option<f64>) -> Geometry {
    join(rects.iter().map(|[lo, hi]| {
        let min = [lo[0] - grow[0], y0, lo[1] - grow[1]];
        let max = [hi[0] + grow[0], y1, hi[1] + grow[1]];
        match bevel {
            Some(bevel) => bevelled(min, max, bevel),
            None => boxed(min, max),
        }
    }))
}

/// What every piece of the skin is cut back to: the rooms and walls of
/// every built section, full height and more.
fn rooms_of(sections: &[Section]) -> Geometry {
    let all: Vec<Rect> = sections.iter().flat_map(rects).collect();
    grown(&all, [0.0, 0.0], [-10.0, 20.0], None)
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

/// The box round `opening`, `clear` past it on every side and from half a
/// metre inside the wall's outer face to 1.1 m out of it, and `below` metres
/// further down under it. Its depth is 1.6 m, the coarsest level's feature
/// size, so the hole it cuts stays open at every level.
fn keep_out(opening: &Opening, clear: f64, below: f64) -> Geometry {
    let [width, height] = opening.size;
    let across = width * 0.5 + clear;
    let up = height * 0.5 + clear;
    let low = on_opening(opening, [-across, -up - below, -0.5]);
    let high = on_opening(opening, [across, up, 1.1]);
    corners(low, high)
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

/// The surround and the hood of `opening`: a bevelled frame
/// [`SURROUND`] past the opening and [`SURROUND_DEPTH`] out of the wall,
/// its hole flaring out at forty-five degrees from the opening's own edge,
/// so a view out of the viewport meets nothing it did not meet before; and
/// a sloped hood over it [`HOOD`] out.
fn surround(opening: &Opening) -> Geometry {
    let [width, height] = opening.size;
    let half = [width * 0.5 + SURROUND, height * 0.5 + SURROUND];
    let depth = SURROUND_DEPTH;
    let outer = Geometry::hull(octagon(opening, half, 0.16, 0.0).into_iter().chain(octagon(
        opening,
        [half[0] - 0.08, half[1] - 0.08],
        0.12,
        depth,
    )));
    let inner = [width * 0.5 + 0.01, height * 0.5 + 0.01];
    let flare = depth + 0.1;
    let hole = Geometry::hull(
        octagon(opening, inner, 0.1, -0.05)
            .into_iter()
            .chain(octagon(
                opening,
                [inner[0] + flare, inner[1] + flare],
                0.2,
                depth + 0.05,
            )),
    );
    let top = half[1] - 0.02;
    let side = half[0];
    let hood = Geometry::hull(
        [
            [-side, top, 0.0],
            [side, top, 0.0],
            [-side, top + 0.12, 0.0],
            [side, top + 0.12, 0.0],
            [-side + 0.1, top - 0.06, HOOD],
            [side - 0.1, top - 0.06, HOOD],
            [-side + 0.1, top + 0.02, HOOD],
            [side - 0.1, top + 0.02, HOOD],
        ]
        .map(|point| on_opening(opening, point)),
    );
    join([outer.subtract(hole), hood])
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

/// A junction where `section` meets a section at least as wide: the plane
/// of the two walls, which way the other lies along `x` (`1.0` east), and
/// `section`'s own reach across the spine there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Junction {
    /// The plane of the two outer walls, back to back.
    pub x: f64,
    /// Which way the wider section lies: `1.0` east, `-1.0` west.
    pub towards: f64,
    /// The narrower section's outer wall faces across the spine there,
    /// `[south, north]`.
    pub across: [f64; 2],
}

/// The reach across the spine of the rooms of `rects` whose end along `x`
/// is at `x`.
fn across_at(rects: &[Rect], x: f64, east: bool) -> Option<[f64; 2]> {
    rects
        .iter()
        .filter(|[lo, hi]| ((if east { hi[0] } else { lo[0] }) - x).abs() < 1e-6)
        .map(|[lo, hi]| [lo[1], hi[1]])
        .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
}

/// Each junction at which `section` is the narrower of the two, or as wide
/// and the western: the sections it collars.
#[must_use]
pub fn junctions(section: &Section, sections: &[Section]) -> Vec<Junction> {
    let mine = rects(section);
    let [lo, hi] = bounds(&mine);
    let mut out = Vec::new();
    for other in sections.iter().filter(|other| other.id != section.id) {
        let theirs = rects(other);
        let [olo, ohi] = bounds(&theirs);
        for (x, towards, their_x) in [(hi[0], 1.0, olo[0]), (lo[0], -1.0, ohi[0])] {
            if (x - their_x).abs() > 1e-6 {
                continue;
            }
            let east = towards > 0.0;
            let (Some(ours), Some(other)) =
                (across_at(&mine, x, east), across_at(&theirs, x, !east))
            else {
                continue;
            };
            let narrower = ours[1] - ours[0] < other[1] - other[0] - 1e-6
                || ((ours[1] - ours[0]) - (other[1] - other[0])).abs() <= 1e-6 && east;
            if narrower {
                out.push(Junction {
                    x,
                    towards,
                    across: ours,
                });
            }
        }
    }
    out
}

/// The collar at `junction`, round a section from `belly` to `roof`.
fn collar(junction: &Junction, [belly, roof]: [f64; 2]) -> Geometry {
    let [z0, z1] = junction.across;
    let [inside, outside] = COLLAR;
    let (x0, x1) = if junction.towards > 0.0 {
        (junction.x - COLLAR_WIDTH, junction.x)
    } else {
        (junction.x, junction.x + COLLAR_WIDTH)
    };
    bevelled(
        [x0, belly - outside, z0 - outside],
        [x1, roof + outside, z1 + outside],
        0.2,
    )
    .subtract(boxed(
        [x0 - 1.0, belly - inside, z0 - inside],
        [x1 + 1.0, roof + inside, z1 + inside],
    ))
}

/// The latches round a collar's face: two along each side.
fn latches(junction: &Junction, [belly, roof]: [f64; 2]) -> Geometry {
    let [z0, z1] = junction.across;
    let r = f64::midpoint(COLLAR[0], COLLAR[1]);
    let face = junction.x - junction.towards * COLLAR_WIDTH;
    let x = |depth: f64| [face - junction.towards * depth, face];
    let block = |y: f64, z: f64| {
        let [a, b] = x(0.1);
        bevelled(
            [a.min(b) - 0.005, y - 0.15, z - 0.15],
            [a.max(b) + 0.005, y + 0.15, z + 0.15],
            0.02,
        )
    };
    let (ym, zm) = (f64::midpoint(belly, roof), f64::midpoint(z0, z1));
    let (zq, yq) = ((z1 - z0) * 0.25, (roof - belly) * 0.25);
    join([
        block(roof + r, zm - zq),
        block(roof + r, zm + zq),
        block(belly - r, zm - zq),
        block(belly - r, zm + zq),
        block(ym - yq.min(0.6), z1 + r),
        block(ym + yq.min(0.6), z1 + r),
        block(ym - yq.min(0.6), z0 - r),
        block(ym + yq.min(0.6), z0 - r),
    ])
}

/// The plating's seams on every outer face of `rects`: one along each
/// wall at `seam`'s height, and one up each wall in the middle of every
/// bay. Each is a groove a few centimetres across, so the first coarse
/// level drops it.
fn seams(rects: &[Rect], seam: f64, [y0, y1]: [f64; 2]) -> Geometry {
    let deep = [-0.02, PLATING + 0.03];
    let half = SEAM * 0.5;
    let mut cuts = Vec::new();
    for [lo, hi] in rects {
        for (z, out) in [(lo[1], -1.0), (hi[1], 1.0)] {
            let (a, b) = (z + out * deep[0], z + out * deep[1]);
            let (za, zb) = (a.min(b), a.max(b));
            cuts.push(boxed(
                [lo[0] - 0.1, seam - half, za],
                [hi[0] + 0.1, seam + half, zb],
            ));
            for x in multiples(POST_PITCH, lo[0], hi[0], 0.3) {
                let x = x + POST_PITCH * 0.5;
                if x < hi[0] - 0.3 {
                    cuts.push(boxed([x - half, y0 - 0.1, za], [x + half, y1 + 0.1, zb]));
                }
            }
        }
        for (x, out) in [(lo[0], -1.0), (hi[0], 1.0)] {
            let (a, b) = (x + out * deep[0], x + out * deep[1]);
            let (xa, xb) = (a.min(b), a.max(b));
            cuts.push(boxed(
                [xa, seam - half, lo[1] - 0.1],
                [xb, seam + half, hi[1] + 0.1],
            ));
        }
    }
    join(cuts)
}

/// The handrails along the top beams of `rects`' long walls, on stand-offs
/// every [`RAIL_PITCH`], at `roof`'s top.
fn rails(rects: &[Rect], roof: f64) -> Geometry {
    let top = roof + 0.03;
    let rail = top + RAIL[1];
    let mut solids = Vec::new();
    for [lo, hi] in rects {
        for z in [lo[1] - RAIL[0], hi[1] + RAIL[0]] {
            let (x0, x1) = (lo[0] + 0.3, hi[0] - 0.3);
            if x1 - x0 < 0.6 {
                continue;
            }
            solids.push(Geometry::cylinder(0.025, x1 - x0, 6).placed(
                Pose::at([x0, rail, z]).rotated(ashlar::glam::DQuat::from_rotation_z(
                    -std::f64::consts::FRAC_PI_2,
                )),
            ));
            let mut x = x0;
            while x <= x1 + 1e-6 {
                solids.push(
                    Geometry::cylinder(0.02, RAIL[1] + 0.02, 6).placed(Pose::at([
                        x,
                        top - 0.01,
                        z,
                    ])),
                );
                x += RAIL_PITCH;
            }
        }
    }
    join(solids)
}

/// The hazard bands round a module `rect` from `belly` to `roof`: one in
/// from each end, over the beams and across the roof.
fn bands(rect: &Rect, [belly, roof]: [f64; 2]) -> Geometry {
    let [lo, hi] = *rect;
    let reach = BEAM + 0.04;
    let mut solids = Vec::new();
    for (x0, x1) in [(lo[0] + 0.45, lo[0] + 0.85), (hi[0] - 0.85, hi[0] - 0.45)] {
        solids.push(
            boxed(
                [x0, belly - 0.07, lo[1] - reach],
                [x1, roof + 0.07, hi[1] + reach],
            )
            .subtract(boxed([x0 - 1.0, belly, lo[1]], [x1 + 1.0, roof, hi[1]])),
        );
        solids.push(boxed([x0, roof, lo[1]], [x1, roof + 0.04, hi[1]]));
    }
    join(solids)
}

/// A beacon on a short post, standing on `at`.
fn beacon(at: [f64; 3]) -> Geometry {
    join([
        Geometry::cylinder(0.05, 0.18, 8).placed(Pose::at(at)),
        Geometry::ball(0.11, 4).placed(Pose::at([at[0], at[1] + 0.26, at[2]])),
    ])
}

/// How far out of a wall's face a floodlight's lens stands, and how high
/// over the roof's top.
pub const FLOOD_OUT: [f64; 2] = [2.2, 1.2];
/// The longest run of shaded wall one floodlight lights.
pub const FLOOD_RUN: f64 = 12.0;
/// The shortest run of shaded wall that gets one.
pub const FLOOD_LEAST: f64 = 5.0;

/// The runs of `rects`' outer walls that face `way` (`[0, 1]` north or
/// `[1, 0]` east), with no room of `all` in front of them: each run's
/// wall plane, and its ends along the wall.
fn facing_runs(rects: &[Rect], all: &[Rect], way: [f64; 2]) -> Vec<(f64, [f64; 2])> {
    let north = way[1] > 0.5;
    let mut planes: Vec<(f64, Vec<[f64; 2]>)> = Vec::new();
    for [lo, hi] in rects {
        let (plane, span) = if north {
            (hi[1], [lo[0], hi[0]])
        } else {
            (hi[0], [lo[1], hi[1]])
        };
        match planes.iter_mut().find(|(p, _)| (p - plane).abs() < 1e-6) {
            Some((_, spans)) => spans.push(span),
            None => planes.push((plane, vec![span])),
        }
    }
    let covered = |plane: f64, along: f64| {
        let [x, z] = if north {
            [along, plane + 0.1]
        } else {
            [plane + 0.1, along]
        };
        all.iter()
            .any(|[lo, hi]| x > lo[0] && x < hi[0] && z > lo[1] && z < hi[1])
    };
    let mut out = Vec::new();
    for (plane, spans) in planes {
        let lo = spans.iter().map(|s| s[0]).fold(f64::INFINITY, f64::min);
        let hi = spans.iter().map(|s| s[1]).fold(f64::NEG_INFINITY, f64::max);
        let step = 0.1;
        let mut run: Option<f64> = None;
        let mut at = lo + step * 0.5;
        while at < hi + step {
            let wall = at < hi && spans.iter().any(|s| at > s[0] && at < s[1]);
            let open = wall && !covered(plane, at);
            match (run, open) {
                (None, true) => run = Some(at - step * 0.5),
                (Some(start), false) => {
                    out.push((plane, [start, at - step * 0.5]));
                    run = None;
                }
                _ => {}
            }
            at += step;
        }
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

/// The floodlights that light `section`'s shaded walls, the ones facing
/// north and east, where the sun never reaches: one on a boom off the top
/// beam for every [`FLOOD_RUN`] of a run of wall at least [`FLOOD_LEAST`]
/// long with nothing in front of it. Answers each lens's place and the
/// way it points, at the wall's middle height, and the booms.
fn floods(
    section: &Section,
    sections: &[Section],
    h: &Heights,
) -> (Vec<([f64; 3], [f64; 3])>, Vec<Geometry>) {
    let mine = rects(section);
    let all: Vec<Rect> = sections.iter().flat_map(rects).collect();
    let mut lenses = Vec::new();
    let mut booms = Vec::new();
    for way in [[0.0, 1.0], [1.0, 0.0]] {
        for (plane, [a, b]) in facing_runs(&mine, &all, way) {
            let length = b - a;
            if length < FLOOD_LEAST {
                continue;
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few floods along a few metres of wall"
            )]
            let count = (length / FLOOD_RUN).ceil().max(1.0) as u32;
            for k in 0..count {
                let along = a + length * (f64::from(k) + 0.5) / f64::from(count);
                let at = |out: f64, y: f64| {
                    if way[1] > 0.5 {
                        [along, y, plane + out]
                    } else {
                        [plane + out, y, along]
                    }
                };
                let lens = at(FLOOD_OUT[0], h.roof + FLOOD_OUT[1]);
                let target = at(0.0, h.floor + h.clear * 0.5);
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
                booms.push(strut(at(0.25, h.roof + 0.02), stub, 0.12));
                lenses.push((lens, aim));
            }
        }
    }
    (lenses, booms)
}

/// The middle of a section's outline in plan, where its skin is placed.
#[must_use]
pub fn middle(section: &Section) -> [f64; 2] {
    let [lo, hi] = bounds(&rects(section));
    [f64::midpoint(lo[0], hi[0]), f64::midpoint(lo[1], hi[1])]
}

/// The chamfered beams along the top and the foot of every outer wall of
/// `rects`, before the rooms are cut back out.
fn beams(rects: &[Rect], h: &Heights) -> Geometry {
    let ceiling = h.floor + h.clear;
    join([
        grown(
            rects,
            [BEAM, BEAM],
            [ceiling - BEAM_DROP, h.roof + 0.03],
            Some(BEAM_BEVEL),
        ),
        grown(
            rects,
            [BEAM, BEAM],
            [h.belly - 0.03, h.belly + FOOT_RISE],
            Some(BEAM_BEVEL),
        ),
    ])
}

/// The ring frames at every rib of the roof, the posts on the end walls at
/// [`POST_PITCH`] and a post at every outer corner of `rects`, from under
/// the belly's ribs to over the roof's, before the rooms are cut back out.
fn frames(rects: &[Rect], h: &Heights) -> Geometry {
    let span = [
        h.belly - hull::RIB_HEIGHT - 0.01,
        h.roof + hull::RIB_HEIGHT + 0.01,
    ];
    let [lo, hi] = bounds(rects);
    let half = FRAME_WIDTH * 0.5;
    let along: Vec<Geometry> = multiples(hull::RIB_PITCH, lo[0], hi[0], 0.2)
        .into_iter()
        .map(|x| {
            boxed(
                [x - half, span[0], lo[1] - 2.0],
                [x + half, span[1], hi[1] + 2.0],
            )
        })
        .collect();
    let across: Vec<Geometry> = multiples(POST_PITCH, lo[1], hi[1], 0.6)
        .into_iter()
        .map(|z| {
            boxed(
                [lo[0] - 2.0, span[0], z - half],
                [hi[0] + 2.0, span[1], z + half],
            )
        })
        .collect();
    let mut framing = Vec::new();
    if !along.is_empty() {
        framing.push(join(along).intersect(grown(rects, [0.0, FRAME], span, None)));
    }
    if !across.is_empty() {
        framing.push(join(across).intersect(grown(rects, [FRAME, 0.0], span, None)));
    }
    // The corners: what the ring grown both ways holds that neither the
    // ring grown along `x` nor the one grown along `z` does.
    let taller = [span[0] - 1.0, span[1] + 1.0];
    framing.push(
        grown(rects, [FRAME, FRAME], span, Some(0.06))
            .subtract(grown(rects, [FRAME, 0.0], taller, None))
            .subtract(grown(rects, [0.0, FRAME], taller, None)),
    );
    join(framing)
}

/// The plating over the walls of `rects` between the beams, with its seams,
/// before the rooms are cut back out.
fn plating(rects: &[Rect], h: &Heights) -> Geometry {
    let span = [
        h.belly + FOOT_RISE - 0.02,
        h.floor + h.clear - BEAM_DROP + 0.02,
    ];
    grown(rects, [PLATING, PLATING], span, None).subtract(seams(
        rects,
        f64::midpoint(span[0], span[1]),
        span,
    ))
}

/// The skin of `section` among `sections`: one part in building space
/// moved so that the middle of the section's outline is its origin, and the
/// instance that puts it back.
///
/// # Errors
///
/// A section with no rooms, or what the part refuses.
pub fn skin(section: &Section, sections: &[Section]) -> Result<(Part, Vec<Instance>)> {
    let rects = rects(section);
    let h = heights(section)?;
    let [mx, mz] = middle(section);
    let home = |geometry: Geometry| moved(geometry, [-mx, 0.0, -mz]);
    let rooms = || rooms_of(sections);
    let openings = hull::openings(section);
    let keep_outs =
        |clear: f64, below: f64| join(openings.iter().map(|o| keep_out(o, clear, below)));

    let beams = beams(&rects, &h).subtract(rooms());
    let mut frames = frames(&rects, &h).subtract(rooms());
    let mut plating = plating(&rects, &h).subtract(rooms());
    if !openings.is_empty() {
        // A frame stops at the top beam over a viewport and does not stand
        // on under it: a stub between the sill and the foot beam read as a
        // block left on the wall.
        frames = frames.subtract(keep_outs(FRAME_CLEAR, 10.0));
        plating = plating.subtract(keep_outs(SURROUND - 0.02, 0.0));
    }

    let mut part = Part::builder(format!("station:skin-{}", section.id))
        .element(Element::new("beams", home(beams), "hull").far())
        .element(Element::new("frames", home(frames), "rib").lod_size(1.0))
        .element(
            Element::new("plating", home(plating), "hull-panel")
                .uv(UvMode::Box)
                .uv_scale(PANEL_SCALE),
        )
        .element(
            Element::new(
                "rails",
                home(rails(&rects, h.roof).subtract(rooms())),
                "pipe-yellow",
            )
            .lod_size(0.0),
        );
    if !openings.is_empty() {
        part = part.element(
            Element::new(
                "surrounds",
                home(join(openings.iter().map(surround))),
                "bezel",
            )
            .lod_size(1.0),
        );
    }
    let junctions = junctions(section, sections);
    if !junctions.is_empty() {
        let extent = [h.belly, h.roof];
        part = part
            .element(
                Element::new(
                    "collars",
                    home(join(junctions.iter().map(|j| collar(j, extent))).subtract(rooms())),
                    "rib",
                )
                .far(),
            )
            .element(
                Element::new(
                    "latches",
                    home(join(junctions.iter().map(|j| latches(j, extent)))),
                    "hull",
                )
                .lod_size(0.0),
            );
    }
    let locks: Vec<Rect> = section
        .rooms
        .iter()
        .zip(&rects)
        .filter(|(room, _)| room.id == AIRLOCK)
        .map(|(_, rect)| *rect)
        .collect();
    if !locks.is_empty() {
        let extent = [h.belly, h.roof];
        let banded = join(locks.iter().map(|rect| bands(rect, extent)));
        let lamps = join(locks.iter().flat_map(|[lo, hi]| {
            let x = f64::midpoint(lo[0], hi[0]);
            [lo[1] - 0.24, hi[1] + 0.24].map(|z| beacon([x, h.roof + 0.03, z]))
        }));
        part = part
            .element(Element::new("bands", home(banded.subtract(rooms())), "hazard").lod_size(1.0))
            .element(Element::new("beacons", home(lamps), "lamp-red").lod_size(1.0));
    }
    let (lenses, booms) = floods(section, sections, &h);
    if !booms.is_empty() {
        part = part.element(Element::new("booms", home(join(booms)), "rib").lod_size(1.0));
    }
    let part = part.collated().build()?;
    let mut instances = vec![
        Instance::new(format!("skin-{}", section.id), part.id.clone())
            .placed(Pose::at([mx, 0.0, mz])),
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

/// The glow of `section`'s viewports seen from far off: a pane a little
/// proud of each opening's outer face, lit as the room's light shows from
/// outside. It is a stand-in from the first coarse level, so it draws only
/// where the section no longer draws its rooms, and never where the eye can
/// see through the real pane. `None` for a section with no viewport.
///
/// It is the section's own, so it goes dark with the section's power.
///
/// # Errors
///
/// What the part refuses.
pub fn glow(section: &Section) -> Result<Option<(Part, Instance)>> {
    let openings = hull::openings(section);
    if openings.is_empty() {
        return Ok(None);
    }
    let [mx, mz] = middle(section);
    let panes = join(openings.iter().map(|o| {
        let [width, height] = o.size;
        corners(
            on_opening(o, [-width * 0.5, -height * 0.5, GLOW_OFF]),
            on_opening(o, [width * 0.5, height * 0.5, GLOW_OFF + 0.01]),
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
