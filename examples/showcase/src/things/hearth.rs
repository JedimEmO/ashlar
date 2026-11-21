//! Fire and light: fire irons, kettles, cauldrons, log baskets, candlesticks and lanterns.
//!
//! Every family here and in the keep's and the sci-fi files beside it is a `Made`: its
//! words, a function that sizes it and a function that builds its levels. The level-0 set is
//! the thing as a hand would know it: turned profiles with their knops and rolled lips,
//! wire bails and rings swept round, logs split with their bark. The level-1 set is a few
//! coarse turnings, and level 2 a box or a cylinder. Each takes `detail = merged`, which
//! halves the turnings and leaves out what only a close look finds.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].

#![allow(
    clippy::unnecessary_wraps,
    reason = "every family's build is the one fn pointer the scaffold calls, and some cannot fail"
)]

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Axis, Collision, Element, Geometry, Joint, LoftStation, Part, Pose, Profile2D, Socket, Spine3D,
    UvMode, ValidationError,
};
use ashlar_things::{
    Family, ParamRange, ParamSpec, SplitMix64, StateSpec, Thing, ThingClass, ThingRequest, Value,
};

use super::{Params, coarse, fine, meta, middle, shapes};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(fire_irons()),
        Arc::new(kettle()),
        Arc::new(cauldron()),
        Arc::new(log_basket()),
        Arc::new(candlestick()),
        Arc::new(lantern()),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to.
pub const SLOTS: &[(&str, &str)] = &[
    ("copper", "showcase:copper"),
    ("tallow", "showcase:tallow"),
    ("stew", "showcase:stew"),
    // Unlit horn is a matte cream; the design's `lamp-shade` glows, so an unlit lantern
    // would read lit.
    ("horn", "showcase:tallow"),
];

// ------------------------------------------------------------------ the scaffold

/// `detail = full | merged`: merged halves the turnings and drops what only a close look
/// finds, for a thing merged into a room. Unset, a thing is made in full, whatever its seed.
pub(crate) const DETAIL: ParamSpec = ParamSpec {
    name: "detail",
    range: ParamRange::Choice(&["full", "merged"]),
    doc: "full, or merged: fewer segments for a thing merged into its room",
};

/// One request as a family of this package reads it.
pub(crate) struct Ask<'a> {
    /// The request.
    pub(crate) request: &'a ThingRequest,
    params: Params,
    /// Whether it is asked at `detail = merged`.
    pub(crate) merged: bool,
    states: &'a [StateSpec],
}

impl Ask<'_> {
    pub(crate) fn float(&self, name: &str) -> f64 {
        self.params.float(name)
    }

    pub(crate) fn int(&self, name: &str) -> i64 {
        self.params.int(name)
    }

    pub(crate) fn choice(&self, name: &str) -> &str {
        self.params.choice(name)
    }

    /// The state `name` is asked in, or its default.
    pub(crate) fn state(&self, name: &str) -> &str {
        self.request.state_of(self.states, name)
    }

    /// The stream `what` draws from.
    pub(crate) fn stream(&self, what: &str) -> SplitMix64 {
        self.request.stream(what)
    }

    /// `full` segments, or half of them (never under 8) when merged.
    pub(crate) fn segs(&self, full: u32) -> u32 {
        if self.merged {
            (full / 2).max(8).min(full)
        } else {
            full
        }
    }
}

/// What a family of this package builds: its level-0, level-1 and level-2 sets, elements
/// kept as they are (a part on a joint), and its sockets and joints.
#[derive(Default)]
pub(crate) struct Built {
    pub(crate) fine: Vec<Element>,
    pub(crate) middle: Vec<Element>,
    pub(crate) coarse: Vec<Element>,
    pub(crate) plain: Vec<Element>,
    pub(crate) sockets: Vec<Socket>,
    pub(crate) joints: Vec<Joint>,
    pub(crate) holds: Vec<&'static str>,
}

/// A family of this package: its words, and the functions that size and build it.
pub(crate) struct Made {
    pub(crate) id: &'static str,
    pub(crate) kind: &'static str,
    pub(crate) class: ThingClass,
    pub(crate) params: &'static [ParamSpec],
    pub(crate) states: &'static [StateSpec],
    pub(crate) variants: u32,
    pub(crate) tags: &'static [&'static str],
    pub(crate) size: fn(&Ask<'_>) -> [f64; 3],
    pub(crate) build: fn(&Ask<'_>) -> Result<Built, ValidationError>,
    pub(crate) hook: Option<fn(&Ask<'_>) -> [f64; 3]>,
}

impl Made {
    fn ask<'a>(&'a self, request: &'a ThingRequest, params: Params) -> Ask<'a> {
        let merged = request
            .params
            .get("detail")
            .and_then(Value::choice)
            .is_some_and(|detail| detail == "merged");
        Ask {
            request,
            params,
            merged,
            states: self.states,
        }
    }

    /// The request read as `make` reads it.
    ///
    /// # Errors
    ///
    /// A parameter the family does not take, or one out of its range.
    pub(crate) fn read<'a>(
        &'a self,
        request: &'a ThingRequest,
    ) -> Result<Ask<'a>, ValidationError> {
        Ok(self.ask(request, Params::of(request, self.params, self.id)?))
    }

    /// The request read leniently, as `footprint` and `hook` must.
    fn lenient<'a>(&'a self, request: &'a ThingRequest) -> Ask<'a> {
        self.ask(request, Params::lenient(request, self.params, self.id))
    }
}

impl Family for Made {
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
        (self.size)(&self.lenient(request))
    }

    fn hook(&self, request: &ThingRequest) -> Option<[f64; 3]> {
        self.hook.map(|hook| hook(&self.lenient(request)))
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        request.check_states(self.states, self.id)?;
        // The gallery asks a family with no states for three sizes. A family of this package
        // with no `size` makes the same thing for each, where it would otherwise refuse.
        let mut sized = request.clone();
        if !self.params.iter().any(|spec| spec.name == "size") {
            sized.params.remove("size");
        }
        let ask = self.ask(request, Params::of(&sized, self.params, self.id)?);
        let built = (self.build)(&ask)?;
        let [a, u, d] = (self.size)(&ask);
        let class = &self.class;
        let mut part = Part::builder(self.id);
        for element in built.fine {
            part = part.element(fine(element, class));
        }
        for element in built.middle {
            part = part.element(middle(element, class));
        }
        for element in built.coarse {
            part = part.element(coarse(element, class));
        }
        for element in built.plain {
            part = part.element(element);
        }
        for socket in built.sockets {
            part = part.socket(socket);
        }
        for joint in built.joints {
            part = part.joint(joint);
        }
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                self.tags,
                [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]],
                &built.holds,
                request,
            ),
        })
    }
}

// ------------------------------------------------------------------ shared shapes

/// `n` points round a circle of `radius`, counter-clockwise from +X.
pub(crate) fn circle(radius: f64, n: u32) -> Vec<[f64; 2]> {
    (0..n)
        .map(|k| {
            let a = TAU * f64::from(k) / f64::from(n);
            [radius * a.cos(), radius * a.sin()]
        })
        .collect()
}

/// `n` points round an ellipse of half-axes `[a, b]` about `[x, z]` at height `y`.
pub(crate) fn ellipse(c: [f64; 2], r: [f64; 2], y: f64, n: u32) -> Vec<[f64; 3]> {
    (0..n)
        .map(|k| {
            let t = TAU * f64::from(k) / f64::from(n);
            [c[0] + r[0] * t.cos(), y, c[1] + r[1] * t.sin()]
        })
        .collect()
}

/// The union of `solids`, or the one solid alone: a union of one is refused.
///
/// # Panics
///
/// On no solids at all, which no family here asks for.
pub(crate) fn join(solids: impl IntoIterator<Item = Geometry>) -> Geometry {
    super::union(solids).expect("a join of at least one solid")
}

/// `geometry` moved by `pose` after its own placement.
pub(crate) fn moved(geometry: Geometry, pose: Pose) -> Geometry {
    let own = geometry.pose;
    geometry.placed(pose.compose(own))
}

/// A round bar of `radius` through `corners`, each corner bent round at `bend`: a bracket, a
/// hook, a conduit.
///
/// # Errors
///
/// What [`Spine3D::filleted`] refuses: a bend longer than half a leg.
pub(crate) fn bent(
    corners: &[[f64; 3]],
    bend: f64,
    radius: f64,
    n: u32,
) -> Result<Geometry, ValidationError> {
    Ok(Geometry::sweep_curve(
        Profile2D::circle(radius, n),
        Spine3D::filleted(corners.iter().copied(), bend, 6)?,
    ))
}

/// A ring of `wire` round a circle of `radius`, in the plane square to `normal`, about
/// `centre`.
pub(crate) fn torus(
    centre: [f64; 3],
    normal: [f64; 3],
    radius: f64,
    wire: f64,
    n: [u32; 2],
) -> Geometry {
    let loop_points: Vec<[f64; 3]> = (0..n[0])
        .map(|k| {
            let a = TAU * f64::from(k) / f64::from(n[0]);
            [radius * a.cos(), 0.0, radius * a.sin()]
        })
        .collect();
    let up = DVec3::from_array(normal).normalize_or(DVec3::Y);
    Geometry::sweep_curve_closed(
        Profile2D::circle(wire, n[1]),
        Spine3D::polyline(loop_points),
    )
    .placed(Pose::at(centre).rotated(DQuat::from_rotation_arc(DVec3::Y, up)))
}

/// A revolve of `profile` about a vertical axis through `at`.
pub(crate) fn turned(profile: Vec<[f64; 2]>, n: u32, at: [f64; 3]) -> Geometry {
    Geometry::revolve(profile, n).placed(Pose::at(at))
}

/// An element mapped round its vertical axis.
pub(crate) fn round(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).uv(UvMode::Cylindrical { axis: Axis::Y })
}

/// An element mapped by the part's axes.
pub(crate) fn boxed(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).uv(UvMode::Box)
}

/// An element mapped along its own sweep.
pub(crate) fn swept(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).uv(UvMode::Intrinsic)
}

/// A cylinder of `radius` from `a` to `b`, `n` sides.
pub(crate) fn post(a: [f64; 3], b: [f64; 3], radius: f64, n: u32) -> Geometry {
    let (from, to) = (DVec3::from_array(a), DVec3::from_array(b));
    let along = to - from;
    Geometry::cylinder(radius, along.length(), n).placed(Pose::at(a).rotated(
        DQuat::from_rotation_arc(DVec3::Y, along.normalize_or(DVec3::Y)),
    ))
}

// ------------------------------------------------------------------ fire irons

const IRONS_PARAMS: &[ParamSpec] = &[DETAIL];
const NO_STATES: &[StateSpec] = &[];

/// `village:fire-irons`: a companion stand by the hearth, a poker, tongs and a shovel hung
/// from the hooks of its T bar.
fn fire_irons() -> Made {
    Made {
        id: "village:fire-irons",
        kind: "fire-irons",
        class: ThingClass::furniture(),
        params: IRONS_PARAMS,
        states: NO_STATES,
        variants: 3,
        tags: &[],
        size: |_| [0.26, 0.68, 0.26],
        build: irons,
        hook: None,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "a stand and three tools, each drawn out"
)]
fn irons(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let (cz, n) = (0.13, ask.segs(20));
    let wire = if ask.merged { 5 } else { 8 };
    let mut rng = ask.stream("irons");
    // The dish, its boss and the post with its finial, one turned stand.
    let dish = turned(
        vec![
            [0.0, 0.0],
            [0.122, 0.0],
            [0.128, 0.005],
            [0.127, 0.014],
            [0.114, 0.022],
            [0.04, 0.026],
            [0.022, 0.034],
            [0.0, 0.036],
        ],
        n,
        [0.0, 0.0, cz],
    );
    let stem = post([0.0, 0.03, cz], [0.0, 0.625, cz], 0.008, ask.segs(12));
    let finial = turned(
        vec![
            [0.0, 0.615],
            [0.011, 0.62],
            [0.015, 0.633],
            [0.011, 0.646],
            [0.004, 0.652],
            [0.0, 0.66],
        ],
        ask.segs(12),
        [0.0, 0.0, cz],
    );
    let bar_y = 0.6;
    let bar = post([-0.092, bar_y, cz], [0.092, bar_y, cz], 0.006, ask.segs(10));
    let knobs = [-1.0, 1.0].map(|side: f64| {
        turned(
            vec![
                [0.0, -0.009],
                [0.008, -0.005],
                [0.009, 0.0],
                [0.008, 0.005],
                [0.0, 0.009],
            ],
            ask.segs(10),
            [0.0, 0.0, 0.0],
        )
        .placed(Pose::at([side * 0.094, bar_y, cz]).rotated(DQuat::from_rotation_z(FRAC_PI_2)))
    });
    let hooks_x = [-0.08, 0.0, 0.08];
    let mut hooks = Vec::new();
    for x in hooks_x {
        hooks.push(bent(
            &[
                [x, bar_y, cz],
                [x, bar_y, cz + 0.032],
                [x, bar_y + 0.022, cz + 0.032],
            ],
            0.009,
            0.0035,
            wire,
        )?);
    }
    let mut stand = vec![dish, stem, bar];
    stand.extend(hooks);
    if !ask.merged {
        stand.extend(knobs);
        stand.push(finial);
    }
    let mut built = Built::default();
    built
        .fine
        .push(round("stand", join(stand), "cast_iron").collision(Collision::Bounds));

    // Each tool hangs by a ring over its hook, 2 cm in front of the bar.
    let z = cz + 0.024;
    let ring_r = 0.02;
    let ring_y = bar_y + 0.004 - ring_r;
    let ring = |x: f64| {
        torus(
            [x, ring_y, z],
            [0.0, 0.0, 1.0],
            ring_r,
            0.004,
            [if ask.merged { 8 } else { 16 }, wire.min(6)],
        )
    };
    let foot = ring_y - ring_r;
    let lean = rng.range(-0.004, 0.004);
    // The poker: its shaft runs down to a hooked tip, turned out to one side.
    let poker = join([
        ring(hooks_x[0]),
        bent(
            &[
                [hooks_x[0], foot + 0.003, z],
                [hooks_x[0] + lean, 0.11, z],
                [hooks_x[0] + 0.014, 0.075, z],
                [hooks_x[0] + 0.045, 0.09, z],
            ],
            0.012,
            0.006,
            wire,
        )?,
    ]);
    // The tongs: two arms from a loop, pinned by a rivet, bowing apart and closing on spoon
    // ends that face each other.
    let x = hooks_x[1];
    let mut tongs = vec![torus(
        [x, ring_y + 0.006, z],
        [0.0, 0.0, 1.0],
        0.014,
        0.0035,
        [if ask.merged { 8 } else { 14 }, wire.min(6)],
    )];
    for side in [-1.0, 1.0] {
        tongs.push(bent(
            &[
                [x + side * 0.004, ring_y - 0.006, z],
                [x + side * 0.007, 0.50, z],
                [x + side * 0.017, 0.30, z],
                [x + side * 0.012, 0.1, z],
            ],
            0.03,
            0.0035,
            wire,
        )?);
        let rim = if ask.merged { 6 } else { 10 };
        let spoon: Vec<[f64; 3]> = (0..rim)
            .flat_map(|k| {
                let t = TAU * f64::from(k) / f64::from(rim);
                [0.0, 0.003].map(|dx| {
                    [
                        x + side * (0.0105 + dx),
                        0.078 + 0.022 * t.sin(),
                        z + 0.012 * t.cos(),
                    ]
                })
            })
            .collect();
        tongs.push(Geometry::hull(spoon));
    }
    tongs.push(post(
        [x, 0.48, z - 0.008],
        [x, 0.48, z + 0.008],
        0.0045,
        wire.min(8),
    ));
    // The shovel: a shaft to a pan with raised sides and back, hanging blade down.
    let x = hooks_x[2];
    let pan_top = 0.2;
    let pan_seg = if ask.merged { 1 } else { 2 };
    let shovel = join([
        ring(x),
        post([x, foot + 0.003, z], [x, pan_top + 0.006, z], 0.006, wire),
        super::rounded(
            [x - 0.049, 0.075, z - 0.0015],
            [x + 0.049, pan_top - 0.0013, z + 0.0015],
            0.006,
            pan_seg,
        ),
        super::rounded(
            [x - 0.0487, 0.08, z - 0.0011],
            [x - 0.0457, pan_top, z + 0.016],
            0.0012,
            1,
        ),
        super::rounded(
            [x + 0.0457, 0.08, z - 0.0011],
            [x + 0.0487, pan_top, z + 0.016],
            0.0012,
            1,
        ),
        super::rounded(
            [x - 0.0473, pan_top - 0.003, z - 0.0011],
            [x + 0.0473, pan_top + 0.0004, z + 0.0157],
            0.0012,
            1,
        ),
    ]);
    built.fine.push(swept("poker", poker, "cast_iron"));
    built.fine.push(swept("tongs", join(tongs), "cast_iron"));
    built.fine.push(boxed("shovel", shovel, "cast_iron"));

    // Level 1: the stand turned coarse, the tools as rods.
    let mut light = vec![
        turned(
            vec![[0.0, 0.0], [0.128, 0.0], [0.12, 0.024], [0.0, 0.03]],
            10,
            [0.0, 0.0, cz],
        ),
        post([0.0, 0.02, cz], [0.0, 0.64, cz], 0.009, 6),
        post([-0.092, bar_y, cz], [0.092, bar_y, cz], 0.007, 6),
    ];
    for x in hooks_x {
        light.push(post([x, 0.09, z], [x, foot + 0.04, z], 0.007, 6));
    }
    light.push(super::cube(
        [0.031, 0.075, z - 0.002],
        [0.129, pan_top, z + 0.012],
    ));
    built
        .middle
        .push(round("irons-light", join(light), "cast_iron"));
    built.coarse.push(boxed(
        "irons-far",
        join([
            Geometry::cylinder(0.125, 0.03, 8).placed(Pose::at([0.0, 0.0, cz])),
            super::cube([-0.1, 0.03, cz - 0.01], [0.1, 0.62, cz + 0.035]),
        ]),
        "cast_iron",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ kettle

/// `village:kettle`: a domed copper kettle with a swan spout, a lid and a bail with a wooden
/// grip tipped back over its lid.
fn kettle() -> Made {
    Made {
        id: "village:kettle",
        kind: "kettle",
        class: ThingClass::small(),
        params: IRONS_PARAMS,
        states: NO_STATES,
        variants: 3,
        tags: &["vessel"],
        size: |_| [0.30, 0.24, 0.22],
        build: kettle_build,
        hook: None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn kettle_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let (cx, cz) = (-0.05, 0.11);
    let mut rng = ask.stream("kettle");
    let swell = rng.range(-0.004, 0.004);
    let n = if ask.merged { 8 } else { 16 };
    let mut body = vec![
        [0.0, 0.004],
        [0.07, 0.004],
        [0.075, 0.0],
        [0.087, 0.0],
        [0.095, 0.008],
        [0.1, 0.035],
        [0.099 + swell * 0.5, 0.07],
        [0.091 + swell, 0.105],
        [0.077, 0.134],
        [0.058, 0.154],
        [0.05, 0.164],
        [0.0, 0.164],
    ];
    if ask.merged {
        body = vec![
            [0.0, 0.0],
            [0.088, 0.0],
            [0.1, 0.035],
            [0.091, 0.105],
            [0.058, 0.154],
            [0.05, 0.164],
            [0.0, 0.164],
        ];
    }
    let lid = vec![
        [0.0, 0.162],
        [0.054, 0.162],
        [0.044, 0.173],
        [0.01, 0.178],
        [0.016, 0.187],
        [0.011, 0.194],
        [0.0, 0.196],
    ];
    let spout_path = Spine3D::cubic_bezier(
        [cx + 0.07, 0.035, cz],
        [cx + 0.13, 0.04, cz],
        [cx + 0.15, 0.1, cz],
        [0.139, 0.152, cz],
        if ask.merged { 5 } else { 8 },
    )
    .evaluate("village:kettle.spout")?;
    let spout = Geometry::sweep_tapered(
        circle(0.018, if ask.merged { 6 } else { 8 }),
        spout_path,
        0.55,
        0.0,
    );
    let pivot = 0.134;
    let ears = join([-1.0, 1.0].map(|side: f64| {
        let (z0, z1) = if side > 0.0 {
            (cz + 0.072, cz + 0.106)
        } else {
            (cz - 0.106, cz - 0.072)
        };
        super::rounded(
            [cx - 0.008, pivot - 0.012, z0],
            [cx + 0.008, pivot + 0.012, z1],
            0.003,
            1,
        )
    }));
    let reach = 0.1;
    let lie = Pose::at([cx, pivot, 0.0])
        .rotated(DQuat::from_rotation_z(35_f64.to_radians()))
        .compose(Pose::at([-cx, -pivot, 0.0]));
    let bail = Spine3D::arc_3pt(
        [cx, pivot, cz - reach],
        [cx, pivot + reach, cz],
        [cx, pivot, cz + reach],
        if ask.merged { 6 } else { 10 },
    );
    let bail = moved(
        shapes::rope(bail, 0.0035, if ask.merged { 4 } else { 5 }),
        lie,
    );
    let grip = moved(
        post(
            [cx, pivot + reach, cz - 0.04],
            [cx, pivot + reach, cz + 0.04],
            0.011,
            if ask.merged { 6 } else { 8 },
        ),
        lie,
    );
    let mut built = Built::default();
    built
        .fine
        .push(round("body", turned(body, n, [cx, 0.0, cz]), "copper"));
    built
        .fine
        .push(round("lid", turned(lid, n, [cx, 0.0, cz]), "copper"));
    built.fine.push(swept("spout", spout, "copper"));
    built.fine.push(boxed("ears", ears, "copper"));
    built.fine.push(swept("bail", bail, "copper"));
    built.fine.push(round("grip", grip, "furniture_inner"));
    built.middle.push(round(
        "kettle-light",
        join([
            turned(
                vec![
                    [0.0, 0.0],
                    [0.1, 0.0],
                    [0.1, 0.07],
                    [0.06, 0.15],
                    [0.0, 0.18],
                ],
                8,
                [cx, 0.0, cz],
            ),
            Geometry::sweep(circle(0.012, 5), [[cx + 0.06, 0.04, cz], [0.135, 0.15, cz]]),
        ]),
        "copper",
    ));
    built.coarse.push(boxed(
        "kettle-far",
        super::cube(
            [cx - 0.095, 0.0, cz - 0.095],
            [cx + 0.095, 0.17, cz + 0.095],
        ),
        "copper",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ cauldron

const CAULDRON_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "diameter",
        range: ParamRange::Float([0.30, 0.42]),
        doc: "across the belly, metres",
    },
    DETAIL,
];

const CAULDRON_STATES: &[StateSpec] = &[StateSpec {
    name: "contents",
    values: &["stew", "empty"],
    default: "stew",
}];

/// The cauldron's measures from its diameter: belly radius, pot height, the height of its
/// ears' middle and the radius its bail turns on.
fn cauldron_dims(ask: &Ask<'_>) -> (f64, f64, f64, f64) {
    let r = ask.float("diameter").clamp(0.30, 0.42) * 0.5;
    let h = 1.5 * r;
    let ears = CAULDRON_LEGS + h * 0.9;
    (r, h, ears, r + 0.012)
}

/// How far the pot stands on its legs.
const CAULDRON_LEGS: f64 = 0.07;

/// `village:cauldron`: a cast pot on three legs with a rolled lip, two ears and a bail to
/// hang it from the hearth's crane, stew in it or not.
fn cauldron() -> Made {
    Made {
        id: "village:cauldron",
        kind: "cauldron",
        class: ThingClass::furniture(),
        params: CAULDRON_PARAMS,
        states: CAULDRON_STATES,
        variants: 3,
        tags: &["vessel"],
        size: |ask| {
            let (r, _, ears, bail) = cauldron_dims(ask);
            [2.0 * (r + 0.025), ears + bail + 0.004, 2.0 * r]
        },
        build: cauldron_build,
        hook: Some(|ask| {
            let (r, _, ears, bail) = cauldron_dims(ask);
            [0.0, ears + bail - 0.004, r]
        }),
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "the pot's profile is drawn out point by point"
)]
fn cauldron_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let (r, h, ears_y, bail_r) = cauldron_dims(ask);
    let (cz, y0, wall) = (r, CAULDRON_LEGS, 0.008);
    let n = if ask.merged { 10 } else { 24 };
    let y = |t: f64| y0 + t * h;
    let neck = 0.86 * r;
    // The inside of the wall at height `t`, for the stew.
    let inside = [
        (0.10, 0.77 * r - 0.006),
        (0.30, 0.95 * r - wall),
        (0.52, r - wall),
        (0.75, 0.94 * r - wall),
        (0.94, neck - wall),
    ];
    let mut profile = vec![
        [0.0, y0],
        [0.45 * r, y0 + 0.005],
        [0.78 * r, y(0.10)],
        [0.96 * r, y(0.30)],
        [r, y(0.52)],
        [0.95 * r, y(0.75)],
        [neck, y(0.94)],
        [neck + 0.011, y(1.0) - 0.01],
        [neck + 0.009, y(1.0)],
        [neck - 0.004, y(1.0)],
    ];
    profile.extend(inside.iter().rev().map(|(t, ri)| [*ri, y(*t)]));
    profile.push([0.0, y0 + 0.012]);
    let mut built = Built::default();
    built.fine.push(
        round("pot", turned(profile, n, [0.0, 0.0, cz]), "cast_iron").collision(Collision::Hull),
    );
    if ask.state("contents") == "stew" {
        let level = y(1.0) - 0.05;
        let t = (level - y0) / h;
        let (ta, ra) = inside[3];
        let (tb, rb) = inside[4];
        let ri = ra + (rb - ra) * (t - ta) / (tb - ta);
        built.fine.push(round(
            "stew",
            Geometry::cylinder(ri + 0.002, 0.012, n).placed(Pose::at([0.0, level - 0.012, cz])),
            "stew",
        ));
    }
    let legs = join((0..3).map(|k| {
        let a = FRAC_PI_2 + TAU * f64::from(k) / 3.0;
        let at = |s: f64, y: f64| [s * r * a.cos(), y, cz + s * r * a.sin()];
        Geometry::sweep_tapered(
            circle(0.016, if ask.merged { 6 } else { 10 }),
            [at(0.3, y0 + 0.02), at(0.47, 0.004)],
            0.6,
            0.0,
        )
    }));
    built.fine.push(round("legs", legs, "cast_iron"));
    let ears = join([-1.0, 1.0].map(|side: f64| {
        let (x0, x1) = if side > 0.0 {
            (neck - 0.01, r + 0.025)
        } else {
            (-r - 0.025, -neck + 0.01)
        };
        super::rounded(
            [x0, ears_y - 0.018, cz - 0.016],
            [x1, ears_y + 0.018, cz + 0.016],
            0.005,
            2,
        )
    }));
    built.fine.push(boxed("ears", ears, "cast_iron"));
    let bail = Spine3D::arc_3pt(
        [-bail_r, ears_y, cz],
        [0.0, ears_y + bail_r, cz],
        [bail_r, ears_y, cz],
        ask.segs(16),
    );
    built.fine.push(swept(
        "bail",
        shapes::rope(bail, 0.004, if ask.merged { 5 } else { 8 }),
        "cast_iron",
    ));

    built.middle.push(round(
        "pot-light",
        join([
            turned(
                vec![
                    [0.0, y0],
                    [0.8 * r, y(0.1)],
                    [r, y(0.52)],
                    [neck, y(1.0)],
                    [neck - wall, y(1.0)],
                    [0.9 * r, y(0.5)],
                    [0.0, y0 + 0.02],
                ],
                12,
                [0.0, 0.0, cz],
            ),
            super::cube(
                [-r - 0.025, ears_y - 0.015, cz - 0.012],
                [r + 0.025, ears_y + 0.015, cz + 0.012],
            ),
            Geometry::cylinder(0.3 * r, y0, 6).placed(Pose::at([0.0, 0.0, cz])),
        ]),
        "cast_iron",
    ));
    built.coarse.push(round(
        "pot-far",
        Geometry::cylinder(r * 0.95, y(1.0), 8).placed(Pose::at([0.0, 0.0, cz])),
        "cast_iron",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ log basket

/// The log basket's oval: half-axes at the rim, and its height.
const BASKET: [f64; 3] = [0.268, 0.186, 0.36];

/// `village:log-basket`: an oval wicker basket with a rolled rim and side handles, holding
/// split logs laid in courses and heaped over its rim.
fn log_basket() -> Made {
    Made {
        id: "village:log-basket",
        kind: "log-basket",
        class: ThingClass::furniture(),
        params: IRONS_PARAMS,
        states: NO_STATES,
        variants: 3,
        tags: &[],
        size: |_| [0.58, 0.53, 0.40],
        build: log_basket_build,
        hook: None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn log_basket_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let [ra, rb, h] = BASKET;
    let cz = 0.2;
    let pts = if ask.merged { 12 } else { 24 };
    let station = |y: f64, s: f64, inset: f64| {
        LoftStation::at_y(
            y,
            Profile2D::polygon(
                ellipse([0.0, 0.0], [ra * s - inset, rb * s - inset], 0.0, pts)
                    .into_iter()
                    .map(|p| [p[0], p[2]]),
            ),
        )
    };
    let shape = [(0.0, 0.89), (0.3, 0.94), (0.7, 0.975), (1.0, 1.0)];
    let outer = Geometry::loft(shape.iter().map(|(t, s)| station(h * t, *s, 0.0)));
    let inner = Geometry::loft(
        [(0.07, 0.9), (0.3, 0.94), (0.7, 0.975), (1.03, 1.0)]
            .iter()
            .map(|(t, s)| station(h * t, *s, 0.009)),
    );
    let wall = outer.subtract(inner).placed(Pose::at([0.0, 0.0, cz]));
    let ring = |r: [f64; 2], y: f64, wire: f64, n: u32| {
        Geometry::sweep_curve_closed(
            Profile2D::circle(wire, n),
            Spine3D::polyline(ellipse([0.0, cz], r, y, pts)),
        )
    };
    let mut built = Built::default();
    built
        .fine
        .push(round("basket", wall, "wicker").collision(Collision::Bounds));
    let mut rims = vec![ring(
        [ra - 0.002, rb - 0.002],
        h,
        0.014,
        if ask.merged { 5 } else { 8 },
    )];
    if !ask.merged {
        rims.push(ring([ra * 0.89, rb * 0.89], 0.011, 0.01, 6));
    }
    for side in [-1.0, 1.0] {
        rims.push(shapes::rope(
            Spine3D::arc_3pt(
                [side * (ra - 0.012), h - 0.065, cz - 0.06],
                [side * 0.282, h - 0.02, cz],
                [side * (ra - 0.012), h - 0.065, cz + 0.06],
                ask.segs(10),
            ),
            0.008,
            if ask.merged { 4 } else { 6 },
        ));
    }
    built.fine.push(swept("rims", join(rims), "wicker"));

    // Logs laid along the basket in courses: three in the course under the rim, three in the
    // hollows over it, two heaped above the rim, and sometimes one more on top. Each is turned
    // on its own axis so the split faces fall every way, and yawed a little off square.
    let mut rng = ask.stream("logs");
    let mut wood = Vec::new();
    let mut bark = Vec::new();
    let mut far = Vec::new();
    let mut courses: Vec<(f64, f64, [f64; 2])> = Vec::new();
    for z in [-0.08, 0.0, 0.08] {
        courses.push((0.215, z, [0.28, 0.31]));
        courses.push((0.3, z + 0.004, [0.28, 0.3]));
    }
    for z in [-0.043, 0.043] {
        courses.push((0.392, z, [0.34, 0.4]));
    }
    if rng.unit() < 0.6 {
        courses.push((0.468, rng.range(-0.02, 0.02), [0.32, 0.38]));
    }
    for (y, z, long) in courses {
        let radius = rng.range(0.041, 0.046);
        let length = rng.range(long[0], long[1]);
        let [w, b] = shapes::split_log(length, radius, rng.range(1.8, 3.4), rng.next_u64());
        let turn = DQuat::from_rotation_y(FRAC_PI_2 + rng.range(-0.08, 0.08))
            * DQuat::from_rotation_z(rng.range(0.0, TAU));
        let middle = DVec3::new(rng.range(-0.015, 0.015), y, cz + z);
        let start = middle - turn * DVec3::new(0.0, 0.0, length * 0.5);
        let pose = Pose::at(start.to_array()).rotated(turn);
        // Merged, the course in the rim's shadow is left out; its draws are still made, so
        // the logs over it are the same logs.
        if ask.merged && y < 0.25 {
            continue;
        }
        wood.push(moved(w, pose));
        bark.push(moved(b, pose));
        let end = middle + turn * DVec3::new(0.0, 0.0, length * 0.5);
        far.push(post(start.to_array(), end.to_array(), radius * 0.8, 5));
    }
    built.fine.push(boxed("logs", join(wood), "weathered"));
    built.fine.push(boxed("bark", join(bark), "bark"));

    let light = Geometry::loft([(0.0, 0.89), (1.0, 1.0)].iter().map(|(t, s)| {
        LoftStation::at_y(
            h * t,
            Profile2D::polygon(
                ellipse([0.0, 0.0], [ra * s + 0.01, rb * s + 0.01], 0.0, 12)
                    .into_iter()
                    .map(|p| [p[0], p[2]]),
            ),
        )
    }))
    .placed(Pose::at([0.0, 0.0, cz]));
    built.middle.push(round("basket-light", light, "wicker"));
    built.middle.push(boxed("logs-light", join(far), "bark"));
    built.coarse.push(boxed(
        "basket-far",
        super::cube([-ra, 0.0, cz - rb], [ra, h, cz + rb]),
        "wicker",
    ));
    Ok(built)
}

// ------------------------------------------------------------------ candlestick

const CANDLESTICK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "metal",
        range: ParamRange::Choice(&["pewter", "iron"]),
        doc: "pewter, or blackened iron",
    },
    ParamSpec {
        name: "candle",
        range: ParamRange::Float([0.07, 0.10]),
        doc: "how much candle is left, metres",
    },
    DETAIL,
];

/// Where a candlestick's wick tops out: `fixtures::CANDLE_FLAME` stands 15 mm over it.
pub const WICK_TOP: [f64; 3] = [0.0, 0.268, 0.06];

/// `village:candlestick`: a turned stick with a stepped foot, three knops and a drip pan,
/// holding a tallow candle with drips run down it.
fn candlestick() -> Made {
    Made {
        id: "village:candlestick",
        kind: "candlestick",
        class: ThingClass::small(),
        params: CANDLESTICK_PARAMS,
        states: NO_STATES,
        variants: 4,
        tags: &["light"],
        size: |_| [0.12, 0.27, 0.12],
        build: candlestick_build,
        hook: None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn candlestick_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let slot = if ask.choice("metal") == "iron" {
        "cast_iron"
    } else {
        "pewter"
    };
    let candle = ask.float("candle").clamp(0.07, 0.10);
    let [_, wick_top, cz] = WICK_TOP;
    let top = wick_top - 0.009;
    let bottom = top - candle;
    let socket = bottom + 0.012;
    let pan = socket - 0.02;
    let base = 0.036;
    let knop = |y: f64, r: f64| [[0.0085, y - 0.008], [r, y], [0.0085, y + 0.008]];
    let mut profile = vec![
        [0.0, 0.0],
        [0.058, 0.0],
        [0.058, 0.006],
        [0.052, 0.01],
        [0.044, 0.014],
        [0.03, 0.02],
        [0.018, 0.028],
        [0.0095, base],
    ];
    if !ask.merged {
        let span = pan - base - 0.012;
        profile.extend(knop(base + span * 0.18, 0.015));
        profile.extend(knop(base + span * 0.55, 0.019));
        profile.extend(knop(base + span * 0.88, 0.013));
    }
    profile.extend([
        [0.011, pan - 0.005],
        [0.034, pan - 0.001],
        [0.036, pan + 0.004],
        [0.032, pan + 0.005],
        [0.03, pan + 0.002],
        [0.016, pan + 0.002],
        [0.015, socket],
        [0.0, socket],
    ]);
    let n = if ask.merged { 8 } else { 12 };
    let mut built = Built::default();
    built
        .fine
        .push(round("stick", turned(profile, n, [0.0, 0.0, cz]), slot));
    let mut rng = ask.stream("candle");
    let mut wax = vec![turned(
        vec![
            [0.0, bottom],
            [0.011, bottom],
            [0.011, top - 0.014],
            [0.0123, top - 0.01],
            [0.011, top - 0.006],
            [0.0105, top],
            [0.007, top - 0.001],
            [0.0, top - 0.002],
        ],
        if ask.merged { 8 } else { 12 },
        [0.0, 0.0, cz],
    )];
    if !ask.merged {
        let a = rng.range(0.0, TAU);
        let run = rng.range(0.018, 0.032);
        let at = |y: f64, r: f64| [r * a.cos(), y, cz + r * a.sin()];
        wax.push(Geometry::sweep_tapered(
            circle(0.0022, 6),
            [
                at(top - 0.001, 0.0106),
                at(top - run * 0.5, 0.0114),
                at(top - run, 0.0113),
            ],
            0.55,
            0.0,
        ));
    }
    built.fine.push(round("candle", join(wax), "tallow"));
    built.fine.push(round(
        "wick",
        post([0.0, top - 0.003, cz], [0.0, wick_top, cz], 0.0009, 5),
        "pitch",
    ));
    built.middle.push(round(
        "stick-light",
        turned(
            vec![
                [0.0, 0.0],
                [0.058, 0.0],
                [0.03, 0.02],
                [0.011, pan],
                [0.034, pan + 0.004],
                [0.0, socket],
            ],
            8,
            [0.0, 0.0, cz],
        ),
        slot,
    ));
    built.middle.push(round(
        "candle-light",
        Geometry::cylinder(0.011, top - bottom, 6).placed(Pose::at([0.0, bottom, cz])),
        "tallow",
    ));
    built.coarse.push(boxed(
        "candlestick-far",
        super::cube([-0.03, 0.0, cz - 0.03], [0.03, top, cz + 0.03]),
        slot,
    ));
    Ok(built)
}

// ------------------------------------------------------------------ lantern

const LANTERN_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "form",
        range: ParamRange::Choice(&["square", "round"]),
        doc: "a square lantern with horn panes, or a round one in a cage",
    },
    DETAIL,
];

const LANTERN_STATES: &[StateSpec] = &[StateSpec {
    name: "lit",
    values: &["0", "1"],
    default: "0",
}];

/// A lantern's height, base to ring.
const LANTERN_HEIGHT: f64 = 0.30;
/// How much a lantern of [`LANTERN_HEIGHT`] is scaled from the shapes' 0.24.
const LANTERN_SCALE: f64 = LANTERN_HEIGHT / 0.24;
/// Its width, across the roof's eaves.
const LANTERN_WIDTH: f64 = 0.142;

/// `village:lantern`: a square lantern with horn panes or a round one in a wire cage, a
/// candle in it and a ring to hang it by. Lit, its panes wear `lamp`; that is all lighting
/// changes, so a game swaps the unlit file for its lit twin.
fn lantern() -> Made {
    Made {
        id: "village:lantern",
        kind: "lantern",
        class: ThingClass::small(),
        params: LANTERN_PARAMS,
        states: LANTERN_STATES,
        variants: 3,
        tags: &["light"],
        size: |_| [LANTERN_WIDTH, LANTERN_HEIGHT, LANTERN_WIDTH],
        build: lantern_build,
        hook: Some(|_| {
            // The inside of the ring's top: what rests on a hook.
            let s = LANTERN_SCALE;
            [0.0, (0.236 - 0.0025) * s, LANTERN_WIDTH * 0.5]
        }),
    }
}

#[allow(clippy::too_many_lines, reason = "two forms at two details")]
fn lantern_build(ask: &Ask<'_>) -> Result<Built, ValidationError> {
    let lit = ask.state("lit") == "1";
    let panes = if lit { "lamp" } else { "horn" };
    let s = LANTERN_SCALE;
    let cz = LANTERN_WIDTH * 0.5;
    let at = Pose::at([0.0, 0.0, cz]);
    let (base, cap, roof) = (0.018 * s, 0.168 * s, 0.212 * s);
    let made = shapes::lantern(LANTERN_HEIGHT, lit);
    let shape = |id: &str| {
        made.iter()
            .find(|(name, _, _)| name == id)
            .map(|(_, geometry, _)| moved(geometry.clone(), at))
    };
    let mut built = Built::default();
    let element = |id: &str, geometry: Geometry, slot: &str| {
        if slot == panes || id == "ring" {
            Element::new(id, geometry, slot)
        } else {
            boxed(id, geometry, slot)
        }
    };
    let square = ask.choice("form") != "round";
    if square && !ask.merged {
        for (id, geometry, slot) in &made {
            built
                .fine
                .push(element(id, moved(geometry.clone(), at), slot));
        }
    } else if square {
        // Merged: the posts as plain bars, the roof unvented, no candle and no pins.
        let half = 0.065;
        let corner = half - 0.006 - 0.004;
        for id in ["base", "cap", "panes"] {
            if let Some(geometry) = shape(id) {
                let slot = if id == "panes" { panes } else { "cast_iron" };
                built.fine.push(element(id, geometry, slot));
            }
        }
        built.fine.push(boxed(
            "posts",
            join(
                [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| {
                    super::cube(
                        [x * corner - 0.006, base, cz + z * corner - 0.006],
                        [x * corner + 0.006, cap, cz + z * corner + 0.006],
                    )
                }),
            ),
            "cast_iron",
        ));
        let (eave, over, peak) = (cap + 0.012 * s, half + 0.006, 0.012);
        built.fine.push(boxed(
            "top",
            Geometry::hull([
                [-over, eave, cz - over],
                [over, eave, cz - over],
                [over, eave, cz + over],
                [-over, eave, cz + over],
                [-peak, roof, cz - peak],
                [peak, roof, cz - peak],
                [peak, roof, cz + peak],
                [-peak, roof, cz + peak],
            ]),
            "cast_iron",
        ));
        built.fine.push(lantern_ring(cz, 4));
    } else {
        let n = ask.segs(14);
        let r = 0.064;
        built.fine.push(round(
            "base",
            turned(
                vec![
                    [0.0, 0.0],
                    [0.068, 0.0],
                    [0.068, 0.009],
                    [0.064, base],
                    [0.0, base],
                ],
                n,
                [0.0, 0.0, cz],
            ),
            "cast_iron",
        ));
        built.fine.push(Element::new(
            "panes",
            turned(
                vec![
                    [r - 0.0055, base],
                    [r - 0.0035, base],
                    [r - 0.0035, cap],
                    [r - 0.0055, cap],
                ],
                n,
                [0.0, 0.0, cz],
            ),
            panes,
        ));
        let bars = if ask.merged { 4 } else { 6 };
        built.fine.push(boxed(
            "cage",
            join((0..bars).map(|k| {
                let a = TAU * f64::from(k) / f64::from(bars) + PI / 6.0;
                let (x, z) = (r * a.cos(), cz + r * a.sin());
                post([x, base - 0.002, z], [x, cap + 0.002, z], 0.0035, 6)
            })),
            "cast_iron",
        ));
        let eave = cap + 0.012 * s;
        let mut top = vec![turned(
            vec![
                [r - 0.012, cap],
                [r + 0.003, cap],
                [r + 0.003, eave],
                [r - 0.012, eave],
            ],
            n,
            [0.0, 0.0, cz],
        )];
        let cone = turned(
            vec![
                [0.0, eave],
                [0.071, eave],
                [0.071, eave + 0.005],
                [0.013, roof],
                [0.0, roof],
            ],
            n,
            [0.0, 0.0, cz],
        );
        top.push(if ask.merged {
            cone
        } else {
            cone.subtract(join((0..4).map(|k| {
                let turn = FRAC_PI_2 * f64::from(k);
                Geometry::cuboid([0.03, 0.006, 0.03]).placed(
                    Pose::at([0.0, 0.0, cz])
                        .rotated(DQuat::from_rotation_y(turn))
                        .compose(Pose::at([-0.015, eave + (roof - eave) * 0.3, 0.032])),
                )
            })))
        });
        built.fine.push(round("top", join(top), "cast_iron"));
        if ask.merged {
            built.fine.push(lantern_ring(cz, 4));
        } else {
            for id in ["ring", "candle"] {
                if let Some(geometry) = shape(id) {
                    let slot = if id == "candle" {
                        "tallow"
                    } else {
                        "cast_iron"
                    };
                    built.fine.push(element(id, geometry, slot));
                }
            }
        }
    }
    // Level 1: an iron frame, the panes in their slot, a roof; level 2, the panes alone.
    let half = 0.066;
    built.middle.push(boxed(
        "frame-light",
        join([
            super::cube([-half, 0.0, cz - half], [half, base, cz + half]),
            super::cube([-half, cap, cz - half], [half, cap + 0.012 * s, cz + half]),
            Geometry::hull([
                [-0.07, cap + 0.012 * s, cz - 0.07],
                [0.07, cap + 0.012 * s, cz - 0.07],
                [0.07, cap + 0.012 * s, cz + 0.07],
                [-0.07, cap + 0.012 * s, cz + 0.07],
                [0.0, LANTERN_HEIGHT - 0.012, cz],
            ]),
        ]),
        "cast_iron",
    ));
    built.middle.push(Element::new(
        "panes-light",
        super::cube(
            [-half + 0.004, base, cz - half + 0.004],
            [half - 0.004, cap, cz + half - 0.004],
        ),
        panes,
    ));
    built.coarse.push(Element::new(
        "lantern-far",
        super::cube([-half, 0.0, cz - half], [half, roof, cz + half]),
        panes,
    ));
    Ok(built)
}

/// The lantern's ring at `n` sides of wire: the shapes' ring with fewer facets.
fn lantern_ring(cz: f64, n: u32) -> Element {
    let s = LANTERN_SCALE;
    let (ring, ring_at) = (0.012 * s, 0.224 * s);
    let points: Vec<[f64; 3]> = (0..8)
        .map(|k| {
            let a = FRAC_PI_2 + TAU * f64::from(k) / 8.0;
            [ring * a.cos(), ring_at + ring * a.sin(), cz]
        })
        .collect();
    Element::new(
        "ring",
        Geometry::sweep_curve_closed(Profile2D::circle(0.0025 * s, n), Spine3D::polyline(points)),
        "cast_iron",
    )
}
