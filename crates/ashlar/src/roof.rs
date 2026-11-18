//! Roofs over any footprint, from its skeleton.
//!
//! [`FootprintRoof`] lifts each face of a footprint's [straight
//! skeleton](crate::skeleton) to a plane at the roof's pitch, so a roof over an L, a T, a
//! chamfered street corner or a courtyard comes out hipped and valleyed the way a carpenter
//! would frame it. Each face is its own slab, thick across the slope rather than vertically,
//! wearing [`UvMode::Slope`] so its courses run level and meet at every hip.
//!
//! ```
//! use ashlar::{Footprint, roof::FootprintRoof};
//!
//! let plan = Footprint::rect([0.0, 0.0], [10.0, 6.0])?;
//! let roof = FootprintRoof::hip("example:roof", plan, 40_f64.to_radians());
//! assert!((roof.ridge_height()? - 3.0 * 40_f64.to_radians().tan()).abs() < 1e-9);
//! let part = roof.gable(1).gable(3).build()?;
//! assert!(part.elements.iter().any(|e| e.id == "gable_1"));
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
//!
//! The part frame is the footprint's: `[x, z]` as given, and `y = 0` on the wall line at the
//! eave, where the outer face of the top storey's walls ends.
//!
//! Hips and ridges are capped, not mitred. Two slabs square to their own planes leave a V
//! groove above a convex fold, `deck · tan(α/2)` wide on each side for folds `α` apart, and a
//! cap sweep covers it; at a valley each slab's square end is buried in the other. Every slab
//! collides as its convex hull, so a face beside a reflex corner collides a little above the
//! drawn roof over the valley.
//!
//! Edge indices, in [`gable`](FootprintRoof::gable) and in element ids, count the edges of
//! [`Footprint::simplified`]: a footprint with no collinear vertices keeps its own.
#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "plane geometry reads best in the letters it is written in"
)]

use std::collections::BTreeSet;

use glam::{DMat3, DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::footprint::{Footprint, FootprintEdge, clean_ring, line_intersection, split_ring};
use crate::skeleton::{EdgeRef, StraightSkeleton, straight_skeleton};
use crate::{Collision, Element, Geometry, Part, Pose, UvMode, ValidationError};

/// What a lot asks for; [`FootprintRoof`] is how it is built.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum RoofSpec {
    /// Every edge an eave at one pitch, in radians.
    Hip {
        /// Pitch in radians.
        pitch: f64,
    },
    /// Hipped, with these outer-ring edges raised to gable ends.
    Gable {
        /// Pitch in radians.
        pitch: f64,
        /// Outer-ring edges to gable, counted on the footprint as given, collinear vertices and
        /// all, as a lot's `street_edge` is.
        ends: Vec<u32>,
    },
    /// A steep lower tier `run` metres deep, then a shallow hipped cap.
    Mansard {
        /// Pitch of the lower tier, in radians.
        lower: f64,
        /// How far in from the eave the lower tier reaches, in metres.
        run: f64,
        /// Pitch of the upper tier, in radians.
        upper: f64,
    },
}

impl RoofSpec {
    /// The roof this asks for over `footprint`, with every other setting at its default. Gable
    /// ends are renumbered onto [`Footprint::simplified`]'s edges, which
    /// [`FootprintRoof::gable`] counts.
    pub fn roof(&self, id: impl Into<String>, footprint: Footprint) -> FootprintRoof {
        match self {
            Self::Hip { pitch } => FootprintRoof::hip(id, footprint, *pitch),
            Self::Gable { pitch, ends } => {
                let ends: Vec<u32> = ends
                    .iter()
                    .map(|&e| simplified_edge(&footprint, e))
                    .collect();
                ends.iter()
                    .fold(FootprintRoof::hip(id, footprint, *pitch), |roof, &end| {
                        roof.gable(end)
                    })
            }
            Self::Mansard { lower, run, upper } => {
                FootprintRoof::mansard(id, footprint, *lower, *run, *upper)
            }
        }
    }
}

/// The edge of `footprint.simplified()`'s outer ring that outer edge `edge` lies on: the one
/// starting at the last vertex kept at or before `edge`'s start. An edge past the ring is left
/// as it is, for the roof to refuse.
fn simplified_edge(footprint: &Footprint, edge: u32) -> u32 {
    let outer = footprint.outer();
    if edge as usize >= outer.len() {
        return edge;
    }
    let simplified = footprint.simplified();
    let kept = simplified.outer();
    let before = outer[..=edge as usize]
        .iter()
        .filter(|p| kept.contains(p))
        .count();
    let index = before.checked_sub(1).unwrap_or(kept.len() - 1);
    u32::try_from(index).unwrap_or(edge)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tiers {
    Hip { pitch: f64 },
    Mansard { lower: f64, run: f64, upper: f64 },
}

/// A roof over any footprint, from its straight skeleton.
///
/// The part frame is the footprint's: `[x, z]` as given, `y = 0` on the wall line at the eave
/// (where the outer face of the top storey's walls ends). Every element is standalone; the
/// slabs and gable walls are `far`, so a distant roof keeps its mass while its trim drops.
///
/// Element ids are stable: `slab_{ring}_{edge}_{tier}_{piece}`, `soffit_{ring}_{edge}`,
/// `cap_{n}`, `curb_{n}`, `fascia_{n}`, `barge_{edge}` and `gable_{edge}`.
#[derive(Clone, Debug)]
#[must_use]
#[allow(
    clippy::struct_field_names,
    reason = "roof_slot, wall_slot and trim_slot name the three material slots"
)]
pub struct FootprintRoof {
    id: String,
    footprint: Footprint,
    tiers: Tiers,
    gables: Vec<u32>,
    overhang: f64,
    deck: f64,
    gable_wall: f64,
    roof_slot: String,
    wall_slot: String,
    trim_slot: String,
}

fn invalid(path: impl Into<String>, reason: impl Into<String>) -> ValidationError {
    ValidationError {
        path: path.into(),
        reason: reason.into(),
    }
}

fn to3(p: DVec2, y: f64) -> DVec3 {
    DVec3::new(p.x, y, p.y)
}

fn left(d: DVec2) -> DVec2 {
    DVec2::new(-d.y, d.x)
}

/// A gable worked out on the skeleton: the hip end's apex moved out along the ridge.
struct GableEnd {
    edge: u32,
    apex: u32,
    /// The ridge's line where it meets the overhang line: the rake's peak.
    peak: DVec2,
    /// The ridge's line where it meets the wall line: the gable wall's apex.
    wall_peak: DVec2,
    /// Unit direction of the ridge, toward the gable.
    along: DVec2,
}

/// One cap's run along a fold, before collinear runs are joined.
struct CapRun {
    start: DVec3,
    end: DVec3,
    /// The upward normals of the plane on one side and of the plane `into_g` points to.
    normals: [DVec3; 2],
    into_g: DVec2,
    /// Whether each end is a gable's peak.
    peak: [bool; 2],
}

/// One side face of a slab: the outline edge from `a` to `b` on the roof plane, swept along
/// that plane's upward normal `n`.
struct SlabSide {
    a: DVec3,
    b: DVec3,
    n: DVec3,
}

impl SlabSide {
    /// How far a cap ending at `end` and running `out` would have to run on to reach this side's
    /// plane, negative when the plane is behind it; `None` unless the side passes within a
    /// centimetre of `end` and its plane is within a degree of square to `out`. Two skeleton
    /// nodes can lie a millimetre apart, so the side need not end exactly where the cap does.
    fn ahead(&self, end: DVec3, out: DVec3) -> Option<f64> {
        let side = (self.b - self.a).cross(self.n).try_normalize()?;
        let along = self.b - self.a;
        let t = ((end - self.a).dot(along) / along.length_squared()).clamp(0.0, 1.0);
        let near = (self.a + along * t).distance(end) < 0.01;
        let square = side.dot(out).abs() > 1_f64.to_radians().cos();
        (near && square).then(|| (self.a - end).dot(side) / side.dot(out))
    }
}

/// Two runs that share an end, run on in one line and part the same two planes.
fn mergeable(runs: &[CapRun]) -> Option<(usize, usize)> {
    let same = |a: DVec3, b: DVec3| a.distance(b) < 1e-9;
    for i in 0..runs.len() {
        for j in i + 1..runs.len() {
            let (a, b) = (&runs[i], &runs[j]);
            let touch = same(a.end, b.start)
                || same(a.end, b.end)
                || same(a.start, b.start)
                || same(a.start, b.end);
            let (da, db) = ((a.end - a.start).normalize(), (b.end - b.start).normalize());
            let planes = (same(a.normals[0], b.normals[0]) && same(a.normals[1], b.normals[1]))
                || (same(a.normals[0], b.normals[1]) && same(a.normals[1], b.normals[0]));
            if touch && da.cross(db).length() < 1e-9 && planes {
                return Some((i, j));
            }
        }
    }
    None
}

/// One face of the roof in plan: its edge and its outline, overhang and gables applied.
struct PlanFace {
    edge: FootprintEdge,
    points: Vec<DVec2>,
}

impl FootprintRoof {
    /// Hipped at `pitch` (5 to 75 degrees, in radians) on every edge, holes included: over a
    /// footprint with a court, a courtyard roof whose eaves run round the court as well.
    pub fn hip(id: impl Into<String>, footprint: Footprint, pitch: f64) -> Self {
        Self::with_tiers(id, footprint, Tiers::Hip { pitch })
    }

    /// Lower tier at `lower` (45 to 80 degrees) for `run` metres inward (0.3 m to 0.8 times the
    /// skeleton's `max_time`), then hipped at `upper` (5 to 45 degrees). A curb cornice runs
    /// round the break. Pitches are in radians.
    pub fn mansard(
        id: impl Into<String>,
        footprint: Footprint,
        lower: f64,
        run: f64,
        upper: f64,
    ) -> Self {
        Self::with_tiers(id, footprint, Tiers::Mansard { lower, run, upper })
    }

    fn with_tiers(id: impl Into<String>, footprint: Footprint, tiers: Tiers) -> Self {
        Self {
            id: id.into(),
            footprint: footprint.simplified(),
            tiers,
            gables: Vec::new(),
            overhang: 0.35,
            deck: 0.16,
            gable_wall: 0.28,
            roof_slot: "roof".into(),
            wall_slot: "facade".into(),
            trim_slot: "trim".into(),
        }
    }

    /// Raise outer-ring edge `edge` to a gable end. Repeatable; two gables may not share a
    /// vertex. Only an edge whose face is a triangular hip end can be gabled.
    pub fn gable(mut self, edge: u32) -> Self {
        self.gables.push(edge);
        self
    }

    /// Horizontal overhang past the wall line at every eave and rake, 0 to 1.5 m; 0.35 m by
    /// default.
    pub fn overhang(mut self, metres: f64) -> Self {
        self.overhang = metres;
        self
    }

    /// Deck thickness square to the slope, 0.02 to 0.5 m; 0.16 m by default.
    pub fn deck(mut self, metres: f64) -> Self {
        self.deck = metres;
        self
    }

    /// Gable wall thickness inward from the wall line, matching the facade, 0.05 to 1 m; 0.28 m
    /// by default.
    pub fn gable_wall(mut self, metres: f64) -> Self {
        self.gable_wall = metres;
        self
    }

    /// Slots for `(covering, gable walls, fascia caps soffits and curbs)`; `"roof"`, `"facade"`
    /// and `"trim"` by default.
    pub fn slots(
        mut self,
        roof: impl Into<String>,
        wall: impl Into<String>,
        trim: impl Into<String>,
    ) -> Self {
        self.roof_slot = roof.into();
        self.wall_slot = wall.into();
        self.trim_slot = trim.into();
        self
    }

    /// Height of the highest node above the eave, before building.
    ///
    /// # Errors
    ///
    /// The pitch and run checks of [`build`](Self::build), and anything the skeleton returns.
    pub fn ridge_height(&self) -> Result<f64, ValidationError> {
        let skeleton = straight_skeleton(&self.footprint)?;
        self.check_tiers(&skeleton)?;
        Ok(self.height(skeleton.max_time))
    }

    fn path(&self, field: &str) -> String {
        format!("parts[{}].{field}", self.id)
    }

    /// Height of a point `d` metres inward of its face's edge line.
    fn height(&self, d: f64) -> f64 {
        match self.tiers {
            Tiers::Hip { pitch } => d * pitch.tan(),
            Tiers::Mansard { lower, run, upper } => {
                if d <= run {
                    d * lower.tan()
                } else {
                    run * lower.tan() + (d - run) * upper.tan()
                }
            }
        }
    }

    /// The pitch at `d` metres inward; the lower tier owns the break itself.
    fn pitch_at(&self, d: f64) -> f64 {
        match self.tiers {
            Tiers::Hip { pitch } => pitch,
            Tiers::Mansard {
                lower, run, upper, ..
            } => {
                if d < run {
                    lower
                } else {
                    upper
                }
            }
        }
    }

    fn eave_pitch(&self) -> f64 {
        match self.tiers {
            Tiers::Hip { pitch } => pitch,
            Tiers::Mansard { lower, .. } => lower,
        }
    }

    fn check_tiers(&self, skeleton: &StraightSkeleton) -> Result<(), ValidationError> {
        let within = |value: f64, lo: f64, hi: f64| {
            value.is_finite()
                && value >= lo.to_radians() - 1e-12
                && value <= hi.to_radians() + 1e-12
        };
        match self.tiers {
            Tiers::Hip { pitch } => {
                if !within(pitch, 5.0, 75.0) {
                    return Err(invalid(
                        self.path("tiers[0].pitch"),
                        format!(
                            "a hipped roof's pitch must be 5 to 75 degrees, and this one is {:.2}",
                            pitch.to_degrees()
                        ),
                    ));
                }
            }
            Tiers::Mansard { lower, run, upper } => {
                if !within(lower, 45.0, 80.0) {
                    return Err(invalid(
                        self.path("tiers[0].pitch"),
                        format!(
                            "a mansard's lower pitch must be 45 to 80 degrees, and this one is {:.2}",
                            lower.to_degrees()
                        ),
                    ));
                }
                if !within(upper, 5.0, 45.0) {
                    return Err(invalid(
                        self.path("tiers[1].pitch"),
                        format!(
                            "a mansard's upper pitch must be 5 to 45 degrees, and this one is {:.2}",
                            upper.to_degrees()
                        ),
                    ));
                }
                let most = 0.8 * skeleton.max_time;
                if !(run.is_finite() && run >= 0.3 && run <= most) {
                    return Err(invalid(
                        self.path("run"),
                        format!(
                            "a mansard's lower tier must run 0.3 m to {most:.3} m in \
                             (0.8 of the footprint's depth of {:.3} m), and this one runs {run:.3} m",
                            skeleton.max_time
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    fn check_sizes(&self) -> Result<(), ValidationError> {
        let checks = [
            ("overhang", self.overhang, 0.0, 1.5),
            ("deck", self.deck, 0.02, 0.5),
            ("gable_wall", self.gable_wall, 0.05, 1.0),
        ];
        for (field, value, lo, hi) in checks {
            if !(value.is_finite() && value >= lo && value <= hi) {
                return Err(invalid(
                    self.path(field),
                    format!("must be {lo} to {hi} m, and is {value}"),
                ));
            }
        }
        Ok(())
    }

    /// Work out every gable, refusing any that cannot stand where it is asked for.
    fn gable_ends(
        &self,
        skeleton: &StraightSkeleton,
        eaves: &Footprint,
    ) -> Result<Vec<GableEnd>, ValidationError> {
        let n = self.footprint.outer().len();
        let mut ends = Vec::new();
        for (i, &e) in self.gables.iter().enumerate() {
            let path = self.path(&format!("gables[{i}]"));
            if matches!(self.tiers, Tiers::Mansard { .. }) {
                return Err(invalid(path, "a mansard takes no gables"));
            }
            if e as usize >= n {
                return Err(invalid(
                    path,
                    format!(
                        "edge {e} is not on the outer ring, which has {n} edges; a gable never \
                         stands on a court"
                    ),
                ));
            }
            for (j, &other) in self.gables.iter().enumerate().take(i) {
                let apart = (e as usize + n - other as usize) % n;
                if apart == 0 || apart == 1 || apart == n - 1 {
                    return Err(invalid(
                        path,
                        format!("edge {e} shares a vertex with gable {j}, on edge {other}"),
                    ));
                }
            }
            let not_an_end = |why: &str| {
                invalid(
                    path.clone(),
                    format!("edge {e} is not a triangular hip end: {why}"),
                )
            };
            let face = skeleton.face(EdgeRef { ring: 0, index: e });
            if face.nodes.len() != 3 {
                return Err(not_an_end(&format!(
                    "its face has {} corners",
                    face.nodes.len()
                )));
            }
            let apex = face.nodes[2];
            let meeting = skeleton
                .faces
                .iter()
                .filter(|f| f.nodes.contains(&apex))
                .count();
            if meeting != 3 {
                return Err(not_an_end(&format!("{meeting} faces meet at its apex")));
            }
            let (prev, next) = ((e as usize + n - 1) % n, (e as usize + 1) % n);
            let sides = [
                EdgeRef {
                    ring: 0,
                    index: u32::try_from(prev).unwrap_or(u32::MAX),
                },
                EdgeRef {
                    ring: 0,
                    index: u32::try_from(next).unwrap_or(u32::MAX),
                },
            ];
            let wanted = if sides[0] <= sides[1] {
                sides
            } else {
                [sides[1], sides[0]]
            };
            let Some(ridge) = skeleton
                .arcs
                .iter()
                .find(|arc| (arc.from == apex || arc.to == apex) && arc.faces == wanted)
            else {
                return Err(not_an_end("no ridge leaves its apex"));
            };
            let far = if ridge.from == apex {
                ridge.to
            } else {
                ridge.from
            };
            let (apex_at, far_at) = (
                skeleton.nodes[apex as usize].position,
                skeleton.nodes[far as usize].position,
            );
            let along = (apex_at - far_at).normalize_or_zero();
            let edge = self.footprint.edge(0, e);
            let o = eaves.outer()[e as usize];
            let (Some(peak), Some(wall_peak)) = (
                line_intersection(apex_at, along, o, edge.direction()),
                line_intersection(apex_at, along, edge.a, edge.direction()),
            ) else {
                return Err(not_an_end("its ridge runs along it"));
            };
            if (peak - apex_at).dot(along) <= 0.0 || edge.inward_distance(apex_at) <= 0.0 {
                return Err(not_an_end("its ridge does not run out to it"));
            }
            ends.push(GableEnd {
                edge: e,
                apex,
                peak,
                wall_peak,
                along,
            });
        }
        Ok(ends)
    }

    /// Build the validated [`Part`].
    ///
    /// # Errors
    ///
    /// Path `parts[{id}]...`: `.tiers[k].pitch` or `.run` out of range, `.overhang`, `.deck` or
    /// `.gable_wall` out of range, an `.overhang` that swallows an edge (the outward offset is
    /// refused), `.gables[i]` on an edge that is not a triangular hip end, on a court, on a
    /// mansard, or sharing a vertex with another gable; anything [`straight_skeleton`] returns,
    /// and a fascia or curb round a corner too sharp to sweep (under about 47 degrees).
    pub fn build(self) -> Result<Part, ValidationError> {
        self.check_sizes()?;
        let skeleton = straight_skeleton(&self.footprint)?;
        self.check_tiers(&skeleton)?;
        let eaves = self.footprint.offset(-self.overhang).map_err(|error| {
            invalid(
                self.path("overhang"),
                format!(
                    "an overhang of {} m swallows an edge: {}",
                    self.overhang, error.reason
                ),
            )
        })?;
        let gables = self.gable_ends(&skeleton, &eaves)?;
        let faces = self.plan_faces(&skeleton, &eaves, &gables);

        let mut part = Part::builder(self.id.clone());
        let (slabs, sides) = self.slabs(&faces);
        for element in slabs {
            part = part.element(element);
        }
        for element in self.caps(&skeleton, &eaves, &gables, &sides) {
            part = part.element(element);
        }
        for element in self.fascia(&eaves) {
            part = part.element(element);
        }
        if self.overhang > 1e-6 {
            for element in self.soffits()? {
                part = part.element(element);
            }
        }
        if let Tiers::Mansard { run, .. } = self.tiers {
            for (k, ring) in skeleton.wavefront(run).iter().enumerate() {
                part = part.element(self.curb(k, ring));
            }
        }
        for gable in &gables {
            part = part.element(self.gable_wall_element(gable));
            part = part.element(self.barge(gable, &eaves));
        }
        part.build()
    }

    /// Every face in plan: the skeleton's, with its corners moved out to the eave line and each
    /// gable's apex moved out to its rake.
    fn plan_faces(
        &self,
        skeleton: &StraightSkeleton,
        eaves: &Footprint,
        gables: &[GableEnd],
    ) -> Vec<PlanFace> {
        let corners: Vec<DVec2> = (0..eaves.ring_count())
            .flat_map(|ring| eaves.ring(ring).to_vec())
            .collect();
        let gabled: BTreeSet<u32> = gables.iter().map(|g| g.edge).collect();
        let mut faces = Vec::new();
        for face in &skeleton.faces {
            if face.edge.ring == 0 && gabled.contains(&face.edge.index) {
                continue;
            }
            let points = face
                .nodes
                .iter()
                .map(|&node| {
                    if let Some(gable) = gables.iter().find(|g| g.apex == node) {
                        gable.peak
                    } else if (node as usize) < corners.len() {
                        corners[node as usize]
                    } else {
                        skeleton.nodes[node as usize].position
                    }
                })
                .collect();
            faces.push(PlanFace {
                edge: self.footprint.edge(face.edge.ring, face.edge.index),
                points,
            });
        }
        faces
    }

    /// The upward unit normal of `edge`'s plane at `pitch`.
    fn normal(edge: &FootprintEdge, pitch: f64) -> DVec3 {
        let (s, c) = pitch.sin_cos();
        let n = edge.inward();
        DVec3::new(-s * n.x, c, -s * n.y)
    }

    fn lift(&self, edge: &FootprintEdge, p: DVec2) -> DVec3 {
        to3(p, self.height(edge.inward_distance(p)))
    }

    /// The pose and profile that extrude a plan outline, lifted onto `edge`'s plane at `pitch`,
    /// `offset` metres along its normal; `None` when nothing with area is left.
    fn on_plane(
        &self,
        edge: &FootprintEdge,
        pitch: f64,
        outline: &[DVec2],
        offset: f64,
    ) -> Option<(Pose, Vec<[f64; 2]>)> {
        let d = edge.direction();
        let ex = DVec3::new(d.x, 0.0, d.y);
        let ey = Self::normal(edge, pitch);
        let ez = ex.cross(ey);
        let lifted: Vec<DVec3> = outline.iter().map(|p| self.lift(edge, *p)).collect();
        let origin = *lifted.first()?;
        let flat: Vec<DVec2> = lifted
            .iter()
            .map(|p| DVec2::new((*p - origin).dot(ex), (*p - origin).dot(ez)))
            .collect();
        let profile = clean_ring(&flat, 1e-6);
        if profile.len() < 3 || crate::footprint::ring_area(&profile) < 1e-4 {
            return None;
        }
        let pose = Pose::at((origin + ey * offset).to_array())
            .rotated(DQuat::from_mat3(&DMat3::from_cols(ex, ey, ez)));
        Some((pose, profile.iter().map(|p| [p.x, p.y]).collect()))
    }

    /// The slabs, with the side faces each has along its outline.
    fn slabs(&self, faces: &[PlanFace]) -> (Vec<Element>, Vec<SlabSide>) {
        let mut out = Vec::new();
        let mut sides = Vec::new();
        for face in faces {
            let edge = face.edge;
            let tiers: Vec<(u32, Vec<Vec<DVec2>>)> = match self.tiers {
                Tiers::Hip { .. } => vec![(0, vec![face.points.clone()])],
                Tiers::Mansard { run, .. } => {
                    let (lower, upper) =
                        split_ring(&face.points, edge.a + edge.inward() * run, edge.inward());
                    vec![(0, lower), (1, upper)]
                }
            };
            for (tier, pieces) in tiers {
                for (k, piece) in pieces.iter().enumerate() {
                    let middle = piece.iter().map(|p| edge.inward_distance(*p)).sum::<f64>()
                        / f64::from(u32::try_from(piece.len()).unwrap_or(1));
                    let pitch = self.pitch_at(middle);
                    let Some((pose, profile)) = self.on_plane(&edge, pitch, piece, 0.0) else {
                        continue;
                    };
                    let n = Self::normal(&edge, pitch);
                    for (i, p) in piece.iter().enumerate() {
                        let q = piece[(i + 1) % piece.len()];
                        let (a, b) = (self.lift(&edge, *p), self.lift(&edge, q));
                        sides.push(SlabSide { a, b, n });
                    }
                    out.push(
                        Element::new(
                            format!("slab_{}_{}_{tier}_{k}", edge.ring, edge.index),
                            Geometry::extrude(profile, self.deck).placed(pose),
                            &self.roof_slot,
                        )
                        .uv(UvMode::Slope)
                        .collision(Collision::Hull)
                        .standalone()
                        .far(),
                    );
                }
            }
        }
        (out, sides)
    }

    /// A cap over every convex fold: each skeleton arc between two faces that turn down away
    /// from it, cut at the mansard break, run out to the eave corner or the rake.
    ///
    /// Collinear folds end to end between the same two planes are one cap, so a ridge that a
    /// node cuts in two (where a T's stem meets its bar, between two coplanar faces) does not
    /// put a cap's end in the plane of a slab's side. A cap that ends at a rake runs on 16 mm,
    /// into the middle of the barge board, for the same reason. A cap's square end can still
    /// lie in a slab's side where another fold leaves its node square to it in 3D, as two hips
    /// of a wedge can; that end runs on 3 mm, into the caps it meets there.
    fn caps(
        &self,
        skeleton: &StraightSkeleton,
        eaves: &Footprint,
        gables: &[GableEnd],
        sides: &[SlabSide],
    ) -> Vec<Element> {
        let corners: Vec<DVec2> = (0..eaves.ring_count())
            .flat_map(|ring| eaves.ring(ring).to_vec())
            .collect();
        let gabled: BTreeSet<u32> = gables.iter().map(|g| g.edge).collect();
        let is_gabled = |e: EdgeRef| e.ring == 0 && gabled.contains(&e.index);
        let place = |node: u32| {
            if let Some(gable) = gables.iter().find(|g| g.apex == node) {
                gable.peak
            } else if (node as usize) < corners.len() {
                corners[node as usize]
            } else {
                skeleton.nodes[node as usize].position
            }
        };
        let peaks: Vec<DVec2> = gables.iter().map(|g| g.peak).collect();
        let mut runs: Vec<CapRun> = Vec::new();
        for arc in &skeleton.arcs {
            if arc.faces.iter().any(|f| is_gabled(*f)) {
                continue;
            }
            let [f, g] = arc.faces.map(|e| self.footprint.edge(e.ring, e.index));
            // Which side of the arc g's face lies on: its outline runs along the arc one way.
            let face_g = &skeleton.face(arc.faces[1]).nodes;
            let k = face_g.len();
            let forward = (0..k).any(|i| face_g[i] == arc.from && face_g[(i + 1) % k] == arc.to);
            let (a, b) = (place(arc.from), place(arc.to));
            let Some(dir) = (b - a).try_normalize() else {
                continue;
            };
            let into_g = if forward { left(dir) } else { -left(dir) };
            if into_g.dot(f.inward() - g.inward()) <= 1e-9 {
                continue;
            }
            // Split at the mansard break, where the fold changes its angle.
            let mut stations = vec![a, b];
            if let Tiers::Mansard { run, .. } = self.tiers {
                let (da, db) = (f.inward_distance(a), f.inward_distance(b));
                if (da - run) * (db - run) < 0.0 {
                    stations.insert(1, a + (b - a) * ((run - da) / (db - da)));
                }
            }
            for pair in stations.windows(2) {
                let (p, q) = (pair[0], pair[1]);
                let middle = f.inward_distance((p + q) * 0.5);
                let pitch = self.pitch_at(middle);
                let (start, end) = (self.lift(&f, p), self.lift(&f, q));
                if start.distance(end) < 1e-3 {
                    continue;
                }
                let at_peak = |x: DVec2| peaks.iter().any(|m| m.distance(x) < 1e-9);
                runs.push(CapRun {
                    start,
                    end,
                    normals: [Self::normal(&f, pitch), Self::normal(&g, pitch)],
                    into_g,
                    peak: [at_peak(p), at_peak(q)],
                });
            }
        }
        while let Some((i, j)) = mergeable(&runs) {
            let b = runs.remove(j);
            let a = &mut runs[i];
            if a.end.distance(b.start) < 1e-9 {
                (a.end, a.peak[1]) = (b.end, b.peak[1]);
            } else if a.end.distance(b.end) < 1e-9 {
                (a.end, a.peak[1]) = (b.start, b.peak[0]);
            } else if a.start.distance(b.end) < 1e-9 {
                (a.start, a.peak[0]) = (b.start, b.peak[0]);
            } else {
                (a.start, a.peak[0]) = (b.end, b.peak[1]);
            }
        }
        runs.iter()
            .enumerate()
            .map(|(k, run)| {
                let u = (run.end - run.start).normalize();
                let on = |at: DVec3, out: DVec3, peak: bool| {
                    if peak {
                        return 0.016;
                    }
                    sides
                        .iter()
                        .filter_map(|side| side.ahead(at, out))
                        .map(|gap| gap.max(0.0) + 0.003)
                        .fold(0.0, f64::max)
                };
                let start = run.start - u * on(run.start, -u, run.peak[0]);
                let end = run.end + u * on(run.end, u, run.peak[1]);
                self.cap(format!("cap_{k}"), start, end, run.normals, run.into_g)
            })
            .collect()
    }

    /// A chevron swept from `start` to `end` along the fold between the plane of `n1` and that
    /// of `n2`, the side `into_g` points to in plan.
    fn cap(
        &self,
        id: String,
        start: DVec3,
        end: DVec3,
        [n1, n2]: [DVec3; 2],
        into_g: DVec2,
    ) -> Element {
        let u = (end - start).normalize();
        let half = n1.angle_between(n2) * 0.5;
        let bisector = (n1 + n2).normalize();
        let top = start + bisector * (self.deck / half.cos());
        let reach = self.deck * half.tan() + 0.03;
        let wing = |n: DVec3, toward: DVec2| {
            let s = n.cross(u).normalize();
            let s = if DVec2::new(s.x, s.z).dot(toward) < 0.0 {
                -s
            } else {
                s
            };
            top + s * reach - n * 0.02
        };
        let section = [
            wing(n1, -into_g),
            top + bisector * 0.06,
            wing(n2, into_g),
            top,
        ];
        Element::new(
            id,
            Geometry::sweep_section(section.map(|p| p.to_array()), (end - start).to_array()),
            &self.trim_slot,
        )
        .standalone()
    }

    /// The fascia: one sweep round each eave ring, or one from gable to gable along the outer
    /// ring's eaves, so no two boards meet at a corner.
    fn fascia(&self, eaves: &Footprint) -> Vec<Element> {
        let pitch = self.eave_pitch();
        let (s, c) = pitch.sin_cos();
        let y = self.height(-self.overhang);
        let depth = self.deck * s + 0.032;
        let section = [
            [-depth, -0.02],
            [0.0, -0.02],
            [0.0, self.deck * c],
            [-depth, self.deck * c],
        ];
        let mut out = Vec::new();
        let mut gables: Vec<usize> = self.gables.iter().map(|&g| g as usize).collect();
        gables.sort_unstable();
        for ring in 0..eaves.ring_count() {
            let points = eaves.ring(ring);
            let n = points.len();
            let id = format!("fascia_{}", out.len());
            if ring != 0 || gables.is_empty() {
                let path: Vec<[f64; 3]> = points.iter().map(|p| to3(*p, y).to_array()).collect();
                out.push(
                    Element::new(id, Geometry::sweep_closed(section, path), &self.trim_slot)
                        .standalone(),
                );
                continue;
            }
            for (k, &gable) in gables.iter().enumerate() {
                let next = gables[(k + 1) % gables.len()];
                // From the gable edge's end round to the next gable edge's start.
                let first = (gable + 1) % n;
                let count = (next + n - first) % n;
                let mut chain: Vec<DVec2> = (0..=count).map(|i| points[(first + i) % n]).collect();
                // Stop a centimetre short of each rake, inside the barge board, so the board's
                // end and the slab's rake face are not one plane.
                let len = chain.len();
                let head = (chain[1] - chain[0]).normalize();
                chain[0] += head * 0.01;
                let tail = (chain[len - 1] - chain[len - 2]).normalize();
                chain[len - 1] -= tail * 0.01;
                let path: Vec<[f64; 3]> = chain.iter().map(|p| to3(*p, y).to_array()).collect();
                out.push(
                    Element::new(
                        format!("fascia_{}", out.len()),
                        Geometry::sweep(section, path),
                        &self.trim_slot,
                    )
                    .standalone(),
                );
            }
        }
        out
    }

    /// A 12 mm board 10 mm under each eave's overhang, reaching 2 cm into the fascia.
    fn soffits(&self) -> Result<Vec<Element>, ValidationError> {
        let reach = self
            .footprint
            .offset(-(self.overhang + 0.02))
            .map_err(|error| {
                invalid(
                    self.path("overhang"),
                    format!(
                        "an overhang of {} m swallows an edge: {}",
                        self.overhang, error.reason
                    ),
                )
            })?;
        let pitch = self.eave_pitch();
        let mut out = Vec::new();
        for edge in self.footprint.edges() {
            if edge.ring == 0 && self.gables.contains(&edge.index) {
                continue;
            }
            let ring = reach.ring(edge.ring);
            let n = ring.len();
            let i = edge.index as usize;
            let strip = [ring[i], ring[(i + 1) % n], edge.b, edge.a];
            if let Some((pose, profile)) = self.on_plane(&edge, pitch, &strip, -0.022) {
                out.push(
                    Element::new(
                        format!("soffit_{}_{}", edge.ring, edge.index),
                        Geometry::extrude(profile, 0.012).placed(pose),
                        &self.trim_slot,
                    )
                    .standalone(),
                );
            }
        }
        Ok(out)
    }

    /// A chevron cornice round one ring of the mansard's break, wide enough to close the groove
    /// the two tiers' slabs leave above it.
    fn curb(&self, k: usize, ring: &[DVec2]) -> Element {
        let Tiers::Mansard {
            lower, run, upper, ..
        } = self.tiers
        else {
            unreachable!("only a mansard has a curb");
        };
        let normal = |p: f64| DVec2::new(-p.sin(), p.cos());
        let (nl, nu) = (normal(lower), normal(upper));
        let half = (lower - upper) * 0.5;
        let bisector = (nl + nu).normalize();
        let top = bisector * (self.deck / half.cos());
        let reach = self.deck * half.tan() + 0.03;
        let down = DVec2::new(-lower.cos(), -lower.sin());
        let up = DVec2::new(upper.cos(), upper.sin());
        let section = [
            top + down * reach - nl * 0.02,
            top + bisector * 0.06,
            top + up * reach - nu * 0.02,
            top,
        ];
        let y = self.height(run);
        let path: Vec<[f64; 3]> = ring.iter().map(|p| to3(*p, y).to_array()).collect();
        Element::new(
            format!("curb_{k}"),
            Geometry::sweep_closed(section.map(|p| [p.x, p.y]), path),
            &self.trim_slot,
        )
        .standalone()
    }

    /// The gable wall: the triangle under the two rakes in the wall's plane, carried
    /// `gable_wall` metres inward with its top faces on the neighbouring slabs' undersides.
    fn gable_wall_element(&self, gable: &GableEnd) -> Element {
        let n = self.footprint.outer().len();
        let e = gable.edge as usize;
        let edge = self.footprint.edge(0, gable.edge);
        let before = self
            .footprint
            .edge(0, u32::try_from((e + n - 1) % n).unwrap_or(0));
        let after = self
            .footprint
            .edge(0, u32::try_from((e + 1) % n).unwrap_or(0));
        let inward = edge.inward();
        let t = self.gable_wall;
        // Each inner point lies on the same line as its outer one, `t` in from the wall line.
        let along = |p: DVec2, d: DVec2| p + d * (t / inward.dot(d));
        let a_in = along(edge.a, -before.direction());
        let b_in = along(edge.b, after.direction());
        let peak_in = along(gable.wall_peak, -gable.along);
        let ridge = |p: DVec2| self.lift(&before, p);
        let points = [
            to3(edge.a, 0.0),
            to3(edge.b, 0.0),
            ridge(gable.wall_peak),
            to3(a_in, 0.0),
            to3(b_in, 0.0),
            ridge(peak_in),
        ];
        Element::new(
            format!("gable_{}", gable.edge),
            Geometry::hull(points.map(|p| p.to_array())),
            &self.wall_slot,
        )
        .uv(UvMode::Box)
        .collision(Collision::Hull)
        .standalone()
        .far()
    }

    /// A barge board along the rake, standing out from the rake's plane and reaching down
    /// past the fascia's end at each foot.
    fn barge(&self, gable: &GableEnd, eaves: &Footprint) -> Element {
        let n = self.footprint.outer().len();
        let e = gable.edge as usize;
        let edge = self.footprint.edge(0, gable.edge);
        let before = self
            .footprint
            .edge(0, u32::try_from((e + n - 1) % n).unwrap_or(0));
        let pitch = self.eave_pitch();
        let (s, c) = pitch.sin_cos();
        let (oa, ob) = (eaves.outer()[e], eaves.outer()[(e + 1) % n]);
        let d = edge.direction();
        let (u_peak, u_end) = ((gable.peak - oa).dot(d), (ob - oa).dot(d));
        let foot = self.height(-self.overhang);
        let peak = self.lift(&before, gable.peak).y;
        let thick = self.deck / c;
        let out = self.deck * s + 0.032;
        // The top line extrapolated past each foot, or the fascia's top, whichever is higher.
        let rise = |run: f64| (peak - foot) * (run + out) / run;
        let top_a =
            (foot + thick - (rise(u_peak) - (peak - foot))).max(foot + self.deck * c) + 0.02;
        let top_b = (foot + thick - (rise(u_end - u_peak) - (peak - foot)))
            .max(foot + self.deck * c)
            + 0.02;
        let profile = [
            [-out, foot - 0.02],
            [0.0, foot - 0.02],
            [u_peak, peak - 0.02],
            [u_end, foot - 0.02],
            [u_end + out, foot - 0.02],
            [u_end + out, top_b],
            [u_peak, peak + thick + 0.02],
            [-out, top_a],
        ];
        let x = DVec3::new(d.x, 0.0, d.y);
        let y = -to3(edge.inward(), 0.0);
        let pose = Pose::at(to3(oa, 0.0).to_array()).rotated(DQuat::from_mat3(&DMat3::from_cols(
            x,
            y,
            DVec3::Y,
        )));
        Element::new(
            format!("barge_{}", gable.edge),
            Geometry::extrude(profile, 0.032).placed(pose),
            &self.trim_slot,
        )
        .standalone()
    }
}
