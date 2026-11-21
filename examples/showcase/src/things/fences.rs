//! Run styles: wattle, post and rail, picket and drystone.
//!
//! Each style here is registered by [`super::styles`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].
//!
//! A style makes what [`ashlar_things::lay_run`] laid: a post at each station, the fence of
//! each bay and the leaf of each gate, in the building's frame. A bay no steeper than the
//! style's grade rakes with its ground; a steeper one is cut into level steps, each set on the
//! lowest ground it spans so nothing floats, and steps up at the next. Gates hang shut at
//! zero on a hinge named `gate-{id}` (`-a` and `-b` for a pair), turning a quarter turn and a
//! little either way, so a door rule opens them. On a slope each leaf hangs from its own post's
//! ground, its rails raked with the ground along the opening, and its hinge stands square to
//! the ground over the opening, so the leaf keeps its foot's gap over that ground as it swings.
//!
//! Every style's levels are cut for the default ladder (60 m, 250 m): the detailed set is
//! kept until the thin rule's 35 cm takes it, a stand-in of a few boxes replaces nothing from
//! there to 1.5 m, and the posts' boxes, or the drystone's body, are all that is left past it.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    clippy::too_many_lines,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a style's names are literals; a gate is drawn in one place"
)]

use std::f64::consts::TAU;
use std::sync::Arc;

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{
    Axis, CapBevel, Collision, Element, Geometry, GridBack, Joint, LoftStation, Pose, Profile2D,
    StandIn, UvMode, UvTransform, ValidationError,
};
use ashlar_things::{Bay, Family, Gate, GateKind, RunStyle, SplitMix64, Station, StationKind};

use super::outdoors::{join, moved};
use super::shapes;

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    Vec::new()
}

/// Every run style of this file.
#[must_use]
pub fn styles() -> Vec<Arc<dyn RunStyle>> {
    vec![
        Arc::new(Wattle),
        Arc::new(PostAndRail),
        Arc::new(Picket),
        Arc::new(Drystone),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to.
pub const SLOTS: &[(&str, &str)] = &[
    ("wattle", "showcase:wattle"),
    ("picket", "showcase:picket-white"),
];

/// The size below which a run's detail goes: under the default ladder's 35 cm.
const FINE: f64 = 0.3;
/// The size below which its stand-in goes: under the far level's 1.5 m.
const MIDDLE: f64 = 1.0;
/// How far a gate turns either way between posts; one hung off a pillar's side turns a
/// quarter turn, and stands against the wall there.
const SWING: f64 = 1.75;
const PILLAR_SWING: f64 = 1.55;

/// Drawn until the default ladder's first coarsening.
fn fine(element: Element) -> Element {
    element.lod_size(FINE)
}

/// Drawn from the first coarsening until the second.
fn middle(element: Element) -> Element {
    element.stand_in(StandIn::from_size(FINE)).lod_size(MIDDLE)
}

/// Drawn from the second coarsening on, however thin: what is left of a run at a distance.
fn far(element: Element) -> Element {
    element.stand_in(StandIn::from_size(MIDDLE)).lod_size(100.0)
}

/// A bay's plan frame: along it, and to its left.
fn plan(bay: &Bay) -> (DVec3, DVec3) {
    let d = DVec2::new(bay.to.x - bay.from.x, bay.to.z - bay.from.z).normalize_or(DVec2::X);
    (DVec3::new(d.x, 0.0, d.y), DVec3::new(-d.y, 0.0, d.x))
}

/// The bay's ground `t` of the way along it, from its samples.
fn ground(bay: &Bay, t: f64) -> f64 {
    let n = bay.ground.len();
    if n < 2 {
        return bay.from.y + (bay.to.y - bay.from.y) * t;
    }
    #[allow(clippy::cast_precision_loss, reason = "a few dozen samples")]
    let at = t.clamp(0.0, 1.0) * (n - 1) as f64;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an index within the samples"
    )]
    let k = (at.floor() as usize).min(n - 2);
    #[allow(clippy::cast_precision_loss, reason = "a few dozen samples")]
    let f = at - k as f64;
    bay.ground[k] + (bay.ground[k + 1] - bay.ground[k]) * f
}

/// The lowest ground between `t0` and `t1`, ends and samples within.
fn lowest(bay: &Bay, t0: f64, t1: f64) -> f64 {
    let n = bay.ground.len();
    let mut low = ground(bay, t0).min(ground(bay, t1));
    for (k, g) in bay.ground.iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "a few dozen samples")]
        let t = k as f64 / (n.max(2) - 1) as f64;
        if t > t0 && t < t1 {
            low = low.min(*g);
        }
    }
    low
}

/// Where a bay's fence stands: one raked run from end to end, or level steps.
#[derive(Clone, Copy, Debug)]
enum Course {
    /// From the ground at the start to the ground at the end, straight.
    Raked { from: f64, to: f64 },
    /// Level from `t0` to `t1` of the bay, its base at `base`.
    Level { t0: f64, t1: f64, base: f64 },
}

/// A bay's courses: raked when it is no steeper than `grade`, otherwise level steps rising
/// `rise` at most, each set on the lowest ground it spans.
fn courses(bay: &Bay, grade: f64, rise: f64) -> Vec<Course> {
    if bay.grade.abs() <= grade {
        return vec![Course::Raked {
            from: bay.from.y,
            to: bay.to.y,
        }];
    }
    let total = (bay.to.y - bay.from.y).abs();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few steps"
    )]
    let n = ((total / rise).ceil() as u32).clamp(1, 64);
    (0..n)
        .map(|k| {
            let (t0, t1) = (f64::from(k) / f64::from(n), f64::from(k + 1) / f64::from(n));
            Course::Level {
                t0,
                t1,
                base: lowest(bay, t0, t1),
            }
        })
        .collect()
}

/// The base of a course `t` along its bay.
fn base_at(course: Course, t: f64) -> f64 {
    match course {
        Course::Raked { from, to } => from + (to - from) * t,
        Course::Level { base, .. } => base,
    }
}

/// The span `[t0, t1]` a course covers.
fn span(course: Course) -> [f64; 2] {
    match course {
        Course::Raked { .. } => [0.0, 1.0],
        Course::Level { t0, t1, .. } => [t0, t1],
    }
}

/// A point `t` along a bay, `side` to its left, at height `y`.
fn at(bay: &Bay, t: f64, side: f64, y: f64) -> DVec3 {
    let (along, left) = plan(bay);
    let p = bay.from + along * (bay.length * t) + left * side;
    DVec3::new(p.x, y, p.z)
}

/// A box hull through a bay's course: from `t0` to `t1`, `half` either side, its foot and head
/// `[lo, hi]` over the base.
fn slab(bay: &Bay, course: Course, [t0, t1]: [f64; 2], half: f64, [lo, hi]: [f64; 2]) -> Geometry {
    Geometry::hull([t0, t1].into_iter().flat_map(|t| {
        let b = base_at(course, t);
        [-half, half].into_iter().flat_map(move |s| {
            [
                at(bay, t, s, b + lo).to_array(),
                at(bay, t, s, b + hi).to_array(),
            ]
        })
    }))
}

/// A square post from `foot` to `top` at `centre`, `half` its half-width, turned `heading`,
/// rounded by `radius`.
fn square_post(
    centre: DVec3,
    foot: f64,
    top: f64,
    half: [f64; 2],
    heading: f64,
    radius: f64,
    segments: u32,
) -> Geometry {
    let size = [2.0 * half[0], top - foot, 2.0 * half[1]];
    let solid = if radius > 0.0 {
        Geometry::rounded_box(size, radius, segments)
    } else {
        Geometry::cuboid(size)
    };
    solid.placed(
        Pose::at([centre.x, foot, centre.z])
            .rotated(DQuat::from_rotation_y(heading))
            .compose(Pose::at([-half[0], 0.0, -half[1]])),
    )
}

/// A straight member from `a` to `b` of a rounded rectangle `[across, up]`, its up toward +Y.
fn bar(a: DVec3, b: DVec3, size: [f64; 2]) -> Geometry {
    let forward = (b - a).normalize_or(DVec3::X);
    let profile = || Profile2D::rounded_rect(size, (size[0].min(size[1]) * 0.3).min(0.008), 2);
    Geometry::loft([
        LoftStation::frame(a.to_array(), forward.to_array(), [0.0, 1.0, 0.0], profile()),
        LoftStation::frame(b.to_array(), forward.to_array(), [0.0, 1.0, 0.0], profile()),
    ])
}

/// A riven rail through `points`, its jittered polygon `size` across and up.
fn rail(points: &[DVec3], size: [f64; 2], sides: u32, rng: &mut SplitMix64) -> Geometry {
    let section: Vec<[f64; 2]> = (0..sides)
        .map(|k| {
            let a = TAU * (f64::from(k) + rng.range(-0.15, 0.15)) / f64::from(sides);
            let s = 1.0 + rng.range(-0.12, 0.08);
            [a.cos() * size[0] * 0.5 * s, a.sin() * size[1] * 0.5 * s]
        })
        .collect();
    let n = points.len();
    Geometry::loft((0..n).map(|k| {
        let forward = if k == 0 {
            points[1] - points[0]
        } else if k + 1 == n {
            points[n - 1] - points[n - 2]
        } else {
            points[k + 1] - points[k - 1]
        }
        .normalize_or(DVec3::X);
        LoftStation::frame(
            points[k].to_array(),
            forward.to_array(),
            [0.0, 1.0, 0.0],
            Profile2D::polygon(section.clone()),
        )
    }))
}

/// The ground over a gate's opening as a plane: its rise per metre along +X and +Z, from the
/// posts' ground along the opening and the gate's `cross` across it.
fn slope(gate: &Gate) -> DVec2 {
    let d = DVec2::new(gate.to.x - gate.from.x, gate.to.z - gate.from.z);
    let width = d.length().max(1e-9);
    let d = d / width;
    d * ((gate.to.y - gate.from.y) / width) + DVec2::new(-d.y, d.x) * gate.cross
}

/// A gate's frame: the hinge's foot on the post at the gate's start or end, on the ground
/// sloping from that post, the plan direction the leaf runs from it, and its width.
fn hinge_at(gate: &Gate, at_start: bool, post: f64) -> (DVec3, DVec3, f64) {
    let d = DVec2::new(gate.to.x - gate.from.x, gate.to.z - gate.from.z);
    let width = d.length();
    let d = d.normalize_or(DVec2::X);
    let dir = DVec3::new(d.x, 0.0, d.y);
    let (origin, run) = if at_start {
        (gate.from, dir)
    } else {
        (gate.to, -dir)
    };
    let reach = run * (post + 0.012);
    let axis = origin + reach + DVec3::Y * slope(gate).dot(DVec2::new(reach.x, reach.z));
    (axis, run, width - 2.0 * post - 0.03)
}

/// One leaf of a gate: its hinge's id, the hinge's foot, the plan direction the leaf runs from
/// it, its width, how far its rails rise a metre along it, and the frame it turns in.
struct Leaf {
    id: String,
    axis: DVec3,
    run: DVec3,
    width: f64,
    rake: f64,
    frame: Pose,
}

impl Leaf {
    /// A leaf hung at `axis` running `run` over the ground `slope`: raked with the ground
    /// along it, and turning about the ground's normal, so every point of it keeps its height
    /// over a plane ground at any angle.
    fn new(id: String, axis: DVec3, run: DVec3, width: f64, slope: DVec2) -> Self {
        let normal = DVec3::new(-slope.x, 1.0, -slope.y).normalize();
        let frame = Pose::at(axis.to_array()).rotated(
            DQuat::from_rotation_arc(DVec3::Y, normal)
                * DQuat::from_rotation_y((-run.z).atan2(run.x)),
        );
        Self {
            id,
            axis,
            run,
            width,
            rake: slope.dot(DVec2::new(run.x, run.z)),
            frame,
        }
    }

    /// The pose that lays the leaf, drawn along +X from its hinge with +Y up, shut.
    fn pose(&self) -> Pose {
        Pose::at(self.axis.to_array())
            .rotated(DQuat::from_rotation_y((-self.run.z).atan2(self.run.x)))
    }
}

/// The leaves a gate hangs, the hinge 12 mm past `post`, the half-width the posts keep clear.
fn leaves(gate: &Gate, post: f64) -> Vec<Leaf> {
    let ground = slope(gate);
    match gate.kind {
        GateKind::Single { hinge_at_start } => {
            let (axis, run, width) = hinge_at(gate, hinge_at_start, post);
            vec![Leaf::new(
                format!("gate-{}", gate.id),
                axis,
                run,
                width,
                ground,
            )]
        }
        GateKind::Double => {
            let (a, ra, w) = hinge_at(gate, true, post);
            let (b, rb, _) = hinge_at(gate, false, post);
            vec![
                Leaf::new(
                    format!("gate-{}-a", gate.id),
                    a,
                    ra,
                    (w - 0.01) * 0.5,
                    ground,
                ),
                Leaf::new(
                    format!("gate-{}-b", gate.id),
                    b,
                    rb,
                    (w - 0.01) * 0.5,
                    ground,
                ),
            ]
        }
    }
}

/// A leaf's elements, posed and on its hinge, and the hinge, turning `swing` either way.
fn hung(
    leaf: &Leaf,
    swing: f64,
    pieces: Vec<(&str, Geometry, &'static str)>,
) -> (Vec<Element>, Joint) {
    let id = leaf.id.as_str();
    let pose = leaf.pose();
    let suffix = id
        .rsplit_once('-')
        .filter(|(_, s)| *s == "a" || *s == "b")
        .map_or(String::new(), |(_, s)| format!("-{s}"));
    let elements = pieces
        .into_iter()
        .map(|(name, geometry, slot)| {
            let element = Element::new(format!("{name}{suffix}"), moved(geometry, pose), slot)
                .uv(if slot == "iron" {
                    UvMode::Box
                } else {
                    UvMode::Intrinsic
                })
                .on_joint(id);
            if name == "leaf" {
                element.collision(Collision::Bounds)
            } else {
                element
            }
        })
        .collect();
    (
        elements,
        Joint::hinge(id, leaf.frame, Axis::Y, [-swing, swing]),
    )
}

/// `geometry` turned about `at` in the leaf's plane to lie along rails rising `rake` a metre,
/// and lifted with them.
fn raked(geometry: Geometry, at: DVec3, rake: f64) -> Geometry {
    if rake.abs() < 1e-12 {
        return geometry;
    }
    moved(
        geometry,
        Pose::at((at + DVec3::Y * (rake * at.x)).to_array())
            .rotated(DQuat::from_rotation_z(rake.atan()))
            .compose(Pose::at((-at).to_array())),
    )
}

/// Strap hinges and the pins they turn on, for a leaf drawn along +X from its hinge, `rails`
/// the heights of the straps, each strap along its rail.
fn straps(rails: &[f64], reach: f64, thick: f64, rake: f64) -> Geometry {
    join(rails.iter().flat_map(|y| {
        let strap = super::rounded(
            [-0.012, y - 0.02, thick * 0.5],
            [reach, y + 0.02, thick * 0.5 + 0.004],
            0.0015,
            1,
        );
        let knuckle = Geometry::cylinder(0.01, 0.06, 10).placed(Pose::at([-0.012, y - 0.03, 0.0]));
        [raked(strap, DVec3::new(0.0, *y, 0.0), rake), knuckle]
    }))
}

/// A latch on the leaf's free end: a bar and a catch on its face, along the raked rails.
fn latch(width: f64, y: f64, thick: f64, rake: f64) -> Geometry {
    raked(
        join([
            super::rounded(
                [width - 0.2, y - 0.012, thick * 0.5],
                [width + 0.015, y + 0.012, thick * 0.5 + 0.008],
                0.002,
                1,
            ),
            super::rounded(
                [width - 0.23, y - 0.03, thick * 0.5],
                [width - 0.2, y + 0.03, thick * 0.5 + 0.012],
                0.002,
                1,
            ),
        ]),
        DVec3::new(width - 0.1, y, 0.0),
        rake,
    )
}

// ---------------------------------------------------------------------------------------------
// Wattle.
// ---------------------------------------------------------------------------------------------

/// `village:wattle`: hurdles of withies woven between riven stakes, bound along the top, set
/// between stout stakes; a framed hurdle for a gate.
pub struct Wattle;

/// A wattle hurdle's height, and its post's.
const WATTLE: [f64; 2] = [1.05, 1.18];

/// A woven panel through a course: two rows of points weaving ±2.5 cm between stakes 30 cm
/// apart, 4 cm thick.
fn weave(bay: &Bay, course: Course, height: f64, phase: f64) -> Geometry {
    let [t0, t1] = span(course);
    let length = bay.length * (t1 - t0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few dozen columns"
    )]
    let columns = ((length / 0.075).ceil() as u32).max(2) + 1;
    let mut points = Vec::new();
    for row in [0.0, height] {
        for k in 0..columns {
            let t = t0 + (t1 - t0) * f64::from(k) / f64::from(columns - 1);
            let s = bay.length * t;
            let side = 0.025 * (std::f64::consts::PI * (s + phase) / 0.3).cos();
            points.push(at(bay, t, side, base_at(course, t) + 0.02 + row).to_array());
        }
    }
    Geometry::grid(points, columns, GridBack::Thickness(0.04))
}

impl RunStyle for Wattle {
    fn id(&self) -> &str {
        "village:wattle"
    }

    fn slots(&self) -> &[&str] {
        &["wattle", "bark", "weathered", "iron"]
    }

    fn max_grade(&self) -> f64 {
        0.25
    }

    fn post(&self, station: &Station, rng: &mut SplitMix64) -> Vec<Element> {
        let r = if station.kind == StationKind::GatePost {
            0.05
        } else {
            0.04
        };
        let top = station.at.y + WATTLE[1] + rng.range(-0.03, 0.03);
        let c = station.at;
        vec![
            Element::new(
                "stake",
                shapes::riven(
                    [c.x, station.low - 0.05, c.z],
                    [c.x, top, c.z],
                    [2.0 * r, 1.8 * r],
                    7,
                    0.07,
                    rng.next_u64(),
                ),
                "weathered",
            )
            .uv(UvMode::Intrinsic)
            .collision(Collision::Bounds)
            .lod_size(FINE),
            middle(Element::new(
                "stake-light",
                square_post(
                    c,
                    station.low,
                    top - 0.05,
                    [r * 0.8, r * 0.8],
                    station.heading,
                    0.0,
                    1,
                ),
                "weathered",
            )),
            far(Element::new(
                "stake-far",
                square_post(
                    c,
                    station.low,
                    top - 0.05,
                    [r * 0.8, r * 0.8],
                    station.heading,
                    0.0,
                    1,
                ),
                "weathered",
            )),
        ]
    }

    fn bay(&self, bay: &Bay, rng: &mut SplitMix64) -> Vec<Element> {
        let height = rng.range(1.0, 1.1);
        let phase = rng.range(0.0, 0.3);
        let mut panels = Vec::new();
        let mut binding = Vec::new();
        let mut stakes = Vec::new();
        let mut light = Vec::new();
        let mut rods = Vec::new();
        for course in courses(bay, self.max_grade(), 0.15) {
            let [t0, t1] = span(course);
            panels.push(weave(bay, course, height, phase));
            // The binding: a twisted withy along the top.
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few dozen points"
            )]
            let n = ((bay.length * (t1 - t0) / 0.15).ceil() as u32).max(2);
            let top: Vec<[f64; 3]> = (0..=n)
                .map(|k| {
                    let t = t0 + (t1 - t0) * f64::from(k) / f64::from(n);
                    let s = bay.length * t;
                    let side = 0.02 * (std::f64::consts::PI * (s + phase) / 0.3).cos();
                    at(bay, t, side, base_at(course, t) + 0.02 + height + 0.008).to_array()
                })
                .collect();
            binding.push(Geometry::sweep_curve(
                Profile2D::circle(0.014, 6),
                ashlar::Spine3D::polyline(top),
            ));
            light.push(slab(bay, course, [t0, t1], 0.02, [0.02, height + 0.02]));
        }
        // Stakes every 30 cm between the posts, through the weave and standing over it.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few stakes"
        )]
        let count = ((bay.length / 0.3).round() as u32).max(2);
        let all = courses(bay, self.max_grade(), 0.15);
        for k in 1..count {
            let t = f64::from(k) / f64::from(count);
            let course = all.iter().copied().find(|c| {
                let [a, b] = span(*c);
                t >= a && t <= b
            });
            let Some(course) = course else { continue };
            let b = base_at(course, t);
            let foot = at(bay, t, 0.0, ground(bay, t) - 0.08);
            let head = at(bay, t, 0.0, b + 0.02 + height + 0.05);
            stakes.push(shapes::riven(
                foot.to_array(),
                head.to_array(),
                [0.036, 0.03],
                5,
                0.04,
                rng.next_u64(),
            ));
        }
        // Four stakes of the hurdle stand in for its rods from the first coarsening.
        for share in [0.2, 0.4, 0.6, 0.8] {
            let Some(course) = all.iter().copied().find(|c| {
                let [a, b] = span(*c);
                share >= a && share <= b
            }) else {
                continue;
            };
            let foot = at(bay, share, 0.0, ground(bay, share) - 0.05);
            let head = base_at(course, share) + 0.02 + height + 0.05;
            rods.push(square_post(foot, foot.y, head, [0.015, 0.015], 0.0, 0.0, 1));
        }
        let mut out = vec![
            // The withies run along the hurdle, between its stakes.
            // The hurdle's hull is its collider: straight in plan, so it stays on the line
            // whether the bay rakes or steps, and a walker cannot pass between the stakes.
            fine(
                Element::new("weave", join(panels), "wattle")
                    .uv(UvMode::Box)
                    .uv_transform(UvTransform::IDENTITY.rotated(90.0)),
            )
            .collision(Collision::Hull),
            fine(Element::new("binding", join(binding), "wattle").uv(UvMode::Intrinsic)),
            middle(Element::new("hurdle-light", join(light), "wattle").uv(UvMode::Box)),
        ];
        if !rods.is_empty() {
            out.push(middle(
                Element::new("rods-light", join(rods), "bark").uv(UvMode::Box),
            ));
        }
        if !stakes.is_empty() {
            out.push(fine(
                Element::new("rods", join(stakes), "bark").uv(UvMode::Intrinsic),
            ));
        }
        out.push(far(Element::new(
            "hurdle-far",
            slab(bay, all[0], [0.0, 1.0], 0.02, [0.02, height]),
            "wattle",
        )));
        out
    }

    fn gate(
        &self,
        gate: &Gate,
        rng: &mut SplitMix64,
    ) -> Result<(Vec<Element>, Vec<Joint>), ValidationError> {
        let mut elements = Vec::new();
        let mut joints = Vec::new();
        for leaf in leaves(gate, 0.055 + HEEL) {
            let (width, up) = (leaf.width, |x: f64| leaf.rake * x);
            let height = 1.02;
            let t = 0.04;
            // The frame: two stiles, four rails and a brace, all rounded, and a woven infill.
            let stiles = [0.0, width].map(|x| {
                bar(
                    DVec3::new(x, 0.06 + up(x), 0.0),
                    DVec3::new(x, height + up(x), 0.0),
                    [0.05, t],
                )
            });
            let rails: Vec<Geometry> = [0.12, 0.42, 0.72, height - 0.03]
                .into_iter()
                .map(|y| {
                    bar(
                        DVec3::new(0.0, y, 0.0),
                        DVec3::new(width, y + up(width), 0.0),
                        [0.04, 0.035],
                    )
                })
                .collect();
            let brace = bar(
                DVec3::new(0.03, 0.14 + up(0.03), 0.0),
                DVec3::new(width - 0.03, height - 0.05 + up(width - 0.03), 0.0),
                [0.035, 0.03],
            );
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few dozen columns"
            )]
            let columns = ((width / 0.06).ceil() as u32).max(2) + 1;
            let mut infill = Vec::new();
            for y in [0.14, height - 0.06] {
                for k in 0..columns {
                    let x = 0.03 + (width - 0.06) * f64::from(k) / f64::from(columns - 1);
                    infill.push([x, y + up(x), 0.012 * (TAU * x / 0.24).cos() - 0.012]);
                }
            }
            let weave = Geometry::grid(infill, columns, GridBack::Thickness(0.022));
            let frame = join(stiles.into_iter().chain(rails).chain([brace]));
            let iron = straps(&[0.2, height - 0.15], 0.25, t, leaf.rake)
                .union(latch(width, 0.6, t, leaf.rake));
            let (mut parts, joint) = hung(
                &leaf,
                SWING,
                vec![
                    ("leaf", frame, "weathered"),
                    ("weave", weave, "wattle"),
                    ("iron", iron, "iron"),
                ],
            );
            let _ = rng.next_u64();
            elements.append(&mut parts);
            joints.push(joint);
        }
        Ok((elements, joints))
    }
}

// ---------------------------------------------------------------------------------------------
// Post and rail.
// ---------------------------------------------------------------------------------------------

/// `village:post-and-rail`: sawn posts with weathered caps and two or three riven rails
/// tenoned into them; a ledged and braced five-bar field gate.
pub struct PostAndRail;

/// The post's half-sizes and height.
const RAIL_POST: [f64; 3] = [0.06, 0.05, 1.15];

/// How far a field gate's round heel keeps its hinge off the post: its radius and a gap.
const HEEL: f64 = 0.038;

/// A five-bar gate leaf drawn along +X from its hinge: a round heel turning on the hinge's
/// axis, so it clears the post at any angle, a head stile, five bars, a brace, strap hinges
/// and a latch. The bars rise `rake` a metre from the heel.
fn field_gate(width: f64, rake: f64) -> Vec<(&'static str, Geometry, &'static str)> {
    let height = 1.1;
    let up = |x: f64| rake * x;
    let heel = super::outdoors::pole([0.0, 0.04, 0.0], [0.0, height + 0.04, 0.0], 0.042, 0.04, 12);
    let head = bar(
        DVec3::new(width, 0.04 + up(width), 0.0),
        DVec3::new(width, height + up(width), 0.0),
        [0.07, 0.06],
    );
    let mut wood = vec![heel, head];
    for k in 0..5 {
        let y = 0.12 + (height - 0.16) * f64::from(k) / 4.0;
        let deep = if k == 4 { 0.085 } else { 0.07 };
        wood.push(bar(
            DVec3::new(0.0, y, 0.0),
            DVec3::new(width, y + up(width), 0.0),
            [0.028, deep],
        ));
    }
    wood.push(bar(
        DVec3::new(0.05, 0.14 + up(0.05), 0.02),
        DVec3::new(width * 0.8, height - 0.04 + up(width * 0.8), 0.02),
        [0.026, 0.07],
    ));
    let iron = straps(&[0.12, height - 0.04], (width * 0.45).min(0.6), 0.03, rake).union(latch(
        width,
        height * 0.55,
        0.07,
        rake,
    ));
    vec![("leaf", join(wood), "weathered"), ("iron", iron, "iron")]
}

impl RunStyle for PostAndRail {
    fn id(&self) -> &str {
        "village:post-and-rail"
    }

    fn slots(&self) -> &[&str] {
        &["weathered", "iron"]
    }

    fn max_grade(&self) -> f64 {
        0.35
    }

    fn post(&self, station: &Station, rng: &mut SplitMix64) -> Vec<Element> {
        let [hx, hz, tall] = RAIL_POST;
        let grow = if station.kind == StationKind::GatePost {
            1.25
        } else {
            1.0
        };
        let (hx, hz) = (hx * grow, hz * grow);
        let c = station.at;
        let top = c.y + tall + rng.range(-0.01, 0.01);
        let body = square_post(
            c,
            station.low - 0.05,
            top,
            [hx, hz],
            station.heading,
            0.012,
            2,
        );
        // The weathered cap: the head sloped to shed water.
        let turn = DQuat::from_rotation_y(station.heading);
        let corner = |x: f64, y: f64, z: f64| {
            (DVec3::new(c.x, y, c.z) + turn * DVec3::new(x, 0.0, z)).to_array()
        };
        let cap = Geometry::hull([
            corner(-hx - 0.01, top - 0.015, -hz - 0.01),
            corner(hx + 0.01, top - 0.015, -hz - 0.01),
            corner(hx + 0.01, top - 0.015, hz + 0.01),
            corner(-hx - 0.01, top - 0.015, hz + 0.01),
            corner(-hx - 0.01, top + 0.01, -hz - 0.01),
            corner(hx + 0.01, top + 0.01, -hz - 0.01),
            corner(hx + 0.01, top + 0.03, hz + 0.01),
            corner(-hx - 0.01, top + 0.03, hz + 0.01),
        ]);
        vec![
            fine(
                super::outdoors::upright(Element::new("post", body, "weathered"))
                    .collision(Collision::Bounds),
            ),
            fine(Element::new("cap", cap, "weathered").uv(UvMode::Box)),
            middle(Element::new(
                "post-light",
                square_post(c, station.low, top, [hx, hz], station.heading, 0.0, 1),
                "weathered",
            )),
            far(Element::new(
                "post-far",
                square_post(c, station.low, top, [hx, hz], station.heading, 0.0, 1),
                "weathered",
            )),
        ]
    }

    fn bay(&self, bay: &Bay, rng: &mut SplitMix64) -> Vec<Element> {
        let three = rng.unit() < 0.6;
        let heights: &[f64] = if three {
            &[0.3, 0.62, 0.94]
        } else {
            &[0.42, 0.88]
        };
        let inset = RAIL_POST[0] - 0.04;
        let t0 = inset / bay.length;
        let t1 = 1.0 - t0;
        let course = courses(bay, f64::INFINITY, 1.0)[0];
        let mut rails = Vec::new();
        for h in heights {
            let sag = rng.range(0.0, 0.01);
            let points: Vec<DVec3> = (0..=4)
                .map(|k| {
                    let t = t0 + (t1 - t0) * f64::from(k) / 4.0;
                    let dip = sag * (std::f64::consts::PI * f64::from(k) / 4.0).sin();
                    at(
                        bay,
                        t,
                        rng.range(-0.004, 0.004),
                        base_at(course, t) + h - dip,
                    )
                })
                .collect();
            rails.push(rail(&points, [0.05, 0.08], 7, rng));
        }
        let top = heights[heights.len() - 1];
        vec![
            // The rails' hull, from the lowest to the highest, stops a walker between the posts.
            fine(Element::new("rails", join(rails), "weathered").uv(UvMode::Intrinsic))
                .collision(Collision::Hull),
            middle(Element::new(
                "rail-light",
                slab(bay, course, [t0, t1], 0.022, [top - 0.04, top + 0.04]),
                "weathered",
            )),
        ]
    }

    fn gate(
        &self,
        gate: &Gate,
        _rng: &mut SplitMix64,
    ) -> Result<(Vec<Element>, Vec<Joint>), ValidationError> {
        let mut elements = Vec::new();
        let mut joints = Vec::new();
        for leaf in leaves(gate, RAIL_POST[0] * 1.25 + HEEL) {
            let (mut parts, joint) = hung(&leaf, SWING, field_gate(leaf.width, leaf.rake));
            elements.append(&mut parts);
            joints.push(joint);
        }
        Ok((elements, joints))
    }
}

// ---------------------------------------------------------------------------------------------
// Picket.
// ---------------------------------------------------------------------------------------------

/// `village:picket`: square posts with ball finials, two rails behind white pointed pickets,
/// and a kick board along the ground; a picket gate with a Z brace.
pub struct Picket;

/// The picket post's half-width and height; the pickets' height and pitch.
const PICKET: [f64; 4] = [0.045, 1.0, 0.95, 0.11];

/// A picket's outline, `[across, up]`, from its foot to its eased point.
fn picket_outline(tall: f64) -> Vec<[f64; 2]> {
    let w = 0.035;
    vec![
        [-w, 0.0],
        [w, 0.0],
        [w, tall - 0.045],
        [0.0, tall],
        [-w, tall - 0.045],
    ]
}

/// One picket at `p` on a run along `along`, its face toward `left`.
fn picket(p: DVec3, along: DVec3, left: DVec3, tall: f64) -> Geometry {
    super::street::slab(
        &picket_outline(tall),
        p - left * 0.009,
        along,
        DVec3::Y,
        left,
        0.018,
    )
    .with_cap_bevel(CapBevel::fillet(0.003, 1))
}

impl RunStyle for Picket {
    fn id(&self) -> &str {
        "village:picket"
    }

    fn slots(&self) -> &[&str] {
        &["picket", "weathered", "iron"]
    }

    fn max_grade(&self) -> f64 {
        0.12
    }

    fn post(&self, station: &Station, _rng: &mut SplitMix64) -> Vec<Element> {
        let [half, tall, ..] = PICKET;
        let half = if station.kind == StationKind::GatePost {
            half * 1.2
        } else {
            half
        };
        let c = station.at;
        let top = c.y + tall;
        let body = square_post(
            c,
            station.low - 0.05,
            top,
            [half, half],
            station.heading,
            0.008,
            1,
        );
        let finial = Geometry::revolve(
            vec![
                [0.0, 0.0],
                [0.03, 0.0],
                [0.03, 0.012],
                [0.013, 0.024],
                [0.03, 0.055],
                [0.022, 0.083],
                [0.0, 0.095],
            ],
            10,
        )
        .placed(Pose::at([c.x, top, c.z]));
        vec![
            fine(
                super::outdoors::upright(Element::new("post", body, "picket"))
                    .collision(Collision::Bounds),
            ),
            fine(
                Element::new("finial", finial, "picket").uv(UvMode::Cylindrical { axis: Axis::Y }),
            ),
            middle(Element::new(
                "post-light",
                square_post(c, station.low, top, [half, half], station.heading, 0.0, 1),
                "picket",
            )),
            far(Element::new(
                "post-far",
                square_post(c, station.low, top, [half, half], station.heading, 0.0, 1),
                "picket",
            )),
        ]
    }

    fn bay(&self, bay: &Bay, _rng: &mut SplitMix64) -> Vec<Element> {
        let [half, _, tall, pitch] = PICKET;
        let (along, left) = plan(bay);
        let inset = half / bay.length;
        let all = courses(bay, self.max_grade(), f64::INFINITY);
        // Stepped, the bay is one level step set on its lowest end, so it steps up at the
        // next post and nothing floats over the ground.
        let course = all[0];
        let base = |t: f64| base_at(course, t) + 0.1;
        let mut rails = Vec::new();
        for h in [0.22, 0.72] {
            rails.push(bar(
                at(bay, inset, -0.026, base(inset) + h),
                at(bay, 1.0 - inset, -0.026, base(1.0 - inset) + h),
                [0.03, 0.07],
            ));
        }
        // The kick board under the pickets, its foot following the ground.
        let mut kick = Vec::new();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few dozen samples"
        )]
        let n = ((bay.length / 0.5).ceil() as u32).max(1);
        for k in 0..n {
            let (a, b) = (f64::from(k) / f64::from(n), f64::from(k + 1) / f64::from(n));
            let (a, b) = (a.max(inset), b.min(1.0 - inset));
            if b <= a {
                continue;
            }
            kick.push(Geometry::hull([a, b].into_iter().flat_map(|t| {
                let g = ground(bay, t) - 0.04;
                [-0.034, -0.012].into_iter().flat_map(move |s| {
                    [
                        at(bay, t, s, g).to_array(),
                        at(bay, t, s, base(t) + 0.005).to_array(),
                    ]
                })
            })));
        }
        let mut pickets = Vec::new();
        let usable = bay.length * (1.0 - 2.0 * inset) - 0.07;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few dozen pickets"
        )]
        let count = ((usable / pitch).floor() as u32).max(1);
        let step = usable / f64::from(count);
        for k in 0..=count {
            let s = bay.length * inset + 0.035 + step * f64::from(k);
            let t = s / bay.length;
            let p = at(bay, t, 0.0, base(t));
            pickets.push(picket(p, along, left, tall));
        }
        let top = |t: f64| base(t) + tall;
        vec![
            fine(Element::new("pickets", join(pickets), "picket").uv(UvMode::Box))
                .collision(Collision::Hull),
            fine(Element::new("rails", join(rails), "picket").uv(UvMode::Box)),
            fine(Element::new("kick", join(kick), "picket").uv(UvMode::Box)),
            middle(Element::new(
                "pickets-light",
                Geometry::hull([inset, 1.0 - inset].into_iter().flat_map(|t| {
                    [-0.009, 0.009].into_iter().flat_map(move |s| {
                        [
                            at(bay, t, s, base(t)).to_array(),
                            at(bay, t, s, top(t) - 0.04).to_array(),
                        ]
                    })
                })),
                "picket",
            )),
        ]
    }

    fn gate(
        &self,
        gate: &Gate,
        _rng: &mut SplitMix64,
    ) -> Result<(Vec<Element>, Vec<Joint>), ValidationError> {
        let mut elements = Vec::new();
        let mut joints = Vec::new();
        let [half, _, tall, pitch] = PICKET;
        for leaf in leaves(gate, half * 1.2 + HEEL) {
            let (width, up) = (leaf.width, |x: f64| leaf.rake * x);
            let foot = 0.08;
            let mut wood = Vec::new();
            for y in [foot + 0.12, foot + 0.62] {
                wood.push(bar(
                    DVec3::new(0.0, y, -0.026),
                    DVec3::new(width, y + up(width), -0.026),
                    [0.03, 0.08],
                ));
            }
            wood.push(bar(
                DVec3::new(0.04, foot + 0.16 + up(0.04), -0.026),
                DVec3::new(width - 0.04, foot + 0.58 + up(width - 0.04), -0.026),
                [0.03, 0.07],
            ));
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few pickets"
            )]
            let count = (((width - 0.07) / pitch).floor() as u32).max(1);
            let step = (width - 0.07) / f64::from(count);
            for k in 0..=count {
                let x = 0.035 + step * f64::from(k);
                wood.push(picket(
                    DVec3::new(x, foot + up(x), 0.0),
                    DVec3::X,
                    DVec3::Z,
                    tall - 0.02,
                ));
            }
            let iron = straps(&[foot + 0.12, foot + 0.62], 0.22, 0.009 * 2.0, leaf.rake)
                .union(latch(width, foot + 0.4, 0.018, leaf.rake));
            let (mut parts, joint) = hung(
                &leaf,
                SWING,
                vec![("leaf", join(wood), "picket"), ("iron", iron, "iron")],
            );
            elements.append(&mut parts);
            joints.push(joint);
        }
        Ok((elements, joints))
    }
}

// ---------------------------------------------------------------------------------------------
// Drystone.
// ---------------------------------------------------------------------------------------------

/// `village:drystone`: a battered field-stone wall following its ground, topped with a cope of
/// stones on edge and tied by through-stones; dressed pillars and a field gate at a gate.
pub struct Drystone;

/// The wall's half-width at its foot and its head, its height, and how deep it is sunk.
const WALL: [f64; 4] = [0.3, 0.2, 1.05, 0.1];

/// The wall's body over a course: a hull for each stretch between ground samples, its sides
/// battered, its foot sunk, its head `top` over the course's base.
fn body(bay: &Bay, course: Course, top: f64) -> Geometry {
    let [t0, t1] = span(course);
    let n = bay.ground.len().max(2);
    let mut ts: Vec<f64> = (0..n)
        .map(|k| {
            #[allow(clippy::cast_precision_loss, reason = "a few dozen samples")]
            let t = k as f64 / (n - 1) as f64;
            t
        })
        .filter(|t| *t > t0 && *t < t1)
        .collect();
    ts.insert(0, t0);
    ts.push(t1);
    let [foot, head, _, sink] = WALL;
    let section = |t: f64| {
        let low = ground(bay, t) - sink;
        let high = match course {
            Course::Raked { .. } => ground(bay, t) + top,
            Course::Level { base, .. } => base + top,
        };
        [
            at(bay, t, -foot, low),
            at(bay, t, foot, low),
            at(bay, t, head, high),
            at(bay, t, -head, high),
        ]
        .map(|p| p.to_array())
    };
    join(
        ts.windows(2)
            .map(|w| Geometry::hull(section(w[0]).into_iter().chain(section(w[1])))),
    )
}

/// A stone: eight jittered points round a box `[along, up, across]` at `p`, turned to `along`.
fn stone(p: DVec3, along: DVec3, left: DVec3, size: [f64; 3], rng: &mut SplitMix64) -> Geometry {
    Geometry::hull((0..8).map(|k| {
        let (sx, sy, sz) = (
            if k & 1 == 0 { -0.5 } else { 0.5 },
            if k & 2 == 0 { 0.0 } else { 1.0 },
            if k & 4 == 0 { -0.5 } else { 0.5 },
        );
        let j = |r: &mut SplitMix64| 1.0 + r.range(-0.18, 0.18);
        (p + along * (sx * size[0] * j(rng))
            + DVec3::Y * (sy * size[1] * j(rng))
            + left * (sz * size[2] * j(rng)))
        .to_array()
    }))
}

impl RunStyle for Drystone {
    fn id(&self) -> &str {
        "village:drystone"
    }

    fn slots(&self) -> &[&str] {
        &["drystone", "dressed_stone", "weathered", "iron"]
    }

    fn max_grade(&self) -> f64 {
        0.2
    }

    fn post(&self, station: &Station, rng: &mut SplitMix64) -> Vec<Element> {
        let c = station.at;
        match station.kind {
            StationKind::Line => Vec::new(),
            StationKind::GatePost => {
                // A dressed pillar with a cap stone.
                let top = c.y + 1.4;
                vec![
                    fine(
                        Element::new(
                            "pillar",
                            square_post(
                                c,
                                station.low - 0.1,
                                top,
                                [0.22, 0.22],
                                station.heading,
                                0.02,
                                2,
                            ),
                            "dressed_stone",
                        )
                        .uv(UvMode::Box)
                        .collision(Collision::Bounds),
                    ),
                    fine(
                        Element::new(
                            "pillar-cap",
                            square_post(
                                c,
                                top - 0.005,
                                top + 0.09,
                                [0.26, 0.26],
                                station.heading,
                                0.02,
                                2,
                            ),
                            "dressed_stone",
                        )
                        .uv(UvMode::Box),
                    ),
                    middle(Element::new(
                        "pillar-light",
                        square_post(
                            c,
                            station.low,
                            top + 0.09,
                            [0.22, 0.22],
                            station.heading,
                            0.0,
                            1,
                        ),
                        "dressed_stone",
                    )),
                    far(Element::new(
                        "pillar-far",
                        square_post(
                            c,
                            station.low,
                            top + 0.09,
                            [0.22, 0.22],
                            station.heading,
                            0.0,
                            1,
                        ),
                        "dressed_stone",
                    )),
                ]
            }
            StationKind::End | StationKind::Corner => {
                // A pier where the wall turns or ends: its section square, battered to its head.
                let [foot, head, tall, sink] = WALL;
                let turn = DQuat::from_rotation_y(station.heading);
                let point = |x: f64, y: f64, z: f64| {
                    (c + turn * DVec3::new(x, 0.0, z) + DVec3::Y * y).to_array()
                };
                let high = c.y + tall + rng.range(0.0, 0.03);
                let pier = Geometry::hull(
                    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                        .into_iter()
                        .flat_map(|(x, z)| {
                            [
                                point(x * foot, station.low - sink - c.y, z * foot),
                                point(x * head, high - c.y, z * head),
                            ]
                        }),
                );
                vec![
                    Element::new("pier", pier, "drystone")
                        .uv(UvMode::Box)
                        .collision(Collision::Hull)
                        .lod_size(MIDDLE * 2.0),
                ]
            }
        }
    }

    fn bay(&self, bay: &Bay, rng: &mut SplitMix64) -> Vec<Element> {
        let (along, left) = plan(bay);
        let top = WALL[2] + rng.range(-0.01, 0.01);
        let all = courses(bay, self.max_grade(), 0.15);
        let mut bodies = Vec::new();
        let mut cope = Vec::new();
        for course in &all {
            bodies.push(body(bay, *course, top));
            // The cope: stones on edge every 10 cm along the head.
            let [t0, t1] = span(*course);
            let length = bay.length * (t1 - t0);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few dozen stones"
            )]
            let n = ((length / 0.1).floor() as u32).max(1);
            for k in 0..n {
                let t = t0 + (t1 - t0) * (f64::from(k) + 0.5) / f64::from(n);
                let head = match course {
                    Course::Raked { .. } => ground(bay, t) + top,
                    Course::Level { base, .. } => base + top,
                };
                let size = [
                    rng.range(0.08, 0.12),
                    rng.range(0.13, 0.18),
                    rng.range(0.25, 0.35),
                ];
                cope.push(stone(at(bay, t, 0.0, head - 0.02), along, left, size, rng));
            }
        }
        // Two through-stones a bay, low in the wall and a little proud of both faces.
        let mut through = Vec::new();
        for share in [0.3, 0.7] {
            let t = share + rng.range(-0.08, 0.08);
            let course = all.iter().copied().find(|c| {
                let [a, b] = span(*c);
                t >= a && t <= b
            });
            let Some(course) = course else { continue };
            let base = match course {
                Course::Raked { .. } => ground(bay, t),
                Course::Level { base, .. } => base,
            };
            through.push(stone(
                at(bay, t, 0.0, base + top * 0.3),
                along,
                left,
                // Out of each face by a few centimetres at the foot, flush toward the head:
                // a stone a hand proud read as a dark box stuck in the wall.
                [0.22, 0.10, 0.54],
                rng,
            ));
        }
        let mut out = vec![
            Element::new("body", join(bodies), "drystone")
                .uv(UvMode::Box)
                .collision(Collision::Hull)
                .lod_size(MIDDLE),
            fine(Element::new("cope", join(cope), "drystone").uv(UvMode::Box)),
            far(Element::new(
                "body-far",
                slab(bay, all[0], [0.0, 1.0], WALL[1], [-0.05, top]),
                "drystone",
            )),
        ];
        if !through.is_empty() {
            out.push(fine(
                Element::new("through", join(through), "drystone").uv(UvMode::Box),
            ));
        }
        out
    }

    fn gate(
        &self,
        gate: &Gate,
        _rng: &mut SplitMix64,
    ) -> Result<(Vec<Element>, Vec<Joint>), ValidationError> {
        let mut elements = Vec::new();
        let mut joints = Vec::new();
        for leaf in leaves(gate, 0.22 + HEEL) {
            let (mut parts, joint) = hung(&leaf, PILLAR_SWING, field_gate(leaf.width, leaf.rake));
            elements.append(&mut parts);
            joints.push(joint);
        }
        Ok((elements, joints))
    }
}
