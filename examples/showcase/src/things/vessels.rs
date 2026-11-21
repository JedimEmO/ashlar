//! Vessels and containers: crocks, bottles, baskets, sacks, barrels, buckets and crates.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].
//!
//! The file also holds the small frame its two sister files, `kitchen` and `homewares`, build
//! on. A `Plain` family is a table of words (its id, kind, class, parameters and states)
//! and two functions: one answers the footprint, the other the elements of each level. The
//! frame resolves the request, reads `detail` apart from the drawn parameters so an unset
//! request is always `full`, limits each set of elements to its levels, and writes the
//! metadata. What a family has to get right is then only its geometry.
//!
//! Round things turn in a count of segments divisible by four, so a vertex lies on each of
//! `±x` and `±z` and the drawn bounds meet the footprint exactly.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals"
)]

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use ashlar::glam::{DQuat, DVec3};
use ashlar::sdf::Sdf;
use ashlar::{
    Axis, Collision, Element, Geometry, GridBack, Joint, LoftStation, Part, Pose, Profile2D,
    Socket, SocketSurface, Spine3D, UvMode, UvTransform, ValidationError,
};
use ashlar_cloth::{Collider, Draped, HangSpec, Hold, Weight, hang};
use ashlar_things::{
    Family, ParamRange, ParamSpec, SplitMix64, StateSpec, Thing, ThingClass, ThingRequest, Value,
    fnv1a,
};

use super::{Params, coarse, cube, fine, meta, middle, refused, rounded, shapes};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(Plain {
            id: "village:crock",
            kind: "crock",
            class: ThingClass::small(),
            params: CROCK_PARAMS,
            states: CROCK_STATES,
            variants: 8,
            tags: &["vessel", "container"],
            size: crock_size,
            build: crock,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:bottle",
            kind: "bottle",
            class: ThingClass::small(),
            params: BOTTLE_PARAMS,
            states: REST_STATES,
            variants: 6,
            tags: &["vessel"],
            size: bottle_size,
            build: bottle,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:basket",
            kind: "basket",
            class: ThingClass::small(),
            params: BASKET_PARAMS,
            states: BASKET_STATES,
            variants: 6,
            tags: &["container"],
            size: basket_size,
            build: basket,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:sack",
            kind: "sack",
            class: ThingClass::furniture(),
            params: SACK_PARAMS,
            states: SACK_STATES,
            variants: 8,
            tags: &["cloth"],
            size: sack_size,
            build: sack,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:barrel",
            kind: "barrel",
            class: ThingClass::furniture(),
            params: BARREL_PARAMS,
            states: BARREL_STATES,
            variants: 6,
            tags: &["container"],
            size: barrel_size,
            build: barrel,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:bucket",
            kind: "bucket",
            class: ThingClass::small(),
            params: BUCKET_PARAMS,
            states: BUCKET_STATES,
            variants: 4,
            tags: &["vessel", "container"],
            size: bucket_size,
            build: bucket,
            hook: None,
        }),
        Arc::new(Plain {
            id: "village:crate",
            kind: "crate",
            class: ThingClass::furniture(),
            params: CRATE_PARAMS,
            states: CRATE_STATES,
            variants: 6,
            tags: &["container", "wood"],
            size: crate_size,
            build: crate_build,
            hook: None,
        }),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to. A slot
/// another file lists already (`weathered`, `still_water`, `straw`, `rope`, `twine` and
/// `sacking` are the yard's) is not listed again, since each slot is bound once.
pub const SLOTS: &[(&str, &str)] = &[
    ("stoneware", "showcase:stoneware"),
    ("bottle_glass", "showcase:bottle-glass"),
    ("wicker", "showcase:withy"),
    ("linen", "showcase:linen"),
];

// ---------------------------------------------------------------------------------------
// The frame the household families share.
// ---------------------------------------------------------------------------------------

/// `detail = full | merged`: every family of this pass takes it. `merged` is set dressing
/// drawn inside a room's merged group, with fewer segments and no faces nobody sees.
pub(crate) const DETAIL: ParamSpec = ParamSpec {
    name: "detail",
    range: ParamRange::Choice(&["full", "merged"]),
    doc: "full for a loose thing, merged for set dressing; full when unset",
};

/// `size`, for a family whose dimensions are each their own parameter: set, it pins every
/// dimension the request leaves unset at that share of its range, so `0`, `0.5` and `1` are
/// the family's small, middling and large thing. Unset, it changes nothing the seed draws.
pub(crate) const SCALE: ParamSpec = ParamSpec {
    name: "size",
    range: ParamRange::Float([0.0, 1.0]),
    doc: "every unset dimension at this share of its range; drawn from the seed when unset",
};

/// The state `rest`, upright or lying, which a pile asks for.
pub(crate) const REST_STATES: &[StateSpec] = &[StateSpec {
    name: "rest",
    values: &["upright", "flat"],
    default: "upright",
}];

/// What a family's footprint answers.
pub(crate) type SizeFn = fn(&Params, &ThingRequest) -> [f64; 3];
/// What a family's build answers, given the footprint.
pub(crate) type BuildFn = fn(&Params, &ThingRequest, [f64; 3]) -> Result<Made, ValidationError>;
/// Where a hung thing hangs from.
pub(crate) type HookFn = fn(&Params, &ThingRequest) -> [f64; 3];

/// The elements of one made thing by the levels they are drawn at, and its sockets and
/// joints.
#[derive(Default)]
pub(crate) struct Made {
    /// Level 0 only.
    pub(crate) fine: Vec<Element>,
    /// Level 1 only.
    pub(crate) light: Vec<Element>,
    /// Level 2 on.
    pub(crate) coarse: Vec<Element>,
    /// Every level: what is on a joint.
    pub(crate) every: Vec<Element>,
    pub(crate) sockets: Vec<Socket>,
    pub(crate) joints: Vec<Joint>,
    /// The sockets with surfaces, by id, for the metadata.
    pub(crate) holds: Vec<&'static str>,
}

/// A family from a table and two functions.
pub(crate) struct Plain {
    pub(crate) id: &'static str,
    pub(crate) kind: &'static str,
    pub(crate) class: ThingClass,
    /// Every parameter, [`DETAIL`] among them.
    pub(crate) params: &'static [ParamSpec],
    pub(crate) states: &'static [StateSpec],
    pub(crate) variants: u32,
    pub(crate) tags: &'static [&'static str],
    pub(crate) size: SizeFn,
    pub(crate) build: BuildFn,
    pub(crate) hook: Option<HookFn>,
}

impl Plain {
    /// The parameters drawn from the seed: all but `detail`.
    fn drawn(&self) -> Vec<ParamSpec> {
        self.params
            .iter()
            .filter(|spec| spec.name != DETAIL.name)
            .cloned()
            .collect()
    }

    /// The request without `detail`, and what it asked for: `full` when unset.
    fn split(
        &self,
        request: &ThingRequest,
    ) -> Result<(ThingRequest, &'static str), ValidationError> {
        let mut bare = request.clone();
        let detail = match bare.params.remove(DETAIL.name) {
            None => "full",
            Some(Value::Choice(name)) if name == "full" => "full",
            Some(Value::Choice(name)) if name == "merged" => "merged",
            Some(other) => {
                return Err(refused(
                    &format!("{}.params[detail]", self.id),
                    format!("{other:?} is not full or merged"),
                ));
            }
        };
        Ok((bare, detail))
    }

    fn resolve(&self, request: &ThingRequest) -> Result<Params, ValidationError> {
        let (bare, detail) = self.split(request)?;
        let mut params = Params::of(&bare, &self.drawn(), self.id)?;
        self.scaled(&mut params, request);
        params
            .0
            .insert(DETAIL.name.to_owned(), Value::Choice(detail.to_owned()));
        Ok(params)
    }

    /// Every dimension the request leaves unset at the share [`SCALE`] asks for.
    fn scaled(&self, params: &mut Params, request: &ThingRequest) {
        if !self.params.contains(&SCALE) {
            return;
        }
        let Some(share) = request.params.get(SCALE.name).and_then(Value::float) else {
            return;
        };
        for spec in self.params {
            if spec.name == SCALE.name || request.params.contains_key(spec.name) {
                continue;
            }
            let value = match spec.range {
                ParamRange::Float([lo, hi]) => Value::Float(lo + (hi - lo) * share),
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_precision_loss,
                    reason = "a family's counts are a handful"
                )]
                ParamRange::Int([lo, hi]) => {
                    Value::Int(lo + ((hi - lo) as f64 * share).round() as i64)
                }
                _ => continue,
            };
            params.0.insert(spec.name.to_owned(), value);
        }
    }

    fn lenient(&self, request: &ThingRequest) -> Params {
        let (bare, detail) = self
            .split(request)
            .unwrap_or_else(|_| (ThingRequest::seeded(request.seed), "full"));
        let mut params = Params::lenient(&bare, &self.drawn(), self.id);
        self.scaled(&mut params, request);
        params
            .0
            .insert(DETAIL.name.to_owned(), Value::Choice(detail.to_owned()));
        params
    }
}

impl Family for Plain {
    fn id(&self) -> &str {
        self.id
    }

    fn kind(&self) -> &str {
        self.kind
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        self.params
    }

    fn states(&self) -> &[StateSpec] {
        self.states
    }

    fn variants(&self) -> u32 {
        self.variants
    }

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        (self.size)(&self.lenient(request), request)
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = self.resolve(request)?;
        request.check_states(self.states, self.id)?;
        let size = (self.size)(&params, request);
        let made = (self.build)(&params, request, size)?;
        let class = &self.class;
        let mut part = Part::builder(self.id);
        for joint in made.joints {
            part = part.joint(joint);
        }
        for element in made.fine {
            part = part.element(fine(element, class));
        }
        for element in made.light {
            part = part.element(middle(element, class));
        }
        for element in made.coarse {
            part = part.element(coarse(element, class));
        }
        for element in made.every {
            part = part.element(element);
        }
        for socket in made.sockets {
            part = part.socket(socket);
        }
        let [a, u, d] = size;
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                self.tags,
                [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]],
                &made.holds,
                request,
            ),
        })
    }

    fn hook(&self, request: &ThingRequest) -> Option<[f64; 3]> {
        self.hook.map(|hook| hook(&self.lenient(request), request))
    }
}

/// Whether the request asked for set dressing.
pub(crate) fn merged(params: &Params) -> bool {
    params.choice(DETAIL.name) == "merged"
}

/// A state the request asks for, or its default.
pub(crate) fn state<'a>(request: &'a ThingRequest, specs: &'a [StateSpec], name: &str) -> &'a str {
    request.state_of(specs, name)
}

/// `geometry` moved by `pose` after its own placement.
pub(crate) fn moved(geometry: Geometry, pose: Pose) -> Geometry {
    let own = geometry.pose;
    geometry.placed(pose.compose(own))
}

/// An element mapped round the Y axis, for a turned thing standing up.
pub(crate) fn turned_el(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).uv(UvMode::Cylindrical { axis: Axis::Y })
}

/// An element mapped round `axis`.
pub(crate) fn round_el(id: &str, geometry: Geometry, slot: &str, axis: Axis) -> Element {
    Element::new(id, geometry, slot).uv(UvMode::Cylindrical { axis })
}

/// An element mapped by the part's axes.
pub(crate) fn box_el(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).uv(UvMode::Box)
}

/// An element whose wood grain runs up it: box mapped and turned a quarter.
pub(crate) fn upright_el(id: &str, geometry: Geometry, slot: &str) -> Element {
    box_el(id, geometry, slot).uv_transform(UvTransform::IDENTITY.rotated(90.0))
}

/// An element mapped by its sweep's or loft's own UVs.
pub(crate) fn along_el(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).uv(UvMode::Intrinsic)
}

/// A closed outline with repeated points, and points on the line through their neighbours,
/// left out, as a revolve or an extrusion wants it.
pub(crate) fn clean(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-7;
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for point in points {
        if out.last().is_none_or(|last| !near(*last, point)) {
            out.push(point);
        }
    }
    while out.len() > 1 && near(out[0], out[out.len() - 1]) {
        out.pop();
    }
    loop {
        let n = out.len();
        if n <= 3 {
            return out;
        }
        let flat = (0..n).find(|&k| {
            let [a, b, c] = [out[(k + n - 1) % n], out[k], out[(k + 1) % n]];
            let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
            let cross = u[0] * v[1] - u[1] * v[0];
            let scale = u[0].hypot(u[1]) * v[0].hypot(v[1]);
            cross.abs() <= 1e-9 * scale.max(1e-12) && u[0] * v[0] + u[1] * v[1] > 0.0
        });
        match flat {
            Some(k) => {
                out.remove(k);
            }
            None => return out,
        }
    }
}

/// A meridian `[r, y]` turned about Y in `segments`, cleaned first.
pub(crate) fn turn(profile: Vec<[f64; 2]>, segments: u32) -> Geometry {
    Geometry::revolve(clean(profile), segments)
}

/// A cylinder from `y0` to `y1` of `radius` about Y, in `segments`.
pub(crate) fn drum(radius: f64, y0: f64, y1: f64, segments: u32) -> Geometry {
    turn(
        vec![[0.0, y0], [radius, y0], [radius, y1], [0.0, y1]],
        segments,
    )
}

/// A prism of `sides` about Y from `y0` to `y1`, of `radius` at its corners, its first
/// corner on +X: the cheapest round stand-in, since a revolve keeps twelve segments at every
/// level.
pub(crate) fn prism(radius: f64, y0: f64, y1: f64, sides: u32) -> Geometry {
    let points: Vec<[f64; 2]> = (0..sides)
        .map(|k| {
            let a = TAU * f64::from(k) / f64::from(sides);
            [radius * a.cos(), radius * a.sin()]
        })
        .collect();
    Geometry::extrude(points, y1 - y0).placed(Pose::at([0.0, y0, 0.0]))
}

/// A closed ring of `count` points round a circle of `radius` at height `y` about Y.
pub(crate) fn circle_path(radius: f64, y: f64, count: u32) -> Vec<[f64; 3]> {
    (0..count)
        .map(|k| {
            let a = TAU * f64::from(k) / f64::from(count);
            [radius * a.cos(), y, -radius * a.sin()]
        })
        .collect()
}

/// A section of `count` points round a circle of `radius`.
pub(crate) fn section(radius: f64, count: u32) -> Vec<[f64; 2]> {
    (0..count)
        .map(|k| {
            let a = TAU * f64::from(k) / f64::from(count);
            [radius * a.cos(), radius * a.sin()]
        })
        .collect()
}

/// A ring of round section `minor` about Y, `major` from the axis at height `y`.
pub(crate) fn torus(major: f64, minor: f64, y: f64, around: u32, sides: u32) -> Geometry {
    Geometry::sweep_closed(section(minor, sides), circle_path(major, y, around))
}

/// The radius of the polyline `points` (`[r, y]`) where it crosses height `y`, if it does.
fn radius_at(points: &[[f64; 2]], y: f64) -> Option<f64> {
    points.windows(2).find_map(|pair| {
        let ([r0, y0], [r1, y1]) = (pair[0], pair[1]);
        if (y - y0) * (y - y1) > 0.0 || (y1 - y0).abs() < 1e-12 {
            return None;
        }
        Some(r0 + (r1 - r0) * (y - y0) / (y1 - y0))
    })
}

/// The axis-aligned bounds of a draped cloth as the kernel will draw it.
pub(crate) fn drape_bounds(draped: &Draped) -> [DVec3; 2] {
    let mesh = ashlar::grid::tessellate(
        &draped.points,
        draped.columns,
        &draped.uvs,
        &GridBack::Thickness(draped.thickness),
        45.0,
    );
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = -lo;
    match mesh {
        Ok(mesh) => {
            for p in &mesh.positions {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
        }
        Err(_) => {
            for p in &draped.points {
                lo = lo.min(DVec3::from_array(*p));
                hi = hi.max(DVec3::from_array(*p));
            }
        }
    }
    [lo, hi]
}

/// The vertices a revolve of `profile` in `segments` has, moved by `pose`: what its drawn
/// bounds are made of, for a thing whose footprint is the bounds of what it draws.
pub(crate) fn turn_points(profile: &[[f64; 2]], segments: u32, pose: Pose) -> Vec<DVec3> {
    let mut out = Vec::new();
    for k in 0..segments {
        let a = TAU * f64::from(k) / f64::from(segments);
        for [r, y] in profile {
            out.push(pose.transform_point(DVec3::new(r * a.cos(), *y, -r * a.sin())));
        }
    }
    out
}

/// The box round `points`.
pub(crate) fn bounds_of(points: impl IntoIterator<Item = DVec3>) -> [DVec3; 2] {
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = -lo;
    for p in points {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    [lo, hi]
}

/// How far `+z` of a turn in `segments` reaches, as a share of its radius: one for a count
/// divisible by four.
pub(crate) fn reach_of(segments: u32) -> f64 {
    (0..segments)
        .map(|k| (TAU * f64::from(k) / f64::from(segments)).sin())
        .fold(0.0, f64::max)
}

/// A drape with every second row and column, its borders kept: set dressing's cloth, on the
/// same surface as the full one and inside its bounds. A coarser grid can fold through its
/// own back where the full one did not; then the full drape is answered.
pub(crate) fn thinned(draped: &Draped) -> Geometry {
    let keep = |count: usize| -> Vec<usize> {
        let mut kept: Vec<usize> = (0..count).step_by(2).collect();
        if kept.last() != Some(&(count - 1)) {
            kept.push(count - 1);
        }
        kept
    };
    let (columns, rows) = (keep(draped.columns), keep(draped.rows));
    let mut points = Vec::new();
    let mut uvs = Vec::new();
    for r in &rows {
        for c in &columns {
            points.push(draped.points[r * draped.columns + c]);
            uvs.push(draped.uvs[r * draped.columns + c]);
        }
    }
    let back = GridBack::Thickness(draped.thickness);
    let crosses = ashlar::grid::tessellate(&points, columns.len(), &uvs, &back, 45.0)
        .map_or(true, |mesh| {
            ashlar::grid::crossing_triangles(&mesh.positions, &mesh.indices).is_some()
        });
    if crosses {
        return draped.geometry();
    }
    let width = u32::try_from(columns.len()).unwrap_or(2);
    Geometry::grid(points, width, back).with_grid_uvs(uvs)
}

/// A seeded draw in `[lo, hi]` from the request's stream `what`.
pub(crate) fn draw(request: &ThingRequest, what: &str, lo: f64, hi: f64) -> f64 {
    request.stream(what).range(lo, hi)
}

/// A rounded board from `min` to `max`, its arrises eased by `radius`.
pub(crate) fn board(min: [f64; 3], max: [f64; 3], radius: f64, segments: u32) -> Geometry {
    rounded(min, max, radius, segments)
}

// ---------------------------------------------------------------------------------------
// village:crock
// ---------------------------------------------------------------------------------------

const CROCK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "form",
        range: ParamRange::Choice(&["crock", "jar"]),
        doc: "a crock 0.16 to 0.40 m tall, or a jar 0.10 to 0.20 m",
    },
    ParamSpec {
        name: "size",
        range: ParamRange::Float([0.0, 1.0]),
        doc: "short to tall within the form's heights",
    },
    ParamSpec {
        name: "girth",
        range: ParamRange::Float([0.0, 1.0]),
        doc: "the belly from 0.55 to 1.0 of the height, within the form's diameters",
    },
    ParamSpec {
        name: "glaze",
        range: ParamRange::Choice(&["upper", "full", "none"]),
        doc: "glazed over a drawn line, all over but the foot, or bare stoneware",
    },
    DETAIL,
];

const CROCK_STATES: &[StateSpec] = &[
    StateSpec {
        name: "lid",
        values: &["on", "off"],
        default: "on",
    },
    StateSpec {
        name: "cover",
        values: &["none", "cloth"],
        default: "none",
    },
    StateSpec {
        name: "rest",
        values: &["upright", "flat"],
        default: "upright",
    },
];

/// How thick a crock's glaze stands over its body.
const GLAZE: f64 = 0.0008;
/// A lid's height over the rim, its knob included.
const CROCK_LID: f64 = 0.025;

/// A crock's resolved shape.
struct CrockShape {
    h: f64,
    /// The belly's radius under the glaze.
    rb: f64,
    flat: bool,
    lidded: bool,
    covered: bool,
    /// Where the cover's drape reaches, crock frame (axis at the origin).
    cover: Option<[DVec3; 2]>,
}

impl CrockShape {
    fn of(params: &Params, request: &ThingRequest) -> Self {
        let jar = params.choice("form") == "jar";
        let (s, g) = (params.float("size"), params.float("girth"));
        let (h, d) = if jar {
            let h = 0.10 + 0.10 * s;
            (h, (h * (0.55 + 0.45 * g)).clamp(0.08, 0.14))
        } else {
            let h = 0.16 + 0.24 * s;
            (h, (h * (0.55 + 0.45 * g)).clamp(0.14, 0.30))
        };
        let rb = d * 0.5 - GLAZE;
        let flat = state(request, CROCK_STATES, "rest") == "flat";
        let covered = jar && !flat && state(request, CROCK_STATES, "cover") == "cloth";
        let lidded = !flat && !covered && state(request, CROCK_STATES, "lid") == "on";
        let cover = if covered {
            crock_cover(h, rb, request.seed)
                .ok()
                .map(|(_, bounds)| bounds)
        } else {
            None
        };
        Self {
            h,
            rb,
            flat,
            lidded,
            covered,
            cover,
        }
    }

    /// The belly's radius over the glaze.
    fn r(&self) -> f64 {
        self.rb + GLAZE
    }

    /// The top of the crock, lid or cover included.
    fn top(&self) -> f64 {
        let lid = if self.lidded { CROCK_LID } else { 0.0 };
        let cover = self.cover.map_or(0.0, |[_, hi]| hi.y);
        (self.h + lid).max(cover)
    }

    /// `[half across, nearest z, farthest z, middle across]` in the crock's frame: a cloth
    /// does not fall the same both ways, so the crock is moved to centre what it draws.
    fn plan(&self) -> [f64; 4] {
        let r = self.r();
        match self.cover {
            Some([lo, hi]) => {
                let (x0, x1) = ((-r).min(lo.x), r.max(hi.x));
                [
                    (x1 - x0) * 0.5,
                    (-r).min(lo.z),
                    r.max(hi.z),
                    (x0 + x1) * 0.5,
                ]
            }
            None => [r, -r, r, 0.0],
        }
    }

    fn footprint(&self) -> [f64; 3] {
        let [half, z0, z1, _] = self.plan();
        if self.flat {
            [self.top(), self.r() * 2.0, z1 - z0]
        } else {
            [half * 2.0, self.top(), z1 - z0]
        }
    }

    /// Where the crock's own frame (axis at the origin, foot on y = 0) goes in the part.
    fn pose(&self) -> Pose {
        let [_, z0, _, mid] = self.plan();
        if self.flat {
            Pose::at([-self.top() * 0.5, self.r(), -z0]).rotated(DQuat::from_rotation_z(-FRAC_PI_2))
        } else {
            Pose::at([-mid, 0.0, -z0])
        }
    }
}

fn crock_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    CrockShape::of(params, request).footprint()
}

/// The outside of a crock from the foot's recess to the top of its rolled rim, `[r, y]`.
fn crock_outer(rb: f64, h: f64, light: bool) -> Vec<[f64; 2]> {
    let neck = rb * 0.76;
    if light {
        vec![
            [0.0, 0.0],
            [rb * 0.82, 0.0],
            [rb * 0.86, 0.012],
            [rb, h * 0.45],
            [rb * 0.84, h * 0.80],
            [neck, h * 0.86],
            [neck, h - 0.012],
            [neck + 0.006, h - 0.006],
            [neck + 0.002, h],
        ]
    } else {
        vec![
            [0.0, 0.004],
            [rb * 0.66, 0.004],
            [rb * 0.70, 0.0],
            [rb * 0.80, 0.0],
            [rb * 0.84, 0.012],
            [rb * 0.97, h * 0.24],
            [rb, h * 0.45],
            [rb * 0.93, h * 0.68],
            [rb * 0.80, h * 0.81],
            [neck, h * 0.86],
            [neck, h - 0.014],
            [neck + 0.007, h - 0.008],
            [neck + 0.003, h],
        ]
    }
}

/// The inside of a crock from the rim down to its floor on the axis. Set dressing keeps
/// only the mouth: nobody looks into a crock on a shelf past its neck.
fn crock_inner(rb: f64, h: f64, light: bool) -> Vec<[f64; 2]> {
    let neck = rb * 0.76;
    if light {
        vec![
            [neck - 0.004, h - 0.002],
            [neck - 0.007, h - 0.012],
            [neck - 0.007, h * 0.80],
            [0.0, h * 0.80],
        ]
    } else {
        vec![
            [neck - 0.004, h - 0.002],
            [neck - 0.007, h - 0.012],
            [neck - 0.007, h * 0.86],
            [rb - 0.007, h * 0.45],
            [rb * 0.84 - 0.007, 0.06],
            [0.0, 0.04],
        ]
    }
}

/// The crock split at its glaze line: the bare body below and the glazed solid above, the
/// two meeting face to face on one ring at `line`. The glaze stands [`GLAZE`] proud of the
/// body and hangs a 3 mm drip lip over the line where the wall leans in above it.
fn glazed(outer: &[[f64; 2]], inner: &[[f64; 2]], line: f64) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
    let ro = radius_at(outer, line).unwrap_or(0.0);
    let ri = radius_at(inner, line).unwrap_or(0.0);
    let mut lower: Vec<[f64; 2]> = outer.iter().copied().filter(|p| p[1] < line).collect();
    lower.push([ro, line]);
    lower.push([ri, line]);
    lower.extend(inner.iter().copied().filter(|p| p[1] < line));
    let mut upper = vec![[ri, line], [ro, line]];
    let below = radius_at(outer, line - 0.003).unwrap_or(ro);
    if below >= ro {
        upper.push([below + 0.0002, line - 0.003]);
        upper.push([below + GLAZE + 0.0002, line - 0.0026]);
    }
    upper.extend(
        outer
            .iter()
            .filter(|p| p[1] > line)
            .map(|p| [p[0] + GLAZE, p[1]]),
    );
    upper.extend(inner.iter().copied().filter(|p| p[1] > line));
    if ri == 0.0 {
        // A solid crock below its mouth: the top closes on the axis.
        upper.push([0.0, inner.last().map_or(line, |p| p[1])]);
    }
    (lower, upper)
}

/// The cloth tied over a jar's mouth, crock frame, and the bounds it is drawn to.
fn crock_cover(h: f64, rb: f64, seed: u64) -> Result<(Draped, [DVec3; 2]), ValidationError> {
    let side = SplitMix64::new(seed ^ fnv1a("crock-cover")).range(0.18, 0.24);
    let key = format!("village:crock cover|{h:.6}|{rb:.6}|{side:.6}");
    shapes::memo(&key, || {
        let mouth = rb * 0.76 + 0.008;
        let spec = HangSpec {
            size: [side, side],
            spacing: 0.03,
            thickness: 0.0015,
            weight: Weight::Linen,
            hold: Hold::Hook {
                at: [0.0, h + 0.003, 0.0],
                from: [side * 0.5, side * 0.5],
                shoulders: None,
            },
            behind: None,
            colliders: vec![
                Collider::RoundBox {
                    pose: Pose::at([0.0, h - 0.03, 0.0]),
                    half: [mouth, 0.03, mouth],
                    rounding: 0.008,
                },
                Collider::Field(Sdf::ellipsoid(
                    [0.0, h * 0.45, 0.0],
                    [rb * 1.03, h * 0.56, rb * 1.03],
                )),
            ],
            rumple: None,
            seed: 0,
        };
        hang(&spec).map(|draped| {
            let bounds = drape_bounds(&draped);
            (draped, bounds)
        })
    })
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn crock(
    params: &Params,
    request: &ThingRequest,
    _size: [f64; 3],
) -> Result<Made, ValidationError> {
    let shape = CrockShape::of(params, request);
    let light = merged(params);
    let (h, rb) = (shape.h, shape.rb);
    // Sixteen round a crock or a jar, twelve round a jar under its cloth: the class allows
    // a small thing 900 triangles at arm's length.
    let n = if light || shape.covered { 12 } else { 16 };
    let pose = shape.pose();
    let axis = if shape.flat { Axis::X } else { Axis::Y };
    let at = |g: Geometry| moved(g, pose);
    let outer = crock_outer(rb, h, light);
    let inner = crock_inner(rb, h, light);
    let mut made = Made::default();
    match params.choice("glaze") {
        "none" => {
            let mut whole = outer.clone();
            whole.extend(inner.iter().copied());
            made.fine
                .push(round_el("body", at(turn(whole, n)), "stoneware", axis));
        }
        glaze => {
            let line = if glaze == "full" {
                0.014
            } else {
                h * draw(request, "glaze-line", 0.55, 0.70)
            };
            let (lower, upper) = glazed(&outer, &inner, line);
            made.fine
                .push(round_el("body", at(turn(lower, n)), "stoneware", axis));
            made.fine
                .push(round_el("glaze", at(turn(upper, n)), "ceramic", axis));
        }
    }
    if shape.lidded {
        let rl = rb * 0.76 + 0.008 + GLAZE;
        let lid = vec![
            [0.0, h],
            [rl, h],
            [rl - 0.001, h + 0.007],
            [rl * 0.45, h + 0.011],
            [0.010, h + 0.013],
            [0.0135, h + 0.021],
            [0.0, h + CROCK_LID],
        ];
        made.fine.push(round_el(
            "lid",
            at(turn(lid, if light { 8 } else { 12 })),
            "ceramic",
            axis,
        ));
    }
    if shape.covered {
        let (draped, _) = crock_cover(h, rb, request.seed)?;
        made.fine
            .push(Element::new("cover", at(draped.geometry()), "linen").uv(UvMode::Planar));
        // The twine that ties it, round the neck under the rim.
        let tie = torus(rb * 0.76 + 0.0105, 0.0012, h - 0.016, 12, 4);
        made.fine.push(along_el("tie", at(tie), "twine"));
    }
    // Level 1: one solid turn in twelve. Level 2: a hexagonal prism.
    let top = if shape.lidded { h + CROCK_LID * 0.6 } else { h };
    let light_profile = vec![
        [0.0, 0.0],
        [rb * 0.84, 0.0],
        [rb, h * 0.45],
        [rb * 0.80, h * 0.84],
        [rb * 0.80, top],
        [0.0, top],
    ];
    made.light.push(round_el(
        "body-light",
        at(turn(light_profile, 12)),
        "stoneware",
        axis,
    ));
    made.coarse
        .push(box_el("stand-in", at(prism(rb, 0.0, top, 6)), "stoneware"));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:bottle
// ---------------------------------------------------------------------------------------

const BOTTLE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.24, 0.32]),
        doc: "foot to the top of the cork, metres",
    },
    ParamSpec {
        name: "diameter",
        range: ParamRange::Float([0.07, 0.09]),
        doc: "across the body, metres",
    },
    ParamSpec {
        name: "shoulder",
        range: ParamRange::Choice(&["round", "square"]),
        doc: "a wine bottle's rounded shoulder or a square-shouldered spirit bottle",
    },
    DETAIL,
];

fn bottle_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    let (h, d) = (params.float("height"), params.float("diameter"));
    if state(request, REST_STATES, "rest") == "flat" {
        [h, d, d]
    } else {
        [d, h, d]
    }
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn bottle(
    params: &Params,
    request: &ThingRequest,
    _size: [f64; 3],
) -> Result<Made, ValidationError> {
    let (height, d) = (params.float("height"), params.float("diameter"));
    let r = d * 0.5;
    let light = merged(params);
    let flat = state(request, REST_STATES, "rest") == "flat";
    // The glass stops under the cork, which stands 2 cm proud.
    let h = height - 0.02;
    let neck = 0.014;
    let mut profile = vec![
        [0.0, 0.012],
        [r * 0.55, 0.005],
        [r * 0.86, 0.0],
        [r - 0.003, 0.0],
        [r, 0.004],
        [r, h * 0.55],
    ];
    if params.choice("shoulder") == "square" {
        profile.extend([
            [r * 0.97, h * 0.60],
            [r * 0.70, h * 0.635],
            [neck * 1.25, h * 0.66],
        ]);
    } else {
        profile.extend([
            [r * 0.94, h * 0.62],
            [r * 0.70, h * 0.68],
            [neck * 1.15, h * 0.75],
        ]);
    }
    profile.extend([
        [neck, h * 0.80],
        [neck, h - 0.014],
        [neck + 0.0025, h - 0.012],
        [neck + 0.003, h - 0.008],
        [neck + 0.0022, h - 0.004],
        [neck - 0.001, h],
        [0.0, h],
    ]);
    if light {
        // Set dressing keeps the bottle's outline and leaves the lip's turns.
        profile = vec![
            [0.0, 0.0],
            [r, 0.0],
            [r, h * 0.55],
            [r * 0.8, h * 0.65],
            [neck, h * 0.8],
            [neck, h - 0.012],
            [neck + 0.003, h - 0.008],
            [neck - 0.001, h],
            [0.0, h],
        ];
    }
    let n = if light { 12 } else { 20 };
    let cork = vec![
        [0.0, h - 0.012],
        [0.0105, h - 0.012],
        [0.0105, h + 0.018],
        [0.0095, h + 0.02],
        [0.0, h + 0.02],
    ];
    let (pose, axis) = if flat {
        (
            Pose::at([-height * 0.5, r, r]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)),
            Axis::X,
        )
    } else {
        (Pose::at([0.0, 0.0, r]), Axis::Y)
    };
    let at = |g: Geometry| moved(g, pose);
    let mut made = Made::default();
    made.fine.push(round_el(
        "glass",
        at(turn(profile, n)),
        "bottle_glass",
        axis,
    ));
    made.fine.push(round_el(
        "cork",
        at(turn(cork, if light { 8 } else { 16 })),
        "end_grain",
        axis,
    ));
    made.light.push(round_el(
        "glass-light",
        at(turn(
            vec![
                [0.0, 0.0],
                [r, 0.0],
                [r, h * 0.58],
                [neck, h * 0.78],
                [neck, height],
                [0.0, height],
            ],
            12,
        )),
        "bottle_glass",
        axis,
    ));
    made.coarse.push(box_el(
        "stand-in",
        at(prism(r, 0.0, h * 0.65, 6)),
        "bottle_glass",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:basket
// ---------------------------------------------------------------------------------------

const BASKET_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "shape",
        range: ParamRange::Choice(&["round", "oval", "trug"]),
        doc: "round, an oval 0.7 as deep as wide, or a long shallow trug",
    },
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.30, 0.55]),
        doc: "across the rim, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.15, 0.32]),
        doc: "floor to rim, metres; a trug is 0.6 of it",
    },
    DETAIL,
];

const BASKET_STATES: &[StateSpec] = &[StateSpec {
    name: "handle",
    values: &["bow", "side", "none"],
    default: "bow",
}];

/// The rim's cord, round.
const RIM: f64 = 0.007;

/// A basket's resolved shape: rim width and depth, height, the bow's rise.
struct BasketShape {
    w: f64,
    d: f64,
    h: f64,
    handle: String,
    /// The bow's rise over the rim.
    rise: f64,
}

impl BasketShape {
    fn of(params: &Params, request: &ThingRequest) -> Self {
        let w = params.float("width");
        let (d, h) = match params.choice("shape") {
            "round" => (w, params.float("height")),
            "oval" => (w * 0.7, params.float("height")),
            _ => (w * 0.55, params.float("height") * 0.6),
        };
        Self {
            w,
            d,
            h,
            handle: state(request, BASKET_STATES, "handle").to_owned(),
            rise: (w * 0.3 + 0.04).min((w * 0.5 - RIM) * 0.95),
        }
    }

    fn top(&self) -> f64 {
        match self.handle.as_str() {
            "bow" => self.h + self.rise + 0.0045,
            "side" => self.h + 0.035 + 0.004,
            _ => self.h,
        }
    }
}

fn basket_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    let shape = BasketShape::of(params, request);
    [shape.w, shape.top(), shape.d]
}

#[allow(
    clippy::unnecessary_wraps,
    clippy::too_many_lines,
    reason = "every build answers a result; a wall, a rim, a foot and two kinds of handle"
)]
fn basket(
    params: &Params,
    request: &ThingRequest,
    _size: [f64; 3],
) -> Result<Made, ValidationError> {
    let shape = BasketShape::of(params, request);
    let light = merged(params);
    let (w, d, h) = (shape.w, shape.d, shape.h);
    let at = |g: Geometry| moved(g, Pose::at([0.0, 0.0, d * 0.5]));
    // The rim cord's centre line, over the wall's top.
    let (cx, cz) = (w * 0.5 - RIM, d * 0.5 - RIM);
    let flare = draw(request, "flare", 8.0, 15.0).to_radians().tan() * h;
    let (bx, bz) = ((cx - flare).max(cx * 0.55), (cz - flare).max(cz * 0.55));
    let seg = if light { 12 } else { 16 };
    let ring = |rx: f64, rz: f64, y: f64, grow: f64| {
        LoftStation::at_y(y, Profile2D::ellipse([rx + grow, rz + grow], seg))
    };
    // The wall: out from the base, a little fuller at a third of its height, to the rim.
    let wall_top = h - RIM;
    let mx = bx + (cx - bx) * 0.45;
    let mz = bz + (cz - bz) * 0.45;
    let outer = if light {
        Geometry::loft([ring(bx, bz, 0.0, 0.004), ring(cx, cz, wall_top, 0.004)])
    } else {
        Geometry::loft([
            ring(bx, bz, 0.0, 0.004),
            ring(mx, mz, h * 0.35, 0.007),
            ring(cx, cz, wall_top, 0.004),
        ])
    };
    let inner = Geometry::loft([
        ring(bx, bz, 0.012, -0.004),
        ring(cx, cz, wall_top + 0.01, -0.004),
    ]);
    let wall = outer.subtract(inner);
    let rim_path = |rx: f64, rz: f64, y: f64, count: u32| -> Vec<[f64; 3]> {
        (0..count)
            .map(|k| {
                let a = TAU * f64::from(k) / f64::from(count);
                [rx * a.cos(), y, -rz * a.sin()]
            })
            .collect()
    };
    let mut made = Made::default();
    made.fine.push(turned_el("wall", at(wall), "wicker"));
    let rim = Geometry::sweep_closed(
        section(RIM, if light { 4 } else { 6 }),
        rim_path(cx, cz, h - RIM, if light { 12 } else { 20 }),
    );
    made.fine.push(along_el("rim", at(rim), "wicker"));
    if !light {
        let foot = Geometry::sweep_closed(section(0.005, 4), rim_path(bx, bz, 0.005, 16));
        made.fine.push(along_el("foot", at(foot), "wicker"));
    }
    let mut handles = Vec::new();
    let mut wraps = Vec::new();
    match shape.handle.as_str() {
        "bow" => {
            // A round bow, no more than a half circle, so it stays over the rim.
            let y0 = h - 0.012;
            let peak = h + shape.rise;
            let (start, end) = ([-cx, y0, 0.0], [cx, y0, 0.0]);
            let steps = if light { 8 } else { 12 };
            handles.push(Geometry::sweep_curve(
                Profile2D::circle(0.0045, if light { 4 } else { 6 }),
                Spine3D::arc_3pt(start, [0.0, peak, 0.0], end, steps),
            ));
            if !light {
                // Twine wrapped round each foot of the bow, along the bow where it leaves
                // the rim: the circle's centre is under the peak.
                let yc = (cx * cx + y0 * y0 - peak * peak) / (2.0 * (y0 - peak));
                for side in [-1.0, 1.0] {
                    let along = [-side * (y0 - yc), cx];
                    let reach = 0.035 / along[0].hypot(along[1]);
                    let from = [side * cx, y0];
                    let a = [
                        from[0] + along[0] * reach * 0.3,
                        from[1] + along[1] * reach * 0.3,
                        0.0,
                    ];
                    let b = [from[0] + along[0] * reach, from[1] + along[1] * reach, 0.0];
                    wraps.push(Geometry::sweep(section(0.0062, 6), [a, b]));
                }
            }
        }
        "side" => {
            for side in [-1.0, 1.0] {
                let x = side * (cx - 0.002);
                handles.push(Geometry::sweep_curve(
                    Profile2D::circle(0.004, if light { 4 } else { 6 }),
                    Spine3D::arc_3pt(
                        [x, h - 0.02, -0.045],
                        [x, h + 0.035, 0.0],
                        [x, h - 0.02, 0.045],
                        if light { 6 } else { 10 },
                    ),
                ));
            }
        }
        _ => {}
    }
    if let Some(bow) = super::union(handles) {
        made.fine.push(along_el("handle", at(bow), "wicker"));
    }
    if let Some(twine) = super::union(wraps) {
        made.fine.push(along_el("wraps", at(twine), "twine"));
    }
    // Level 1: the wall as one solid flared tub, and the bow.
    made.light.push(turned_el(
        "wall-light",
        at(Geometry::loft([
            LoftStation::at_y(0.0, Profile2D::ellipse([bx, bz], 12)),
            LoftStation::at_y(h, Profile2D::ellipse([cx + RIM, cz + RIM], 12)),
        ])
        .subtract(Geometry::loft([
            LoftStation::at_y(h * 0.5, Profile2D::ellipse([cx * 0.8, cz * 0.8], 12)),
            LoftStation::at_y(h + 0.01, Profile2D::ellipse([cx - 0.004, cz - 0.004], 12)),
        ]))),
        "wicker",
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube([-cx, 0.0, d * 0.5 - cz], [cx, h, d * 0.5 + cz]),
        "wicker",
    ));
    let (iw, id) = ((cx - 0.004) * 2.0, (cz - 0.004) * 2.0);
    made.sockets.push(Socket::surface(
        "inside",
        Pose::at([0.0, 0.02, d * 0.5]),
        SocketSurface::new([iw * 0.7, id * 0.7])
            .clear(h - 0.03)
            .holding(["any"]),
    ));
    made.holds.push("inside");
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:sack
// ---------------------------------------------------------------------------------------

const SACK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.40, 0.55]),
        doc: "across, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.28, 0.36]),
        doc: "front to back, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.55, 0.85]),
        doc: "floor to the top of the tuft, full, metres",
    },
    DETAIL,
];

const SACK_STATES: &[StateSpec] = &[
    StateSpec {
        name: "fill",
        values: &["full", "half", "slumped"],
        default: "full",
    },
    StateSpec {
        name: "rest",
        values: &["upright", "flat"],
        default: "upright",
    },
];

/// A sack's resolved shape, standing.
struct SackShape {
    w: f64,
    d: f64,
    /// The top of the tuft.
    h: f64,
    fill: String,
    flat: bool,
}

impl SackShape {
    fn of(params: &Params, request: &ThingRequest) -> Self {
        let fill = state(request, SACK_STATES, "fill").to_owned();
        let full = params.float("height");
        let h = match fill.as_str() {
            "half" => full * 0.78,
            "slumped" => full * 0.66,
            _ => full,
        };
        Self {
            w: params.float("width"),
            d: params.float("depth"),
            h,
            fill,
            flat: state(request, SACK_STATES, "rest") == "flat",
        }
    }

    /// Plan half-width and depth of the belly, which the footprint holds: a sack bulges past
    /// its nominal size where it is fullest.
    fn belly(&self) -> (f64, f64) {
        match self.fill.as_str() {
            "half" => (self.w * 0.53, self.d * 0.95),
            "slumped" => (self.w * 0.55, self.d * 0.9),
            _ => (self.w * 0.5, self.d),
        }
    }

    /// Where the cloth is gathered and tied.
    fn tie(&self) -> f64 {
        match self.fill.as_str() {
            "half" => self.h - 0.08,
            "slumped" => self.h - 0.07,
            _ => self.h - 0.09,
        }
    }

    /// The neck's stations over the tie, standing: each frame and its radius. A slumped
    /// sack's tuft leans forward.
    fn neck(&self) -> Vec<(Pose, f64)> {
        let (_, d) = self.belly();
        let tie = self.tie();
        let lean = if self.fill == "slumped" { 0.45 } else { 0.0 };
        let tuft_at = |rise: f64| -> DVec3 {
            let a = lean * (rise.max(0.0) / 0.14).min(1.0);
            DVec3::new(
                0.0,
                tie + rise * a.cos() * 0.9 + rise * 0.1,
                d * 0.5 + rise * a.sin(),
            )
        };
        let top = self.h - tie;
        [
            (-0.03, 0.045),
            (0.0, 0.032),
            (top * 0.3, 0.05),
            (top * 0.7, 0.082),
            (top - 0.001, 0.07),
        ]
        .into_iter()
        .map(|(rise, r)| {
            let (at, ahead) = (tuft_at(rise), tuft_at(rise + 0.01));
            let station = LoftStation::frame(
                at.to_array(),
                (ahead - at).to_array(),
                [0.0, 0.0, -1.0],
                Profile2D::circle(r, 4),
            );
            (station.pose, r)
        })
        .collect()
    }

    /// How high and how far forward the neck's rims reach.
    fn neck_reach(&self) -> (f64, f64) {
        let points = self.neck().into_iter().flat_map(|(pose, r)| {
            (0..16).map(move |k| {
                let a = TAU * f64::from(k) / 16.0;
                pose.transform_point(DVec3::new(r * a.cos(), r * a.sin(), 0.0))
            })
        });
        let [_, hi] = bounds_of(points);
        (hi.y, hi.z)
    }

    fn footprint(&self) -> [f64; 3] {
        let (half, deep) = self.belly();
        let (top, front) = self.neck_reach();
        let (up, deep) = (top.max(self.h), deep.max(front));
        if self.flat {
            [up, deep, half * 2.0]
        } else {
            [half * 2.0, up, deep]
        }
    }
}

fn sack_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    SackShape::of(params, request).footprint()
}

/// A superellipse section, `[half across, half deep]`, `count` points, of exponent `round`
/// (2 an ellipse, more a box with round corners), jittered in radius by `noise`.
pub(crate) fn oblong(half: [f64; 2], round: f64, count: u32, noise: &[f64]) -> Profile2D {
    let p = 2.0 / round.max(1.0);
    Profile2D::polygon((0..count).map(|k| {
        let a = TAU * f64::from(k) / f64::from(count);
        let (c, s) = (a.cos(), a.sin());
        let x = c.abs().powf(p).copysign(c);
        let z = s.abs().powf(p).copysign(s);
        let jitter = 1.0 + noise.get(k as usize).copied().unwrap_or(0.0);
        [half[0] * x * jitter, half[1] * z * jitter]
    }))
}

#[allow(
    clippy::unnecessary_wraps,
    clippy::too_many_lines,
    reason = "every build answers a result; a body, a neck, a tie and seams"
)]
fn sack(params: &Params, request: &ThingRequest, size: [f64; 3]) -> Result<Made, ValidationError> {
    let shape = SackShape::of(params, request);
    let light = merged(params);
    let (half, deep) = shape.belly();
    let (h, d) = (shape.h, deep);
    let count: u32 = if light { 16 } else { 28 };
    let mut rng = request.stream("sack-folds");
    // Shallow vertical creases: each station shares the sack's own pattern of bulges, a
    // little stronger toward the belly, so the folds run down it.
    // On the four axes the cloth is at its fullest, so the sack reaches its footprint.
    let raw: Vec<f64> = (0..count).map(|_| rng.range(-1.0, 1.0)).collect();
    // Broad soft folds: each point the mean of its neighbours' draws.
    let n = raw.len();
    let creases: Vec<f64> = (0..n)
        .map(|k| {
            let crease = (raw[(k + n - 1) % n] + raw[k] + raw[(k + 1) % n]) / 3.0;
            if k % (n / 4) == 0 { 1.0 } else { crease }
        })
        .collect();
    let noise = |amp: f64| -> Vec<f64> { creases.iter().map(|c| c * amp).collect() };
    let fill = shape.fill.as_str();
    // Neck: where the cloth is gathered and tied.
    let tie = shape.tie();
    // Where the grain stops and the cloth turns in toward the neck.
    let shoulder = match fill {
        "full" => tie * 0.74,
        "half" => tie * 0.62,
        _ => tie * 0.58,
    };
    let (sx, sz) = match fill {
        // The empty cloth above the grain falls flat: wide and thin.
        "half" => (half * 0.94, d * 0.3),
        "slumped" => (half * 0.92, d * 0.28),
        _ => (half * 0.86, d * 0.42),
    };
    let station = |y: f64, hx: f64, hz: f64, round: f64, amp: f64| {
        LoftStation::at_y(
            y,
            oblong([hx, hz], round, count, &noise(amp)).translated([0.0, -d * 0.5]),
        )
    };
    let amp = if light { 0.0 } else { 0.04 };
    // The belly's shape keeps inside the footprint: the noise only ever pulls in.
    let pull = 1.0 - amp;
    // Spread at the foot where the grain settles, full through the belly, rounding over the
    // shoulder and drawn in to the tie.
    let mut stations = vec![
        station(0.0, half * 0.88 * pull, d * 0.42 * pull, 2.4, amp * 0.5),
        station(0.03, half * 0.98 * pull, d * 0.49 * pull, 2.4, amp),
        station(shoulder * 0.3, half * pull, d * 0.5 * pull, 2.2, amp),
    ];
    if !light {
        stations.push(station(
            shoulder * 0.7,
            half * 0.98 * pull,
            d * 0.48 * pull,
            2.1,
            amp,
        ));
    }
    stations.push(station(shoulder, sx * pull, sz * pull, 2.0, amp * 0.8));
    if !light {
        // The shoulder rounds over and draws in, the cloth gathering toward the tie.
        let up = tie - shoulder;
        stations.push(station(
            shoulder + up * 0.3,
            sx * 0.86,
            sz * 0.86,
            2.0,
            amp * 0.7,
        ));
        stations.push(station(
            shoulder + up * 0.62,
            half * 0.48,
            (d * 0.24).min(sz * 0.6),
            2.0,
            amp,
        ));
    }
    stations.push(station(tie - 0.012, 0.042, 0.036, 2.0, 0.0));
    let body = Geometry::loft(stations);
    // The tuft over the tie.
    let neck_count = if light { 12 } else { 16 };
    // The cloth gathered over the tie flares in ragged folds.
    let mut frill = request.stream("tuft");
    let neck = Geometry::loft(shape.neck().into_iter().enumerate().map(|(k, (pose, r))| {
        let rough = if k >= 2 && !light { 0.32 } else { 0.0 };
        let points: Vec<[f64; 2]> = (0..neck_count)
            .map(|j| {
                let a = TAU * f64::from(j) / f64::from(neck_count);
                let r = r * (1.0 - frill.range(0.0, rough));
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        LoftStation::new(pose, Profile2D::polygon(points))
    }));
    // Lying on its back: its height along -X, its depth up, its width along Z.
    let flat_pose = Pose::at([size[0] * 0.5, 0.0, size[2] * 0.5])
        .rotated(DQuat::from_rotation_y(FRAC_PI_2) * DQuat::from_rotation_x(-FRAC_PI_2));
    let pose = if shape.flat {
        flat_pose
    } else {
        Pose::default()
    };
    let at = |g: Geometry| moved(g, pose);
    let mut made = Made::default();
    made.fine
        .push(box_el("body", at(body.union(neck)), "sacking").collision(Collision::Hull));
    made.fine.push(along_el(
        "tie",
        at(Geometry::sweep_closed(
            section(0.004, if light { 4 } else { 6 }),
            circle_path(0.038, tie, 12)
                .into_iter()
                .map(|[x, y, z]| [x, y, z + d * 0.5])
                .collect::<Vec<_>>(),
        )),
        "twine",
    ));
    if !light {
        // The side seams, from the foot up to the shoulder.
        let mut seams = Vec::new();
        for side in [-1.0, 1.0] {
            let path: Vec<[f64; 3]> = [0.02, shoulder * 0.45, shoulder * 0.8, shoulder]
                .iter()
                .map(|&y| {
                    let hx = if y >= shoulder {
                        sx
                    } else if y > shoulder * 0.6 {
                        half * 0.97
                    } else {
                        half
                    };
                    [side * (hx * pull - 0.002), y, d * 0.5]
                })
                .collect();
            seams.push(Geometry::sweep(section(0.0025, 4), path));
        }
        made.fine
            .push(along_el("seams", at(Geometry::union_all(seams)), "twine"));
    }
    made.light.push(box_el(
        "body-light",
        at(Geometry::loft([
            LoftStation::at_y(
                0.0,
                oblong([half * 0.9, d * 0.42], 2.0, 12, &[]).translated([0.0, -d * 0.5]),
            ),
            LoftStation::at_y(
                shoulder * 0.5,
                oblong([half, d * 0.5], 2.0, 12, &[]).translated([0.0, -d * 0.5]),
            ),
            LoftStation::at_y(
                shoulder,
                oblong([sx, sz], 1.7, 12, &[]).translated([0.0, -d * 0.5]),
            ),
            LoftStation::at_y(
                h,
                oblong([0.06, 0.05], 1.2, 12, &[]).translated([0.0, -d * 0.5]),
            ),
        ])),
        "sacking",
    ));
    made.coarse.push(box_el(
        "stand-in",
        at(cube(
            [-half * 0.9, 0.0, d * 0.08],
            [half * 0.9, shoulder, d * 0.92],
        )),
        "sacking",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:barrel
// ---------------------------------------------------------------------------------------

const BARREL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "size",
        range: ParamRange::Choice(&["barrel", "keg", "tub"]),
        doc: "a barrel 0.80 m tall, a keg 0.46 m, or an open tub 0.40 m",
    },
    ParamSpec {
        name: "weathered",
        range: ParamRange::Bool,
        doc: "silvered staves left out in the weather",
    },
    DETAIL,
];

const BARREL_STATES: &[StateSpec] = &[
    StateSpec {
        name: "lid",
        values: &["on", "off"],
        default: "on",
    },
    StateSpec {
        name: "contents",
        values: &["water", "grain", "empty"],
        default: "water",
    },
];

/// Staves round a barrel.
const STAVES: u32 = 18;
/// A stave's thickness.
const STAVE: f64 = 0.018;
/// How far the chime stands over the head.
const CHIME: f64 = 0.015;

/// `[height, bilge diameter, head diameter]`, and whether it is open.
fn barrel_dims(params: &Params) -> ([f64; 3], bool) {
    match params.choice("size") {
        "keg" => ([0.46, 0.36, 0.30], false),
        "tub" => ([0.40, 0.60, 0.56], true),
        _ => ([0.80, 0.56, 0.48], false),
    }
}

/// How far `+z` of a barrel's staves reaches, as a share of its bilge: no vertex of 18 lies
/// on it.
fn stave_reach() -> f64 {
    reach_of(STAVES)
}

/// Where a barrel's hoops are, as shares of its height.
fn barrel_hoops(params: &Params) -> &'static [f64] {
    match params.choice("size") {
        "keg" => &[0.12, 0.5, 0.88],
        "tub" => &[0.15, 0.82],
        _ => &[0.08, 0.25, 0.75, 0.92],
    }
}

/// A barrel's widest radius: its bilge, or a hoop over it.
fn barrel_reach(params: &Params) -> f64 {
    let ([h, bilge, head], _) = barrel_dims(params);
    barrel_hoops(params)
        .iter()
        .map(|share| bulge(h * share, h, head * 0.5, bilge * 0.5) + 0.003)
        .fold(bilge * 0.5, f64::max)
}

fn barrel_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let ([h, _, _], _) = barrel_dims(params);
    let r = barrel_reach(params);
    [r * 2.0, h, r * 2.0 * stave_reach()]
}

/// A barrel's staves' radius at height `y`: the head's at each end, the bilge's at the middle.
fn bulge(y: f64, h: f64, rh: f64, rb: f64) -> f64 {
    let t = 2.0 * y / h - 1.0;
    rh + (rb - rh) * (1.0 - t * t)
}

#[allow(
    clippy::too_many_lines,
    clippy::unnecessary_wraps,
    reason = "staves, heads, hoops, bung and contents; every build answers a result"
)]
fn barrel(
    params: &Params,
    request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let ([h, bilge, head], open_tub) = barrel_dims(params);
    let light = merged(params);
    let (rb, rh) = (bilge * 0.5, head * 0.5);
    let open = open_tub || state(request, BARREL_STATES, "lid") == "off";
    let wood = if params.flag("weathered") {
        "weathered"
    } else {
        "furniture"
    };
    let steps = if light { 6 } else { 10 };
    let outer: Vec<[f64; 2]> = (0..=steps)
        .map(|k| {
            let y = h * f64::from(k) / f64::from(steps);
            [bulge(y, h, rh, rb), y]
        })
        .collect();
    // The meridian: up the outside, over the top chime, down the inside to the head.
    let mut profile = vec![[0.0, CHIME], [rh - STAVE, CHIME], [rh - STAVE + 0.003, 0.0]];
    profile.push([rh - 0.004, 0.0]);
    profile.extend(outer.iter().skip(1).take(outer.len() - 2).copied());
    profile.push([rh - 0.004, h]);
    profile.push([rh - STAVE + 0.003, h]);
    if open {
        // Down the inside to the bottom head, following the bulge in by a stave.
        profile.push([rh - STAVE, h - CHIME]);
        let inside: Vec<[f64; 2]> = (1..steps)
            .rev()
            .map(|k| {
                let y = h * f64::from(k) / f64::from(steps);
                [bulge(y, h, rh, rb) - STAVE, y]
            })
            .filter(|p| p[1] > CHIME + 0.025 && p[1] < h - CHIME - 0.01)
            .collect();
        profile.extend(inside);
        profile.push([bulge(CHIME + 0.02, h, rh, rb) - STAVE, CHIME + 0.02]);
        profile.push([0.0, CHIME + 0.02]);
    } else {
        profile.push([rh - STAVE, h - CHIME]);
        profile.push([0.0, h - CHIME]);
    }
    let profile = clean(profile);
    let centre = Pose::at([0.0, 0.0, size[2] * 0.5]);
    let at = |g: Geometry| moved(g, centre);
    let mut made = Made::default();
    let staves = shapes::staved(&profile, STAVES, !light);
    // The head's boards: two seams across it.
    let head_y = if open { CHIME + 0.02 } else { h - CHIME };
    // Each runs across the head and stops short of the staves.
    let across = ((rh - STAVE).powi(2) - (rh / 3.0).powi(2)).sqrt() - 0.004;
    let seams = Geometry::union_all([-1.0, 1.0].map(|side| {
        cube(
            [side * rh / 3.0 - 0.0015, head_y - 0.002, -across],
            [side * rh / 3.0 + 0.0015, head_y + 0.01, across],
        )
    }));
    let staves = if light || (open && !matches!(state(request, BARREL_STATES, "contents"), "empty"))
    {
        staves
    } else {
        staves.subtract(seams)
    };
    made.fine.push(
        round_el("staves", at(staves), wood, Axis::Y)
            .uv_transform(UvTransform::IDENTITY.rotated(90.0))
            .collision(Collision::Hull),
    );
    let hoops = barrel_hoops(params);
    let hoop_profile: Vec<[f64; 2]> = outer.clone();
    let bands: Vec<Geometry> = hoops
        .iter()
        .map(|share| {
            let y = h * share;
            if light {
                // A flat band in four points, not eight.
                let r = bulge(y, h, rh, rb);
                turn(
                    vec![
                        [r - 0.004, y - 0.016],
                        [r + 0.002, y - 0.016],
                        [r + 0.002, y + 0.016],
                        [r - 0.004, y + 0.016],
                    ],
                    STAVES,
                )
            } else {
                shapes::hoop(&with_axis(&hoop_profile), y, 0.032, 0.003, STAVES)
            }
        })
        .collect();
    made.fine
        .push(turned_el("hoops", at(Geometry::union_all(bands)), "iron"));
    if !open_tub {
        // The bung, flush with the bilge on the front.
        let face = rb * (PI / f64::from(STAVES)).cos();
        let bung = turn(
            vec![[0.0, -0.01], [0.02, -0.01], [0.02, 0.0005], [0.0, 0.0005]],
            12,
        )
        .placed(
            Pose::at([
                0.0,
                if params.choice("size") == "keg" {
                    h * 0.68
                } else {
                    h * 0.5
                },
                face,
            ])
            .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
        );
        made.fine.push(turned_el("bung", at(bung), "end_grain"));
    }
    if open {
        let slot = match state(request, BARREL_STATES, "contents") {
            "water" => Some("still_water"),
            "grain" => Some("straw"),
            _ => None,
        };
        if let Some(slot) = slot {
            let y = h - 0.06;
            let r = bulge(y, h, rh, rb) - STAVE - 0.001;
            made.fine
                .push(box_el("contents", at(drum(r, y - 0.01, y, 24)), slot));
        }
    }
    made.light.push(
        round_el(
            "staves-light",
            at(turn(
                vec![[0.0, 0.0], [rh, 0.0], [rb, h * 0.5], [rh, h], [0.0, h]],
                12,
            )),
            wood,
            Axis::Y,
        )
        .uv_transform(UvTransform::IDENTITY.rotated(90.0)),
    );
    made.coarse
        .push(upright_el("stand-in", at(prism(rb, 0.0, h, 8)), wood));
    if !open {
        let top = rh - STAVE;
        made.sockets.push(Socket::surface(
            "top",
            Pose::at([0.0, h - CHIME, size[2] * 0.5]),
            SocketSurface::new([top * 1.2, top * 1.2]).clear(0.6),
        ));
        made.holds.push("top");
    }
    Ok(made)
}

/// A vessel's outer meridian closed down the axis, as [`shapes::hoop`] reads a radius from.
fn with_axis(outer: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut closed = vec![[0.0, outer[0][1]]];
    closed.extend(outer.iter().copied());
    closed.push([0.0, outer[outer.len() - 1][1]]);
    closed
}

// ---------------------------------------------------------------------------------------
// village:bucket
// ---------------------------------------------------------------------------------------

const BUCKET_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.26, 0.30]),
        doc: "foot to rim, metres",
    },
    ParamSpec {
        name: "weathered",
        range: ParamRange::Bool,
        doc: "silvered staves, a yard bucket",
    },
    DETAIL,
];

const BUCKET_STATES: &[StateSpec] = &[StateSpec {
    name: "full",
    values: &["water", "empty"],
    default: "empty",
}];

/// A bucket's top and bottom diameters.
const BUCKET_TOP: f64 = 0.30;
const BUCKET_BOTTOM: f64 = 0.25;

/// The radius of a bucket's staves at `y`, and the height its bail turns at.
fn bucket_radius(height: f64, y: f64) -> f64 {
    BUCKET_BOTTOM * 0.5 + (BUCKET_TOP - BUCKET_BOTTOM) * 0.5 * y / height
}

fn bucket_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let height = params.float("height");
    let pivot = height - 0.042;
    let reach = bucket_radius(height, pivot) + 0.008;
    let top = pivot + reach * 70_f64.to_radians().cos() + 0.0035;
    [(reach + 0.0035) * 2.0, height.max(top), BUCKET_TOP]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn bucket(
    params: &Params,
    request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let height = params.float("height");
    let light = merged(params);
    let wood = if params.flag("weathered") {
        "weathered"
    } else {
        "furniture"
    };
    let at = |g: Geometry| moved(g, Pose::at([0.0, 0.0, size[2] * 0.5]));
    let mut made = Made::default();
    if light {
        // The same bucket with plain staves, flat bands and a lighter bail.
        let (rt, rb) = (BUCKET_TOP * 0.5, BUCKET_BOTTOM * 0.5);
        let staves = turn(
            vec![
                [0.0, 0.0],
                [rb, 0.0],
                [rt, height],
                [rt - 0.012, height],
                [rb + (rt - rb) * 0.034 / height - 0.012, 0.034],
                [0.0, 0.034],
            ],
            12,
        );
        made.fine.push(
            turned_el("staves", at(staves), wood).uv_transform(UvTransform::IDENTITY.rotated(90.0)),
        );
        let bands = Geometry::union_all([0.2, 0.8].map(|share| {
            let y = height * share;
            let r = bucket_radius(height, y);
            turn(
                vec![
                    [r - 0.003, y - 0.011],
                    [r + 0.0025, y - 0.011],
                    [r + 0.0025, y + 0.011],
                    [r - 0.003, y + 0.011],
                ],
                12,
            )
        }));
        made.fine.push(turned_el("hoops", at(bands), "iron"));
        let pivot = height - 0.042;
        let reach = bucket_radius(height, pivot) + 0.008;
        let lie = Pose::at([0.0, pivot, 0.0])
            .rotated(DQuat::from_rotation_x(70_f64.to_radians()))
            .compose(Pose::at([0.0, -pivot, 0.0]));
        let bail = Geometry::sweep_curve(
            Profile2D::circle(0.0035, 4),
            Spine3D::arc_3pt(
                [-reach, pivot, 0.0],
                [0.0, pivot + reach, 0.0],
                [reach, pivot, 0.0],
                8,
            ),
        );
        made.fine
            .push(along_el("bail", at(moved(bail, lie)), "iron"));
    } else {
        for (id, geometry, slot) in shapes::bucket(height, BUCKET_TOP, BUCKET_BOTTOM, request.seed)
        {
            let slot = if slot == "furniture" { wood } else { slot };
            let element = if id == "staves" {
                turned_el(&id, at(geometry), slot).uv_transform(UvTransform::IDENTITY.rotated(90.0))
            } else if id == "bail" {
                along_el(&id, at(geometry), slot)
            } else {
                turned_el(&id, at(geometry), slot)
            };
            made.fine.push(element);
        }
    }
    if state(request, BUCKET_STATES, "full") == "water" {
        let y = height - 0.06;
        let r = bucket_radius(height, y) - 0.013;
        made.fine.push(box_el(
            "water",
            at(drum(r, y - 0.004, y, 12)),
            "still_water",
        ));
    }
    made.light.push(
        turned_el(
            "staves-light",
            at(turn(
                vec![
                    [0.0, 0.0],
                    [BUCKET_BOTTOM * 0.5, 0.0],
                    [BUCKET_TOP * 0.5, height],
                    [BUCKET_TOP * 0.5 - 0.012, height],
                    [BUCKET_TOP * 0.5 - 0.02, height * 0.4],
                    [0.0, height * 0.4],
                ],
                12,
            )),
            wood,
        )
        .uv_transform(UvTransform::IDENTITY.rotated(90.0)),
    );
    made.coarse.push(upright_el(
        "stand-in",
        at(prism(BUCKET_TOP * 0.45, 0.0, height, 6)),
        wood,
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:crate
// ---------------------------------------------------------------------------------------

const CRATE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.5, 0.9]),
        doc: "end to end, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.4, 0.6]),
        doc: "back to front, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.35, 0.6]),
        doc: "one crate, its lid included, metres",
    },
    ParamSpec {
        name: "weathered",
        range: ParamRange::Bool,
        doc: "silvered boards from a yard",
    },
    ParamSpec {
        name: "stack",
        range: ParamRange::Int([1, 3]),
        doc: "crates of the one size stacked, each above the first turned a few degrees",
    },
    DETAIL,
];

const CRATE_STATES: &[StateSpec] = &[StateSpec {
    name: "lid",
    values: &["on", "off", "hinged"],
    default: "on",
}];

/// A crate board's thickness.
const BOARD: f64 = 0.018;
/// The gap between two boards.
const BOARD_GAP: f64 = 0.006;
/// A corner batten's side.
const BATTEN: f64 = 0.04;
/// How far a side's boards stand in from the battens' faces.
const BOARD_IN: f64 = 0.012;

fn crate_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let stack = params.int("stack").clamp(1, 3);
    #[allow(clippy::cast_precision_loss, reason = "one to three")]
    let stack = stack as f64;
    [
        params.float("width"),
        params.float("height") * stack,
        params.float("depth"),
    ]
}

/// One crate of `[w, h, d]` (lid included) about its own origin, the middle of its back edge
/// at its base. Answers its body, lid and nails, the lid's elements apart.
struct CrateSolids {
    body: Vec<Geometry>,
    nails: Vec<Geometry>,
    lid: Vec<Geometry>,
    rope: Vec<Geometry>,
    straw: Option<Geometry>,
}

#[allow(
    clippy::too_many_lines,
    reason = "four sides, a floor, a lid, nails and ropes"
)]
fn crate_solids([w, h, d]: [f64; 3], lid: &str, light: bool, rng: &mut SplitMix64) -> CrateSolids {
    let (x0, x1) = (-w * 0.5, w * 0.5);
    let wall_top = h - BOARD - 0.016;
    let boards_up = 4_u32;
    let bh = (wall_top - BOARD_GAP * f64::from(boards_up - 1)) / f64::from(boards_up);
    let seg = if light { 1 } else { 2 };
    let mut body = Vec::new();
    let mut nails = Vec::new();
    // The battens at the four upright corners.
    for (bx, bz) in [
        (x0, 0.0),
        (x1 - BATTEN, 0.0),
        (x0, d - BATTEN),
        (x1 - BATTEN, d - BATTEN),
    ] {
        body.push(board(
            [bx, 0.0, bz],
            [bx + BATTEN, wall_top, bz + BATTEN],
            0.005,
            seg,
        ));
    }
    for k in 0..boards_up {
        let y0 = f64::from(k) * (bh + BOARD_GAP);
        let y1 = y0 + bh;
        // Front and back: along X, between the battens' middles.
        for (z0, z1) in [
            (BOARD_IN, BOARD_IN + BOARD),
            (d - BOARD_IN - BOARD, d - BOARD_IN),
        ] {
            body.push(board(
                [x0 + BATTEN * 0.5, y0, z0],
                [x1 - BATTEN * 0.5, y1, z1],
                0.003,
                seg,
            ));
            if !light {
                let face = if z0 < d * 0.5 { z0 } else { z1 };
                let normal = if z0 < d * 0.5 { -1.0 } else { 1.0 };
                for x in [x0 + BATTEN * 0.5 + 0.03, x1 - BATTEN * 0.5 - 0.03] {
                    nails.push(shapes::nail(
                        [x + rng.range(-0.004, 0.004), (y0 + y1) * 0.5, face],
                        [0.0, 0.0, normal],
                        0.004,
                    ));
                }
            }
        }
        // The ends: along Z.
        for (xa, xb) in [
            (x0 + BOARD_IN, x0 + BOARD_IN + BOARD),
            (x1 - BOARD_IN - BOARD, x1 - BOARD_IN),
        ] {
            body.push(board(
                [xa, y0, BATTEN * 0.5],
                [xb, y1, d - BATTEN * 0.5],
                0.003,
                seg,
            ));
        }
    }
    // The floor: boards along X inside the walls.
    let floor_boards = 3_u32;
    let inner = (BOARD_IN + BOARD, d - BOARD_IN - BOARD);
    let fw =
        (inner.1 - inner.0 - BOARD_GAP * f64::from(floor_boards - 1)) / f64::from(floor_boards);
    for k in 0..floor_boards {
        let z0 = inner.0 + f64::from(k) * (fw + BOARD_GAP);
        body.push(board(
            [x0 + BOARD_IN + BOARD, 0.006, z0],
            [x1 - BOARD_IN - BOARD, 0.006 + BOARD, z0 + fw],
            0.003,
            seg,
        ));
    }
    // The lid: boards along X on two battens across it.
    let mut lid_solids = Vec::new();
    if lid != "off" {
        let lid_boards = 3_u32;
        let lw = (d - BOARD_GAP * f64::from(lid_boards - 1)) / f64::from(lid_boards);
        for k in 0..lid_boards {
            let z0 = f64::from(k) * (lw + BOARD_GAP);
            lid_solids.push(board(
                [x0, wall_top, z0],
                [x1, wall_top + BOARD, z0 + lw],
                0.003,
                seg,
            ));
        }
        for x in [x0 + 0.07, x1 - 0.11] {
            lid_solids.push(board(
                [x, wall_top + BOARD, 0.01],
                [x + 0.04, h, d - 0.01],
                0.004,
                seg,
            ));
        }
    }
    // Rope handles at the ends: a loop out of the end board and back.
    let mut rope = Vec::new();
    for side in [-1.0, 1.0] {
        let out = side * (w * 0.5 - BOARD_IN + 0.0048);
        let inside = side * (w * 0.5 - BOARD_IN - BOARD - 0.02);
        let y = wall_top * 0.72;
        let corners = [
            [inside, y, d * 0.5 - 0.065],
            [out, y, d * 0.5 - 0.065],
            [out, y - 0.05, d * 0.5],
            [out, y, d * 0.5 + 0.065],
            [inside, y, d * 0.5 + 0.065],
        ];
        if let Ok(spine) = Spine3D::filleted(corners, 0.014, if light { 2 } else { 4 }) {
            rope.push(shapes::rope(spine, 0.0045, if light { 4 } else { 6 }));
        }
    }
    let straw = (lid != "on").then(|| {
        // A bed of straw on the floor, tufted.
        let (cols, rows) = (8_u32, 6_u32);
        let (ax, bx) = (x0 + BOARD_IN + BOARD + 0.004, x1 - BOARD_IN - BOARD - 0.004);
        let (az, bz) = (inner.0 + 0.004, inner.1 - 0.004);
        let mut points = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let x = ax + (bx - ax) * f64::from(c) / f64::from(cols - 1);
                let z = az + (bz - az) * f64::from(r) / f64::from(rows - 1);
                let edge = c == 0 || r == 0 || c == cols - 1 || r == rows - 1;
                let lift = if edge { 0.012 } else { rng.range(0.018, 0.034) };
                points.push([x, 0.006 + BOARD + lift, z]);
            }
        }
        Geometry::grid(points, cols, GridBack::Thickness(0.01))
    });
    CrateSolids {
        body,
        nails,
        lid: lid_solids,
        rope,
        straw,
    }
}

#[allow(
    clippy::too_many_lines,
    clippy::unnecessary_wraps,
    reason = "a stack of crates and the top one's lid; every build answers a result"
)]
fn crate_build(
    params: &Params,
    request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let [w, total, d] = size;
    let light = merged(params);
    let stack = u32::try_from(params.int("stack").clamp(1, 3)).unwrap_or(1);
    let h = total / f64::from(stack);
    let lid = state(request, CRATE_STATES, "lid");
    let wood = if params.flag("weathered") {
        "weathered"
    } else {
        "furniture"
    };
    let mut rng = request.stream("crate");
    let mut made = Made::default();
    let mut bodies = Vec::new();
    let mut nails = Vec::new();
    let mut ropes = Vec::new();
    for k in 0..stack {
        let top = k + 1 == stack;
        let turn_by = if k == 0 {
            0.0
        } else {
            rng.range(-4.0, 4.0).to_radians()
        };
        // Each crate above the first is turned and is a little smaller, so its turned box
        // stands inside the stack's footprint.
        let (s, c) = turn_by.abs().sin_cos();
        let cos2 = c * c - s * s;
        let (cw, cd) = ((w * c - d * s) / cos2, (d * c - w * s) / cos2);
        let pose = Pose::at([0.0, h * f64::from(k), d * 0.5])
            .rotated(DQuat::from_rotation_y(turn_by))
            .compose(Pose::at([0.0, 0.0, -cd * 0.5]));
        let this_lid = if top { lid } else { "on" };
        let solids = crate_solids([cw, h, cd], this_lid, light, &mut rng);
        let place = |g: Geometry| moved(g, pose);
        bodies.extend(solids.body.into_iter().map(place));
        nails.extend(solids.nails.into_iter().map(place));
        ropes.extend(solids.rope.into_iter().map(place));
        if let Some(straw) = solids.straw {
            made.fine.push(box_el("straw", place(straw), "straw"));
        }
        if !solids.lid.is_empty() {
            let lid_geometry = place(Geometry::union_all(solids.lid));
            if top && lid == "hinged" {
                let wall_top = h - BOARD - 0.016;
                let hinge = pose
                    .compose(Pose::at([0.0, wall_top, 0.0]).rotated(DQuat::from_rotation_y(PI)));
                made.joints
                    .push(Joint::hinge("lid", hinge, Axis::X, [0.0, 1.9]));
                made.every.push(
                    box_el("lid", lid_geometry, wood)
                        .on_joint("lid")
                        .collision(Collision::Bounds),
                );
            } else {
                made.fine
                    .push(box_el(&format!("lid-{k}"), lid_geometry, wood));
            }
        }
    }
    made.fine
        .push(box_el("body", Geometry::union_all(bodies), wood).collision(Collision::Bounds));
    if let Some(iron) = super::union(nails) {
        made.fine.push(box_el("nails", iron, "iron"));
    }
    if let Some(rope) = super::union(ropes) {
        made.fine.push(along_el("ropes", rope, "rope"));
    }
    // Level 1: a box a crate, its lid's seams as a groove. Level 2: one box.
    // A hinged lid is drawn at every level on its joint, so the boxes stop under it.
    let under_lid = if lid == "hinged" {
        BOARD + 0.016
    } else {
        0.002
    };
    let lights: Vec<Geometry> = (0..stack)
        .map(|k| {
            let y0 = h * f64::from(k);
            let y1 = if k + 1 == stack {
                y0 + h - under_lid
            } else {
                y0 + h - 0.002
            };
            rounded(
                [-w * 0.5 + 0.02, y0, 0.02],
                [w * 0.5 - 0.02, y1, d - 0.02],
                0.005,
                1,
            )
        })
        .collect();
    made.light.push(box_el(
        "body-light",
        super::union(lights).expect("a crate"),
        wood,
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube(
            [-w * 0.5 + 0.02, 0.0, 0.02],
            [w * 0.5 - 0.02, total - under_lid, d - 0.02],
        ),
        wood,
    ));
    if lid == "on" {
        made.sockets.push(Socket::surface(
            "top",
            Pose::at([0.0, total, d * 0.5]),
            SocketSurface::new([w - 0.1, d - 0.12]).clear(1.0),
        ));
        made.holds.push("top");
    } else {
        let floor = h * f64::from(stack - 1) + 0.006 + BOARD + 0.03;
        made.sockets.push(Socket::surface(
            "inside",
            Pose::at([0.0, floor, d * 0.5]),
            SocketSurface::new([w - 0.14, d - 0.14])
                .clear(h - 0.05 - 0.054)
                .holding(["any"]),
        ));
        made.holds.push("inside");
    }
    Ok(made)
}
