//! The yard: wells, troughs, handcarts, woodpiles, chopping blocks, bales, hives, scarecrows,
//! garden beds and stepping stones.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].
//!
//! A yard thing is drawn where it is built and then moved so its footprint's back edge is at
//! the origin. Its extents are worked out from the solids whose bounds are known exactly
//! (revolves of a multiple of four segments, boxes, hulls, lofts through known stations), so
//! the footprint is the thing's, and clutter whose bounds are not known (a rolled log, a
//! leaning axe) is kept inside them. Every family takes `detail = full | merged`, and reads
//! `merged` only when it is set: a seed alone draws the full thing.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    clippy::too_many_lines,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals; a family is drawn in one place"
)]

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Axis, Collision, Element, FaceSlots, Geometry, GridBack, Joint, LoftStation, Part, PartBuilder,
    Pose, Profile2D, Socket, SocketSurface, Spine3D, UvMode, UvTransform, ValidationError,
};
use ashlar_cloth::{Collider, HangSpec, Hold, Weight, hang};
use ashlar_things::{
    Family, ParamRange, ParamSpec, SplitMix64, StateSpec, Thing, ThingClass, ThingRequest, Value,
};

use super::shapes;
use super::{Params, coarse, cube, fine, meta, middle, rounded};

/// Every family of this file.
#[must_use]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        Arc::new(Well::new()),
        Arc::new(Trough::new()),
        Arc::new(Handcart::new()),
        Arc::new(Woodpile::new()),
        Arc::new(ChoppingBlock::new()),
        Arc::new(HayBale::new()),
        Arc::new(Beehive::new()),
        Arc::new(Scarecrow::new()),
        Arc::new(GardenBed::new()),
        Arc::new(SteppingStone::new()),
    ]
}

/// Each slot this file's families wear, and the showcase material it is bound to.
pub const SLOTS: &[(&str, &str)] = &[
    ("weathered", "showcase:weathered-oak"),
    ("drystone", "showcase:drystone"),
    ("dressed_stone", "library:dressed-stone"),
    ("still_water", "showcase:still-water"),
    ("recess", "library:dark-recess"),
    ("roof_tiles", "library:clay-roof-tiles"),
    ("rope", "showcase:hemp-rope"),
    ("bark", "library:tree-bark"),
    ("straw", "showcase:straw"),
    ("twine", "showcase:twine"),
    ("skep", "showcase:skep"),
    ("soil", "showcase:garden-soil"),
    ("leaf", "showcase:leaf"),
    ("cloak", "showcase:cloak-wool"),
    ("sacking", "showcase:sacking"),
];

// ---------------------------------------------------------------------------------------------
// What the outdoor families share.
// ---------------------------------------------------------------------------------------------

/// `detail = full | merged`: every populate family takes it.
pub(crate) const DETAIL: ParamSpec = ParamSpec {
    name: "detail",
    range: ParamRange::Choice(&["full", "merged"]),
    doc: "full for a loose thing; merged halves its segments and drops what no one sees",
};

/// Whether the request asks for the merged detail. A seed alone draws the full thing.
pub(crate) fn is_merged(request: &ThingRequest) -> bool {
    request.params.get("detail").and_then(Value::choice) == Some("merged")
}

/// `full` or `merged` segment counts.
pub(crate) fn seg(merged: bool, full: u32) -> u32 {
    if merged { (full / 2).max(8) } else { full }
}

/// A quarter turn about +Y by `a`.
pub(crate) fn rot_y(a: f64) -> DQuat {
    DQuat::from_rotation_y(a)
}

/// A turn about +X by `a`.
pub(crate) fn rot_x(a: f64) -> DQuat {
    DQuat::from_rotation_x(a)
}

/// A turn about +Z by `a`.
pub(crate) fn rot_z(a: f64) -> DQuat {
    DQuat::from_rotation_z(a)
}

/// The turn that lays a thing's +Y along +X: a revolve or a cylinder on its side, its axis
/// along X.
pub(crate) fn y_to_x() -> DQuat {
    DQuat::from_rotation_z(-FRAC_PI_2)
}

/// The turn that lays +Y along +Z.
pub(crate) fn y_to_z() -> DQuat {
    DQuat::from_rotation_x(FRAC_PI_2)
}

/// `geometry` moved by `pose` after its own placement.
pub(crate) fn moved(geometry: Geometry, pose: Pose) -> Geometry {
    let own = geometry.pose;
    geometry.placed(pose.compose(own))
}

/// `part` moved by `by`: every element, socket and joint.
pub(crate) fn shifted(mut part: Part, by: DVec3) -> Part {
    let t = Pose::at(by.to_array());
    for element in &mut part.elements {
        element.geometry = moved(element.geometry.clone(), t);
    }
    for socket in &mut part.sockets {
        socket.pose = t.compose(socket.pose);
    }
    for joint in &mut part.joints {
        joint.frame = t.compose(joint.frame);
    }
    part
}

/// A hung cloth's grid with every `step`th row and column kept, its borders always: a merged
/// thing's cloth, the same drape in fewer cells, never past the full one.
pub(crate) fn coarse_cloth(draped: &ashlar_cloth::Draped, step: usize) -> Geometry {
    let keep = |n: usize| -> Vec<usize> {
        let mut kept: Vec<usize> = (0..n).step_by(step.max(1)).collect();
        if kept.last() != Some(&(n - 1)) {
            kept.push(n - 1);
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
    Geometry::grid(
        points,
        u32::try_from(columns.len()).unwrap_or(2),
        GridBack::Thickness(draped.thickness),
    )
    .with_grid_uvs(uvs)
}

/// The union of `solids`, or the one solid alone: a union needs two.
///
/// # Panics
///
/// With no solid at all.
pub(crate) fn join(solids: impl IntoIterator<Item = Geometry>) -> Geometry {
    let mut solids: Vec<Geometry> = solids.into_iter().collect();
    if solids.len() == 1 {
        return solids.pop().expect("one solid");
    }
    Geometry::union_all(solids)
}

/// A round member from `a` to `b`: a loft of two circles of `r0` and `r1`.
pub(crate) fn pole(a: [f64; 3], b: [f64; 3], r0: f64, r1: f64, sides: u32) -> Geometry {
    let along = (DVec3::from_array(b) - DVec3::from_array(a)).normalize_or(DVec3::Y);
    let hint = if along.y.abs() > 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    Geometry::loft([
        LoftStation::frame(a, along.to_array(), hint, Profile2D::circle(r0, sides)),
        LoftStation::frame(b, along.to_array(), hint, Profile2D::circle(r1, sides)),
    ])
}

/// A member of any section along stations: each `(point, half-size [across, up])` an
/// ellipse with its second axis toward `up`.
pub(crate) fn lofted(stations: &[([f64; 3], [f64; 2])], up: [f64; 3], sides: u32) -> Geometry {
    let n = stations.len();
    Geometry::loft((0..n).map(|k| {
        let p = DVec3::from_array(stations[k].0);
        let forward = if k + 1 < n {
            DVec3::from_array(stations[k + 1].0) - p
        } else {
            p - DVec3::from_array(stations[k - 1].0)
        };
        let forward = if k > 0 && k + 1 < n {
            (DVec3::from_array(stations[k + 1].0) - DVec3::from_array(stations[k - 1].0))
                .normalize_or(forward)
        } else {
            forward.normalize_or(DVec3::Y)
        };
        LoftStation::frame(
            stations[k].0,
            forward.to_array(),
            up,
            Profile2D::ellipse(stations[k].1, sides),
        )
    }))
}

/// A revolve of a meridian `[r, y]` laid on its side along X, centred on `at`.
pub(crate) fn turned_x(profile: Vec<[f64; 2]>, segments: u32, at: [f64; 3]) -> Geometry {
    Geometry::revolve(profile, segments).placed(Pose::at(at).rotated(y_to_x()))
}

/// Bounds known exactly, or kept conservatively: what a footprint is worked out from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Extent {
    /// The least corner.
    pub lo: DVec3,
    /// The greatest.
    pub hi: DVec3,
}

impl Extent {
    /// Nothing yet.
    pub(crate) fn new() -> Self {
        Self {
            lo: DVec3::splat(f64::INFINITY),
            hi: DVec3::splat(f64::NEG_INFINITY),
        }
    }

    /// Take in a point.
    pub(crate) fn add(&mut self, p: [f64; 3]) {
        let p = DVec3::from_array(p);
        self.lo = self.lo.min(p);
        self.hi = self.hi.max(p);
    }

    /// Take in a box.
    pub(crate) fn add_box(&mut self, min: [f64; 3], max: [f64; 3]) {
        self.add(min);
        self.add(max);
    }

    /// Whether `other` lies inside, to `slack` metres in plan.
    pub(crate) fn holds_plan(&self, lo: DVec3, hi: DVec3, slack: f64) -> bool {
        lo.x >= self.lo.x - slack
            && lo.z >= self.lo.z - slack
            && hi.x <= self.hi.x + slack
            && hi.z <= self.hi.z + slack
    }

    /// The shift that puts the extent's back edge middle on the origin, at its base.
    pub(crate) fn shift(&self) -> DVec3 {
        DVec3::new(-(self.lo.x + self.hi.x) * 0.5, -self.lo.y, -self.lo.z)
    }

    /// `[across, up, deep]`.
    pub(crate) fn size(&self) -> [f64; 3] {
        let d = self.hi - self.lo;
        [d.x, d.y, d.z]
    }
}

/// The metadata bounds of a footprint.
pub(crate) fn bounds_of(size: [f64; 3]) -> [[f64; 3]; 2] {
    [
        [-size[0] * 0.5, 0.0, 0.0],
        [size[0] * 0.5, size[1], size[2]],
    ]
}

/// A made thing: `part` built, moved by `extent`'s shift, with its metadata.
pub(crate) fn finish(
    family: &dyn Family,
    part: PartBuilder,
    extent: &Extent,
    tags: &[&str],
    holds: &[&str],
    request: &ThingRequest,
) -> Result<Thing, ValidationError> {
    let part = shifted(part.build()?, extent.shift());
    Ok(Thing {
        part,
        meta: meta(family, tags, bounds_of(extent.size()), holds, request),
    })
}

/// The states of a family that has one: name, values, default.
macro_rules! states {
    ($name:literal, [$($value:literal),+], $default:literal) => {
        &[StateSpec {
            name: $name,
            values: &[$($value),+],
            default: $default,
        }]
    };
}
pub(crate) use states;

/// A float drawn in `[lo, hi]`.
fn between(rng: &mut SplitMix64, lo: f64, hi: f64) -> f64 {
    rng.range(lo, hi)
}

/// An index below `n`.
fn below(rng: &mut SplitMix64, n: u64) -> u64 {
    rng.next_u64() % n.max(1)
}

/// A family's id, kind, class and words.
macro_rules! family_basics {
    ($id:literal, $kind:literal, $params:expr, $states:expr, $variants:literal) => {
        fn id(&self) -> &str {
            $id
        }
        fn kind(&self) -> &str {
            $kind
        }
        fn class(&self) -> &ThingClass {
            &self.class
        }
        fn params(&self) -> &[ParamSpec] {
            $params
        }
        fn states(&self) -> &[StateSpec] {
            $states
        }
        fn variants(&self) -> u32 {
            $variants
        }
    };
}
pub(crate) use family_basics;

/// A family struct with its class.
macro_rules! family_struct {
    ($(#[$doc:meta])* $name:ident, $class:expr) => {
        $(#[$doc])*
        pub struct $name {
            class: ThingClass,
        }
        impl $name {
            /// The family.
            #[must_use]
            pub fn new() -> Self {
                Self { class: $class }
            }
        }
        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
    };
}
pub(crate) use family_struct;

// ---------------------------------------------------------------------------------------------
// The well.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:well`: a drystone ring with a cope of dressed stones, two posts carrying a
    /// windlass and a gabled roof, and a bucket hung on the rope.
    Well,
    ThingClass::furniture()
);

const WELL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "roof",
        range: ParamRange::Choice(&["tiled", "boarded"]),
        doc: "clay tiles over the boards, or the boards alone",
    },
    DETAIL,
];

const WELL_STATES: &[StateSpec] = states!("bucket", ["up", "down"], "up");

/// The ring's radii and height.
const RING: [f64; 3] = [0.55, 0.75, 0.85];
/// The cope's inner and outer radius and its height.
const COPE: [f64; 3] = [0.47, 0.83, 0.12];
/// Where the windlass turns: its height.
const DRUM_Y: f64 = 1.5;
/// The posts' centres on X.
const WELL_POST_X: f64 = 0.70;
/// How far the crank's grip reaches on +X.
const GRIP_END: f64 = 0.91;

/// A bucket hung by its bail: staves, two hoops, ears and an upright bail, standing on its
/// base at the origin. Its bail's top is at the answer's height.
fn hung_bucket(merged: bool, seed: u64) -> (Vec<(String, Geometry, &'static str)>, f64) {
    let mut rng = SplitMix64::new(seed ^ ashlar_things::fnv1a("well-bucket"));
    let (height, rt, rb, wall) = (0.26, 0.14, 0.115, 0.012);
    let inner = |y: f64| rb + (rt - rb) * y / height - wall;
    let profile = vec![
        [0.0, 0.018],
        [inner(0.018), 0.018],
        [inner(0.0), 0.0],
        [rb, 0.0],
        [rt, height],
        [rt - wall, height],
        [inner(0.034), 0.034],
        [0.0, 0.034],
    ];
    let mut out = vec![(
        "bucket-staves".to_owned(),
        shapes::staved(&profile, 12, !merged),
        "weathered",
    )];
    let hoops: Vec<Geometry> = [0.2, 0.8]
        .into_iter()
        .map(|share| {
            shapes::hoop(
                &profile,
                height * share + rng.range(-0.004, 0.004),
                0.02,
                0.0025,
                12,
            )
        })
        .collect();
    let pivot = height - 0.04;
    let r = shapes::outer_radius(&profile, pivot);
    let ears = [1.0, -1.0].map(|side: f64| {
        let x0 = if side > 0.0 { r - 0.004 } else { -r - 0.008 };
        Geometry::rounded_box([0.012, 0.034, 0.024], 0.003, 1).placed(Pose::at([
            x0,
            pivot - 0.017,
            -0.012,
        ]))
    });
    let reach = r + 0.008;
    let bail = shapes::rope(
        Spine3D::arc_3pt(
            [-reach, pivot, 0.0],
            [0.0, pivot + reach, 0.0],
            [reach, pivot, 0.0],
            if merged { 6 } else { 10 },
        ),
        0.0035,
        6,
    );
    out.push((
        "bucket-iron".to_owned(),
        join(hoops.into_iter().chain(ears).chain([bail])),
        "iron",
    ));
    (out, pivot + reach)
}

impl Family for Well {
    family_basics!("village:well", "well", WELL_PARAMS, WELL_STATES, 2);

    fn footprint(&self, _request: &ThingRequest) -> [f64; 3] {
        Self::extent().size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, WELL_PARAMS, self.id())?;
        request.check_states(WELL_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let mut rng = request.stream("stones");
        let round = seg(merged, 32);
        let [ri, ro, rh] = RING;
        let [ci, co, ch] = COPE;
        let mut part = Part::builder("village:well");

        // The ring: a drystone annulus, its shaft lined dark from a third of the way down and
        // water at the bottom of what shows.
        let ring = Geometry::revolve(vec![[ri, 0.0], [ro, 0.0], [ro, rh], [ri, rh]], round);
        part = part.element(fine(
            Element::new("ring", ring, "drystone")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .collision(Collision::Hull),
            class,
        ));
        let liner = Geometry::revolve(
            vec![
                [ri - 0.02, 0.04],
                [ri + 0.002, 0.04],
                [ri + 0.002, rh - 0.3],
                [ri - 0.02, rh - 0.3],
            ],
            round,
        );
        part = part.element(Element::new("shaft", liner, "recess").uv(UvMode::Box));
        let water = Geometry::cylinder(ri - 0.015, 0.03, round).placed(Pose::at([0.0, 0.05, 0.0]));
        part = part.element(Element::new("water", water, "still_water").uv(UvMode::Box));

        // The cope: sixteen dressed stones laid radially, each a little proud or sunk and
        // turned; the four on the axes square, so the footprint is theirs.
        let stones: Vec<Geometry> = (0..16_u32)
            .map(|k| {
                let a = TAU * f64::from(k) / 16.0;
                let on_axis = k % 4 == 0;
                let turn = if on_axis { 0.0 } else { rng.range(-0.04, 0.04) };
                let rise = rng.range(-0.006, 0.0);
                let width = 0.25 + rng.range(-0.015, 0.015);
                Geometry::rounded_box(
                    [co - ci, ch + rise, width],
                    0.018,
                    if merged { 1 } else { 2 },
                )
                .placed(
                    Pose::at([0.0, rh - 0.004, 0.0])
                        .rotated(rot_y(a + turn))
                        .compose(Pose::at([ci, 0.0, -width * 0.5])),
                )
            })
            .collect();
        part = part.element(fine(
            Element::new("cope", join(stones), "dressed_stone").uv(UvMode::Box),
            class,
        ));

        // The posts, set on the cope, and the tie beam over them.
        let post_top = 2.02;
        let cope_top = rh + ch - 0.006;
        let posts: Vec<Geometry> = [-WELL_POST_X, WELL_POST_X]
            .into_iter()
            .map(|x| {
                rounded(
                    [x - 0.06, cope_top - 0.02, -0.06],
                    [x + 0.06, post_top, 0.06],
                    0.008,
                    2,
                )
            })
            .collect();
        part = part.element(fine(
            upright(Element::new("posts", join(posts.clone()), "weathered"))
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
            class,
        ));
        let beam = rounded(
            [-0.78, post_top - 0.02, -0.055],
            [0.78, post_top + 0.07, 0.055],
            0.008,
            2,
        );
        // Rafters from the beam's ends out to the eaves, two a post.
        let slope = (0.3_f64).atan2(0.6);
        let rafters: Vec<Geometry> = [-WELL_POST_X, WELL_POST_X]
            .into_iter()
            .flat_map(|x| {
                [1.0, -1.0].map(|side: f64| {
                    Geometry::rounded_box([0.06, 0.06, 0.64], 0.006, 1).placed(
                        Pose::at([x - 0.03, post_top + 0.29, 0.0])
                            .rotated(rot_y(if side > 0.0 { 0.0 } else { PI }) * rot_x(slope))
                            .compose(Pose::at([if side > 0.0 { 0.0 } else { -0.06 }, -0.06, 0.0])),
                    )
                })
            })
            .collect();
        part = part.element(fine(
            Element::new(
                "frame",
                join(std::iter::once(beam).chain(rafters)),
                "weathered",
            )
            .uv(UvMode::Box),
            class,
        ));

        // The roof: two slopes of boards, tiles over them unless boarded, and a ridge board
        // whose top is the well's.
        let tiled = params.choice("roof") == "tiled";
        let board_len = 0.69;
        let slope_pose = |side: f64, lift: f64| {
            let (x0, turn) = if side > 0.0 { (-0.8, 0.0) } else { (0.8, PI) };
            Pose::at([x0, 2.30, 0.0])
                .rotated(rot_y(turn) * rot_x(slope))
                .compose(Pose::at([0.0, lift, 0.0]))
        };
        let count = if merged { 1 } else { 3 };
        let boards: Vec<Geometry> = [1.0, -1.0]
            .into_iter()
            .flat_map(|side| {
                (0..count).map(move |k| {
                    let z0 = f64::from(k) * board_len / f64::from(count);
                    Geometry::rounded_box(
                        [1.6, 0.028, board_len / f64::from(count) - 0.004],
                        0.004,
                        1,
                    )
                    .placed(slope_pose(side, 0.0).compose(Pose::at([0.0, 0.0, z0])))
                })
            })
            .collect();
        part = part.element(fine(
            Element::new("roof-boards", join(boards), "weathered").uv(UvMode::Box),
            class,
        ));
        if tiled {
            let tiles: Vec<Geometry> = [1.0, -1.0]
                .into_iter()
                .map(|side| {
                    Geometry::rounded_box([1.6, 0.024, board_len + 0.01], 0.006, 1)
                        .placed(slope_pose(side, 0.028))
                })
                .collect();
            part = part.element(fine(
                Element::new("tiles", join(tiles), "roof_tiles"),
                class,
            ));
        }
        // A millimetre in from the gables, so its ends do not share the tiles' plane.
        let ridge = rounded([-0.799, 2.33, -0.05], [0.799, 2.4, 0.05], 0.008, 2);
        part = part.element(fine(
            Element::new("ridge", ridge, "weathered").uv(UvMode::Box),
            class,
        ));

        // The windlass: the drum, its axle and crank on the crank's hinge; the rope's coil
        // round it, and the rope down to the bucket.
        let drum = turned_x(
            vec![[0.0, -0.6], [0.09, -0.6], [0.09, 0.6], [0.0, 0.6]],
            seg(merged, 24),
            [0.0, DRUM_Y, 0.0],
        );
        let axle = turned_x(
            vec![[0.0, -0.8], [0.02, -0.8], [0.02, 0.8], [0.0, 0.8]],
            12,
            [0.0, DRUM_Y, 0.0],
        );
        let arm = rounded(
            [0.78, DRUM_Y - 0.27, -0.025],
            [0.80, DRUM_Y + 0.025, 0.025],
            0.003,
            1,
        );
        let grip = turned_x(
            vec![
                [0.0, 0.0],
                [0.016, 0.0],
                [0.019, 0.06],
                [0.015, GRIP_END - 0.795],
                [0.0, GRIP_END - 0.795],
            ],
            12,
            [0.795, DRUM_Y - 0.25, 0.0],
        );
        part = part
            .joint(Joint::hinge(
                "crank",
                Pose::at([0.0, DRUM_Y, 0.0]),
                Axis::X,
                [0.0, TAU],
            ))
            .element(
                Element::new("drum", drum, "weathered")
                    .uv(UvMode::Box)
                    .on_joint("crank"),
            )
            .element(
                Element::new("crank-iron", axle.union(arm), "iron")
                    .uv(UvMode::Box)
                    .on_joint("crank"),
            )
            .element(
                Element::new("crank-grip", grip, "weathered")
                    .uv(UvMode::Box)
                    .on_joint("crank"),
            );
        let turns = if merged { 4.0 } else { 5.0 };
        let coil = shapes::rope(
            Spine3D::helix(0.10, 0.4, turns, if merged { 32 } else { 80 }),
            0.01,
            if merged { 5 } else { 8 },
        )
        .placed(Pose::at([-0.2, DRUM_Y, 0.0]).rotated(y_to_x()));
        let down = request.state_of(WELL_STATES, "bucket") == "down";
        let (bucket, bail_top) = hung_bucket(merged, request.seed);
        let bucket_base = 1.0 - bail_top;
        let rope_end = if down { 0.25 } else { 1.0 };
        let fall = pole([0.2, DRUM_Y, 0.1], [0.2, rope_end, 0.1], 0.009, 0.009, 6);
        part = part.element(fine(intrinsic_rope("rope", coil.union(fall)), class));
        if !down {
            for (id, geometry, slot) in bucket {
                let geometry = moved(geometry, Pose::at([0.2, bucket_base, 0.1]));
                let uv = if slot == "iron" {
                    UvMode::Box
                } else {
                    UvMode::Cylindrical { axis: Axis::Y }
                };
                part = part.element(fine(Element::new(id, geometry, slot).uv(uv), class));
            }
        }

        // Level 1: the ring and cope as one revolve, the posts and beam as boxes, the roof's
        // two slopes and the bucket as a cylinder.
        let body = |segments: u32| {
            Geometry::revolve(
                vec![
                    [ri, 0.0],
                    [ro, 0.0],
                    [ro, rh],
                    [co, rh],
                    [co, rh + ch],
                    [ci, rh + ch],
                    [ci, rh],
                    [ri, rh],
                ],
                segments,
            )
        };
        part = part.element(middle(
            Element::new("ring-light", body(16), "drystone")
                .uv(UvMode::Cylindrical { axis: Axis::Y }),
            class,
        ));
        let light_frame = [-WELL_POST_X, WELL_POST_X].map(|x| {
            cube(
                [x - 0.06, cope_top - 0.02, -0.06],
                [x + 0.06, post_top, 0.06],
            )
        });
        part = part.element(middle(
            Element::new(
                "frame-light",
                join(
                    light_frame
                        .into_iter()
                        .chain([cube([-0.78, post_top - 0.02, -0.055], [0.78, 2.4, 0.055])]),
                ),
                "weathered",
            )
            .uv(UvMode::Box),
            class,
        ));
        let light_roof: Vec<Geometry> = [1.0, -1.0]
            .into_iter()
            .map(|side| Geometry::cuboid([1.6, 0.05, board_len]).placed(slope_pose(side, 0.0)))
            .collect();
        part = part.element(middle(
            Element::new(
                "roof-light",
                join(light_roof),
                if tiled { "roof_tiles" } else { "weathered" },
            ),
            class,
        ));
        if !down {
            part = part.element(middle(
                Element::new(
                    "bucket-light",
                    Geometry::cylinder(0.13, 0.26, 8).placed(Pose::at([0.2, bucket_base, 0.1])),
                    "weathered",
                ),
                class,
            ));
        }
        // Level 2: the body, the posts and the roof's prism.
        part = part
            .element(coarse(
                Element::new("ring-far", body(8), "drystone")
                    .uv(UvMode::Cylindrical { axis: Axis::Y }),
                class,
            ))
            .element(coarse(
                Element::new(
                    "frame-far",
                    join(
                        [-WELL_POST_X, WELL_POST_X].map(|x| {
                            cube([x - 0.06, cope_top - 0.02, -0.06], [x + 0.06, 2.05, 0.06])
                        }),
                    ),
                    "weathered",
                ),
                class,
            ))
            .element(coarse(
                Element::new(
                    "roof-far",
                    Geometry::hull([
                        [-0.8, 1.98, -0.62],
                        [0.8, 1.98, -0.62],
                        [-0.8, 1.98, 0.62],
                        [0.8, 1.98, 0.62],
                        [-0.8, 2.4, 0.0],
                        [0.8, 2.4, 0.0],
                    ]),
                    if tiled { "roof_tiles" } else { "weathered" },
                ),
                class,
            ));
        finish(
            self,
            part,
            &Self::extent(),
            &["well", "stone"],
            &[],
            request,
        )
    }
}

impl Well {
    /// The well's extents about the ring's axis: the cope round it, the crank's grip on +X and
    /// the ridge on top.
    fn extent() -> Extent {
        let mut e = Extent::new();
        e.add_box([-COPE[1], 0.0, -COPE[1]], [GRIP_END, 2.4, COPE[1]]);
        e
    }
}

/// A post's grain runs up it: a box-mapped element's grain turned a quarter.
pub(crate) fn upright(element: Element) -> Element {
    element
        .uv(UvMode::Box)
        .uv_transform(UvTransform::IDENTITY.rotated(90.0))
}

/// A rope or twine element, mapped along its length.
pub(crate) fn intrinsic_rope(id: &str, geometry: Geometry) -> Element {
    Element::new(id, geometry, "rope").uv(UvMode::Intrinsic)
}

// ---------------------------------------------------------------------------------------------
// The trough.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:trough`: a hollowed log with its bark on, or a dressed stone trough, with
    /// water in it.
    Trough,
    ThingClass::furniture()
);

const TROUGH_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "form",
        range: ParamRange::Choice(&["log", "stone"]),
        doc: "a hollowed log or a dressed stone trough",
    },
    ParamSpec {
        name: "length",
        range: ParamRange::Float([1.4, 2.0]),
        doc: "a log trough's length, metres",
    },
    DETAIL,
];

const TROUGH_STATES: &[StateSpec] = states!("water", ["full", "low", "empty"], "full");

/// The sides round a log trough's section, at every detail: its footprint is its section's.
const LOG_SIDES: u32 = 20;

/// A log trough's section: points round the log in the YZ plane, flattened under and hewn
/// flat on top.
fn log_section(rng: &mut SplitMix64, sides: u32) -> Vec<[f64; 2]> {
    let r = 0.2;
    let (floor, top) = (0.03, 0.36);
    let mut points: Vec<[f64; 2]> = (0..sides)
        .map(|k| {
            let a = TAU * f64::from(k) / f64::from(sides);
            let rr = r * (1.0 + rng.range(-0.03, 0.03));
            [rr * a.cos(), r + rr * a.sin()]
        })
        .collect();
    // Clip to the floor and the hewn top: a point beyond either is pulled onto it.
    for p in &mut points {
        p[1] = p[1].clamp(floor, top);
    }
    points.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
    // Drop any point on the line through its neighbours, which an extrusion refuses.
    let n = points.len();
    let kept: Vec<[f64; 2]> = (0..n)
        .filter(|&k| {
            let [a, b, c] = [points[(k + n - 1) % n], points[k], points[(k + 1) % n]];
            ((b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])).abs() > 1e-9
        })
        .map(|k| points[k])
        .collect();
    kept.into_iter().map(|[z, y]| [z, y - floor]).collect()
}

impl Family for Trough {
    family_basics!("village:trough", "trough", TROUGH_PARAMS, TROUGH_STATES, 4);

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, TROUGH_PARAMS, self.id());
        self.extent(request, &params).size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, TROUGH_PARAMS, self.id())?;
        request.check_states(TROUGH_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let extent = self.extent(request, &params);
        let [_, h, d] = extent.size();
        // The log's or the stone's own length, its ends' iron aside.
        let w = if params.choice("form") == "log" {
            params.float("length")
        } else {
            1.2
        };
        let water_drop = match request.state_of(TROUGH_STATES, "water") {
            "full" => Some(0.06),
            "low" => Some(0.16),
            _ => None,
        };
        let mut part = Part::builder("village:trough");
        let (inner_min, inner_max, slot) = if params.choice("form") == "log" {
            let mut rng = request.stream("log");
            let section = log_section(&mut rng, LOG_SIDES);
            let lay: Vec<[f64; 3]> = section.iter().map(|[z, y]| [-w * 0.5, *y, *z]).collect();
            let log = Geometry::sweep_section(lay, [w, 0.0, 0.0]);
            let inner_min = [-w * 0.5 + 0.11, 0.1, -0.14];
            let inner_max = [w * 0.5 - 0.11, h + 0.1, 0.14];
            let hollow = rounded(inner_min, inner_max, 0.05, if merged { 2 } else { 3 });
            let hewn = cube([-w, h - 0.0005, -1.0], [w, h + 1.0, 1.0]);
            let body = log.subtract(hollow.union(hewn).cut_material("weathered"));
            part = part.element(fine(
                Element::new("log", body, "bark")
                    .uv(UvMode::Cylindrical { axis: Axis::X })
                    .face_slots(FaceSlots::new().left("end_grain").right("end_grain"))
                    .collision(Collision::Bounds),
                class,
            ));
            // Iron dogs across the checks in the ends.
            let dogs: Vec<Geometry> = [-1.0, 1.0]
                .into_iter()
                .map(|side: f64| {
                    let x = side * (w * 0.5 + 0.0015);
                    rounded(
                        [x.min(x - side * 0.006), h * 0.45, -0.07],
                        [x.max(x - side * 0.006), h * 0.45 + 0.02, 0.07],
                        0.002,
                        1,
                    )
                })
                .collect();
            if !merged {
                part = part.element(fine(
                    Element::new("dogs", join(dogs), "iron").uv(UvMode::Box),
                    class,
                ));
            }
            (inner_min, inner_max, "bark")
        } else {
            // A body on a plinth a couple of centimetres proud, as a mason would cut it.
            let outer = rounded(
                [-w * 0.5 + 0.02, 0.04, -d * 0.5 + 0.02],
                [w * 0.5 - 0.02, h, d * 0.5 - 0.02],
                0.03,
                if merged { 1 } else { 3 },
            );
            let plinth = rounded(
                [-w * 0.5, 0.0, -d * 0.5],
                [w * 0.5, 0.065, d * 0.5],
                0.015,
                if merged { 1 } else { 2 },
            );
            let inner_min = [-w * 0.5 + 0.07, 0.08, -d * 0.5 + 0.07];
            let inner_max = [w * 0.5 - 0.07, h + 0.1, d * 0.5 - 0.07];
            let hollow = rounded(inner_min, inner_max, 0.03, if merged { 1 } else { 3 });
            // A spout notch in one end's rim.
            let notch = rounded(
                [w * 0.5 - 0.1, h - 0.03, -0.03],
                [w * 0.5 + 0.1, h + 0.1, 0.03],
                0.01,
                1,
            );
            part = part.element(fine(
                Element::new(
                    "trough",
                    outer.union(plinth).subtract(hollow.union(notch)),
                    "dressed_stone",
                )
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
                class,
            ));
            (inner_min, inner_max, "dressed_stone")
        };
        if let Some(drop) = water_drop {
            let water = cube(
                [
                    inner_min[0] + 0.004,
                    inner_min[1] + 0.004,
                    inner_min[2] + 0.004,
                ],
                [inner_max[0] - 0.004, h - drop, inner_max[2] - 0.004],
            );
            part = part.element(fine(Element::new("water", water, "still_water"), class));
        }
        let (z0, z1) = (extent.lo.z, extent.hi.z);
        part = part
            .element(middle(
                Element::new(
                    "trough-light",
                    cube([-w * 0.5, 0.0, z0 + 0.02], [w * 0.5, h - 0.02, z1 - 0.02]),
                    slot,
                )
                .uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "trough-far",
                    cube([-w * 0.5, 0.0, z0 + 0.03], [w * 0.5, h - 0.04, z1 - 0.03]),
                    slot,
                )
                .uv(UvMode::Box),
                class,
            ));
        finish(self, part, &extent, &["trough", "container"], &[], request)
    }
}

impl Trough {
    /// The trough's extents about its middle.
    fn extent(&self, request: &ThingRequest, params: &Params) -> Extent {
        let mut e = Extent::new();
        if params.choice("form") == "log" {
            let w = params.float("length");
            let section = log_section(&mut request.stream("log"), LOG_SIDES);
            for [z, y] in section {
                e.add([-w * 0.5, y, z]);
                e.add([w * 0.5, y, z]);
            }
            // The iron dogs stand a little proud of the log's ends; a merged trough has none,
            // and keeps the full one's footprint.
            e.add([-w * 0.5 - 0.0015, 0.1, 0.0]);
            e.add([w * 0.5 + 0.0015, 0.1, 0.0]);
        } else {
            e.add_box([-0.6, 0.0, -0.25], [0.6, 0.45, 0.25]);
        }
        let _ = self;
        e
    }
}

// ---------------------------------------------------------------------------------------------
// The handcart.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:handcart`: a boarded bed on an axle between two spoked wheels with iron tyres,
    /// two shafts with turned grips, and a prop leg; tipped, it rests forward on its grips.
    Handcart,
    ThingClass::furniture()
);

const CART_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "sides",
        range: ParamRange::Float([0.14, 0.2]),
        doc: "how high the bed's sides stand, metres",
    },
    DETAIL,
];

const CART_STATES: &[StateSpec] = states!("rest", ["level", "tipped"], "level");

/// The wheel's radius, the axle's height.
const WHEEL_R: f64 = 0.40;
/// The bed's half-width and its half-length about the axle.
const BED: [f64; 2] = [0.375, 0.55];
/// The bed floor's underside.
const BED_Y: f64 = 0.7;
/// Where the shafts' grips end, forward of the axle.
const GRIP_Z: f64 = 1.75;
/// The shafts' height, and the grips' radius.
const SHAFT_Y: f64 = 0.66;
const GRIP_R: f64 = 0.022;
/// The wheels' plane and the hubs' outer end on X.
const WHEEL_X: f64 = 0.45;
const HUB_X: f64 = 0.55;

impl Handcart {
    /// The turn of a tipped cart about its axle, front down, that puts the grips on the
    /// ground; zero when it stands level.
    fn tilt(request: &ThingRequest) -> f64 {
        if request.state_of(CART_STATES, "rest") != "tipped" {
            return 0.0;
        }
        // The grip's fullest ring, 2 cm short of its end, is (dy, dz) from the axle; turned by
        // `a` about +X its axis there stands dy cos a - dz sin a, which is to be the ground's
        // less the grip's radius.
        let (dy, dz) = (SHAFT_Y - WHEEL_R, GRIP_Z - 0.02);
        let target = -WHEEL_R + GRIP_R;
        let r = dy.hypot(dz);
        let phi = dz.atan2(dy);
        (target / r).clamp(-1.0, 1.0).acos() - phi
    }

    /// Points whose bounds, turned with the cart, are its extents: the bed's corners, the
    /// shafts' ends, the wheels' rims and hubs, the leg.
    fn extent(request: &ThingRequest, top: f64) -> Extent {
        let a = Self::tilt(request);
        let turn = |p: [f64; 3]| {
            let rel = DVec3::new(p[0], p[1] - WHEEL_R, p[2]);
            let q = rot_x(a) * rel;
            [q.x, q.y + WHEEL_R, q.z]
        };
        let mut e = Extent::new();
        let [bx, bz] = BED;
        for x in [-bx, bx] {
            for y in [BED_Y, top] {
                for z in [-bz, bz] {
                    e.add(turn([x, y, z]));
                }
            }
        }
        for x in [-0.28 - GRIP_R, 0.28 + GRIP_R] {
            for (z, r) in [(GRIP_Z - 0.02, GRIP_R), (GRIP_Z, 0.012)] {
                for y in [SHAFT_Y - r, SHAFT_Y + r] {
                    e.add(turn([x, y, z]));
                }
            }
        }
        // The wheels turn about their own axle, so their bounds stay.
        e.add_box([-HUB_X, 0.0, -WHEEL_R], [HUB_X, 2.0 * WHEEL_R, WHEEL_R]);
        // The bearers under the bed, which a tipped cart lifts behind it.
        for x in [-0.31, 0.31] {
            for z in [-bz + 0.02, bz] {
                e.add(turn([x, BED_Y - 0.07, z]));
            }
        }
        if a == 0.0 {
            e.add([0.0, 0.0, 0.95]);
        }
        e
    }
}

impl Family for Handcart {
    family_basics!("village:handcart", "handcart", CART_PARAMS, CART_STATES, 3);

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, CART_PARAMS, self.id());
        Self::extent(request, BED_Y + 0.025 + params.float("sides")).size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, CART_PARAMS, self.id())?;
        request.check_states(CART_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let mut rng = request.stream("cart");
        let [bx, bz] = BED;
        let floor_top = BED_Y + 0.025;
        let top = floor_top + params.float("sides");
        let tilt = Self::tilt(request);
        let tipped = tilt != 0.0;
        let bevel = if merged { 1 } else { 2 };

        // The bed: four floor boards, a side board each side, end boards, two bearers under it
        // that run on as the shafts, the axle tree and the bolsters.
        let mut wood = Vec::new();
        let boards = 4;
        for k in 0..boards {
            let x0 = -bx + 0.03 + f64::from(k) * (2.0 * bx - 0.06) / f64::from(boards);
            let x1 = x0 + (2.0 * bx - 0.06) / f64::from(boards) - 0.004;
            wood.push(rounded(
                [x0, BED_Y, -bz + 0.03],
                [x1, floor_top, bz - 0.03],
                0.004,
                bevel,
            ));
        }
        for side in [-1.0, 1.0] {
            let x0 = side * bx;
            let x1 = side * (bx - 0.03);
            wood.push(rounded(
                [x0.min(x1), BED_Y, -bz],
                [x0.max(x1), top, bz],
                0.004,
                bevel,
            ));
        }
        for side in [-1.0, 1.0] {
            let z0 = side * bz;
            let z1 = side * (bz - 0.03);
            wood.push(rounded(
                [-bx + 0.028, BED_Y, z0.min(z1)],
                [bx - 0.028, top - 0.02, z0.max(z1)],
                0.004,
                bevel,
            ));
        }
        // Bearers under the bed, at the shafts' line.
        for x in [-0.28, 0.28] {
            wood.push(rounded(
                [x - 0.03, BED_Y - 0.07, -bz + 0.02],
                [x + 0.03, BED_Y + 0.002, bz],
                0.005,
                bevel,
            ));
        }
        wood.push(rounded(
            [-0.42, WHEEL_R - 0.05, -0.05],
            [0.42, WHEEL_R + 0.06, 0.05],
            0.006,
            bevel,
        ));
        for x in [-0.28, 0.28] {
            wood.push(rounded(
                [x - 0.035, WHEEL_R + 0.055, -0.05],
                [x + 0.035, BED_Y - 0.065, 0.05],
                0.005,
                bevel,
            ));
        }
        // The crossbar the leg hangs from.
        wood.push(rounded(
            [-0.31, SHAFT_Y - 0.02, 0.92],
            [0.31, SHAFT_Y + 0.02, 0.98],
            0.006,
            bevel,
        ));

        // The shafts: from under the bed, tapering forward, then the turned grips.
        let shafts: Vec<Geometry> = [-0.28, 0.28]
            .into_iter()
            .map(|x| {
                lofted(
                    &[
                        ([x, SHAFT_Y, bz - 0.05], [0.028, 0.035]),
                        ([x, SHAFT_Y, 1.2], [0.025, 0.03]),
                        ([x, SHAFT_Y, GRIP_Z - 0.14], [0.02, 0.022]),
                    ],
                    [0.0, 1.0, 0.0],
                    if merged { 8 } else { 12 },
                )
            })
            .collect();
        let grips: Vec<Geometry> = [-0.28, 0.28]
            .into_iter()
            .map(|x| {
                Geometry::revolve(
                    vec![
                        [0.0, 0.0],
                        [0.019, 0.0],
                        [GRIP_R, 0.04],
                        [0.018, 0.1],
                        [GRIP_R, 0.13],
                        [0.012, 0.15],
                        [0.0, 0.15],
                    ],
                    if merged { 8 } else { 12 },
                )
                .placed(Pose::at([x, SHAFT_Y, GRIP_Z - 0.15]).rotated(y_to_z()))
            })
            .collect();
        // The leg: down from the crossbar when the cart stands, folded back under it when
        // the cart is tipped.
        let leg = if tipped {
            pole(
                [0.0, SHAFT_Y - 0.05, 0.95],
                [0.0, SHAFT_Y - 0.05, 0.4],
                0.022,
                0.02,
                8,
            )
        } else {
            pole(
                [0.0, SHAFT_Y - 0.02, 0.95],
                [0.0, 0.0, 0.95],
                0.022,
                0.02,
                8,
            )
        };

        // Iron: the axle, its linchpins, straps over the bed's corners and nails along the
        // boards.
        let mut iron = vec![turned_x(
            vec![[0.0, -HUB_X], [0.018, -HUB_X], [0.018, HUB_X], [0.0, HUB_X]],
            12,
            [0.0, WHEEL_R, 0.0],
        )];
        for side in [-1.0, 1.0] {
            for z in [-bz + 0.0015, bz - 0.0015] {
                let x = side * bx;
                // A strap on the side's face, from its corner in.
                let (z0, z1) = if z < 0.0 {
                    (z, z + 0.06)
                } else {
                    (z - 0.06, z)
                };
                iron.push(rounded(
                    [x.min(x + side * 0.003), top - 0.09, z0],
                    [x.max(x + side * 0.003), top - 0.005, z1],
                    0.001,
                    1,
                ));
            }
        }
        if !merged {
            for side in [-1.0, 1.0] {
                for k in 0..4 {
                    let z = -bz + 0.12 + f64::from(k) * (2.0 * bz - 0.24) / 3.0;
                    iron.push(shapes::nail(
                        [side * bx, top - 0.05, z],
                        [side, 0.0, 0.0],
                        0.005,
                    ));
                }
            }
        }

        // The wheels: felloes, tyres, hubs and ten spokes each.
        let steps = if merged { 24 } else { 36 };
        let ring = |r: f64, size: [f64; 2], x: f64| {
            Geometry::loft_closed((0..steps).map(|k| {
                let a = TAU * f64::from(k) / f64::from(steps);
                let (s, c) = a.sin_cos();
                LoftStation::frame(
                    [x, WHEEL_R + r * s, r * c],
                    [0.0, c, -s],
                    [1.0, 0.0, 0.0],
                    Profile2D::rounded_rect(
                        [size[0], size[1]],
                        0.006_f64.min(size[0].min(size[1]) * 0.4),
                        2,
                    ),
                )
            }))
        };
        let mut felloes = Vec::new();
        let mut tyres = Vec::new();
        let mut hubs = Vec::new();
        let mut spokes = Vec::new();
        for side in [-1.0, 1.0] {
            let x = side * WHEEL_X;
            felloes.push(ring(0.3715, [0.045, 0.035], x));
            tyres.push(ring(0.397, [0.006, 0.045], x));
            hubs.push(turned_x(
                vec![
                    [0.0, -0.075],
                    [0.045, -0.075],
                    [0.06, -0.04],
                    [0.065, 0.0],
                    [0.06, 0.04],
                    [0.045, 0.075],
                    [0.0, 0.075],
                ],
                if merged { 8 } else { 16 },
                // A millimetre short of the axle's end, so the two do not share its plane.
                [x + side * 0.024, WHEEL_R, 0.0],
            ));
            let phase = rng.range(0.0, TAU / 10.0);
            for k in 0..10 {
                let a = phase + TAU * f64::from(k) / 10.0;
                let (s, c) = a.sin_cos();
                spokes.push(lofted(
                    &[
                        ([x, WHEEL_R + 0.055 * s, 0.055 * c], [0.014, 0.011]),
                        ([x, WHEEL_R + 0.355 * s, 0.355 * c], [0.01, 0.008]),
                    ],
                    [1.0, 0.0, 0.0],
                    8,
                ));
            }
        }

        let cart = Pose::at([0.0, WHEEL_R, 0.0])
            .rotated(rot_x(tilt))
            .compose(Pose::at([0.0, -WHEEL_R, 0.0]));
        let mut part = Part::builder("village:handcart");
        let on_cart = |g: Geometry| moved(g, cart);
        let wood_all = join(wood.clone().into_iter().chain(shafts.clone()));
        part = part
            .element(fine(
                Element::new("bed", on_cart(wood_all), "weathered")
                    .uv(UvMode::Box)
                    .collision(Collision::Hull),
                class,
            ))
            .element(fine(
                Element::new("grips", on_cart(join(grips)), "weathered")
                    .uv(UvMode::Cylindrical { axis: Axis::Z }),
                class,
            ))
            .element(fine(
                Element::new("leg", on_cart(leg), "weathered").uv(UvMode::Intrinsic),
                class,
            ))
            .element(fine(
                Element::new("cart-iron", on_cart(join(iron)), "iron").uv(UvMode::Box),
                class,
            ));
        // The wheels read by their spokes from across a yard: they last through level 1, their
        // rounds halved there.
        let (_, second) = super::tiers(class);
        for (k, felloe) in felloes.into_iter().enumerate() {
            part = part.element(
                Element::new(format!("wheel-{k}"), felloe, "weathered")
                    .uv(UvMode::Intrinsic)
                    .collision(Collision::Hull)
                    .lod_size(second),
            );
        }
        part = part
            .element(
                Element::new("tyres", join(tyres), "iron")
                    .uv(UvMode::Intrinsic)
                    .lod_size(second),
            )
            .element(
                Element::new("hubs", join(hubs), "weathered")
                    .uv(UvMode::Cylindrical { axis: Axis::X })
                    .lod_size(second),
            )
            .element(
                Element::new("spokes", join(spokes), "weathered")
                    .uv(UvMode::Intrinsic)
                    .lod_size(second),
            );

        // Level 1: the bed as a tray and the shafts as boxes.
        let tray = cube([-bx, BED_Y, -bz], [bx, top, bz]).subtract(cube(
            [-bx + 0.03, floor_top, -bz + 0.03],
            [bx - 0.03, top + 0.1, bz - 0.03],
        ));
        let light_shafts = [-0.28, 0.28].map(|x| {
            cube(
                [x - 0.025, SHAFT_Y - 0.03, -bz],
                [x + 0.025, SHAFT_Y + 0.03, GRIP_Z],
            )
        });
        part = part.element(middle(
            Element::new(
                "bed-light",
                on_cart(join(std::iter::once(tray).chain(light_shafts))),
                "weathered",
            )
            .uv(UvMode::Box),
            class,
        ));
        // Level 2: one box for the bed and shafts, and the wheels as two boxes.
        part = part
            .element(coarse(
                Element::new(
                    "bed-far",
                    on_cart(cube([-bx, BED_Y - 0.05, -bz], [bx, top, bz])),
                    "weathered",
                ),
                class,
            ))
            .element(coarse(
                Element::new(
                    "wheels-far",
                    join([-1.0, 1.0].map(|side: f64| {
                        let x = side * WHEEL_X;
                        cube([x - 0.02, 0.0, -0.3], [x + 0.02, 0.8, 0.3])
                    })),
                    "weathered",
                ),
                class,
            ));
        let mut holds = Vec::new();
        if !tipped {
            part = part.socket(Socket::surface(
                "bed",
                Pose::at([0.0, floor_top, 0.0]),
                SocketSurface::new([2.0 * bx - 0.08, 2.0 * bz - 0.08]).clear(0.6),
            ));
            holds.push("bed");
        }
        let extent = Self::extent(request, top);
        finish(
            self,
            part,
            &extent,
            &["handcart", "container", "wood"],
            &holds,
            request,
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The woodpile.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:woodpile`: split logs stacked in courses between end stakes on two bearers,
    /// their end grain out, under a lean-to of boards or open to the weather.
    Woodpile,
    ThingClass::furniture()
);

const WOODPILE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([1.2, 3.0]),
        doc: "end to end, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.6, 1.3]),
        doc: "to the top of the stakes or the roof, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.45, 0.6]),
        doc: "back to front, metres: about a log's length",
    },
    DETAIL,
];

const WOODPILE_STATES: &[StateSpec] = states!("roof", ["none", "boards"], "none");

/// One split log of a pile: where its apex lies, its radius, wedge, length, roll and seed.
#[derive(Clone, Copy, Debug)]
struct Log {
    at: [f64; 3],
    radius: f64,
    wedge: f64,
    length: f64,
    roll: f64,
    seed: u64,
}

impl Woodpile {
    /// The courses: logs laid apex down and apex up in turn, so they nest, each course on
    /// the one below.
    fn logs(request: &ThingRequest, l: f64, top: f64, d: f64) -> Vec<Log> {
        let mut rng = request.stream("logs");
        let mut logs = Vec::new();
        let x_end = l * 0.5 - 0.075;
        let mut y = 0.08;
        let mut course = 0_u32;
        while y + 0.1 < top {
            let r = between(&mut rng, 0.15, 0.19);
            if y + r > top {
                break;
            }
            let mut x = -x_end
                + if course.is_multiple_of(2) {
                    0.0
                } else {
                    r * 0.5
                };
            let mut up = course.is_multiple_of(2);
            loop {
                let radius = r * between(&mut rng, 0.9, 1.08);
                let wedge = between(&mut rng, 2.0, 2.8);
                let half = radius * (wedge * 0.5).sin();
                if x + half * 2.0 > x_end {
                    break;
                }
                let length = between(&mut rng, 0.4, 0.5).min(d - 0.012);
                // Stacked from the front, so the ends there stand within a few centimetres of
                // each other and the backs are ragged.
                let z = (d - 0.006 - length - between(&mut rng, 0.0, 0.035)).max(0.006);
                let jitter = between(&mut rng, -0.12, 0.12);
                let (apex_y, roll) = if up {
                    (y, jitter)
                } else {
                    (y + radius * 0.95, PI + jitter)
                };
                logs.push(Log {
                    at: [x + half, apex_y, z],
                    radius,
                    wedge,
                    length,
                    roll,
                    seed: rng.next_u64(),
                });
                x += half * 1.55;
                up = !up;
            }
            y += r * 1.0;
            course += 1;
        }
        logs
    }
}

/// A split log as a plain prism, its apex and four points round its arc, all wood: what a
/// merged pile draws in place of [`shapes::split_log`], in the same frame.
fn plain_log(length: f64, radius: f64, wedge: f64) -> Geometry {
    let mut points = vec![[0.0, 0.0]];
    for k in 0..4 {
        let theta = wedge * 0.5 - wedge * f64::from(k) / 3.0;
        points.push([radius * theta.sin(), radius * theta.cos()]);
    }
    let lay = Pose::at([0.0, 0.0, length]).rotated(DQuat::from_rotation_x(-FRAC_PI_2));
    Geometry::extrude(points, length).placed(lay)
}

impl Family for Woodpile {
    family_basics!(
        "village:woodpile",
        "woodpile",
        WOODPILE_PARAMS,
        WOODPILE_STATES,
        4
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let p = Params::lenient(request, WOODPILE_PARAMS, self.id());
        [p.float("length"), p.float("height"), p.float("depth")]
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let p = Params::of(request, WOODPILE_PARAMS, self.id())?;
        request.check_states(WOODPILE_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let (l, h, d) = (p.float("length"), p.float("height"), p.float("depth"));
        let roofed = request.state_of(WOODPILE_STATES, "roof") == "boards";
        let pile_top = if roofed { h - 0.16 } else { h - 0.06 };
        let mut part = Part::builder("village:woodpile");

        // Two bearers along the ground, front and back: the pile's length and depth.
        let bearers = [
            rounded([-l * 0.5, 0.0, 0.0], [l * 0.5, 0.075, 0.08], 0.01, 2),
            rounded([-l * 0.5, 0.0, d - 0.08], [l * 0.5, 0.075, d], 0.01, 2),
        ];
        part = part.element(fine(
            Element::new("bearers", join(bearers), "weathered").uv(UvMode::Box),
            class,
        ));

        let logs = Self::logs(request, l, pile_top, d);
        let mut woods = Vec::new();
        let mut barks = Vec::new();
        for log in &logs {
            let pose = Pose::at(log.at).rotated(DQuat::from_rotation_z(log.roll));
            if merged {
                woods.push(moved(plain_log(log.length, log.radius, log.wedge), pose));
            } else {
                let [wood, bark] = shapes::split_log(log.length, log.radius, log.wedge, log.seed);
                woods.push(moved(wood, pose));
                barks.push(moved(bark, pose));
            }
        }
        // End stakes, two at each end.
        let mut stakes = Vec::new();
        let stake_top = if roofed { h - 0.03 } else { h };
        for (k, x) in [-l * 0.5 + 0.04, l * 0.5 - 0.04].into_iter().enumerate() {
            for (j, z) in [0.04, d - 0.04].into_iter().enumerate() {
                // Under a roof the stakes carry it, so they fall with it to the front.
                let top = if roofed {
                    h - 0.026 - 0.07 * z / d
                } else {
                    stake_top
                };
                stakes.push(shapes::riven(
                    [x, 0.0, z],
                    [x, top, z],
                    [0.055, 0.05],
                    6,
                    if roofed { 0.0 } else { 0.05 },
                    request.seed ^ (k as u64 * 2 + j as u64),
                ));
            }
        }
        if !woods.is_empty() {
            part = part.element(fine(
                Element::new("logs", join(woods), "weathered")
                    .uv(UvMode::Box)
                    .face_slots(FaceSlots::new().front("end_grain").back("end_grain"))
                    .collision(Collision::Bounds),
                class,
            ));
            if !barks.is_empty() {
                part = part.element(fine(
                    Element::new("bark", join(barks), "bark").uv(UvMode::Box),
                    class,
                ));
            }
        }
        part = part.element(fine(
            Element::new("stakes", join(stakes), "weathered").uv(UvMode::Intrinsic),
            class,
        ));
        if roofed {
            // A lean-to of three boards on the stakes, falling to the front.
            let fall = (0.07_f64).atan2(d);
            let boards: Vec<Geometry> = (0..3)
                .map(|k| {
                    let w = d / 3.0;
                    Geometry::rounded_box([l, 0.022, w - 0.006], 0.004, 1).placed(
                        Pose::at([-l * 0.5, h - 0.022, -0.0])
                            .rotated(rot_x(fall))
                            .compose(Pose::at([0.0, 0.0, f64::from(k) * w])),
                    )
                })
                .collect();
            part = part.element(fine(
                Element::new("roof", join(boards), "weathered").uv(UvMode::Box),
                class,
            ));
        }
        // Level 1: the stack as a block, its end grain out, and the stakes; level 2 a box.
        part = part
            .element(middle(
                Element::new(
                    "pile-light",
                    cube(
                        [-l * 0.5 + 0.06, 0.06, 0.01],
                        [l * 0.5 - 0.06, pile_top, d - 0.01],
                    ),
                    "bark",
                )
                .face_slots(FaceSlots::new().front("end_grain").back("end_grain"))
                .uv(UvMode::Box),
                class,
            ))
            .element(middle(
                Element::new(
                    "frame-light",
                    join([
                        cube([-l * 0.5, 0.0, 0.0], [-l * 0.5 + 0.06, h - 0.01, d]),
                        cube([l * 0.5 - 0.06, 0.0, 0.0], [l * 0.5, h - 0.01, d]),
                    ]),
                    "weathered",
                )
                .uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "pile-far",
                    cube([-l * 0.5, 0.0, 0.0], [l * 0.5, h - 0.02, d]),
                    "bark",
                )
                .face_slots(FaceSlots::new().front("end_grain").back("end_grain"))
                .uv(UvMode::Box),
                class,
            ));
        let _ = merged;
        let mut extent = Extent::new();
        extent.add_box([-l * 0.5, 0.0, 0.0], [l * 0.5, h, d]);
        finish(self, part, &extent, &["woodpile", "wood"], &[], request)
    }
}

// ---------------------------------------------------------------------------------------------
// The chopping block.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:chopping-block`: a log round with its bark on and its top end grain, an axe
    /// stuck in it, chips round it and a few split logs.
    ChoppingBlock,
    ThingClass::furniture()
);

const BLOCK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "diameter",
        range: ParamRange::Float([0.42, 0.55]),
        doc: "across the round, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.45, 0.55]),
        doc: "metres",
    },
    DETAIL,
];

const BLOCK_STATES: &[StateSpec] = states!("axe", ["in", "none"], "in");

/// A chip: six jittered points.
fn chip(rng: &mut SplitMix64, at: [f64; 2]) -> Vec<[f64; 3]> {
    let (w, l, t) = (
        rng.range(0.025, 0.05),
        rng.range(0.05, 0.11),
        rng.range(0.008, 0.016),
    );
    let turn = rng.range(0.0, PI);
    let (s, c) = turn.sin_cos();
    let local = [
        [-w * 0.5, 0.0, -l * 0.5],
        [w * 0.5, 0.0, -l * 0.45],
        [w * 0.45, 0.0, l * 0.5],
        [-w * 0.4, 0.0, l * 0.4],
        [rng.range(-w, w) * 0.2, t, rng.range(-l, l) * 0.2],
        [rng.range(-w, w) * 0.2, t * 0.7, rng.range(-l, l) * 0.3],
    ];
    local
        .into_iter()
        .map(|[x, y, z]| [at[0] + x * c + z * s, y, at[1] - x * s + z * c])
        .collect()
}

/// What a chopping block is laid out as: the round, the chips' points and the logs.
struct BlockPlan {
    radius: f64,
    height: f64,
    chips: Vec<Vec<[f64; 3]>>,
    logs: Vec<(Pose, f64, f64, f64, u64)>,
    axe: Option<Pose>,
    extent: Extent,
}

impl ChoppingBlock {
    fn plan(request: &ThingRequest, params: &Params) -> BlockPlan {
        let mut rng = request.stream("chips");
        let radius = params.float("diameter") * 0.5;
        let height = params.float("height");
        let count = 6 + below(&mut rng, 9);
        let mut chips: Vec<Vec<[f64; 3]>> = (0..count)
            .map(|_| {
                let a = rng.range(0.0, TAU);
                let r = rng.range(radius + 0.05, 0.58);
                chip(&mut rng, [r * a.cos(), r * a.sin()])
            })
            .collect();
        // Two or three split logs lying on their bark, along X or Z.
        let mut logs = Vec::new();
        let n = 2 + below(&mut rng, 2);
        for k in 0..n {
            let a = TAU * (f64::from(u32::try_from(k).unwrap_or(0)) + rng.range(0.0, 0.5)) / 3.0;
            let r = radius + 0.18;
            let along_x = k % 2 == 0;
            let length = rng.range(0.38, 0.46);
            let lr = rng.range(0.06, 0.08);
            let wedge = rng.range(1.4, 2.0);
            let (cx, cz) = (r * a.cos(), r * a.sin());
            let pose = if along_x {
                Pose::at([cx - length * 0.5, lr * 1.06, cz]).rotated(rot_y(FRAC_PI_2) * rot_z(PI))
            } else {
                Pose::at([cx, lr * 1.06, cz - length * 0.5]).rotated(rot_z(PI))
            };
            logs.push((pose, length, lr, wedge, rng.next_u64()));
        }
        let axe = (request.state_of(BLOCK_STATES, "axe") == "in").then(|| {
            let a = rng.range(0.0, TAU);
            Pose::at([0.0, height - 0.02, 0.0]).rotated(rot_y(a))
        });
        // The chips and the round are known exactly; whatever reaches past them, the logs and
        // the axe on their conservative bounds, gets a chip of its own out there.
        let mut extent = Extent::new();
        extent.add_box([-radius, 0.0, -radius], [radius, height, radius]);
        for points in &chips {
            for p in points {
                extent.add(*p);
            }
        }
        let mut others: Vec<[DVec3; 2]> = logs
            .iter()
            .filter_map(|(pose, length, lr, wedge, seed)| {
                let [wood, bark] = shapes::split_log(*length, *lr, *wedge, *seed);
                let ([a, b], [c, e]) = (moved(wood, *pose).bounds()?, moved(bark, *pose).bounds()?);
                Some([a.min(c), b.max(e)])
            })
            .collect();
        if let Some(pose) = axe {
            let (lo, hi) = super::tools::stuck_axe_bounds(pose);
            others.push([lo, hi]);
            extent.add([0.0, hi.y, 0.0]);
        }
        for [lo, hi] in others {
            if extent.holds_plan(lo, hi, 0.0) {
                continue;
            }
            for corner in [[lo.x, lo.z], [hi.x, hi.z], [lo.x, hi.z], [hi.x, lo.z]] {
                let need = corner[0] < extent.lo.x
                    || corner[0] > extent.hi.x
                    || corner[1] < extent.lo.z
                    || corner[1] > extent.hi.z;
                if need {
                    let mut points = chip(&mut rng, [0.0, 0.0]);
                    let (mut plo, mut phi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                    for p in &points {
                        plo = [plo[0].min(p[0]), plo[1].min(p[2])];
                        phi = [phi[0].max(p[0]), phi[1].max(p[2])];
                    }
                    // Its outer vertex on the corner, so the extent is reached exactly.
                    let dx = if corner[0] >= 0.0 {
                        corner[0] - phi[0]
                    } else {
                        corner[0] - plo[0]
                    };
                    let dz = if corner[1] >= 0.0 {
                        corner[1] - phi[1]
                    } else {
                        corner[1] - plo[1]
                    };
                    for p in &mut points {
                        p[0] += dx;
                        p[2] += dz;
                        extent.add(*p);
                    }
                    chips.push(points);
                }
            }
        }
        BlockPlan {
            radius,
            height,
            chips,
            logs,
            axe,
            extent,
        }
    }
}

impl Family for ChoppingBlock {
    family_basics!(
        "village:chopping-block",
        "chopping-block",
        BLOCK_PARAMS,
        BLOCK_STATES,
        4
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, BLOCK_PARAMS, self.id());
        Self::plan(request, &params).extent.size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, BLOCK_PARAMS, self.id())?;
        request.check_states(BLOCK_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let plan = Self::plan(request, &params);
        let (r, h) = (plan.radius, plan.height);
        let mut rng = request.stream("round");
        let round = seg(merged, 16);
        // The bark: a ragged meridian, thicker at the foot, its top a few millimetres under
        // the end grain.
        let mut bark = vec![[r - 0.02, 0.0], [r, 0.0]];
        for k in 1..6 {
            let y = (h - 0.006) * f64::from(k) / 6.0;
            bark.push([r - 0.002 * f64::from(k) + rng.range(-0.004, 0.003), y]);
        }
        bark.push([r - 0.012, h - 0.006]);
        bark.push([r - 0.02, h - 0.006]);
        let core = Geometry::revolve(
            vec![
                [0.0, 0.0],
                [r - 0.012, 0.0],
                [r - 0.012, h - 0.004],
                [r - 0.02, h],
                [0.0, h],
            ],
            round,
        );
        // A split check across the top.
        let check = rounded(
            [-r * 0.6, h - 0.03, -0.003],
            [r * 0.4, h + 0.01, 0.003],
            0.001,
            1,
        )
        .placed(Pose::at([0.0, 0.0, 0.0]).rotated(rot_y(rng.range(0.0, PI))));
        let mut part = Part::builder("village:chopping-block")
            .element(fine(
                Element::new("bark", Geometry::revolve(bark, round), "bark")
                    .uv(UvMode::Cylindrical { axis: Axis::Y })
                    .collision(Collision::Hull),
                class,
            ))
            .element(fine(
                Element::new("round", core.subtract(check), "end_grain").uv(UvMode::Box),
                class,
            ));
        let chips: Vec<Geometry> = plan
            .chips
            .iter()
            .map(|points| Geometry::hull(points.clone()))
            .collect();
        part = part.element(fine(
            Element::new("chips", join(chips), "end_grain").uv(UvMode::Box),
            class,
        ));
        let mut woods = Vec::new();
        let mut barks = Vec::new();
        for (pose, length, lr, wedge, seed) in &plan.logs {
            let [wood, bark] = shapes::split_log(*length, *lr, *wedge, *seed);
            woods.push(moved(wood, *pose));
            barks.push(moved(bark, *pose));
        }
        if !woods.is_empty() {
            part = part.element(fine(
                Element::new("logs", join(woods), "weathered").uv(UvMode::Box),
                class,
            ));
            // Merged, the logs' bark is the ground's business: nobody stoops to it.
            if !merged {
                part = part.element(fine(
                    Element::new("log-bark", join(barks), "bark").uv(UvMode::Box),
                    class,
                ));
            }
        }
        if let Some(pose) = plan.axe {
            for (id, geometry, slot) in super::tools::stuck_axe(merged) {
                part = part.element(fine(
                    Element::new(format!("axe-{id}"), moved(geometry, pose), slot).uv(UvMode::Box),
                    class,
                ));
            }
        }
        part = part
            .element(middle(
                Element::new("round-light", Geometry::cylinder(r, h, 8), "bark")
                    .face_slots(FaceSlots::new().top("end_grain"))
                    .uv(UvMode::Cylindrical { axis: Axis::Y }),
                class,
            ))
            .element(coarse(
                Element::new(
                    "round-far",
                    cube([-r * 0.8, 0.0, -r * 0.8], [r * 0.8, h, r * 0.8]),
                    "bark",
                ),
                class,
            ));
        finish(
            self,
            part,
            &plan.extent,
            &["chopping-block", "wood"],
            &[],
            request,
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The hay bale.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:hay-bale`: a baled block of straw with rounded arrises, bound by two twines.
    HayBale,
    ThingClass::furniture()
);

const BALE_PARAMS: &[ParamSpec] = &[DETAIL];

const BALE_STATES: &[StateSpec] = states!("rest", ["flat", "edge"], "flat");

/// A bale's size, `[long, wide, high]` lying flat.
fn bale_size(request: &ThingRequest) -> [f64; 3] {
    let mut rng = request.stream("bale");
    [
        0.9 + rng.range(-0.04, 0.04),
        0.45 + rng.range(-0.015, 0.015),
        0.36 + rng.range(-0.015, 0.015),
    ]
}

impl Family for HayBale {
    family_basics!("village:hay-bale", "bale", BALE_PARAMS, BALE_STATES, 4);

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let [l, w, h] = bale_size(request);
        if request.state_of(BALE_STATES, "rest") == "edge" {
            [l, w, h]
        } else {
            [l, h, w]
        }
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let _ = Params::of(request, BALE_PARAMS, self.id())?;
        request.check_states(BALE_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let size = self.footprint(request);
        let [l, h, d] = size;
        let r = 0.04;
        let body = rounded(
            [-l * 0.5, 0.0, 0.0],
            [l * 0.5, h, d],
            r,
            if merged { 1 } else { 3 },
        );
        // Two twines round the girth, sunk into the straw all but a millimetre, their corners
        // rounded with the bale's.
        let tr = 0.003;
        let c = tr - 0.0008;
        let mut twines = Vec::new();
        let mut rng = request.stream("twine");
        for share in [-0.25, 0.25] {
            let x = l * share + rng.range(-0.03, 0.03);
            let (y0, y1, z0, z1) = (c, h - c, c, d - c);
            let mid = (z0 + z1) * 0.5;
            let corners = [
                [x, y1, mid],
                [x, y1, z1],
                [x, y0, z1],
                [x, y0, z0],
                [x, y1, z0],
                [x, y1, mid - 0.01],
            ];
            let spine = Spine3D::filleted(corners, r - c, if merged { 2 } else { 4 })?;
            twines.push(Geometry::sweep_curve_closed(
                Profile2D::circle(tr, 6),
                spine,
            ));
        }
        let part = Part::builder("village:hay-bale")
            .element(fine(
                Element::new("bale", body, "straw")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                class,
            ))
            .element(fine(
                Element::new("twine", join(twines), "twine").uv(UvMode::Intrinsic),
                class,
            ))
            .element(middle(
                Element::new(
                    "bale-light",
                    rounded([-l * 0.5, 0.0, 0.0], [l * 0.5, h, d], r, 1),
                    "straw",
                )
                .uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "bale-far",
                    cube([-l * 0.5, 0.0, 0.0], [l * 0.5, h, d]),
                    "straw",
                )
                .uv(UvMode::Box),
                class,
            ));
        let mut extent = Extent::new();
        extent.add_box([-l * 0.5, 0.0, 0.0], [l * 0.5, h, d]);
        finish(self, part, &extent, &["bale", "straw"], &[], request)
    }
}

// ---------------------------------------------------------------------------------------------
// The beehive.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:beehive`: a coiled straw skep on a stone slab and stump or a four-legged
    /// bench, under a straw hackle.
    Beehive,
    ThingClass::furniture()
);

const HIVE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "stand",
        range: ParamRange::Choice(&["stump", "bench"]),
        doc: "a stone slab on a stump, or a little bench",
    },
    DETAIL,
];

const HIVE_STATES: &[StateSpec] = states!("hackle", ["on", "off"], "on");

/// The skep's radius and height, and the stand's height.
const SKEP: [f64; 2] = [0.21, 0.42];
const STAND_Y: f64 = 0.42;

impl Beehive {
    fn extent(params: &Params, hackle: bool) -> Extent {
        let mut e = Extent::new();
        let half = if params.choice("stand") == "bench" {
            0.3
        } else {
            0.27
        };
        e.add_box([-half, 0.0, -half], [half, STAND_Y + SKEP[1] + 0.02, half]);
        if hackle {
            e.add_box([-0.29, 0.0, -0.29], [0.29, STAND_Y + SKEP[1] + 0.12, 0.29]);
        }
        e
    }
}

impl Family for Beehive {
    family_basics!("village:beehive", "beehive", HIVE_PARAMS, HIVE_STATES, 3);

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let params = Params::lenient(request, HIVE_PARAMS, self.id());
        Self::extent(&params, request.state_of(HIVE_STATES, "hackle") == "on").size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, HIVE_PARAMS, self.id())?;
        request.check_states(HIVE_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let hackle = request.state_of(HIVE_STATES, "hackle") == "on";
        let [sr, sh] = SKEP;
        let mut rng = request.stream("hive");
        let round = seg(merged, 32);
        // The skep: a dome whose meridian ridges every 4.5 cm, one coil of straw each.
        let mut meridian = vec![[0.0, 0.0], [sr - 0.01, 0.0]];
        let coils = 9;
        for k in 0..=coils * 2 {
            let t = f64::from(k) / f64::from(coils * 2);
            let a = t * FRAC_PI_2 * 0.96;
            let bulge = if k % 2 == 1 { 0.007 } else { 0.0 };
            let (s, c) = a.sin_cos();
            meridian.push([(sr + bulge) * c, (sh - 0.02) * s + 0.005 + bulge * s]);
        }
        meridian.push([0.03, sh - 0.002]);
        meridian.push([0.0, sh]);
        meridian.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
        let notch = rounded([-0.04, -0.01, sr - 0.06], [0.04, 0.04, sr + 0.03], 0.008, 1);
        let skep = Geometry::revolve(meridian, round)
            .subtract(notch)
            .placed(Pose::at([0.0, STAND_Y, 0.0]).rotated(rot_y(rng.range(-0.3, 0.3))));
        let mut part = Part::builder("village:beehive").element(fine(
            Element::new("skep", skep, "skep")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .collision(Collision::Hull),
            class,
        ));
        if hackle {
            // A straw cone over the skep, flaring to a ragged eave.
            let mut cone = vec![
                [0.0, STAND_Y + sh - 0.09],
                [0.27, STAND_Y + sh - 0.2],
                [0.29, STAND_Y + sh - 0.215],
            ];
            cone.push([0.28, STAND_Y + sh - 0.19]);
            cone.push([0.04, STAND_Y + sh + 0.1]);
            cone.push([0.0, STAND_Y + sh + 0.12]);
            part = part.element(fine(
                Element::new("hackle", Geometry::revolve(cone, round), "straw")
                    .uv(UvMode::Cylindrical { axis: Axis::Y }),
                class,
            ));
        }
        if params.choice("stand") == "bench" {
            let top = rounded([-0.3, STAND_Y - 0.045, -0.3], [0.3, STAND_Y, 0.3], 0.006, 2);
            let legs: Vec<Geometry> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .into_iter()
                .map(|(x, z): (f64, f64)| {
                    pole(
                        [x * 0.27, 0.005, z * 0.27],
                        [x * 0.22, STAND_Y - 0.044, z * 0.22],
                        0.024,
                        0.02,
                        8,
                    )
                })
                .collect();
            part = part
                .element(fine(
                    Element::new("bench", top, "weathered").uv(UvMode::Box),
                    class,
                ))
                .element(fine(
                    Element::new("legs", join(legs), "weathered")
                        .uv(UvMode::Intrinsic)
                        .collision(Collision::Bounds),
                    class,
                ));
        } else {
            let slab = Geometry::hull((0..8).flat_map(|k| {
                let a = TAU * (f64::from(k) + 0.5) / 8.0;
                let rr = 0.27 / (PI / 8.0).cos();
                let (x, z) = (
                    (rr * a.cos()).clamp(-0.27, 0.27),
                    (rr * a.sin()).clamp(-0.27, 0.27),
                );
                [[x, STAND_Y - 0.06, z], [x * 0.97, STAND_Y, z * 0.97]]
            }));
            let mut stump = vec![[0.0, 0.0], [0.16, 0.0]];
            for k in 1..4 {
                stump.push([
                    0.15 - 0.006 * f64::from(k) + rng.range(-0.004, 0.004),
                    (STAND_Y - 0.06) * f64::from(k) / 4.0,
                ]);
            }
            stump.push([0.13, STAND_Y - 0.06]);
            stump.push([0.0, STAND_Y - 0.06]);
            part = part
                .element(fine(
                    Element::new("slab", slab, "dressed_stone").uv(UvMode::Box),
                    class,
                ))
                .element(fine(
                    Element::new("stump", Geometry::revolve(stump, seg(merged, 16)), "bark")
                        .uv(UvMode::Cylindrical { axis: Axis::Y })
                        .collision(Collision::Bounds),
                    class,
                ));
        }
        part = part
            .element(middle(
                Element::new(
                    "hive-light",
                    Geometry::revolve(
                        vec![
                            [0.0, STAND_Y],
                            [sr, STAND_Y],
                            [sr * 0.8, STAND_Y + sh * 0.7],
                            [0.0, STAND_Y + sh],
                        ],
                        12,
                    ),
                    "skep",
                ),
                class,
            ))
            .element(middle(
                Element::new(
                    "stand-light",
                    cube([-0.2, 0.0, -0.2], [0.2, STAND_Y, 0.2]),
                    "weathered",
                ),
                class,
            ))
            .element(coarse(
                Element::new(
                    "hive-far",
                    cube([-0.2, 0.0, -0.2], [0.2, STAND_Y + sh, 0.2]),
                    "skep",
                ),
                class,
            ));
        finish(
            self,
            part,
            &Self::extent(&params, hackle),
            &["beehive"],
            &[],
            request,
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The scarecrow.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:scarecrow`: a riven pole and arm, an old coat hung on the arm, a sack head
    /// tied at the neck, a hat and straw at the cuffs.
    Scarecrow,
    ThingClass::furniture()
);

const CROW_PARAMS: &[ParamSpec] = &[DETAIL];

const CROW_STATES: &[StateSpec] = states!("hat", ["on", "off"], "on");

/// The straw ruff at the scarecrow's neck: its radius, the figure's depth without a hat.
const RUFF: f64 = 0.15;
/// The coat's sleeves' radius about the arm, at the shoulder.
const SLEEVE: f64 = 0.06;
/// The arm's height and half-length; the pole's height.
const ARM: [f64; 2] = [1.45, 0.6];
const POLE_H: f64 = 1.9;
/// The arm's distance in front of the pole's axis, and the coat's rod in front of that.
const ARM_Z: f64 = 0.045;

/// The scarecrow's coat and rag, hung once per variant.
fn crow_cloth(variant: u64) -> Result<Vec<ashlar_cloth::Draped>, ValidationError> {
    shapes::memo(&format!("scarecrow-cloth-{variant}"), || {
        let pole = Collider::Capsule {
            a: [0.0, 0.2, 0.0],
            b: [0.0, POLE_H, 0.0],
            radius: 0.05,
        };
        // The coat's body hangs from its shoulders, in front of the sleeves on the arm.
        let sleeves = Collider::Capsule {
            a: [-ARM[1], ARM[0], ARM_Z],
            b: [ARM[1], ARM[0], ARM_Z],
            radius: SLEEVE + 0.005,
        };
        let coat = hang(&HangSpec {
            size: [0.62, 0.78],
            spacing: 0.04,
            thickness: 0.004,
            weight: Weight::Wool,
            hold: Hold::Rod {
                from: [-0.28, ARM[0] + 0.02, ARM_Z + SLEEVE + 0.012],
                to: [0.28, ARM[0] + 0.02, ARM_Z + SLEEVE + 0.012],
                gather: 0.9,
            },
            behind: None,
            // Its folds kept within a hand of the arm, as a coat's buttons keep them.
            colliders: vec![
                pole.clone(),
                sleeves,
                Collider::Plane {
                    point: [0.0, 0.0, RUFF - 0.012],
                    normal: [0.0, 0.0, -1.0],
                },
            ],
            rumple: Some(ashlar_cloth::Rumple {
                amplitude: 0.012,
                wavelength: 0.25,
            }),
            seed: variant,
        })?;
        let rag = hang(&HangSpec {
            size: [0.35, 0.5],
            spacing: 0.04,
            thickness: 0.003,
            weight: Weight::Linen,
            hold: Hold::Rod {
                from: [
                    0.25 - 0.2 * f64::from(u32::try_from(variant).unwrap_or(0)),
                    ARM[0] + 0.02,
                    -0.035,
                ],
                to: [
                    0.55 - 0.2 * f64::from(u32::try_from(variant).unwrap_or(0)),
                    ARM[0] + 0.02,
                    -0.035,
                ],
                gather: 0.95,
            },
            behind: None,
            colliders: Vec::new(),
            rumple: None,
            seed: variant + 7,
        })?;
        Ok(vec![coat, rag])
    })
}

impl Family for Scarecrow {
    family_basics!(
        "village:scarecrow",
        "scarecrow",
        CROW_PARAMS,
        CROW_STATES,
        2
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        Self::extent(request.state_of(CROW_STATES, "hat") == "on").size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let _ = Params::of(request, CROW_PARAMS, self.id())?;
        request.check_states(CROW_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let hat = request.state_of(CROW_STATES, "hat") == "on";
        let variant = request.seed % 2;
        let cloth = crow_cloth(variant)?;
        let mut part = Part::builder("village:scarecrow");
        // The pole and the arm, riven, lashed where they cross.
        let pole = shapes::riven(
            [0.0, 0.0, 0.0],
            [0.0, POLE_H, 0.0],
            [0.07, 0.065],
            7,
            0.0,
            request.seed,
        );
        let arm = shapes::riven(
            [-ARM[1] + 0.02, ARM[0], ARM_Z],
            [ARM[1] - 0.02, ARM[0] + 0.02, ARM_Z],
            [0.05, 0.045],
            6,
            0.0,
            request.seed ^ 1,
        );
        part = part.element(fine(
            Element::new("poles", pole.union(arm), "weathered")
                .uv(UvMode::Intrinsic)
                .collision(Collision::Bounds),
            class,
        ));
        let lash = shapes::rope(
            Spine3D::helix(0.045, 0.06, 3.0, if merged { 12 } else { 24 }),
            0.004,
            5,
        )
        .placed(Pose::at([0.0, ARM[0] - 0.03, ARM_Z * 0.5]));
        part = part.element(fine(intrinsic_rope("lashing", lash), class));
        for (k, draped) in cloth.iter().enumerate() {
            let slot = if k == 0 { "cloak" } else { "sacking" };
            part = part.element(fine(
                Element::new(
                    format!("cloth-{k}"),
                    if merged {
                        coarse_cloth(draped, 2)
                    } else {
                        draped.geometry()
                    },
                    slot,
                )
                .uv(UvMode::Box),
                class,
            ));
        }
        // The head: a stuffed sack, tied under it.
        let head = Geometry::revolve(
            vec![
                [0.0, 0.0],
                [0.05, 0.0],
                [0.1, 0.05],
                [0.115, 0.12],
                [0.105, 0.19],
                [0.07, 0.245],
                [0.0, 0.26],
            ],
            seg(merged, 16),
        )
        .placed(Pose::at([0.0, POLE_H - 0.3, 0.0]));
        let tie = Geometry::revolve(
            vec![
                [0.03, 0.0],
                [0.058, 0.0],
                [0.06, 0.012],
                [0.058, 0.024],
                [0.03, 0.024],
            ],
            seg(merged, 16),
        )
        .placed(Pose::at([0.0, POLE_H - 0.31, 0.0]));
        // The sack's mouth gathered and tied at its crown.
        let knot = Geometry::revolve(
            vec![
                [0.0, 0.0],
                [0.03, 0.0],
                [0.012, 0.025],
                [0.022, 0.05],
                [0.0, 0.06],
            ],
            seg(merged, 12),
        )
        .placed(Pose::at([0.0, POLE_H - 0.3 + 0.25, 0.0]));
        // A face: two buttons sewn on for eyes, and a stitched mouth.
        let face_y = POLE_H - 0.3 + 0.15;
        let mut face: Vec<Geometry> = [-1.0, 1.0]
            .into_iter()
            .map(|side: f64| {
                Geometry::revolve(
                    vec![
                        [0.0, 0.0],
                        [0.013, 0.0],
                        [0.013, 0.004],
                        [0.009, 0.007],
                        [0.0, 0.007],
                    ],
                    10,
                )
                .placed(Pose::at([side * 0.036, face_y, 0.103]).rotated(y_to_z()))
            })
            .collect();
        let mouth = shapes::rope(
            Spine3D::arc_3pt(
                [-0.045, face_y - 0.052, 0.098],
                [0.0, face_y - 0.068, 0.108],
                [0.045, face_y - 0.052, 0.098],
                8,
            ),
            0.0025,
            4,
        );
        face.push(mouth);
        // The coat's sleeves along the arm, rumpled, narrowing to the cuffs.
        let mut rng = request.stream("sleeves");
        let sleeves: Vec<Geometry> = [-1.0, 1.0]
            .into_iter()
            .map(|side: f64| {
                let stations: Vec<LoftStation> = (0..4)
                    .map(|k| {
                        let t = f64::from(k) / 3.0;
                        let r = SLEEVE * (1.0 - 0.22 * t);
                        let ring: Vec<[f64; 2]> = (0..10)
                            .map(|j| {
                                let a = TAU * f64::from(j) / 10.0;
                                let rr = r * (1.0 + rng.range(-0.1, 0.06));
                                [rr * a.cos(), rr * a.sin()]
                            })
                            .collect();
                        LoftStation::frame(
                            [side * (0.12 + 0.36 * t), ARM[0] - 0.012 * t, ARM_Z],
                            [side, 0.0, 0.0],
                            [0.0, 1.0, 0.0],
                            Profile2D::polygon(ring),
                        )
                    })
                    .collect();
                Geometry::loft(stations)
            })
            .collect();
        part = part
            .element(fine(
                Element::new("head", head.union(knot), "sacking")
                    .uv(UvMode::Cylindrical { axis: Axis::Y }),
                class,
            ))
            .element(fine(intrinsic_rope("tie", tie).uv(UvMode::Box), class))
            .element(fine(
                Element::new("face", join(face), "iron").uv(UvMode::Box),
                class,
            ))
            .element(fine(
                Element::new("sleeves", join(sleeves), "cloak").uv(UvMode::Intrinsic),
                class,
            ));
        // Straw at the neck and the cuffs.
        let mut straw = vec![
            Geometry::revolve(
                vec![
                    [0.0, 0.0],
                    [RUFF, 0.0],
                    [RUFF - 0.02, 0.03],
                    [0.05, 0.06],
                    [0.0, 0.07],
                ],
                seg(merged, 16),
            )
            .placed(Pose::at([0.0, POLE_H - 0.39, 0.0])),
        ];
        for side in [-1.0, 1.0] {
            let cuff = Geometry::revolve(
                vec![[0.0, 0.0], [0.03, 0.0], [0.06, 0.05], [0.0, 0.05]],
                seg(merged, 12),
            )
            .placed(
                Pose::at([side * (ARM[1] - 0.05), ARM[0] + 0.01, ARM_Z]).rotated(if side > 0.0 {
                    y_to_x()
                } else {
                    rot_z(FRAC_PI_2)
                }),
            );
            straw.push(cuff);
        }
        part = part.element(fine(
            Element::new("straw", join(straw), "straw").uv(UvMode::Box),
            class,
        ));
        if hat {
            let hat_y = POLE_H - 0.07;
            let brim = Geometry::revolve(
                vec![
                    [0.0, 0.0],
                    [0.2, 0.005],
                    [0.2, 0.015],
                    [0.11, 0.025],
                    [0.105, 0.11],
                    [0.08, 0.13],
                    [0.0, 0.13],
                ],
                seg(merged, 24),
            )
            .placed(Pose::at([0.0, hat_y, 0.0]));
            part = part.element(fine(
                Element::new("hat", brim, "cloak").uv(UvMode::Cylindrical { axis: Axis::Y }),
                class,
            ));
        }
        part = part
            .element(middle(
                Element::new(
                    "figure-light",
                    join([
                        cube([-0.025, 0.0, -0.025], [0.025, POLE_H, 0.025]),
                        cube(
                            [-ARM[1], ARM[0] - 0.02, ARM_Z - 0.02],
                            [ARM[1], ARM[0] + 0.02, ARM_Z + 0.02],
                        ),
                    ]),
                    "weathered",
                ),
                class,
            ))
            .element(middle(
                Element::new(
                    "coat-light",
                    cube(
                        [-0.42, ARM[0] - 0.75, ARM_Z + 0.03],
                        [0.42, ARM[0] - 0.02, ARM_Z + 0.06],
                    ),
                    "cloak",
                ),
                class,
            ))
            .element(coarse(
                Element::new(
                    "figure-far",
                    join([
                        cube([-0.03, 0.0, -0.03], [0.03, POLE_H, 0.03]),
                        cube(
                            [-0.42, ARM[0] - 0.75, ARM_Z],
                            [0.42, ARM[0] + 0.03, ARM_Z + 0.06],
                        ),
                    ]),
                    "cloak",
                ),
                class,
            ));
        finish(self, part, &Self::extent(hat), &["scarecrow"], &[], request)
    }
}

impl Scarecrow {
    /// About the pole's foot: the arm's cuffs across, the hat's brim deep, or without it the
    /// head.
    fn extent(hat: bool) -> Extent {
        let mut e = Extent::new();
        if hat {
            e.add_box([-ARM[1], 0.0, -0.2], [ARM[1], 2.0, 0.2]);
        } else {
            e.add_box([-ARM[1], 0.0, -RUFF], [ARM[1], POLE_H + 0.02, RUFF]);
        }
        e
    }
}

// ---------------------------------------------------------------------------------------------
// The garden bed.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:garden-bed`: a frame of boards round ridged soil, with cabbages or leeks in it.
    GardenBed,
    ThingClass::furniture()
);

const BED_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([0.8, 2.4]),
        doc: "metres",
    },
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.3, 1.2]),
        doc: "metres",
    },
    DETAIL,
];

const BED_STATES: &[StateSpec] = states!("crop", ["cabbage", "leek", "bare"], "cabbage");

/// The bed's frame height.
const FRAME_H: f64 = 0.25;

/// A leaf: a cupped sheet, `length` long from its stalk at the origin out along +Z.
fn leaf(length: f64, width: f64, cup: f64, lift: f64, n: u32) -> Geometry {
    let (columns, rows) = (n.clamp(3, 4), n.max(3));
    let mut points = Vec::new();
    for j in 0..rows {
        let t = f64::from(j) / f64::from(rows - 1);
        let half = width * 0.5 * (PI * (0.15 + 0.85 * t)).sin().max(0.12);
        for i in 0..columns {
            let s = f64::from(i) / f64::from(columns - 1) * 2.0 - 1.0;
            let x = s * half;
            let y = lift * t + cup * s * s;
            points.push([x, y, length * t]);
        }
    }
    Geometry::grid(points, columns, GridBack::Thickness(0.002))
}

impl Family for GardenBed {
    family_basics!(
        "village:garden-bed",
        "garden-bed",
        BED_PARAMS,
        BED_STATES,
        4
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let p = Params::lenient(request, BED_PARAMS, self.id());
        [p.float("length"), Self::top(request), p.float("width")]
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let p = Params::of(request, BED_PARAMS, self.id())?;
        request.check_states(BED_STATES, self.id())?;
        let merged = is_merged(request);
        let class = &self.class;
        let (l, w) = (p.float("length"), p.float("width"));
        let t = 0.03;
        let mut rng = request.stream("bed");
        let mut part = Part::builder("village:garden-bed");
        // The frame: boards on edge, the long ones running past the short, and a stake in
        // each corner.
        let boards = [
            // The long sides are two planks on edge, a seam between them.
            rounded(
                [-l * 0.5, 0.0, 0.0],
                [l * 0.5, FRAME_H * 0.5 - 0.002, t],
                0.004,
                2,
            ),
            rounded(
                [-l * 0.5, FRAME_H * 0.5 + 0.002, 0.0],
                [l * 0.5, FRAME_H, t],
                0.004,
                2,
            ),
            rounded(
                [-l * 0.5, 0.0, w - t],
                [l * 0.5, FRAME_H * 0.5 - 0.002, w],
                0.004,
                2,
            ),
            rounded(
                [-l * 0.5, FRAME_H * 0.5 + 0.002, w - t],
                [l * 0.5, FRAME_H, w],
                0.004,
                2,
            ),
            rounded(
                [-l * 0.5 + 0.002, 0.0, t - 0.008],
                [-l * 0.5 + t, FRAME_H - 0.01, w - t + 0.008],
                0.004,
                2,
            ),
            rounded(
                [l * 0.5 - t, 0.0, t - 0.008],
                [l * 0.5 - 0.002, FRAME_H - 0.01, w - t + 0.008],
                0.004,
                2,
            ),
        ];
        let stakes: Vec<Geometry> = [(-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (1.0, 1.0)]
            .into_iter()
            .map(|(sx, sz): (f64, f64)| {
                let x = sx * (l * 0.5 - t - 0.025);
                let z = t + 0.025 + sz * (w - 2.0 * t - 0.05);
                rounded(
                    [x - 0.022, 0.0, z - 0.022],
                    [x + 0.022, FRAME_H - 0.025, z + 0.022],
                    0.004,
                    1,
                )
            })
            .collect();
        part = part.element(fine(
            Element::new("frame", join(boards.into_iter().chain(stakes)), "weathered")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
            class,
        ));
        // The soil: ridged along the bed, three ridges to its width.
        let soil_y = FRAME_H - 0.03;
        let (columns, rows) = if merged { (8_u32, 7_u32) } else { (14, 13) };
        let (x0, x1, z0, z1) = (
            -l * 0.5 + t - 0.002,
            l * 0.5 - t + 0.002,
            t - 0.002,
            w - t + 0.002,
        );
        let mut points = Vec::new();
        for j in 0..rows {
            let s = f64::from(j) / f64::from(rows - 1);
            let z = z0 + (z1 - z0) * s;
            let ridge = 0.02 * (s * 3.0 * TAU).cos().mul_add(-0.5, 0.5);
            for i in 0..columns {
                let u = f64::from(i) / f64::from(columns - 1);
                let edge = (s * (1.0 - s) * 4.0).min(1.0) * (u * (1.0 - u) * 4.0).min(1.0);
                points.push([
                    x0 + (x1 - x0) * u,
                    soil_y - 0.02 + ridge * edge + rng.range(-0.003, 0.003) * edge,
                    z,
                ]);
            }
        }
        part = part.element(fine(
            Element::new(
                "soil",
                Geometry::grid(points, columns, GridBack::Thickness(0.06)),
                "soil",
            )
            .uv(UvMode::Box),
            class,
        ));
        // The crop, in rows along the ridges.
        let crop = request.state_of(BED_STATES, "crop");
        if crop != "bare" {
            let lines = if w > 0.6 {
                3
            } else if w > 0.4 {
                2
            } else {
                1
            };
            let spacing = if crop == "cabbage" { 0.38 } else { 0.18 };
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a few plants"
            )]
            let per = (((l - 2.0 * t - 0.12) / spacing).floor() as u32).clamp(1, 8 / lines.max(1));
            let mut heads = Vec::new();
            let mut leaves = Vec::new();
            for line in 0..lines {
                let z = t + (w - 2.0 * t) * (f64::from(line) + 0.5) / f64::from(lines);
                for k in 0..per {
                    let x = -l * 0.5
                        + t
                        + 0.06
                        + (l - 2.0 * t - 0.12) * (f64::from(k) + 0.5) / f64::from(per);
                    let (x, z) = (x + rng.range(-0.02, 0.02), z + rng.range(-0.015, 0.015));
                    let turn = rng.range(0.0, TAU);
                    if crop == "cabbage" {
                        // A small head in a spread of outer leaves, kept clear of its neighbours.
                        let r = rng
                            .range(0.075, 0.095)
                            .min((w - 2.0 * t) / f64::from(lines) * 0.22);
                        let head = Geometry::revolve(
                            vec![
                                [0.0, 0.0],
                                [r * 0.6, 0.0],
                                [r, r * 0.5],
                                [r * 0.9, r * 1.0],
                                [r * 0.5, r * 1.4],
                                [0.0, r * 1.5],
                            ],
                            if merged { 8 } else { 12 },
                        )
                        .placed(Pose::at([x, soil_y - 0.015, z]).rotated(rot_y(turn)));
                        heads.push(head);
                        let leaves_round = if merged { 2 } else { 3 };
                        for n in 0..leaves_round {
                            let a = turn + TAU * f64::from(n) / f64::from(leaves_round);
                            leaves.push(
                                leaf(
                                    r * 2.0,
                                    r * 1.6,
                                    0.016,
                                    r * 0.35,
                                    if merged { 3 } else { 4 },
                                )
                                .placed(
                                    Pose::at([x, soil_y - 0.012, z])
                                        .rotated(rot_y(a) * rot_x(-0.22)),
                                ),
                            );
                        }
                    } else {
                        let tall = rng.range(0.16, 0.24);
                        let stem = Geometry::revolve(
                            vec![
                                [0.0, 0.0],
                                [0.014, 0.0],
                                [0.013, tall * 0.5],
                                [0.009, tall * 0.6],
                                [0.0, tall * 0.6],
                            ],
                            8,
                        )
                        .placed(Pose::at([x, soil_y - 0.02, z]));
                        heads.push(stem);
                        for n in 0..2 {
                            let a = turn + PI * f64::from(n);
                            leaves.push(
                                leaf(
                                    tall * 0.6,
                                    0.03,
                                    0.004,
                                    tall * 0.55,
                                    if merged { 3 } else { 4 },
                                )
                                .placed(
                                    Pose::at([x, soil_y - 0.02 + tall * 0.45, z])
                                        .rotated(rot_y(a) * rot_x(-1.1)),
                                ),
                            );
                        }
                    }
                }
            }
            part = part
                .element(fine(
                    Element::new("crop", join(heads), "leaf").uv(UvMode::Box),
                    class,
                ))
                .element(fine(
                    Element::new("leaves", join(leaves), "leaf").uv(UvMode::Box),
                    class,
                ));
        }
        part = part
            .element(middle(
                Element::new(
                    "bed-light",
                    cube([-l * 0.5, 0.0, 0.0], [l * 0.5, FRAME_H, w]),
                    "weathered",
                )
                .face_slots(FaceSlots::new().top("soil"))
                .uv(UvMode::Box),
                class,
            ))
            .element(coarse(
                Element::new(
                    "bed-far",
                    cube([-l * 0.5, 0.0, 0.01], [l * 0.5, FRAME_H - 0.01, w - 0.01]),
                    "soil",
                )
                .uv(UvMode::Box),
                class,
            ));
        let mut extent = Extent::new();
        extent.add_box([-l * 0.5, 0.0, 0.0], [l * 0.5, Self::top(request), w]);
        finish(self, part, &extent, &["garden-bed"], &[], request)
    }
}

impl GardenBed {
    /// How high the bed's crop may stand: the frame, or the tallest leek or cabbage.
    fn top(request: &ThingRequest) -> f64 {
        if request.state_of(BED_STATES, "crop") == "bare" {
            FRAME_H
        } else {
            FRAME_H + 0.3
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The stepping stone.
// ---------------------------------------------------------------------------------------------

family_struct!(
    /// `village:stepping-stone`: a flat field stone, a hull of jittered points round an
    /// ellipse, its top flattened.
    SteppingStone,
    ThingClass::furniture()
);

const STONE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "size",
        range: ParamRange::Float([0.0, 1.0]),
        doc: "small to large: 0.35 to 0.55 m long",
    },
    DETAIL,
];

const NO_STATES: &[StateSpec] = &[];

impl SteppingStone {
    /// The stone's points, about its middle.
    fn points(request: &ThingRequest) -> Vec<[f64; 3]> {
        let p = Params::lenient(request, STONE_PARAMS, "village:stepping-stone");
        let s = p.float("size");
        let mut rng = request.stream("stone");
        let a = 0.175 + 0.1 * s + rng.range(-0.01, 0.01);
        let b = (0.14 + 0.085 * s + rng.range(-0.01, 0.01)).min(a);
        let t = rng.range(0.06, 0.1);
        let n = 7;
        let mut points = Vec::new();
        let phase = rng.range(0.0, 1.0);
        for k in 0..n {
            let angle = TAU * (f64::from(k) + phase + rng.range(-0.15, 0.15)) / f64::from(n);
            let r = 1.0 + rng.range(-0.1, 0.05);
            let (sn, cs) = angle.sin_cos();
            points.push([a * r * cs, rng.range(0.0, 0.01), b * r * sn]);
            points.push([
                a * r * cs * 0.88,
                t - rng.range(0.0, 0.006),
                b * r * sn * 0.88,
            ]);
        }
        points
    }
}

impl Family for SteppingStone {
    family_basics!(
        "village:stepping-stone",
        "stone",
        STONE_PARAMS,
        NO_STATES,
        8
    );

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let mut e = Extent::new();
        for p in Self::points(request) {
            e.add(p);
        }
        e.size()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let _ = Params::of(request, STONE_PARAMS, self.id())?;
        let _ = &self.class;
        let points = Self::points(request);
        let mut e = Extent::new();
        for p in &points {
            e.add(*p);
        }
        // Merged, the stone keeps the points that reach its extents and a few of its top, so
        // it is the same stone in fewer facets.
        let points = if is_merged(request) {
            let mut keep: Vec<usize> = Vec::new();
            for axis in [0, 1, 2] {
                for best in [f64::total_cmp, |a: &f64, b: &f64| b.total_cmp(a)] {
                    if let Some(k) =
                        (0..points.len()).min_by(|&i, &j| best(&points[i][axis], &points[j][axis]))
                    {
                        keep.push(k);
                    }
                }
            }
            keep.extend((1..points.len()).step_by(4));
            keep.sort_unstable();
            keep.dedup();
            keep.into_iter().map(|k| points[k]).collect()
        } else {
            points
        };
        // The hull's base lies on its lowest point, so the extent starts at the ground.
        let part = Part::builder("village:stepping-stone")
            .element(Element::new("stone", Geometry::hull(points), "drystone").uv(UvMode::Box));
        finish(self, part, &e, &["stone"], &[], request)
    }
}
