//! Homewares: stools, benches, trestles, shelves, cupboards, ladders, peg rails, pictures, rugs, hangings, cloaks, hats and the spinning wheel.
//!
//! Each family here is registered by [`super::families`], and each slot it wears is bound by
//! [`super::bindings`] through [`SLOTS`].
//!
//! The joinery is what reads at a metre: a stool's legs are turned, splayed and wedged
//! through its seat with their end grain showing; a bench's slab legs are notched at the
//! foot and their tenons stand proud of the seat; a cupboard's doors are a frame round a
//! raised field on real hinges. Cloth that hangs (the wall hanging and the cloak) is draped
//! once per variant by `ashlar_cloth::hang` and kept for the life of the process, and its
//! footprint is the box round the drape.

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
use ashlar::{
    Axis, CapBevel, Collision, Element, FaceSlots, Geometry, GridBack, Joint, Pose, Socket,
    SocketSurface, Spine3D, UvMode, UvTransform, ValidationError,
};
use ashlar_cloth::{Collider, Draped, HangSpec, Hold, Weight, hang};
use ashlar_things::{Family, ParamRange, ParamSpec, StateSpec, ThingClass, ThingRequest};

use super::vessels::{
    BuildFn, DETAIL, Made, Plain, SCALE, SizeFn, along_el, board, bounds_of, box_el, drape_bounds,
    draw, drum, merged, moved, round_el, section, state, thinned, turn, turn_points, turned_el,
    upright_el,
};
use super::{Params, cube, rounded, shapes};

/// Every family of this file.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
pub fn families() -> Vec<Arc<dyn Family>> {
    vec![
        plain(
            "village:stool",
            "stool",
            ThingClass::furniture(),
            STOOL_PARAMS,
            NO_STATES,
            6,
            &["wood"],
            stool_size,
            stool,
        ),
        plain(
            "village:bench",
            "bench",
            ThingClass::furniture(),
            BENCH_PARAMS,
            NO_STATES,
            4,
            &["wood"],
            bench_size,
            bench,
        ),
        plain(
            "village:trestle",
            "trestle",
            ThingClass::furniture(),
            TRESTLE_PARAMS,
            NO_STATES,
            4,
            &["wood"],
            trestle_size,
            trestle,
        ),
        plain(
            "village:shelf",
            "shelf",
            ThingClass::furniture(),
            SHELF_PARAMS,
            NO_STATES,
            4,
            &["wood", "container"],
            shelf_size,
            shelf,
        ),
        plain(
            "village:cupboard",
            "cupboard",
            ThingClass::furniture(),
            CUPBOARD_PARAMS,
            CUPBOARD_STATES,
            3,
            &["wood", "container"],
            cupboard_size,
            cupboard,
        ),
        plain(
            "village:ladder",
            "ladder",
            ThingClass::furniture(),
            LADDER_PARAMS,
            LADDER_STATES,
            4,
            &["wood"],
            ladder_size,
            ladder,
        ),
        plain(
            "village:peg-rail",
            "peg-rail",
            ThingClass::small(),
            PEG_PARAMS,
            NO_STATES,
            4,
            &["wood"],
            pegs_size,
            pegs,
        ),
        plain(
            "village:picture",
            "picture",
            ThingClass::small(),
            PICTURE_PARAMS,
            NO_STATES,
            8,
            &[],
            picture_size,
            picture,
        ),
        plain(
            "village:rug",
            "rug",
            ThingClass::furniture(),
            RUG_PARAMS,
            RUG_STATES,
            4,
            &["cloth"],
            rug_size,
            rug,
        ),
        plain(
            "village:wall-hanging",
            "hanging",
            ThingClass::furniture(),
            HANGING_PARAMS,
            HANGING_STATES,
            4,
            &["cloth"],
            hanging_size,
            hanging,
        ),
        Arc::new(Plain {
            id: "village:cloak",
            kind: "cloak",
            class: ThingClass::furniture(),
            params: CLOAK_PARAMS,
            states: NO_STATES,
            variants: 4,
            tags: &["cloth"],
            size: cloak_size,
            build: cloak,
            hook: Some(cloak_hook),
        }),
        Arc::new(Plain {
            id: "village:hat",
            kind: "hat",
            class: ThingClass::small(),
            params: HAT_PARAMS,
            states: NO_STATES,
            variants: 3,
            tags: &["cloth"],
            size: hat_size,
            build: hat,
            hook: Some(hat_hook),
        }),
        plain(
            "village:spinning-wheel",
            "spinning-wheel",
            ThingClass::furniture(),
            DETAIL_ONLY,
            NO_STATES,
            2,
            &["wood"],
            wheel_size,
            spinning_wheel,
        ),
    ]
}

/// A family that hangs from nothing.
#[allow(
    clippy::too_many_arguments,
    reason = "a family's table, in the order `Plain` lists it"
)]
fn plain(
    id: &'static str,
    kind: &'static str,
    class: ThingClass,
    params: &'static [ParamSpec],
    states: &'static [StateSpec],
    variants: u32,
    tags: &'static [&'static str],
    size: SizeFn,
    build: BuildFn,
) -> Arc<dyn Family> {
    Arc::new(Plain {
        id,
        kind,
        class,
        params,
        states,
        variants,
        tags,
        size,
        build,
        hook: None,
    })
}

/// Each slot this file's families wear, and the showcase material it is bound to; `cloak`
/// is the scarecrow's too and listed with the yard's.
pub const SLOTS: &[(&str, &str)] = &[
    ("hanging", "showcase:wall-hanging"),
    ("banner", "library:woven-banner"),
    ("canvas", "showcase:painting"),
    ("cloth", "showcase:rug-madder"),
];

const NO_STATES: &[StateSpec] = &[];
const DETAIL_ONLY: &[ParamSpec] = &[SCALE, DETAIL];

/// The slot of wood left outdoors, or not.
fn timber(params: &Params) -> &'static str {
    if params.flag("weathered") {
        "weathered"
    } else {
        "furniture"
    }
}

/// A slab in the YZ plane: `outline` as `[z, y]` points, `thick` along +X from `x0`, its two
/// faces' edges eased by `bevel`.
fn slab_yz(outline: &[[f64; 2]], x0: f64, thick: f64, bevel: CapBevel) -> Geometry {
    // An extrusion runs up Y from its X/Z outline; a quarter turn about Z lays Y along +X, and
    // the outline's first coordinate (here minus the height) becomes Y.
    let profile: Vec<[f64; 2]> = outline.iter().map(|[z, y]| [-y, *z]).collect();
    Geometry::extrude(super::vessels::clean(profile), thick)
        .with_cap_bevel(bevel)
        .placed(Pose::at([x0, 0.0, 0.0]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)))
}

/// A turned leg from `foot` to `top`, `radii` at its foot and at its top, its foot cut level
/// with the floor it splays on. Answers the leg and the vertices it is drawn with.
fn turned_leg(foot: DVec3, top: DVec3, radii: [f64; 2], segments: u32) -> (Geometry, Vec<DVec3>) {
    let length = foot.distance(top);
    let [rf, rt] = radii;
    let profile = vec![
        [0.0, 0.0],
        [rf, 0.0],
        [rf * 1.12, length * 0.12],
        [rf * 1.02, length * 0.18],
        [(rf + rt) * 0.5, length * 0.6],
        [rt, length],
        [0.0, length],
    ];
    let turn_to = DQuat::from_rotation_arc(DVec3::Y, (top - foot).normalize());
    // A splayed leg's foot is a tilted disc; it is lifted so the lowest point of its rim
    // stands on the floor.
    let tilt = (top - foot).normalize().y.clamp(-1.0, 1.0).acos();
    let lift = rf * tilt.sin();
    let pose = Pose::at((foot + DVec3::new(0.0, lift, 0.0)).to_array()).rotated(turn_to);
    let points = turn_points(&profile, segments, pose);
    (moved(turn(profile, segments), pose), points)
}

// ---------------------------------------------------------------------------------------
// village:stool
// ---------------------------------------------------------------------------------------

const STOOL_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "form",
        range: ParamRange::Choice(&["milking", "square"]),
        doc: "a three-legged milking stool or a square one with stretchers",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.30, 0.45]),
        doc: "floor to the seat's top, metres",
    },
    ParamSpec {
        name: "seat",
        range: ParamRange::Float([0.28, 0.32]),
        doc: "across the seat, metres",
    },
    SCALE,
    DETAIL,
];

/// A milking stool's seat thickness and its legs' splay.
const SEAT_T: f64 = 0.04;
const SPLAY: f64 = 14.0;

/// The three legs of a milking stool, in a frame centred on the seat's axis: foot and top.
fn stool_legs(h: f64, seat: f64) -> Vec<(DVec3, DVec3)> {
    let splay = SPLAY.to_radians().tan();
    let rt = seat * 0.3;
    // Inside the seat, low enough that a splayed leg's tilted top stays in it.
    let top_y = h - 0.014;
    (0..3)
        .map(|k| {
            let a = FRAC_PI_2 + TAU * f64::from(k) / 3.0;
            let dir = DVec3::new(a.cos(), 0.0, a.sin());
            let top = dir * rt + DVec3::new(0.0, top_y, 0.0);
            let foot = dir * (rt + top_y * splay);
            (foot, top)
        })
        .collect()
}

/// The milking stool's drawn box in its seat-centred frame.
fn stool_box(h: f64, seat: f64) -> [DVec3; 2] {
    let r = seat * 0.5;
    let mut points = vec![DVec3::new(-r, 0.0, -r), DVec3::new(r, h, r)];
    for (foot, top) in stool_legs(h, seat) {
        points.extend(turned_leg(foot, top, [0.015, 0.022], 16).1);
    }
    bounds_of(points)
}

fn stool_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let (h, seat) = (params.float("height"), params.float("seat"));
    if params.choice("form") == "square" {
        return [seat, h, seat];
    }
    let [lo, hi] = stool_box(h, seat);
    [hi.x.max(-lo.x) * 2.0, h, hi.z - lo.z]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
fn stool(
    params: &Params,
    _request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let (h, seat) = (params.float("height"), params.float("seat"));
    let light = merged(params);
    let mut made = Made::default();
    if params.choice("form") == "square" {
        let (s, t) = (seat * 0.5, 0.035);
        made.fine.push(
            box_el(
                "seat",
                rounded(
                    [-s, h - t, 0.0],
                    [s, h, seat],
                    0.006,
                    if light { 1 } else { 3 },
                ),
                "furniture",
            )
            .collision(Collision::Bounds),
        );
        let leg = 0.035;
        let mut frame = Vec::new();
        for (x, z) in [
            (-s, 0.0),
            (s - leg, 0.0),
            (-s, seat - leg),
            (s - leg, seat - leg),
        ] {
            let (x, z) = (
                x + 0.012_f64.copysign(-x - leg * 0.5),
                z + if z < seat * 0.5 { 0.012 } else { -0.012 },
            );
            frame.push(rounded(
                [x, 0.0, z],
                [x + leg, h - t + 0.002, z + leg],
                0.005,
                if light { 1 } else { 2 },
            ));
        }
        // Stretchers between the legs, two low and two higher, so they do not cross.
        let (i0, i1) = (-s + 0.012 + leg * 0.5, s - 0.012 - leg * 0.5);
        let (k0, k1) = (0.012 + leg * 0.5, seat - 0.012 - leg * 0.5);
        for (y, along_x) in [(0.10, true), (0.14, false)] {
            for side in [0, 1] {
                if along_x {
                    let z = if side == 0 { k0 } else { k1 };
                    frame.push(rounded(
                        [i0, y, z - 0.01],
                        [i1, y + 0.025, z + 0.01],
                        0.004,
                        1,
                    ));
                } else {
                    let x = if side == 0 { i0 } else { i1 };
                    frame.push(rounded(
                        [x - 0.01, y, k0],
                        [x + 0.01, y + 0.025, k1],
                        0.004,
                        1,
                    ));
                }
            }
        }
        made.fine
            .push(upright_el("frame", Geometry::union_all(frame), "furniture"));
        made.light.push(box_el(
            "stool-light",
            Geometry::union_all([
                cube([-s, h - t, 0.0], [s, h, seat]),
                cube([-s + 0.015, 0.0, 0.015], [s - 0.015, h - t, seat - 0.015]),
            ]),
            "furniture",
        ));
    } else {
        let [lo, _] = stool_box(h, seat);
        let centre = Pose::at([0.0, 0.0, -lo.z]);
        let at = |g: Geometry| moved(g, centre);
        let r = seat * 0.5;
        let ease = 0.006;
        let steps = if light { 2 } else { 3 };
        let mut profile = vec![[0.0, h - SEAT_T], [r - ease, h - SEAT_T]];
        for k in 1..=steps {
            let a = -FRAC_PI_2 + FRAC_PI_2 * f64::from(k) / f64::from(steps);
            profile.push([
                r - ease + ease * a.cos(),
                h - SEAT_T + ease + ease * a.sin(),
            ]);
        }
        for k in 0..=steps {
            let a = FRAC_PI_2 * f64::from(k) / f64::from(steps);
            profile.push([r - ease + ease * a.cos(), h - ease + ease * a.sin()]);
        }
        profile.push([0.0, h]);
        let n = if light { 16 } else { 32 };
        made.fine
            .push(turned_el("seat", at(turn(profile, n)), "furniture").collision(Collision::Hull));
        let mut legs = Vec::new();
        let mut ends = Vec::new();
        for (foot, top) in stool_legs(h, seat) {
            legs.push(turned_leg(foot, top, [0.015, 0.022], if light { 8 } else { 16 }).0);
            if !light {
                // The wedged tenon's end grain, a hair proud of the seat.
                let axis = (top - foot).normalize();
                let across = top + axis * ((h - top.y) / axis.y);
                ends.push(
                    drum(0.012, -0.002, 0.0005, 12).placed(Pose::at([across.x, h, across.z])),
                );
            }
        }
        made.fine.push(upright_el(
            "legs",
            at(Geometry::union_all(legs)),
            "furniture",
        ));
        if !ends.is_empty() {
            made.fine
                .push(box_el("tenons", at(Geometry::union_all(ends)), "end_grain"));
        }
        let light_legs: Vec<Geometry> = stool_legs(h, seat)
            .into_iter()
            .map(|(foot, top)| {
                let mid = (foot + top) * 0.5;
                cube(
                    [mid.x - 0.015, 0.0, mid.z - 0.015],
                    [mid.x + 0.015, h - SEAT_T, mid.z + 0.015],
                )
            })
            .collect();
        made.light.push(box_el(
            "stool-light",
            at(Geometry::union_all(
                std::iter::once(drum(r, h - SEAT_T, h, 12)).chain(light_legs),
            )),
            "furniture",
        ));
    }
    made.coarse.push(box_el(
        "stand-in",
        cube(
            [-seat * 0.4, h * 0.3, size[2] * 0.5 - seat * 0.4],
            [seat * 0.4, h, size[2] * 0.5 + seat * 0.4],
        ),
        "furniture",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:bench
// ---------------------------------------------------------------------------------------

const BENCH_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([1.0, 1.8]),
        doc: "end to end, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.42, 0.46]),
        doc: "floor to the top of the tenons, metres",
    },
    ParamSpec {
        name: "seat",
        range: ParamRange::Float([0.26, 0.32]),
        doc: "the seat board's width, metres",
    },
    ParamSpec {
        name: "weathered",
        range: ParamRange::Bool,
        doc: "a bench left out of doors",
    },
    SCALE,
    DETAIL,
];

/// How far a tenon stands proud of the seat.
const PROUD: f64 = 0.004;

fn bench_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    [
        params.float("length"),
        params.float("height"),
        params.float("seat"),
    ]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn bench(
    params: &Params,
    _request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let [l, h, d] = size;
    let light = merged(params);
    let wood = timber(params);
    let top = h - PROUD;
    let t = 0.045;
    let mut made = Made::default();
    made.fine.push(
        box_el(
            "seat",
            board(
                [-l * 0.5, top - t, 0.0],
                [l * 0.5, top, d],
                0.006,
                if light { 1 } else { 3 },
            ),
            wood,
        )
        .collision(Collision::Bounds),
    );
    let thick = 0.04;
    let bevel = if light {
        CapBevel::chamfer(0.003)
    } else {
        CapBevel::fillet(0.005, 2)
    };
    let mut legs = Vec::new();
    let mut tenons = Vec::new();
    for side in [-1.0, 1.0] {
        let x = side * (l * 0.5 - 0.16);
        // A slab narrowing to the seat, a V notch at its foot leaving two feet.
        let (foot, head) = (d - 0.02, d - 0.07);
        let outline = [
            [(d - foot) * 0.5, 0.0],
            [d * 0.5 - 0.05, 0.0],
            [d * 0.5, 0.07],
            [d * 0.5 + 0.05, 0.0],
            [(d + foot) * 0.5, 0.0],
            [(d + head) * 0.5, top - t + 0.001],
            [(d - head) * 0.5, top - t + 0.001],
        ];
        legs.push(slab_yz(&outline, x - thick * 0.5, thick, bevel));
        // Two through-tenons, their end grain standing proud of the seat.
        for z in [d * 0.3, d * 0.7] {
            tenons.push(board(
                [x - thick * 0.5 + 0.003, top - 0.003, z - 0.03],
                [x + thick * 0.5 - 0.003, h, z + 0.03],
                0.002,
                1,
            ));
        }
    }
    // The stretcher, its ends wedged through the legs.
    let ys = 0.16;
    legs.push(board(
        [-(l * 0.5 - 0.16) - 0.035, ys, d * 0.5 - 0.015],
        [l * 0.5 - 0.16 + 0.035, ys + 0.06, d * 0.5 + 0.015],
        0.005,
        if light { 1 } else { 2 },
    ));
    made.fine
        .push(upright_el("legs", Geometry::union_all(legs), wood).collision(Collision::Bounds));
    if !light {
        made.fine
            .push(box_el("tenons", Geometry::union_all(tenons), "end_grain"));
    }
    made.light.push(box_el(
        "bench-light",
        Geometry::union_all([
            cube([-l * 0.5, top - t, 0.0], [l * 0.5, top, d]),
            cube(
                [-(l * 0.5 - 0.16) - 0.02, 0.0, 0.01],
                [-(l * 0.5 - 0.16) + 0.02, top - t, d - 0.01],
            ),
            cube(
                [(l * 0.5 - 0.16) - 0.02, 0.0, 0.01],
                [(l * 0.5 - 0.16) + 0.02, top - t, d - 0.01],
            ),
        ]),
        wood,
    ));
    made.coarse.push(box_el(
        "stand-in",
        Geometry::union_all([
            cube([-l * 0.5, top - t, 0.0], [l * 0.5, top, d]),
            cube(
                [-(l * 0.5 - 0.2), 0.0, 0.02],
                [l * 0.5 - 0.2, top - t, d - 0.02],
            ),
        ]),
        wood,
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:trestle
// ---------------------------------------------------------------------------------------

const TRESTLE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([1.6, 3.2]),
        doc: "the board's length, metres",
    },
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.70, 0.80]),
        doc: "the board's width, metres",
    },
    ParamSpec {
        name: "weathered",
        range: ParamRange::Bool,
        doc: "a market trestle left out of doors",
    },
    SCALE,
    DETAIL,
];

/// A trestle table's height.
const TRESTLE_H: f64 = 0.76;

fn trestle_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    [params.float("length"), TRESTLE_H, params.float("width")]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn trestle(
    params: &Params,
    _request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let [l, h, d] = size;
    let light = merged(params);
    let wood = timber(params);
    let t = 0.04;
    let mut made = Made::default();
    // Three planks with 2 mm seams between them.
    let plank = (d - 0.004) / 3.0;
    let planks: Vec<Geometry> = (0..3)
        .map(|k| {
            let z0 = f64::from(k) * (plank + 0.002);
            board(
                [-l * 0.5, h - t, z0],
                [l * 0.5, h, z0 + plank],
                0.006,
                if light { 1 } else { 3 },
            )
        })
        .collect();
    made.fine.push(
        box_el("top", Geometry::union_all(planks), wood)
            .face_slots(FaceSlots::new().left("end_grain").right("end_grain"))
            .collision(Collision::Bounds),
    );
    let bevel = if light {
        CapBevel::chamfer(0.003)
    } else {
        CapBevel::fillet(0.004, 2)
    };
    let mut frame = Vec::new();
    let bearer = h - t - 0.06;
    for side in [-1.0, 1.0] {
        let x = side * (l * 0.5 - 0.28);
        // An A: two legs from feet near the edges to the bearer's middle third.
        for (zf, zt) in [(0.04, d * 0.5 - 0.09), (d - 0.04, d * 0.5 + 0.09)] {
            let w = 0.035;
            let outline = [
                [zf - w, 0.0],
                [zf + w, 0.0],
                [zt + w * 0.85, bearer + 0.002],
                [zt - w * 0.85, bearer + 0.002],
            ];
            frame.push(slab_yz(&outline, x - 0.025, 0.05, bevel));
        }
        frame.push(board(
            [x - 0.03, bearer, 0.02],
            [x + 0.03, h - t + 0.001, d - 0.02],
            0.005,
            if light { 1 } else { 2 },
        ));
        // The bar across the A.
        frame.push(board(
            [x - 0.02, 0.26, 0.09],
            [x + 0.02, 0.31, d - 0.09],
            0.004,
            1,
        ));
    }
    // A stretcher from trestle to trestle.
    frame.push(board(
        [-(l * 0.5 - 0.28), 0.27, d * 0.5 - 0.015],
        [l * 0.5 - 0.28, 0.32, d * 0.5 + 0.015],
        0.005,
        if light { 1 } else { 2 },
    ));
    made.fine
        .push(upright_el("trestles", Geometry::union_all(frame), wood));
    made.light.push(box_el(
        "trestle-light",
        Geometry::union_all([
            cube([-l * 0.5, h - t, 0.0], [l * 0.5, h, d]),
            cube(
                [-(l * 0.5 - 0.28) - 0.025, 0.0, 0.04],
                [-(l * 0.5 - 0.28) + 0.025, h - t, d - 0.04],
            ),
            cube(
                [(l * 0.5 - 0.28) - 0.025, 0.0, 0.04],
                [(l * 0.5 - 0.28) + 0.025, h - t, d - 0.04],
            ),
        ]),
        wood,
    ));
    made.coarse.push(box_el(
        "stand-in",
        Geometry::union_all([
            cube([-l * 0.5, h - t, 0.0], [l * 0.5, h, d]),
            cube(
                [-(l * 0.5 - 0.3), 0.0, 0.05],
                [l * 0.5 - 0.3, h - t, d - 0.05],
            ),
        ]),
        wood,
    ));
    made.sockets.push(Socket::surface(
        "top",
        Pose::at([0.0, h, d * 0.5]),
        SocketSurface::new([l - 0.1, d - 0.1]).clear(1.0),
    ));
    made.holds.push("top");
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:shelf
// ---------------------------------------------------------------------------------------

const SHELF_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([0.6, 1.2]),
        doc: "end to end, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.18, 0.26]),
        doc: "out from the wall, metres",
    },
    ParamSpec {
        name: "tiers",
        range: ParamRange::Int([1, 2]),
        doc: "boards one over the other, 0.32 m apart",
    },
    SCALE,
    DETAIL,
];

/// A shelf's bracket and board.
const BRACKET: f64 = 0.18;
const SHELF_T: f64 = 0.03;
const TIER: f64 = 0.32;

fn shelf_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let tiers = params.int("tiers").clamp(1, 2);
    let up = if tiers == 2 {
        BRACKET + SHELF_T + TIER
    } else {
        BRACKET + SHELF_T
    };
    [params.float("length"), up, params.float("depth")]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn shelf(
    params: &Params,
    _request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let [l, _, d] = size;
    let light = merged(params);
    let tiers = u32::try_from(params.int("tiers").clamp(1, 2)).unwrap_or(1);
    let bevel = if light {
        CapBevel::chamfer(0.002)
    } else {
        CapBevel::fillet(0.003, 2)
    };
    let bd = d - 0.025;
    // A cyma: an S from the foot at the wall out to the board's underside.
    let steps = if light { 4 } else { 8 };
    let bracket = |y0: f64| -> Vec<[f64; 2]> {
        let mut outline = vec![[0.0, y0], [0.02, y0]];
        for k in 1..steps {
            let s = f64::from(k) / f64::from(steps);
            let rise = s * s * (3.0 - 2.0 * s);
            outline.push([0.02 + (bd - 0.02) * s, y0 + (BRACKET - 0.025) * rise]);
        }
        outline.push([bd, y0 + BRACKET - 0.025]);
        outline.push([bd, y0 + BRACKET + 0.001]);
        outline.push([0.0, y0 + BRACKET + 0.001]);
        outline
    };
    let mut made = Made::default();
    let mut boards = Vec::new();
    let mut brackets = Vec::new();
    for k in 0..tiers {
        let y0 = f64::from(k) * TIER;
        let top = y0 + BRACKET + SHELF_T;
        boards.push(board(
            [-l * 0.5, top - SHELF_T, 0.0],
            [l * 0.5, top, d],
            0.004,
            if light { 1 } else { 2 },
        ));
        for side in [-1.0, 1.0] {
            let x = side * (l * 0.5 - 0.15) - 0.0125;
            brackets.push(slab_yz(&bracket(y0), x, 0.025, bevel));
        }
        made.sockets.push(Socket::surface(
            format!("top-{k}"),
            Pose::at([0.0, top, d * 0.5]),
            SocketSurface::new([l - 0.06, d - 0.04]).clear(if k + 1 < tiers {
                TIER - SHELF_T - 0.01
            } else {
                0.30
            }),
        ));
    }
    made.holds = if tiers == 2 {
        vec!["top-0", "top-1"]
    } else {
        vec!["top-0"]
    };
    made.fine.push(
        box_el(
            "boards",
            super::union(boards).expect("a tier at least"),
            "furniture",
        )
        .face_slots(FaceSlots::new().left("end_grain").right("end_grain")),
    );
    made.fine.push(upright_el(
        "brackets",
        Geometry::union_all(brackets),
        "furniture",
    ));
    let light_boards: Vec<Geometry> = (0..tiers)
        .map(|k| {
            let top = f64::from(k) * TIER + BRACKET + SHELF_T;
            cube([-l * 0.5, top - SHELF_T, 0.0], [l * 0.5, top, d])
        })
        .collect();
    made.light.push(box_el(
        "shelf-light",
        super::union(light_boards.clone()).expect("a tier"),
        "furniture",
    ));
    made.coarse.push(box_el(
        "stand-in",
        super::union(light_boards).expect("a tier"),
        "furniture",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:cupboard
// ---------------------------------------------------------------------------------------

const CUPBOARD_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.80, 1.10]),
        doc: "across the cornice, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([1.60, 1.90]),
        doc: "floor to the cornice's top, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.40, 0.45]),
        doc: "wall to the cornice's front, metres",
    },
    DETAIL,
];

const CUPBOARD_STATES: &[StateSpec] = &[StateSpec {
    name: "doors",
    values: &["shut", "ajar", "open"],
    default: "shut",
}];

/// How far the cornice stands over the carcass, at the sides and the front.
const CORNICE: f64 = 0.03;
const PLINTH: f64 = 0.09;
const DOOR_T: f64 = 0.022;

fn cupboard_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    [
        params.float("width"),
        params.float("height"),
        params.float("depth"),
    ]
}

#[allow(
    clippy::too_many_lines,
    clippy::unnecessary_wraps,
    reason = "a carcass, a cornice, two doors and three shelves; every build answers a result"
)]
fn cupboard(
    params: &Params,
    request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let [w, h, d] = size;
    let light = merged(params);
    let seg = if light { 1 } else { 2 };
    let (cx, cd) = (w * 0.5 - CORNICE, d - CORNICE);
    let top = h - 0.09;
    let side = 0.022;
    // Every board runs a few millimetres into the next and no two share a face, so the
    // union is clean.
    let (front, inner) = (cd - DOOR_T, cx - side + 0.004);
    let mut carcass = vec![
        // The plinth, set back a little.
        board(
            [-cx + 0.01, 0.0, 0.012],
            [cx - 0.01, PLINTH + 0.004, cd - 0.012],
            0.004,
            seg,
        ),
        // Sides, back, bottom and top.
        board(
            [-cx, PLINTH, 0.0],
            [-cx + side, top + 0.006, front],
            0.003,
            seg,
        ),
        board(
            [cx - side, PLINTH, 0.0],
            [cx, top + 0.006, front],
            0.003,
            seg,
        ),
        board(
            [-(inner - 0.0013), PLINTH + 0.011, 0.003],
            [inner - 0.0013, top - 0.011, 0.019],
            0.002,
            1,
        ),
        board(
            [-(inner - 0.0007), PLINTH + 0.002, 0.0047],
            [inner - 0.0007, PLINTH + 0.025, front - 0.0031],
            0.002,
            1,
        ),
        board(
            [-(inner - 0.0021), top - 0.025, 0.0056],
            [inner - 0.0021, top + 0.0043, front - 0.0043],
            0.002,
            1,
        ),
        // A stile down the middle the doors close on.
        board(
            [-0.02, PLINTH + 0.02, front - 0.02],
            [0.02, top - 0.02, front + 0.0005],
            0.002,
            1,
        ),
    ];
    // The stepped cornice: a fillet course and the crown over it.
    carcass.push(board(
        [-cx - CORNICE * 0.5, top, 0.001],
        [cx + CORNICE * 0.5, top + 0.037, cd + CORNICE * 0.5],
        0.006,
        seg,
    ));
    carcass.push(board(
        [-w * 0.5, top + 0.034, 0.002],
        [w * 0.5, h, d],
        0.008,
        if light { 1 } else { 3 },
    ));
    let mut made = Made::default();
    made.fine.push(
        upright_el("carcass", Geometry::union_all(carcass), "furniture")
            .collision(Collision::Bounds),
    );
    // Three shelves inside.
    let inside = [-cx + side, cx - side];
    let mut shelves = Vec::new();
    let room = top - 0.025 - (PLINTH + 0.025);
    for k in 0..3 {
        let y = PLINTH + 0.025 + room * f64::from(k) / 3.0;
        if k > 0 {
            shelves.push(board(
                [inside[0], y - 0.02, 0.016],
                [inside[1], y, cd - DOOR_T - 0.025],
                0.002,
                1,
            ));
        }
        made.sockets.push(Socket::surface(
            format!("shelf-{k}"),
            Pose::at([0.0, y, (cd - DOOR_T) * 0.5]),
            SocketSurface::new([inside[1] - inside[0] - 0.04, cd - DOOR_T - 0.08])
                .clear(0.35_f64.min(room / 3.0 - 0.03)),
        ));
    }
    made.fine.push(box_el(
        "shelves",
        Geometry::union_all(shelves),
        "furniture_inner",
    ));
    made.sockets.push(Socket::surface(
        "top",
        Pose::at([0.0, h, d * 0.5]),
        SocketSurface::new([w - 0.08, d - 0.08]).clear(0.4),
    ));
    made.holds = vec!["shelf-0", "shelf-1", "shelf-2", "top"];
    // The doors: a frame round a raised field, a knob, on hinges at the outer edges.
    let open = match state(request, CUPBOARD_STATES, "doors") {
        "open" => 1.65,
        "ajar" => 0.35,
        _ => 0.0,
    };
    let (dy0, dy1) = (PLINTH + 0.01, top - 0.01);
    let mut hinges = Vec::new();
    for (k, id) in ["door-left", "door-right"].into_iter().enumerate() {
        let sign = if k == 0 { -1.0 } else { 1.0 };
        let (outer, inner) = (sign * (cx - 0.003), sign * 0.001);
        let (x0, x1) = (outer.min(inner), outer.max(inner));
        let z0 = cd - DOOR_T;
        let leaf = board([x0, dy0, z0], [x1, dy1, cd], 0.003, seg);
        let rail = 0.07;
        let recess = board(
            [x0 + rail, dy0 + rail, cd - 0.006],
            [x1 - rail, dy1 - rail, cd + 0.01],
            0.002,
            1,
        );
        let field = board(
            [x0 + rail + 0.012, dy0 + rail + 0.012, cd - 0.008],
            [x1 - rail - 0.012, dy1 - rail - 0.012, cd - 0.001],
            0.003,
            if light { 1 } else { 2 },
        );
        let knob_x = inner - sign * 0.045;
        let knob = turn(
            vec![
                [0.0, 0.0],
                [0.007, 0.0],
                [0.007, 0.01],
                [0.014, 0.018],
                [0.012, 0.026],
                [0.0, 0.028],
            ],
            if light { 8 } else { 12 },
        )
        .placed(
            Pose::at([knob_x, (dy0 + dy1) * 0.5, cd - 0.001])
                .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
        );
        // Set dressing keeps the field and the knob on a plain leaf.
        let leaf = if light { leaf } else { leaf.subtract(recess) };
        let door = Geometry::union_all([leaf, field, knob]);
        let hinge_at = [outer, (dy0 + dy1) * 0.5, cd];
        // A hinge turns its door about +Y; the left door turns the other way, so its frame is
        // upside down, and both open outward.
        let frame = if k == 0 {
            Pose::at(hinge_at).rotated(DQuat::from_rotation_x(PI))
        } else {
            Pose::at(hinge_at)
        };
        made.joints
            .push(Joint::hinge(id, frame, Axis::Y, [0.0, 1.75]).starting_at(open));
        made.every.push(
            upright_el(id, door, "furniture")
                .on_joint(id)
                .collision(Collision::Bounds),
        );
        for y in [dy0 + 0.12, dy1 - 0.12] {
            hinges.push(drum(0.005, y - 0.03, y + 0.03, 12).placed(Pose::at([
                outer,
                0.0,
                cd + 0.0005,
            ])));
        }
    }
    if !light {
        made.fine
            .push(box_el("hinges", Geometry::union_all(hinges), "iron"));
    }
    made.light.push(upright_el(
        "cupboard-light",
        Geometry::union_all([
            cube([-cx, 0.0, 0.0], [cx, top, cd - DOOR_T]),
            cube([-w * 0.5, top, 0.0], [w * 0.5, h, d]),
        ]),
        "furniture",
    ));
    made.coarse.push(upright_el(
        "stand-in",
        Geometry::union_all([
            cube([-cx, 0.0, 0.0], [cx, top, cd - DOOR_T]),
            cube([-w * 0.5, top, 0.0], [w * 0.5, h, d]),
        ]),
        "furniture",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:ladder
// ---------------------------------------------------------------------------------------

const LADDER_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([2.0, 3.0]),
        doc: "foot to head, metres",
    },
    DETAIL,
];

const LADDER_STATES: &[StateSpec] = &[StateSpec {
    name: "rest",
    values: &["lean", "flat"],
    default: "lean",
}];

/// A ladder's width, and its stiles' section.
const LADDER_W: f64 = 0.42;
const STILE: [f64; 2] = [0.04, 0.06];

fn ladder_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    let l = params.float("length");
    if state(request, LADDER_STATES, "rest") == "flat" {
        [l, STILE[1], LADDER_W]
    } else {
        [LADDER_W, l, STILE[1]]
    }
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn ladder(
    params: &Params,
    request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let l = params.float("length");
    let light = merged(params);
    let flat = state(request, LADDER_STATES, "rest") == "flat";
    let (w, sd) = (LADDER_W, STILE[1]);
    let mut stiles = Vec::new();
    for side in [-1.0, 1.0] {
        let x0 = if side < 0.0 {
            -w * 0.5
        } else {
            w * 0.5 - STILE[0]
        };
        stiles.push(board(
            [x0, 0.0, 0.0],
            [x0 + STILE[0], l, sd],
            0.006,
            if light { 1 } else { 2 },
        ));
    }
    let mut rungs = Vec::new();
    let mut ends = Vec::new();
    let n = if light { 8 } else { 16 };
    let mut y = 0.25;
    while y < l - 0.15 {
        let rung = drum(0.016, -w * 0.5 + 0.0005, w * 0.5 - 0.0005, n)
            .placed(Pose::at([0.0, y, sd * 0.5]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)));
        rungs.push(rung);
        if !light {
            for side in [-1.0, 1.0] {
                let (a, b) = if side < 0.0 {
                    (-w * 0.5 - 0.0002, -w * 0.5 + 0.0008)
                } else {
                    (w * 0.5 - 0.0008, w * 0.5 + 0.0002)
                };
                ends.push(drum(0.0158, a, b, 12).placed(
                    Pose::at([0.0, y, sd * 0.5]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)),
                ));
            }
        }
        y += 0.28;
    }
    // Lying, the ladder's length runs along X and its width along Z.
    let pose = if flat {
        let lay = ashlar::glam::DMat3::from_cols(DVec3::Z, DVec3::X, DVec3::Y);
        Pose::at([-size[0] * 0.5, 0.0, size[2] * 0.5]).rotated(DQuat::from_mat3(&lay))
    } else {
        Pose::default()
    };
    let at = |g: Geometry| moved(g, pose);
    let mut made = Made::default();
    made.fine.push(
        upright_el("stiles", at(Geometry::union_all(stiles)), "furniture")
            .collision(Collision::Hull),
    );
    made.fine.push(round_el(
        "rungs",
        at(Geometry::union_all(rungs)),
        "furniture",
        if flat { Axis::Z } else { Axis::X },
    ));
    if !ends.is_empty() {
        made.fine.push(box_el(
            "rung-ends",
            at(Geometry::union_all(ends)),
            "end_grain",
        ));
    }
    let mut light_rungs = vec![
        cube([-w * 0.5, 0.0, 0.0], [-w * 0.5 + STILE[0], l, sd]),
        cube([w * 0.5 - STILE[0], 0.0, 0.0], [w * 0.5, l, sd]),
    ];
    let mut y = 0.25;
    while y < l - 0.15 {
        light_rungs.push(cube(
            [-w * 0.5, y - 0.016, sd * 0.5 - 0.016],
            [w * 0.5, y + 0.016, sd * 0.5 + 0.016],
        ));
        y += 0.28;
    }
    made.light.push(upright_el(
        "ladder-light",
        at(Geometry::union_all(light_rungs)),
        "furniture",
    ));
    made.coarse.push(upright_el(
        "stand-in",
        at(Geometry::union_all([
            cube([-w * 0.5, 0.0, 0.0], [-w * 0.5 + STILE[0], l, sd]),
            cube([w * 0.5 - STILE[0], 0.0, 0.0], [w * 0.5, l, sd]),
        ])),
        "furniture",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:peg-rail
// ---------------------------------------------------------------------------------------

const PEG_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([0.6, 1.2]),
        doc: "the board's length, metres",
    },
    ParamSpec {
        name: "pegs",
        range: ParamRange::Int([3, 6]),
        doc: "pegs along it",
    },
    SCALE,
    DETAIL,
];

/// The rail's board and its pegs' rise.
const RAIL_BOARD: [f64; 2] = [0.09, 0.022];
const PEG_RISE: f64 = 10.0;
const PEG_LONG: f64 = 0.09;

/// A peg's meridian along its own +Y: a shank into the board, a collar, and a knob.
fn peg_profile(light: bool) -> Vec<[f64; 2]> {
    if light {
        vec![
            [0.0, -0.01],
            [0.01, -0.01],
            [0.009, PEG_LONG - 0.018],
            [0.013, PEG_LONG - 0.008],
            [0.0, PEG_LONG],
        ]
    } else {
        vec![
            [0.0, -0.01],
            [0.0105, -0.01],
            [0.0085, 0.012],
            [0.0075, PEG_LONG - 0.024],
            [0.0132, PEG_LONG - 0.01],
            [0.0095, PEG_LONG - 0.001],
            [0.0, PEG_LONG],
        ]
    }
}

/// Each peg's pose: out of the board's front, turned up by the rise.
fn peg_poses(length: f64, pegs: u32) -> Vec<Pose> {
    let rise = PEG_RISE.to_radians();
    (0..pegs)
        .map(|k| {
            let t = (f64::from(k) + 0.5) / f64::from(pegs);
            let x = -length * 0.5 + 0.06 + (length - 0.12) * t;
            Pose::at([x, RAIL_BOARD[0] * 0.5, RAIL_BOARD[1]])
                .rotated(DQuat::from_rotation_x(FRAC_PI_2 - rise))
        })
        .collect()
}

fn pegs_count(params: &Params) -> u32 {
    u32::try_from(params.int("pegs").clamp(3, 6)).unwrap_or(4)
}

fn pegs_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let length = params.float("length");
    let mut points = vec![
        DVec3::new(-length * 0.5, 0.0, 0.0),
        DVec3::new(length * 0.5, RAIL_BOARD[0], RAIL_BOARD[1]),
    ];
    for pose in peg_poses(length, pegs_count(params)) {
        points.extend(turn_points(&peg_profile(false), 12, pose));
    }
    let [_, hi] = bounds_of(points);
    [length, hi.y, hi.z]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn pegs(params: &Params, _request: &ThingRequest, size: [f64; 3]) -> Result<Made, ValidationError> {
    let length = size[0];
    let light = merged(params);
    let [bh, bt] = RAIL_BOARD;
    let mut made = Made::default();
    made.fine.push(
        box_el(
            "board",
            board(
                [-length * 0.5, 0.0, 0.0],
                [length * 0.5, bh, bt],
                0.008,
                if light { 1 } else { 2 },
            ),
            "furniture",
        )
        .face_slots(FaceSlots::new().left("end_grain").right("end_grain")),
    );
    let n = if light { 8 } else { 12 };
    let poses = peg_poses(length, pegs_count(params));
    let pegs: Vec<Geometry> = poses
        .iter()
        .map(|pose| moved(turn(peg_profile(light), n), *pose))
        .collect();
    made.fine
        .push(box_el("pegs", Geometry::union_all(pegs), "furniture"));
    for (k, pose) in poses.iter().enumerate() {
        // Where a loop rests: on the peg's top, short of its knob, facing out of the wall.
        let tip = pose.transform_point(DVec3::new(0.0, PEG_LONG - 0.03, 0.0));
        made.sockets.push(Socket::new(
            format!("peg-{k}"),
            Pose::at([tip.x, tip.y + 0.008, tip.z]),
        ));
    }
    made.light.push(box_el(
        "rail-light",
        Geometry::union_all(
            std::iter::once(cube([-length * 0.5, 0.0, 0.0], [length * 0.5, bh, bt])).chain(
                poses.iter().map(|pose| {
                    let tip = pose.transform_point(DVec3::new(0.0, PEG_LONG * 0.5, 0.0));
                    cube(
                        [tip.x - 0.01, tip.y - 0.01, bt - 0.002],
                        [tip.x + 0.01, tip.y + 0.01, size[2] - 0.01],
                    )
                }),
            ),
        ),
        "furniture",
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube([-length * 0.5, 0.0, 0.0], [length * 0.5, bh, bt]),
        "furniture",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:picture
// ---------------------------------------------------------------------------------------

const PICTURE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.25, 0.60]),
        doc: "across the frame, metres",
    },
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.20, 0.50]),
        doc: "the frame's height, metres",
    },
    ParamSpec {
        name: "frame",
        range: ParamRange::Choice(&["oak", "dark"]),
        doc: "a waxed oak frame or a dark stained one",
    },
    ParamSpec {
        name: "cell",
        range: ParamRange::Int([0, 7]),
        doc: "which of the eight paintings of the atlas it shows",
    },
    SCALE,
    DETAIL,
];

/// A frame's moulding: its width in the wall's plane and its depth off it.
const MOULD: [f64; 2] = [0.035, 0.02];
/// How far a picture hung on a cord tips its top off the wall.
const TIP: f64 = 4.0;
/// The nail its cord hangs from, over the frame.
const CORD_RISE: f64 = 0.08;

/// How far a tipped frame is lifted so its foot's front edge stays on its band.
fn picture_lift() -> f64 {
    MOULD[1] * TIP.to_radians().sin()
}

fn picture_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let (w, h) = (params.float("width"), params.float("height"));
    // Tipped about its foot's back edge, its top front corner is the farthest from the wall.
    let top = DQuat::from_rotation_x(TIP.to_radians()).mul_vec3(DVec3::new(0.0, h, MOULD[1]));
    [
        w,
        (h + CORD_RISE + 0.004).max(top.y + picture_lift()),
        top.z,
    ]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn picture(
    params: &Params,
    _request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let (w, h) = (params.float("width"), params.float("height"));
    let light = merged(params);
    let slot = if params.choice("frame") == "dark" {
        "weathered"
    } else {
        "furniture"
    };
    let [mw, md] = MOULD;
    let seg = if light { 1 } else { 2 };
    // A stepped moulding: the outer bead, then a lower step round the opening.
    let outer = board([-w * 0.5, 0.0, 0.0], [w * 0.5, h, md], 0.006, seg).subtract(cube(
        [-w * 0.5 + mw, mw, -0.01],
        [w * 0.5 - mw, h - mw, md + 0.01],
    ));
    let step = board(
        [-w * 0.5 + mw - 0.002, mw - 0.002, 0.0],
        [w * 0.5 - mw + 0.002, h - mw + 0.002, md * 0.6],
        0.002,
        1,
    )
    .subtract(cube(
        [-w * 0.5 + mw + 0.01, mw + 0.01, -0.01],
        [w * 0.5 - mw - 0.01, h - mw - 0.01, md],
    ));
    let tip =
        Pose::at([0.0, picture_lift(), 0.0]).rotated(DQuat::from_rotation_x(TIP.to_radians()));
    let at = |g: Geometry| moved(g, tip);
    let mut made = Made::default();
    let frame = if light { outer } else { outer.union(step) };
    made.fine.push(box_el("frame", at(frame), slot));
    // The painting: one cell of the atlas over the canvas's face.
    let cell = u32::try_from(params.int("cell").clamp(0, 7)).unwrap_or(0);
    let (column, row) = (f64::from(cell % 4), f64::from(cell / 4));
    let (cw, ch) = (w - 2.0 * mw + 0.02, h - 2.0 * mw + 0.02);
    let y0 = mw - 0.01;
    // The opening the frame leaves shows the painting inside its cell's margin, which the
    // frame's rebate covers.
    let (ow, oh) = (w - 2.0 * mw, h - 2.0 * mw);
    let (su, sv) = (0.25 * 0.9 / ow, 0.5 * 0.86 / oh);
    let map = UvTransform::IDENTITY
        .scaled([su, sv])
        .shifted([column * 0.25 + 0.125, row * 0.5 + 0.25 - h * 0.5 * sv]);
    made.fine.push(
        box_el(
            "canvas",
            at(cube([-cw * 0.5, y0, 0.002], [cw * 0.5, y0 + ch, 0.006])),
            "canvas",
        )
        .uv_transform(map),
    );
    // The cord from the frame's top corners to a nail over it.
    let nail_at = DVec3::new(0.0, h + CORD_RISE, 0.0);
    let corner = |x: f64| tip.transform_point(DVec3::new(x, h - mw * 0.5, 0.003));
    let cords = Geometry::union_all([-1.0, 1.0].map(|side| {
        Geometry::sweep(
            section(0.0012, 4),
            [
                corner(side * (w * 0.5 - mw * 0.8)).to_array(),
                (nail_at + DVec3::new(side * 0.004, -0.002, 0.003)).to_array(),
            ],
        )
    }));
    made.fine.push(along_el("cord", cords, "twine"));
    if !light {
        made.fine.push(box_el(
            "nail",
            shapes::nail([0.0, h + CORD_RISE, 0.0006], [0.0, 0.0, 1.0], 0.004),
            "iron",
        ));
    }
    let _ = size;
    made.light.push(box_el(
        "picture-light",
        at(cube([-w * 0.5, 0.0, 0.0], [w * 0.5, h, md])),
        slot,
    ));
    made.coarse.push(
        box_el(
            "stand-in",
            at(cube([-w * 0.5, 0.0, 0.0], [w * 0.5, h, md * 0.5])),
            "canvas",
        )
        .uv_transform(map),
    );
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:rug
// ---------------------------------------------------------------------------------------

const RUG_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([1.2, 2.0]),
        doc: "end to end, its fringe included, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.8, 1.4]),
        doc: "side to side, metres",
    },
    DETAIL,
];

const RUG_STATES: &[StateSpec] = &[StateSpec {
    name: "corner",
    values: &["flat", "curled"],
    default: "flat",
}];

/// The rug's thickness, how far its top lies off the floor, its fringe and its curl.
const RUG_T: f64 = 0.008;
const RUG_TOP: f64 = 0.002 + RUG_T;
const FRINGE: f64 = 0.03;
const RIDGE: f64 = 0.012;
const CURL: f64 = 0.04;

fn rug_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    let up = if state(request, RUG_STATES, "corner") == "curled" {
        RUG_TOP + CURL + RUG_T
    } else {
        RUG_TOP + RIDGE
    };
    [params.float("width"), up, params.float("depth")]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn rug(params: &Params, request: &ThingRequest, size: [f64; 3]) -> Result<Made, ValidationError> {
    let [w, _, d] = size;
    let light = merged(params);
    let curled = state(request, RUG_STATES, "corner") == "curled";
    let body = w - 2.0 * FRINGE;
    // Set dressing's weave is a coarser grid: a rug lies under a table or at a bed's foot,
    // seen from a standing height, and a room may have two.
    let cell = if light { 0.2 } else { 0.06 };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few dozen cells"
    )]
    let (cols, rows) = (
        ((body / cell).ceil() as u32).max(2) + 1,
        ((d / cell).ceil() as u32).max(2) + 1,
    );
    let mut rng = request.stream("ridges");
    // Low ridges where the rug was walked up: each a soft line across it.
    let ridges: Vec<([f64; 2], [f64; 2], f64)> = (0..2 + rng.next_u64() % 3)
        .map(|_| {
            let at = [rng.range(-0.35, 0.35) * body, rng.range(-0.35, 0.35) * d];
            let a = rng.range(0.0, PI);
            ([at[0], at[1]], [a.cos(), a.sin()], rng.range(0.004, RIDGE))
        })
        .collect();
    let mut points = Vec::new();
    let mut uvs = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let x = -body * 0.5 + body * f64::from(c) / f64::from(cols - 1);
            let z = d * f64::from(r) / f64::from(rows - 1);
            let edge = c == 0 || r == 0 || c + 1 == cols || r + 1 == rows;
            let mut lift = 0.0;
            if !edge {
                for (at, dir, height) in &ridges {
                    let (dx, dz) = (x - at[0], z - d * 0.5 - at[1]);
                    // Distance across the ridge, and how far along it, which fades it out.
                    let across = (-dx * dir[1] + dz * dir[0]).abs();
                    let along = (dx * dir[0] + dz * dir[1]).abs();
                    let fade = (1.0 - along / (body * 0.3)).max(0.0);
                    lift += height * (-(across / 0.05).powi(2)).exp() * fade;
                }
            }
            let mut y = RUG_TOP + lift.min(RIDGE);
            let mut zz = z;
            if curled {
                // The front right corner rolled up over its last quarter metre.
                let (ux, uz) = (body * 0.5 - x, d - z);
                let into = 0.25 - (ux + uz) / std::f64::consts::SQRT_2;
                if into > 0.0 {
                    let s = (into / 0.25).min(1.0);
                    y = RUG_TOP + CURL * s * s;
                    zz = z - 0.01 * s * s;
                }
            }
            points.push([x, y, zz]);
            uvs.push([x + body * 0.5, z]);
        }
    }
    let sheet = Geometry::grid(points, cols, GridBack::Thickness(RUG_T)).with_grid_uvs(uvs);
    let mut made = Made::default();
    made.fine
        .push(Element::new("rug", sheet, "cloth").uv(UvMode::Intrinsic));
    // The fringe at each end: a comb of short threads, lying on the floor.
    // Threads about a centimetre apart, a few short, with gaps between them.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a hundred or so"
    )]
    let teeth = ((d - 0.02) / if light { 0.04 } else { 0.012 })
        .round()
        .max(4.0) as u32;
    let mut fringe = Vec::new();
    for side in [-1.0, 1.0] {
        let x_in = side * (body * 0.5 - 0.004);
        let x_out = side * w * 0.5;
        let x_base = side * (body * 0.5 + 0.002);
        let pitch = (d - 0.02) / f64::from(teeth);
        let mut outline = vec![[x_in, 0.01], [x_in, d - 0.01]];
        for k in (0..teeth).rev() {
            let z = 0.01 + pitch * f64::from(k);
            let jag = 0.003 * f64::from(k % 3);
            outline.push([x_base, z + pitch * 0.8]);
            outline.push([x_out - side * jag, z + pitch * 0.68]);
            outline.push([x_out - side * jag, z + pitch * 0.32]);
            outline.push([x_base, z + pitch * 0.2]);
        }
        fringe.push(Geometry::extrude(super::vessels::clean(outline), 0.002));
    }
    made.fine
        .push(box_el("fringe", Geometry::union_all(fringe), "linen"));
    made.light.push(box_el(
        "rug-light",
        cube([-body * 0.5, 0.0, 0.0], [body * 0.5, RUG_TOP, d]),
        "cloth",
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube([-body * 0.5, 0.0, 0.0], [body * 0.5, RUG_TOP, d]),
        "cloth",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:wall-hanging
// ---------------------------------------------------------------------------------------

const HANGING_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.8, 1.4]),
        doc: "the cloth's width, metres",
    },
    ParamSpec {
        name: "drop",
        range: ParamRange::Float([0.6, 1.2]),
        doc: "the cloth's fall under its rod, metres",
    },
    DETAIL,
];

const HANGING_STATES: &[StateSpec] = &[StateSpec {
    name: "cloth",
    values: &["hanging", "banner"],
    default: "hanging",
}];

/// How far in front of the wall a hanging's rod stands, the rod's radius and its finials'.
const ROD_OUT: f64 = 0.05;
const ROD: f64 = 0.012;
const FINIAL: f64 = 0.02;

/// The drape of a wall hanging or a banner, its rod at `y = 0` in front of a wall on
/// `z = 0`, and the bounds of the cloth as drawn.
fn hanging_drape(
    width: f64,
    drop: f64,
    seed: u64,
) -> Result<(Draped, [DVec3; 2]), ValidationError> {
    let key = format!("village:wall-hanging|{width:.6}|{drop:.6}|{}", seed % 4);
    shapes::memo(&key, || {
        let spec = HangSpec {
            size: [width, drop],
            spacing: 0.04,
            thickness: 0.004,
            weight: Weight::Heavy,
            hold: Hold::Rod {
                from: [-width * 0.5, 0.0, ROD_OUT],
                to: [width * 0.5, 0.0, ROD_OUT],
                gather: 0.95,
            },
            behind: Some([[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]]),
            colliders: Vec::new(),
            rumple: Some(ashlar_cloth::Rumple {
                amplitude: 0.012,
                wavelength: 0.25,
            }),
            seed: seed % 4,
        };
        hang(&spec).map(|draped| {
            let bounds = drape_bounds(&draped);
            (draped, bounds)
        })
    })
}

/// A hanging's cloth size: a banner is narrow and long.
fn hanging_cloth(params: &Params, request: &ThingRequest) -> (f64, f64) {
    let (w, drop) = (params.float("width"), params.float("drop"));
    if state(request, HANGING_STATES, "cloth") == "banner" {
        ((w * 0.55).max(0.5), drop * 1.25)
    } else {
        (w, drop)
    }
}

/// The hanging's layout: where the rod sits over the footprint's floor, and the footprint.
fn hanging_layout(params: &Params, request: &ThingRequest) -> (f64, [f64; 3]) {
    let (w, drop) = hanging_cloth(params, request);
    let (lo, hi) = match hanging_drape(w, drop, request.seed) {
        Ok((_, [lo, hi])) => (lo, hi),
        Err(_) => (
            DVec3::new(-w * 0.5, -drop, 0.0),
            DVec3::new(w * 0.5, 0.0, ROD_OUT),
        ),
    };
    let rod_half = w * 0.5 + 0.05 + FINIAL * 1.9;
    let across = rod_half.max(hi.x).max(-lo.x) * 2.0;
    let rod_y = -lo.y;
    let top = rod_y + 0.05;
    let deep = hi.z.max(ROD_OUT + FINIAL);
    (rod_y, [across, top.max(rod_y + ROD), deep])
}

fn hanging_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    hanging_layout(params, request).1
}

fn hanging(
    params: &Params,
    request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let (w, drop) = hanging_cloth(params, request);
    let light = merged(params);
    let (rod_y, _) = hanging_layout(params, request);
    let (draped, _) = hanging_drape(w, drop, request.seed)?;
    let slot = if state(request, HANGING_STATES, "cloth") == "banner" {
        "banner"
    } else {
        "hanging"
    };
    let lift = Pose::at([0.0, rod_y, 0.0]);
    let mut made = Made::default();
    let cloth = if light {
        thinned(&draped)
    } else {
        draped.geometry()
    };
    made.fine
        .push(Element::new("cloth", moved(cloth, lift), slot).uv(UvMode::Planar));
    let half = w * 0.5 + 0.05;
    let n = if light { 8 } else { 16 };
    let rod = drum(ROD, -half, half, n)
        .placed(Pose::at([0.0, rod_y, ROD_OUT]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)));
    let finials: Vec<Geometry> = [-1.0, 1.0]
        .iter()
        .map(|side| {
            Geometry::ball(FINIAL, if light { 4 } else { 6 }).placed(Pose::at([
                side * (half + FINIAL * 0.9),
                rod_y,
                ROD_OUT,
            ]))
        })
        .collect();
    made.fine.push(round_el(
        "rod",
        Geometry::union_all(std::iter::once(rod).chain(finials)),
        "furniture",
        Axis::X,
    ));
    // Two iron brackets from the wall to the rod.
    let mut iron = Vec::new();
    for side in [-1.0, 1.0] {
        let x = side * (half - 0.06);
        iron.push(board(
            [x - 0.015, rod_y - 0.02, 0.0],
            [x + 0.015, rod_y + 0.05, 0.005],
            0.0015,
            1,
        ));
        if let Ok(arm) = Spine3D::filleted(
            [
                [x, rod_y + 0.035, 0.004],
                [x, rod_y + 0.035, ROD_OUT],
                [x, rod_y + ROD + 0.002, ROD_OUT],
            ],
            0.008,
            if light { 2 } else { 3 },
        ) {
            iron.push(Geometry::sweep_curve(
                ashlar::Profile2D::circle(0.004, if light { 4 } else { 6 }),
                arm,
            ));
        }
    }
    made.fine
        .push(box_el("brackets", Geometry::union_all(iron), "iron"));
    made.light.push(box_el(
        "cloth-light",
        cube(
            [-w * 0.45, rod_y - drop * 0.95, 0.01],
            [w * 0.45, rod_y, 0.02],
        ),
        slot,
    ));
    made.light.push(box_el(
        "rod-light",
        cube(
            [-half, rod_y - ROD, ROD_OUT - ROD],
            [half, rod_y + ROD, ROD_OUT + ROD],
        ),
        "furniture",
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube(
            [-w * 0.45, rod_y - drop * 0.95, 0.01],
            [w * 0.45, rod_y, 0.02],
        ),
        slot,
    ));
    let _ = size;
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:cloak
// ---------------------------------------------------------------------------------------

const CLOAK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "length",
        range: ParamRange::Float([0.95, 1.20]),
        doc: "hood to hem, metres",
    },
    SCALE,
    DETAIL,
];

/// How far out of the wall the peg a cloak hangs from reaches.
const CLOAK_PEG: f64 = 0.07;

/// A cloak's drape, hung by its middle from a peg at the origin `CLOAK_PEG` out of a wall on
/// `z = 0`, and the bounds of the cloth.
fn cloak_drape(length: f64, seed: u64) -> Result<(Draped, [DVec3; 2]), ValidationError> {
    let key = format!("village:cloak|{length:.6}|{}", seed % 4);
    shapes::memo(&key, || {
        let width = 0.9;
        let spec = HangSpec {
            size: [width, length],
            spacing: 0.045,
            thickness: 0.005,
            weight: Weight::Wool,
            hold: Hold::Hook {
                at: [0.0, 0.0, CLOAK_PEG],
                from: [width * 0.5, 0.0],
                shoulders: Some(0.18),
            },
            behind: Some([[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]]),
            colliders: vec![Collider::RoundBox {
                pose: Pose::at([0.0, -0.01, 0.011]),
                half: [0.6, 0.045, 0.011],
                rounding: 0.006,
            }],
            rumple: Some(ashlar_cloth::Rumple {
                amplitude: 0.015,
                wavelength: 0.2,
            }),
            seed: seed % 4,
        };
        hang(&spec).map(|draped| {
            let bounds = drape_bounds(&draped);
            (draped, bounds)
        })
    })
}

/// Where the cloak's own frame (its peg at the origin) moves to stand on its footprint.
fn cloak_layout(params: &Params, request: &ThingRequest) -> (Pose, [f64; 3]) {
    let length = params.float("length");
    let [lo, hi] = cloak_drape(length, request.seed).map_or(
        [
            DVec3::new(-0.45, -length, 0.0),
            DVec3::new(0.45, 0.0, CLOAK_PEG),
        ],
        |(_, bounds)| bounds,
    );
    let shift = DVec3::new(-(lo.x + hi.x) * 0.5, -lo.y, -lo.z);
    (
        Pose::at(shift.to_array()),
        [hi.x - lo.x, hi.y - lo.y, hi.z - lo.z],
    )
}

fn cloak_size(params: &Params, request: &ThingRequest) -> [f64; 3] {
    cloak_layout(params, request).1
}

fn cloak_hook(params: &Params, request: &ThingRequest) -> [f64; 3] {
    cloak_layout(params, request)
        .0
        .transform_point(DVec3::new(0.0, 0.0, CLOAK_PEG))
        .to_array()
}

fn cloak(params: &Params, request: &ThingRequest, size: [f64; 3]) -> Result<Made, ValidationError> {
    let length = params.float("length");
    let (pose, _) = cloak_layout(params, request);
    let (draped, _) = cloak_drape(length, request.seed)?;
    let cloth = if merged(params) {
        thinned(&draped)
    } else {
        draped.geometry()
    };
    let mut made = Made::default();
    made.fine
        .push(Element::new("cloak", moved(cloth, pose), "cloak").uv(UvMode::Planar));
    let [a, u, d] = size;
    made.light.push(box_el(
        "cloak-light",
        cube([-a * 0.35, 0.0, 0.005], [a * 0.35, u - 0.02, d.min(0.06)]),
        "cloak",
    ));
    made.coarse.push(box_el(
        "stand-in",
        cube([-a * 0.35, 0.0, 0.005], [a * 0.35, u - 0.02, d.min(0.05)]),
        "cloak",
    ));
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:hat
// ---------------------------------------------------------------------------------------

const HAT_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "brim",
        range: ParamRange::Float([0.30, 0.36]),
        doc: "across the brim, metres",
    },
    SCALE,
    DETAIL,
];

/// The crown's radius and height.
const CROWN: [f64; 2] = [0.085, 0.11];

fn hat_size(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let brim = params.float("brim");
    [brim, CROWN[1] + 0.002, brim]
}

fn hat_hook(params: &Params, _request: &ThingRequest) -> [f64; 3] {
    let brim = params.float("brim");
    [0.0, CROWN[1] - 0.02, brim * 0.5 - CROWN[0] + 0.012]
}

#[allow(clippy::unnecessary_wraps, reason = "every build answers a result")]
fn hat(params: &Params, request: &ThingRequest, size: [f64; 3]) -> Result<Made, ValidationError> {
    let rb = params.float("brim") * 0.5;
    let light = merged(params);
    let [rc, hc] = CROWN;
    let dent = draw(request, "dent", 0.008, 0.016);
    let profile = vec![
        [rc - 0.006, 0.0],
        [rb - 0.006, 0.0],
        [rb, 0.007],
        [rb - 0.003, 0.0105],
        [rb - 0.009, 0.006],
        [rc + 0.004, 0.005],
        [rc, 0.01],
        [rc - 0.004, hc * 0.82],
        [rc - 0.012, hc - 0.002],
        [rc * 0.6, hc + 0.002],
        [rc * 0.3, hc - dent],
        [0.0, hc - dent + 0.002],
        [0.0, hc - dent - 0.002],
        [rc * 0.3, hc - dent - 0.004],
        [rc * 0.6, hc - 0.002],
        [rc - 0.015, hc - 0.006],
        [rc - 0.008, hc * 0.82],
        [rc - 0.006, 0.012],
    ];
    let n = if light { 12 } else { 20 };
    let at = |g: Geometry| moved(g, Pose::at([0.0, 0.0, rb]));
    let mut made = Made::default();
    made.fine
        .push(turned_el("hat", at(turn(profile, n)), "cloak"));
    // The band round the crown's foot.
    let band = turn(
        vec![
            [rc - 0.001, 0.008],
            [rc + 0.0012, 0.008],
            [rc + 0.0006, 0.026],
            [rc - 0.0016, 0.026],
        ],
        n,
    );
    made.fine.push(turned_el("band", at(band), "twine"));
    made.light.push(turned_el(
        "hat-light",
        at(turn(
            vec![
                [0.0, 0.0],
                [rb, 0.0],
                [rb, 0.008],
                [rc, 0.008],
                [rc - 0.01, hc],
                [0.0, hc],
            ],
            12,
        )),
        "cloak",
    ));
    made.coarse.push(box_el(
        "stand-in",
        at(super::vessels::prism(rc, 0.0, hc, 6)),
        "cloak",
    ));
    let _ = size;
    Ok(made)
}

// ---------------------------------------------------------------------------------------
// village:spinning-wheel
// ---------------------------------------------------------------------------------------

/// The wheel's footprint, its wheel's radius and centre.
const WHEEL_SIZE: [f64; 3] = [0.85, 0.95, 0.45];
const WHEEL_R: f64 = 0.275;
const WHEEL_AT: [f64; 3] = [0.15, 0.56, 0.225];

fn wheel_size(_params: &Params, _request: &ThingRequest) -> [f64; 3] {
    WHEEL_SIZE
}

/// A revolve about Y laid along `axis` at `at`.
fn laid(geometry: Geometry, at: [f64; 3], toward: DVec3) -> Geometry {
    moved(
        geometry,
        Pose::at(at).rotated(DQuat::from_rotation_arc(DVec3::Y, toward.normalize())),
    )
}

#[allow(
    clippy::too_many_lines,
    clippy::unnecessary_wraps,
    reason = "bench, legs, wheel, treadle, flyer and distaff; every build answers a result"
)]
fn spinning_wheel(
    params: &Params,
    request: &ThingRequest,
    size: [f64; 3],
) -> Result<Made, ValidationError> {
    let light = merged(params);
    let [a, _, d] = size;
    let n = if light { 8 } else { 16 };
    let mut wood = Vec::new();
    // The bench: a slanted board, high at the wheel's end.
    let (low, high) = (0.36, 0.44);
    let slope = ((high - low) / 0.75_f64).atan();
    let bench_x = [-a * 0.5, a * 0.5 - 0.1];
    let bench = board(
        [-0.375, -0.025, -0.12],
        [0.375, 0.025, 0.12],
        0.008,
        if light { 1 } else { 2 },
    );
    let bench_mid = [(bench_x[0] + bench_x[1]) * 0.5, (low + high) * 0.5, d * 0.5];
    // The wheel turns in a slot through the bench.
    let slot = cube(
        [WHEEL_AT[0] - WHEEL_R - 0.01, 0.0, WHEEL_AT[2] - 0.022],
        [WHEEL_AT[0] + WHEEL_R + 0.01, 1.0, WHEEL_AT[2] + 0.022],
    );
    wood.push(
        moved(
            bench,
            Pose::at(bench_mid).rotated(DQuat::from_rotation_z(slope)),
        )
        .subtract(slot),
    );
    let bench_y = |x: f64| bench_mid[1] + (x - bench_mid[0]) * slope.tan() - 0.025;
    // Three splayed legs: two at the low end, one under the wheel.
    let mut leg_points = Vec::new();
    for (foot, top_x, top_z) in [
        (
            DVec3::new(-a * 0.5 + 0.06, 0.0, 0.0145),
            -0.33,
            d * 0.5 - 0.07,
        ),
        (
            DVec3::new(-a * 0.5 + 0.06, 0.0, d - 0.0145),
            -0.33,
            d * 0.5 + 0.07,
        ),
        (DVec3::new(0.29, 0.0, d * 0.5 + 0.08), 0.24, d * 0.5 + 0.06),
    ] {
        let top = DVec3::new(top_x, bench_y(top_x) + 0.03, top_z);
        let (leg, points) = turned_leg(foot, top, [0.014, 0.02], n);
        wood.push(leg);
        leg_points.extend(points);
    }
    // The uprights either side of the wheel, from the bench to the axle.
    let [wx, wy, wz] = WHEEL_AT;
    for z in [wz - 0.07, wz + 0.07] {
        wood.push(board(
            [wx - 0.02, bench_y(wx) + 0.02, z - 0.02],
            [wx + 0.02, wy + 0.04, z + 0.02],
            0.005,
            1,
        ));
    }
    // The wheel: a rim turned about the axle, a hub and twelve turned spokes.
    let rim_n = if light { 24 } else { 48 };
    let rim = turn(
        vec![
            [WHEEL_R - 0.022, -0.015],
            [WHEEL_R, -0.015],
            [WHEEL_R, 0.015],
            [WHEEL_R - 0.022, 0.015],
        ],
        rim_n,
    );
    let mut wheel = vec![laid(rim, WHEEL_AT, DVec3::Z)];
    wheel.push(laid(
        turn(
            vec![
                [0.0, -0.05],
                [0.02, -0.05],
                [0.032, -0.02],
                [0.032, 0.02],
                [0.02, 0.05],
                [0.0, 0.05],
            ],
            n,
        ),
        WHEEL_AT,
        DVec3::Z,
    ));
    let spokes = if light { 8 } else { 12 };
    for k in 0..spokes {
        let t = TAU * f64::from(k) / f64::from(spokes);
        let dir = DVec3::new(t.cos(), t.sin(), 0.0);
        // From the hub's face to a little into the rim.
        let reach = WHEEL_R - 0.022 - 0.03 + 0.006;
        let profile = vec![
            [0.0, 0.0],
            [0.008, 0.0],
            [0.012, reach * 0.22],
            [0.009, reach * 0.45],
            [0.011, reach * 0.7],
            [0.008, reach - 0.008],
            [0.0, reach],
        ];
        wheel.push(laid(
            turn(profile, if light { 6 } else { 8 }),
            (DVec3::from_array(WHEEL_AT) + dir * 0.03).to_array(),
            dir,
        ));
    }
    // The treadle on the floor and the footman from it up to the crank.
    wood.push(board(
        [-0.02, 0.0, wz - 0.09],
        [0.3, 0.025, wz + 0.09],
        0.006,
        1,
    ));
    let crank = DVec3::from_array(WHEEL_AT) + DVec3::new(0.0, -0.05, 0.06);
    wood.push(Geometry::sweep(
        section(0.007, 6),
        [[0.12, 0.024, wz + 0.06], crank.to_array()],
    ));
    // The mother-of-all at the low end: a bar on a post, two maidens, and the flyer between
    // them with its bobbin of wool.
    let mx = -0.29;
    let my = bench_y(mx) + 0.05;
    wood.push(drum(0.018, my - 0.05, my + 0.2, n).placed(Pose::at([mx, 0.0, d * 0.5])));
    wood.push(board(
        [mx - 0.03, my + 0.2, d * 0.5 - 0.11],
        [mx + 0.03, my + 0.24, d * 0.5 + 0.11],
        0.005,
        1,
    ));
    for z in [d * 0.5 - 0.09, d * 0.5 + 0.09] {
        wood.push(board(
            [mx - 0.015, my + 0.24, z - 0.015],
            [mx + 0.015, my + 0.36, z + 0.015],
            0.004,
            1,
        ));
    }
    let flyer_y = my + 0.31;
    let flyer = laid(
        turn(
            vec![[0.0, -0.075], [0.006, -0.075], [0.006, 0.075], [0.0, 0.075]],
            n,
        ),
        [mx, flyer_y, d * 0.5],
        DVec3::Z,
    );
    let bobbin = laid(
        turn(
            vec![
                [0.0, -0.05],
                [0.025, -0.05],
                [0.025, -0.045],
                [0.016, -0.04],
                [0.022, 0.0],
                [0.016, 0.04],
                [0.025, 0.045],
                [0.025, 0.05],
                [0.0, 0.05],
            ],
            n,
        ),
        [mx, flyer_y, d * 0.5],
        DVec3::Z,
    );
    // The distaff: a tall staff from the bench's end, its roving of wool at the top.
    let staff_x = -a * 0.5 + 0.05;
    let staff_top = WHEEL_SIZE[1] - 0.005;
    wood.push(Geometry::sweep(
        section(0.009, 6),
        [
            [staff_x + 0.02, bench_y(-0.36) + 0.02, d * 0.5],
            [staff_x + 0.01, staff_top - 0.17, d * 0.5],
        ],
    ));
    let roving = turn(
        vec![
            [0.0, 0.0],
            [0.012, 0.0],
            [0.04, 0.05],
            [0.042, 0.1],
            [0.02, 0.15],
            [0.0, 0.165],
        ],
        n,
    )
    .placed(Pose::at([staff_x + 0.01, staff_top - 0.165, d * 0.5]));
    let mut made = Made::default();
    made.fine.push(
        upright_el("frame", Geometry::union_all(wood), "furniture").collision(Collision::Bounds),
    );
    made.fine.push(turned_el(
        "wheel",
        Geometry::union_all(wheel).union(flyer),
        "furniture",
    ));
    made.fine.push(turned_el(
        "wool",
        Geometry::union_all([bobbin, roving]),
        "hanging",
    ));
    let _ = (request, leg_points);
    made.light.push(box_el(
        "wheel-light",
        Geometry::union_all([
            laid(drum(WHEEL_R, -0.015, 0.015, 12), WHEEL_AT, DVec3::Z),
            moved(
                cube([-0.375, -0.025, -0.12], [0.375, 0.025, 0.12]),
                Pose::at(bench_mid).rotated(DQuat::from_rotation_z(slope)),
            ),
            cube(
                [-a * 0.5 + 0.04, 0.0, d * 0.5 - 0.02],
                [-a * 0.5 + 0.08, low, d * 0.5 + 0.02],
            ),
            cube([0.26, 0.0, d * 0.5 - 0.02], [0.3, high, d * 0.5 + 0.02]),
        ]),
        "furniture",
    ));
    made.coarse.push(box_el(
        "stand-in",
        Geometry::union_all([
            cube(
                [wx - WHEEL_R, wy - WHEEL_R, wz - 0.02],
                [wx + WHEEL_R, wy + WHEEL_R, wz + 0.02],
            ),
            cube([-0.4, 0.0, d * 0.5 - 0.1], [0.3, low, d * 0.5 + 0.1]),
        ]),
        "furniture",
    ));
    Ok(made)
}
