//! Runs: fences, walls and railings laid along a path over the ground.
//!
//! A run is laid in two steps. [`lay_run`] reads the path and the ground and answers where
//! every post stands, what ground each bay spans and where each gate hangs; nothing is made
//! yet. A [`RunStyle`] then makes the posts, bays and gates of one look, and [`build_run`]
//! gathers them into one part. So a wattle hurdle, a drystone wall and a sci-fi railing share
//! the laying, and differ only in what they make of it.
//!
//! Every leg between two corners is split into equal bays within the spec's range. Each post
//! and bay draws from its own stream, seeded by the spec's seed and its index, so a bay added
//! at the end of a run moves no other.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plan points, corners and sizes, named as the drawings name them"
)]

use ashlar::glam::{DVec2, DVec3};
use ashlar::{Element, Joint, Part, ValidationError};

use crate::arrange::refused;
use crate::id::{SplitMix64, fnv1a};

/// How far round a post its lowest ground is looked for, metres.
const POST_REACH: f64 = 0.15;
/// The ground is sampled along a bay at least this often, metres.
const SAMPLE_STEP: f64 = 0.25;
/// The fewest ground samples a bay carries, its ends included.
const MIN_SAMPLES: usize = 5;
/// The least fence an opening leaves between itself and a corner, metres.
const OPENING_MARGIN: f64 = 0.05;
/// The shortest bay anything lays, metres: a stub between a gate and a corner.
const MIN_BAY: f64 = 0.3;

/// A run laid along a path in plan.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSpec {
    /// Names the part, `run:{id}`, and every refusal, `runs[{id}]`.
    pub id: String,
    /// Plan points (x, z), building frame; at least two.
    pub path: Vec<[f64; 2]>,
    /// Whether the path closes back to its first point.
    pub closed: bool,
    /// `[shortest, longest]` bay, metres: each leg between corners is split into equal bays in it.
    pub bay: [f64; 2],
    /// Gaps in the run, with or without gates.
    pub openings: Vec<Opening>,
    /// Seeds every post's and bay's stream.
    pub seed: u64,
}

/// A gap in a run, with or without a gate.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    /// Names its gate's joint: `gate-{id}`.
    pub id: String,
    /// Metres along the path to its middle.
    pub at: f64,
    /// Its width between the gate posts, metres.
    pub width: f64,
    /// Its gate, or `None` for a plain gap.
    pub gate: Option<GateKind>,
}

/// How a gate hangs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GateKind {
    /// One leaf hinged at the opening's start (`hinge_at_start`) or end.
    Single {
        /// Whether the hinge is on the post at the opening's start.
        hinge_at_start: bool,
    },
    /// Two leaves meeting in the middle.
    Double,
}

/// What a post is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StationKind {
    /// The first or last post of an open run.
    End,
    /// Where the path turns.
    Corner,
    /// Between two bays of one leg.
    Line,
    /// Beside an opening.
    GatePost,
}

/// A post's place: the ground under its middle.
#[derive(Clone, Debug, PartialEq)]
pub struct Station {
    /// What the post is for.
    pub kind: StationKind,
    /// The ground under its middle, building frame.
    pub at: DVec3,
    /// Metres along the path.
    pub along: f64,
    /// Radians about +Y of the run's direction here (the bisector at a corner): a turn of
    /// `heading` about +Y takes +X onto it.
    pub heading: f64,
    /// The lowest ground within 0.15 m: where a post's foot goes.
    pub low: f64,
}

/// One bay between two stations.
#[derive(Clone, Debug, PartialEq)]
pub struct Bay {
    /// Its place in the run, from 0.
    pub index: u32,
    /// The ground under the post it starts at.
    pub from: DVec3,
    /// The ground under the post it ends at.
    pub to: DVec3,
    /// Its length in plan, metres.
    pub length: f64,
    /// Rise over run.
    pub grade: f64,
    /// Ground heights at `samples` evenly along it, ends included (at least 5).
    pub ground: Vec<f64>,
}

/// One gate, between its two posts.
#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    /// The opening's id.
    pub id: String,
    /// The ground under the post at the opening's start.
    pub from: DVec3,
    /// The ground under the post at its end.
    pub to: DVec3,
    /// The ground's rise per metre across the opening, toward the run's left: sampled half
    /// the opening's width either side of its middle, over the ground its leaves swing across.
    /// With the rise from `from` to `to`, it is the slope a leaf turns parallel to.
    pub cross: f64,
    /// How it hangs.
    pub kind: GateKind,
}

/// A laid run: its posts, bays and gates, in order along the path.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// Every post, in order along the path.
    pub stations: Vec<Station>,
    /// Every bay, in order along the path.
    pub bays: Vec<Bay>,
    /// Every gate, in order along the path.
    pub gates: Vec<Gate>,
}

/// The heading of a plan direction: the turn about +Y that takes +X onto it.
fn heading(direction: DVec2) -> f64 {
    (-direction.y).atan2(direction.x)
}

/// Lay posts, bays and gates along `spec.path` over the ground `height(x, z)`.
///
/// Each leg between corners is cut at its openings, and each piece of fence between is split
/// into equal bays: as few as keep each within `bay[1]`, or, where that makes them shorter
/// than `bay[0]`, as many as keep each at `bay[0]` or more. A piece between a gate and a
/// corner shorter than `bay[0]` is one short bay.
///
/// # Errors
///
/// At `runs[{id}]`: fewer than two points (three for a closed run), a point that is not
/// finite, `bay` not ordered or under 0.3 m, or a leg shorter than `bay[0]` that is not a
/// gate; at `runs[{id}].openings[{opening}]`, an opening past the path's end, across a
/// corner, over another opening or not wider than nothing.
#[allow(
    clippy::too_many_lines,
    reason = "checks the spec, then walks every leg cutting it at its openings"
)]
pub fn lay_run(spec: &RunSpec, height: &dyn Fn(f64, f64) -> f64) -> Result<Run, ValidationError> {
    let path = format!("runs[{}]", spec.id);
    let points: Vec<DVec2> = spec.path.iter().copied().map(DVec2::from_array).collect();
    let fewest = if spec.closed { 3 } else { 2 };
    if points.len() < fewest || points.iter().any(|p| !p.is_finite()) {
        return Err(refused(
            &path,
            format!("a run has at least {fewest} finite points"),
        ));
    }
    let [short, long] = spec.bay;
    if !(short.is_finite() && long.is_finite() && short >= MIN_BAY && short <= long) {
        return Err(refused(
            &path,
            format!(
                "a bay runs shortest to longest, at least 0.3 m, not {:?}",
                spec.bay
            ),
        ));
    }
    let legs: Vec<(DVec2, DVec2)> = (0..points.len() - usize::from(!spec.closed))
        .map(|k| (points[k], points[(k + 1) % points.len()]))
        .collect();
    let mut starts = Vec::with_capacity(legs.len());
    let mut total = 0.0;
    for (a, b) in &legs {
        starts.push(total);
        total += a.distance(*b);
    }
    // Every opening on the leg it lies within.
    let mut openings: Vec<(usize, f64, f64, &Opening)> = Vec::new();
    for opening in &spec.openings {
        let at = format!("{path}.openings[{}]", opening.id);
        if !(opening.at.is_finite() && opening.width.is_finite() && opening.width > 0.0) {
            return Err(refused(
                &at,
                "an opening is a finite place and a width".into(),
            ));
        }
        let (s, e) = (
            opening.at - opening.width * 0.5,
            opening.at + opening.width * 0.5,
        );
        if s < 0.0 || e > total {
            return Err(refused(
                &at,
                format!("the opening runs past the path's {total:.3} m"),
            ));
        }
        let Some(leg) = (0..legs.len()).find(|&k| {
            let (a, b) = legs[k];
            s >= starts[k] + OPENING_MARGIN && e <= starts[k] + a.distance(b) - OPENING_MARGIN
        }) else {
            return Err(refused(
                &at,
                "the opening crosses a corner of the path: it lies within one leg, 5 cm off \
                 its ends"
                    .into(),
            ));
        };
        if openings.iter().any(|(_, os, oe, _)| s < *oe && *os < e) {
            return Err(refused(&at, "the opening runs over another".into()));
        }
        openings.push((leg, s, e, opening));
    }
    openings.sort_by(|a, b| a.1.total_cmp(&b.1));
    let ground = |p: DVec2| DVec3::new(p.x, height(p.x, p.y), p.y);
    let low = |p: DVec2| {
        (0..8)
            .map(|k| {
                let (sin, cos) = (f64::from(k) * std::f64::consts::FRAC_PI_4).sin_cos();
                height(p.x + POST_REACH * cos, p.y + POST_REACH * sin)
            })
            .fold(height(p.x, p.y), f64::min)
    };
    let station = |kind, p: DVec2, along, heading| Station {
        kind,
        at: ground(p),
        along,
        heading,
        low: low(p),
    };
    let mut stations: Vec<Station> = Vec::new();
    let mut bays: Vec<Bay> = Vec::new();
    let mut gates = Vec::new();
    let lay_bay = |from: &Station, to: &Station, bays: &mut Vec<Bay>| {
        let (a, b) = (
            DVec2::new(from.at.x, from.at.z),
            DVec2::new(to.at.x, to.at.z),
        );
        let length = a.distance(b);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a bay's length in quarter metres, a few dozen at most"
        )]
        let samples = ((length / SAMPLE_STEP).ceil() as usize + 1).max(MIN_SAMPLES);
        #[allow(clippy::cast_precision_loss, reason = "a sample count far below 2^52")]
        let ground = (0..samples)
            .map(|k| {
                let p = a.lerp(b, k as f64 / (samples - 1) as f64);
                height(p.x, p.y)
            })
            .collect();
        bays.push(Bay {
            index: u32::try_from(bays.len()).unwrap_or(u32::MAX),
            from: from.at,
            to: to.at,
            length,
            grade: if length > 0.0 {
                (to.at.y - from.at.y) / length
            } else {
                0.0
            },
            ground,
        });
    };
    for (k, (a, b)) in legs.iter().enumerate() {
        let length = a.distance(*b);
        let direction = (*b - *a) / length.max(1e-12);
        let mine: Vec<&(usize, f64, f64, &Opening)> =
            openings.iter().filter(|(leg, ..)| *leg == k).collect();
        if length < short && mine.is_empty() {
            return Err(refused(
                &path,
                format!("leg {k} is {length:.3} m, shorter than the shortest bay {short}"),
            ));
        }
        // The post the leg starts at: an end, a corner, or the closed run's first corner.
        let corner_heading = |k: usize| {
            let incoming = if k == 0 && !spec.closed {
                direction
            } else {
                let (pa, pb) = legs[(k + legs.len() - 1) % legs.len()];
                (pb - pa).normalize_or_zero()
            };
            let bisector = (incoming + direction).normalize_or(direction);
            heading(bisector)
        };
        if k == 0 {
            let kind = if spec.closed {
                StationKind::Corner
            } else {
                StationKind::End
            };
            stations.push(station(kind, *a, 0.0, corner_heading(0)));
        }
        // The pieces of fence between openings, each cut into equal bays.
        let mut cursor = starts[k];
        let mut pieces: Vec<(f64, f64, Option<&Opening>)> = Vec::new();
        for (_, s, e, opening) in &mine {
            pieces.push((cursor, *s, Some(*opening)));
            cursor = *e;
        }
        pieces.push((cursor, starts[k] + length, None));
        for (from, to, opening) in pieces {
            let span = to - from;
            let count = bay_count(span, spec.bay);
            for n in 1..=count {
                let along = from + span * f64::from(n) / f64::from(count);
                let last = n == count;
                let p = *a + direction * (along - starts[k]);
                let kind = match (last, opening.is_some()) {
                    (true, true) => StationKind::GatePost,
                    (true, false) if k + 1 == legs.len() && !spec.closed => StationKind::End,
                    (true, false) if k + 1 == legs.len() => {
                        // The closed run's last bay ends on its first post.
                        let first = stations[0].clone();
                        let previous = stations.last().cloned();
                        if let Some(previous) = previous {
                            lay_bay(&previous, &first, &mut bays);
                        }
                        continue;
                    }
                    (true, false) => StationKind::Corner,
                    (false, _) => StationKind::Line,
                };
                let heading = if kind == StationKind::Corner {
                    let next = legs[(k + 1) % legs.len()];
                    let out = (next.1 - next.0).normalize_or_zero();
                    heading((direction + out).normalize_or(direction))
                } else {
                    heading(direction)
                };
                let next = station(kind, p, along, heading);
                if let Some(previous) = stations.last() {
                    lay_bay(previous, &next, &mut bays);
                }
                stations.push(next);
            }
            if let Some(opening) = opening {
                // The post across the opening.
                let e = opening.at + opening.width * 0.5;
                let p = *a + direction * (e - starts[k]);
                let start = stations.last().map(|s| s.at);
                let end = station(StationKind::GatePost, p, e, heading(direction));
                if let (Some(kind), Some(start)) = (opening.gate, start) {
                    let middle = *a + direction * (opening.at - starts[k]);
                    let left = DVec2::new(-direction.y, direction.x) * (opening.width * 0.5);
                    let (l, r) = (middle + left, middle - left);
                    gates.push(Gate {
                        id: opening.id.clone(),
                        from: start,
                        to: end.at,
                        cross: (height(l.x, l.y) - height(r.x, r.y)) / opening.width,
                        kind,
                    });
                }
                stations.push(end);
            }
        }
    }
    Ok(Run {
        stations,
        bays,
        gates,
    })
}

/// How many equal bays a piece of `span` metres is cut into.
fn bay_count(span: f64, [short, long]: [f64; 2]) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a run's length in bays, clamped"
    )]
    let count = |v: f64| v.clamp(1.0, 1e4) as u32;
    let fewest = count((span / long).ceil());
    if span / f64::from(fewest) >= short - 1e-9 {
        fewest
    } else {
        count((span / short).floor())
    }
}

/// How a run looks. A style makes elements in the building's frame from a laid run.
pub trait RunStyle: Send + Sync {
    /// `village:wattle`, `scifi:railing`.
    fn id(&self) -> &str;
    /// The slots its elements wear.
    fn slots(&self) -> &[&str];
    /// The steepest grade it rakes up; steeper bays are stepped by the style.
    fn max_grade(&self) -> f64;
    /// The elements of one post.
    fn post(&self, station: &Station, rng: &mut SplitMix64) -> Vec<Element>;
    /// The elements of one bay.
    fn bay(&self, bay: &Bay, rng: &mut SplitMix64) -> Vec<Element>;
    /// The elements of one gate, their joint (a hinge, shut at zero, named `gate-{id}` or
    /// `gate-{id}-a` and `-b`), and the posts' extra elements.
    ///
    /// # Errors
    ///
    /// A gate the style cannot make, by path.
    fn gate(
        &self,
        gate: &Gate,
        rng: &mut SplitMix64,
    ) -> Result<(Vec<Element>, Vec<Joint>), ValidationError>;
}

/// The stream a run's piece draws from: the spec's seed and the piece's name.
fn stream(seed: u64, piece: &str) -> SplitMix64 {
    SplitMix64::new(seed ^ fnv1a(piece))
}

/// The run as one part, `run:{id}`: every post, bay and gate, each element's id prefixed
/// `post-{k}-`, `bay-{k}-` or `gate-{id}-`. Each bay and post draws from a stream seeded by
/// `spec.seed` and its own index, so a bay added at the end moves no other.
///
/// # Errors
///
/// What the style or the part refuses.
pub fn build_run(spec: &RunSpec, run: &Run, style: &dyn RunStyle) -> Result<Part, ValidationError> {
    let mut part = Part::builder(format!("run:{}", spec.id));
    let named = |prefix: &str, element: Element| Element {
        id: format!("{prefix}{}", element.id),
        ..element
    };
    for (k, station) in run.stations.iter().enumerate() {
        let prefix = format!("post-{k}-");
        let mut rng = stream(spec.seed, &prefix);
        for element in style.post(station, &mut rng) {
            part = part.element(named(&prefix, element));
        }
    }
    for bay in &run.bays {
        let prefix = format!("bay-{}-", bay.index);
        let mut rng = stream(spec.seed, &prefix);
        for element in style.bay(bay, &mut rng) {
            part = part.element(named(&prefix, element));
        }
    }
    for gate in &run.gates {
        let prefix = format!("gate-{}-", gate.id);
        let mut rng = stream(spec.seed, &prefix);
        let (elements, joints) = style.gate(gate, &mut rng)?;
        for element in elements {
            part = part.element(named(&prefix, element));
        }
        for joint in joints {
            part = part.joint(joint);
        }
    }
    part.build()
}
