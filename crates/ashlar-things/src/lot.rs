//! Lots: a house's land outside it, its yard, and the fence round it.
//!
//! A [`Lot`] is the parcel in the house's plan frame: its boundary, the house's walls, the
//! doors, the paths kept clear and the eaves a walker must not reach. [`dress_lot`] stands
//! things in it by [`YardRule`], each on the ground under it, so a woodpile against the back
//! wall stands level on a lawn that falls a metre across the lot. [`boundary_run`] makes the
//! parcel's fence as a [`RunSpec`] with a gate wherever a path crosses it, and [`along`]
//! spaces lamp posts or stepping stones down a path.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plan points, corners and sizes, named as the drawings name them"
)]

use ashlar::footprint::ring_contains;
use ashlar::glam::{DVec2, DVec3};
use ashlar::{Pose, SocketSurface, ValidationError};

use crate::arrange::{Arranged, Arrangement, quads_overlap, refused};
use crate::dress::{Dressing, Placement, Source};
use crate::family::Kit;
use crate::floor::{
    Line, Put, check_dressing, check_rules, cut, facing, grown, lines, on_strip, outside,
    quad_distance, rect, segment_distance, shuffled,
};
use crate::id::ThingId;
use crate::run::{GateKind, Opening, RunSpec};

/// The shortest free run of wall or boundary a rule is given.
const MIN_SPAN: f64 = 0.3;
/// The side of a parcel corner's square.
const CORNER: f64 = 0.8;
/// How far off square a parcel corner may be and still take a corner rule.
const CORNER_SLACK_DEGREES: f64 = 15.0;
/// How deep the ground in front of a door is kept clear, and how far past its jambs.
const DOOR_APRON: [f64; 2] = [1.2, 0.3];
/// How far in plan from a house edge a thing's top counts as under its eave.
const UNDER_EAVE: f64 = 1.2;
/// How far under its lowest corner's ground a thing outdoors is sunk.
const SUNK: f64 = 0.02;
/// How far a thing may reach past the parcel's boundary or into the house, metres.
const SLACK: f64 = 0.005;
/// How many places an open rule tries.
const OPEN_TRIES: u32 = 24;
/// The least gap a gate keeps from a corner of the parcel, metres.
const GATE_MARGIN: f64 = 0.1;

/// A house's land outside it, in the building's plan frame (x, z), metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Lot {
    /// Names the lot in ids and refusals.
    pub id: String,
    /// The parcel, counter-clockwise; its boundary is where a fence runs.
    pub parcel: Vec<[f64; 2]>,
    /// The house's outer wall face, counter-clockwise.
    pub house: Vec<[f64; 2]>,
    /// The lowest eave over each house edge, metres above the house's floor, one per edge.
    pub eaves: Vec<f64>,
    /// The house's outer doors.
    pub doors: Vec<LotDoor>,
    /// Ways kept clear (paths, spurs), each with its width.
    pub ways: Vec<Way>,
    /// More areas kept clear: tree trunks, a neighbour's apron, the ground under a window.
    pub keep_out: Vec<Vec<[f64; 2]>>,
    /// The highest a walker reaches over what it stands on, metres: jump plus step plus margin.
    pub reach: f64,
}

/// An outer door of a lot's house.
#[derive(Clone, Debug, PartialEq)]
pub struct LotDoor {
    /// Its middle on the house's wall face.
    pub at: [f64; 2],
    /// Unit, out of the house.
    pub facing: [f64; 2],
    /// Its clear width.
    pub width: f64,
    /// Whether it opens on the street.
    pub street: bool,
}

/// A path kept clear.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    /// Its centre line in plan.
    pub points: Vec<[f64; 2]>,
    /// Its width, metres.
    pub width: f64,
}

/// Which part of a lot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YardZone {
    /// Between the street door's wall and the parcel edge it faces.
    Front,
    /// Behind the wall opposite it.
    Back,
    /// Beside the house.
    Side,
    /// Anywhere.
    Any,
}

/// Where a yard rule stands its things.
#[derive(Clone, Debug, PartialEq)]
pub enum YardAnchor {
    /// Back to a house wall, on a free run at least `min` long, clear of doors and windows to
    /// their sill.
    HouseWall {
        /// The shortest run it takes, metres.
        min: f64,
    },
    /// Back to the parcel's boundary, inside it, on a run at least `min` long.
    Boundary {
        /// The shortest run it takes, metres.
        min: f64,
    },
    /// In a corner of the parcel.
    Corner,
    /// In the open, `clear` metres from anything else placed and from the house.
    Open {
        /// Metres kept from everything else.
        clear: f64,
    },
}

/// A rule for a lot.
#[derive(Clone, Debug, PartialEq)]
pub struct YardRule {
    /// Unique among the lot's rules: `woodpile`.
    pub id: String,
    /// Which part of the lot.
    pub zone: YardZone,
    /// Where its things stand.
    pub anchor: YardAnchor,
    /// How deep a strip of ground the arrangement is given, metres.
    pub depth: f64,
    /// How its things stand on the strip.
    pub arrangement: Arrangement,
    /// The chance the lot is dressed by it, before `density`.
    pub chance: f64,
}

/// The ground under a lot.
pub struct Ground<'a> {
    /// Height at plan `(x, z)`, the building's frame.
    pub height: &'a dyn Fn(f64, f64) -> f64,
    /// The most a spot's four corners may differ, metres.
    pub slack: f64,
}

fn points(ring: &[[f64; 2]]) -> Vec<DVec2> {
    ring.iter().copied().map(DVec2::from_array).collect()
}

/// Which zone a point is in, from the street door (or the first door).
fn zone_of(lot: &Lot, house: &[DVec2], p: DVec2) -> YardZone {
    let Some(door) = lot.doors.iter().find(|d| d.street).or(lot.doors.first()) else {
        return YardZone::Side;
    };
    let out = DVec2::from_array(door.facing).normalize_or(DVec2::Y);
    let (lo, hi) = house
        .iter()
        .map(|v| v.dot(out))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    let at = p.dot(out);
    if at > hi {
        YardZone::Front
    } else if at < lo {
        YardZone::Back
    } else {
        YardZone::Side
    }
}

/// Whether a plan quad reaches into a polygon: a corner of one inside the other, or two
/// edges crossing.
fn hits(polygon: &[DVec2], quad: &[DVec2; 4]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let middle = quad.iter().sum::<DVec2>() * 0.25;
    if quad
        .iter()
        .chain(std::iter::once(&middle))
        .any(|p| ring_contains(polygon, *p))
    {
        return true;
    }
    if polygon.iter().any(|p| quad_distance(quad, *p) == 0.0) {
        return true;
    }
    let crosses = |a: DVec2, b: DVec2, c: DVec2, d: DVec2| {
        let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
        side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
    };
    (0..polygon.len()).any(|i| {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        (0..4).any(|k| crosses(a, b, quad[k], quad[(k + 1) % 4]))
    })
}

/// The quads of a lot's ways, one a segment, and of each door's apron.
fn kept_clear(lot: &Lot) -> Vec<[DVec2; 4]> {
    let mut out = Vec::new();
    for way in &lot.ways {
        for pair in way.points.windows(2) {
            let (a, b) = (DVec2::from_array(pair[0]), DVec2::from_array(pair[1]));
            let Some(u) = (b - a).try_normalize() else {
                continue;
            };
            out.push(rect(
                (a + b) * 0.5,
                u,
                DVec2::new(a.distance(b) * 0.5 + way.width * 0.5, way.width * 0.5),
            ));
        }
    }
    for door in &lot.doors {
        let out_of = DVec2::from_array(door.facing).normalize_or(DVec2::Y);
        out.push(rect(
            DVec2::from_array(door.at) + out_of * (DOOR_APRON[0] * 0.5),
            -out_of.perp(),
            DVec2::new(door.width * 0.5 + DOOR_APRON[1], DOOR_APRON[0] * 0.5),
        ));
    }
    out
}

/// The free spans along `lines`, `depth` deep, at least `min` long, as surfaces.
fn strips(
    lines: &[Line],
    blocked: &[[DVec2; 4]],
    doors: &[LotDoor],
    depth: f64,
    min: f64,
) -> Vec<(Pose, SocketSurface)> {
    let mut out = Vec::new();
    for line in lines {
        let mut free = vec![[0.0, line.length]];
        for door in doors {
            let local = line.local(DVec2::from_array(door.at));
            if local.y.abs() < 0.05 && local.x > -0.05 && local.x < line.length + 0.05 {
                let half = door.width * 0.5 + DOOR_APRON[1];
                cut(&mut free, [local.x - half, local.x + half]);
            }
        }
        for quad in blocked {
            if let Some(range) = line.shadow(quad, depth) {
                cut(&mut free, range);
            }
        }
        for [s0, s1] in free {
            if s1 - s0 >= min.max(MIN_SPAN) {
                let frame = line.pose(f64::midpoint(s0, s1), 0.0).compose(Pose::at([
                    0.0,
                    0.0,
                    depth * 0.5,
                ]));
                out.push((frame, SocketSurface::new([s1 - s0, depth])));
            }
        }
    }
    out
}

/// Refuse a lot that cannot be dressed.
fn check_lot(lot: &Lot, ground: &Ground<'_>) -> Result<(), ValidationError> {
    let path = format!("lot[{}]", lot.id);
    let finite =
        |ring: &[[f64; 2]]| ring.len() >= 3 && ring.iter().flatten().all(|v| v.is_finite());
    if !(finite(&lot.parcel) && finite(&lot.house)) {
        return Err(refused(
            &path,
            "a lot's parcel and house are rings of at least three finite points".into(),
        ));
    }
    if lot.eaves.len() != lot.house.len() || lot.eaves.iter().any(|e| !e.is_finite()) {
        return Err(refused(
            &format!("{path}.eaves"),
            format!(
                "a lot has one finite eave a house edge: {} for {} edges",
                lot.eaves.len(),
                lot.house.len()
            ),
        ));
    }
    if !(lot.reach.is_finite()
        && lot.reach >= 0.0
        && ground.slack.is_finite()
        && ground.slack >= 0.0)
    {
        return Err(refused(
            &format!("{path}.reach"),
            "a lot's reach and the ground's slack are finite and not negative".into(),
        ));
    }
    Ok(())
}

/// Dress a lot by rule. Each arrangement runs on a surface laid on the ground. Each thing's base
/// is the lowest of its footprint corners' heights less 0.02 m, so no corner floats and the
/// highest is buried by the spot's fall and the 2 cm. A spot whose corners differ by more than
/// `ground.slack` is skipped. A thing whose top would stand within 1.2 m (in plan) of a
/// house edge and higher than that edge's eave less `reach` is left out. Ids are
/// `{lot}/yard/{rule}#{k}`, room `None`.
///
/// The ground is read in the building's frame, the frame the eaves are measured in. An
/// arrangement that stacks things (a pile, a heap) stands on one base, the lowest of its
/// bottom layer's corners less 0.02 m, and is kept or left out whole, so no layer floats off
/// the one under it. A rule dresses one strip a lot, tried in an order drawn from its stream
/// until one keeps a thing; nothing stands on a way, in a door's apron, in a keep-out area,
/// in the house or past the parcel, and later rules keep off what earlier ones placed.
///
/// # Errors
///
/// As `dress_floors`, at `lot[{id}]`: `lot[{id}].rules[{rule}]` for a rule, `lot[{id}]` for a
/// parcel or house with fewer than three points and `lot[{id}].eaves` for eaves that do not
/// match the house's edges.
#[allow(
    clippy::too_many_lines,
    reason = "checks the lot, then walks every rule's strips and stands each thing on the ground"
)]
pub fn dress_lot(
    lot: &Lot,
    rules: &[YardRule],
    kit: &Kit,
    dressing: &Dressing,
    ground: &Ground<'_>,
) -> Result<Vec<Placement>, ValidationError> {
    check_dressing(dressing)?;
    check_lot(lot, ground)?;
    let at = format!("lot[{}].rules", lot.id);
    check_rules(
        rules
            .iter()
            .map(|r| (r.id.as_str(), r.chance, &r.arrangement)),
        kit,
        &at,
    )?;
    for rule in rules {
        let metres = |v: f64| v.is_finite() && v >= 0.0;
        let anchored = match rule.anchor {
            YardAnchor::HouseWall { min } | YardAnchor::Boundary { min } => metres(min),
            YardAnchor::Corner => true,
            YardAnchor::Open { clear } => metres(clear),
        };
        if !(rule.depth.is_finite() && rule.depth > 0.0 && anchored) {
            return Err(refused(
                &format!("{at}[{}].depth", rule.id),
                "a yard rule's depth is finite and positive, and its anchor's lengths finite \
                 and not negative"
                    .into(),
            ));
        }
    }
    let parcel = points(&lot.parcel);
    let house = points(&lot.house);
    let keep_out: Vec<Vec<DVec2>> = lot.keep_out.iter().map(|ring| points(ring)).collect();
    let mut blocked = kept_clear(lot);
    let mut placements = Vec::new();
    for rule in rules {
        let prefix = ThingId::new(format!("{}/yard/{}", lot.id, rule.id));
        let mut rng = prefix.stream(dressing.seed);
        if !rng.chance(rule.chance * dressing.density) {
            continue;
        }
        let mut surfaces: Vec<(Pose, SocketSurface)> = match rule.anchor {
            YardAnchor::HouseWall { min } => {
                strips(&lines(&house, true), &blocked, &lot.doors, rule.depth, min)
            }
            YardAnchor::Boundary { min } => {
                strips(&lines(&parcel, false), &blocked, &[], rule.depth, min)
            }
            YardAnchor::Corner => {
                let edges = lines(&parcel, false);
                let n = edges.len();
                (0..n)
                    .filter_map(|k| {
                        let (into, out_of) = (edges[k], edges[(k + 1) % n]);
                        let square = into.along.dot(out_of.along).abs()
                            < CORNER_SLACK_DEGREES.to_radians().sin();
                        let convex = out_of.along.dot(into.inward) > 0.0;
                        let size = CORNER.max(rule.depth);
                        if !(square && convex) || into.length < size || out_of.length < size {
                            return None;
                        }
                        let quad = out_of.quad([0.0, size], rule.depth);
                        if blocked.iter().any(|b| quads_overlap(&quad, b)) {
                            return None;
                        }
                        let frame = out_of.pose(size * 0.5, 0.0).compose(Pose::at([
                            0.0,
                            0.0,
                            rule.depth * 0.5,
                        ]));
                        Some((frame, SocketSurface::new([size, rule.depth])))
                    })
                    .collect()
            }
            YardAnchor::Open { clear } => {
                let (lo, hi) = parcel.iter().fold(
                    (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
                    |(lo, hi), p| (lo.min(*p), hi.max(*p)),
                );
                let toward = lot
                    .doors
                    .iter()
                    .find(|d| d.street)
                    .or(lot.doors.first())
                    .map_or(DVec2::Y, |d| {
                        DVec2::from_array(d.facing).normalize_or(DVec2::Y)
                    });
                let half = rule.depth * 0.5;
                let mut out = Vec::new();
                for _ in 0..OPEN_TRIES {
                    let p = DVec2::new(rng.range(lo.x, hi.x), rng.range(lo.y, hi.y));
                    let square = rect(p, -toward.perp(), DVec2::splat(half));
                    let roomy = square.iter().all(|c| outside(&parcel, *c) == 0.0)
                        && house.iter().enumerate().all(|(k, a)| {
                            segment_distance(*a, house[(k + 1) % house.len()], p) >= clear + half
                        })
                        && !ring_contains(&house, p)
                        && blocked.iter().all(|b| {
                            square.iter().all(|c| quad_distance(b, *c) >= clear)
                                && !quads_overlap(&square, b)
                        });
                    if roomy {
                        out.push((
                            Pose {
                                translation: DVec3::new(p.x, 0.0, p.y),
                                rotation: facing(toward),
                            },
                            SocketSurface::new([rule.depth, rule.depth]),
                        ));
                    }
                }
                out
            }
        };
        if rule.zone != YardZone::Any {
            surfaces.retain(|(frame, _)| {
                let p = DVec2::new(frame.translation.x, frame.translation.z);
                zone_of(lot, &house, p) == rule.zone
            });
        }
        let surfaces = shuffled(surfaces, &mut rng);
        let keep = |quad: &[DVec2; 4], _: [f64; 2]| {
            // Pulled in by the slack, so a thing with its back on the house's wall face is
            // against the house and not in it.
            let inner = grown(quad, -SLACK);
            !hits(&house, &inner) && keep_out.iter().all(|area| !hits(area, quad))
        };
        for (frame, surface) in surfaces {
            let make = |item: Arranged, pose: Pose| {
                let family = kit.get(&item.role)?;
                Some(Placement {
                    id: ThingId::new(format!("{}#{}", prefix.as_str(), item.index)),
                    family: family.id().to_owned(),
                    request: item.request,
                    look: item.look,
                    pose,
                    room: None,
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
                &parcel,
                kit,
                dressing,
                &mut rng,
                &keep,
                &make,
            )?;
            if kept.is_empty() {
                continue;
            }
            // On the ground: each thing on its own corners, or a stack on its bottom layer's.
            let stacked = kept.iter().any(|put| put.heights[0] > 1e-3);
            let corner_heights = |quad: &[DVec2; 4]| quad.map(|c| (ground.height)(c.x, c.y));
            let spread = |heights: &[f64]| {
                let (lo, hi) = heights
                    .iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), h| {
                        (lo.min(*h), hi.max(*h))
                    });
                hi - lo
            };
            let lowest = |heights: &[f64]| heights.iter().copied().fold(f64::INFINITY, f64::min);
            let mut bases: Vec<Option<f64>> = Vec::new();
            if stacked {
                let bottom: Vec<f64> = kept
                    .iter()
                    .filter(|put| put.heights[0] <= 1e-3)
                    .flat_map(|put| corner_heights(&put.quad))
                    .collect();
                let base = (spread(&bottom) <= ground.slack).then(|| lowest(&bottom) - SUNK);
                bases.resize(kept.len(), base);
            } else {
                for put in &kept {
                    let heights = corner_heights(&put.quad);
                    bases.push((spread(&heights) <= ground.slack).then(|| lowest(&heights) - SUNK));
                }
            }
            // Out of reach of the eaves.
            let reachable = |put: &Put, base: f64| {
                let top = base + put.heights[1];
                (0..house.len()).any(|e| {
                    let (a, b) = (house[e], house[(e + 1) % house.len()]);
                    let near = put
                        .quad
                        .iter()
                        .map(|c| segment_distance(a, b, *c))
                        .fold(f64::INFINITY, f64::min)
                        <= UNDER_EAVE;
                    near && top > lot.eaves[e] - lot.reach
                })
            };
            let fine: Vec<Option<f64>> = kept
                .iter()
                .zip(&bases)
                .map(|(put, base)| base.filter(|b| !reachable(put, *b)))
                .collect();
            if stacked && fine.iter().any(Option::is_none) {
                continue;
            }
            let mut any = false;
            for (put, base) in kept.into_iter().zip(fine) {
                let Some(base) = base else {
                    continue;
                };
                let mut placement = put.placement;
                placement.pose.translation.y += base;
                placement
                    .id
                    .check(&format!("things[{}].id", placement.id))?;
                blocked.push(put.quad);
                placements.push(placement);
                any = true;
            }
            if any {
                break;
            }
        }
    }
    Ok(placements)
}

/// The parcel's boundary as a closed run, with an opening `gate` metres wide wherever a way
/// crosses it, centred on the crossing.
///
/// Each opening carries a gate, one leaf hinged at its start up to 1.5 m wide and two leaves
/// past that, and is named by its order along the boundary (`0`, `1`, ...), so its joint is
/// `gate-0`. A crossing too near a corner of the parcel is slid along its edge until the
/// opening keeps 0.1 m off the corner. The path starts at the parcel's first point.
#[must_use]
pub fn boundary_run(lot: &Lot, id: &str, bay: [f64; 2], gate: f64, seed: u64) -> RunSpec {
    let parcel = points(&lot.parcel);
    let n = parcel.len();
    let mut crossings: Vec<f64> = Vec::new();
    let mut start = 0.0;
    for k in 0..n {
        let (a, b) = (parcel[k], parcel[(k + 1) % n]);
        let length = a.distance(b);
        for way in &lot.ways {
            for pair in way.points.windows(2) {
                let (c, d) = (DVec2::from_array(pair[0]), DVec2::from_array(pair[1]));
                let (r, s) = (b - a, d - c);
                let denominator = r.perp_dot(s);
                if denominator.abs() < 1e-12 {
                    continue;
                }
                let t = (c - a).perp_dot(s) / denominator;
                let u = (c - a).perp_dot(r) / denominator;
                if !((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)) {
                    continue;
                }
                let half = gate * 0.5 + GATE_MARGIN;
                let along = if length > 2.0 * half {
                    (t * length).clamp(half, length - half)
                } else {
                    length * 0.5
                };
                crossings.push(start + along);
            }
        }
        start += length;
    }
    crossings.sort_by(f64::total_cmp);
    crossings.dedup_by(|a, b| (*a - *b).abs() < gate);
    let kind = if gate > 1.5 {
        GateKind::Double
    } else {
        GateKind::Single {
            hinge_at_start: true,
        }
    };
    RunSpec {
        id: id.to_owned(),
        path: lot.parcel.clone(),
        closed: true,
        bay,
        openings: crossings
            .into_iter()
            .enumerate()
            .map(|(k, at)| Opening {
                id: k.to_string(),
                at,
                width: gate,
                gate: Some(kind),
            })
            .collect(),
        seed,
    }
}

/// Poses every `every` metres along `path` from `phase`, `offset` metres to its left (negative
/// for its right), +Z facing the path: lamp posts along a road, stepping stones along a way.
///
/// Left is seen walking the path from its first point, up +Y. A pose on the path itself
/// (`offset` zero) faces left. Nothing is given for an `every` that is not positive, and
/// nothing past the path's end.
#[must_use]
pub fn along(path: &[[f64; 2]], every: f64, offset: f64, phase: f64) -> Vec<Pose> {
    let mut out = Vec::new();
    if !(every.is_finite() && every > 0.0 && phase.is_finite() && offset.is_finite()) {
        return out;
    }
    let mut next = phase.max(0.0);
    let mut start = 0.0;
    for pair in path.windows(2) {
        let (a, b) = (DVec2::from_array(pair[0]), DVec2::from_array(pair[1]));
        let length = a.distance(b);
        let Some(direction) = (b - a).try_normalize() else {
            continue;
        };
        // Up +Y, walking `direction`: the left hand points this way.
        let left = DVec2::new(direction.y, -direction.x);
        let toward = if offset > 0.0 { -left } else { left };
        while next <= start + length + 1e-9 && out.len() < 100_000 {
            let p = a + direction * (next - start) + left * offset;
            out.push(Pose {
                translation: DVec3::new(p.x, 0.0, p.y),
                rotation: facing(toward),
            });
            next += every;
        }
        start += length;
    }
    out
}
