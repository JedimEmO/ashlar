//! Cloth that hangs: a banner on a rod, a cloak on a peg, washing on a line, an awning on its
//! frame, a cover tied over a crock's mouth.
//!
//! [`hang`] is [`drape`] with the work a family would otherwise repeat each time: the pins
//! a hold makes, a wall behind the cloth, settings by the weight of the stuff, and a ladder
//! of calmer tries for when the first one folds through itself. A hanging sheet starts
//! where it will end, so it settles in a fraction of the steps a fall onto a bed takes.
//!
//! ```
//! use ashlar_cloth::{HangSpec, Hold, Weight, hang};
//!
//! // A 40 by 60 cm banner on a rod 4 cm in front of a wall.
//! let banner = hang(&HangSpec {
//!     size: [0.4, 0.6],
//!     spacing: 0.05,
//!     thickness: 0.003,
//!     weight: Weight::Heavy,
//!     hold: Hold::Rod { from: [-0.22, 1.8, 0.04], to: [0.22, 1.8, 0.04], gather: 1.0 },
//!     behind: Some([[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]]),
//!     colliders: Vec::new(),
//!     rumple: None,
//!     seed: 1,
//! })?;
//! assert!(banner.points.iter().all(|p| p[2] > 0.0 && p[1] < 1.81));
//! # Ok::<(), ashlar::ValidationError>(())
//! ```

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plan points, corners and sizes, named as the drawings name them"
)]

use ashlar::glam::{DMat3, DQuat, DVec3};
use ashlar::{GridBack, Pose, Spine3D, ValidationError};
use serde::{Deserialize, Serialize};

use crate::drape::{ClothSpec, Collider, Draped, Edge, Pin, Rumple, drape};

/// How far in front of the plane behind it a hanging sheet starts, in thicknesses.
const OFF_WALL: f64 = 2.0;
/// Stations of a line's catenary, for finding where a peg holds.
const LINE_STATIONS: u32 = 64;
/// How much of the near edge a peg or a loop grips either side of its point, metres.
const PEG_GRIP: f64 = 0.02;

/// A cloth that hangs: a banner, a wall hanging, a cloak on a peg, washing on a line, an awning.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HangSpec {
    /// Rest size `[across, along]`, metres; `along` hangs down from the held edge.
    pub size: [f64; 2],
    /// Particle spacing, metres; 0.03 to 0.06.
    pub spacing: f64,
    /// Thickness of the solid, metres.
    pub thickness: f64,
    /// How stiff and heavy.
    pub weight: Weight,
    /// What holds it.
    pub hold: Hold,
    /// A wall behind it, `[point, normal]`, part frame: it hangs in front of the plane.
    pub behind: Option<[[f64; 3]; 2]>,
    /// Anything else it falls on.
    pub colliders: Vec<Collider>,
    /// Seeded rumple before it falls.
    pub rumple: Option<Rumple>,
    /// Seeds the rumple.
    pub seed: u64,
}

/// Presets of stretch, bend and friction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Weight {
    /// Linen washing and sheets.
    Linen,
    /// A wool cloak or blanket.
    Wool,
    /// An awning or a sail.
    Canvas,
    /// A tapestry or banner on a rod.
    Heavy,
}

impl Weight {
    /// Bend compliance, friction, steps and constraint passes.
    fn settings(self) -> (f64, f64, u32, u32) {
        match self {
            Self::Linen => (1e-3, 0.6, 240, 12),
            Self::Wool => (4e-3, 0.7, 240, 12),
            Self::Canvas => (2e-4, 0.5, 240, 16),
            Self::Heavy => (1e-4, 0.5, 300, 16),
        }
    }
}

/// What holds a hanging cloth, part frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Hold {
    /// The near edge along a rod from `from` to `to`; `gather` in `(0, 1]` is the rod's share of
    /// the edge's length, so less than one pleats it.
    ///
    /// The held run is centred on the rod, `gather` times the sheet's width long.
    Rod {
        /// One end of the rod.
        from: [f64; 3],
        /// The other end.
        to: [f64; 3],
        /// The held run's length over the edge's.
        gather: f64,
    },
    /// The near edge pegged at `pegs` (shares of its length) to points on a line from `from` to
    /// `to` sagging `sag` metres at its middle (the line's own catenary).
    ///
    /// The near edge spans the line: share 0 at `from`, share 1 at `to`. A washing line of
    /// several pieces hangs each from its own stretch of the line.
    Line {
        /// Where the edge's share 0 is held.
        from: [f64; 3],
        /// Where its share 1 is.
        to: [f64; 3],
        /// The line's dip at its middle, metres.
        sag: f64,
        /// Shares of the edge's length a peg holds.
        pegs: Vec<f64>,
    },
    /// The near edge along `near` and the far edge along `far`: an awning.
    Frame {
        /// The segment the near edge is held along.
        near: [[f64; 3]; 2],
        /// The segment the far edge is held along.
        far: [[f64; 3]; 2],
    },
    /// One rest point `from` (metres on the sheet) held at `at`, and, if `shoulders` is set, two
    /// more at that half-width either side on the same row held level with it: a garment on a peg.
    ///
    /// A point within a spacing of the near edge is on it, and the sheet hangs down from it:
    /// a loop grips a few centimetres of the edge either side, and shoulders hold the edge
    /// between them. A point farther in, a cover held at its middle, lays the sheet flat over
    /// `at` to fall on what is under it.
    Hook {
        /// Where the point is held.
        at: [f64; 3],
        /// The point, `[across, along]` metres on the rest sheet.
        from: [f64; 2],
        /// The half-width of the shoulders, metres.
        shoulders: Option<f64>,
    },
}

fn refuse(path: &str, reason: impl Into<String>) -> ValidationError {
    ValidationError {
        path: path.into(),
        reason: reason.into(),
    }
}

fn finite3(p: [f64; 3]) -> bool {
    p.iter().all(|v| v.is_finite())
}

/// The cloth specs `hang` tries in order: as given; the rumple halved; no rumple; no rumple
/// and the bend doubled. A rung the same as one before it is left out.
///
/// # Errors
///
/// At `hang`: a size or spacing out of range, or a hold with no points.
pub fn hang_ladder(spec: &HangSpec) -> Result<Vec<ClothSpec>, ValidationError> {
    let first = cloth(spec)?;
    let calmer = |rumple: Option<Rumple>, bend: f64| ClothSpec {
        bend,
        rumple,
        ..first.clone()
    };
    let halved = first.rumple.map(|r| Rumple {
        amplitude: r.amplitude * 0.5,
        ..r
    });
    let mut rungs = vec![first.clone()];
    for rung in [
        calmer(halved, first.bend),
        calmer(None, first.bend),
        calmer(None, first.bend * 2.0),
    ] {
        if !rungs.contains(&rung) {
            rungs.push(rung);
        }
    }
    Ok(rungs)
}

/// Hang the cloth. Builds a [`ClothSpec`] with the pins `hold` makes, a [`Collider::Plane`] for
/// `behind`, steps and iterations by `weight`, and tries in order: as given; rumple halved; no
/// rumple; no rumple and bend doubled ([`hang_ladder`]). The first that [`drape`] accepts and
/// that does not cross itself ([`ashlar::grid::crossing_triangles`]) is answered. Same spec,
/// same bytes.
///
/// # Errors
///
/// At `hang`: what `drape` refuses for every step of the ladder (the last refusal, its path
/// under `hang.`), a size or spacing out of range, or a hold with no points.
pub fn hang(spec: &HangSpec) -> Result<Draped, ValidationError> {
    let mut last = None;
    for rung in hang_ladder(spec)? {
        match drape(&rung).and_then(uncrossed) {
            Ok(draped) => return Ok(draped),
            Err(error) => last = Some(error),
        }
    }
    let error = last.unwrap_or_else(|| refuse("cloth", "no drape was tried"));
    Err(refuse(&format!("hang.{}", error.path), error.reason))
}

/// The particles' columns across a sheet of `spec`, as the solver lays them.
fn columns(spec: &HangSpec) -> usize {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a size over a spacing, both checked finite and positive first"
    )]
    let count = ((spec.size[0] / spec.spacing).round() as usize).max(1) + 1;
    count
}

/// The shares `[first, last]` of the near edge's particles within `half` metres of `share`,
/// or the nearest one alone.
fn grip(spec: &HangSpec, share: f64, half: f64) -> [f64; 2] {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a particle count far below 2^52"
    )]
    let last = (columns(spec) - 1) as f64;
    let reach = half / spec.size[0];
    let lo = ((share - reach) * last).ceil().max(0.0);
    let hi = ((share + reach) * last).floor().min(last);
    if lo > hi {
        let nearest = (share * last).round().clamp(0.0, last) / last;
        [nearest, nearest]
    } else {
        [lo / last, hi / last]
    }
}

/// The near edge's run from share `s` to `e` held along `a` to `b`.
fn run(s: f64, e: f64, a: DVec3, b: DVec3) -> Pin {
    Pin::Edge {
        edge: Edge::Near,
        along: [s, e],
        to: [a.to_array(), b.to_array()],
    }
}

/// The drape, if its thickened sheet does not pass through itself.
fn uncrossed(draped: Draped) -> Result<Draped, ValidationError> {
    let mesh = ashlar::grid::tessellate(
        &draped.points,
        draped.columns,
        &draped.uvs,
        &GridBack::Thickness(draped.thickness),
        45.0,
    )
    .map_err(|reason| refuse("cloth", reason))?;
    match ashlar::grid::crossing_triangles(&mesh.positions, &mesh.indices) {
        None => Ok(draped),
        Some((a, b)) => Err(refuse(
            "cloth",
            format!("the thickened sheet passes through itself at triangles {a} and {b}"),
        )),
    }
}

/// A pose whose X runs along `across`, whose Z (the sheet's `along`) runs along `down`, with
/// its corner at `corner`; `down` is made square to `across`.
fn sheet_pose(corner: DVec3, across: DVec3, down: DVec3) -> Option<Pose> {
    let x = across.try_normalize()?;
    let z = (down - x * down.dot(x)).try_normalize()?;
    let y = z.cross(x);
    Some(Pose {
        translation: corner,
        rotation: DQuat::from_mat3(&DMat3::from_cols(x, y, z)).normalize(),
    })
}

/// The first rung: pins, start pose and colliders for the hold, settings for the weight.
#[allow(
    clippy::too_many_lines,
    reason = "one arm a hold, each refused at its own path"
)]
fn cloth(spec: &HangSpec) -> Result<ClothSpec, ValidationError> {
    let [w, l] = spec.size;
    if !(w.is_finite() && l.is_finite() && w > 0.0 && l > 0.0) {
        return Err(refuse(
            "hang.size",
            "a hanging cloth's size is finite and positive",
        ));
    }
    if !(spec.spacing.is_finite() && (0.01..=0.2).contains(&spec.spacing)) {
        return Err(refuse(
            "hang.spacing",
            "spacing is finite and in 0.01 to 0.2 m",
        ));
    }
    if w < spec.spacing || l < spec.spacing {
        return Err(refuse(
            "hang.size",
            "a sheet is at least one spacing across and along",
        ));
    }
    let wall = match spec.behind {
        Some([point, normal]) => {
            let n = DVec3::from_array(normal);
            if !(finite3(point) && finite3(normal)) || n.length() < 1e-9 {
                return Err(refuse(
                    "hang.behind",
                    "a wall is a finite point and a normal",
                ));
            }
            Some((DVec3::from_array(point), n.normalize()))
        }
        None => None,
    };
    // The side the sheet's front faces: away from the wall, or +Z with none.
    let front = wall.map_or(DVec3::Z, |(_, n)| n);
    let off = front * spec.thickness * OFF_WALL;
    let no_points = || refuse("hang.hold", "the hold holds no points of the sheet");
    let (start, pins) = match &spec.hold {
        Hold::Rod { from, to, gather } => {
            if !(finite3(*from) && finite3(*to) && gather.is_finite()) {
                return Err(refuse("hang.hold", "a rod is finite"));
            }
            if !(*gather > 0.0 && *gather <= 1.0) {
                return Err(refuse("hang.hold", "a rod's gather is within (0, 1]"));
            }
            let (a, b) = (DVec3::from_array(*from), DVec3::from_array(*to));
            let along = (b - a).try_normalize().ok_or_else(no_points)?;
            // Laid so the sheet's front faces away from the wall.
            let along = if DVec3::NEG_Y.cross(along).dot(front) < 0.0 {
                -along
            } else {
                along
            };
            let middle = (a + b) * 0.5;
            let run = along * (w * gather * 0.5);
            let (s, e) = (middle - run, middle + run);
            let pose = sheet_pose(s + off, along, DVec3::NEG_Y).ok_or_else(no_points)?;
            let pin = Pin::Edge {
                edge: Edge::Near,
                along: [0.0, 1.0],
                to: [s.to_array(), e.to_array()],
            };
            (pose, vec![pin])
        }
        Hold::Line {
            from,
            to,
            sag,
            pegs,
        } => {
            if !(finite3(*from) && finite3(*to) && sag.is_finite() && *sag >= 0.0) {
                return Err(refuse(
                    "hang.hold",
                    "a line is finite and sags zero or more",
                ));
            }
            if pegs.is_empty() {
                return Err(no_points());
            }
            if pegs
                .iter()
                .any(|p| !(p.is_finite() && (0.0..=1.0).contains(p)))
            {
                return Err(refuse("hang.hold", "a peg is a share of the edge, 0 to 1"));
            }
            let (a, b) = (DVec3::from_array(*from), DVec3::from_array(*to));
            let line = Spine3D::catenary(*from, *to, *sag, LINE_STATIONS)
                .evaluate("hang.hold")
                .map_err(|_| no_points())?;
            let at = |share: f64| {
                let x = share * f64::from(LINE_STATIONS);
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a share in 0..=1 of 64 stations"
                )]
                let k = (x.floor() as usize).min(line.len() - 2);
                #[allow(clippy::cast_precision_loss, reason = "a station index under 64")]
                let t = x - k as f64;
                DVec3::from_array(line[k]).lerp(DVec3::from_array(line[k + 1]), t)
            };
            let pose = sheet_pose(a + off, b - a, DVec3::NEG_Y).ok_or_else(no_points)?;
            // A peg grips a few centimetres of the edge, laid along the line there: one
            // particle alone would carry its share of the piece and stretch its edges.
            let mut pins = Vec::new();
            let mut last = -1.0;
            for share in pegs {
                let [s, e] = grip(spec, *share, PEG_GRIP);
                if s <= last + 1e-9 {
                    return Err(refuse("hang.hold", "two pegs grip one stretch of the edge"));
                }
                last = e;
                pins.push(run(s, e, at(s), at(e)));
            }
            (pose, pins)
        }
        Hold::Frame { near, far } => {
            if !near.iter().chain(far).all(|p| finite3(*p)) {
                return Err(refuse("hang.hold", "a frame is finite"));
            }
            let [n0, n1] = near.map(DVec3::from_array);
            let [f0, f1] = far.map(DVec3::from_array);
            if n0.distance(n1) < 1e-9 || f0.distance(f1) < 1e-9 {
                return Err(no_points());
            }
            // Started dipping from the near edge toward the far one by as much as the sheet
            // is longer than the gap, so it buckles down and not up.
            let gap = (f0 + f1) * 0.5 - (n0 + n1) * 0.5;
            let dip = (l * l - gap.length_squared()).max(0.0).sqrt();
            let pose = sheet_pose(n0, n1 - n0, gap + DVec3::NEG_Y * dip).ok_or_else(no_points)?;
            let pins = vec![
                Pin::Edge {
                    edge: Edge::Near,
                    along: [0.0, 1.0],
                    to: [n0.to_array(), n1.to_array()],
                },
                Pin::Edge {
                    edge: Edge::Far,
                    along: [0.0, 1.0],
                    to: [f0.to_array(), f1.to_array()],
                },
            ];
            (pose, pins)
        }
        Hold::Hook {
            at,
            from,
            shoulders,
        } => {
            if !(finite3(*at) && from.iter().all(|v| v.is_finite())) {
                return Err(refuse("hang.hold", "a hook is finite"));
            }
            let on_sheet = |u: f64, v: f64| (0.0..=w).contains(&u) && (0.0..=l).contains(&v);
            if !on_sheet(from[0], from[1]) {
                return Err(refuse("hang.hold", "the hooked point is off the sheet"));
            }
            let hook = DVec3::from_array(*at);
            // Across the sheet, square to the way it faces, level.
            let across = front
                .cross(DVec3::NEG_Y)
                .try_normalize()
                .unwrap_or(DVec3::X);
            // A point within a spacing of the near edge is on it: the sheet hangs from it.
            let hanging = from[1] <= spec.spacing;
            let pose = if hanging {
                let corner = hook - across * from[0] + off;
                sheet_pose(corner, across, DVec3::NEG_Y)
            } else {
                // Flat, a thickness over the point, to fall on what is under it.
                let along = across.cross(DVec3::Y);
                let corner = hook - across * from[0] - along * from[1] + DVec3::Y * spec.thickness;
                sheet_pose(corner, across, along)
            }
            .ok_or_else(no_points)?;
            let pins = match shoulders {
                Some(half) => {
                    if !(half.is_finite() && *half > 0.0) {
                        return Err(refuse(
                            "hang.hold",
                            "a hook's shoulders are a positive half-width",
                        ));
                    }
                    if !hanging {
                        return Err(refuse(
                            "hang.hold",
                            "a garment held by its shoulders hangs from its near edge",
                        ));
                    }
                    if !(on_sheet(from[0] - half, 0.0) && on_sheet(from[0] + half, 0.0)) {
                        return Err(refuse("hang.hold", "a shoulder is off the sheet"));
                    }
                    // It rests on its shoulders: the near edge between them is held level.
                    let [s, _] = grip(spec, (from[0] - half) / w, 0.0);
                    let [_, e] = grip(spec, (from[0] + half) / w, 0.0);
                    let rest = |share: f64| hook + across * (share * w - from[0]);
                    vec![run(s, e, rest(s), rest(e))]
                }
                None if hanging => {
                    // A loop over a peg holds a few centimetres either side of its point.
                    let [s, e] = grip(spec, from[0] / w, PEG_GRIP);
                    let rest = |share: f64| hook + across * (share * w - from[0]);
                    vec![run(s, e, rest(s), rest(e))]
                }
                None => vec![Pin::Point {
                    at: *from,
                    to: hook.to_array(),
                }],
            };
            (pose, pins)
        }
    };
    let mut colliders = spec.colliders.clone();
    if let Some((point, normal)) = wall {
        colliders.push(Collider::Plane {
            point: point.to_array(),
            normal: normal.to_array(),
        });
    }
    let (bend, friction, steps, iterations) = spec.weight.settings();
    Ok(ClothSpec {
        size: spec.size,
        spacing: spec.spacing,
        start,
        folds: Vec::new(),
        pins,
        colliders,
        thickness: spec.thickness,
        stretch: 0.0,
        bend,
        friction,
        rumple: spec.rumple,
        gravity: 9.81,
        steps,
        iterations,
        seed: spec.seed,
    })
}
